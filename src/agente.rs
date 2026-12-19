//! Ponte entre a interface e o Claude Code, com a trava de cobrança.
//!
//! Não há Agent SDK em Rust: o rtc fala direto com o processo do ``claude`` pelo mesmo
//! protocolo que os SDKs usam por dentro. As mensagens vão e voltam em JSON, uma por linha
//! (``--input-format stream-json --output-format stream-json``), e um canal de controle
//! (``control_request``/``control_response``) leva os pedidos de permissão, a troca de
//! modelo, a interrupção e o resto.
//!
//! Um leitor fica ligado o tempo todo e entrega cada evento ao app: as respostas dos turnos
//! que você manda, as tarefas em segundo plano e os turnos que o próprio Claude abre quando
//! uma delas termina. Nada é enviado ao modelo enquanto a trava estiver fechada; quem confere
//! isso antes de cada envio é o app, e o leitor interrompe o turno se a trava disparar no meio.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rats_claude::anexos::Imagem;
use rats_claude::cobranca::{Veredito, avaliar_inicio, avaliar_limite};
use rats_claude::modelo::{Evento, Tradutor, alvo_ferramenta, campo_str, rotulo_ferramenta, texto_json, verdadeiro};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

pub const VERSAO: &str = env!("CARGO_PKG_VERSION");

/// "auto": um classificador do Claude Code aprova ou recusa cada uso de ferramenta, sem perguntar.
pub const MODOS: [&str; 4] = ["default", "acceptEdits", "plan", "auto"];

/// Modo de permissão com que toda sessão abre; o `F3` troca a partir dele.
pub const MODO_INICIAL: &str = "auto";

pub fn nome_modo(modo: &str) -> &str {
    match modo {
        "default" => "pergunta",
        "acceptEdits" => "aceita edições",
        "plan" => "planejar",
        "auto" => "auto",
        outro => outro,
    }
}

const TEMPO_CONTROLE: Duration = Duration::from_secs(60);
/// Quanto o app espera a resposta de um ``/btw``. Ela passa pelo modelo, e num teste com o
/// Claude Code 2.1.332 a primeira levou mais de um minuto e meio.
const TEMPO_APARTE: Duration = Duration::from_secs(600);
const LINHAS_STDERR: usize = 50;

// --------------------------------------------------------------------------- pedidos

