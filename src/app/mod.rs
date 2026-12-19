//! O app: as sessões abertas, o que chega dos agentes e o que a pessoa faz na tela.

pub mod contas;
pub mod conversa;
pub mod desenho;
pub mod diagramas;
pub mod editor;
pub mod environment_novo;
pub mod imagem;
pub mod markdown;
pub mod painel_diff;
pub mod painel_terminal;
pub mod pr_sessao;
pub mod selecao;
pub mod seletor_temas;
pub mod teclas;
pub mod texto;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rats_claude::anexos::{self, Imagem};
use rats_claude::imagens::ImagemTela;
use rats_claude::arquivos::{self, Arquivo};
use rats_claude::cobranca::{Veredito, avaliar_conta, avaliar_limite};
use rats_claude::modelo::{
    CAPACIDADE_USO_DESTACADO, Comando, ESFORCOS, EntradaSessao, Evento, InfoSessao, LimiteUso, Medida, ModeloDisponivel, SessaoNoApp,
    SessaoRegistrada, TarefaViva, Tradutor, Uso, UsoPlanoLido, achar_modelo, ajustar_esforco, aplicar_rotulos, com_comandos_do_app, filtrar_comandos,
    ler_comandos, ler_modelos, ler_uso_plano, medida_atual, modelos_reserva, montar_lista, nome_esforco, nome_modelo, pergunta_aparte,
    tem_capacidade,
};
use rats_claude::environments::{self, Rotulo};
use rats_claude::link_sessao::{self, Achado};
use rats_claude::projetos::{self, Projetos};
use rats_claude::sessoes::{ListaSessoesEmCache, MensagemSessao};
use rats_claude::tema::{Matizes, Paleta};
use rats_claude::ambiente::{self, InfoGit};
use rats_claude::worktree::{self, Preparado};
use rats_claude::{avisos, historico as hist, pastas, preferencias as prefs, registro, sessoes};
use ratatui::layout::Rect;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

use crate::agente::{self, APARTE_NAO_ENVIADO, Conexao, Contexto, MODOS, MODO_INICIAL, MsgAgente, nome_modo, Opcoes, Pedido, Saida};
use conversa::{CartaoAssumir, CartaoCobranca, CartaoPedido, CartaoPergunta, Conversa, Item, RespostaAparte};
use editor::Editor;

pub const DICA_PROMPT: &str = "enter envia · ctrl+j ou \\ enter quebra linha · / comandos · @ arquivos";
pub const DICA_SUGESTAO: &str = "tab ou → põem a sugestão no prompt · enter a envia · digite para escrever outra coisa";
/// A da sugestão que é um comando ou que saiu cortada: o Enter só a põe no prompt.
pub const DICA_SUGESTAO_PREENCHE: &str = "tab, → ou enter põem a sugestão no prompt · digite para escrever outra coisa";
pub const DICA_MENU: &str = "↑↓ escolhe · tab completa · enter usa · esc fecha";
pub const DICA_ARQUIVOS: &str = "↑↓ escolhe · tab ou enter completa · esc fecha";
pub const DICA_PASTAS: &str = "digite para filtrar ou um caminho (~/…) · ↑↓ escolhe · tab completa · enter abre · esc fecha";
pub const DICA_ENVIRONMENT: &str = "↑↓ campo · tab completa a pasta · ←→ cor · enter cria · esc fecha";
pub const DICA_BUSCA: &str = "busca no histórico: digite para filtrar · ↑↓ ou ctrl+r escolhe · enter usa · esc cancela";
pub const DICA_BUSCA_VAZIA: &str = "busca no histórico: nada com esse texto · esc cancela";
const IDADE_MAXIMA_INDICE: Duration = Duration::from_secs(60);
/// Quanto tempo uma sessão fica parada com o processo do Claude Code aberto.
const HIBERNAR_APOS: Duration = Duration::from_secs(30 * 60);
/// Quanto um processo espera os environments (``conectar``) antes de abrir sem eles: a leitura
/// roda o git e olha o disco, e um ponto de montagem parado não pode segurar a sessão.
const PRAZO_ENVIRONMENTS: Duration = Duration::from_secs(5);
/// As ferramentas do Claude Code que trocam o modo de permissão no meio do turno.
const FERRAMENTAS_QUE_TROCAM_MODO: [&str; 2] = ["EnterPlanMode", "ExitPlanMode"];
/// Os comandos do Claude Code que mudam o que só vive no processo: as pastas a mais do
/// ``/add-dir`` e os servidores ligados ou desligados no ``/mcp``.
const COMANDOS_DE_SESSAO: [&str; 2] = ["/add-dir", "/mcp"];
/// As ferramentas cujo resultado muda o que o processo da sessão segura: o que ele agendou, o modo
/// de permissão e a pasta.
const FERRAMENTAS_VIGIADAS: [&str; 6] = ["ScheduleWakeup", "CronCreate", "EnterPlanMode", "ExitPlanMode", "EnterWorktree", "ExitWorktree"];
/// As ferramentas do Claude Code que agendam trabalho dentro do processo.
const FERRAMENTAS_QUE_AGENDAM: [&str; 2] = ["ScheduleWakeup", "CronCreate"];
/// O intervalo mínimo entre dois ``malloc_trim`` (veja ``memoria``).
const DEVOLVER_MEMORIA_A_CADA: Duration = Duration::from_secs(10);
const LIMITE_LISTA: usize = 60;
/// Um aviso de limite sem a hora de renovar vale pela janela mais curta do plano, desde que
/// chegou: para sempre, ele seguraria o ``/btw`` (ou a sessão) depois de o plano renovar.
const VALIDADE_SEM_RENOVAR_MS: i64 = 5 * 3600 * 1000;
/// O fim de turno pede de novo o uso do plano, mas não mais que uma vez neste intervalo.
const USO_PLANO_A_CADA: Duration = Duration::from_secs(30);
/// Quantos pedidos de uso do plano seguidos podem falhar antes de o app parar de tentar sozinho.
const USO_PLANO_TENTATIVAS: u32 = 3;

// --------------------------------------------------------------------------- mensagens