#[derive(Clone, Debug, PartialEq)]
pub struct PedidoPermissao {
    pub ferramenta: String,
    pub rotulo: String,
    pub alvo: String,
    pub titulo: String,
    pub descricao: String,
    pub regra: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pergunta {
    pub texto: String,
    pub cabecalho: String,
    /// (rótulo, descrição)
    pub opcoes: Vec<(String, String)>,
    pub multipla: bool,
}

/// O Claude perguntando (ferramenta AskUserQuestion): uma ou mais perguntas de múltipla escolha.
#[derive(Clone, Debug, PartialEq)]
pub struct PerguntaClaude {
    pub perguntas: Vec<Pergunta>,
}

pub fn ler_perguntas(entrada: &Value) -> PerguntaClaude {
    let perguntas = entrada
        .get("questions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p.is_object() && p.get("question").map(verdadeiro).unwrap_or(false))
        .map(|p| Pergunta {
            texto: texto_json(&p["question"]),
            cabecalho: p.get("header").filter(|h| verdadeiro(h)).map(texto_json).unwrap_or_default(),
            opcoes: p
                .get("options")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|o| o.is_object() && o.get("label").map(verdadeiro).unwrap_or(false))
                .map(|o| (texto_json(&o["label"]), o.get("description").filter(|d| !d.is_null()).map(texto_json).unwrap_or_default()))
                .collect(),
            multipla: p.get("multiSelect").map(verdadeiro).unwrap_or(false),
        })
        .collect();
    PerguntaClaude { perguntas }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decisao {
    Sim,
    Sempre,
    Nao,
}

/// O que a pessoa respondeu num cartão do chat.
#[derive(Clone, Debug, PartialEq)]
pub enum Resposta {
    Decisao(Decisao),
    /// O texto de cada pergunta → a opção escolhida (várias, separadas por vírgula);
    /// ``None`` quando a pessoa não quis responder.
    Respostas(Option<Vec<(String, String)>>),
}

#[derive(Debug)]
pub enum Pedido {
    Permissao(PedidoPermissao),
    Pergunta(PerguntaClaude),
}

/// Texto curto da regra que o CLI sugere guardar, ex.: ``Bash(npm install:*)``.
pub fn descrever_regra(sugestoes: &Value) -> Option<String> {
    for sugestao in sugestoes.as_array().into_iter().flatten() {
        if let Some(regra) = sugestao.get("rules").and_then(Value::as_array).and_then(|r| r.first()) {
            let ferramenta = campo_str(regra, "toolName").unwrap_or("");
            return Some(match campo_str(regra, "ruleContent").filter(|c| !c.is_empty()) {
                Some(conteudo) => format!("{ferramenta}({conteudo})"),
                None => ferramenta.to_string(),
            });
        }
    }
    None
}

// --------------------------------------------------------------------------- mensagens ao app

/// Algo que o agente de uma sessão manda para o app.
#[derive(Debug)]
pub enum Saida {
    Evento(Evento),
    /// A trava interrompeu o turno em andamento.
    Trava(Veredito),
    /// O processo do Claude Code parou de responder.
    Desconectado(String),
    /// Pedido de permissão ou pergunta do Claude: a resposta volta pelo canal.
    Pedido(Pedido, oneshot::Sender<Resposta>),
}

#[derive(Debug)]
pub struct MsgAgente {
    pub chave: String,
    /// Cada conexão de uma sessão tem a sua: o que chega de uma conexão velha é ignorado.
    pub geracao: u64,
    pub saida: Saida,
}

// --------------------------------------------------------------------------- opções

#[derive(Clone, Debug)]
pub struct Opcoes {
    pub cwd: String,
    pub retomar: Option<String>,
    pub modelo: Option<String>,
    pub esforco: Option<String>,
    pub modo: String,
    /// O executável do Claude Code (``claude`` no PATH, ou ``RTC_CLI``).
    pub executavel: String,
    /// Mais um parágrafo para o prompt de sistema (o worktree que o rtc criou).
    pub instrucao: Option<String>,
    /// Pede ao Claude Code a sugestão do próximo pedido (``sugestoes_ligadas``).
    pub sugestoes: bool,
    /// As pastas extras do environment do projeto (``--add-dir``), todas absolutas.
    pub pastas_extras: Vec<String>,
    /// O ``CLAUDE_CONFIG_DIR`` da conta da sessão (``rats_claude::contas``), que também tira do ambiente
    /// as credenciais da máquina. ``None`` tira só a variável: a conta global é o ``~/.claude``,
    /// mesmo com ela herdada.
    pub config_claude: Option<std::path::PathBuf>,
}

/// As sugestões do próximo pedido, a não ser que a pessoa as tenha desligado no Claude Code com
/// ``CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION`` falsa (os valores que o Claude Code lê como falso).
pub fn sugestoes_ligadas() -> bool {
    let valor = std::env::var("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION").unwrap_or_default();
    !matches!(valor.trim().to_lowercase().as_str(), "0" | "false" | "no" | "off")
}

pub fn executavel_padrao() -> String {
    std::env::var("RTC_CLI").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "claude".into())
}

/// Os argumentos do ``claude``, na mesma ordem e com o mesmo sentido que o SDK em Python usa.
///
/// Sem ``--system-prompt``: a sessão usa o system prompt do próprio Claude Code (o preset
/// ``claude_code`` do SDK). O SDK, quando nada é pedido, manda ``--system-prompt ""``, que deixa
/// o Claude sem as instruções do Claude Code.
pub fn argumentos(op: &Opcoes) -> Vec<String> {
    let mut a: Vec<String> = ["--output-format", "stream-json", "--verbose"].map(String::from).to_vec();
    if let Some(m) = &op.modelo {
        a.extend(["--model".into(), m.clone()]);
    }
    a.extend(["--permission-prompt-tool".into(), "stdio".into()]);
    a.extend(["--permission-mode".into(), op.modo.clone()]);
    // Forma com "=": um valor começando com "-" nunca vira outra opção.
    if let Some(r) = &op.retomar {
        a.push(format!("--resume={r}"));
    }
    // Uma vez por pasta, como o SDK: o ``--add-dir`` aceita vários valores, e a opção seguinte
    // (que começa com ``--``) fecha a lista. As pastas são absolutas, e nenhuma vira opção.
    for pasta in op.pastas_extras.iter().filter(|p| p.starts_with('/')) {
        a.extend(["--add-dir".into(), pasta.clone()]);
    }
    // Sem isto, o Claude não sabe em que interface está: o prompt padrão não fala do rtc. É o
    // mesmo flag que o SDK usa para ``systemPrompt.append``. O formato dos links para sessões é o
    // que a conversa torna clicável (``rats_claude::link_sessao``).
    let mut sistema = format!(
        "Esta sessão roda no rtc {VERSAO} (rats-claude), a interface do ecossistema rats em Rust \
         feita pela usuária, que fala com o Claude Code por stream-json. Não é o app de desktop, nem a \
         CLI interativa, nem uma extensão de IDE, nem a web.\n\n\
         Quando a sua resposta no chat citar outra sessão do Claude Code e você souber o id \
         dela, escreva o nome da sessão como um link markdown com o id: \
         [LAUDIA-134](sessao:843d07b1). Bastam os 8 primeiros caracteres do id. O rtc mostra só \
         o nome, e um clique nele abre a sessão. O link só funciona no chat do rtc: em arquivos, \
         commits, PRs, comentários e outras ferramentas, cite a sessão pelo nome e pelo id, sem \
         o link."
    );
    if let Some(extra) = op.instrucao.as_deref().filter(|t| !t.is_empty()) {
        sistema.push_str("\n\n");
        sistema.push_str(extra);
    }
    a.extend(["--append-system-prompt".into(), sistema]);
    a.push("--include-partial-messages".into()); // o texto aparece enquanto o Claude escreve
    // Ao fim de cada turno, um ``prompt_suggestion`` com o pedido que o Claude Code prevê, como o
    // que o app do Claude mostra apagado no campo vazio. Cada sugestão é um pedido ao modelo que
    // ele faz sozinho depois do ``result``, fora de turno, e as camadas 2 e 3 não o veem; ele não
    // o faz quando o limite do plano não está ``allowed`` (nem no ``allowed_warning``, perto do
    // limite), quando o uso extra está em uso ou quando o turno foi cobrado do uso extra. Com
    // "=": o valor da flag é opcional, e um argumento solto depois dela viraria o valor.
    if op.sugestoes {
        a.push("--prompt-suggestions=true".into());
    }
    if let Some(e) = &op.esforco {
        a.extend(["--effort".into(), e.clone()]);
    }
    a.extend(["--input-format".into(), "stream-json".into()]);
    a
}

// --------------------------------------------------------------------------- conexão

type Pendentes = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

struct Nucleo {
    stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    pendentes: Pendentes,
    contador: AtomicU64,
    /// Fechada por nós: o fim do processo não vira "a sessão caiu".
    encerrada: AtomicBool,
    /// Os ``request_id`` dos ``/btw`` em andamento, que a trava de cobrança cancela.
    apartes: Mutex<HashSet<String>>,
    /// A trava disparou nesta conexão: ``/btw`` novo não sai até a autorização.
    travada: AtomicBool,
    autorizado: Arc<AtomicBool>,
}

const APARTE_TRAVADO: &str = "interrompida pela trava de cobrança";
/// O ``/btw`` que a trava segurou antes de sair: o app o trata como o que ele mesmo recusa.
pub const APARTE_NAO_ENVIADO: &str = "não enviada: a trava de cobrança está fechada";
/// Quantos ``/btw`` respondidos vão como contexto, os mais novos: cada um vai inteiro, e numa
/// sessão longa a lista toda pesaria em cada pergunta.
const APARTES_NO_CONTEXTO: usize = 10;

async fn escrever_em(stdin: &mut Option<ChildStdin>, valor: &Value) -> Result<(), String> {
    let mut linha = serde_json::to_string(valor).map_err(|e| e.to_string())?;
    linha.push('\n');
    let stdin = stdin.as_mut().ok_or("a sessão já foi fechada")?;
    stdin.write_all(linha.as_bytes()).await.map_err(|e| format!("não consegui escrever para o Claude Code: {e}"))?;
    stdin.flush().await.map_err(|e| e.to_string())
}

impl Nucleo {
    async fn escrever(&self, valor: &Value) -> Result<(), String> {
        escrever_em(&mut *self.stdin.lock().await, valor).await
    }

    fn novo_id(&self) -> String {
        let n = self.contador.fetch_add(1, Ordering::Relaxed) + 1;
        format!("req_{n}_{:08x}", rand::random::<u32>())
    }

    async fn controle(&self, pedido: Value, tempo: Duration) -> Result<Value, String> {
        let id = self.novo_id();
        let (tx, rx) = oneshot::channel();
        self.pendentes.lock().unwrap().insert(id.clone(), tx);
        let subtipo = campo_str(&pedido, "subtype").unwrap_or("?").to_string();
        if let Err(e) = self.escrever(&json!({"type": "control_request", "request_id": id, "request": pedido})).await {
            self.pendentes.lock().unwrap().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(tempo, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("o Claude Code encerrou a sessão".into()),
            Err(_) => {
                self.pendentes.lock().unwrap().remove(&id);
                Err(format!("o Claude Code não respondeu a tempo ({subtipo})"))
            }
        }
    }

    /// A trava disparou (o leitor já marcou ``travada``): os ``/btw`` em andamento também
    /// passam pelo modelo, e param como o turno. O Claude Code para cada um (como no ``AbortSignal`` de um pedido do SDK), e quem
    /// espera a resposta fica sabendo já. Tudo sob o stdin: um ``/btw`` que ia sair ou já saiu
    /// antes deste cancelamento, ou vê a trava e não sai (``aparte``).
    async fn cancelar_apartes(&self) {
        let mut stdin = self.stdin.lock().await;
        let ids: Vec<String> = self.apartes.lock().unwrap().drain().collect();
        for id in ids {
            let _ = escrever_em(&mut stdin, &json!({"type": "control_cancel_request", "request_id": id})).await;
            if let Some(tx) = self.pendentes.lock().unwrap().remove(&id) {
                let _ = tx.send(Err(APARTE_TRAVADO.to_string()));
            }
        }
    }

    fn falhar_pendentes(&self, erro: &str) {
        for (_, tx) in self.pendentes.lock().unwrap().drain() {
            let _ = tx.send(Err(erro.to_string()));
        }
    }
}

/// Uma sessão do Claude Code aberta: o processo, o canal de controle e o leitor.
pub struct Conexao {
    nucleo: Arc<Nucleo>,
    filho: tokio::sync::Mutex<Option<Child>>,
    leitor: AbortHandle,
    /// A saída de erro do Claude Code vem para cá, e não para o terminal: lá ela escreveria
    /// por cima da tela.
    pub stderr: Arc<Mutex<VecDeque<String>>>,
}

impl std::fmt::Debug for Conexao {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Conexao")
    }
}

/// O que o leitor precisa saber da sessão para a trava de cobrança.
#[derive(Clone)]
pub struct Contexto {
    pub chave: String,
    pub geracao: u64,
    pub cwd: String,
    pub tx: mpsc::UnboundedSender<MsgAgente>,
    /// Cobrança fora da assinatura autorizada nesta sessão (nunca gravada).
    pub autorizado: Arc<AtomicBool>,
}

impl Contexto {
    fn mandar(&self, saida: Saida) {
        let _ = self.tx.send(MsgAgente { chave: self.chave.clone(), geracao: self.geracao, saida });
    }
}

fn ultima_linha(stderr: &Mutex<VecDeque<String>>) -> String {
    stderr.lock().unwrap().iter().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).unwrap_or_default()
}