/// O que chega das tarefas em segundo plano (leitura de disco, conexão, área de transferência…).
pub enum Msg {
    /// O ``claude auth status`` da conta ``nome`` respondeu (``None``: não deu para saber).
    StatusConta { nome: String, status: Option<rats_claude::contas::Status> },
    /// A conta nova foi criada (com o nome dela), ou o motivo de não ter sido.
    ContaCriada { res: Result<String, String> },
    Conectou { chave: String, geracao: u64, res: Result<(Arc<Conexao>, Value), String> },
    Contexto { chave: String, valor: Value },
    /// A resposta do ``get_usage`` número ``seq``, que a conexão ``geracao`` da sessão ``chave``
    /// respondeu e que saiu em ``pedido_ms``: a porcentagem das janelas do plano, ou ``None``
    /// quando o pedido falhou.
    UsoPlano { chave: String, geracao: u64, seq: u64, pedido_ms: i64, valor: Option<Value> },
    Lista {
        em_disco: Vec<InfoSessao>,
        registro: HashMap<String, SessaoRegistrada>,
        projetos: HashMap<String, String>,
        existem: HashSet<String>,
        rotulos: HashMap<String, Rotulo>,
        /// Os ids de todas as sessões do disco, em ordem (as da lista são só as recentes).
        ids: Vec<String>,
        /// As sessões de ``em_disco`` que só estão nela por causa do código da pesquisa.
        da_pesquisa: HashSet<String>,
        /// Os códigos da pesquisa com que a lista foi montada.
        codigos: Vec<String>,
        /// A ``App::versao_envs`` de quando a lista foi pedida.
        versao_envs: u64,
    },
    /// Os environments, lidos antes da lista (``pedir_environments``), e o projeto das pastas das
    /// sessões abertas; ``None`` quando a leitura falhou.
    Environments { lidos: Option<(HashMap<String, String>, HashMap<String, Rotulo>)>, versao_envs: u64, pedido: u64 },
    /// O processo da sessão ``chave`` esperou os environments o ``PRAZO_ENVIRONMENTS``, na espera
    /// da ``geracao`` dela que começou o prazo.
    PrazoEnvironments { chave: String, geracao: u64 },
    Historico { chave: String, mensagens: Vec<MensagemSessao>, janela: Option<Option<String>>, erro: Option<String> },
    Indice { cwd: String, arquivos: Vec<String> },
    /// O git de cada pasta das sessões abertas; ``None`` fora de um repositório.
    Git(HashMap<String, Option<InfoGit>>),
    Colado { chave: String, dados: Option<Vec<u8>>, texto: Option<String> },
    /// O texto da área de transferência, para a pesquisa da lista (veja
    /// [`TextoDaAreaDeTransferencia`]). ``limpeza`` é o ``limpezas_busca`` de quando o ctrl+v saiu.
    ColadoNaBusca { texto: Result<Option<String>, String>, limpeza: u64 },
    /// O texto do ctrl+v na caixa do environment novo, para o ``campo`` em que o cursor estava.
    ColadoNoEnvironment { texto: Result<Option<String>, String>, campo: environment_novo::CampoEnv, caixa: u64 },
    /// O environment do rtc que o ``E`` apagou em segundo plano: se ele ainda estava no arquivo.
    EnvironmentApagado { projeto: String, rotulo: Rotulo, res: Result<bool, String> },
    /// O environment novo do ``pedido``, criado em segundo plano: o projeto, ou o motivo da recusa.
    EnvironmentCriado { pedido: u64, env: environments::Environment, res: Result<String, String> },
    ImagemPronta { chave: String, res: Result<Imagem, String> },
    /// O ``mmdc`` acabou o diagrama ``chave``: o PNG no cache, ou o motivo da falha.
    Diagrama { chave: String, res: Result<PathBuf, String> },
    /// O diagrama ``chave`` esperava a vez nas cores de uma paleta que já saiu, e não rodou.
    DiagramaDescartado { chave: String },
    ErroEnvio { chave: String, erro: String },
    /// A resposta do ``/btw`` ``id`` da sessão ``chave``, perguntado sobre a conversa
    /// ``session_id`` (``None`` quando o Claude não tem resposta).
    Aparte { chave: String, id: u64, session_id: Option<String>, pergunta: String, res: Result<Option<String>, String> },
    TarefaNaoParou { chave: String, id: String, erro: String },
    /// O worktree da sessão ficou pronto (ou não): ``None`` quando a pasta não é um clone.
    Worktree { chave: String, res: Result<Option<Preparado>, String> },
    Notificar(String, Sev),
    /// Você clicou na notificação que a sessão ``chave`` mandou.
    NotificacaoClicada { chave: String },
    /// O diff que o painel pediu (``None`` fora de um repositório).
    Diff { chave: String, geracao: u64, res: Result<Option<rats_claude::diff::DiffSessao>, String> },
    /// O terminal de uma sessão mudou, tocou o sino ou saiu.
    Terminal { chave: String, id: u64, aviso: rats_claude::terminal::Aviso },
    /// O texto da área de transferência que o terminal pediu (``Shift+Insert``).
    ColadoNoTerminal { chave: String, texto: Option<String> },
    /// O PR da branch de uma pasta, lido pelo ``gh`` (``None`` quando a branch não tem PR).
    Pr { pasta: String, branch: String, res: Result<Option<rats_claude::pr::InfoPr>, String> },
    /// O worktree de uma sessão saiu (ou não) depois do merge.
    WorktreeRemovido { chave: String, res: Result<rats_claude::worktree::Removido, String> },
    /// O transcript da sessão parada tem conversa que o ``--resume`` ache (``retomavel``).
    Medido { chave: String, geracao: u64, retomavel: bool },
    /// O processo que a sessão parada soltou (``soltar``) saiu; ``chave_saida`` é a chave dele em
    /// ``App::saindo``.
    Soltou { chave: String, geracao: u64, chave_saida: String },
    /// O transcript da sessão que soltou o processo tinha ``lidas`` mensagens na conversa depois de
    /// o processo sair (``None`` quando não deu para ler).
    Contado { chave: String, geracao: u64, lidas: Option<usize> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sev {
    Info,
    Aviso,
    Erro,
}

pub struct Toast {
    pub texto: String,
    pub sev: Sev,
    pub ate: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foco {
    Prompt,
    Sessoes,
    /// Um cartão da conversa aberta (o índice do item).
    Cartao(usize),
    Fundo,
    Seletor,
    /// O seletor de pasta da sessão nova (F7).
    Pastas,
    /// A pesquisa da lista de sessões.
    Busca,
    /// O painel de diff (``^d``).
    Diff,
    /// O terminal da sessão (``^```): as teclas vão para o shell.
    Terminal,
}

/// Onde um clique cai.
#[derive(Clone, Debug, PartialEq)]
pub enum Alvo {
    /// Uma linha da tela de contas: a conta, ou, depois da última, a da conta nova.
    Conta(usize),
    /// Um campo da caixa da conta nova.
    CampoConta(contas::CampoConta),
    /// O botão que cria a conta nova.
    CriarConta,
    Fileira(String),
    Conversa(conversa::AlvoConversa),
    Prompt,
    Fundo(usize),
    Seletor(usize),
    Menu(usize),
    /// Uma pasta do seletor de pasta; a posição depois da última é a linha "+ novo environment".
    Pasta(usize),
    /// Um campo da caixa do environment novo.
    CampoEnv(environment_novo::CampoEnv),
    /// O botão que cria o environment novo.
    CriarEnv,
    /// O resto da caixa do environment novo: o clique nela não a fecha.
    CaixaEnv,
    /// O ``+`` no cabeçalho de um grupo: sessão nova na pasta do projeto.
    NovaNoProjeto(String),
    /// A pasta no cabeçalho do app: abre o seletor de pasta.
    TrocarPasta,
    /// O ``?`` do rodapé: abre a ajuda.
    Ajuda,
    /// Um tema do seletor do ``F9``.
    Tema(usize),
}

// --------------------------------------------------------------------------- menu e seletor

#[derive(Clone, Debug, PartialEq)]
pub enum ItemMenu {
    Comando(Comando),
    Arquivo(Arquivo),
    Historico(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModoMenu {
    Comandos,
    Arquivos,
    Historico,
}

/// Menu acima do prompt: comandos depois de ``/``, arquivos depois de ``@`` ou o histórico no ``ctrl+r``.
pub struct Menu {
    pub modo: ModoMenu,
    pub itens: Vec<ItemMenu>,
    pub destaque: usize,
    pub visivel: bool,
}

impl Menu {
    fn mostrar(&mut self, modo: ModoMenu, itens: Vec<ItemMenu>) {
        self.modo = modo;
        self.visivel = !itens.is_empty();
        self.itens = itens;
        self.destaque = 0;
    }

    pub fn fechar(&mut self) {
        self.visivel = false;
    }

    pub fn aberto(&self) -> bool {
        self.visivel && !self.itens.is_empty()
    }

    pub fn escolhido(&self) -> Option<ItemMenu> {
        if self.aberto() { self.itens.get(self.destaque).cloned() } else { None }
    }

    pub fn mover(&mut self, passo: i64) {
        if self.aberto() {
            let n = self.itens.len() as i64;
            self.destaque = ((self.destaque as i64 + passo).rem_euclid(n)) as usize;
        }
    }
}

/// F7: escolhe a pasta de uma sessão nova, acima do prompt. Depois das pastas vem a linha
/// "+ novo environment", que troca a caixa pela do environment novo (``env``).
#[derive(Default)]
pub struct EscolhaPasta {
    pub aberto: bool,
    pub filtro: Editor,
    pub itens: Vec<String>,
    pub destaque: usize,
    pub env: Option<environment_novo::FormEnvironment>,
}

impl EscolhaPasta {
    pub fn escolhida(&self) -> Option<&String> {
        self.itens.get(self.destaque)
    }

    /// O destaque está na linha "+ novo environment", a última. Sem nenhuma pasta para o
    /// filtro, o destaque fica na pasta que não há: Enter avisa, e não abre o environment.
    pub fn na_linha_env(&self) -> bool {
        !self.itens.is_empty() && self.destaque == self.itens.len()
    }
}

/// F2: escolhe o modelo e o esforço da sessão, acima do prompt, como o /model do Claude Code.
pub struct Seletor {
    pub aberto: bool,
    pub modelos: Vec<ModeloDisponivel>,
    pub atual: Option<usize>,
    /// O nível que a pessoa quer; cada modelo mostra o mais próximo que ele aceita.
    pub esforco: Option<String>,
    pub destaque: usize,
    pub titulo: String,
}

impl Seletor {
    pub fn escolhido(&self) -> Option<&ModeloDisponivel> {
        self.modelos.get(self.destaque)
    }

    pub fn esforco_de(&self, m: &ModeloDisponivel) -> Option<String> {
        ajustar_esforco(&m.esforcos, self.esforco.as_deref())
    }
}

// --------------------------------------------------------------------------- sessões

pub enum Acao {
    Enviar(String),
    Modelo { modelo: Option<String>, esforco: Option<String>, mudou_modelo: bool, mudou_esforco: bool },
    Modo(String),
    /// Um ``/btw`` que espera a conexão abrir.
    Aparte { id: u64, pergunta: String },
}

/// Uma sessão aberta no app: a conexão dela, a conversa dela e o que ela está fazendo.
pub struct SessaoViva {
    pub chave: String,
    pub conversa: Conversa,
    pub conexao: Option<Arc<Conexao>>,
    pub conectando: bool,
    /// O que espera a conexão abrir.
    pub fila: Vec<Acao>,
    pub geracao: u64,
    pub veredito: Veredito,
    pub autorizado: Arc<AtomicBool>,
    /// O Claude Code desta sessão responde o ``get_usage`` sem segurar as mensagens seguintes.
    pub uso_plano: bool,
    pub modelo: Option<String>,
    pub esforco: Option<String>,
    pub modo: String,
    pub session_id: Option<String>,
    pub titulo: Option<String>,
    pub uso: Uso,
    pub tarefas: Vec<(String, String)>,
    pub mcp: Option<Vec<(String, String)>>,
    pub modelo_exibido: String,
    pub inicio_turno: Option<Instant>,
    pub tokens_turno: u64,
    /// A última vez que o app e o processo do Claude Code se falaram, numa direção ou na outra.
    pub ultimo_uso: Instant,
    /// O processo aberto agendou trabalho para depois (um ``/loop``, um ``CronCreate``), que
    /// sairia junto com ele: a sessão não solta o processo.
    pub agendou: bool,
    /// O processo saiu porque a sessão ficou parada (``hibernar_paradas``): até a próxima mensagem,
    /// ela é uma sessão parada como as reabertas ao iniciar, e não uma que acabou de terminar.
    pub soltou: bool,
    /// A sessão parada espera a medida do transcript para soltar o processo (``soltar``).
    pub medindo: bool,
    /// Uma mensagem pediu outro processo enquanto o de antes saía (``App::saindo``): ele abre
    /// quando o de antes sair.
    pub conectar_ao_sair: bool,
    /// As chamadas de ``FERRAMENTAS_VIGIADAS`` que esperam o resultado, pelo id, com o nome da
    /// ferramenta: só a que deu certo marca a sessão.
    pub vigiadas: HashMap<String, String>,
    /// O processo entrou num worktree (``EnterWorktree``) e não saiu: a pasta dele não é mais o
    /// ``cwd`` da sessão, e o processo novo abriria na pasta errada. A sessão não solta o processo.
    pub em_worktree: bool,
    /// A pessoa mandou um comando que muda o que só vive no processo (``COMANDOS_DE_SESSAO``),
    /// que o ``--resume`` não traz de volta. A sessão não solta o processo.
    pub estado_no_processo: bool,
    /// O modo de permissão pode ter mudado no meio do turno (um ``ExitPlanMode`` ou um
    /// ``EnterPlanMode`` que deu certo, um "Sim, e não perguntar de novo" com troca de modo), e
    /// ``modo`` só se acerta no ``init`` do próximo turno. Até lá, a sessão não solta o processo:
    /// o processo novo abriria no modo velho.
    pub modo_incerto: bool,
    /// A contagem do transcript que chegou com uma leitura de histórico em andamento: ela vale
    /// quando a leitura terminar (veja ``soltou``).
    pub contagem_pendente: Option<(u64, usize)>,
    /// A sessão nova nasceu antes de os environments serem lidos: quando eles chegarem, ela
    /// ganha o modelo e o esforço do environment do projeto, se a pessoa não escolheu outros
    /// (``environments_chegaram``).
    pub environment_pendente: bool,
    /// A pessoa escolheu o modelo ou o esforço desta sessão (``F2``, ``/model``, ``/effort``): o
    /// environment não troca mais a escolha dela.
    pub modelo_escolhido: bool,
    /// As pastas extras com que o processo aberto subiu (``--add-dir``).
    pub pastas_extras: Vec<String>,
    /// O processo espera os environments serem lidos para abrir com as pastas extras certas.
    pub esperando_environments: bool,
    /// O que roda em segundo plano, na ordem em que começou.
    pub fundo: Vec<TarefaViva>,
    /// A linha no chat de cada tarefa que terminou.
    pub fins_tarefa: HashMap<String, usize>,
    pub teve_turno: bool,
    pub atividade_ms: i64,
    pub rascunho: Editor,
    /// O próximo pedido que o Claude Code sugeriu no fim do último turno: o prompt vazio a
    /// mostra apagada, o Tab a põe no prompt e o Enter a manda. Some quando outro turno começa.
    pub sugestao: Option<String>,
    /// Quantas mensagens saíram com um turno em andamento e ainda esperam a vez: enquanto houver
    /// alguma, a sugestão do fim de um turno é velha, e o Enter a mandaria atrás delas. Cada turno
    /// que o Claude Code começa sozinho leva uma; uma mensagem mandada sem turno em andamento
    /// zera a conta (o Claude Code pode ter juntado as da fila num turno só).
    pub na_fila: u32,
    pub imagens: HashMap<u32, Imagem>,
    pub proxima_imagem: u32,
    pub cwd: String,
    /// Sessão aberta em outro terminal: só leitura até a pessoa assumir.
    pub so_leitura: bool,
    /// Sessão do disco aberta só para ler: o processo do Claude Code abre na primeira mensagem.
    pub adiada: bool,
    /// O painel do tmux de quem está com a sessão, pedido enquanto outra leitura corria: a
    /// próxima leitura sai com ele, e o cartão de assumir aparece.
    pub tmux_pendente: Option<String>,
    /// A data de modificação do transcript (pela lista de sessões) da última leitura da adiada
    /// na tela: ela só é relida quando a lista mostra uma data mais nova.
    pub modificado_lido: i64,
    pub estado_externo: Option<String>,
    pub tradutor: Option<Tradutor>,
    pub lidas: usize,
    pub lendo: bool,
    pub cartao_assumir: Option<usize>,
    /// Na primeira mensagem, a sessão vai para um worktree próprio se está no clone (F5 troca).
    pub worktree: bool,
    /// As mensagens que esperam o worktree ficar pronto; ``Some`` enquanto ele é criado.
    pub criando_worktree: Option<Vec<String>>,
    /// O parágrafo do prompt de sistema que conta à sessão em que worktree ela está.
    pub instrucao: Option<String>,
    /// Os ``/btw`` já respondidos (pergunta e resposta), que vão com o próximo como contexto.
    pub apartes: Vec<(String, String)>,
    /// Avisa quando o último envio saiu. Cada envio vai numa tarefa, e o seguinte espera este
    /// sinal: sem ele, um ``/btw`` da fila podia chegar ao Claude Code antes da mensagem que ia
    /// na frente dele.
    pub envio: Option<oneshot::Receiver<()>>,
}

impl SessaoViva {
    pub fn liberado(&self) -> bool {
        self.veredito.liberado || self.autorizado.load(Ordering::SeqCst)
    }

    pub fn esperando(&self) -> bool {
        self.conversa.esperando()
    }

    /// O processo do Claude Code desta sessão está aberto aqui, ou abrindo.
    pub fn tem_processo(&self) -> bool {
        self.conexao.is_some() || self.conectando
    }

    /// O processo está aberto e parado há ``limite``: sem turno, sem nada em segundo plano, sem
    /// cartão nem ``/btw`` esperando, sem nada na fila, sem worktree sendo criado e sem nada
    /// agendado. Uma tarefa em segundo plano, um pedido sem resposta ou um ``/loop`` sairia
    /// junto com o processo.
    fn parada_ha(&self, limite: Duration) -> bool {
        // As marcas primeiro, e só depois o que percorre a conversa: isto roda a cada ``tique``.
        self.conexao.is_some()
            && self.ultimo_uso.elapsed() >= limite
            && !self.conectando
            && !self.agendou
            && !self.modo_incerto
            && !self.em_worktree
            && !self.estado_no_processo
            && !self.medindo
            && self.fila.is_empty()
            && self.inicio_turno.is_none()
            && self.fundo.is_empty()
            && self.criando_worktree.is_none()
            && !self.esperando()
            && !self.conversa.aparte_em_andamento()
    }

    /// O Claude Code passou a usar outra sessão (o ``/clear`` abre uma nova): os ``/btw``
    /// respondidos eram sobre a conversa de antes e não vão mais como contexto.
    fn trocar_session_id(&mut self, id: String) {
        if self.session_id.as_ref().is_some_and(|atual| *atual != id) {
            self.apartes.clear();
        }
        self.session_id = Some(id);
    }

    pub fn estado(&self) -> Option<String> {
        if self.so_leitura {
            return self.estado_externo.clone();
        }
        if self.esperando() {
            return Some("esperando".into());
        }
        if self.inicio_turno.is_some() || !self.fundo.is_empty() || self.criando_worktree.is_some() {
            return Some("processando".into());
        }
        // A adiada (reaberta ao iniciar, ou aberta só para ler) não tem processo: o turno dela
        // acabou antes, e na lista ela é uma sessão parada como as outras.
        if self.teve_turno && !self.adiada && !self.soltou {
            return Some("terminou".into());
        }
        None
    }

    fn no_app(&self) -> SessaoNoApp {
        SessaoNoApp {
            chave: self.chave.clone(),
            session_id: self.session_id.clone(),
            titulo: self.titulo.clone(),
            estado: self.estado(),
            atividade_ms: self.atividade_ms,
            processo: self.tem_processo(),
            cwd: self.cwd.clone(),
        }
    }
}

/// A chave do processo que a sessão soltou em ``App::saindo``: a sessão do Claude Code, que a
/// mesma sessão reaberta pela lista tem também, ou a chave, na sessão que ainda não tem id.
fn chave_de_saida(s: &SessaoViva) -> String {
    s.session_id.clone().unwrap_or_else(|| format!("sem-id:{}", s.chave))
}

/// Um processo do Claude Code com a sessão que não é deste app. Os deste app ficam de fora: o de
/// uma sessão fechada há pouco pode ainda estar saindo, e a sessão reaberta não fica só leitura
/// por causa dele. Todos os processos contam, e não só o mais novo: o deste app, mais novo,
/// esconderia o de um terminal.
fn outro_processo<'a>(todos: &'a [SessaoRegistrada], session_id: &str) -> Option<&'a SessaoRegistrada> {
    let meu = std::process::id() as i32;
    // Sem pai, vale se o processo está vivo: ele pode ter saído entre a leitura do registro e
    // esta (e aí ninguém mais está com a sessão), ou o sistema não ter ``/proc`` (e aí, na
    // dúvida, ele conta como outro).
    todos.iter().find(|r| {
        r.session_id == session_id
            && match registro::pai_do_processo(r.pid) {
                Some(pai) => pai != meu,
                None => registro::processo_vivo(r.pid),
            }
    })
}

/// Os rótulos dos grupos, dos environments do app do Claude (``arquivo_app``) e dos do rtc. Roda
/// o git (o projeto de cada environment) e olha o disco, e por isso fora do laço da tela: as
/// pastas extras que não existem saem aqui.
fn ler_rotulos(arquivo_app: Option<&Path>, arquivo_rtc: &Path, projeto_de: impl FnMut(&str) -> String) -> HashMap<String, Rotulo> {
    let mut envs = arquivo_app.map(environments::ler).unwrap_or_default();
    envs.extend(environments::ler_do_rtc(arquivo_rtc));
    let mut rotulos = environments::rotulos(&envs, projeto_de);
    let todas: Vec<String> = rotulos.values().flat_map(|r| r.config.pastas_extras.iter().cloned()).collect();
    let respondem = pastas_que_respondem(&todas);
    for r in rotulos.values_mut() {
        r.config.pastas_extras.retain(|p| respondem.contains(p));
    }
    rotulos
}

/// Cada pasta que está sendo conferida: a thread dela segue rodando (ou presa num ponto de
/// montagem parado), e quem espera a resposta, desde quando. A thread de cada pasta é uma só,
/// mesmo com a lista e a leitura rápida conferindo ao mesmo tempo, e a que fica presa segue
/// sendo uma só: a limpeza de quem já desistiu de esperar não esquece a thread.
#[derive(Default)]
struct Conferencia {
    thread_rodando: bool,
    esperando: Vec<(Instant, std::sync::mpsc::Sender<(String, bool)>)>,
}
static PASTAS_CONFERINDO: std::sync::LazyLock<Mutex<HashMap<String, Conferencia>>> = std::sync::LazyLock::new(Mutex::default);

/// Quanto ``pastas_que_respondem`` espera as pastas, todas juntas.
const PRAZO_PASTAS: Duration = Duration::from_millis(500);

/// As ``pastas`` que existem e respondem em meio segundo, todas juntas. Uma pasta extra pode estar
/// num ponto de montagem parado (um NFS que caiu), onde olhar o disco não volta nunca: cada
/// conferência roda numa thread à parte, que fica presa sozinha, e a pasta que não responde fica
/// de fora, como a que não existe. Sem isso, a lista e a leitura dos environments, que esperam
/// por ela, nunca acabariam. A pasta que já está sendo conferida (por outra leitura, ou presa
/// desde uma anterior) não ganha outra thread: esta leitura espera a resposta daquela.
fn pastas_que_respondem(pastas: &[String]) -> HashSet<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let agora = Instant::now();
    let mut esperadas = 0;
    for pasta in pastas.iter().collect::<HashSet<_>>() {
        let nova = {
            let mut conferindo = PASTAS_CONFERINDO.lock().unwrap_or_else(|e| e.into_inner());
            let c = conferindo.entry(pasta.clone()).or_default();
            // Quem esperou antes do prazo de uma leitura já desistiu: não fica acumulando.
            c.esperando.retain(|(desde, _)| agora.duration_since(*desde) <= PRAZO_PASTAS * 2);
            c.esperando.push((agora, tx.clone()));
            !std::mem::replace(&mut c.thread_rodando, true)
        };
        esperadas += 1;
        if !nova {
            continue;
        }
        let nome = pasta.clone();
        let thread = std::thread::Builder::new().name("rtc-pasta-extra".into()).spawn(move || {
            let existe = Path::new(&nome).is_dir();
            let c = PASTAS_CONFERINDO.lock().unwrap_or_else(|e| e.into_inner()).remove(&nome).unwrap_or_default();
            for (_, quem) in c.esperando {
                let _ = quem.send((nome.clone(), existe));
            }
        });
        if thread.is_err() {
            PASTAS_CONFERINDO.lock().unwrap_or_else(|e| e.into_inner()).remove(pasta.as_str());
            esperadas -= 1;
        }
    }
    drop(tx);
    let prazo = agora + PRAZO_PASTAS;
    let mut respondem = HashSet::new();
    for _ in 0..esperadas {
        match rx.recv_timeout(prazo.saturating_duration_since(Instant::now())) {
            Ok((pasta, true)) => {
                respondem.insert(pasta);
            }
            Ok((_, false)) => {}
            Err(_) => break,
        }
    }
    respondem
}

pub fn agora_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn agora_s() -> f64 {
    agora_ms() as f64 / 1000.0
}

pub fn pasta_curta(cwd: &str) -> String {
    let casa = std::env::var("HOME").unwrap_or_default();
    if !casa.is_empty() && (cwd == casa || cwd.starts_with(&format!("{casa}/"))) {
        return format!("~{}", &cwd[casa.len()..]);
    }
    cwd.to_string()
}

fn nome_da_pasta(cwd: &str) -> String {
    cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

// --------------------------------------------------------------------------- configuração

/// Manda a notificação do sistema (título e corpo). O ``AoClicar``, quando vem, roda no clique
/// nela (os testes guardam numa lista).
pub type Notificar = Arc<dyn Fn(&str, &str, Option<avisos::AoClicar>) + Send + Sync>;
/// Toca um som do tema pelo nome (os testes guardam numa lista).
pub type Tocar = Arc<dyn Fn(&str) + Send + Sync>;
pub type AreaDeTransferencia = Arc<dyn Fn() -> (Option<Vec<u8>>, Option<String>) + Send + Sync>;
/// Só o texto da área de transferência, para os campos de texto: ``Ok(None)`` sem texto, e o erro
/// quando falta o programa que a lê.
pub type TextoDaAreaDeTransferencia = Arc<dyn Fn() -> Result<Option<String>, String> + Send + Sync>;
/// Põe um texto na área de transferência (os testes guardam numa lista).
pub type Copiar = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;
/// Abre um arquivo no programa padrão do sistema, como uma imagem clicada na conversa (os
/// testes guardam numa lista).
pub type Abrir = Arc<dyn Fn(&std::path::Path) -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    pub cwd: String,
    /// A pasta veio na linha de comando. Sem ela, a pasta pessoal vira o último projeto da conta
    /// escolhida (``preferencias::pasta_sem_argumento``).
    pub pasta_dada: bool,
    /// A conta das sessões (``rats_claude::contas``). As pastas abaixo são as dela (``aplicar_conta``).
    pub conta: String,
    /// O ``CLAUDE_CONFIG_DIR`` dos ``claude`` da conta e do terminal embutido; ``None`` tira a
    /// variável do ambiente (a conta global).
    pub config_claude: Option<PathBuf>,
    /// As pastas de onde saem as das contas.
    pub base_contas: rats_claude::contas::Base,
    /// O app abre na tela de contas, e só depois da escolha lê as sessões e as preferências.
    pub escolher_conta: bool,
    pub fosforo: String,
    pub modelo: Option<String>,
    pub avisos: bool,
    /// Os avisos das sessões tocam som (só vale com ``avisos`` ligado).
    pub som: bool,
    pub executavel: String,
    /// Pede ao Claude Code a sugestão do próximo pedido (``agente::sugestoes_ligadas``).
    pub sugestoes: bool,
    pub preferencias: PathBuf,
    pub historico_leitura: Vec<PathBuf>,
    pub historico_gravacao: PathBuf,
    pub pasta_projetos: PathBuf,
    pub pasta_registro: PathBuf,
    /// As pastas cujas sessões vão para o grupo das temporárias.
    pub pastas_temporarias: Vec<PathBuf>,
    /// O arquivo dos environments do app do Claude, que dão nome e cor aos grupos da lista e a
    /// configuração das sessões do projeto (``environments::Configuracao``).
    pub arquivo_environments: Option<PathBuf>,
    /// O arquivo dos environments criados no rtc.
    pub arquivo_environments_rtc: PathBuf,
    pub notificar: Notificar,
    /// O clique na notificação abre a sessão que avisou. Só vale onde o app consegue se pôr na
    /// frente sozinho (a janela, no X11): com a ação, o GNOME não foca mais nada, e no terminal
    /// o clique trocaria de sessão sem você ver. Sem ela, o clique só foca o app.
    pub notificacao_abre_sessao: bool,
    pub tocar: Tocar,
    pub area_de_transferencia: AreaDeTransferencia,
    pub texto_da_area_de_transferencia: TextoDaAreaDeTransferencia,
    pub copiar: Copiar,
    pub atualizar_a_cada: Duration,
    pub ler_a_cada: Duration,
    /// O processo do Claude Code de uma sessão parada há esse tempo sai (veja ``hibernar_paradas``).
    pub hibernar_apos: Duration,
    /// As sessões novas no clone de um repositório vão para um worktree na primeira mensagem.
    pub worktree: bool,
    /// O shell do terminal embutido (sem ele, o ``$SHELL``).
    pub shell: Option<String>,
    /// O ``gh`` que lê o PR da sessão; ``None`` quando ele não está instalado.
    pub gh: Option<String>,
    /// O ``mmdc`` que desenha os diagramas do Mermaid; ``None`` quando ele não está instalado.
    pub mmdc: Option<PathBuf>,
    /// Onde ficam os PNGs dos diagramas e as imagens copiadas para abrir fora do app.
    pub pasta_cache: Option<PathBuf>,
    pub abrir: Abrir,
}

impl Config {
    pub fn padrao(cwd: &str, fosforo: &str, modelo: Option<String>, avisos: bool) -> Self {
        let base_contas = rats_claude::contas::Base::do_sistema();
        let global = rats_claude::contas::locais(rats_claude::contas::GLOBAL, &base_contas);
        let gravacao = hist::arquivo_proprio(&global.estado);
        let mut cfg = Self {
            cwd: cwd.to_string(),
            pasta_dada: true,
            conta: rats_claude::contas::GLOBAL.to_string(),
            config_claude: None,
            base_contas,
            escolher_conta: true,
            fosforo: fosforo.to_string(),
            modelo,
            avisos,
            som: true,
            executavel: agente::executavel_padrao(),
            sugestoes: agente::sugestoes_ligadas(),
            preferencias: prefs::arquivo(&global.config),
            historico_leitura: vec![hist::arquivo_do_claude_code(&global.claude), gravacao.clone()],
            historico_gravacao: gravacao,
            pasta_projetos: sessoes::pasta_projetos(&global.claude),
            pasta_registro: registro::pasta_registro(&global.claude),
            pastas_temporarias: projetos::raizes_temporarias(),
            arquivo_environments: environments::arquivo(),
            arquivo_environments_rtc: environments::arquivo_do_rtc(&global.config),
            notificar: Arc::new(|t, c, ao_clicar| avisos::notificar_desktop(t, c, false, ao_clicar)),
            notificacao_abre_sessao: false,
            tocar: Arc::new(avisos::tocar_som),
            area_de_transferencia: Arc::new(anexos::ler_area_de_transferencia),
            texto_da_area_de_transferencia: Arc::new(anexos::ler_texto_da_area_de_transferencia),
            copiar: Arc::new(anexos::escrever_area_de_transferencia),
            atualizar_a_cada: Duration::from_secs(4),
            ler_a_cada: Duration::from_secs(2),
            hibernar_apos: HIBERNAR_APOS,
            worktree: true,
            shell: None,
            gh: rats_claude::pr::gh_instalado(),
            mmdc: rats_claude::mermaid::achar_mmdc(),
            pasta_cache: global.cache.clone(),
            abrir: Arc::new(rats_claude::imagens::abrir_no_sistema),
        };
        cfg.aplicar_conta(rats_claude::contas::GLOBAL);
        cfg
    }

    /// Passa para a conta ``nome`` tudo o que é dela: as sessões, o registro, os históricos, as
    /// preferências, os environments, o cache e o ``CLAUDE_CONFIG_DIR``. Sem a pasta na linha de
    /// comando, a pasta pessoal vira o último projeto da conta.
    pub fn aplicar_conta(&mut self, nome: &str) {
        let l = rats_claude::contas::locais(nome, &self.base_contas);
        let gravacao = hist::arquivo_proprio(&l.estado);
        self.conta = nome.to_string();
        self.config_claude = l.variavel.clone();
        self.preferencias = prefs::arquivo(&l.config);
        self.historico_leitura = vec![hist::arquivo_do_claude_code(&l.claude), gravacao.clone()];
        self.historico_gravacao = gravacao;
        self.pasta_projetos = sessoes::pasta_projetos(&l.claude);
        self.pasta_registro = registro::pasta_registro(&l.claude);
        if !l.environments_do_app {
            self.arquivo_environments = None;
        }
        self.arquivo_environments_rtc = environments::arquivo_do_rtc(&l.config);
        self.pasta_cache = l.cache;
        if !self.pasta_dada {
            // Sem ``HOME``, nenhuma pasta é a pessoal (a ``Base`` cairia na raiz).
            let casa = if std::env::var_os("HOME").is_some() { self.base_contas.casa.to_string_lossy().into_owned() } else { String::new() };
            self.cwd = prefs::pasta_sem_argumento(&self.cwd, &casa, prefs::ler(&self.preferencias).ultimo_projeto);
        }
    }
}

// --------------------------------------------------------------------------- app

/// O arrasto de um cabeçalho de grupo na lista (veja ``App::arrasto_grupo``).
#[derive(Clone, Debug)]
pub struct ArrastoGrupo {
    /// A chave do cabeçalho (``#`` e o projeto).
    pub chave: String,
    /// O grupo já trocou de lugar: soltar guarda a ordem, e não recolhe nem abre.
    pub moveu: bool,
    /// O ``lista_fixa`` de antes do arrasto, que volta quando ele acaba.
    pub lista_fixa_antes: bool,
    /// A lista mudou (uma troca, uma lista nova, a rolagem) e a tela ainda não foi desenhada de
    /// novo: os alvos são os de antes, e o ponteiro sobre eles levaria o grupo ao lugar errado.
    pub esperando_desenho: bool,
    /// Onde o ponteiro estava quando a conta ficou para depois do desenho (a espera acima, ou
    /// uma troca, depois da qual o mesmo ponto pode já passar do grupo seguinte).
    pub ponteiro: Option<(u16, u16)>,
    /// Onde o botão subiu, quando subiu durante a espera: o arrasto acaba depois do desenho.
    pub soltou: Option<(u16, u16)>,
}

pub struct App {
    pub cfg: Config,
    /// A tela de contas, aberta até a pessoa escolher a conta (``contas``).
    pub contas: Option<contas::TelaContas>,
    pub cwd: String,
    /// O tema em uso (``rats_claude::temas``): o nome dele no ``--fosforo``.
    pub fosforo: String,
    pub paleta: Paleta,
    /// As cores das marcas dos environments e do terminal embutido; ``None`` num tema de uma cor.
    pub matizes: Option<Matizes>,
    /// Muda a cada troca de fósforo: o que foi desenhado com as cores velhas sai do cache.
    pub tema: u64,
    pub modelo_inicial: Option<String>,
    pub esforco_inicial: Option<String>,
    /// O projeto da última mensagem enviada (guardado nas preferências).
    pub ultimo_projeto: Option<String>,
    pub modelos: Vec<ModeloDisponivel>,
    /// Os ``modelos`` são os da conta (do cache ou de um ``initialize``), e não os da reserva.
    pub modelos_da_conta: bool,
    pub comandos: Vec<Comando>,
    /// O último ``rate_limit_event`` de cada limite, e quando ele chegou (ms).
    pub limites: HashMap<String, LimiteUso>,
    limites_ms: HashMap<String, i64>,
    /// A porcentagem de cada janela do plano no último ``get_usage``, e quando saiu o pedido da
    /// última resposta aplicada a cada janela (também a das que vieram sem número, que saem de
    /// ``uso_plano``): a resposta de um pedido mais velho não passa por cima.
    uso_plano: HashMap<String, Medida>,
    uso_plano_ms: HashMap<String, i64>,
    /// As janelas que o último ``get_usage`` disse que não estão abertas.
    janelas_fechadas: HashSet<String>,
    /// Quando o app pediu o uso do plano pela última vez: o fim de cada turno pede de novo, mas
    /// não mais que uma vez a cada ``USO_PLANO_A_CADA``.
    uso_plano_pedido: Option<Instant>,
    /// Um pedido que chegou antes do intervalo acabar, ou que falhou: o ``tique`` pede de novo
    /// quando o intervalo acaba, para o painel não ficar com o número de antes do último turno.
    uso_plano_adiado: bool,
    /// O número do último pedido de uso do plano: só a falha dele conta.
    uso_plano_seq: u64,
    /// O último ``malloc_trim`` depois de uma leitura de histórico.
    memoria_devolvida: Option<Instant>,
    /// Uma leitura de histórico terminou depois do último ``malloc_trim``.
    memoria_a_devolver: bool,
    /// Os processos que as sessões paradas soltaram e que ainda estão saindo, pela sessão do
    /// Claude Code (ou pela chave, na sessão sem id). Até um sair, outro não abre na mesma sessão,
    /// nem na mesma reaberta pela lista: os dois escreveriam no mesmo transcript.
    saindo: HashMap<String, tokio::task::JoinHandle<()>>,
    /// Pedidos seguidos que falharam; depois de ``USO_PLANO_TENTATIVAS``, só o próximo fim de
    /// turno pede de novo.
    uso_plano_falhas: u32,
    pub sessoes: Vec<SessaoViva>,
    pub ativa: String,
    contador: u64,
    /// O número do próximo ``/btw``, que acha o cartão dele quando a resposta chega.
    proximo_aparte: u64,
    tx: UnboundedSender<Msg>,
    tx_agente: UnboundedSender<MsgAgente>,
    pub em_disco: Vec<InfoSessao>,
    /// Os ids de todas as sessões do disco, em ordem: os links da conversa abrem por eles.
    pub ids_sessoes: Vec<String>,
    /// Muda quando ``ids_sessoes`` muda, e a conversa redesenha os ids soltos que viraram link.
    pub versao_ids: u64,
    pub registro: HashMap<String, SessaoRegistrada>,
    /// O nome da máquina, para a caixa AMBIENTE.
    pub maquina: String,
    /// O git por pasta, relido junto com a lista de sessões.
    pub git: HashMap<String, Option<InfoGit>>,
    pub entradas: Vec<EntradaSessao>,
    /// O projeto de cada pasta (worktrees no repositório de onde saíram), para agrupar a lista.
    pub projetos: HashMap<String, String>,
    /// O nome e a cor que os environments do app do Claude dão ao grupo de cada projeto.
    pub rotulos: HashMap<String, Rotulo>,
    /// Os ``rotulos`` já foram lidos: antes disso, nenhum projeto parece ter environment, e nenhum
    /// processo abre (``conectar``).
    pub rotulos_lidos: bool,
    /// A leitura rápida dos environments (``pedir_environments``) em andamento: o número dela e
    /// desde quando. Passado o ``PRAZO_ENVIRONMENTS``, outra pode começar, e a resposta atrasada
    /// da de antes não vale mais.
    environments_em_voo: Option<(u64, Instant)>,
    /// O número da última leitura rápida pedida.
    environments_pedido: u64,
    /// A leitura rápida passou do prazo e segue presa (o git ou o disco de um ponto de montagem
    /// parado): até alguma leitura terminar, os processos abrem sem esperar por ela.
    environments_presos: bool,
    /// As pastas de projeto que existem no disco (lidas junto com a lista, não a cada desenho).
    pub pastas_que_existem: HashSet<String>,
    /// Os projetos com o grupo recolhido na lista (guardados nas preferências).
    pub recolhidos: HashSet<String>,
    /// Os projetos com o grupo inteiro na lista, e não só as sessões em execução e as recentes.
    /// Vale só nesta janela: ao abrir, todo grupo começa cortado.
    pub grupos_inteiros: HashSet<String>,
    /// A ordem dos grupos da lista: os projetos na ordem em que apareceram (guardada nas preferências).
    pub ordem_projetos: Vec<String>,
    /// As sessões abertas e a ativa como estão no arquivo de preferências: o ``tique`` só grava
    /// quando a lista desta janela fica diferente disso.
    abertas_gravadas: (Vec<prefs::SessaoAberta>, Option<String>),
    /// A última gravação da lista falhou: a saída grava de novo, mesmo sem mudança.
    abertas_falhou: bool,
    /// O texto da pesquisa da lista de sessões; com ele, a lista só mostra as que casam.
    pub busca: Editor,
    /// Os códigos de sessão da pesquisa com que a última lista foi pedida (veja
    /// [`codigos_na_busca`](rats_claude::modelo::codigos_na_busca)); quando a pesquisa muda, a
    /// lista é pedida de novo, com as sessões antigas desses códigos.
    codigos_listados: Vec<String>,
    /// Os códigos com que foi montada a lista que está em ``em_disco``. Diferentes dos da
    /// pesquisa, a lista ainda não tem as sessões que ela procura.
    codigos_recebidos: Vec<String>,
    /// Quantos ctrl+v na pesquisa ainda estão lendo a área de transferência.
    colando: usize,
    /// Quantas vezes o Esc apagou a pesquisa: um ctrl+v que sai antes de uma delas e chega depois
    /// era para o texto apagado, e fica de fora.
    pub limpezas_busca: u64,
    /// As sessões da lista que só estão nela por causa do código da pesquisa: o projeto delas não
    /// entra na ordem guardada dos grupos.
    da_pesquisa: HashSet<String>,
    lista_em_voo: Arc<AtomicBool>,
    cache_lista: Arc<Mutex<ListaSessoesEmCache>>,
    cache_projetos: Arc<Mutex<Projetos>>,
    indices: HashMap<String, (Instant, Vec<String>)>,
    indexando: HashSet<String>,
    historicos: HashMap<String, Vec<String>>,
    nav: Option<usize>,
    nav_rascunho: String,
    valor_navegado: Option<String>,
    pub busca_original: Option<String>,
    estados: HashMap<String, Option<String>>,
    pub app_focado: bool,
    pub foco: Foco,
    pub menu: Menu,
    pub seletor: Seletor,
    pub pastas: EscolhaPasta,
    /// O seletor de tema do ``F9`` (``seletor_temas``): por cima de tudo, ele pega as teclas.
    pub seletor_temas: Option<seletor_temas::SeletorTemas>,
    /// Onde o seletor de tema foi desenhado: um clique fora dele o fecha.
    pub area_temas: Rect,
    /// O painel de ajuda (``?`` ou ``F1``) está aberto: ele fica por cima de tudo e pega as teclas.
    pub ajuda: bool,
    /// A primeira linha da ajuda que aparece; o desenho a limita ao fim do texto.
    pub ajuda_rolagem: usize,
    /// Onde a ajuda foi desenhada: um clique fora dela a fecha.
    pub area_ajuda: Rect,
    pub editor: Editor,
    pub dica: String,
    pub toasts: Vec<Toast>,
    pub sair: bool,
    pub quadro: u64,
    pub sino: bool,
    /// Um clique na notificação pede a janela na frente (o modo terminal não tem como).
    pub pedir_foco: bool,
    pub sujo: bool,
    pub lista_destaque: String,
    pub lista_rolagem: usize,
    /// A pessoa rolou a lista com o mouse: o destaque não puxa a rolagem até a próxima tecla.
    pub lista_fixa: bool,
    pub fundo_destaque: usize,
    pub alvos: Vec<(Rect, Alvo)>,
    pub area_conversa: Rect,
    pub area_lista: Rect,
    pub area_lateral: Rect,
    /// A tela inteira, para a seleção que começa fora dos painéis.
    pub area_tela: Rect,
    /// O que o mouse está selecionando (ou selecionou e já copiou).
    pub selecao: Option<selecao::Selecao>,
    /// O link de sessão onde o botão do mouse desceu: abre quando ele sobe sem arrastar.
    pub link_no_clique: Option<String>,
    /// O cabeçalho de grupo onde o botão do mouse desceu: arrastado, ele leva o grupo para
    /// cima ou para baixo; solto sem trocar de lugar, recolhe ou abre o grupo.
    pub arrasto_grupo: Option<ArrastoGrupo>,
    /// O painel de diff, quando aberto (``^d``).
    pub diff: Option<painel_diff::PainelDiff>,
    /// O terminal de cada sessão que já abriu um (``^```), pela chave da sessão.
    pub terminais: HashMap<String, painel_terminal::PainelTerminal>,
    proximo_terminal: u64,
    /// O terminal à vista mudou, tocou o sino ou saiu: o laço desenha sem esperar o tique.
    pub terminal_mudou: bool,
    /// O painel inteiro do terminal (com a borda): um clique nele é um clique no terminal.
    pub area_painel_terminal: Rect,
    /// A grade do último terminal desenhado (linhas, colunas): o tamanho do próximo shell.
    pub tamanho_terminal: (u16, u16),
    /// O último desenho não achou lugar para o terminal à vista: as teclas dele esperam.
    pub terminal_sem_lugar: bool,
    /// Onde a grade do terminal foi desenhada (vazia quando ele não aparece).
    pub area_terminal: Rect,
    /// A tela do último desenho, sem o destaque da seleção: é dela que sai o texto copiado.
    pub tela_da_selecao: Option<ratatui::buffer::Buffer>,
    /// O PR de cada pasta, lido pelo ``gh`` (só o da sessão aberta é relido).
    pub prs: HashMap<String, pr_sessao::PrDaPasta>,
    pr_em_voo: HashSet<String>,
    /// As pastas que ficaram velhas (fim de turno) com uma leitura do PR já em voo.
    pr_velho_em_voo: HashSet<String>,
    /// O primeiro ``^g``: a sessão e quando, à espera da confirmação.
    remocao_pedida: Option<(String, Instant)>,
    /// O primeiro ``E`` na lista: o projeto e a pasta do environment a apagar, e quando.
    env_apagar_pedido: Option<(String, String, Instant)>,
    /// Sobe a cada environment criado ou apagado nesta janela: a lista pedida antes não traz
    /// os rótulos de agora.
    versao_envs: u64,
    /// O número do último pedido de criação de environment, para a resposta achar a caixa dela.
    pedidos_env: u64,
    /// Quantas caixas de environment novo já abriram (``FormEnvironment::caixa``).
    caixas_env: u64,
    /// As sessões com o worktree sendo removido.
    removendo: HashSet<String>,
    pub largura_prompt: usize,
    /// A sugestão do Claude Code que o último desenho do prompt mostrou, e se ela saiu cortada.
    /// O Tab e o Enter só agem sobre ela: o que chegou depois do desenho a pessoa ainda não viu,
    /// e a cortada ela não leu inteira.
    pub sugestao_desenhada: Option<(String, bool)>,
    ultima_lista: Instant,
    ultima_leitura: Instant,
    /// O tamanho da célula em pixels, onde a tela desenha imagens (o modo janela); ``None`` no
    /// terminal, onde a conversa mostra as imagens como texto.
    pub celula_px: Option<rats_claude::imagens::Celula>,
    /// As imagens do último quadro, para quem desenha os pixels (a janela).
    pub quadro_imagens: rats_claude::imagens::QuadroCompartilhado,
    /// As imagens que a conversa pôs no quadro que está sendo desenhado.
    pub imagens_do_quadro: Vec<rats_claude::imagens::NaTela>,
    pub diagramas: diagramas::Diagramas,
    /// Quantos diagramas o ``mmdc`` desenha ao mesmo tempo (cada um abre um Chrome).
    vagas_mmdc: Arc<tokio::sync::Semaphore>,
    /// O ``tema`` atual, para os pedidos que esperam a vez saberem se a paleta deles já saiu.
    tema_dos_diagramas: Arc<std::sync::atomic::AtomicU64>,
}

impl App {
    pub fn new(cfg: Config, tx: UnboundedSender<Msg>, tx_agente: UnboundedSender<MsgAgente>) -> Self {
        let cwd = std::fs::canonicalize(&cfg.cwd).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| cfg.cwd.clone());
        let guardadas = prefs::ler(&cfg.preferencias);
        // O tema pedido (o ``--fosforo``, ou o guardado no seletor); sem ele, o Dracula.
        let tema = rats_claude::temas::achar(&cfg.fosforo, &rats_claude::temas::pasta(&cfg.base_contas.config))
            .or_else(|| rats_claude::temas::achar(rats_claude::tema::ORDEM_FOSFORO[0], &rats_claude::temas::pasta(&cfg.base_contas.config)))
            .unwrap_or_else(|| rats_claude::temas::do_rtc(rats_claude::tema::ORDEM_FOSFORO[0]).expect("o primeiro tema é do rtc"));
        let cache = ListaSessoesEmCache::new(cfg.pasta_projetos.clone());
        Self {
            modelo_inicial: cfg.modelo.clone().or(guardadas.modelo),
            esforco_inicial: guardadas.esforco,
            ultimo_projeto: guardadas.ultimo_projeto,
            cwd,
            fosforo: tema.id,
            paleta: tema.paleta,
            matizes: tema.matizes,
            tema: 0,
            modelos: modelos_reserva(),
            modelos_da_conta: false,
            comandos: com_comandos_do_app(vec![]),
            limites: HashMap::new(),
            limites_ms: HashMap::new(),
            uso_plano: HashMap::new(),
            uso_plano_ms: HashMap::new(),
            janelas_fechadas: HashSet::new(),
            uso_plano_pedido: None,
            uso_plano_adiado: false,
            uso_plano_seq: 0,
            memoria_devolvida: None,
            memoria_a_devolver: false,
            saindo: HashMap::new(),
            uso_plano_falhas: 0,
            sessoes: vec![],
            ativa: String::new(),
            contador: 0,
            proximo_aparte: 0,
            tx,
            tx_agente,
            em_disco: vec![],
            ids_sessoes: vec![],
            link_no_clique: None,
            arrasto_grupo: None,
            versao_ids: 0,
            registro: HashMap::new(),
            maquina: ambiente::maquina(),
            git: HashMap::new(),
            entradas: vec![],
            projetos: HashMap::new(),
            rotulos: HashMap::new(),
            rotulos_lidos: false,
            environments_em_voo: None,
            environments_pedido: 0,
            environments_presos: false,
            pastas_que_existem: HashSet::new(),
            recolhidos: guardadas.recolhidos.iter().cloned().collect(),
            grupos_inteiros: HashSet::new(),
            ordem_projetos: guardadas.ordem_projetos.clone(),
            abertas_gravadas: (guardadas.sessoes_abertas.clone(), guardadas.sessao_ativa.clone()),
            abertas_falhou: false,
            busca: Editor::default(),
            codigos_listados: Vec::new(),
            codigos_recebidos: Vec::new(),
            colando: 0,
            limpezas_busca: 0,
            da_pesquisa: HashSet::new(),
            lista_em_voo: Arc::new(AtomicBool::new(false)),
            cache_lista: Arc::new(Mutex::new(cache)),
            cache_projetos: Arc::new(Mutex::new(Projetos::com_raizes(cfg.pastas_temporarias.clone()))),
            indices: HashMap::new(),
            indexando: HashSet::new(),
            historicos: HashMap::new(),
            nav: None,
            nav_rascunho: String::new(),
            valor_navegado: None,
            busca_original: None,
            estados: HashMap::new(),
            app_focado: true,
            foco: Foco::Prompt,
            menu: Menu { modo: ModoMenu::Comandos, itens: vec![], destaque: 0, visivel: false },
            seletor: Seletor { aberto: false, modelos: vec![], atual: None, esforco: None, destaque: 0, titulo: String::new() },
            pastas: EscolhaPasta::default(),
            seletor_temas: None,
            area_temas: Rect::default(),
            ajuda: false,
            ajuda_rolagem: 0,
            area_ajuda: Rect::default(),
            editor: Editor::default(),
            dica: DICA_PROMPT.into(),
            toasts: vec![],
            sair: false,
            quadro: 0,
            celula_px: None,
            quadro_imagens: Arc::default(),
            imagens_do_quadro: vec![],
            diagramas: diagramas::Diagramas::new(cfg.mmdc.clone(), cfg.pasta_cache.as_ref().map(|c| c.join("mermaid"))),
            vagas_mmdc: Arc::new(tokio::sync::Semaphore::new(2)),
            tema_dos_diagramas: Arc::default(),
            sino: false,
            pedir_foco: false,
            sujo: true,
            lista_destaque: "+".into(),
            lista_rolagem: 0,
            lista_fixa: false,
            fundo_destaque: 0,
            alvos: vec![],
            area_conversa: Rect::default(),
            area_lista: Rect::default(),
            area_lateral: Rect::default(),
            area_tela: Rect::default(),
            selecao: None,
            diff: None,
            terminais: HashMap::new(),
            proximo_terminal: 0,
            terminal_mudou: false,
            area_painel_terminal: Rect::default(),
            tamanho_terminal: (12, 80),
            terminal_sem_lugar: false,
            area_terminal: Rect::default(),
            tela_da_selecao: None,
            prs: HashMap::new(),
            pr_em_voo: HashSet::new(),
            pr_velho_em_voo: HashSet::new(),
            remocao_pedida: None,
            env_apagar_pedido: None,
            versao_envs: 0,
            pedidos_env: 0,
            caixas_env: 0,
            removendo: HashSet::new(),
            largura_prompt: 60,
            sugestao_desenhada: None,
            ultima_lista: Instant::now(),
            ultima_leitura: Instant::now(),
            contas: None,
            cfg,
        }
    }

    /// Reabre as sessões que estavam abertas da última vez (ou, sem nenhuma, abre uma nova na
    /// pasta do app) e começa a ler a lista de sessões. A pasta da linha de comando não abre uma
    /// sessão a mais: o atalho do menu também passa uma, e toda abertura pelo menu trocaria a
    /// sessão ativa guardada por uma vazia.
    pub fn iniciar(&mut self) {
        if self.cfg.escolher_conta {
            return self.abrir_tela_contas();
        }
        self.iniciar_sessoes(true);
    }

    /// O ``iniciar`` depois da conta escolhida. Sem ``conectar``, a sessão nova (quando nenhuma
    /// é reaberta) só sobe o processo na primeira mensagem.
    fn iniciar_sessoes(&mut self, conectar: bool) {
        // Os comandos e os modelos da última conexão: as sessões reabertas não sobem processo, e
        // sem eles o menu ``/`` ficaria vazio até a primeira mensagem. A conexão nova os troca.
        let catalogo = self.cfg.pasta_cache.as_deref().map(rats_claude::catalogo::arquivo).and_then(|a| rats_claude::catalogo::ler(&a));
        self.comandos = com_comandos_do_app(ler_comandos(catalogo.as_ref()));
        let modelos = ler_modelos(catalogo.as_ref());
        if !modelos.is_empty() {
            self.modelos = modelos;
            self.modelos_da_conta = true;
        }
        if !self.restaurar_abertas() {
            self.nova_sessao(None, None, false, conectar);
        }
        self.agendar_lista();
    }

    /// Reabre as sessões guardadas nas preferências, todas adiadas: nenhum processo do Claude
    /// Code sobe e nenhuma mensagem sai até a pessoa escrever numa delas. Fica de fora, sem
    /// erro, a sessão cuja pasta ou cujo transcript sumiu. Devolve se reabriu alguma.
    fn restaurar_abertas(&mut self) -> bool {
        // Relida aqui, e não no ``new``: vale a lista de quem gravou por último, até agora.
        let guardadas = prefs::ler(&self.cfg.preferencias);
        self.abertas_gravadas = (guardadas.sessoes_abertas, guardadas.sessao_ativa);
        let (abertas, ativa) = self.abertas_gravadas.clone();
        if abertas.is_empty() {
            return false;
        }
        // A lista de sessões ainda não chegou (ela é lida em segundo plano), e é dela que o
        // ``retomar`` tira quem está aberta em outro terminal: o registro é lido aqui, uma vez
        // para todas. Sem ele, uma sessão viva no tmux voltaria adiada, e a primeira mensagem
        // faria um ``--resume`` em cima do processo que já está com ela.
        let todos = self.reler_registro();
        let mut chave_ativa = None;
        for a in &abertas {
            let existe = std::path::Path::new(&a.cwd).is_dir() && sessoes::transcript_existe(&self.cfg.pasta_projetos, &a.id, &a.cwd);
            if !existe {
                continue;
            }
            let de_fora = outro_processo(&todos, &a.id).map(|r| r.tmux.clone());
            let chave = self.retomar_em(&a.id, Some(a.cwd.clone()), Some(de_fora));
            if chave_ativa.is_none() || ativa.as_deref() == Some(a.id.as_str()) {
                chave_ativa = Some(chave);
            }
        }
        let Some(chave) = chave_ativa else { return false };
        self.abrir(&chave);
        true
    }

    /// Grava nas preferências as sessões abertas (só as que já têm id, na ordem da lista) e a
    /// ativa, quando mudaram. Roda no ``tique``, e assim pega toda mudança (sessão aberta,
    /// fechada, trocada, que ganhou id ou foi para um worktree) sem depender de cada caminho
    /// lembrar de gravar, e de novo na saída (``encerrar_tudo``). Sair do app não fecha as
    /// sessões, e por isso não apaga a lista.
    fn guardar_abertas(&mut self, forcar: bool) {
        let abertas: Vec<prefs::SessaoAberta> = self
            .sessoes
            .iter()
            .filter_map(|s| Some(prefs::SessaoAberta { id: s.session_id.clone()?, cwd: s.cwd.clone() }))
            .collect();
        let ativa = self.ativa().and_then(|s| s.session_id.clone());
        let atual = (abertas, ativa);
        if atual == self.abertas_gravadas && !forcar {
            return;
        }
        let (lista, ativa) = atual.clone();
        // Com erro, o aviso sai uma vez, e a gravação tenta de novo na próxima mudança ou na
        // saída: tentar a cada ``tique`` encheria a tela de avisos.
        match self.gravar_preferencias(|p| (p.sessoes_abertas, p.sessao_ativa) = (lista, ativa)) {
            Ok(()) => self.abertas_falhou = false,
            Err(e) => {
                self.notificar(format!("não consegui guardar as sessões abertas: {e}"), Sev::Aviso);
                self.abertas_falhou = true;
            }
        }
        self.abertas_gravadas = atual;
    }

    // ------------------------------------------------------------------ apoio

    pub fn idx(&self, chave: &str) -> Option<usize> {
        self.sessoes.iter().position(|s| s.chave == chave)
    }

    pub fn ativa(&self) -> Option<&SessaoViva> {
        self.sessoes.iter().find(|s| s.chave == self.ativa)
    }

    pub fn ativa_mut(&mut self) -> Option<&mut SessaoViva> {
        let chave = self.ativa.clone();
        self.sessoes.iter_mut().find(|s| s.chave == chave)
    }

    pub fn notificar(&mut self, texto: impl Into<String>, sev: Sev) {
        let duracao = if sev == Sev::Info { 4 } else { 6 };
        self.toasts.push(Toast { texto: texto.into(), sev, ate: Instant::now() + Duration::from_secs(duracao) });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        self.sujo = true;
    }

    pub fn titulo_conversa(&self, s: &SessaoViva) -> String {
        if s.session_id.is_none() && !s.teve_turno {
            return "nova sessão".into();
        }
        let entrada = self.em_disco.iter().find(|i| Some(&i.session_id) == s.session_id.as_ref());
        let nome = entrada
            .and_then(|e| e.custom_title.clone().filter(|t| !t.is_empty()).or_else(|| Some(e.summary.clone()).filter(|t| !t.is_empty())))
            .or_else(|| s.titulo.clone().filter(|t| !t.is_empty()))
            .unwrap_or_else(|| s.session_id.as_deref().unwrap_or("").chars().take(8).collect());
        let pasta = if s.cwd.is_empty() { &self.cwd } else { &s.cwd };
        format!("{} › {}", nome_da_pasta(pasta), nome)
    }

    pub fn nome_modelo(&self, valor: Option<&str>) -> String {
        match valor {
            None | Some("") | Some("default") | Some("padrão") => "padrão".into(),
            v => nome_modelo(&self.modelos, v),
        }
    }

    /// Algo mudou no estado da sessão: avisa se for o caso e pede redesenho.
    pub fn mudou(&mut self, chave: &str) {
        self.sujo = true;
        let Some(i) = self.idx(chave) else { return };
        let atual = self.sessoes[i].estado();
        let anterior = self.estados.insert(chave.to_string(), atual.clone()).flatten();
        if atual != anterior && !self.sessoes[i].so_leitura {
            self.avisar(i, anterior.as_deref(), atual.as_deref());
        }
    }

    /// Sino e som quando a sessão passa a esperar você, porque ela para até você responder; a
    /// notificação só se você não está olhando para ela. O fim de um turno só avisa (com som) a quem
    /// não está olhando.
    fn avisar(&mut self, i: usize, anterior: Option<&str>, atual: Option<&str>) {
        if !self.cfg.avisos {
            return;
        }
        let s = &self.sessoes[i];
        let olhando = s.chave == self.ativa && self.app_focado;
        let titulo = format!("rtc · {}", self.titulo_conversa(s));
        let som = if atual == Some("esperando") {
            self.sino = true;
            if !olhando {
                (self.cfg.notificar)(&titulo, &s.conversa.motivo_da_espera(), self.ao_clicar(&s.chave));
            }
            avisos::SOM_ESPERANDO
        } else if atual == Some("terminou") && anterior == Some("processando") && !olhando {
            (self.cfg.notificar)(&titulo, "terminou", self.ao_clicar(&s.chave));
            avisos::SOM_TERMINOU
        } else {
            return;
        };
        if self.cfg.som {
            (self.cfg.tocar)(som);
        }
    }

    /// O clique na notificação da sessão ``chave``: chega ao app como uma mensagem, porque roda
    /// na thread que escuta o D-Bus.
    fn ao_clicar(&self, chave: &str) -> Option<avisos::AoClicar> {
        if !self.cfg.notificacao_abre_sessao {
            return None;
        }
        let (tx, chave) = (self.tx.clone(), chave.to_string());
        Some(Box::new(move || {
            let _ = tx.send(Msg::NotificacaoClicada { chave });
        }))
    }

    /// Abre a sessão da notificação clicada e pede a janela na frente. A sessão que já fechou
    /// não abre nada, mas a janela vem do mesmo jeito: o GNOME não a foca quando a notificação
    /// tem a ação.
    fn notificacao_clicada(&mut self, chave: &str) {
        if self.idx(chave).is_some() {
            self.ajuda = false;
            self.cancelar_temas();
            // Você veio responder à sessão: o foco preso no terminal dela vai para o cartão.
            if self.foco == Foco::Terminal {
                self.foco = Foco::Prompt;
            }
            self.abrir(chave);
        }
        self.pedir_foco = true;
    }

    // ------------------------------------------------------------------ sessões vivas

    pub fn nova_sessao(&mut self, session_id: Option<String>, cwd: Option<String>, so_leitura: bool, conectar: bool) -> String {
        self.contador += 1;
        let chave = format!("s{}", self.contador);
        let pasta = cwd.unwrap_or_else(|| self.cwd.clone());
        let mut conversa = Conversa::new(&pasta_curta(&pasta));
        conversa.titulo = "nova sessão".into();
        self.sessoes.push(SessaoViva {
            chave: chave.clone(),
            conversa,
            conexao: None,
            conectando: false,
            fila: vec![],
            geracao: 0,
            veredito: Veredito::pendente(),
            autorizado: Arc::new(AtomicBool::new(false)),
            uso_plano: false,
            modelo: self.modelo_inicial.clone(),
            esforco: self.esforco_inicial.clone(),
            modo: MODO_INICIAL.into(),
            session_id,
            titulo: None,
            uso: Uso::default(),
            tarefas: vec![],
            mcp: None,
            modelo_exibido: self.modelo_inicial.clone().unwrap_or_else(|| "padrão".into()),
            inicio_turno: None,
            tokens_turno: 0,
            fundo: vec![],
            fins_tarefa: HashMap::new(),
            teve_turno: false,
            atividade_ms: agora_ms(),
            rascunho: Editor::default(),
            sugestao: None,
            na_fila: 0,
            imagens: HashMap::new(),
            proxima_imagem: 1,
            cwd: pasta,
            so_leitura,
            adiada: !so_leitura && !conectar,
            tmux_pendente: None,
            modificado_lido: 0,
            estado_externo: None,
            tradutor: None,
            lidas: 0,
            lendo: false,
            cartao_assumir: None,
            worktree: self.cfg.worktree,
            criando_worktree: None,
            instrucao: None,
            apartes: vec![],
            envio: None,
            ultimo_uso: Instant::now(),
            agendou: false,
            soltou: false,
            medindo: false,
            conectar_ao_sair: false,
            vigiadas: HashMap::new(),
            em_worktree: false,
            estado_no_processo: false,
            modo_incerto: false,
            contagem_pendente: None,
            environment_pendente: false,
            modelo_escolhido: false,
            pastas_extras: vec![],
            esperando_environments: false,
        });
        let i = self.sessoes.len() - 1;
        // A sessão nova segue o environment do projeto; a retomada fica com o modelo dela.
        if self.sessoes[i].session_id.is_none() && !so_leitura {
            self.modelo_da_pasta(i);
        }
        self.atualizar_boas_vindas(i);
        self.abrir(&chave);
        if !so_leitura && conectar {
            self.conectar(&chave);
        }
        chave
    }

    /// A sessão ``i`` acabou de nascer e ninguém mexeu nela: sem turno, sem mensagem na fila.
    fn intocada(&self, i: usize) -> bool {
        let s = &self.sessoes[i];
        s.session_id.is_none()
            && !s.teve_turno
            && !s.so_leitura
            && s.inicio_turno.is_none()
            && s.fila.is_empty()
            && s.criando_worktree.is_none()
            && s.conversa.tem_boas_vindas()
    }

    /// Abre uma sessão nova em ``pasta``. Se a sessão aberta acabou de nascer e ninguém mexeu
    /// nela, ela mesma muda de pasta (reabrindo o processo do Claude Code lá), em vez de ficar
    /// uma sessão vazia para trás: o rascunho, as imagens coladas e o modo de permissão continuam
    /// os dela, e o modelo e o esforço também, se a pessoa os escolheu; senão, valem os da pasta
    /// nova (``modelo_da_pasta``).
    pub fn nova_sessao_em(&mut self, pasta: String) -> String {
        let pasta = std::fs::canonicalize(&pasta).map(|p| p.to_string_lossy().into_owned()).unwrap_or(pasta);
        let atual = self.ativa.clone();
        let chave = match self.idx(&atual).filter(|i| self.intocada(*i)) {
            Some(i) if self.sessoes[i].cwd == pasta => {
                self.abrir(&atual);
                return atual;
            }
            // Um shell aberto é trabalho em andamento (um ``npm run dev``): para outra pasta, a
            // sessão nova é outra, e o shell continua na dele.
            Some(i) if !self.terminais.contains_key(&atual) => {
                let s = &mut self.sessoes[i];
                if let Some(c) = s.conexao.take() {
                    tokio::spawn(async move { c.encerrar().await });
                }
                let mut conversa = Conversa::new(&pasta_curta(&pasta));
                conversa.titulo = "nova sessão".into();
                s.conversa = conversa;
                s.cwd = pasta.clone();
                // O modelo e o esforço que a pessoa escolheu ficam; os que vieram do environment
                // da pasta de antes dão lugar aos da pasta nova.
                if !s.modelo_escolhido {
                    self.modelo_da_pasta(i);
                }
                let s = &mut self.sessoes[i];
                // A trava e o uso são da conexão nova; a autorização de cobrança não passa adiante.
                s.autorizado = Arc::new(AtomicBool::new(false));
                s.uso = Uso::default();
                s.tarefas.clear();
                s.mcp = None;
                s.fundo.clear();
                s.fins_tarefa.clear();
                s.atividade_ms = agora_ms();
                self.estados.remove(&atual);
                self.atualizar_boas_vindas(i);
                self.abrir(&atual);
                // A geração nova descarta o que ainda chegar da conexão velha.
                self.conectar(&atual);
                atual
            }
            Some(_) | None => self.nova_sessao(None, Some(pasta.clone()), false, true),
        };
        self.notificar(format!("sessão nova em {}", pasta_curta(&pasta)), Sev::Info);
        // O git da pasta nova, para a caixa AMBIENTE.
        if !self.git.contains_key(&pasta) {
            self.agendar_lista();
        }
        chave
    }

    fn conectar(&mut self, chave: &str) {
        self.conectar_com(chave, true);
    }

    /// Abre o processo da sessão; com ``esperar``, só depois de os environments dizerem o que vale
    /// na pasta dela.
    fn conectar_com(&mut self, chave: &str, esperar: bool) {
        let Some(i) = self.idx(chave) else { return };
        let saindo = self.saindo.contains_key(&chave_de_saida(&self.sessoes[i]));
        if !saindo && esperar && self.espera_environments(&self.sessoes[i].cwd) {
            // O ``--add-dir`` só vale na abertura: o processo espera os environments, que a
            // leitura rápida traz antes da lista, e o que chegar até lá espera na fila. Como numa
            // conexão nova, a geração nova descarta o que ainda chegar de um processo de antes
            // (o da pasta de onde a sessão saiu), e marca esta espera: o prazo de uma espera
            // anterior não vale para ela. O prazo garante que o processo abre, com ou sem eles.
            let s = &mut self.sessoes[i];
            s.medindo = false;
            s.adiada = false;
            s.conectando = true;
            s.geracao += 1;
            s.esperando_environments = true;
            let (tx, chave, geracao) = (self.tx.clone(), chave.to_string(), s.geracao);
            tokio::spawn(async move {
                tokio::time::sleep(PRAZO_ENVIRONMENTS).await;
                let _ = tx.send(Msg::PrazoEnvironments { chave, geracao });
            });
            self.pedir_environments();
            return;
        }
        if !saindo && esperar && self.environments_presos && self.falta_environment(&self.sessoes[i].cwd) {
            // A leitura está presa: a sessão não espera por ela, mas fica sabendo, e outra leitura
            // começa, se a presa já passou do prazo.
            self.sessoes[i].conversa.adicionar_aviso("a leitura dos environments está presa, e a sessão abriu sem eles");
            self.sessoes[i].environment_pendente = false;
            self.pedir_environments();
        }
        // A sessão nova que ainda não tinha o environment da pasta (ela mudou para uma pasta
        // conhecida, ou parou de esperar) fica com o que vale agora, antes de o processo abrir.
        if !saindo && std::mem::take(&mut self.sessoes[i].environment_pendente) && !self.sessoes[i].modelo_escolhido {
            self.modelo_da_pasta(i);
            self.sessoes[i].environment_pendente = false;
        }
        let pastas_extras = self.pastas_extras_de(&self.sessoes[i].cwd);
        let s = &mut self.sessoes[i];
        if saindo {
            // O processo que a sessão soltou ainda está saindo (``soltar``): o novo abre quando ele
            // sair, e o que chegar até lá espera na fila.
            s.conectando = true;
            s.conectar_ao_sair = true;
            return;
        }
        s.medindo = false;
        s.adiada = false;
        s.conectando = true;
        s.esperando_environments = false;
        s.geracao += 1;
        // O processo novo não tem o que o anterior agendou.
        s.agendou = false;
        s.vigiadas.clear();
        s.em_worktree = false;
        s.estado_no_processo = false;
        s.modo_incerto = false;
        s.veredito = Veredito::pendente();
        s.pastas_extras = pastas_extras.clone();
        let op = Opcoes {
            cwd: s.cwd.clone(),
            retomar: s.session_id.clone(),
            modelo: s.modelo.clone(),
            esforco: s.esforco.clone(),
            modo: s.modo.clone(),
            executavel: self.cfg.executavel.clone(),
            instrucao: s.instrucao.clone(),
            sugestoes: self.cfg.sugestoes,
            pastas_extras,
            config_claude: self.cfg.config_claude.clone(),
        };
        let ctx = Contexto {
            chave: chave.to_string(),
            geracao: s.geracao,
            cwd: s.cwd.clone(),
            tx: self.tx_agente.clone(),
            autorizado: s.autorizado.clone(),
        };
        let tx = self.tx.clone();
        let (chave, geracao) = (chave.to_string(), s.geracao);
        tokio::spawn(async move {
            let res = Conexao::abrir(&op, ctx).await;
            if let Err(e) = tx.send(Msg::Conectou { chave, geracao, res }) {
                // O app fechou no meio: o processo não pode ficar órfão.
                if let Msg::Conectou { res: Ok((c, _)), .. } = e.0 {
                    c.encerrar().await;
                }
            }
        });
        self.sujo = true;
    }

    fn conectou(&mut self, chave: &str, geracao: u64, res: Result<(Arc<Conexao>, Value), String>) {
        let atual = self.idx(chave).filter(|i| self.sessoes[*i].geracao == geracao);
        let Some(i) = atual else {
            // Conexão de uma sessão que já foi fechada (ou refeita): fecha o processo.
            if let Ok((c, _)) = res {
                tokio::spawn(async move { c.encerrar().await });
            }
            return;
        };
        self.sessoes[i].conectando = false;
        let fila = std::mem::take(&mut self.sessoes[i].fila);
        match res {
            Ok((conexao, info)) => {
                // O uso extra que o app já sabe que está em uso, para a sessão que soltou o processo
                // parada: ela perdeu o AUTORIZO e o veredito da camada 3 junto com o processo, e a
                // camada 1 sozinha liberaria a assinatura (decisão da pessoa em 14/12/2026).
                let extra = self.sessoes[i].soltou.then(|| self.aviso_de_uso_extra()).flatten();
                let s = &mut self.sessoes[i];
                s.conexao = Some(conexao.clone());
                s.ultimo_uso = Instant::now();
                // Só agora: enquanto o processo abria, ela não era uma que acabou de terminar.
                s.soltou = false;
                // Camada 1: a conta, antes de qualquer mensagem ao modelo.
                s.veredito = avaliar_conta(Some(&info));
                if let Some(v) = extra.filter(|_| s.veredito.liberado && !s.autorizado.load(Ordering::SeqCst)) {
                    s.veredito = v;
                }
                s.uso_plano = tem_capacidade(Some(&info), CAPACIDADE_USO_DESTACADO);
                let lidos = ler_comandos(Some(&info));
                // Com os do app já somados: é assim que ``self.comandos`` está, e a comparação
                // abaixo daria sempre diferente sem eles.
                let comandos = (!lidos.is_empty()).then(|| com_comandos_do_app(lidos));
                let modelos = ler_modelos(Some(&info));
                // Só com as duas listas, para uma resposta sem uma delas não apagar a guardada; e
                // também quando o arquivo sumiu (o cache pode ser apagado a qualquer hora).
                if let (Some(arquivo), Some(comandos)) = (self.cfg.pasta_cache.as_deref().map(rats_claude::catalogo::arquivo), &comandos) {
                    let mudou = *comandos != self.comandos || modelos != self.modelos || !arquivo.exists();
                    if !modelos.is_empty() && mudou {
                        // É só cache: sem gravar, a próxima abertura mostra as listas de antes.
                        let _ = rats_claude::catalogo::gravar(&arquivo, &info);
                    }
                }
                if let Some(comandos) = comandos {
                    self.comandos = comandos;
                }
                if !modelos.is_empty() {
                    self.modelos = modelos;
                    self.modelos_da_conta = true;
                }
                if !self.sessoes[i].liberado() {
                    self.mostrar_cobranca(chave);
                }
                self.atualizar_contexto(chave);
                self.atualizar_uso_plano(Some(chave));
                for acao in fila {
                    match acao {
                        Acao::Enviar(texto) => self.fazer_envio(chave, &texto),
                        Acao::Aparte { id, pergunta } => self.fazer_aparte(chave, id, &pergunta),
                        outra => self.executar_config(conexao.clone(), outra),
                    }
                }
            }
            Err(erro) => {
                self.sessoes[i].conversa.adicionar_aviso(&format!("não consegui abrir a sessão: {erro}"));
                for acao in fila {
                    match acao {
                        Acao::Enviar(texto) => {
                            self.sessoes[i].inicio_turno = None;
                            self.sessoes[i].conversa.adicionar_aviso(&format!("erro: {erro}"));
                            // A mensagem não saiu: o texto volta, para a pessoa mandar de novo.
                            self.devolver_texto(chave, &texto);
                        }
                        Acao::Aparte { id, pergunta } => {
                            self.sessoes[i].conversa.responder_aparte(id, RespostaAparte::Falhou(format!("a sessão não abriu: {erro}")));
                            self.devolver_texto(chave, &format!("/btw {pergunta}"));
                        }
                        _ => self.notificar(format!("não deu certo: {erro}"), Sev::Erro),
                    }
                }
            }
        }
        self.mudou(chave);
    }

    fn executar_config(&self, conexao: Arc<Conexao>, acao: Acao) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let r = match acao {
                Acao::Modelo { modelo, esforco, mudou_modelo, mudou_esforco } => {
                    let mut r = Ok(());
                    if mudou_modelo {
                        r = conexao.trocar_modelo(modelo.as_deref()).await;
                    }
                    if r.is_ok() && mudou_esforco {
                        r = conexao.trocar_esforco(esforco.as_deref()).await;
                    }
                    r
                }
                Acao::Modo(m) => conexao.trocar_modo(&m).await,
                Acao::Enviar(_) | Acao::Aparte { .. } => Ok(()),
            };
            if let Err(e) = r {
                let _ = tx.send(Msg::Notificar(format!("não deu certo: {e}"), Sev::Erro));
            }
        });
    }

    /// Faz já, se a sessão está conectada; espera a conexão, se ela está abrindo; senão, só guarda
    /// (a próxima conexão já abre com a escolha).
    fn configurar(&mut self, chave: &str, acao: Acao) {
        let Some(i) = self.idx(chave) else { return };
        if let Some(c) = self.sessoes[i].conexao.clone() {
            self.sessoes[i].ultimo_uso = Instant::now();
            self.executar_config(c, acao);
        } else if self.sessoes[i].conectando {
            self.sessoes[i].fila.push(acao);
        }
    }

    /// Mostra a sessão no centro sem mexer em nenhuma outra.
    pub fn abrir(&mut self, chave: &str) {
        let trocou = self.ativa != chave;
        // O diff é de uma sessão só: abrir outra fecha o painel.
        if self.diff.as_ref().is_some_and(|d| d.chave != chave) {
            self.diff = None;
        }
        if trocou {
            let rascunho = std::mem::take(&mut self.editor);
            if let Some(s) = self.ativa_mut() {
                s.rascunho = rascunho;
            }
        }
        self.ativa = chave.to_string();
        self.nav = None;
        self.busca_original = None;
        self.valor_navegado = None;
        self.menu.fechar();
        self.seletor.aberto = false;
        self.pastas.aberto = false;
        self.fundo_destaque = 0;
        let Some(i) = self.idx(chave) else { return };
        // Reabrir a sessão que já está aberta não troca o que está no prompt pelo rascunho velho.
        if trocou {
            self.editor = self.sessoes[i].rascunho.clone();
            // A adiada pode ter ganhado mensagens de outro processo enquanto estava atrás de
            // outra, se a lista mostra o transcript mudado (a primeira leitura, a do
            // ``retomar``, ainda não voltou quando ``lidas`` é 0).
            if self.sessoes[i].adiada && self.sessoes[i].lidas > 0 && !self.sessoes[i].lendo {
                let id = self.sessoes[i].session_id.clone();
                let modificado = self.em_disco.iter().find(|e| Some(&e.session_id) == id.as_ref()).map(|e| e.last_modified).unwrap_or(0);
                if modificado > self.sessoes[i].modificado_lido {
                    self.sessoes[i].modificado_lido = modificado;
                    self.ler_novas(chave, None);
                }
            }
        }
        self.dica = DICA_PROMPT.into();
        // Outra sessão: o foco preso no terminal da anterior não passa ao shell desta.
        if trocou && self.foco == Foco::Terminal {
            self.foco = Foco::Prompt;
        }
        self.focar_pendente_ou_prompt();
        self.sujo = true;
    }

    /// O foco vai para o cartão que espera você; sem nenhum, para o prompt.
    pub fn focar_pendente_ou_prompt(&mut self) {
        if self.foco_preso_no_terminal() {
            return;
        }
        let Some(s) = self.ativa() else { return };
        self.foco = match s.conversa.pendente() {
            Some(p) => Foco::Cartao(p),
            None if s.so_leitura => match s.cartao_assumir {
                Some(c) if s.conversa.itens.get(c).map(|i| i.item.focavel()).unwrap_or(false) => Foco::Cartao(c),
                _ => Foco::Sessoes,
            },
            None => Foco::Prompt,
        };
        self.sujo = true;
    }

    pub fn retomar(&mut self, session_id: &str) {
        self.retomar_em(session_id, None, None);
    }

    /// Relê o registro de ``~/.claude/sessions``: guarda em ``self.registro`` o processo mais
    /// novo de cada sessão (o que a lista usa) e devolve todos.
    fn reler_registro(&mut self) -> Vec<SessaoRegistrada> {
        let todos = registro::ler_todos(&self.cfg.pasta_registro);
        self.registro = registro::agrupar(todos.clone());
        todos
    }

    /// Abre a sessão ``session_id`` do disco, na pasta ``cwd`` quando ela é dada (a guardada nas
    /// preferências), e devolve a chave dela no app. ``de_fora``, quando dado (quem chama já leu
    /// o registro), é o painel do tmux do outro processo que está com ela, ou ``None`` sem nenhum.
    fn retomar_em(&mut self, session_id: &str, cwd: Option<String>, de_fora: Option<Option<String>>) -> String {
        if let Some(s) = self.sessoes.iter().find(|s| s.session_id.as_deref() == Some(session_id)) {
            let chave = s.chave.clone();
            self.abrir(&chave);
            return chave;
        }
        let entrada = self.entradas.iter().find(|e| e.chave == session_id).cloned();
        // Uma sessão fora da lista (um link da conversa leva a qualquer uma) tem a pasta lida do
        // disco: sem ela, a sessão abriria na pasta do app.
        let cwd = cwd
            .filter(|c| !c.is_empty())
            .or_else(|| entrada.as_ref().and_then(|e| e.cwd.clone()))
            .or_else(|| sessoes::info_sessao(&self.cfg.pasta_projetos, session_id, None).and_then(|i| i.cwd))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| self.cwd.clone());
        // Fora da lista (a de um link), quem diz se outro terminal está com a sessão é o
        // registro, lido agora: o da última leitura da lista pode ser de segundos atrás. A sessão
        // aberta neste app já voltou lá em cima.
        let de_fora = match (de_fora, entrada) {
            (Some(d), _) => d,
            (None, Some(e)) => e.viva_fora.then(|| self.registro.get(session_id).map(|r| r.tmux.clone()).unwrap_or_default()),
            (None, None) => {
                let todos = self.reler_registro();
                outro_processo(&todos, session_id).map(|r| r.tmux.clone())
            }
        };
        let viva_fora = de_fora.is_some();
        // Só ler não precisa do processo do Claude Code (uns 200 MB cada, até fechar a sessão):
        // ele abre na primeira mensagem, retomando a sessão, pelo mesmo caminho da reconexão.
        let chave = self.nova_sessao(Some(session_id.to_string()), Some(cwd.clone()), viva_fora, false);
        let i = self.idx(&chave).unwrap();
        self.sessoes[i].teve_turno = true;
        self.sessoes[i].tradutor = Some(Tradutor::new(Some(&cwd)));
        self.ler_novas(&chave, de_fora);
        let titulo = self.titulo_conversa(&self.sessoes[i]);
        self.sessoes[i].conversa.titulo = titulo;
        self.mudou(&chave);
        chave
    }

    /// Abre a sessão de um link da conversa, pelo id inteiro ou pelo começo dele. Um começo que
    /// não bate com nenhuma sessão, ou que bate com mais de uma, só avisa: abrir a sessão errada
    /// seria pior.
    pub fn abrir_link_sessao(&mut self, prefixo: &str) {
        let mut ids = self.ids_sessoes.clone();
        ids.extend(self.sessoes.iter().filter_map(|s| s.session_id.clone()));
        ids.sort();
        ids.dedup();
        match link_sessao::resolver(&ids, prefixo) {
            Achado::Uma(id) => self.retomar(&id),
            Achado::Nenhuma => self.notificar(format!("nenhuma sessão tem o id {prefixo}"), Sev::Aviso),
            Achado::Varias(n) => self.notificar(format!("{n} sessões começam com {prefixo}: o link precisa de mais do id"), Sev::Aviso),
        }
    }

    /// Lê, em segundo plano, as mensagens do transcript que ainda não estão na tela.
    fn ler_novas(&mut self, chave: &str, tmux: Option<String>) {
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        let Some(id) = s.session_id.clone() else { return };
        if s.lendo {
            if tmux.is_some() {
                s.tmux_pendente = tmux;
            }
            return;
        }
        s.lendo = true;
        let (cwd, desde, pasta, tx, chave) = (s.cwd.clone(), s.lidas, self.cfg.pasta_projetos.clone(), self.tx.clone(), chave.to_string());
        tokio::task::spawn_blocking(move || {
            let mensagens = sessoes::mensagens_sessao(&pasta, &id, Some(&cwd), desde);
            let janela = tmux.map(|t| registro::janela_tmux(&t));
            let _ = tx.send(Msg::Historico { chave, mensagens, janela, erro: None });
        });
    }

    fn historico_lido(&mut self, chave: &str, mensagens: Vec<MensagemSessao>, janela: Option<Option<String>>, erro: Option<String>) {
        let Some(i) = self.idx(chave) else { return };
        self.sessoes[i].lendo = false;
        if let Some(tmux) = self.sessoes[i].tmux_pendente.take() {
            // Esta leitura saiu antes do pedido do cartão: o que ela trouxe entra, e outra leitura
            // sai já com o cartão.
            self.historico_lido(chave, mensagens, None, erro);
            self.ler_novas(chave, Some(tmux));
            return;
        }
        if let Some(e) = erro {
            if self.sessoes[i].lidas == 0 {
                self.notificar(format!("não consegui ler o histórico: {e}"), Sev::Aviso);
            }
            return;
        }
        let novas = mensagens.len();
        self.sessoes[i].lidas += novas;
        let mut tradutor = self.sessoes[i].tradutor.take().unwrap_or_else(|| Tradutor::new(Some(&self.sessoes[i].cwd)));
        for m in &mensagens {
            for ev in tradutor.traduzir_historico(&m.tipo, &m.message) {
                self.desenhar_evento(chave, ev);
            }
        }
        let i = self.idx(chave).unwrap();
        self.sessoes[i].tradutor = Some(tradutor);
        // A pessoa pode ter assumido a sessão (``F6``) enquanto a leitura corria: aí não há mais
        // o que assumir.
        if let Some(onde) = janela.filter(|_| self.sessoes[i].so_leitura) {
            let id = self.sessoes[i].session_id.clone().unwrap_or_default();
            self.sessoes[i].estado_externo = self.registro.get(&id).and_then(|r| r.estado()).map(str::to_string);
            let n = self.sessoes[i].conversa.adicionar_cartao(Item::Assumir(CartaoAssumir { onde, resolvido: false }));
            self.sessoes[i].cartao_assumir = Some(n);
            if self.ativa == chave && !self.foco_preso_no_terminal() {
                self.foco = Foco::Cartao(n);
            }
        } else if novas > 0 && self.sessoes[i].so_leitura && self.sessoes[i].lidas > novas {
            self.sessoes[i].atividade_ms = agora_ms();
        }
        self.mudou(chave);
    }

    /// A pessoa escolheu mandar mensagens daqui: abre o processo e libera o prompt.
    pub fn assumir(&mut self, chave: &str) {
        let Some(i) = self.idx(chave) else { return };
        if !self.sessoes[i].so_leitura {
            return;
        }
        if let Some(c) = self.sessoes[i].cartao_assumir {
            if let Item::Assumir(k) = &mut self.sessoes[i].conversa.itens[c].item {
                k.resolvido = true;
            }
            self.sessoes[i].conversa.itens[c].mudou();
        }
        self.sessoes[i].so_leitura = false;
        self.sessoes[i].tmux_pendente = None;
        self.conectar(chave);
        if self.ativa == chave {
            self.foco = Foco::Prompt;
        }
        self.mudou(chave);
    }

    // ------------------------------------------------------------------ lista de sessões

    pub fn agendar_lista(&mut self) {
        self.ultima_lista = Instant::now();
        if self.lista_em_voo.swap(true, Ordering::SeqCst) {
            return;
        }
        let codigos = rats_claude::modelo::codigos_na_busca(&self.busca.texto);
        self.codigos_listados = codigos.clone();
        let abertas: Vec<String> = self.sessoes.iter().filter_map(|s| s.session_id.clone()).collect();
        let (cache, em_voo, tx) = (self.cache_lista.clone(), self.lista_em_voo.clone(), self.tx.clone());
        let (pasta_registro, pasta_projetos) = (self.cfg.pasta_registro.clone(), self.cfg.pasta_projetos.clone());
        let pastas_git: HashSet<String> = self.sessoes.iter().map(|s| s.cwd.clone()).chain([self.cwd.clone()]).filter(|c| !c.is_empty()).collect();
        let pastas_app: Vec<String> = pastas_git.iter().cloned().collect();
        let cache_projetos = self.cache_projetos.clone();
        let arquivo_environments = self.cfg.arquivo_environments.clone();
        let (arquivo_rtc, versao_envs) = (self.cfg.arquivo_environments_rtc.clone(), self.versao_envs);
        tokio::task::spawn_blocking(move || {
            let git = pastas_git.into_iter().map(|c| {
                let info = ambiente::ler_git(&c);
                (c, info)
            });
            let _ = tx.send(Msg::Git(git.collect()));
            let (mut em_disco, achadas, ids) = {
                let mut cache = cache.lock().unwrap();
                let mut lista = cache.listar(LIMITE_LISTA);
                let mut vistas: HashSet<String> = lista.iter().map(|i| i.session_id.clone()).collect();
                // As sessões abertas no app ficam, mesmo fora das recentes (uma que a pesquisa
                // achou, por exemplo): sem elas, a sessão perde o nome.
                for info in cache.com_ids(&abertas) {
                    if vistas.insert(info.session_id.clone()) {
                        lista.push(info);
                    }
                }
                // Com um código na pesquisa, entram também as sessões antigas que o têm.
                let mut achadas = HashSet::new();
                for info in cache.com_codigo(&codigos) {
                    if vistas.insert(info.session_id.clone()) {
                        achadas.insert(info.session_id.clone());
                        lista.push(info);
                    }
                }
                (lista, achadas, cache.ids())
            };
            let registro = registro::ler_registro(&pasta_registro);
            // Uma sessão viva fica na lista de qualquer jeito, e não só pela pesquisa.
            let da_pesquisa: HashSet<String> = achadas.into_iter().filter(|id| !registro.contains_key(id)).collect();
            // As sessões vivas entram sempre, mesmo as que não estão entre as recentes.
            let conhecidas: HashSet<String> = em_disco.iter().map(|i| i.session_id.clone()).collect();
            for (id, r) in &registro {
                if conhecidas.contains(id) {
                    continue;
                }
                let cwd = Some(r.cwd.as_str()).filter(|c| !c.is_empty());
                if let Some(info) = sessoes::info_sessao(&pasta_projetos, id, cwd) {
                    em_disco.push(info);
                }
            }
            // O git roda uma vez por pasta nova; as já vistas vêm do cache.
            let pastas = em_disco
                .iter()
                .filter_map(|i| i.cwd.as_deref())
                .chain(registro.values().map(|r| r.cwd.as_str()))
                .chain(pastas_app.iter().map(String::as_str))
                .map(|c| c.trim_end_matches('/'));
            let projetos = cache_projetos.lock().unwrap().mapa(pastas);
            // Os projetos cuja pasta existe ganham o ``+`` na lista; o disco é olhado aqui, fora do desenho.
            let existem = projetos
                .iter()
                .flat_map(|(pasta, projeto)| [pasta, projeto])
                .filter(|p| p.starts_with('/') && std::path::Path::new(p.as_str()).is_dir())
                .cloned()
                .collect();
            // O arquivo dos environments é pequeno: relê a cada vez, e um environment novo no app
            // aparece na próxima atualização da lista. O dos do rtc é relido também: assim entra
            // o que outra janela do rtc criou.
            let rotulos = ler_rotulos(arquivo_environments.as_deref(), &arquivo_rtc, |c| cache_projetos.lock().unwrap().resolver(c));
            em_voo.store(false, Ordering::SeqCst);
            let _ = tx.send(Msg::Lista { em_disco, registro, projetos, existem, rotulos, ids, da_pesquisa, codigos, versao_envs });
        });
    }

    /// Junta disco, registro e sessões do app nas linhas da lista.
    pub fn atualizar_entradas(&mut self) {
        let no_app: Vec<SessaoNoApp> = self.sessoes.iter().filter(|s| s.teve_turno || s.session_id.is_some()).map(SessaoViva::no_app).collect();
        self.entradas =
            montar_lista(&self.em_disco, chrono::Local::now(), registro::inicio_do_boot_ms(), Some(&self.cwd), &self.registro, &no_app, &self.projetos, &self.ordem_projetos);
        aplicar_rotulos(&mut self.entradas, &self.rotulos);
        self.guardar_projetos_novos();
        // A lista pode ter mudado: o arrasto de um cabeçalho espera os alvos do próximo desenho.
        if let Some(a) = self.arrasto_grupo.as_mut() {
            a.esperando_desenho = true;
        }
    }

    /// Põe no fim da ordem dos grupos os projetos que apareceram agora na lista, e grava. A lista
    /// já os pôs depois dos conhecidos, nessa mesma ordem: ela não muda.
    fn guardar_projetos_novos(&mut self) {
        // Uma sessão antiga que só a pesquisa trouxe não põe o projeto dela na ordem guardada.
        let fixas = self.entradas.iter().filter(|e| !self.da_pesquisa.contains(&e.chave));
        let novos = rats_claude::modelo::projetos_novos(fixas, &self.ordem_projetos);
        if novos.is_empty() {
            return;
        }
        // Outra janela pode ter guardado projetos depois que esta abriu: vale a ordem do arquivo,
        // e os desta entram no fim.
        let mut ordem = Vec::new();
        let gravou = self.gravar_preferencias(|p| {
            for n in novos.iter().chain(&self.ordem_projetos) {
                if !p.ordem_projetos.contains(n) {
                    p.ordem_projetos.push(n.clone());
                }
            }
            ordem = p.ordem_projetos.clone();
        });
        // Sem gravar, a ordem vale só nesta janela. Com um arrasto em andamento, também: a do
        // arquivo desfaria uma troca dele que ainda não foi gravada, e o soltar grava a desta.
        if gravou.is_err() || self.arrasto_grupo.is_some() {
            ordem = self.ordem_projetos.iter().chain(&novos).cloned().collect();
        }
        self.ordem_projetos = ordem;
    }

    /// A chave da linha da sessão aberta na lista.
    pub fn chave_ativa_na_lista(&self) -> Option<String> {
        self.ativa().map(|s| s.session_id.clone().unwrap_or_else(|| s.chave.clone()))
    }

    /// Grava só o que mudou: relê o arquivo, que outra janela do rtc pode ter gravado depois que
    /// esta abriu, troca o campo e grava, com o arquivo travado (``prefs::mudar``). Assim uma
    /// janela não desfaz a escolha da outra, nem quando as duas gravam ao mesmo tempo.
    fn gravar_preferencias(&self, mudar: impl FnOnce(&mut prefs::Preferencias)) -> std::io::Result<()> {
        prefs::mudar(&self.cfg.preferencias, mudar)
    }

    /// A lista está filtrada pela pesquisa.
    pub fn filtrando(&self) -> bool {
        !self.busca.texto.trim().is_empty()
    }

    /// Depois de mudar o texto da pesquisa: se os códigos de sessão dela mudaram, pede a lista de
    /// novo, para as sessões antigas com o código entrarem (ou saírem). Com uma lista já em voo, o
    /// pedido fica para quando ela chegar (veja ``Msg::Lista``).
    pub fn pesquisa_mudou(&mut self) {
        self.podar_da_pesquisa();
        if rats_claude::modelo::codigos_na_busca(&self.busca.texto) != self.codigos_listados {
            self.agendar_lista();
        }
    }

    /// Tira da lista as sessões que só a pesquisa trouxe e que não casam mais com ela, sem esperar
    /// a lista nova: sem a pesquisa, elas apareceriam por um instante na lista inteira. Vale
    /// também para uma lista pedida com um código que já saiu da pesquisa. As abertas no app
    /// ficam: sem elas, a sessão perde o nome.
    fn podar_da_pesquisa(&mut self) {
        let codigos = rats_claude::modelo::codigos_na_busca(&self.busca.texto);
        let abertas: HashSet<&str> = self.sessoes.iter().filter_map(|s| s.session_id.as_deref()).collect();
        let fora: HashSet<String> = self
            .da_pesquisa
            .iter()
            .filter(|id| !abertas.contains(id.as_str()))
            .filter(|id| !codigos.iter().any(|c| sessoes::codigo_casa(c, &id.to_ascii_lowercase())))
            .cloned()
            .collect();
        if !fora.is_empty() {
            self.em_disco.retain(|i| !fora.contains(&i.session_id));
            self.da_pesquisa.retain(|id| !fora.contains(id));
        }
    }

    /// A lista ainda não tem o que a pesquisa procura: a pesquisa tem um código com que a lista que
    /// chegou não foi montada, ou um ctrl+v ainda está lendo o texto. Um Enter agora abriria a
    /// sessão errada, ou nenhuma (veja ``esperar_a_lista``). Um código que só saiu da pesquisa não
    /// atrasa nada: as sessões dele já saíram da lista (veja ``podar_da_pesquisa``).
    pub fn lista_atrasada(&self) -> bool {
        self.colando > 0 || !self.codigos_pendentes().is_empty()
    }

    /// Os códigos da pesquisa com que a lista que chegou não foi montada.
    pub(super) fn codigos_pendentes(&self) -> Vec<String> {
        rats_claude::modelo::codigos_na_busca(&self.busca.texto).into_iter().filter(|c| !self.codigos_recebidos.contains(c)).collect()
    }

    /// O foco vai para a pesquisa da lista.
    pub fn focar_busca(&mut self) {
        self.seletor.aberto = false;
        self.pastas.aberto = false;
        self.foco = Foco::Busca;
        self.lista_destaque = "?".into();
        self.lista_fixa = false;
        self.sujo = true;
    }

    /// O grupo de ``projeto`` está recolhido. O das temporárias começa recolhido: para ele,
    /// estar em ``recolhidos`` quer dizer o contrário (aberto).
    pub fn recolhido(&self, projeto: &str) -> bool {
        self.recolhidos.contains(projeto) != (projeto == projetos::TEMPORARIAS)
    }

    /// Recolhe (``Some(true)``), abre (``Some(false)``) ou alterna (``None``) o grupo de ``projeto``.
    pub fn recolher_grupo(&mut self, projeto: &str, recolher: Option<bool>) {
        let agora = self.recolhido(projeto);
        let quer = recolher.unwrap_or(!agora);
        if quer == agora {
            return;
        }
        // Trocar o estado é sempre pôr ou tirar o projeto de ``recolhidos``.
        if !self.recolhidos.remove(projeto) {
            self.recolhidos.insert(projeto.to_string());
        }
        let dentro = self.recolhidos.contains(projeto);
        let gravado = self.gravar_preferencias(|p| {
            p.recolhidos.retain(|x| x != projeto);
            if dentro {
                p.recolhidos.push(projeto.to_string());
                p.recolhidos.sort();
            }
        });
        if let Err(e) = gravado {
            self.notificar(format!("não consegui guardar os grupos recolhidos: {e}"), Sev::Erro);
        }
    }

    /// Mostra o grupo de ``projeto`` inteiro (``Some(true)``), só com as sessões em execução e
    /// as recentes (``Some(false)``), ou alterna (``None``). O destaque fica na linha de ver todas
    /// ou ver menos, que é a última do grupo nos dois casos.
    pub fn mostrar_grupo_inteiro(&mut self, projeto: &str, inteiro: Option<bool>) {
        let quer = inteiro.unwrap_or(!self.grupos_inteiros.contains(projeto));
        if quer {
            self.grupos_inteiros.insert(projeto.to_string());
        } else {
            self.grupos_inteiros.remove(projeto);
        }
        self.lista_fixa = false;
        self.sujo = true;
    }

    /// O projeto da linha ``chave`` da lista: o do cabeçalho ou o da linha de ver todas do
    /// grupo, ou o grupo da sessão.
    pub fn projeto_da_linha(&self, chave: &str) -> Option<String> {
        match chave.strip_prefix('#').or_else(|| chave.strip_prefix('*')) {
            Some(p) => Some(p.to_string()),
            None => self.entradas.iter().find(|e| e.chave == chave).map(|e| e.projeto.clone()),
        }
    }

    /// Os grupos que a lista mostra agora e que podem trocar de lugar, de cima para baixo: os da
    /// ordem guardada. "sem pasta" e as temporárias ficam sempre no fim, e o grupo que só a
    /// pesquisa trouxe não tem lugar guardado.
    pub fn grupos_moviveis(&self) -> Vec<String> {
        desenho::fileiras(self)
            .iter()
            .filter_map(|f| match f {
                desenho::Fileira::Grupo(i) => Some(self.entradas[*i].projeto.clone()),
                _ => None,
            })
            .filter(|p| self.ordem_projetos.contains(p))
            .collect()
    }

    /// Troca o grupo da linha ``chave`` de lugar com o grupo de cima (``passo`` −1) ou o de baixo
    /// (+1) que a lista mostra.
    pub fn mover_grupo_da_linha(&mut self, chave: &str, passo: i32) {
        let Some(projeto) = self.projeto_da_linha(chave) else { return };
        let grupos = self.grupos_moviveis();
        let Some(i) = grupos.iter().position(|p| *p == projeto) else { return };
        let vizinho = if passo < 0 { i.checked_sub(1) } else { Some(i + 1) };
        if let Some(alvo) = vizinho.and_then(|j| grupos.get(j)).cloned()
            && self.mover_grupo(&projeto, &alvo, passo < 0)
        {
            self.guardar_ordem(&projeto);
        }
    }

    /// Põe o grupo de ``projeto`` logo antes (``antes``) ou logo depois do grupo de ``alvo``, só
    /// nesta janela; ``guardar_ordem`` grava. Diz se a ordem mudou.
    pub fn mover_grupo(&mut self, projeto: &str, alvo: &str, antes: bool) -> bool {
        let ordem = rats_claude::modelo::mover_projeto(&self.ordem_projetos, projeto, alvo, antes);
        if ordem == self.ordem_projetos {
            return false;
        }
        self.ordem_projetos = ordem;
        self.atualizar_entradas();
        self.sujo = true;
        true
    }

    /// Grava o lugar novo do grupo de ``projeto``. Outra janela pode ter mudado a ordem do
    /// arquivo depois que esta a leu, e gravar a ordem inteira desfaria a mudança dela: só a
    /// deste grupo vai para o arquivo, presa ao vizinho que ele tem agora na lista (o de cima,
    /// ou o de baixo quando ele é o primeiro). A janela fica com a ordem que o arquivo deu.
    pub fn guardar_ordem(&mut self, projeto: &str) {
        // Fora da tela (uma pesquisa o escondeu), ou sem vizinho na tela, o vizinho sai da ordem
        // desta janela.
        let mut grupos = self.grupos_moviveis();
        if grupos.len() < 2 || !grupos.iter().any(|g| g == projeto) {
            grupos = self.ordem_projetos.clone();
        }
        let Some(i) = grupos.iter().position(|g| g == projeto) else { return };
        let (vizinho, antes) = match i.checked_sub(1) {
            Some(j) => (grupos[j].clone(), false),
            None => match grupos.get(1) {
                Some(g) => (g.clone(), true),
                None => return,
            },
        };
        let mut ordem = Vec::new();
        let gravou = self.gravar_preferencias(|p| {
            // Os projetos que só esta janela conhece entram no fim, como em ``guardar_projetos_novos``.
            for n in &self.ordem_projetos {
                if !p.ordem_projetos.contains(n) {
                    p.ordem_projetos.push(n.clone());
                }
            }
            p.ordem_projetos = rats_claude::modelo::mover_projeto(&p.ordem_projetos, projeto, &vizinho, antes);
            ordem = p.ordem_projetos.clone();
        });
        match gravou {
            Ok(()) if ordem != self.ordem_projetos => {
                self.ordem_projetos = ordem;
                self.atualizar_entradas();
            }
            Ok(()) => {}
            Err(e) => self.notificar(format!("não consegui guardar a ordem dos grupos: {e}"), Sev::Erro),
        }
    }

    /// Acaba o arrasto de um cabeçalho de grupo sem o botão subir (o app perdeu o foco): a
    /// ordem que ele deixou fica guardada, e não conta como clique.
    pub fn largar_arrasto_grupo(&mut self) {
        if let Some(a) = self.arrasto_grupo.take() {
            self.acabar_arrasto_grupo(&a);
        }
    }

    /// O fim de um arrasto de cabeçalho, com ou sem o botão subir: a lista volta a seguir o
    /// destaque como antes, e a ordem que ele deixou fica guardada.
    pub fn acabar_arrasto_grupo(&mut self, a: &ArrastoGrupo) {
        self.lista_fixa = a.lista_fixa_antes;
        self.sujo = true;
        if a.moveu {
            self.guardar_ordem(&a.chave[1..]);
        }
    }

    /// A pasta do projeto da linha ``chave`` da lista (cabeçalho ou sessão), se dá para abrir
    /// uma sessão nela: ``sem pasta`` e as temporárias não têm uma.
    pub fn pasta_do_projeto(&self, chave: &str) -> Option<String> {
        self.projeto_da_linha(chave).filter(|p| self.pastas_que_existem.contains(p))
    }

    /// Os projetos da lista, o mais ativo primeiro, os das sessões abertas e a pasta do app.
    /// Uma sessão num worktree conta pelo repositório dela; as temporárias não contam.
    fn pastas_recentes(&self) -> Vec<String> {
        let projeto = |cwd: &String| {
            let c = cwd.trim_end_matches('/');
            self.projetos.get(c).cloned().unwrap_or_else(|| c.to_string())
        };
        let mut v: Vec<String> = vec![];
        // O projeto da sessão aberta vem primeiro: Enter logo de cara abre a sessão nova nele.
        let ativa = self.ativa().map(|s| projeto(&s.cwd));
        let abertas = self.sessoes.iter().map(|s| projeto(&s.cwd));
        for p in ativa.into_iter().chain(self.entradas.iter().map(|e| e.projeto.clone())).chain(abertas).chain([projeto(&self.cwd)]) {
            if p.starts_with('/') && !projetos::eh_temporaria(&p, &self.cfg.pastas_temporarias) && !v.contains(&p) {
                v.push(p);
            }
        }
        v
    }

    /// O projeto de ``cwd`` (o repositório de um worktree), se não é uma pasta temporária.
    fn projeto_da_pasta(&self, cwd: &str) -> Option<String> {
        let c = cwd.trim_end_matches('/');
        let p = self.projetos.get(c).cloned().unwrap_or_else(|| c.to_string());
        Some(p).filter(|p| p.starts_with('/') && !projetos::eh_temporaria(p, &self.cfg.pastas_temporarias))
    }

    /// O que o environment do projeto de ``cwd`` configura, se o projeto tem um.
    fn config_da_pasta(&self, cwd: &str) -> Option<&environments::Configuracao> {
        self.projeto_da_pasta(cwd).and_then(|p| self.rotulos.get(&p)).map(|r| &r.config)
    }

    /// As pastas extras do environment do projeto de ``cwd``: só as que existiam quando os
    /// environments foram lidos (``ler_rotulos``), porque a que sumiu não vai para o Claude Code.
    fn pastas_extras_de(&self, cwd: &str) -> Vec<String> {
        self.config_da_pasta(cwd).map(|c| c.pastas_extras.clone()).unwrap_or_default()
    }

    /// Põe na sessão nova ``i`` o modelo e o esforço das sessões novas da pasta dela: os do
    /// environment do projeto e, no que ele não diz, os guardados para as sessões novas. O
    /// esforço guardado não vai com o modelo do environment, que fica com o esforço dele ou com
    /// o padrão do Claude Code: a mistura não passou pelo seletor. Com o environment no meio, o
    /// esforço fica no nível mais próximo que o modelo aceita, se o catálogo conhece o modelo.
    /// Sem saber ainda o environment da pasta, ela espera por ele (``environments_chegaram``).
    fn modelo_da_pasta(&mut self, i: usize) {
        let config = self.config_da_pasta(&self.sessoes[i].cwd).cloned().unwrap_or_default();
        // O modelo do environment só vale se o catálogo da conta o conhece, como os do ``F2``, e
        // vai pelo nome que o catálogo dá a ele: um modelo de fora (uma variante que gaste o uso
        // extra) não chega ao ``claude`` sem a pessoa escolher. Fora do catálogo, ou com ele
        // ainda vazio, vale o guardado pelo ``F2`` (decisão da pessoa em 14/12/2026, sobre um
        // achado do review que falava da trava de cobrança).
        let (modelo_env, config_esforco) = self.do_environment(&config);
        let do_environment = modelo_env.is_some() || config_esforco.is_some();
        let esforco = match (config_esforco, modelo_env.is_some()) {
            (Some(e), _) => Some(e),
            (None, true) => None,
            (None, false) => self.esforco_inicial.clone(),
        };
        let modelo = match modelo_env {
            Some(m) => Some(m).filter(|m| m != "default"),
            None => self.modelo_inicial.clone(),
        };
        let esforco = match achar_modelo(&self.modelos, modelo.as_deref()).filter(|_| do_environment) {
            Some(m) => ajustar_esforco(&m.esforcos, esforco.as_deref()),
            None => esforco,
        };
        let pendente = self.espera_environments(&self.sessoes[i].cwd);
        let s = &mut self.sessoes[i];
        s.environment_pendente = pendente;
        s.modelo_exibido = modelo.clone().unwrap_or_else(|| "padrão".into());
        s.modelo = modelo;
        s.esforco = esforco;
    }

    /// O modelo e o esforço que o environment ``config`` dá às sessões novas (veja
    /// ``modelo_da_pasta``). O modelo só vale se o catálogo da conta o conhece, e vai pelo nome do
    /// catálogo; a lista de reserva, de antes de o rtc ver a conta, não conta como catálogo. O
    /// modelo recusado leva junto o esforço do environment: vale o par do ``F2``.
    fn do_environment(&self, config: &environments::Configuracao) -> (Option<String>, Option<String>) {
        let modelos = if self.modelos_da_conta { self.modelos.as_slice() } else { &[] };
        let modelo = config.modelo.as_deref().and_then(|m| achar_modelo(modelos, Some(m))).map(|m| m.valor.clone());
        let esforco = config.esforco.clone().filter(|_| config.modelo.is_none() || modelo.is_some());
        (modelo, esforco)
    }

    /// O processo de uma sessão em ``cwd`` espera os environments (veja ``falta_environment``),
    /// a não ser que a leitura esteja presa.
    fn espera_environments(&self, cwd: &str) -> bool {
        !self.environments_presos && self.falta_environment(cwd)
    }

    /// O app ainda não sabe o que o environment do projeto de ``cwd`` configura: os environments
    /// não foram lidos, ou a pasta ainda não tem projeto no mapa (uma subpasta do repositório, um
    /// worktree que a lista ainda não viu) e algum environment configura alguma coisa.
    fn falta_environment(&self, cwd: &str) -> bool {
        let pasta = cwd.trim_end_matches('/');
        // A raiz (``/``) não é de projeto nenhum, e o mapa não a guarda.
        let sem_projeto = !pasta.is_empty() && !self.projetos.contains_key(pasta);
        !self.rotulos_lidos || (sem_projeto && self.rotulos.values().any(|r| r.config != environments::Configuracao::default()))
    }

    /// Lê em segundo plano os environments e o projeto das pastas das sessões abertas, sem
    /// esperar a lista, que lê os transcripts e pode levar segundos. O git roda com um cache só
    /// desta leitura: o da lista fica travado enquanto ela resolve centenas de pastas.
    fn pedir_environments(&mut self) {
        if self.environments_em_voo.is_some_and(|(_, desde)| desde.elapsed() < PRAZO_ENVIRONMENTS) {
            return;
        }
        self.environments_pedido += 1;
        let pedido = self.environments_pedido;
        self.environments_em_voo = Some((pedido, Instant::now()));
        let pastas: Vec<String> = self.sessoes.iter().map(|s| s.cwd.clone()).chain([self.cwd.clone()]).filter(|c| !c.is_empty()).collect();
        // Com os rótulos já lidos, só falta o projeto das pastas: o git dos environments, que
        // pode demorar, fica de fora.
        let com_rotulos = !self.rotulos_lidos;
        let raizes = self.cfg.pastas_temporarias.clone();
        let arquivo_app = self.cfg.arquivo_environments.clone();
        let (arquivo_rtc, versao_envs, tx) = (self.cfg.arquivo_environments_rtc.clone(), self.versao_envs, self.tx.clone());
        tokio::task::spawn_blocking(move || {
            // Um pânico aqui não pode deixar os processos esperando: a resposta vazia os solta.
            let lidos = std::panic::catch_unwind(move || {
                let mut cache = Projetos::com_raizes(raizes);
                let projetos = cache.mapa(pastas.iter().map(|c| c.trim_end_matches('/')));
                let rotulos = if com_rotulos { ler_rotulos(arquivo_app.as_deref(), &arquivo_rtc, |c| cache.resolver(c)) } else { HashMap::new() };
                (projetos, rotulos)
            });
            let _ = tx.send(Msg::Environments { lidos: lidos.ok(), versao_envs, pedido });
        });
    }

    /// Chegou a leitura rápida dos environments. O mapa de projetos ganha as pastas que ainda não
    /// tinha (a lista, que vem depois, o troca inteiro), e os rótulos valem se nenhuma lista os
    /// trouxe antes: a dela pode ser mais nova. Sem leitura, os processos que esperavam abrem
    /// sem o environment.
    fn environments_lidos(&mut self, lidos: Option<(HashMap<String, String>, HashMap<String, Rotulo>)>, versao_envs: u64, pedido: u64) {
        // A resposta atrasada de uma leitura que passou do prazo, depois de outra começar.
        if self.environments_em_voo.map(|(p, _)| p) != Some(pedido) {
            return;
        }
        self.environments_em_voo = None;
        self.environments_presos = false;
        let Some((projetos, rotulos)) = lidos else {
            self.desistir_dos_environments("não consegui ler os environments");
            return;
        };
        for (pasta, projeto) in projetos {
            self.projetos.entry(pasta).or_insert(projeto);
        }
        if !self.rotulos_lidos {
            if versao_envs != self.versao_envs {
                // Um environment criado ou apagado no meio: os rótulos estão velhos.
                self.pedir_environments();
                return;
            }
            self.rotulos = rotulos;
            self.rotulos_lidos = true;
        }
        self.environments_chegaram();
    }

    /// Os processos que esperam os environments abrem sem eles, com um aviso no chat: a leitura
    /// falhou, ou passou do prazo.
    fn desistir_dos_environments(&mut self, motivo: &str) {
        let esperando: Vec<String> = self.sessoes.iter().filter(|s| s.esperando_environments).map(|s| s.chave.clone()).collect();
        for chave in esperando {
            self.abrir_sem_environment(&chave, &format!("{motivo}, e a sessão parou de esperar por eles"));
        }
    }

    /// Abre o processo da sessão ``chave``, que esperava os environments, sem eles. O modelo dela
    /// fica o que o processo recebeu: os environments que chegarem depois não o trocam.
    fn abrir_sem_environment(&mut self, chave: &str, aviso: &str) {
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        s.esperando_environments = false;
        s.environment_pendente = false;
        s.conectando = false;
        s.conversa.adicionar_aviso(aviso);
        self.conectar_conferindo(chave, false);
    }

    /// Com os environments lidos, as sessões novas cuja pasta já tem projeto, sem modelo escolhido
    /// pela pessoa, ganham o modelo e o esforço do environment do projeto, e os processos que
    /// esperavam abrem, já com as pastas extras. Nenhum processo abriu antes (``conectar``), e
    /// por isso nenhum precisa abrir de novo. Quem ainda espera (uma pasta que apareceu depois do
    /// pedido) pede outra leitura.
    fn environments_chegaram(&mut self) {
        if !self.rotulos_lidos {
            return;
        }
        for i in 0..self.sessoes.len() {
            if self.sessoes[i].environment_pendente && !self.espera_environments(&self.sessoes[i].cwd) {
                self.sessoes[i].environment_pendente = false;
                if !self.sessoes[i].modelo_escolhido {
                    self.modelo_da_pasta(i);
                }
            }
        }
        let esperando: Vec<String> = self.sessoes.iter().filter(|s| s.esperando_environments).map(|s| s.chave.clone()).collect();
        for chave in esperando {
            let Some(i) = self.idx(&chave) else { continue };
            if self.espera_environments(&self.sessoes[i].cwd) {
                self.pedir_environments();
                continue;
            }
            self.sessoes[i].esperando_environments = false;
            self.sessoes[i].conectando = false;
            self.conectar_conferindo(&chave, true);
        }
        self.sujo = true;
    }

    /// Guarda o projeto da mensagem enviada: é onde o app abre da próxima vez, sem pasta.
    fn lembrar_projeto(&mut self, cwd: &str) {
        // Antes de a lista dizer de que projeto a pasta é, um worktree ficaria no lugar do
        // repositório: espera a próxima mensagem.
        if !self.projetos.contains_key(cwd.trim_end_matches('/')) {
            return;
        }
        let Some(p) = self.projeto_da_pasta(cwd) else { return };
        if self.ultimo_projeto.as_deref() == Some(p.as_str()) {
            return;
        }
        self.ultimo_projeto = Some(p.clone());
        if let Err(e) = self.gravar_preferencias(|g| g.ultimo_projeto = Some(p)) {
            self.notificar(format!("não consegui guardar o último projeto: {e}"), Sev::Erro);
        }
    }

    /// O seletor de pasta aparece só enquanto tem o foco: quem leva o foco embora o fecha.
    pub fn pastas_visivel(&self) -> bool {
        self.pastas.aberto && self.foco == Foco::Pastas
    }

    /// F7: abre o seletor de pasta da sessão nova.
    pub fn abrir_pastas(&mut self) {
        self.menu.fechar();
        self.seletor.aberto = false;
        self.pastas = EscolhaPasta { aberto: true, ..Default::default() };
        self.filtrar_pastas();
        self.foco = Foco::Pastas;
        self.sujo = true;
    }

    pub fn fechar_pastas(&mut self) {
        self.pastas.aberto = false;
        if self.foco == Foco::Pastas {
            // O cartão que espera você, ou a lista numa sessão só de leitura; senão, o prompt.
            self.focar_pendente_ou_prompt();
        }
        self.sujo = true;
    }

    pub fn filtrar_pastas(&mut self) {
        let casa = std::env::var("HOME").unwrap_or_default();
        self.pastas.itens = pastas::sugerir(&self.pastas_recentes(), &self.pastas.filtro.texto, &casa);
        self.pastas.destaque = 0;
        self.sujo = true;
    }

    /// Tab: o filtro vira o caminho da pasta destacada, para descer nela.
    pub fn completar_pasta(&mut self) {
        let Some(p) = self.pastas.escolhida().cloned() else { return };
        let casa = std::env::var("HOME").unwrap_or_default();
        self.pastas.filtro.definir(&pastas::completar(&p, &casa));
        self.filtrar_pastas();
    }

    pub fn confirmar_pasta(&mut self) {
        if self.pastas.na_linha_env() {
            return self.abrir_novo_environment(None);
        }
        let Some(p) = self.pastas.escolhida().cloned() else {
            self.notificar("nenhuma pasta com esse nome", Sev::Aviso);
            return;
        };
        self.fechar_pastas();
        self.nova_sessao_em(p);
    }

    /// Enter (ou clique) numa linha da lista.
    pub fn escolher_fileira(&mut self, chave: &str) {
        if chave == "+" {
            return self.abrir_pastas();
        }
        if chave == "?" {
            return self.focar_busca();
        }
        if let Some(projeto) = chave.strip_prefix('#') {
            let projeto = projeto.to_string();
            self.recolher_grupo(&projeto, None);
            return;
        }
        if let Some(projeto) = chave.strip_prefix('*') {
            return self.mostrar_grupo_inteiro(projeto, None);
        }
        if chave == "-" {
            return;
        }
        if let Some(s) = self.sessoes.iter().find(|s| s.chave == chave || s.session_id.as_deref() == Some(chave)) {
            let k = s.chave.clone();
            self.abrir(&k);
        } else {
            self.retomar(chave);
        }
    }

    // ------------------------------------------------------------------ eventos do agente

    pub fn receber_agente(&mut self, m: MsgAgente) {
        let valida = self.idx(&m.chave).map(|i| self.sessoes[i].geracao == m.geracao).unwrap_or(false);
        if !valida {
            return; // de uma conexão velha (um pedido descartado vira "não" no agente)
        }
        let chave = m.chave;
        if let Some(i) = self.idx(&chave) {
            let s = &mut self.sessoes[i];
            s.ultimo_uso = Instant::now();
            // Só os eventos ao vivo: o histórico lido do disco é de processos que já saíram. A
            // chamada negada ou que falhou não mudou nada.
            match &m.saida {
                Saida::Evento(Evento::FerramentaUsada(f)) if FERRAMENTAS_VIGIADAS.contains(&f.nome.as_str()) => {
                    s.vigiadas.insert(f.id.clone(), f.nome.clone());
                }
                Saida::Evento(Evento::FerramentaResultado(r)) if r.ok => match s.vigiadas.remove(&r.id).as_deref() {
                    Some(nome) if FERRAMENTAS_QUE_AGENDAM.contains(&nome) => s.agendou = true,
                    Some(nome) if FERRAMENTAS_QUE_TROCAM_MODO.contains(&nome) => s.modo_incerto = true,
                    Some("EnterWorktree") => s.em_worktree = true,
                    Some("ExitWorktree") => s.em_worktree = false,
                    _ => {}
                },
                Saida::Evento(Evento::FerramentaResultado(r)) => {
                    s.vigiadas.remove(&r.id);
                }
                _ => {}
            }
        }
        match m.saida {
            Saida::Evento(ev) => self.desenhar_evento(&chave, ev),
            Saida::Trava(v) => {
                let i = self.idx(&chave).unwrap();
                self.sessoes[i].sugestao = None;
                self.sessoes[i].conversa.adicionar_aviso(&format!("turno interrompido pela trava: {}", v.motivo));
                self.sessoes[i].veredito = v;
                self.mostrar_cobranca(&chave);
            }
            Saida::Desconectado(erro) => {
                let i = self.idx(&chave).unwrap();
                let s = &mut self.sessoes[i];
                s.conversa.encerrar_ao_vivo();
                s.inicio_turno = None;
                s.fundo.clear();
                s.sugestao = None;
                s.conversa.adicionar_aviso(&format!("a sessão caiu: {erro}. Mande uma mensagem para reconectar."));
                if let Some(c) = s.conexao.take() {
                    tokio::spawn(async move { c.encerrar().await });
                }
                s.veredito = Veredito::pendente();
                s.conversa.fechar_cancelados();
                self.mudou(&chave);
            }
            Saida::Pedido(pedido, resp) => {
                let i = self.idx(&chave).unwrap();
                let item = match pedido {
                    Pedido::Permissao(p) => Item::Pedido(CartaoPedido::new(p, resp)),
                    Pedido::Pergunta(p) => Item::Pergunta(CartaoPergunta::new(p, resp)),
                };
                let n = self.sessoes[i].conversa.adicionar_cartao(item);
                if self.ativa == chave && self.foco_preso_no_terminal() {
                    self.notificar("O Claude espera você no chat: ^` sai do terminal.", Sev::Aviso);
                } else if self.ativa == chave && !matches!(self.foco, Foco::Cartao(c) if self.sessoes[i].conversa.itens[c].item.esperando()) {
                    self.foco = Foco::Cartao(n);
                }
                self.mudou(&chave);
            }
        }
        self.sujo = true;
    }

    fn comecar_turno(s: &mut SessaoViva) {
        s.inicio_turno = Some(Instant::now());
        s.ultimo_uso = Instant::now();
        s.sugestao = None;
        s.tokens_turno = 0;
        s.atividade_ms = agora_ms();
    }

    pub fn desenhar_evento(&mut self, chave: &str, ev: Evento) {
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        match ev {
            Evento::Iniciado { session_id, modelo, mcp, modo, .. } => {
                if s.inicio_turno.is_none() {
                    // Um turno que a mensagem do prompt não abriu: o de uma da fila.
                    s.na_fila = s.na_fila.saturating_sub(1);
                    Self::comecar_turno(s);
                }
                if !session_id.is_empty() {
                    s.trocar_session_id(session_id);
                }
                if !modelo.is_empty() {
                    s.modelo_exibido = modelo;
                }
                s.mcp = Some(mcp);
                // O rodapé mostra o modo que o Claude Code aplicou, não só o que o RTC pediu.
                s.modo_incerto &= modo.is_none();
                if let Some(modo) = modo.filter(|m| *m != s.modo) {
                    s.conversa.adicionar_aviso(&format!(
                        "o Claude Code está no modo de permissão {}, e não em {}",
                        nome_modo(&modo),
                        nome_modo(&s.modo)
                    ));
                    s.modo = modo;
                }
                self.mudou(chave);
            }
            Evento::TextoVoce(t) => s.conversa.adicionar_voce(&t, "", vec![]),
            // Chega depois do ``result``; se outro turno já começou, ou se uma mensagem saiu no
            // meio deste, ela é de um turno velho, e a sessão travada não a mostra, porque o
            // Enter a mandaria.
            Evento::Sugestao(texto) => {
                if s.inicio_turno.is_none() && s.na_fila == 0 && s.liberado() {
                    // Numa linha só, como o prompt a mostra: o Enter manda o que está à vista.
                    s.sugestao = Some(texto.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            Evento::ImagensVoce(imagens) => s.conversa.anexar_imagens_voce(imagens),
            Evento::TextoParcial { texto, novo } => {
                if novo {
                    s.conversa.comecar_claude(false);
                } else {
                    s.conversa.escrever_claude(&texto);
                }
            }
            Evento::PensamentoParcial { texto, novo } => {
                if novo {
                    s.conversa.comecar_claude(true);
                } else {
                    s.conversa.escrever_claude(&texto);
                }
            }
            Evento::TextoClaude { texto, substitui } => {
                s.conversa.adicionar_claude(&texto, substitui, false);
                s.atividade_ms = agora_ms();
            }
            Evento::Pensamento { texto, substitui } => {
                s.conversa.adicionar_claude(&texto, substitui, true);
                s.atividade_ms = agora_ms();
            }
            Evento::SaidaComando(texto) => {
                s.conversa.adicionar_comando(&texto);
                s.atividade_ms = agora_ms();
            }
            Evento::FerramentaUsada(f) => s.conversa.adicionar_ferramenta(f),
            Evento::FerramentaResultado(r) => s.conversa.resolver_ferramenta(r),
            Evento::Tarefas(itens) => s.tarefas = itens,
            Evento::TokensSaida(n) => {
                s.uso.registrar_tokens(n, agora_s());
                s.tokens_turno += n;
            }
            Evento::LimiteUso(l) => {
                if !l.tipo.is_empty() {
                    self.limites_ms.insert(l.tipo.clone(), agora_ms());
                    self.limites.insert(l.tipo.clone(), l);
                }
            }
            Evento::TarefaFundo { id, ativa, descricao, tipo, status } => {
                if ativa {
                    let t = TarefaViva { id: id.clone(), descricao, tipo, inicio: Instant::now(), ultima_ferramenta: None, parando: false };
                    match s.fundo.iter_mut().find(|x| x.id == id) {
                        Some(x) => *x = t,
                        None => s.fundo.push(t),
                    }
                } else {
                    // O fim pode chegar duas vezes (status e depois o resumo): a linha no chat é uma só.
                    if let Some(pos) = s.fundo.iter().position(|x| x.id == id) {
                        let t = s.fundo.remove(pos);
                        let duracao = t.inicio.elapsed().as_secs_f64();
                        let n = s.conversa.adicionar_fim_tarefa(&t, status.as_deref(), &descricao, duracao);
                        s.fins_tarefa.insert(id, n);
                    } else if !descricao.is_empty() {
                        if let Some(n) = s.fins_tarefa.get(&id).copied() {
                            s.conversa.definir_resumo(n, &descricao);
                        }
                    }
                    if self.foco == Foco::Fundo && s.fundo.is_empty() && self.ativa == chave {
                        self.foco = Foco::Prompt;
                    }
                }
                self.mudou(chave);
            }
            Evento::ProgressoTarefa { id, descricao, ultima_ferramenta } => {
                if let Some(t) = s.fundo.iter_mut().find(|x| x.id == id) {
                    if !descricao.is_empty() {
                        t.descricao = descricao;
                    }
                    if ultima_ferramenta.is_some() {
                        t.ultima_ferramenta = ultima_ferramenta;
                    }
                }
            }
            Evento::FimTurno { session_id, custo, uso, erro } => {
                s.conversa.encerrar_ao_vivo();
                s.uso.aplicar_fim(custo, &uso);
                s.inicio_turno = None;
                s.teve_turno = true;
                s.atividade_ms = agora_ms();
                if let Some(e) = erro {
                    s.conversa.adicionar_aviso(&e);
                }
                if !session_id.is_empty() {
                    s.trocar_session_id(session_id);
                }
                self.atualizar_contexto(chave);
                self.atualizar_uso_plano(Some(chave));
                self.mudou(chave);
                self.agendar_lista();
                // O turno pode ter mudado arquivos: o painel aberto nesta sessão relê o diff.
                if self.diff.as_ref().is_some_and(|d| d.chave == chave) {
                    self.recarregar_diff();
                }
                // E pode ter aberto, atualizado ou mergeado o PR.
                if let Some(pasta) = self.idx(chave).map(|i| self.pasta_da(&self.sessoes[i])) {
                    self.pr_velho(&pasta);
                }
            }
        }
        self.sujo = true;
    }

    fn atualizar_contexto(&self, chave: &str) {
        let Some(c) = self.idx(chave).and_then(|i| self.sessoes[i].conexao.clone()) else { return };
        let (tx, chave) = (self.tx.clone(), chave.to_string());
        tokio::spawn(async move {
            if let Some(valor) = c.contexto().await {
                let _ = tx.send(Msg::Contexto { chave, valor });
            }
        });
    }

    /// A porcentagem do limite ``tipo`` que o painel mostra: a mais nova entre a do
    /// ``rate_limit_event`` e a do ``get_usage``, de uma janela que ainda não renovou.
    pub fn medida_limite(&self, tipo: &str) -> Option<Medida> {
        let evento = self.limites.get(tipo).and_then(|l| {
            Some(Medida { utilizacao: l.utilizacao?, renova_em: l.renova_em, em_ms: *self.limites_ms.get(tipo)? })
        });
        medida_atual(evento.into_iter().chain(self.uso_plano.get(tipo).copied()), agora_ms() / 1000)
    }

    /// O último ``rate_limit_event`` do limite ``tipo``, enquanto a janela dele não renovou: o
    /// aviso e o "limite atingido" de uma janela que passou não valem para a seguinte.
    pub fn limite_vigente(&self, tipo: &str) -> Option<&LimiteUso> {
        self.limites.get(tipo).filter(|l| l.renova_em.is_none_or(|r| r > agora_ms() / 1000))
    }

    /// Se o último ``get_usage`` disse que não há janela ``tipo`` aberta.
    pub fn sem_janela_aberta(&self, tipo: &str) -> bool {
        self.janelas_fechadas.contains(tipo)
    }

    /// Pede o uso do plano, de preferência à sessão ``chave``. O uso é da conta, e qualquer
    /// sessão aberta cujo Claude Code aceita o pedido serve.
    fn atualizar_uso_plano(&mut self, chave: Option<&str>) {
        // A que está sendo medida vai soltar o processo, e o pedido falharia no meio.
        let serve = |s: &SessaoViva| if s.uso_plano && !s.medindo { s.conexao.clone().map(|c| (s.chave.clone(), s.geracao, c)) } else { None };
        let preferida = chave.and_then(|c| self.idx(c)).and_then(|i| serve(&self.sessoes[i]));
        let Some((chave, geracao, c)) = preferida.or_else(|| self.sessoes.iter().find_map(serve)) else {
            // Nenhuma sessão aberta responde: a próxima que conectar pede.
            self.uso_plano_adiado = false;
            return;
        };
        if self.uso_plano_pedido.is_some_and(|t| t.elapsed() < USO_PLANO_A_CADA) {
            self.uso_plano_adiado = true;
            return;
        }
        self.uso_plano_pedido = Some(Instant::now());
        self.uso_plano_adiado = false;
        self.uso_plano_seq += 1;
        let (tx, seq, pedido_ms) = (self.tx.clone(), self.uso_plano_seq, agora_ms());
        tokio::spawn(async move {
            let valor = c.uso_plano().await;
            let _ = tx.send(Msg::UsoPlano { chave, geracao, seq, pedido_ms, valor });
        });
    }

    // ------------------------------------------------------------------ pedidos no chat

    pub fn mostrar_cobranca(&mut self, chave: &str) {
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        let pendente = s.conversa.itens.iter().position(|it| matches!(&it.item, Item::Cobranca(c) if !c.resolvido));
        let n = match pendente {
            Some(n) => n,
            None => s.conversa.adicionar_cartao(Item::Cobranca(CartaoCobranca { veredito: s.veredito.clone(), resolvido: false, campo: Editor::default() })),
        };
        if self.ativa == chave && self.foco_preso_no_terminal() {
            self.notificar("A trava de cobrança espera você no chat: ^` sai do terminal.", Sev::Aviso);
        } else if self.ativa == chave {
            self.foco = Foco::Cartao(n);
        }
        self.mudou(chave);
    }

    /// Com o foco no terminal (à vista, ou parado depois de o shell sair), o app não muda o foco
    /// sozinho: o que se digita no shell não pode cair num cartão (um ``s`` aprovaria uma
    /// permissão) nem no prompt. Quem tira o foco de lá é a pessoa: o ``^```, o ``esc`` sem
    /// shell, um clique.
    pub fn foco_preso_no_terminal(&self) -> bool {
        self.foco == Foco::Terminal
    }

    /// Um cartão foi respondido: o foco segue para o próximo que espera, ou volta ao prompt.
    pub fn cartao_resolvido(&mut self, chave: &str) {
        self.mudou(chave);
        if self.ativa == chave {
            self.focar_pendente_ou_prompt();
        }
    }

    pub fn autorizar(&mut self, chave: &str) {
        let Some(i) = self.idx(chave) else { return };
        self.sessoes[i].autorizado.store(true, Ordering::SeqCst);
        self.notificar("Cobrança fora da assinatura autorizada nesta sessão até fechar o app, ou até ela soltar o processo por ficar parada.", Sev::Aviso);
        self.cartao_resolvido(chave);
    }

    // ------------------------------------------------------------------ envio

    pub fn enviar(&mut self, chave: &str, texto: &str) {
        let Some(i) = self.idx(chave) else { return };
        if self.sessoes[i].so_leitura {
            self.notificar("Sessão só de leitura: F6 assume a sessão para mandar mensagens.", Sev::Aviso);
            return;
        }
        // A pasta está sendo apagada (``^g``): um turno ali perderia o chão no meio.
        if self.removendo.contains(chave) {
            if self.ativa == chave && self.editor.vazio() {
                self.editor.definir(texto);
            }
            self.notificar("O worktree desta sessão está sendo removido; a mensagem não foi enviada.", Sev::Aviso);
            return;
        }
        let cwd = self.sessoes[i].cwd.clone();
        self.lembrar_projeto(&cwd);
        let i = self.idx(chave).unwrap();
        if let Some(espera) = self.sessoes[i].criando_worktree.as_mut() {
            espera.push(texto.to_string());
            self.mudou(chave);
            return;
        }
        if self.vai_para_worktree(i) {
            self.criar_worktree(chave, texto);
            return;
        }
        if self.aberta_em_outro_lugar(chave, Some(texto), "a mensagem") {
            return;
        }
        let i = self.idx(chave).unwrap();
        let s = &self.sessoes[i];
        if s.conexao.is_none() && !s.conectando {
            // A conexão anterior caiu, falhou ou ainda não abriu: tenta antes de qualquer envio.
            self.conectar(chave);
        }
        let i = self.idx(chave).unwrap();
        if self.sessoes[i].conectando {
            self.sessoes[i].fila.push(Acao::Enviar(texto.to_string()));
            self.mudou(chave);
            return;
        }
        self.fazer_envio(chave, texto);
    }

    /// Antes do ``--resume`` de uma sessão sem processo (a adiada, aberta só para ler, ou a que
    /// perdeu a conexão), confere no registro, lido agora, se outro processo já está com ela: um
    /// terminal que a abriu depois que ela apareceu aqui, ou outra janela do rtc que reabriu as
    /// mesmas sessões guardadas. Se está, a mensagem volta para o prompt: dois processos na mesma
    /// sessão dividiriam o histórico. A adiada vira só leitura, com o cartão de assumir: nela,
    /// ``lidas`` conta tudo o que está na tela, e a leitura que segue não repete nada. A que já
    /// conversou ao vivo só avisa, porque o que veio pelo processo não entra em ``lidas``.
    ///
    /// ``devolver`` é o texto que volta ao prompt (``None`` quando quem chama o devolve), e
    /// ``o_que`` diz no aviso o que não foi enviado.
    fn aberta_em_outro_lugar(&mut self, chave: &str, devolver: Option<&str>, o_que: &str) -> bool {
        let Some(i) = self.idx(chave) else { return false };
        let s = &self.sessoes[i];
        let Some(id) = s.session_id.clone().filter(|_| s.conexao.is_none() && !s.conectando) else { return false };
        let adiada = s.adiada;
        let todos = self.reler_registro();
        let Some((tmux, estado)) = outro_processo(&todos, &id).map(|r| (r.tmux.clone(), r.estado().map(str::to_string))) else { return false };
        if let Some(texto) = devolver.filter(|_| self.ativa == chave && self.editor.vazio()) {
            self.editor.definir(texto);
        }
        if !adiada {
            // A sessão que perdeu a conexão também não reconecta em cima do outro processo; mas
            // ela não vira só leitura, porque a leitura que segue repetiria a conversa.
            self.notificar(
                format!("Outro processo está com esta sessão: {o_que} não foi enviada. Feche-a (F8) e abra pela lista para acompanhar."),
                Sev::Aviso,
            );
            return true;
        }
        let s = &mut self.sessoes[i];
        s.adiada = false;
        s.so_leitura = true;
        s.estado_externo = estado;
        // A leitura traz o que o outro processo escreveu e põe o cartão de assumir.
        self.ler_novas(chave, Some(tmux));
        self.notificar(format!("Outro processo abriu esta sessão: {o_que} não foi enviada. F6 assume a sessão aqui."), Sev::Aviso);
        self.mudou(chave);
        true
    }

    fn fazer_envio(&mut self, chave: &str, texto: &str) {
        let Some(i) = self.idx(chave) else { return };
        if !self.sessoes[i].liberado() {
            self.sessoes[i].inicio_turno = None;
            if self.ativa == chave && self.editor.vazio() {
                self.editor.definir(texto);
            }
            self.sessoes[i].conversa.adicionar_aviso("não enviado: a trava de cobrança está fechada");
            self.mostrar_cobranca(chave);
            return;
        }
        // Só o comando que vai mesmo para o processo muda o que vive nele.
        let comando = texto.split_whitespace().next().unwrap_or("");
        if COMANDOS_DE_SESSAO.contains(&comando) {
            self.sessoes[i].estado_no_processo = true;
        }
        let Some(conexao) = self.sessoes[i].conexao.clone() else { return };
        let s = &mut self.sessoes[i];
        let numeros: Vec<u32> = anexos::marcadores(texto).into_iter().filter(|n| s.imagens.contains_key(n)).collect();
        let imagens: Vec<Imagem> = numeros.iter().filter_map(|n| s.imagens.remove(n)).collect();
        if s.titulo.is_none() {
            s.titulo = Some(texto.to_string());
        }
        let anexos_txt = match imagens.len() {
            0 => String::new(),
            1 => "1 imagem".into(),
            n => format!("{n} imagens"),
        };
        let na_conversa = imagens.iter().filter_map(|img| ImagemTela::de_bytes(img.dados.clone())).collect();
        s.conversa.adicionar_voce(texto, &anexos_txt, na_conversa);
        if s.inicio_turno.is_none() {
            s.na_fila = 0;
            Self::comecar_turno(s);
        } else {
            s.na_fila += 1;
        }
        let (saiu, antes) = Self::na_vez(s);
        self.mudou(chave);
        let (tx, chave, texto) = (self.tx.clone(), chave.to_string(), texto.to_string());
        tokio::spawn(async move {
            if let Some(antes) = antes {
                let _ = antes.await;
            }
            let r = conexao.enviar(&texto, &imagens).await;
            let _ = saiu.send(());
            if let Err(erro) = r {
                let _ = tx.send(Msg::ErroEnvio { chave, erro });
            }
        });
    }

    /// O lugar do próximo envio da sessão: o sinal que ele dá quando sair e o do envio de antes,
    /// que ele espera.
    fn na_vez(s: &mut SessaoViva) -> (oneshot::Sender<()>, Option<oneshot::Receiver<()>>) {
        let (saiu, sinal) = oneshot::channel();
        (saiu, s.envio.replace(sinal))
    }

    // ------------------------------------------------------------------ /btw

    /// ``/btw <pergunta>``: abre o cartão do aparte e manda a pergunta, ou a deixa esperando a
    /// conexão abrir. Falso quando ela não sai, com o motivo num aviso: o texto fica no prompt.
    fn perguntar_aparte(&mut self, chave: &str, pergunta: &str) -> bool {
        let Some(i) = self.idx(chave) else { return false };
        let s = &self.sessoes[i];
        let com_imagem = anexos::marcadores(pergunta).iter().any(|n| s.imagens.contains_key(n));
        // Uma primeira mensagem que espera a conexão abrir já conta como conversa.
        let primeira_na_fila = s.fila.iter().any(|a| matches!(a, Acao::Enviar(_)));
        let motivo = if pergunta.is_empty() {
            Some("/btw: escreva a pergunta depois do comando.")
        } else if s.so_leitura {
            Some("Sessão só de leitura: F6 assume a sessão para perguntar.")
        } else if self.removendo.contains(chave) {
            Some("O worktree desta sessão está sendo removido; a pergunta não foi enviada.")
        } else if s.criando_worktree.is_some() {
            Some("O worktree desta sessão está sendo criado; pergunte quando ele ficar pronto.")
        } else if s.lendo && s.lidas == 0 {
            // A caixa ficaria acima da conversa, que chega depois.
            Some("A conversa desta sessão ainda está sendo lida; pergunte num instante.")
        } else if self.antes_da_primeira(i) && !primeira_na_fila {
            // Sem conversa, não há sobre o que perguntar à parte; e a primeira mensagem é que
            // decide a pasta da sessão (o worktree).
            Some("O /btw pergunta sobre a conversa: mande a primeira mensagem antes.")
        } else if com_imagem {
            Some("O /btw não leva imagens: mande a imagem numa mensagem da conversa.")
        } else {
            None
        };
        if let Some(motivo) = motivo {
            self.notificar(motivo, Sev::Aviso);
            return false;
        }
        // A sessão sem processo sobe um ``--resume`` logo abaixo, e passa pela mesma checagem
        // do ``enviar``: outro processo com ela dividiria o histórico. Quem chama devolve o
        // ``/btw`` ao prompt.
        if self.aberta_em_outro_lugar(chave, None, "a pergunta") {
            return false;
        }
        let i = self.idx(chave).unwrap();
        let id = self.proximo_aparte;
        self.proximo_aparte += 1;
        self.sessoes[i].conversa.adicionar_aparte(id, pergunta);
        let s = &self.sessoes[i];
        if s.conexao.is_none() && !s.conectando {
            // A sessão do disco abre aqui, retomando a conversa sobre a qual se pergunta.
            self.conectar(chave);
        }
        let i = self.idx(chave).unwrap();
        if self.sessoes[i].conectando {
            self.sessoes[i].fila.push(Acao::Aparte { id, pergunta: pergunta.to_string() });
        } else {
            self.fazer_aparte(chave, id, pergunta);
        }
        self.mudou(chave);
        true
    }

    /// Manda o ``/btw`` pelo canal de controle, depois de conferir a trava de cobrança: a
    /// resposta passa pelo modelo como a de uma mensagem.
    fn fazer_aparte(&mut self, chave: &str, id: u64, pergunta: &str) {
        let Some(i) = self.idx(chave) else { return };
        if !self.sessoes[i].liberado() {
            self.aparte_recusado(chave, id, pergunta, APARTE_NAO_ENVIADO);
            return;
        }
        if !self.sessoes[i].autorizado.load(Ordering::SeqCst) {
            if let Some(v) = self.aviso_de_uso_extra() {
                self.sessoes[i].veredito = v;
                return self.fazer_aparte(chave, id, pergunta);
            }
            if let Some(tipo) = self.janela_cheia() {
                let motivo = format!("não enviada: o plano está em 100% ({tipo}), e ela poderia virar uso extra; espere a janela renovar");
                return self.aparte_recusado(chave, id, pergunta, &motivo);
            }
        }
        let Some(conexao) = self.sessoes[i].conexao.clone() else { return };
        let s = &mut self.sessoes[i];
        s.ultimo_uso = Instant::now();
        let anteriores = s.apartes.clone();
        let session_id = s.session_id.clone();
        let (saiu, antes) = Self::na_vez(s);
        let (tx, chave, pergunta) = (self.tx.clone(), chave.to_string(), pergunta.to_string());
        tokio::spawn(async move {
            if let Some(antes) = antes {
                let _ = antes.await;
            }
            // O que vier depois espera a pergunta sair, e não a resposta.
            let res = conexao.aparte(&pergunta, &anteriores, saiu).await;
            let _ = tx.send(Msg::Aparte { chave, id, session_id, pergunta, res });
        });
    }

    /// A camada 3 antes de um ``/btw`` sair. Fora de um turno, nenhum ``rate_limit_event``
    /// passa pelo leitor até a resposta chegar, e vale o que o app já sabe do plano. Um aviso de
    /// que o uso extra entrou (ou entraria) trava a sessão, como no turno.
    fn aviso_de_uso_extra(&self) -> Option<Veredito> {
        let agora = agora_ms();
        let v = self
            .limites
            .keys()
            .filter_map(|tipo| self.limite_vigente(tipo))
            .filter(|l| l.renova_em.is_some() || self.limites_ms.get(&l.tipo).is_some_and(|ms| agora - ms < VALIDADE_SEM_RENOVAR_MS))
            .find_map(|l| avaliar_limite(&l.status, l.usando_extra, l.status_extra.as_deref(), Some(&l.tipo)))?;
        // O detalhe do limite fala do turno interrompido; aqui nada saiu, e o veredito fica na
        // sessão para as mensagens também.
        Some(Veredito { detalhe: "Nada foi enviado. Espere o limite renovar ou autorize o uso extra.".into(), ..v })
    }

    /// Uma janela do plano em 100%, pelo aviso ou pelo ``get_usage``. Sem saber se o uso extra
    /// está ligado, ela só segura o ``/btw``: travar a sessão pararia as mensagens de quem
    /// deixou o uso extra desligado.
    fn janela_cheia(&self) -> Option<String> {
        let agora = agora_ms();
        let mut tipos: Vec<&String> = self.limites.keys().chain(self.uso_plano.keys()).collect();
        tipos.sort();
        tipos.dedup();
        tipos
            .into_iter()
            .find(|t| {
                self.medida_limite(t)
                    .is_some_and(|m| m.utilizacao >= 1.0 && (m.renova_em.is_some() || agora - m.em_ms < VALIDADE_SEM_RENOVAR_MS))
            })
            .cloned()
    }

    /// A trava não deixou o ``/btw`` sair: como numa mensagem, a pergunta volta para o prompt.
    fn aparte_recusado(&mut self, chave: &str, id: u64, pergunta: &str, motivo: &str) {
        let Some(i) = self.idx(chave) else { return };
        self.sessoes[i].conversa.responder_aparte(id, RespostaAparte::Falhou(motivo.into()));
        // Embaixo do que já estiver lá (a mensagem que ia na frente pode ter voltado antes).
        let s = &mut self.sessoes[i];
        let editor = if self.ativa == chave { &mut self.editor } else { &mut s.rascunho };
        let volta = format!("/btw {pergunta}");
        let texto = if editor.vazio() { volta } else { format!("{}\n\n{volta}", editor.texto) };
        editor.definir(&texto);
        // Recusado pelo agente, o aviso da trava pode ainda estar a caminho: ele é que abre o
        // cartão, com o motivo certo.
        if !self.sessoes[i].liberado() {
            self.mostrar_cobranca(chave);
        }
    }

    fn aparte_respondido(&mut self, chave: &str, id: u64, session_id: Option<String>, pergunta: String, res: Result<Option<String>, String>) {
        if res.as_ref().is_err_and(|e| e == APARTE_NAO_ENVIADO) {
            return self.aparte_recusado(chave, id, &pergunta, APARTE_NAO_ENVIADO);
        }
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        // A resposta do ``/btw`` não vem pelo fluxo de eventos, que é o que marca o uso.
        s.ultimo_uso = Instant::now();
        let resposta = match res {
            Ok(Some(texto)) => {
                // Depois de um ``/clear`` no meio, a resposta era sobre a conversa de antes. A
                // pergunta que saiu antes do primeiro ``init`` ainda não tinha o id.
                if session_id.is_none() || s.session_id == session_id {
                    s.apartes.push((pergunta, texto.clone()));
                }
                RespostaAparte::Pronta(texto)
            }
            Ok(None) => RespostaAparte::Falhou("o Claude não teve resposta: pergunte de outro jeito, ou na conversa".into()),
            Err(erro) => RespostaAparte::Falhou(format!("não deu certo: {erro}")),
        };
        if s.conversa.responder_aparte(id, resposta) {
            self.mudou(chave);
        }
    }

    // ------------------------------------------------------------------ seleção

    /// Copia o texto selecionado com o mouse (fora da thread da tela: o ``wl-copy`` e o
    /// ``xclip`` rodam como processo). O destaque fica até o próximo clique ou tecla.
    pub fn copiar_selecao(&mut self) {
        let Some(sel) = self.selecao.filter(|s| s.arrastou) else {
            self.selecao = None;
            return;
        };
        let Some(tela) = self.tela_da_selecao.as_ref() else { return };
        // O botão ``copiar`` dos blocos de código é só da tela, e não entra no texto.
        let botoes: Vec<Rect> = self.alvos.iter().filter(|(_, a)| matches!(a, Alvo::Conversa(conversa::AlvoConversa::Copiar(_)))).map(|(r, _)| *r).collect();
        let texto = sel.texto(tela, &botoes);
        self.copiar_texto(texto);
    }

    /// Põe ``texto`` na área de transferência e avisa quanto foi; vale para a seleção e para o
    /// botão ``copiar`` dos blocos de código.
    pub fn copiar_texto(&mut self, texto: String) {
        if texto.is_empty() {
            return;
        }
        let linhas = texto.lines().count();
        let (copiar, tx) = (self.cfg.copiar.clone(), self.tx.clone());
        tokio::task::spawn_blocking(move || {
            let aviso = match copiar(&texto) {
                Ok(()) if linhas == 1 => (format!("copiado: {} caracteres", texto.chars().count()), Sev::Info),
                Ok(()) => (format!("copiado: {linhas} linhas"), Sev::Info),
                Err(e) => (format!("não consegui copiar: {e}"), Sev::Erro),
            };
            let _ = tx.send(Msg::Notificar(aviso.0, aviso.1));
        });
        self.sujo = true;
    }

    // ------------------------------------------------------------------ worktree

    /// A sessão ``i`` ainda pode escolher o worktree: nenhuma mensagem saiu e ele não foi criado.
    fn antes_da_primeira(&self, i: usize) -> bool {
        let s = &self.sessoes[i];
        s.session_id.is_none() && !s.teve_turno && !s.so_leitura && s.inicio_turno.is_none() && s.instrucao.is_none()
    }

    /// ``Some(true)`` no clone de um repositório, ``Some(false)`` num worktree ou fora do git,
    /// ``None`` enquanto o git da pasta não foi lido.
    fn no_clone(&self, cwd: &str) -> Option<bool> {
        self.git.get(cwd).map(|g| g.as_ref().is_some_and(|g| !g.worktree))
    }

    /// A próxima mensagem da sessão ``i`` vai antes para um worktree. Com o git da pasta ainda
    /// não lido, vale uma olhada no disco; quem decide de verdade é o ``worktree::preparar``, que
    /// roda o git. Com a trava de cobrança fechada numa conexão já aberta, não vai: a mensagem
    /// seria recusada, e o worktree ficaria criado à toa.
    fn vai_para_worktree(&self, i: usize) -> bool {
        let s = &self.sessoes[i];
        let travada = s.conexao.is_some() && !s.liberado();
        let no_clone = self.no_clone(&s.cwd).unwrap_or_else(|| worktree::parece_clone(&s.cwd));
        s.worktree && s.criando_worktree.is_none() && !travada && self.antes_da_primeira(i) && no_clone
    }

    /// A linha do worktree nas boas-vindas da sessão ``i``.
    fn atualizar_boas_vindas(&mut self, i: usize) {
        let linha = (self.antes_da_primeira(i) && self.no_clone(&self.sessoes[i].cwd) == Some(true)).then(|| {
            if self.sessoes[i].worktree {
                "na 1ª mensagem, vai para um worktree novo ao lado do clone · F5 ou clique aqui deixa no clone".to_string()
            } else {
                "fica no clone · F5 ou clique aqui leva para um worktree novo na 1ª mensagem".to_string()
            }
        });
        self.sessoes[i].conversa.definir_worktree(linha);
    }

    /// F5: liga e desliga o worktree da sessão aberta, antes da primeira mensagem.
    pub fn trocar_worktree(&mut self) {
        let Some(i) = self.idx(&self.ativa.clone()) else { return };
        let s = &self.sessoes[i];
        let aviso = if s.criando_worktree.is_some() {
            Some("O worktree desta sessão já está sendo criado.")
        } else if !self.antes_da_primeira(i) {
            Some("O worktree só se escolhe antes da primeira mensagem da sessão.")
        } else {
            match self.no_clone(&s.cwd) {
                Some(true) => None,
                Some(false) if self.git.get(&s.cwd).is_some_and(Option::is_some) => Some("Esta sessão já está num worktree."),
                Some(false) => Some("Esta pasta não é um repositório git: não há worktree a criar."),
                None => Some("Ainda lendo o git desta pasta; tente de novo num instante."),
            }
        };
        if let Some(aviso) = aviso {
            self.notificar(aviso, Sev::Aviso);
            return;
        }
        let s = &mut self.sessoes[i];
        s.worktree = !s.worktree;
        let texto = if s.worktree {
            "Na 1ª mensagem, esta sessão vai para um worktree novo."
        } else {
            "Esta sessão fica no clone."
        };
        self.atualizar_boas_vindas(i);
        self.notificar(texto, Sev::Info);
    }

    /// Cria (fora da thread da tela) o worktree da sessão; ``texto`` sai quando ele ficar pronto.
    fn criar_worktree(&mut self, chave: &str, texto: &str) {
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        s.criando_worktree = Some(vec![texto.to_string()]);
        s.conversa.adicionar_aviso("criando o worktree desta sessão (git fetch e git worktree add)…");
        let (tx, cwd, dono, texto) = (self.tx.clone(), s.cwd.clone(), chave.to_string(), texto.to_string());
        tokio::task::spawn_blocking(move || {
            let res = worktree::preparar(&cwd, &texto);
            let _ = tx.send(Msg::Worktree { chave: dono, res });
        });
        self.mudou(chave);
    }

    fn worktree_pronto(&mut self, chave: &str, res: Result<Option<Preparado>, String>) {
        let Some(i) = self.idx(chave) else {
            if let Ok(Some(p)) = res {
                self.notificar(format!("O worktree {} ficou pronto, mas a sessão já tinha sido fechada.", pasta_curta(&p.pasta)), Sev::Aviso);
            }
            return;
        };
        let pendentes = self.sessoes[i].criando_worktree.take().unwrap_or_default();
        match res {
            Ok(Some(p)) => {
                // O worktree é do projeto do clone, como a próxima lista vai dizer pelo git: sem
                // esperar por ela, o processo novo já sobe com as pastas extras do environment.
                // Só com o projeto do clone já no mapa: sem ele, o worktree espera a leitura rápida.
                let clone = self.sessoes[i].cwd.trim_end_matches('/').to_string();
                if let Some(projeto) = self.projetos.get(&clone).cloned() {
                    self.projetos.entry(p.cwd.trim_end_matches('/').to_string()).or_insert(projeto);
                }
                let s = &mut self.sessoes[i];
                // O processo aberto no clone sai; a geração nova (no conectar) descarta o que
                // ainda chegar dele.
                if let Some(c) = s.conexao.take() {
                    tokio::spawn(async move { c.encerrar().await });
                }
                s.conectando = false;
                for acao in std::mem::take(&mut s.fila) {
                    if let Acao::Aparte { id, .. } = acao {
                        let falha = RespostaAparte::Falhou("a sessão foi para um worktree antes de a pergunta sair; pergunte de novo".into());
                        s.conversa.responder_aparte(id, falha);
                    }
                }
                s.uso = Uso::default();
                s.mcp = None;
                s.cwd = p.cwd.clone();
                s.conversa.pasta = pasta_curta(&p.cwd);
                s.instrucao = Some(p.instrucao());
                s.conversa.adicionar_aviso(&p.aviso(pasta_curta));
                self.notificar(format!("worktree {}", pasta_curta(&p.pasta)), Sev::Info);
                self.conectar(chave);
                self.agendar_lista();
            }
            Ok(None) => {
                // Não era o clone de um repositório: a sessão fica onde está.
                self.sessoes[i].worktree = false;
                self.sessoes[i].conversa.adicionar_aviso("a pasta não é o clone de um repositório: a sessão fica nela, sem worktree");
            }
            Err(erro) => {
                let s = &mut self.sessoes[i];
                s.conversa.adicionar_aviso(&format!(
                    "não consegui criar o worktree: {erro}. A mensagem não foi enviada: Enter tenta de novo, e F5 antes \
                     disso deixa a sessão no clone."
                ));
                // A mensagem volta para o prompt na frente do que já estiver escrito lá.
                let junta = |editor: &mut Editor| {
                    let mut texto = pendentes.join("\n\n");
                    if !editor.vazio() {
                        texto = format!("{texto}\n\n{}", editor.texto);
                    }
                    editor.definir(&texto);
                };
                if self.ativa == chave {
                    junta(&mut self.editor);
                } else {
                    junta(&mut s.rascunho);
                }
                self.notificar("O worktree não foi criado: a mensagem voltou para o prompt.", Sev::Erro);
                self.mudou(chave);
                return;
            }
        }
        for texto in pendentes {
            self.enviar(chave, &texto);
        }
        self.mudou(chave);
    }

    // ------------------------------------------------------------------ mensagens de fundo

    pub fn receber(&mut self, msg: Msg) {
        // O terminal diz ele mesmo quando a tela precisa mudar.
        if !matches!(msg, Msg::Terminal { .. }) {
            self.sujo = true;
        }
        match msg {
            Msg::StatusConta { nome, status } => self.receber_status_conta(nome, status),
            Msg::ContaCriada { res } => self.receber_conta_criada(res),
            Msg::Conectou { chave, geracao, res } => self.conectou(&chave, geracao, res),
            Msg::NotificacaoClicada { chave } => self.notificacao_clicada(&chave),
            Msg::Aparte { chave, id, session_id, pergunta, res } => self.aparte_respondido(&chave, id, session_id, pergunta, res),
            Msg::Contexto { chave, valor } => {
                if let Some(i) = self.idx(&chave) {
                    self.sessoes[i].uso.aplicar_contexto(&valor);
                }
            }
            Msg::UsoPlano { chave, geracao, seq, pedido_ms, valor } => match valor.as_ref().map(ler_uso_plano) {
                // Só o último pedido que falhou volta para a fila (um mais novo já saiu), e só
                // algumas vezes seguidas: sem rede, o app não fica pedindo a cada 30 s.
                None | Some(UsoPlanoLido::Falhou) => {
                    // A conexão que saiu no meio do pedido (a sessão fechada, ou a parada que
                    // soltou o processo) não conta como falha: outra pede no lugar dela.
                    let mesma = self.idx(&chave).is_some_and(|i| self.sessoes[i].geracao == geracao);
                    if seq == self.uso_plano_seq && !mesma {
                        self.uso_plano_adiado = true;
                    } else if seq == self.uso_plano_seq {
                        self.uso_plano_falhas += 1;
                        self.uso_plano_adiado |= self.uso_plano_falhas < USO_PLANO_TENTATIVAS;
                    }
                }
                // A conta da sessão não tem limites de plano (chave de API, provedor de nuvem):
                // a conexão que respondeu não serve para pedir, e outra pede no lugar dela.
                Some(UsoPlanoLido::SemPlano) => {
                    if let Some(i) = self.idx(&chave).filter(|i| self.sessoes[*i].geracao == geracao) {
                        self.sessoes[i].uso_plano = false;
                    }
                    if seq == self.uso_plano_seq {
                        self.uso_plano_adiado = true;
                    }
                }
                Some(UsoPlanoLido::Janelas(janelas)) => {
                    self.uso_plano_falhas = 0;
                    for janela in janelas {
                        if self.uso_plano_ms.get(&janela.tipo).is_some_and(|ms| *ms > pedido_ms) {
                            continue;
                        }
                        self.uso_plano_ms.insert(janela.tipo.clone(), pedido_ms);
                        if janela.aberta {
                            self.janelas_fechadas.remove(&janela.tipo);
                        } else {
                            self.janelas_fechadas.insert(janela.tipo.clone());
                        }
                        match janela.utilizacao {
                            Some(utilizacao) => {
                                self.uso_plano.insert(janela.tipo, Medida { utilizacao, renova_em: janela.renova_em, em_ms: pedido_ms });
                            }
                            None => {
                                self.uso_plano.remove(&janela.tipo);
                            }
                        }
                    }
                }
            },
            Msg::Environments { lidos, versao_envs, pedido } => self.environments_lidos(lidos, versao_envs, pedido),
            Msg::PrazoEnvironments { chave, geracao } => {
                // Só esta sessão: cada uma tem o prazo dela, contado de quando começou a esperar.
                if self.idx(&chave).is_some_and(|i| self.sessoes[i].esperando_environments && self.sessoes[i].geracao == geracao) {
                    // A leitura que passou do prazo pode estar presa para sempre: as próximas
                    // sessões não esperam por ela, até alguma leitura terminar.
                    self.environments_presos = self.environments_em_voo.is_some();
                    let aviso = if self.rotulos_lidos {
                        "o projeto da pasta demorou a ser lido (git), e a sessão parou de esperar pelo environment dele"
                    } else {
                        "os environments demoraram a ser lidos, e a sessão parou de esperar por eles"
                    };
                    self.abrir_sem_environment(&chave, aviso);
                }
            }
            Msg::Lista { em_disco, registro, projetos, existem, rotulos, ids, da_pesquisa, codigos, versao_envs } => {
                self.em_disco = em_disco;
                self.da_pesquisa = da_pesquisa;
                self.codigos_recebidos = codigos;
                // Pedida com um código que já saiu da pesquisa, ela não traz de volta as sessões dele.
                self.podar_da_pesquisa();
                if ids != self.ids_sessoes {
                    self.ids_sessoes = ids;
                    self.versao_ids += 1;
                }
                self.registro = registro;
                // A lista foi pedida antes: a pasta de uma sessão que o app pôs no mapa depois (o
                // worktree novo, a leitura rápida dos environments) fica.
                let antes = std::mem::replace(&mut self.projetos, projetos);
                for s in &self.sessoes {
                    let pasta = s.cwd.trim_end_matches('/');
                    if let Some(p) = antes.get(pasta).filter(|_| !self.projetos.contains_key(pasta)) {
                        self.projetos.insert(pasta.to_string(), p.clone());
                    }
                }
                // Com um environment criado ou apagado depois do pedido, os rótulos desta lista
                // estão velhos: ficam os de agora, e outra lista vem com os novos.
                if versao_envs == self.versao_envs {
                    self.rotulos = rotulos;
                    self.rotulos_lidos = true;
                    // Uma leitura terminou: o disco e o git voltaram a responder.
                    self.environments_presos = false;
                    self.environments_chegaram();
                } else {
                    self.agendar_lista();
                }
                self.pastas_que_existem = existem;
                for s in self.sessoes.iter_mut().filter(|s| s.so_leitura) {
                    if let Some(id) = &s.session_id {
                        s.estado_externo = self.registro.get(id).and_then(|r| r.estado()).map(str::to_string);
                    }
                }
                let titulos: Vec<(usize, String)> = self.sessoes.iter().enumerate().map(|(i, s)| (i, self.titulo_conversa(s))).collect();
                for (i, t) in titulos {
                    self.sessoes[i].conversa.titulo = t;
                }
                // A pesquisa mudou de código enquanto esta lista era lida: pede outra. Com um
                // pedido mais novo em voo, ele chega depois e passa por aqui de novo.
                if rats_claude::modelo::codigos_na_busca(&self.busca.texto) != self.codigos_recebidos {
                    self.agendar_lista();
                }
            }
            Msg::Historico { chave, mensagens, janela, erro } => {
                // As mensagens viram a conversa e são liberadas; a leitura deixou a arena da
                // thread que leu no tamanho do pico (veja ``memoria``), e o ``tique`` devolve. A
                // releitura sem nada novo (a da sessão só leitura, a cada 2 s) não pede: ela lê uma
                // linha por vez e só guarda os esqueletos, e a arena volta ao mesmo tamanho a cada
                // vez.
                self.memoria_a_devolver |= !mensagens.is_empty();
                self.historico_lido(&chave, mensagens, janela, erro);
            }
            Msg::Git(git) => {
                self.git.extend(git);
                for i in 0..self.sessoes.len() {
                    self.atualizar_boas_vindas(i);
                }
            }
            Msg::Worktree { chave, res } => self.worktree_pronto(&chave, res),
            Msg::Indice { cwd, arquivos } => {
                self.indexando.remove(&cwd);
                self.indices.insert(cwd, (Instant::now(), arquivos));
                if arquivos::token_arroba(&self.editor.texto, self.editor.cursor).is_some() {
                    self.atualizar_menu();
                }
            }
            Msg::Colado { chave, dados, texto } => match (dados, texto) {
                (Some(d), _) => self.preparar_imagem(chave, d),
                (None, Some(t)) if self.ativa == chave => {
                    self.editor.inserir(&t);
                    self.apos_editar();
                }
                _ => self.notificar("A área de transferência está vazia.", Sev::Aviso),
            },
            Msg::ColadoNaBusca { texto, limpeza } => {
                self.colando = self.colando.saturating_sub(1);
                // A pessoa apagou a pesquisa depois do ctrl+v: desistiu de colar.
                if limpeza != self.limpezas_busca {
                    return;
                }
                // Só cola se a pesquisa ainda está em foco e à vista: o texto não vai parar em outro
                // campo, nem no da pesquisa escondido atrás da ajuda.
                if self.foco != Foco::Busca || self.ajuda || self.seletor_temas.is_some() {
                    if matches!(&texto, Ok(Some(t)) if !t.trim().is_empty()) {
                        self.notificar("O texto colado chegou depois que a pesquisa saiu da tela, e ficou de fora.", Sev::Aviso);
                    }
                    return;
                }
                match texto.map(|t| t.as_deref().map(uma_linha).filter(|t| !t.is_empty())) {
                    Ok(Some(t)) => {
                        self.busca.inserir(&t);
                        self.pesquisa_mudou();
                    }
                    Ok(None) => self.notificar("A área de transferência não tem texto.", Sev::Aviso),
                    Err(e) => self.notificar(format!("Não consegui ler a área de transferência: {e}."), Sev::Erro),
                }
            }
            Msg::ColadoNoEnvironment { texto, campo, caixa } => self.receber_colado_no_environment(texto, campo, caixa),
            Msg::EnvironmentCriado { pedido, env, res } => self.concluir_environment(pedido, env, res),
            Msg::EnvironmentApagado { projeto, rotulo, res } => self.concluir_apagar_environment(projeto, rotulo, res),
            Msg::DiagramaDescartado { chave } => self.diagramas.esquecer(&chave),
            Msg::Diagrama { chave, res } => {
                self.diagramas.concluir(&chave, res);
                self.sujo = true;
            }
            Msg::ImagemPronta { chave, res } => match res {
                Ok(imagem) => {
                    let Some(i) = self.idx(&chave) else { return };
                    let n = self.sessoes[i].proxima_imagem;
                    self.sessoes[i].proxima_imagem += 1;
                    self.sessoes[i].imagens.insert(n, imagem);
                    if self.ativa == chave {
                        self.editor.inserir(&format!("[Imagem #{n}] "));
                        self.apos_editar();
                    }
                }
                Err(e) => self.notificar(format!("imagem não anexada: {e}"), Sev::Erro),
            },
            Msg::ErroEnvio { chave, erro } => {
                if let Some(i) = self.idx(&chave) {
                    // A que falhou não espera mais a vez.
                    self.sessoes[i].na_fila = self.sessoes[i].na_fila.saturating_sub(1);
                    self.sessoes[i].inicio_turno = None;
                    self.sessoes[i].conversa.adicionar_aviso(&format!("erro: {erro}"));
                    self.mudou(&chave);
                }
            }
            Msg::TarefaNaoParou { chave, id, erro } => {
                if let Some(i) = self.idx(&chave) {
                    if let Some(t) = self.sessoes[i].fundo.iter_mut().find(|t| t.id == id) {
                        t.parando = false;
                    }
                }
                self.notificar(format!("não consegui parar a tarefa: {erro}"), Sev::Erro);
            }
            Msg::Notificar(t, sev) => self.notificar(t, sev),
            Msg::Diff { chave, geracao, res } => self.diff_lido(&chave, geracao, res),
            Msg::Terminal { chave, id, aviso } => self.aviso_do_terminal(&chave, id, aviso),
            Msg::ColadoNoTerminal { chave, texto } => self.colado_no_terminal(&chave, texto),
            Msg::Pr { pasta, branch, res } => self.pr_lido(pasta, branch, res),
            Msg::WorktreeRemovido { chave, res } => self.worktree_removido(chave, res),
            Msg::Medido { chave, geracao, retomavel } => self.medido(&chave, geracao, retomavel),
            Msg::Soltou { chave, geracao, chave_saida } => self.soltou(&chave, geracao, &chave_saida),
            Msg::Contado { chave, geracao, lidas } => {
                // A contagem leu o transcript inteiro numa thread, como uma leitura de histórico.
                self.memoria_a_devolver = true;
                self.contado(&chave, geracao, lidas);
            }
        }
    }

    /// Tira da tela os avisos que já passaram do tempo.
    fn expirar_avisos(&mut self) {
        let antes = self.toasts.len();
        self.toasts.retain(|t| t.ate > Instant::now());
        if self.toasts.len() != antes {
            self.sujo = true;
        }
    }

    /// O relógio do app (a cada 100 ms): lista, leitura das sessões só-leitura, avisos que vencem.
    pub fn tique(&mut self) {
        self.quadro = self.quadro.wrapping_add(1);
        // Na tela de contas, nenhuma conta foi escolhida: gravar as sessões abertas apagaria as
        // da conta das preferências que o app leu ao nascer. Só os avisos passam.
        if self.contas.is_some() {
            self.expirar_avisos();
            return;
        }
        self.guardar_abertas(false);
        self.hibernar_paradas();
        for i in 0..self.sessoes.len() {
            let s = &mut self.sessoes[i];
            if s.lendo || s.contagem_pendente.is_none() {
                continue;
            }
            let (geracao, lidas) = s.contagem_pendente.take().unwrap();
            if s.geracao == geracao && !s.tem_processo() && !s.so_leitura {
                // A leitura que terminou pode ter trazido o que outro processo escreveu depois da
                // conta: ``lidas`` não volta para trás, ou a releitura repetiria essas mensagens.
                let lidas = lidas.max(s.lidas);
                self.virar_adiada(i, lidas);
            }
        }
        // Um ``malloc_trim`` a cada ``DEVOLVER_MEMORIA_A_CADA`` no máximo: ao iniciar, o app lê o
        // histórico de dezenas de sessões de uma vez, e o que chega depois do primeiro espera a vez.
        if self.memoria_a_devolver && self.memoria_devolvida.is_none_or(|t| t.elapsed() >= DEVOLVER_MEMORIA_A_CADA) {
            self.memoria_a_devolver = false;
            self.memoria_devolvida = Some(Instant::now());
            tokio::task::spawn_blocking(rats_claude::memoria::devolver_ao_sistema);
        }
        self.desenhar_diagramas();
        if self.ultima_lista.elapsed() >= self.cfg.atualizar_a_cada {
            self.agendar_lista();
        }
        self.agendar_pr();
        if self.uso_plano_adiado && self.uso_plano_pedido.is_none_or(|t| t.elapsed() >= USO_PLANO_A_CADA) {
            self.atualizar_uso_plano(None);
        }
        if self.ultima_leitura.elapsed() >= self.cfg.ler_a_cada {
            self.ultima_leitura = Instant::now();
            let mut chaves: Vec<String> = self.sessoes.iter().filter(|s| s.so_leitura).map(|s| s.chave.clone()).collect();
            // A adiada aberta na tela também, quando a lista mostra o transcript mudado: outro
            // processo (um terminal, outra janela do rtc) pode ter escrito nela, e a primeira
            // mensagem daqui retoma a conversa inteira, que tem de estar na tela antes. A data vem
            // da lista, que já lê o disco: sem mudança, nada é lido. As outras adiadas leem
            // quando são abertas (``abrir``).
            if let Some(i) = self.idx(&self.ativa.clone()).filter(|i| self.sessoes[*i].adiada) {
                let id = self.sessoes[i].session_id.clone();
                let modificado = self.em_disco.iter().find(|e| Some(&e.session_id) == id.as_ref()).map(|e| e.last_modified).unwrap_or(0);
                // Com uma leitura em voo, a data fica para o próximo tique: a leitura que já saiu
                // pode ter lido o arquivo antes da mudança.
                if modificado > self.sessoes[i].modificado_lido && !self.sessoes[i].lendo {
                    self.sessoes[i].modificado_lido = modificado;
                    chaves.push(self.sessoes[i].chave.clone());
                }
            }
            for c in chaves {
                self.ler_novas(&c, None);
            }
        }
        self.expirar_avisos();
        let mut mudaram = vec![];
        for s in self.sessoes.iter_mut() {
            if s.conversa.fechar_cancelados() {
                mudaram.push(s.chave.clone());
            }
        }
        for c in mudaram {
            self.mudou(&c);
            if self.ativa == c {
                self.focar_pendente_ou_prompt();
            }
        }
        if let Foco::Cartao(n) = self.foco {
            let valido = self.ativa().and_then(|s| s.conversa.itens.get(n)).map(|i| i.item.focavel()).unwrap_or(false);
            if !valido {
                self.focar_pendente_ou_prompt();
            }
        }
    }

    /// Encerra o processo do Claude Code das sessões paradas há ``hibernar_apos``. Cada processo
    /// segura de 100 a 250 MB, e o app chega a ter dezenas de sessões abertas, quase todas
    /// paradas. A sessão continua aberta, com a conversa na tela, e a próxima mensagem retoma a
    /// conversa pelo ``--resume``, pelo mesmo caminho da sessão que perdeu a conexão: a camada 1
    /// da trava confere a conta de novo antes de a mensagem sair.
    ///
    /// Nenhuma fica por causa do uso do plano na lateral: o rtc só o pede quando uma sessão
    /// conecta ou termina um turno, e uma sessão parada com processo não o atualizaria.
    fn hibernar_paradas(&mut self) {
        let limite = self.cfg.hibernar_apos;
        let paradas: Vec<usize> = (0..self.sessoes.len()).filter(|&i| !self.com_remote_control(i) && self.sessoes[i].parada_ha(limite)).collect();
        for i in paradas {
            let s = &mut self.sessoes[i];
            let Some(id) = s.session_id.clone() else {
                // Sem conversa para retomar (nenhuma mensagem ainda): a próxima abre outra.
                self.soltar(i);
                continue;
            };
            // Antes de soltar, lê o transcript, fora da thread da tela (a busca pode rodar o
            // ``git``): sem conversa (um ``/clear`` que ainda não gravou a sessão nova, ou só
            // gravou a linha do comando), o ``--resume`` não acharia o que retomar.
            s.medindo = true;
            let (pasta, cwd, tx, chave, geracao) = (self.cfg.pasta_projetos.clone(), s.cwd.clone(), self.tx.clone(), s.chave.clone(), s.geracao);
            tokio::task::spawn_blocking(move || {
                // Um pânico na leitura deixaria ``medindo`` preso, e a sessão nunca mais soltaria o
                // processo: ele conta como transcript sem conversa.
                let ler = std::panic::AssertUnwindSafe(|| sessoes::conversa_para_retomar(&pasta, &id, Some(&cwd)));
                let retomavel = std::panic::catch_unwind(ler).unwrap_or(false);
                let _ = tx.send(Msg::Medido { chave, geracao, retomavel });
            });
        }
    }

    /// A leitura do transcript da sessão parada voltou: sem conversa para retomar, ela fica com o
    /// processo por mais um prazo; com ela, solta, se continua parada.
    fn medido(&mut self, chave: &str, geracao: u64, retomavel: bool) {
        let Some(i) = self.idx(chave) else { return };
        self.sessoes[i].medindo = false;
        // A sessão voltou a conversar, ou perdeu a conexão, enquanto a medida corria.
        if self.sessoes[i].geracao != geracao {
            return;
        }
        // A leitura do transcript inteiro deixa a arena da thread no tamanho do pico.
        self.memoria_a_devolver = true;
        if !retomavel {
            self.sessoes[i].ultimo_uso = Instant::now();
            return;
        }
        // Enquanto a medida corria, a sessão pode ter voltado a conversar, ou ligado o Remote
        // Control.
        if !self.sessoes[i].parada_ha(self.cfg.hibernar_apos) || self.com_remote_control(i) {
            return;
        }
        self.soltar(i);
    }

    /// Com o Remote Control ligado, o processo é a ponte com o claude.ai e o celular: sem ele, o
    /// que vem de lá não chega a lugar nenhum.
    fn com_remote_control(&self, i: usize) -> bool {
        self.sessoes[i].session_id.as_ref().and_then(|id| self.registro.get(id)).is_some_and(|r| r.remoto)
    }

    /// Solta o processo da sessão ``i``.
    fn soltar(&mut self, i: usize) {
        let limite = self.cfg.hibernar_apos;
        let s = &mut self.sessoes[i];
        let Some(c) = s.conexao.take() else { return };
        // A geração nova descarta o que ainda chegar do processo que sai.
        s.geracao += 1;
        s.soltou = true;
        s.veredito = Veredito::pendente();
        // O AUTORIZO expira com o processo: na dúvida, a sessão trava. Se a conta ainda precisar,
        // a próxima mensagem mostra o cartão da trava de novo (decisão da pessoa em 14/12/2026).
        s.autorizado = Arc::new(AtomicBool::new(false));
        let saida = chave_de_saida(s);
        let (tx, chave, geracao, chave_saida) = (self.tx.clone(), s.chave.clone(), s.geracao, saida.clone());
        let tarefa = tokio::spawn(async move {
            c.encerrar().await;
            let _ = tx.send(Msg::Soltou { chave, geracao, chave_saida });
        });
        let minutos = limite.as_secs() / 60;
        let depois = if s.session_id.is_some() {
            "A próxima mensagem retoma a sessão, sem as permissões dadas só para esta sessão."
        } else {
            "A próxima mensagem abre outro."
        };
        s.conversa.adicionar_aviso(&format!("o processo do Claude Code saiu depois de {minutos} min parado, para liberar memória. {depois}"));
        let chave = s.chave.clone();
        self.saindo.insert(saida, tarefa);
        self.mudou(&chave);
    }

    /// A sessão ``c`` esperou para abrir o processo (o de antes saindo, os environments) e abre
    /// agora; ``esperar`` é o do ``conectar_com``. Um terminal pode ter aberto a sessão nesse
    /// meio-tempo: a mesma conferência do envio, de novo, agora que o processo novo vai abrir. Se
    /// ele está com ela, o que esperava na fila não sai: as mensagens voltam para o prompt, e os
    /// ``/btw`` falham.
    fn conectar_conferindo(&mut self, c: &str, esperar: bool) {
        let Some(i) = self.idx(c) else { return };
        let fila = std::mem::take(&mut self.sessoes[i].fila);
        // Sem mensagem nem ``/btw`` na fila, quem pediu o processo foi a pessoa (o ``F6`` que
        // assume, a sessão reaberta pela lista): a conferência já foi feita, ou a pessoa
        // escolheu assumir.
        if !fila.iter().any(|a| matches!(a, Acao::Enviar(_) | Acao::Aparte { .. })) {
            self.sessoes[i].fila = fila;
            self.conectar_com(c, esperar);
            return;
        }
        let textos: Vec<&str> = fila.iter().filter_map(|a| if let Acao::Enviar(t) = a { Some(t.as_str()) } else { None }).collect();
        let devolver = (!textos.is_empty()).then(|| textos.join("\n\n"));
        let o_que = if devolver.is_some() { "a mensagem" } else { "a pergunta" };
        // O texto esperou até uns 5 s na fila, e a pessoa pode ter trocado de sessão ou
        // começado outro texto: aí ele vai para o rascunho da sessão ou, sem lugar, para o chat.
        let no_prompt = self.ativa == c && self.editor.vazio();
        if self.aberta_em_outro_lugar(c, devolver.as_deref(), o_que) {
            let i = self.idx(c).unwrap();
            if let Some(texto) = devolver.filter(|_| !no_prompt) {
                self.devolver_texto(c, &texto);
            }
            for acao in fila {
                if let Acao::Aparte { id, pergunta } = acao {
                    let falha = RespostaAparte::Falhou("outro processo abriu a sessão antes de a pergunta sair".into());
                    self.sessoes[i].conversa.responder_aparte(id, falha);
                    // Como o ``/btw`` recusado pela trava: a pergunta volta, para perguntar de novo.
                    self.devolver_texto(c, &format!("/btw {pergunta}"));
                }
            }
            self.mudou(c);
            return;
        }
        let i = self.idx(c).unwrap();
        self.sessoes[i].fila = fila;
        self.conectar_com(c, esperar);
    }

    /// O processo que a sessão parada soltou saiu. Quem pediu outro enquanto ele saía (a sessão,
    /// ou a mesma sessão reaberta pela lista) abre agora. Senão, a sessão conta as mensagens do
    /// transcript (``contado``). A conta é de depois de o processo sair, e por isso pega tudo o
    /// que ele gravou, que já veio ao vivo para a tela; o que outro processo gravasse no
    /// instante entre a saída e a conta ficaria fora da tela, mas dois processos na mesma sessão
    /// já dividem o histórico de qualquer jeito.
    fn soltou(&mut self, chave: &str, geracao: u64, chave_saida: &str) {
        self.saindo.remove(chave_saida);
        let prontas: Vec<String> = self
            .sessoes
            .iter()
            .filter(|s| s.conectar_ao_sair && !self.saindo.contains_key(&chave_de_saida(s)))
            .map(|s| s.chave.clone())
            .collect();
        for c in &prontas {
            let i = self.idx(c).unwrap();
            self.sessoes[i].conectar_ao_sair = false;
            self.sessoes[i].conectando = false;
            self.conectar_conferindo(c, true);
        }
        // A sessão que esperava já foi tratada: ou abriu outro processo, ou outro processo está
        // com ela, e a conta incluiria o que ele escreveu e a leitura só leitura pularia.
        if prontas.iter().any(|c| c == chave) {
            return;
        }
        let Some(i) = self.idx(chave).filter(|&i| self.sessoes[i].geracao == geracao) else { return };
        let s = &self.sessoes[i];
        let Some(id) = s.session_id.clone() else { return };
        let (pasta, cwd, tx, chave) = (self.cfg.pasta_projetos.clone(), s.cwd.clone(), self.tx.clone(), chave.to_string());
        tokio::task::spawn_blocking(move || {
            let lidas = sessoes::contar_mensagens_sessao(&pasta, &id, Some(&cwd));
            let _ = tx.send(Msg::Contado { chave, geracao, lidas });
        });
    }

    /// A conta das mensagens da sessão que soltou o processo: ela vira uma adiada, como as
    /// reabertas ao iniciar, com ``lidas`` contando o que já está na tela. Assim ela relê o que
    /// outro processo escrever no transcript (um ``claude --resume`` num terminal) antes de a
    /// próxima mensagem retomá-la, e a conferência de outro processo a deixa só para leitura, com
    /// o cartão de assumir. Sem a conta, ela fica como a que perdeu a conexão.
    fn contado(&mut self, chave: &str, geracao: u64, lidas: Option<usize>) {
        let Some(lidas) = lidas else { return };
        let Some(i) = self.idx(chave).filter(|&i| self.sessoes[i].geracao == geracao) else { return };
        let s = &mut self.sessoes[i];
        if s.tem_processo() || s.so_leitura {
            return;
        }
        if s.lendo {
            // A leitura em andamento somaria o que trouxe a uma conta que esta substitui: a conta
            // vale quando ela terminar (no ``tique``).
            s.contagem_pendente = Some((geracao, lidas));
            return;
        }
        self.virar_adiada(i, lidas);
    }

    /// Põe de volta o texto de uma mensagem que não saiu: no prompt, se a sessão está na tela e
    /// ele está vazio; no rascunho dela, se ela não está na tela e o rascunho está vazio; senão,
    /// no chat dela, para não se perder.
    fn devolver_texto(&mut self, chave: &str, texto: &str) {
        let Some(i) = self.idx(chave) else { return };
        if self.ativa == chave && self.editor.vazio() {
            self.editor.definir(texto);
        } else if self.ativa != chave && self.sessoes[i].rascunho.vazio() {
            self.sessoes[i].rascunho.definir(texto);
        } else {
            self.sessoes[i].conversa.adicionar_aviso(&format!("não enviada: {texto}"));
        }
    }

    fn virar_adiada(&mut self, i: usize, lidas: usize) {
        let s = &mut self.sessoes[i];
        s.adiada = true;
        s.lidas = lidas;
        // A primeira olhada na lista relê, e só traz o que veio depois da contagem.
        s.modificado_lido = 0;
        let chave = s.chave.clone();
        self.mudou(&chave);
    }

    /// Alguma coisa gira na tela (precisa redesenhar a cada quadro).
    pub fn animando(&self) -> bool {
        // Um arrasto de cabeçalho com conta pendente espera o próximo desenho para acabar.
        self.arrasto_grupo.as_ref().is_some_and(|a| a.ponteiro.is_some() || a.soltou.is_some())
            || self.entradas.iter().any(|e| e.estado.as_deref() == Some("processando"))
            || self.ativa().map(|s| s.inicio_turno.is_some() || !s.fundo.is_empty()).unwrap_or(false)
    }

    // ------------------------------------------------------------------ menu: comandos (/) e arquivos (@)

    /// Depois de cada mudança no prompt.
    pub fn apos_editar(&mut self) {
        if let Some(v) = &self.valor_navegado {
            if *v != self.editor.texto {
                // A pessoa editou o que veio do histórico: o próximo ↑ recomeça do fim.
                self.nav = None;
                self.valor_navegado = None;
            }
        }
        self.atualizar_menu();
        self.sujo = true;
    }

    pub fn atualizar_menu(&mut self) {
        let valor = self.editor.texto.clone();
        if self.busca_original.is_some() {
            let achados = hist::buscar(self.historico(), &valor);
            self.menu.mostrar(ModoMenu::Historico, achados.into_iter().map(ItemMenu::Historico).collect());
            self.atualizar_dica();
            return;
        }
        if Some(&valor) == self.valor_navegado.as_ref() {
            // Veio do histórico: um "/compact" antigo não abre o menu de comandos.
            self.menu.fechar();
            self.atualizar_dica();
            return;
        }
        if valor.starts_with('/') {
            let cs = filtrar_comandos(&self.comandos, &valor);
            self.menu.mostrar(ModoMenu::Comandos, cs.into_iter().map(ItemMenu::Comando).collect());
        } else if let Some((_, fragmento)) = arquivos::token_arroba(&valor, self.editor.cursor) {
            let cwd = self.pasta_ativa();
            let indice = self.indice(&cwd);
            let achados = arquivos::sugerir(&cwd, &fragmento, indice.as_deref());
            self.menu.mostrar(ModoMenu::Arquivos, achados.into_iter().map(ItemMenu::Arquivo).collect());
        } else {
            self.menu.fechar();
        }
        self.atualizar_dica();
    }

    /// A sugestão do Claude Code que o prompt mostra agora: só com o prompt vazio e sem menu nem
    /// busca no histórico abertos, e nunca numa sessão só de leitura ou travada.
    pub fn sugestao_visivel(&self) -> Option<&str> {
        if !self.editor.vazio() || self.menu.aberto() || self.busca_original.is_some() {
            return None;
        }
        self.ativa().filter(|s| !s.so_leitura && s.liberado()).and_then(|s| s.sugestao.as_deref())
    }

    /// A sugestão que a pessoa está vendo, e se ela saiu cortada: a visível, se o último desenho
    /// a mostrou.
    pub fn sugestao_vista(&self) -> Option<(String, bool)> {
        let atual = self.sugestao_visivel()?;
        self.sugestao_desenhada.clone().filter(|(t, _)| t == atual)
    }

    pub fn atualizar_dica(&mut self) {
        let valor = &self.editor.texto;
        self.dica = if self.busca_original.is_some() {
            if self.menu.aberto() { DICA_BUSCA } else { DICA_BUSCA_VAZIA }.into()
        } else if self.menu.aberto() {
            if self.menu.modo == ModoMenu::Comandos { DICA_MENU } else { DICA_ARQUIVOS }.into()
        } else {
            let mut dica = DICA_PROMPT.to_string();
            if let Some(resto) = valor.strip_prefix('/') {
                if let Some((nome, _)) = resto.split_once(' ') {
                    if !nome.is_empty() && !nome.chars().any(char::is_whitespace) {
                        if let Some(c) = self.comandos.iter().find(|c| c.nome == nome || c.apelidos.iter().any(|a| a == nome)) {
                            if !c.dica.is_empty() {
                                dica = format!("/{} {} · enter envia", c.nome, c.dica);
                            }
                        }
                    }
                }
            }
            if let Some(s) = self.ativa() {
                let partes: Vec<String> = anexos::marcadores(valor)
                    .into_iter()
                    .filter_map(|n| s.imagens.get(&n).map(|img| format!("[Imagem #{n}] {}", img.resumo())))
                    .collect();
                if !partes.is_empty() {
                    dica = format!("{} · enter envia", partes.join(" · "));
                }
            }
            dica
        };
    }

    /// Índice de arquivos da pasta para a busca do ``@``; monta em segundo plano na 1ª vez.
    fn indice(&mut self, cwd: &str) -> Option<Vec<String>> {
        let guardado = self.indices.get(cwd);
        if let Some((quando, lista)) = guardado {
            if quando.elapsed() < IDADE_MAXIMA_INDICE {
                return Some(lista.clone());
            }
        }
        if self.indexando.insert(cwd.to_string()) {
            let (tx, cwd) = (self.tx.clone(), cwd.to_string());
            tokio::task::spawn_blocking(move || {
                let arquivos = arquivos::indexar(&cwd);
                let _ = tx.send(Msg::Indice { cwd, arquivos });
            });
        }
        guardado.map(|(_, l)| l.clone())
    }

    /// Tab: completa o item escolhido sem enviar. Falso quando o menu está fechado.
    pub fn completar_menu(&mut self) -> bool {
        let Some(item) = self.menu.escolhido() else { return false };
        match item {
            ItemMenu::Comando(c) => {
                self.editor.definir(&format!("/{} ", c.nome));
                self.menu.fechar();
                self.apos_editar();
            }
            outro => self.usar_item(outro),
        }
        true
    }

    /// Troca o ``@texto`` pelo caminho. Numa pasta, o menu continua aberto mostrando o que há nela.
    fn completar_arquivo(&mut self, arquivo: &Arquivo) {
        let Some((inicio, _)) = arquivos::token_arroba(&self.editor.texto, self.editor.cursor) else { return };
        let novo = format!("@{}{}", arquivo.caminho, if arquivo.pasta() { "" } else { " " });
        let fim = self.editor.cursor;
        self.editor.trocar(inicio, fim, &novo);
        self.apos_editar();
    }

    /// Enter no menu: comando sem argumento vai direto; com argumento, completa e espera.
    fn usar_comando(&mut self, c: &Comando) {
        self.menu.fechar();
        if !c.dica.is_empty() {
            self.editor.definir(&format!("/{} ", c.nome));
            self.apos_editar();
            return;
        }
        self.editor.limpar();
        self.apos_editar();
        let texto = format!("/{}", c.nome);
        self.lembrar(&texto);
        let chave = self.ativa.clone();
        self.enviar(&chave, &texto);
    }

    pub fn usar_item(&mut self, item: ItemMenu) {
        match item {
            ItemMenu::Comando(c) => self.usar_comando(&c),
            ItemMenu::Historico(t) => {
                // Do ctrl+r: volta para o prompt para editar ou mandar com Enter.
                self.busca_original = None;
                self.menu.fechar();
                self.mostrar_do_historico(&t);
                self.atualizar_dica();
            }
            ItemMenu::Arquivo(a) => self.completar_arquivo(&a),
        }
    }

    /// Enter no prompt.
    pub fn enviado(&mut self) {
        if self.ativa().is_none() {
            return;
        }
        if self.busca_original.is_some() {
            match self.menu.escolhido() {
                Some(item) => self.usar_item(item),
                None => {
                    self.busca_original = None;
                    self.atualizar_dica();
                }
            }
            return;
        }
        if let Some(item) = self.menu.escolhido() {
            self.usar_item(item);
            return;
        }
        let texto = self.editor.texto.trim().to_string();
        if texto.is_empty() {
            return;
        }
        if self.comando_de_modelo(&texto) {
            self.editor.limpar();
            self.apos_editar();
            return;
        }
        if let Some(pergunta) = pergunta_aparte(&texto) {
            // Sai do prompt antes: se a trava recusar, ``fazer_aparte`` devolve a pergunta para lá.
            let antes = std::mem::take(&mut self.editor);
            let chave = self.ativa.clone();
            if self.perguntar_aparte(&chave, pergunta) {
                self.lembrar(&texto);
            } else {
                self.editor = antes;
            }
            self.apos_editar();
            return;
        }
        let so_leitura = self.ativa().map(|s| s.so_leitura).unwrap_or(false);
        if !so_leitura {
            self.lembrar(&texto);
        }
        self.editor.limpar();
        self.apos_editar();
        let chave = self.ativa.clone();
        self.enviar(&chave, &texto);
    }

    // ------------------------------------------------------------------ histórico do prompt

    fn pasta_ativa(&self) -> String {
        self.ativa().map(|s| self.pasta_da(s)).unwrap_or_else(|| self.cwd.clone())
    }

    /// A pasta em que a sessão trabalha: a dela ou, sem pasta, a do app.
    pub(super) fn pasta_da(&self, s: &SessaoViva) -> String {
        if s.cwd.is_empty() { self.cwd.clone() } else { s.cwd.clone() }
    }

    fn historico(&mut self) -> &Vec<String> {
        let pasta = self.pasta_ativa();
        let leitura = self.cfg.historico_leitura.clone();
        self.historicos.entry(pasta.clone()).or_insert_with(|| hist::ler(&pasta, &leitura))
    }

    fn lembrar(&mut self, texto: &str) {
        let itens = {
            self.historico();
            let pasta = self.pasta_ativa();
            self.historicos.get_mut(&pasta).unwrap()
        };
        if itens.last().map(String::as_str) != Some(texto) {
            itens.push(texto.to_string());
        }
        let sid = self.ativa().and_then(|s| s.session_id.clone());
        hist::gravar(&self.cfg.historico_gravacao, &self.pasta_ativa(), texto, sid.as_deref());
        self.nav = None;
        self.valor_navegado = None;
    }

    fn mostrar_do_historico(&mut self, texto: &str) {
        self.valor_navegado = Some(texto.to_string());
        self.editor.definir(texto);
        self.apos_editar();
    }

    /// ↑ na primeira linha: a mensagem anterior. Falso quando não há para onde ir.
    pub fn historico_anterior(&mut self) -> bool {
        if self.ativa().map(|s| s.so_leitura).unwrap_or(true) {
            return false;
        }
        let n = self.historico().len();
        if n == 0 {
            return false;
        }
        let i = match self.nav {
            None => {
                self.nav_rascunho = self.editor.texto.clone();
                n - 1
            }
            Some(i) => i.saturating_sub(1),
        };
        self.nav = Some(i);
        let t = self.historico()[i].clone();
        self.mostrar_do_historico(&t);
        true
    }

    /// ↓ na última linha: a mensagem seguinte; depois da mais recente, volta o rascunho.
    pub fn historico_seguinte(&mut self) -> bool {
        let Some(atual) = self.nav else { return false };
        let n = self.historico().len();
        let i = atual + 1;
        if i >= n {
            self.nav = None;
            let r = self.nav_rascunho.clone();
            self.mostrar_do_historico(&r);
        } else {
            self.nav = Some(i);
            let t = self.historico()[i].clone();
            self.mostrar_do_historico(&t);
        }
        true
    }

    /// ctrl+r: busca no histórico com o que está no prompt; de novo, vai para o próximo.
    pub fn buscar_historico(&mut self) {
        if self.ativa().map(|s| s.so_leitura).unwrap_or(true) {
            return;
        }
        if self.busca_original.is_some() {
            self.menu.mover(1);
            return;
        }
        self.busca_original = Some(self.editor.texto.clone());
        self.nav = None;
        self.atualizar_menu();
    }

    /// Esc na busca: volta o texto de antes. Falso quando não está buscando.
    pub fn cancelar_busca_historico(&mut self) -> bool {
        let Some(original) = self.busca_original.take() else { return false };
        self.menu.fechar();
        self.mostrar_do_historico(&original);
        self.atualizar_dica();
        true
    }

    // ------------------------------------------------------------------ imagens

    /// Manda para o ``mmdc`` os diagramas que a conversa pediu desde o último tique.
    ///
    /// Um pedido nas cores de uma paleta que já saiu (o ``F9`` passando pelos temas) não roda:
    /// nem o que acabou de chegar, nem o que esperava a vez. Ele é esquecido, e volta a ser
    /// pedido se aquela paleta voltar.
    fn desenhar_diagramas(&mut self) {
        let (Some(mmdc), Some(pasta)) = (self.diagramas.mmdc.clone(), self.diagramas.pasta.clone()) else { return };
        self.tema_dos_diagramas.store(self.tema, Ordering::Relaxed);
        for pedido in self.diagramas.tomar_pedidos() {
            if pedido.paleta != self.paleta {
                self.diagramas.esquecer(&pedido.chave);
                continue;
            }
            let (tx, mmdc, pasta, vagas) = (self.tx.clone(), mmdc.clone(), pasta.clone(), self.vagas_mmdc.clone());
            let (tema, atual) = (self.tema, self.tema_dos_diagramas.clone());
            tokio::spawn(async move {
                let _vaga = vagas.acquire_owned().await;
                let chave = pedido.chave.clone();
                if atual.load(Ordering::Relaxed) != tema {
                    let _ = tx.send(Msg::DiagramaDescartado { chave });
                    return;
                }
                let res = tokio::task::spawn_blocking(move || rats_claude::mermaid::desenhar(&mmdc, &pedido.codigo, &pedido.paleta, &pasta))
                    .await
                    .unwrap_or_else(|e| Err(format!("o desenho do diagrama caiu: {e}")));
                let _ = tx.send(Msg::Diagrama { chave, res });
            });
        }
    }

    /// Abre a imagem clicada no visualizador do sistema. A que só existe na memória (colada,
    /// ou vinda do Claude Code) vai antes para um arquivo no cache.
    pub fn abrir_imagem(&mut self, imagem: &rats_claude::imagens::RefImagem) {
        let (abrir, pasta, imagem, tx) = (self.cfg.abrir.clone(), self.cfg.pasta_cache.clone(), imagem.clone(), self.tx.clone());
        tokio::task::spawn_blocking(move || {
            let res = rats_claude::imagens::arquivo_para_abrir(&imagem, pasta.as_deref()).and_then(|c| abrir(&c));
            if let Err(e) = res {
                let _ = tx.send(Msg::Notificar(format!("não consegui abrir a imagem: {e}"), Sev::Aviso));
            }
        });
    }

    /// ctrl+v: imagem da área de transferência vira [Imagem #N]; sem imagem, cola o texto.
    pub fn colar_no_prompt(&mut self) {
        if self.ativa().map(|s| s.so_leitura).unwrap_or(true) {
            return;
        }
        let (tx, chave, ler) = (self.tx.clone(), self.ativa.clone(), self.cfg.area_de_transferencia.clone());
        tokio::task::spawn_blocking(move || {
            let (dados, texto) = ler();
            let _ = tx.send(Msg::Colado { chave, dados, texto });
        });
    }

    /// ctrl+v na pesquisa da lista: cola o texto da área de transferência (o código de uma sessão,
    /// copiado da conversa), mesmo quando ela também tem imagem.
    pub fn colar_na_busca(&mut self) {
        self.colando += 1;
        let (tx, ler, limpeza) = (self.tx.clone(), self.cfg.texto_da_area_de_transferencia.clone(), self.limpezas_busca);
        tokio::task::spawn_blocking(move || {
            let _ = tx.send(Msg::ColadoNaBusca { texto: ler(), limpeza });
        });
    }

    /// Arquivo de imagem arrastado para o terminal: anexa em vez de colar o caminho.
    pub fn anexar_arquivo_de_imagem(&mut self, caminho: String) {
        if self.ativa().map(|s| s.so_leitura).unwrap_or(true) {
            return;
        }
        let (tx, chave) = (self.tx.clone(), self.ativa.clone());
        tokio::task::spawn_blocking(move || {
            let res = match std::fs::read(&caminho) {
                Ok(d) => anexos::preparar(&d),
                Err(e) => {
                    let _ = tx.send(Msg::Notificar(format!("não consegui ler a imagem: {e}"), Sev::Erro));
                    return;
                }
            };
            let _ = tx.send(Msg::ImagemPronta { chave, res });
        });
    }

    fn preparar_imagem(&self, chave: String, dados: Vec<u8>) {
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let res = anexos::preparar(&dados);
            let _ = tx.send(Msg::ImagemPronta { chave, res });
        });
    }

    // ------------------------------------------------------------------ ações

    pub fn fechar_sessao(&mut self) {
        if self.idx(&self.ativa.clone()).is_none() {
            return;
        }
        self.fechar(&self.ativa.clone());
        self.notificar("sessão fechada", Sev::Info);
    }

    /// Fecha a sessão ``chave``; se era a aberta, abre a mais recente das outras (ou uma nova).
    pub(super) fn fechar(&mut self, chave: &str) {
        let Some(i) = self.idx(chave) else { return };
        let s = self.sessoes.remove(i);
        // O shell da sessão sai junto com ela, aberta ou não (o ``^g`` fecha as outras sessões
        // do worktree removido, e um ``npm run dev`` escondido ficaria rodando na pasta apagada).
        self.terminais.remove(&s.chave);
        if s.chave != self.ativa {
            self.estados.remove(&s.chave);
            if let Some(c) = s.conexao {
                tokio::spawn(async move { c.encerrar().await });
            }
            return;
        }
        self.estados.remove(&s.chave);
        if let Some(c) = s.conexao {
            tokio::spawn(async move { c.encerrar().await });
        }
        // Os pedidos em aberto viram "não" no agente quando os cartões somem.
        drop(s.conversa);
        self.ativa.clear();
        self.editor = Editor::default();
        let mut restantes: Vec<(i64, String)> = self.sessoes.iter().map(|s| (s.atividade_ms, s.chave.clone())).collect();
        restantes.sort_by_key(|r| std::cmp::Reverse(r.0));
        match restantes.first() {
            Some((_, chave)) => {
                let chave = chave.clone();
                self.abrir(&chave);
            }
            None => {
                // Fechou a última: a que abre no lugar fica no projeto da que fechou.
                let pasta = self.projeto_da_pasta(&s.cwd).filter(|p| std::path::Path::new(p).is_dir());
                self.nova_sessao(None, pasta, false, true);
            }
        }
    }

    pub fn interromper(&mut self) {
        let Some(s) = self.ativa() else { return };
        if s.inicio_turno.is_none() {
            return;
        }
        let Some(c) = s.conexao.clone() else { return };
        self.notificar("interrompendo…", Sev::Info);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if let Err(e) = c.interromper().await {
                let _ = tx.send(Msg::Notificar(format!("não consegui interromper: {e}"), Sev::Erro));
            }
        });
    }

    pub fn focar_fundo(&mut self) {
        if self.ativa().map(|s| s.fundo.is_empty()).unwrap_or(true) {
            self.notificar("Nada rodando em segundo plano nesta sessão.", Sev::Info);
            return;
        }
        self.pastas.aberto = false;
        self.foco = Foco::Fundo;
        self.sujo = true;
    }

    pub fn parar_tarefa(&mut self, indice: usize) {
        let chave = self.ativa.clone();
        let Some(i) = self.idx(&chave) else { return };
        let Some(t) = self.sessoes[i].fundo.get_mut(indice) else { return };
        if t.parando {
            return;
        }
        t.parando = true;
        let (id, desc) = (t.id.clone(), t.descricao.clone());
        self.notificar(format!("parando: {desc}"), Sev::Info);
        let Some(c) = self.sessoes[i].conexao.clone() else { return };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if let Err(erro) = c.parar_tarefa(&id).await {
                let _ = tx.send(Msg::TarefaNaoParou { chave, id, erro });
            }
        });
    }

    /// F2: abre o seletor de modelo e esforço acima do prompt.
    pub fn abrir_seletor(&mut self) {
        let Some(s) = self.ativa() else { return };
        if s.so_leitura {
            self.notificar("Sessão só de leitura: F6 assume a sessão para trocar o modelo.", Sev::Aviso);
            return;
        }
        let (modelo, esforco) = (s.modelo.clone(), s.esforco.clone());
        self.menu.fechar();
        self.pastas.aberto = false;
        let atual = achar_modelo(&self.modelos, modelo.as_deref()).and_then(|m| self.modelos.iter().position(|x| x == m));
        self.seletor = Seletor {
            aberto: true,
            modelos: self.modelos.clone(),
            atual,
            esforco,
            destaque: atual.unwrap_or(0),
            titulo: "nesta sessão; enter também guarda para as sessões novas".into(),
        };
        self.foco = Foco::Seletor;
        self.sujo = true;
    }

    pub fn fechar_seletor(&mut self) {
        self.seletor.aberto = false;
        if self.foco == Foco::Seletor {
            self.foco = Foco::Prompt;
        }
        self.sujo = true;
    }

    pub fn confirmar_seletor(&mut self, guardar: bool) {
        let Some(modelo) = self.seletor.escolhido().cloned() else { return };
        let esforco = self.seletor.esforco_de(&modelo);
        self.fechar_seletor();
        let chave = self.ativa.clone();
        self.aplicar_modelo(&chave, Some(&modelo.valor), esforco.clone());
        if guardar {
            self.modelo_inicial = if modelo.valor == "default" { None } else { Some(modelo.valor.clone()) };
            self.esforco_inicial = esforco.clone();
            let (m, e) = (self.modelo_inicial.clone(), self.esforco_inicial.clone());
            if let Err(e) = self.gravar_preferencias(|p| (p.modelo, p.esforco) = (m, e)) {
                self.notificar(format!("não consegui guardar a escolha para as sessões novas: {e}"), Sev::Erro);
                return;
            }
        }
        let esf = esforco.as_deref().and_then(nome_esforco).map(|n| format!(" · esforço {n}")).unwrap_or_default();
        // Num projeto com environment, as sessões novas dele seguem o environment no que ele diz
        // (``modelo_da_pasta``).
        let config = self.ativa().and_then(|s| self.config_da_pasta(&s.cwd));
        let do_environment = match config.map(|c| self.do_environment(c)).map(|(m, e)| (m.is_some(), e.is_some())) {
            Some((true, true)) => " o modelo e o esforço",
            Some((true, false)) => " o modelo",
            Some((false, true)) => " o esforço",
            _ => "",
        };
        let onde = match (guardar, do_environment) {
            (true, "") => "nesta sessão e nas novas".to_string(),
            (true, campos) => format!("nesta sessão e nas novas; as novas deste projeto seguem{campos} do environment"),
            (false, _) => "só nesta sessão".to_string(),
        };
        self.notificar(format!("{}{esf}, {onde}", modelo.nome), Sev::Info);
    }

    /// Troca o modelo e o esforço da sessão aberta, sem fechar a sessão. É a escolha da pessoa, e
    /// o environment não a troca mais.
    fn aplicar_modelo(&mut self, chave: &str, valor: Option<&str>, esforco: Option<String>) {
        let Some(i) = self.idx(chave) else { return };
        let s = &mut self.sessoes[i];
        s.modelo_escolhido = true;
        s.environment_pendente = false;
        let modelo = valor.filter(|v| *v != "default").map(str::to_string);
        let mudou_modelo = modelo != s.modelo;
        let mudou_esforco = esforco.is_some() && esforco != s.esforco;
        if mudou_modelo {
            s.modelo_exibido = modelo.clone().unwrap_or_else(|| "padrão".into());
        }
        // Mostra já; a sessão guarda a escolha e a aplica quando a conexão terminar de abrir.
        s.modelo = modelo.clone();
        if mudou_esforco {
            s.esforco = esforco.clone();
        }
        if mudou_modelo || mudou_esforco {
            self.configurar(chave, Acao::Modelo { modelo, esforco, mudou_modelo, mudou_esforco });
        }
        self.sujo = true;
    }

    /// ``/model`` e ``/effort`` ficam aqui: sem argumento abrem o seletor; com, trocam nesta sessão.
    fn comando_de_modelo(&mut self, texto: &str) -> bool {
        let partes: Vec<&str> = texto.split_whitespace().collect();
        if !matches!(partes.first(), Some(&"/model") | Some(&"/effort")) || partes.len() > 2 {
            return false;
        }
        let Some(s) = self.ativa() else { return false };
        if partes.len() == 1 || s.so_leitura {
            self.abrir_seletor();
            return true;
        }
        let arg = partes[1];
        let chave = self.ativa.clone();
        if partes[0] == "/effort" {
            if !ESFORCOS.contains(&arg) {
                self.notificar(format!("esforço: use {}", ESFORCOS.join(", ")), Sev::Aviso);
                return true;
            }
            let modelo_atual = s.modelo.clone();
            if let Some(m) = achar_modelo(&self.modelos, modelo_atual.as_deref()) {
                if m.esforcos.is_empty() {
                    let nome = m.nome.clone();
                    self.notificar(format!("{nome} não tem níveis de esforço"), Sev::Aviso);
                    return true;
                }
            }
            self.aplicar_modelo(&chave, modelo_atual.as_deref(), Some(arg.to_string()));
            self.notificar(format!("esforço {}, só nesta sessão", nome_esforco(arg).unwrap_or(arg)), Sev::Info);
            return true;
        }
        self.aplicar_modelo(&chave, Some(arg), None);
        let nome = self.nome_modelo(Some(arg));
        self.notificar(format!("{nome}, só nesta sessão"), Sev::Info);
        true
    }

    pub fn trocar_modo(&mut self) {
        let chave = self.ativa.clone();
        let Some(i) = self.idx(&chave) else { return };
        let atual = self.sessoes[i].modo.clone();
        let modo = match MODOS.iter().position(|m| *m == atual) {
            Some(p) => MODOS[(p + 1) % MODOS.len()],
            None => MODOS[0],
        };
        self.sessoes[i].modo = modo.to_string();
        self.configurar(&chave, Acao::Modo(modo.to_string()));
        self.sujo = true;
    }

    /// Guarda as sessões abertas e fecha todas as conexões (sem deixar processos do Claude Code
    /// para trás).
    pub async fn encerrar_tudo(&mut self) {
        // Saindo da tela de contas, não há sessão, e as abertas da conta ficam como estão.
        if self.contas.is_some() {
            return;
        }
        // O ``tique`` pode não ter rodado entre a última mudança (um ``F8``) e o ``^q``.
        self.guardar_abertas(self.abertas_falhou);
        self.terminais.clear();
        let conexoes: Vec<Arc<Conexao>> = self.sessoes.iter_mut().filter_map(|s| s.conexao.take()).collect();
        // Os que as sessões paradas soltaram e ainda estão saindo também: sem a espera, o fim do
        // runtime os mataria no meio.
        let saidas: Vec<_> = self.saindo.drain().map(|(_, tarefa)| tarefa).collect();
        futures::future::join_all(conexoes.iter().map(|c| c.encerrar())).await;
        futures::future::join_all(saidas).await;
    }
}

#[cfg(test)]
mod testes;

/// O texto colado num campo de uma linha só (a pesquisa da lista): as quebras e os espaços em
/// volta viram um espaço.
pub(crate) fn uma_linha(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}