impl Conexao {
    /// Abre o processo, faz o ``initialize`` e liga o leitor. Devolve a resposta do ``initialize``
    /// (a conta, os comandos e os modelos), que o app usa para a camada 1 da trava.
    pub async fn abrir(op: &Opcoes, ctx: Contexto) -> Result<(Arc<Conexao>, Value), String> {
        let mut cmd = Command::new(&op.executavel);
        cmd.args(argumentos(op))
            .current_dir(&op.cwd)
            .env_remove("CLAUDECODE")
            // Verdadeira, ela faz o Claude Code gerar a sugestão também perto do limite do plano;
            // falsa, ela já desligou as sugestões aqui, que vão sem ``--prompt-suggestions``.
            .env_remove("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION")
            .env("CLAUDE_AGENT_SDK_CLIENT_APP", format!("rtc/{VERSAO}"))
            .env("PWD", &op.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Numa conta que não é a global, uma credencial do ambiente passaria por cima do login
        // da conta (``rats_claude::contas::CREDENCIAIS_DO_AMBIENTE``).
        match &op.config_claude {
            Some(pasta) => {
                cmd.env("CLAUDE_CONFIG_DIR", pasta);
                for v in rats_claude::contas::CREDENCIAIS_DO_AMBIENTE {
                    cmd.env_remove(v);
                }
            }
            None => {
                cmd.env_remove("CLAUDE_CONFIG_DIR");
            }
        }
        // "Text file busy": o executável acabou de ser gravado (uma atualização do Claude Code, ou
        // outro processo que herdou o arquivo aberto por um instante). Passa logo; tenta de novo.
        let mut tentativas = 0;
        let mut filho = loop {
            match cmd.spawn() {
                Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tentativas < 40 => {
                    tentativas += 1;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                // O Linux devolve o mesmo ``ENOENT`` para o executável que falta e para a pasta de
                // trabalho que falta. A pasta some quando a própria sessão remove o worktree onde
                // abriu, e o Claude Code só retoma a sessão de dentro dela.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !Path::new(&op.cwd).is_dir() => {
                    return Err(format!(
                        "a pasta da sessão ({}) não existe mais (o worktree foi removido?), e o Claude Code só retoma a sessão de dentro dela",
                        op.cwd
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(format!("não achei o Claude Code ({}) no PATH", op.executavel));
                }
                Err(e) => return Err(format!("não consegui abrir o Claude Code: {e}")),
                Ok(f) => break f,
            }
        };
        let stdin = filho.stdin.take();
        let stdout = filho.stdout.take().ok_or("sem stdout do Claude Code")?;
        let stderr_pipe = filho.stderr.take();

        let stderr: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::with_capacity(LINHAS_STDERR)));
        if let Some(pipe) = stderr_pipe {
            let destino = stderr.clone();
            tokio::spawn(async move {
                let mut linhas = BufReader::new(pipe).lines();
                while let Ok(Some(linha)) = linhas.next_line().await {
                    let mut d = destino.lock().unwrap();
                    if d.len() == LINHAS_STDERR {
                        d.pop_front();
                    }
                    d.push_back(linha);
                }
            });
        }

        let nucleo = Arc::new(Nucleo {
            stdin: tokio::sync::Mutex::new(stdin),
            pendentes: Arc::new(Mutex::new(HashMap::new())),
            contador: AtomicU64::new(0),
            encerrada: AtomicBool::new(false),
            apartes: Mutex::new(HashSet::new()),
            travada: AtomicBool::new(false),
            autorizado: ctx.autorizado.clone(),
        });
        let leitor = tokio::spawn(ler(BufReader::new(stdout), nucleo.clone(), ctx)).abort_handle();
        let conexao = Arc::new(Conexao { nucleo, filho: tokio::sync::Mutex::new(Some(filho)), leitor, stderr });

        match conexao.nucleo.controle(json!({"subtype": "initialize", "hooks": null}), TEMPO_CONTROLE).await {
            Ok(info) => {
                // Sem isto o Claude Code manda o pensamento vazio; com "summarized" vem o resumo
                // que a API gera. Só muda como ele aparece: o orçamento de pensamento fica como está.
                let pensamento = json!({"subtype": "set_max_thinking_tokens", "thinking_display": "summarized"});
                let _ = conexao.nucleo.controle(pensamento, TEMPO_CONTROLE).await;
                Ok((conexao, info))
            }
            Err(erro) => {
                // O processo já nasceu: fecha antes de sair, senão ele fica órfão.
                conexao.encerrar().await;
                let ultima = ultima_linha(&conexao.stderr);
                Err(if ultima.is_empty() { erro } else { format!("{erro} · {ultima}") })
            }
        }
    }

    /// Manda a mensagem e volta; a resposta chega pelo leitor.
    ///
    /// Com imagens, a mensagem vai com blocos de imagem antes do texto, como a API espera.
    pub async fn enviar(&self, texto: &str, imagens: &[Imagem]) -> Result<(), String> {
        let conteudo = if imagens.is_empty() {
            Value::String(texto.to_string())
        } else {
            let mut blocos: Vec<Value> = imagens.iter().map(Imagem::bloco).collect();
            blocos.push(json!({"type": "text", "text": texto}));
            Value::Array(blocos)
        };
        self.nucleo
            .escrever(&json!({
                "type": "user",
                "message": {"role": "user", "content": conteudo},
                "parent_tool_use_id": null,
                "session_id": "default",
            }))
            .await
    }

    /// Uma pergunta à parte (``/btw``): o Claude responde com o que já está na conversa, sem
    /// interromper o turno, e nem a pergunta nem a resposta entram no histórico da sessão.
    /// ``anteriores`` são os apartes já respondidos, que o Claude Code dá ao modelo como
    /// contexto, como o ``history`` do ``askSideQuestion`` do SDK. ``None`` quando o Claude Code
    /// não tem resposta. ``escrita`` avisa quando a pergunta saiu para o Claude Code (ou
    /// desistiu de sair): o envio seguinte da sessão espera esse aviso, para não passar na frente.
    ///
    /// Quem confere a trava de cobrança antes é o app: a conta (camada 1, ao conectar) e os
    /// limites do plano que ele já conhece. A camada 2 só vê o ``init`` dos turnos, e um aparte
    /// fora de um turno não tem ``init``. Se a trava disparar no meio, o leitor cancela o aparte
    /// junto com o turno. Sem resposta a tempo, o app cancela o pedido, para o
    /// Claude Code não seguir gastando com uma resposta que ninguém vai ver.
    pub async fn aparte(&self, pergunta: &str, anteriores: &[(String, String)], escrita: oneshot::Sender<()>) -> Result<Option<String>, String> {
        let mut pedido = json!({"subtype": "side_question", "question": pergunta});
        let anteriores = &anteriores[anteriores.len().saturating_sub(APARTES_NO_CONTEXTO)..];
        if !anteriores.is_empty() {
            pedido["history"] = anteriores.iter().map(|(p, r)| json!({"question": p, "response": r})).collect();
        }
        let n = &self.nucleo;
        let id = n.novo_id();
        let (tx, rx) = oneshot::channel();
        n.pendentes.lock().unwrap().insert(id.clone(), tx);
        {
            let mut stdin = n.stdin.lock().await;
            // A trava e o envio se olham sob o stdin: ver ``cancelar_apartes``.
            let erro = if n.travada.load(Ordering::SeqCst) && !n.autorizado.load(Ordering::SeqCst) {
                Some(APARTE_NAO_ENVIADO.to_string())
            } else {
                n.apartes.lock().unwrap().insert(id.clone());
                escrever_em(&mut stdin, &json!({"type": "control_request", "request_id": id, "request": pedido})).await.err()
            };
            drop(stdin);
            let _ = escrita.send(());
            if let Some(erro) = erro {
                n.pendentes.lock().unwrap().remove(&id);
                n.apartes.lock().unwrap().remove(&id);
                return Err(erro);
            }
        }
        let r = match tokio::time::timeout(TEMPO_APARTE, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("o Claude Code encerrou a sessão".into()),
            Err(_) => {
                // Ninguém vai ver a resposta: o Claude Code para de gastar com ela.
                n.pendentes.lock().unwrap().remove(&id);
                if n.apartes.lock().unwrap().remove(&id) {
                    let _ = n.escrever(&json!({"type": "control_cancel_request", "request_id": id})).await;
                }
                Err("o Claude Code não respondeu a tempo".into())
            }
        };
        n.apartes.lock().unwrap().remove(&id);
        let r = r?;
        let texto = r.get("response").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).map(str::to_string);
        // ``synthetic``: o texto é do próprio Claude Code (um erro, um aviso), e não do modelo.
        // Ele não vale como resposta, nem como contexto do próximo.
        if r.get("synthetic").map(verdadeiro).unwrap_or(false) {
            return Err(texto.unwrap_or_else(|| "o Claude Code não teve resposta".into()));
        }
        Ok(texto)
    }

    pub async fn interromper(&self) -> Result<(), String> {
        self.nucleo.controle(json!({"subtype": "interrupt"}), TEMPO_CONTROLE).await.map(|_| ())
    }

    /// Para uma tarefa em segundo plano; o fim chega depois pelo leitor, como qualquer fim.
    pub async fn parar_tarefa(&self, tarefa_id: &str) -> Result<(), String> {
        self.nucleo.controle(json!({"subtype": "stop_task", "task_id": tarefa_id}), TEMPO_CONTROLE).await.map(|_| ())
    }

    pub async fn contexto(&self) -> Option<Value> {
        self.nucleo.controle(json!({"subtype": "get_context_usage"}), TEMPO_CONTROLE).await.ok()
    }

    /// O uso do plano (as janelas de 5h e da semana), como o ``/usage`` mostra. Não fala com o
    /// modelo: o Claude Code lê o uso da conta no claude.ai. ``skip_behaviors`` pula a leitura das
    /// sessões da máquina, que o painel não usa, e ``detached`` deixa a próxima mensagem sair sem
    /// esperar esta resposta. O ``detached`` só vale no Claude Code que lista a capacidade
    /// ``get_usage_detached_v1`` no ``initialize``, e por isso o app só pede o uso a ele.
    pub async fn uso_plano(&self) -> Option<Value> {
        let pedido = json!({"subtype": "get_usage", "skip_behaviors": true, "detached": true});
        self.nucleo.controle(pedido, TEMPO_CONTROLE).await.ok()
    }

    pub async fn trocar_modelo(&self, modelo: Option<&str>) -> Result<(), String> {
        self.nucleo.controle(json!({"subtype": "set_model", "model": modelo}), TEMPO_CONTROLE).await.map(|_| ())
    }

    /// Troca o esforço com a sessão aberta pelo ``apply_flag_settings`` com ``effortLevel``
    /// (o mesmo que o /effort usa). Vale só para esta sessão: não grava nas configurações.
    pub async fn trocar_esforco(&self, esforco: Option<&str>) -> Result<(), String> {
        self.nucleo
            .controle(json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": esforco}}), TEMPO_CONTROLE)
            .await
            .map(|_| ())
    }

    pub async fn trocar_modo(&self, modo: &str) -> Result<(), String> {
        self.nucleo.controle(json!({"subtype": "set_permission_mode", "mode": modo}), TEMPO_CONTROLE).await.map(|_| ())
    }

    /// Fecha a entrada, espera o processo sair e, se ele demorar, encerra à força.
    pub async fn encerrar(&self) {
        self.nucleo.encerrada.store(true, Ordering::SeqCst);
        if let Some(mut stdin) = self.nucleo.stdin.lock().await.take() {
            let _ = stdin.shutdown().await;
        }
        let filho = self.filho.lock().await.take();
        if let Some(mut filho) = filho {
            if tokio::time::timeout(Duration::from_secs(3), filho.wait()).await.is_err() {
                if let Some(pid) = filho.id() {
                    // SAFETY: kill(2) com um pid nosso; o pior caso é ESRCH.
                    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
                }
                if tokio::time::timeout(Duration::from_secs(2), filho.wait()).await.is_err() {
                    let _ = filho.kill().await;
                }
            }
        }
        self.leitor.abort();
        self.nucleo.falhar_pendentes("a sessão foi fechada");
    }
}

// --------------------------------------------------------------------------- leitor

async fn ler<R: tokio::io::AsyncBufRead + Unpin>(entrada: R, nucleo: Arc<Nucleo>, ctx: Contexto) {
    let mut linhas = entrada.lines();
    let mut tradutor = Tradutor::new(Some(&ctx.cwd));
    let mut turno_travado = false;
    let mut em_voo: HashMap<String, AbortHandle> = HashMap::new();
    let motivo = loop {
        let linha = match linhas.next_line().await {
            Ok(Some(l)) => l,
            Ok(None) => break "o Claude Code encerrou a sessão".to_string(),
            Err(e) => break e.to_string(),
        };
        let Ok(msg) = serde_json::from_str::<Value>(linha.trim()) else { continue };
        match campo_str(&msg, "type") {
            Some("control_response") => {
                let resposta = msg.get("response").cloned().unwrap_or(Value::Null);
                let id = campo_str(&resposta, "request_id").unwrap_or("").to_string();
                if let Some(tx) = nucleo.pendentes.lock().unwrap().remove(&id) {
                    let r = if campo_str(&resposta, "subtype") == Some("error") {
                        Err(resposta.get("error").map(texto_json).unwrap_or_else(|| "erro desconhecido".into()))
                    } else {
                        Ok(resposta.get("response").cloned().filter(Value::is_object).unwrap_or(json!({})))
                    };
                    let _ = tx.send(r);
                }
            }
            Some("control_request") => {
                em_voo.retain(|_, h| !h.is_finished());
                let id = campo_str(&msg, "request_id").unwrap_or("").to_string();
                let tarefa = tokio::spawn(responder(msg, nucleo.clone(), ctx.clone())).abort_handle();
                em_voo.insert(id, tarefa);
            }
            Some("control_cancel_request") => {
                // O CLI desistiu do pedido: não responde mais.
                if let Some(h) = campo_str(&msg, "request_id").and_then(|id| em_voo.remove(id)) {
                    h.abort();
                }
            }
            _ => {
                for evento in tradutor.traduzir(&msg) {
                    // A sugestão que já estava sendo gerada quando a trava disparou não chega à
                    // sessão travada: o Enter a mandaria.
                    if matches!(evento, Evento::Sugestao(_)) && nucleo.travada.load(Ordering::SeqCst) && !ctx.autorizado.load(Ordering::SeqCst) {
                        continue;
                    }
                    if !ctx.autorizado.load(Ordering::SeqCst) && !turno_travado {
                        if let Some(bloqueio) = checar(&evento) {
                            turno_travado = true;
                            // Já aqui, e não na tarefa: um ``/btw`` que pegue o stdin depois deste
                            // ponto não sai.
                            nucleo.travada.store(true, Ordering::SeqCst);
                            // Não espera aqui: a resposta do interrupt chega por este mesmo leitor.
                            let n = nucleo.clone();
                            tokio::spawn(async move {
                                n.cancelar_apartes().await;
                                let _ = n.controle(json!({"subtype": "interrupt"}), TEMPO_CONTROLE).await;
                            });
                            ctx.mandar(Saida::Trava(bloqueio));
                        }
                    }
                    if matches!(evento, Evento::FimTurno { .. }) {
                        turno_travado = false;
                    }
                    ctx.mandar(Saida::Evento(evento));
                }
            }
        }
    };
    for (_, h) in em_voo {
        h.abort();
    }
    nucleo.falhar_pendentes(&motivo);
    if !nucleo.encerrada.load(Ordering::SeqCst) {
        ctx.mandar(Saida::Desconectado(motivo));
    }
}

fn checar(evento: &Evento) -> Option<Veredito> {
    match evento {
        // Camada 2: a credencial do turno.
        Evento::Iniciado { origem_chave, .. } => avaliar_inicio(origem_chave.as_deref()),
        // Camada 3: o plano estourou e o uso extra entrou.
        Evento::LimiteUso(l) => avaliar_limite(&l.status, l.usando_extra, l.status_extra.as_deref(), Some(&l.tipo)),
        _ => None,
    }
}

/// Responde um ``control_request`` do CLI. Só o ``can_use_tool`` é esperado: o rtc não
/// registra hooks nem servidores MCP próprios.
async fn responder(msg: Value, nucleo: Arc<Nucleo>, ctx: Contexto) {
    let id = campo_str(&msg, "request_id").unwrap_or("").to_string();
    let pedido = msg.get("request").cloned().unwrap_or(Value::Null);
    let resultado = match campo_str(&pedido, "subtype") {
        Some("can_use_tool") => pode_usar(&pedido, &ctx).await,
        Some(outro) => Err(format!("pedido de controle sem suporte: {outro}")),
        None => Err("pedido de controle sem tipo".into()),
    };
    let resposta = match resultado {
        Ok(dados) => json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": dados}}),
        Err(erro) => json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": erro}}),
    };
    let _ = nucleo.escrever(&resposta).await;
}

async fn pode_usar(pedido: &Value, ctx: &Contexto) -> Result<Value, String> {
    let nome = campo_str(pedido, "tool_name").unwrap_or("").to_string();
    let entrada = pedido.get("input").cloned().unwrap_or(json!({}));
    let sugestoes = pedido.get("permission_suggestions").cloned().unwrap_or(Value::Null);

    if nome == "AskUserQuestion" {
        // As perguntas do Claude viram um seletor no chat; as respostas voltam na entrada da ferramenta.
        let perguntas = ler_perguntas(&entrada);
        if perguntas.perguntas.is_empty() {
            return Ok(json!({"behavior": "deny", "message": "Pergunta sem texto."}));
        }
        let (tx, rx) = oneshot::channel();
        ctx.mandar(Saida::Pedido(Pedido::Pergunta(perguntas), tx));
        return Ok(match rx.await {
            Ok(Resposta::Respostas(Some(respostas))) => {
                let mut nova = entrada.clone();
                let mapa: serde_json::Map<String, Value> = respostas.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
                if let Some(o) = nova.as_object_mut() {
                    o.insert("answers".into(), Value::Object(mapa));
                }
                json!({"behavior": "allow", "updatedInput": nova})
            }
            _ => json!({
                "behavior": "deny",
                "message": "A pessoa preferiu não responder. Siga sem a resposta ou pergunte de outro jeito no texto.",
            }),
        });
    }

    let texto_de = |chave: &str| campo_str(pedido, chave).filter(|s| !s.is_empty()).map(str::to_string);
    let p = PedidoPermissao {
        ferramenta: nome.clone(),
        rotulo: rotulo_ferramenta(&nome),
        alvo: alvo_ferramenta(&nome, &entrada, Some(&ctx.cwd)),
        titulo: texto_de("title").unwrap_or_else(|| format!("O Claude quer usar {nome}")),
        descricao: texto_de("description").or_else(|| texto_de("decision_reason")).unwrap_or_default(),
        regra: descrever_regra(&sugestoes),
    };
    let (tx, rx) = oneshot::channel();
    ctx.mandar(Saida::Pedido(Pedido::Permissao(p), tx));
    Ok(match rx.await {
        Ok(Resposta::Decisao(Decisao::Sim)) => json!({"behavior": "allow", "updatedInput": entrada}),
        Ok(Resposta::Decisao(Decisao::Sempre)) => {
            let mut r = json!({"behavior": "allow", "updatedInput": entrada});
            if sugestoes.as_array().map(|s| !s.is_empty()).unwrap_or(false) {
                r["updatedPermissions"] = sugestoes;
            }
            r
        }
        _ => json!({
            "behavior": "deny",
            "message": "O usuário recusou este uso. Pare e espere a próxima instrução dele.",
            "interrupt": true,
        }),
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn argumentos_como_o_sdk() {
        let op = Opcoes {
            cwd: "/p".into(),
            retomar: Some("-x".into()),
            modelo: Some("opus".into()),
            esforco: Some("high".into()),
            modo: "default".into(),
            executavel: "claude".into(),
            instrucao: None,
            sugestoes: true,
            pastas_extras: vec![],
            config_claude: None,
        };
        let a = argumentos(&op);
        assert_eq!(&a[..3], &["--output-format", "stream-json", "--verbose"]);
        assert!(!a.iter().any(|x| x.starts_with("--system-prompt")));
        let i = a.iter().position(|x| x == "--append-system-prompt").expect("sem --append-system-prompt");
        assert!(a[i + 1].contains("rtc") && a[i + 1].contains(VERSAO));
        // O formato dos links que a conversa abre.
        assert!(a[i + 1].contains("](sessao:843d07b1)"));
        assert_eq!(rats_claude::link_sessao::destino("sessao:843d07b1").as_deref(), Some("843d07b1"));
        assert!(a.contains(&"--resume=-x".to_string()));
        assert!(a.windows(2).any(|w| w == ["--permission-prompt-tool", "stdio"]));
        assert!(a.windows(2).any(|w| w == ["--effort", "high"]));
        assert!(a.contains(&"--prompt-suggestions=true".to_string()));
        // A pessoa que desligou as sugestões no Claude Code não as ganha aqui.
        let sem = argumentos(&Opcoes { sugestoes: false, ..op.clone() });
        assert!(!sem.iter().any(|x| x.starts_with("--prompt-suggestions")));
        assert_eq!(a.last().unwrap(), "stream-json");
        // O parágrafo do worktree vai no mesmo --append-system-prompt, depois do do rtc.
        let com = argumentos(&Opcoes { instrucao: Some("worktree /p-1".into()), ..op.clone() });
        let j = com.iter().position(|x| x == "--append-system-prompt").unwrap();
        assert!(com[j + 1].contains("rtc") && com[j + 1].ends_with("\n\nworktree /p-1"));
        assert_eq!(com.iter().filter(|x| *x == "--append-system-prompt").count(), 1);
        // As pastas extras do environment, uma por ``--add-dir``; a que não é absoluta não entra.
        assert!(!com.contains(&"--add-dir".to_string()));
        let extras = argumentos(&Opcoes { pastas_extras: vec!["/a front".into(), "-x".into(), "/b".into()], ..op });
        let k = extras.iter().position(|x| x == "--add-dir").unwrap();
        assert_eq!(&extras[k..k + 5], &["--add-dir", "/a front", "--add-dir", "/b", "--append-system-prompt"]);
    }

    #[test]
    fn regra_e_perguntas() {
        let s = json!([{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "npm install:*"}]}]);
        assert_eq!(descrever_regra(&s).as_deref(), Some("Bash(npm install:*)"));
        assert_eq!(descrever_regra(&json!([{"rules": [{"toolName": "WebFetch"}]}])).as_deref(), Some("WebFetch"));
        assert_eq!(descrever_regra(&Value::Null), None);
        let p = ler_perguntas(&json!({"questions": [
            {"question": "Qual?", "header": "H", "options": [{"label": "A", "description": "a"}, {"label": ""}], "multiSelect": true},
            {"question": ""}
        ]}));
        assert_eq!(p.perguntas.len(), 1);
        assert_eq!(p.perguntas[0].opcoes, vec![("A".to_string(), "a".to_string())]);
        assert!(p.perguntas[0].multipla);
    }

    /// Um "claude" de mentira em shell: responde o initialize, devolve um turno e pede permissão.
    fn cli_falso(dir: &std::path::Path) -> String {
        let script = dir.join("claude-falso.sh");
        std::fs::write(
            &script,
            r#"#!/bin/sh
read linha
id=$(printf '%s' "$linha" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"account":{"apiProvider":"firstParty","subscriptionType":"max"},"commands":[{"name":"compact"}]}}}\n' "$id"
read linha
case "$linha" in *set_max_thinking_tokens*'"thinking_display":"summarized"'*) ;; *) exit 1;; esac
id=$(printf '%s' "$linha" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s"}}\n' "$id"
read linha
printf '{"type":"system","subtype":"init","session_id":"abc","model":"m","mcp_servers":[],"tools":[]}\n'
printf '{"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}\n'
read resposta
case "$resposta" in *'"behavior":"allow"'*) ok=sim;; *) ok=nao;; esac
printf '{"type":"assistant","message":{"content":[{"type":"text","text":"permitido=%s"}]}}\n' "$ok"
printf '{"type":"result","session_id":"abc","is_error":false,"usage":{}}\n'
read fim
"#,
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn conversa_com_cli_falso() {
        let dir = tempfile::tempdir().unwrap();
        let op = Opcoes {
            cwd: dir.path().to_string_lossy().into_owned(),
            retomar: None,
            modelo: None,
            esforco: None,
            modo: "default".into(),
            executavel: cli_falso(dir.path()),
            instrucao: None,
            sugestoes: true,
            pastas_extras: vec![],
            config_claude: None,
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctx = Contexto { chave: "s1".into(), geracao: 1, cwd: op.cwd.clone(), tx, autorizado: Arc::new(AtomicBool::new(false)) };
        let (conexao, info) = Conexao::abrir(&op, ctx).await.unwrap();
        assert!(rats_claude::cobranca::avaliar_conta(Some(&info)).liberado);
        conexao.enviar("oi", &[]).await.unwrap();
        let mut textos = Vec::new();
        while let Some(m) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap() {
            match m.saida {
                Saida::Pedido(Pedido::Permissao(p), resp) => {
                    assert_eq!(p.rotulo, "BASH");
                    assert_eq!(p.alvo, "ls");
                    resp.send(Resposta::Decisao(Decisao::Sim)).unwrap();
                }
                Saida::Evento(Evento::TextoClaude { texto, .. }) => textos.push(texto),
                Saida::Evento(Evento::FimTurno { .. }) => break,
                _ => {}
            }
        }
        assert_eq!(textos, vec!["permitido=sim"]);
        conexao.encerrar().await;
    }

    /// O ``ENOENT`` do ``spawn`` vem da pasta que sumiu ou do executável que falta, e a mensagem
    /// diz qual dos dois.
    #[tokio::test]
    async fn pasta_que_sumiu_nao_e_o_claude_fora_do_path() {
        let dir = tempfile::tempdir().unwrap();
        let abrir = |cwd: String, executavel: String| async move {
            let op = Opcoes {
                cwd,
                retomar: Some("abc".into()),
                modelo: None,
                esforco: None,
                modo: "default".into(),
                executavel,
                instrucao: None,
                sugestoes: true,
                pastas_extras: vec![],
                config_claude: None,
            };
            let (tx, _rx) = mpsc::unbounded_channel();
            let ctx = Contexto { chave: "s1".into(), geracao: 1, cwd: op.cwd.clone(), tx, autorizado: Arc::new(AtomicBool::new(false)) };
            Conexao::abrir(&op, ctx).await.map(|_| ()).unwrap_err()
        };
        let sumiu = dir.path().join("worktree-removido").to_string_lossy().into_owned();
        let erro = abrir(sumiu.clone(), cli_falso(dir.path())).await;
        assert!(erro.contains(&format!("a pasta da sessão ({sumiu}) não existe mais")), "{erro}");
        let erro = abrir(dir.path().to_string_lossy().into_owned(), "rtc-claude-que-nao-existe".into()).await;
        assert_eq!(erro, "não achei o Claude Code (rtc-claude-que-nao-existe) no PATH");
    }
}
