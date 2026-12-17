//! Testes do app com um Claude Code de mentira: um script em shell que fala o mesmo
//! protocolo (stream-json e o canal de controle), segue um roteiro e anota o que recebeu.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::conversa::{Item, RespostaAparte};
use super::desenho::{Fileira, fileiras};
use super::*;

const CLI_FALSO: &str = r#"#!/bin/sh
# Claude Code de mentira para os testes do rtc.
log="$FALSO_LOG"
printf 'ARGS %s\n' "$*" >> "$log"
printf 'CWD %s\n' "$PWD" >> "$log"
printf 'CONFIG %s\n' "${CLAUDE_CONFIG_DIR-sem}" >> "$log"
# O login das contas (a tela de contas): a global tem, as outras só depois do ``auth login``,
# que deixa uma marca na pasta da conta.
case "$1 $2" in
  "auth status")
    if [ -z "${CLAUDE_CONFIG_DIR+x}" ] || [ -e "$CLAUDE_CONFIG_DIR/logado" ]; then
      printf '{"loggedIn":true,"email":"eu@exemplo.com","subscriptionType":"max"}\n'
    else
      printf '{"loggedIn":false}\n'
    fi
    exit 0 ;;
  "auth login")
    : > "$CLAUDE_CONFIG_DIR/logado"
    exit 0 ;;
esac
modo=$(printf '%s' "$*" | sed -n 's/.*--permission-mode \([^ ]*\).*/\1/p')
sid=11111111-2222-3333-4444-555555555555
responder() { printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":%s}}\n' "$1" "$2"; }
while IFS= read -r linha; do
  printf '%s\n' "$linha" >> "$log"
  case "$linha" in
    *'"type":"control_request"'*)
      id=$(printf '%s' "$linha" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
      case "$linha" in
        *'"subtype":"initialize"'*)
          if [ "$FALSO_CONTA" = "chave" ]; then
            conta='{"apiProvider":"firstParty","subscriptionType":"max","apiKeySource":"ANTHROPIC_API_KEY"}'
          else
            conta='{"apiProvider":"firstParty","subscriptionType":"max"}'
          fi
          responder "$id" "{\"account\":$conta,\"commands\":[{\"name\":\"compact\",\"description\":\"Free up context\",\"argumentHint\":\"<instrucoes>\"},{\"name\":\"context\",\"description\":\"Show context\"}],\"capabilities\":[\"get_usage_detached_v1\"],\"models\":[{\"value\":\"default\",\"displayName\":\"Default\",\"supportsEffort\":true},{\"value\":\"sonnet\",\"displayName\":\"Sonnet 5.5\",\"supportedEffortLevels\":[\"low\",\"medium\",\"high\"]},{\"value\":\"haiku\",\"displayName\":\"Haiku\"}]}" ;;
        *'"subtype":"set_permission_mode"'*)
          modo=$(printf '%s' "$linha" | sed -n 's/.*"mode":"\([^"]*\)".*/\1/p')
          responder "$id" '{}' ;;
        *'"subtype":"get_context_usage"'*)
          responder "$id" '{"totalTokens":5000,"maxTokens":200000,"percentage":2.5,"isAutoCompactEnabled":true}' ;;
        *'"subtype":"side_question"'*)
          # Responde quantos apartes vieram antes, no ``history`` (cada um tem a sua ``response``).
          # O DEMORA não responde: fica em andamento até o app cancelar.
          anteriores=$(printf '%s' "$linha" | grep -o '"response":' | wc -l | tr -d ' ')
          case "$linha" in
            *DEMORA*) ;;
            *SINTETICA*) responder "$id" '{"response":"API Error: sobrecarga","synthetic":true}' ;;
            *) responder "$id" "{\"response\":\"aparte com $anteriores antes\",\"synthetic\":false}" ;;
          esac ;;
        *'"subtype":"get_usage"'*)
          responder "$id" '{"subscription_type":"max","rate_limits_available":true,"rate_limits":{"five_hour":null,"seven_day":{"utilization":51,"resets_at":"2099-01-02T03:00:00+00:00"}}}' ;;
        *)
          responder "$id" '{}' ;;
      esac ;;
    *'"type":"control_response"'*) ;;
    *'"type":"user"'*)
      case "$linha" in *SEM_AUTO*) modo=default;; esac
      # O ``/clear`` do Claude Code abre outra sessão.
      case "$linha" in *NOVA_SESSAO*) sid=99999999-2222-3333-4444-555555555555;; esac
      printf '{"type":"system","subtype":"init","session_id":"%s","model":"claude-falso","permissionMode":"%s","mcp_servers":[{"name":"claude.ai jira","status":"connected"}],"tools":[]}\n' "$sid" "$modo"
      case "$linha" in
        *PERMISSAO*)
          printf '{"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"},"permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"ls:*"}],"behavior":"allow","destination":"localSettings"}]}}\n'
          IFS= read -r resposta; printf '%s\n' "$resposta" >> "$log"
          case "$resposta" in *'"behavior":"allow"'*) r=sim;; *) r=nao;; esac
          texto="permitido=$r" ;;
        *PERGUNTA*)
          printf '{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Qual cor?","header":"Cor","options":[{"label":"Azul"},{"label":"Verde"}]}]}}}\n'
          IFS= read -r resposta; printf '%s\n' "$resposta" >> "$log"
          case "$resposta" in *'"Verde"'*) texto="escolheu verde";; *'"deny"'*) texto="sem resposta";; *) texto="outra";; esac ;;
        *SEMANA*)
          printf '{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"seven_day","resetsAt":4071006000}}\n'
          texto="semana" ;;
        *LIMITE*)
          printf '{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour","utilization":0.9,"isUsingOverage":true}}\n'
          texto="limite" ;;
        *LINK_SESSAO*)
          texto="veja [LAUDIA-1](sessao:aaaaaaaa) e o id bbbbbbbb" ;;
        *BLOCO_CODIGO*)
          texto='rode:\n\n```sh\necho oi\nls\n```' ;;
        *IMAGEM_READ*)
          printf '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"r1","name":"Read","input":{"file_path":"a.png"}}]}}\n'
          printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"r1","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgoAAAANSUhEUgAAACgAAAAUCAYAAAD/Rn+7AAAAKElEQVR42u3OsQ0AAAjAoP7/tL5hDAM7Tc1lCQoKCgoKCgoKCgp+Di6Jezob090aUAAAAABJRU5ErkJggg=="}}]}]}}\n'
          texto="li a imagem" ;;
        *ENTRA_PLANO*)
          printf '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"e1","name":"EnterPlanMode","input":{}}]}}\n'
          printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"e1","content":"ok"}]}}\n'
          texto="no plano" ;;
        *PLANO*)
          printf '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"x1","name":"ExitPlanMode","input":{"plan":"p"}}]}}\n'
          printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"x1","content":"ok"}]}}\n'
          texto="plano aprovado" ;;
        *ENTRA_WORKTREE*)
          printf '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"EnterWorktree","input":{"name":"x"}}]}}\n'
          printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}\n'
          texto="no worktree" ;;
        *AGENDA*)
          printf '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"w1","name":"ScheduleWakeup","input":{"delaySeconds":3600}}]}}\n'
          printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"w1","content":"ok"}]}}\n'
          texto="agendado" ;;
        *)
          printf '{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}\n'
          printf '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"res"}}}\n'
          texto="resposta" ;;
      esac
      printf '{"type":"assistant","message":{"content":[{"type":"text","text":"%s"}],"usage":{"output_tokens":7}}}\n' "$texto"
      printf '{"type":"result","session_id":"%s","is_error":false,"total_cost_usd":0.01,"usage":{"input_tokens":3,"output_tokens":7}}\n' "$sid"
      # Como o Claude Code com ``--prompt-suggestions``: a sugestão vem depois do ``result``.
      case "$linha" in
        *SUGESTAO*) printf '{"type":"prompt_suggestion","suggestion":"roda os testes","uuid":"u1","session_id":"%s"}\n' "$sid" ;;
      esac ;;
  esac
done
printf 'FIM\n' >> "$log"
"#;

struct Banco {
    app: App,
    rx: UnboundedReceiver<Msg>,
    rx_agente: UnboundedReceiver<MsgAgente>,
    dir: tempfile::TempDir,
    avisos: Arc<Mutex<Vec<(String, String)>>>,
    /// O que roda no clique de cada notificação clicável, na ordem em que saíram.
    cliques: Arc<Mutex<Vec<avisos::AoClicar>>>,
    /// Os sons que o app tocou.
    sons: Arc<Mutex<Vec<String>>>,
    /// O que o app pôs na área de transferência.
    copiados: Arc<Mutex<Vec<String>>>,
    /// Os arquivos que o app abriu no programa do sistema.
    abertos: Arc<Mutex<Vec<PathBuf>>>,
}

fn escrever_executavel(caminho: &Path, conteudo: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(caminho, conteudo).unwrap();
    std::fs::set_permissions(caminho, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn tecla(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

impl Banco {
    /// ``conta``: "assinatura" ou "chave" (o initialize informa uma chave de API).
    fn novo(conta: &str) -> Banco {
        let dir = tempfile::tempdir().unwrap();
        let raiz = dir.path().to_path_buf();
        let cli = raiz.join("claude-falso.sh");
        // Cada teste tem o seu script: o roteiro lê as variáveis do próprio arquivo.
        let script = CLI_FALSO.replacen(
            "log=\"$FALSO_LOG\"",
            &format!("log=\"{}\"\nFALSO_CONTA=\"{conta}\"", raiz.join("log.txt").display()),
            1,
        );
        escrever_executavel(&cli, &script);
        let pasta = raiz.join("projeto");
        std::fs::create_dir_all(&pasta).unwrap();
        std::fs::create_dir_all(raiz.join("projetos")).unwrap();
        std::fs::create_dir_all(raiz.join("registro")).unwrap();
        let copiados: Arc<Mutex<Vec<String>>> = Arc::default();
        let abertos: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let avisos: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let a = avisos.clone();
        let cliques: Arc<Mutex<Vec<avisos::AoClicar>>> = Arc::default();
        let c = cliques.clone();
        let sons: Arc<Mutex<Vec<String>>> = Arc::default();
        let tocados = sons.clone();
        let cfg = Config {
            cwd: pasta.to_string_lossy().into_owned(),
            pasta_dada: true,
            conta: rats_claude::contas::GLOBAL.into(),
            config_claude: None,
            base_contas: rats_claude::contas::Base {
                casa: raiz.join("casa"),
                config: raiz.join("casa/.config/rats/claude"),
                estado: raiz.join("casa/.local/state/rats/claude"),
                cache: Some(raiz.join("cache")),
            },
            // Os testes da tela de contas a ligam; os outros já começam na conta.
            escolher_conta: false,
            fosforo: "ambar".into(),
            modelo: None,
            avisos: true,
            som: true,
            executavel: cli.to_string_lossy().into_owned(),
            sugestoes: true,
            preferencias: raiz.join("preferencias.json"),
            historico_leitura: vec![raiz.join("historico.jsonl")],
            historico_gravacao: raiz.join("historico.jsonl"),
            pasta_projetos: raiz.join("projetos"),
            pasta_registro: raiz.join("registro"),
            // Os testes rodam dentro do /tmp: nenhuma pasta conta como temporária.
            pastas_temporarias: vec![],
            arquivo_environments: Some(raiz.join("ccd-session-presets.json")),
            arquivo_environments_rtc: raiz.join("environments.json"),
            notificar: Arc::new(move |t, corpo, ao_clicar| {
                a.lock().unwrap().push((t.to_string(), corpo.to_string()));
                c.lock().unwrap().extend(ao_clicar);
            }),
            notificacao_abre_sessao: true,
            tocar: Arc::new(move |nome| tocados.lock().unwrap().push(nome.to_string())),
            area_de_transferencia: Arc::new(|| (None, Some("colado\nem duas linhas".into()))),
            texto_da_area_de_transferencia: Arc::new(|| Ok(Some("colado\nem duas linhas".into()))),
            copiar: {
                let c = copiados.clone();
                Arc::new(move |t: &str| {
                    c.lock().unwrap().push(t.to_string());
                    Ok(())
                })
            },
            atualizar_a_cada: Duration::from_secs(3600),
            ler_a_cada: Duration::from_secs(3600),
            hibernar_apos: HIBERNAR_APOS,
            worktree: true,
            shell: Some("/bin/sh".into()),
            gh: None,
            mmdc: None,
            pasta_cache: Some(raiz.join("cache")),
            abrir: {
                let a = abertos.clone();
                Arc::new(move |c: &Path| {
                    a.lock().unwrap().push(c.to_path_buf());
                    Ok(())
                })
            },
        };
        let (tx, rx) = unbounded_channel();
        let (tx_agente, rx_agente) = unbounded_channel();
        let app = App::new(cfg, tx, tx_agente);
        Banco { app, rx, rx_agente, dir, avisos, cliques, sons, copiados, abertos }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log.txt")).unwrap_or_default()
    }

    fn raiz(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    /// Processa o que chega até ``cond`` valer (ou falha depois de 15 s).
    async fn ate(&mut self, cond: impl Fn(&App) -> bool) {
        let prazo = tokio::time::Instant::now() + Duration::from_secs(15);
        while !cond(&self.app) {
            tokio::select! {
                Some(m) = self.rx.recv() => self.app.receber(m),
                Some(m) = self.rx_agente.recv() => self.app.receber_agente(m),
                _ = tokio::time::sleep_until(prazo) => {
                    let avisos = self.app.ativa().map(|_| self.avisos_no_chat()).unwrap_or_default();
                    panic!("a condição não chegou a valer; avisos no chat: {avisos:?}")
                }
            }
            self.app.tique();
        }
    }

    fn digitar(&mut self, texto: &str) {
        for c in texto.chars() {
            self.app.tecla(tecla(KeyCode::Char(c)));
        }
    }

    fn enviar(&mut self, texto: &str) {
        self.digitar(texto);
        self.app.tecla(tecla(KeyCode::Enter));
    }

    fn sessao(&self) -> &SessaoViva {
        self.app.ativa().unwrap()
    }

    fn textos_claude(&self) -> Vec<String> {
        self.sessao()
            .conversa
            .itens
            .iter()
            .filter_map(|i| if let Item::Claude { texto, ao_vivo: false, pensamento: false } = &i.item { Some(texto.clone()) } else { None })
            .collect()
    }

    fn avisos_no_chat(&self) -> Vec<String> {
        self.sessao().conversa.itens.iter().filter_map(|i| if let Item::Aviso(t) = &i.item { Some(t.clone()) } else { None }).collect()
    }
}

fn conectada(app: &App) -> bool {
    app.ativa().map(|s| s.conexao.is_some()).unwrap_or(false)
}

fn turnos(n: u64) -> impl Fn(&App) -> bool {
    move |app: &App| app.ativa().map(|s| s.uso.turnos >= n).unwrap_or(false)
}

#[tokio::test]
async fn turno_completo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    assert!(b.sessao().veredito.liberado);
    assert_eq!(b.app.comandos.len(), 3); // os dois da sessão e o ``/btw`` do app
    assert_eq!(b.app.modelos.len(), 3);
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let s = b.sessao();
    assert!(s.conversa.itens.iter().any(|i| matches!(&i.item, Item::Voce { texto, .. } if texto == "oi")));
    assert_eq!(b.textos_claude(), vec!["resposta"]);
    assert_eq!(s.session_id.as_deref(), Some("11111111-2222-3333-4444-555555555555"));
    assert_eq!(s.estado().as_deref(), Some("terminou"));
    assert_eq!(s.modelo_exibido, "claude-falso");
    assert_eq!(s.mcp.as_ref().unwrap()[0].0, "claude.ai jira");
    assert_eq!(s.uso.saida, 7);
    b.ate(|a| a.ativa().unwrap().uso.contexto_max == 200_000).await;
    let log = b.log();
    assert!(log.contains("--permission-prompt-tool stdio"));
    assert!(log.contains("--permission-mode auto"));
    assert!(log.contains(r#""content":"oi""#));
    // A mensagem entrou no histórico do prompt (arquivo próprio, formato do Claude Code).
    let hist = std::fs::read_to_string(b.raiz().join("historico.jsonl")).unwrap();
    assert!(hist.contains(r#""display":"oi""#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn permissao_e_um_seletor_no_chat() {
    let mut b = Banco::novo("assinatura");
    b.app.app_focado = false; // ninguém olhando: sai a notificação
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    assert!(matches!(b.app.foco, Foco::Cartao(_)));
    assert!(b.app.sino);
    let avisos = b.avisos.lock().unwrap().clone();
    assert_eq!(avisos.len(), 1);
    assert!(avisos[0].1.starts_with("pede permissão: BASH ls"), "{avisos:?}");
    assert_eq!(*b.sons.lock().unwrap(), [avisos::SOM_ESPERANDO]);
    // "A": sim, e guarda a regra sugerida.
    b.app.tecla(tecla(KeyCode::Char('a')));
    b.ate(turnos(1)).await;
    assert_eq!(b.textos_claude(), vec!["permitido=sim"]);
    assert!(b.log().contains(r#""updatedPermissions":[{"#));
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn negar_permissao_interrompe() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(turnos(1)).await;
    assert_eq!(b.textos_claude(), vec!["permitido=nao"]);
    assert!(b.log().contains(r#""interrupt":true"#));
}

#[tokio::test]
async fn trava_de_cobranca_no_chat() {
    let mut b = Banco::novo("chave");
    b.app.iniciar();
    b.ate(conectada).await;
    let s = b.sessao();
    assert!(!s.liberado());
    assert!(s.veredito.detalhe.contains("ANTHROPIC_API_KEY"));
    assert!(matches!(b.app.foco, Foco::Cartao(_)));
    // Nada vai ao modelo enquanto a trava estiver fechada.
    b.app.foco = Foco::Prompt;
    b.enviar("oi");
    assert!(b.avisos_no_chat().iter().any(|t| t == "não enviado: a trava de cobrança está fechada"));
    assert_eq!(b.app.editor.texto, "oi"); // o texto volta para o prompt
    assert!(!b.log().contains(r#""type":"user""#));
    // Errar a palavra não abre.
    assert!(matches!(b.app.foco, Foco::Cartao(_)));
    b.enviar("sim");
    assert!(!b.sessao().liberado());
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("AUTORIZO")));
    b.enviar("autorizo");
    assert!(b.sessao().liberado());
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.tecla(tecla(KeyCode::Enter)); // o "oi" que tinha voltado
    b.ate(turnos(1)).await;
    assert_eq!(b.textos_claude(), vec!["resposta"]);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn aba_lateral_mostra_o_uso_da_semana() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    // O ``get_usage`` sai sozinho, ao conectar, e dá a porcentagem da semana.
    b.ate(|a| a.medida_limite("seven_day").is_some()).await;
    let semana = b.app.medida_limite("seven_day").unwrap();
    assert_eq!((semana.utilizacao, semana.renova_em), (0.51, Some(4071006000)));
    // Nenhuma janela de 5h aberta: sem número.
    assert_eq!(b.app.medida_limite("five_hour"), None);
    assert!(b.app.sem_janela_aberta("five_hour"));
    assert!(b.log().contains(r#""subtype":"get_usage""#));
    // O ``rate_limit_event`` sem porcentagem, longe do limite, não apaga o número da semana.
    b.enviar("SEMANA");
    b.ate(turnos(1)).await;
    assert_eq!(b.app.limites["seven_day"].status, "allowed");
    assert_eq!(b.app.medida_limite("seven_day").map(|m| m.utilizacao), Some(0.51));
    // O turno terminou antes dos 30 s: o pedido fica para quando o intervalo acabar.
    assert!(b.app.uso_plano_adiado);
    // A resposta de um pedido mais velho, chegando depois, não passa por cima da mais nova.
    let chave = b.sessao().chave.clone();
    let velha = serde_json::json!({"rate_limits": {"seven_day": {"utilization": 99, "resets_at": "2099-01-02T03:00:00Z"}}});
    b.app.receber(Msg::UsoPlano { chave: chave.clone(), geracao: b.sessao().geracao, seq: 0, pedido_ms: semana.em_ms - 1, valor: Some(velha) });
    assert_eq!(b.app.medida_limite("seven_day").map(|m| m.utilizacao), Some(0.51));
    // O último pedido que falhou volta para a fila, mas só até a terceira falha seguida.
    for falha in 1..=3 {
        b.app.uso_plano_adiado = false;
        b.app.receber(Msg::UsoPlano { chave: chave.clone(), geracao: b.sessao().geracao, seq: b.app.uso_plano_seq, pedido_ms: 0, valor: None });
        assert_eq!(b.app.uso_plano_adiado, falha < 3, "falha {falha}");
    }
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(200, 50)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("51%"), "a aba lateral não mostrou os 51% da semana");
    assert!(tela.contains("nenhuma janela aberta"), "a aba lateral não disse que não há janela de 5h");
    // Leitura que falhou no claude.ai (limites ``null``) conta como falha, e não desliga a sessão.
    let falhou = serde_json::json!({"rate_limits_available": true, "rate_limits": null});
    b.app.uso_plano_falhas = 0;
    b.app.receber(Msg::UsoPlano { chave: chave.clone(), geracao: b.sessao().geracao, seq: b.app.uso_plano_seq, pedido_ms: 0, valor: Some(falhou) });
    assert!(b.sessao().uso_plano);
    assert_eq!(b.app.uso_plano_falhas, 1);
    // A resposta de uma conexão antiga da sessão não mexe na conexão de agora.
    let sem_plano = serde_json::json!({"rate_limits_available": false, "rate_limits": null});
    b.app.receber(Msg::UsoPlano { chave: chave.clone(), geracao: b.sessao().geracao + 1, seq: 0, pedido_ms: 0, valor: Some(sem_plano) });
    assert!(b.sessao().uso_plano);
    // Uma sessão sem limites de plano não serve mais para pedir, e outra pede no lugar.
    let sem_plano = serde_json::json!({"rate_limits_available": false, "rate_limits": null});
    b.app.receber(Msg::UsoPlano { chave: chave.clone(), geracao: b.sessao().geracao, seq: b.app.uso_plano_seq, pedido_ms: 0, valor: Some(sem_plano) });
    assert!(!b.sessao().uso_plano);
    assert_eq!(b.app.medida_limite("seven_day").map(|m| m.utilizacao), Some(0.51));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sem_a_capacidade_o_app_nao_pede_o_uso_do_plano() {
    let mut b = Banco::novo("assinatura");
    // Um Claude Code que não lista ``get_usage_detached_v1``: o pedido seguraria o prompt.
    let cli = b.raiz().join("claude-falso.sh");
    let script = std::fs::read_to_string(&cli).unwrap();
    let sem = script.replacen(r#"\"capabilities\":[\"get_usage_detached_v1\"],"#, "", 1);
    assert_ne!(script, sem);
    escrever_executavel(&cli, &sem);
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("SEMANA");
    b.ate(turnos(1)).await;
    assert!(!b.log().contains(r#""subtype":"get_usage""#));
    assert_eq!(b.app.medida_limite("seven_day"), None);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn trava_dispara_no_meio_do_turno() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("LIMITE SUGESTAO");
    b.ate(turnos(1)).await;
    assert!(b.avisos_no_chat().iter().any(|t| t.starts_with("turno interrompido pela trava: o plano estourou")));
    assert!(!b.sessao().liberado());
    // A sugestão que vem depois do ``result`` não chega à sessão travada: o Enter a mandaria. O
    // leitor do agente a descarta; para conferir só ele, a sessão finge estar liberada aqui.
    let veredito = std::mem::replace(&mut b.app.ativa_mut().unwrap().veredito, Veredito::novo(true, "", ""));
    while let Ok(Some(m)) = tokio::time::timeout(Duration::from_millis(300), b.rx_agente.recv()).await {
        b.app.receber_agente(m);
    }
    assert!(b.sessao().sugestao.is_none());
    b.app.ativa_mut().unwrap().veredito = veredito;
    assert_eq!(b.app.sugestao_visivel(), None);
    b.ate(|_| true).await;
    // O interrupt chegou ao Claude Code.
    let prazo = std::time::Instant::now() + Duration::from_secs(3);
    while !b.log().contains(r#""subtype":"interrupt""#) && std::time::Instant::now() < prazo {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(b.log().contains(r#""subtype":"interrupt""#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn pergunta_do_claude_e_um_seletor_no_chat() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERGUNTA");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    b.app.tecla(tecla(KeyCode::Char('2')));
    b.ate(turnos(1)).await;
    assert_eq!(b.textos_claude(), vec!["escolheu verde"]);
    assert!(b.log().contains(r#""answers":{"Qual cor?":"Verde"}"#));

    // Esc: não responde, e o Claude segue sem a resposta.
    b.enviar("PERGUNTA");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    b.app.tecla(tecla(KeyCode::Esc));
    b.ate(turnos(2)).await;
    assert_eq!(b.textos_claude().last().unwrap(), "sem resposta");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn pergunta_com_resposta_escrita() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERGUNTA");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Enter)); // "Outra resposta"
    b.enviar("Roxo");
    b.ate(turnos(1)).await;
    assert!(b.log().contains(r#""answers":{"Qual cor?":"Roxo"}"#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn barra_model_e_effort_trocam_na_sessao() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("/model sonnet");
    assert_eq!(b.sessao().modelo.as_deref(), Some("sonnet"));
    b.enviar("/effort low");
    assert_eq!(b.sessao().esforco.as_deref(), Some("low"));
    b.enviar("/effort turbo");
    assert!(b.app.toasts.iter().any(|t| t.texto.starts_with("esforço: use low")));
    let prazo = std::time::Instant::now() + Duration::from_secs(3);
    while !b.log().contains("apply_flag_settings") && std::time::Instant::now() < prazo {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let log = b.log();
    assert!(log.contains(r#""subtype":"set_model","model":"sonnet""#) || log.contains(r#""model":"sonnet","subtype":"set_model""#));
    assert!(log.contains(r#""effortLevel":"low""#));
    // Nada disso foi para o modelo como mensagem.
    assert!(!log.contains(r#""type":"user""#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn f2_guarda_modelo_e_esforco_para_as_sessoes_novas() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.tecla(tecla(KeyCode::F(2)));
    assert_eq!(b.app.foco, Foco::Seletor);
    b.app.tecla(tecla(KeyCode::Down)); // Sonnet
    b.app.tecla(tecla(KeyCode::Left)); // de "alto" (partida) para "médio"
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.sessao().modelo.as_deref(), Some("sonnet"));
    assert_eq!(b.sessao().esforco.as_deref(), Some("medium"));
    let prefs = std::fs::read_to_string(b.raiz().join("preferencias.json")).unwrap();
    assert!(prefs.contains(r#""modelo":"sonnet""#) && prefs.contains(r#""esforco":"medium""#));
    // A sessão nova já abre com a escolha.
    b.app.nova_sessao(None, None, false, true);
    assert_eq!(b.sessao().modelo.as_deref(), Some("sonnet"));
    b.ate(conectada).await;
    assert!(b.log().contains("--model sonnet"));
    assert!(b.log().contains("--effort medium"));
    // "s": só nesta sessão (o arquivo não muda).
    b.app.tecla(tecla(KeyCode::F(2)));
    b.app.tecla(tecla(KeyCode::Down)); // Haiku: sem esforço
    b.app.tecla(tecla(KeyCode::Char('s')));
    assert_eq!(b.sessao().modelo.as_deref(), Some("haiku"));
    assert_eq!(std::fs::read_to_string(b.raiz().join("preferencias.json")).unwrap(), prefs);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn f3_passa_pelos_modos() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    assert_eq!(b.app.ativa().unwrap().modo, "auto");
    let modos: Vec<String> = (0..4)
        .map(|_| {
            b.app.tecla(tecla(KeyCode::F(3)));
            b.app.ativa().unwrap().modo.clone()
        })
        .collect();
    assert_eq!(modos, vec!["default", "acceptEdits", "plan", "auto"]);
    b.ate(conectada).await;
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn rodape_segue_o_modo_que_o_claude_code_aplicou() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    assert_eq!(b.sessao().modo, "auto");
    assert!(b.avisos_no_chat().is_empty(), "{:?}", b.avisos_no_chat());
    // O Claude Code não aceitou o auto e ficou no modo que pergunta.
    b.enviar("SEM_AUTO");
    b.ate(turnos(2)).await;
    assert_eq!(b.sessao().modo, "default");
    assert_eq!(b.avisos_no_chat(), vec!["o Claude Code está no modo de permissão pergunta, e não em auto"]);
    b.app.encerrar_tudo().await;
}

/// O Tab vai e volta entre o prompt vazio e a lista de sessões, com o destaque na sessão aberta.
/// Com texto no prompt, com o menu aberto e na busca do ``^r``, ele não sai do prompt.
#[tokio::test]
async fn tab_alterna_entre_o_prompt_e_a_lista() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.lista_destaque = "+".into();
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Sessoes);
    assert_eq!(Some(b.app.lista_destaque.clone()), b.app.chave_ativa_na_lista());
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Prompt);
    // O Tab segurado (a repetição, que a janela entrega) não fica indo e voltando.
    let repetido = KeyEvent::new_with_kind(KeyCode::Tab, KeyModifiers::NONE, KeyEventKind::Repeat);
    b.app.tecla(repetido);
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.tecla(tecla(KeyCode::Tab));
    b.app.tecla(repetido);
    assert_eq!(b.app.foco, Foco::Sessoes);
    b.app.tecla(tecla(KeyCode::Tab));
    // Na busca do ``^r``, mesmo sem nada achado, o Tab não sai do prompt.
    b.app.editor.limpar();
    b.app.apos_editar();
    b.app.tecla(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    b.digitar("nada assim no historico");
    assert!(!b.app.menu.aberto());
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.tecla(tecla(KeyCode::Esc));
    b.app.editor.limpar();
    b.app.apos_editar();
    b.digitar("/co");
    assert!(b.app.menu.aberto());
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Prompt);
    // Com texto no prompt, o Tab fica: quem o aperta no meio do texto segue digitando, e na
    // lista as letras são atalhos. Vale também num ``/`` ou num ``@`` que o menu não achou.
    for texto in ["fn main() {", "/nenhumcomandoassim", "olha @nenhum/arquivo/assim"] {
        b.app.editor.limpar();
        b.app.apos_editar();
        b.digitar(texto);
        assert!(!b.app.menu.aberto(), "{texto}");
        b.app.tecla(tecla(KeyCode::Tab));
        assert_eq!(b.app.foco, Foco::Prompt, "{texto}");
    }
    // Ctrl+Tab, que a janela entrega como Tab com ctrl, não sai do prompt.
    b.app.editor.limpar();
    b.app.apos_editar();
    b.app.tecla(KeyEvent::new(KeyCode::Tab, KeyModifiers::CONTROL));
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn menu_de_comandos_filtra_e_completa() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.digitar("/co");
    assert!(b.app.menu.aberto());
    assert_eq!(b.app.menu.itens.len(), 2);
    b.digitar("m");
    assert_eq!(b.app.menu.itens.len(), 1);
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.editor.texto, "/compact ");
    assert!(!b.app.menu.aberto());
    assert_eq!(b.app.dica, "/compact <instrucoes> · enter envia");
    // Enter num comando sem argumento envia direto.
    b.app.editor.limpar();
    b.app.apos_editar();
    b.digitar("/cont");
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.editor.vazio());
    b.ate(turnos(1)).await;
    assert!(b.log().contains(r#""content":"/context""#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn arroba_sugere_arquivos_da_pasta() {
    let mut b = Banco::novo("assinatura");
    let projeto = b.raiz().join("projeto");
    std::fs::create_dir_all(projeto.join("src")).unwrap();
    std::fs::write(projeto.join("src/main.rs"), "").unwrap();
    std::fs::write(projeto.join("leia.md"), "").unwrap();
    b.app.iniciar();
    b.digitar("olhe @sr");
    assert!(b.app.menu.aberto());
    assert_eq!(b.app.menu.modo, ModoMenu::Arquivos);
    b.app.tecla(tecla(KeyCode::Tab)); // entra na pasta
    assert_eq!(b.app.editor.texto, "olhe @src/");
    assert!(b.app.menu.aberto());
    b.app.tecla(tecla(KeyCode::Enter)); // escolhe o arquivo
    assert_eq!(b.app.editor.texto, "olhe @src/main.rs ");
    b.ate(conectada).await;
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn prompt_quebra_linha_e_historico() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.digitar("um\\");
    b.app.tecla(tecla(KeyCode::Enter)); // "\" + Enter quebra a linha
    b.digitar("dois");
    b.app.tecla(ctrl('j'));
    b.digitar("tres");
    assert_eq!(b.app.editor.texto, "um\ndois\ntres");
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(turnos(1)).await;
    assert!(b.log().contains(r#""content":"um\ndois\ntres""#));
    b.enviar("segunda");
    b.ate(turnos(2)).await;
    // ↑ traz a anterior; ↓ volta ao rascunho.
    b.digitar("rascunho");
    b.app.tecla(tecla(KeyCode::Up));
    assert_eq!(b.app.editor.texto, "segunda");
    b.app.tecla(tecla(KeyCode::Up));
    assert_eq!(b.app.editor.texto, "um\ndois\ntres");
    // O cursor fica no fim (última linha): um ↓ já vai para a seguinte.
    b.app.tecla(tecla(KeyCode::Down));
    assert_eq!(b.app.editor.texto, "segunda");
    b.app.tecla(tecla(KeyCode::Down));
    assert_eq!(b.app.editor.texto, "rascunho");
    // ctrl+r busca; esc volta o texto de antes.
    b.app.editor.limpar();
    b.app.apos_editar();
    b.app.tecla(ctrl('r'));
    b.digitar("dois");
    assert_eq!(b.app.menu.itens, vec![ItemMenu::Historico("um\ndois\ntres".into())]);
    b.app.tecla(tecla(KeyCode::Esc));
    assert_eq!(b.app.editor.texto, "");
    b.app.tecla(ctrl('r'));
    b.digitar("seg");
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.editor.texto, "segunda");
    b.app.encerrar_tudo().await;
}

/// O ``prompt_suggestion`` do fim do turno aparece apagado no prompt vazio, com a dica das
/// teclas: digitar o esconde, o Tab o põe no prompt sem mandar e o Enter com o prompt vazio o
/// manda. O turno que começa o apaga, e sem sugestão o Enter no prompt vazio não manda nada.
#[tokio::test]
async fn sugestao_do_claude_code_no_prompt_vazio() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    assert!(b.log().contains("--prompt-suggestions=true"));
    b.enviar("SUGESTAO");
    b.ate(|a| a.ativa().unwrap().sugestao.is_some()).await;
    assert_eq!(b.app.sugestao_visivel(), Some("roda os testes"));
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(200, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela = tela_texto(&t);
    assert!(tela.contains("›  roda os testes")); // a seta, o cursor e a sugestão
    assert!(tela.contains(DICA_SUGESTAO));
    // Com a sugestão à vista, o ``?`` é texto, e não abre a ajuda.
    b.digitar("?");
    assert_eq!(b.app.editor.texto, "?");
    assert!(!b.app.ajuda);
    b.app.tecla(tecla(KeyCode::Backspace));
    b.digitar("x");
    assert_eq!(b.app.sugestao_visivel(), None);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(!tela_texto(&t).contains("roda os testes"));
    b.app.tecla(tecla(KeyCode::Backspace));
    assert_eq!(b.app.sugestao_visivel(), Some("roda os testes"));
    // O Shift+Tab não a pega: no Claude Code, ele troca o modo de permissão.
    b.app.tecla(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    assert!(b.app.editor.vazio());
    // A seta para a direita a põe no prompt, como o Tab, sem mandar; com shift, não.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    b.app.tecla(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
    assert!(b.app.editor.vazio());
    b.app.tecla(tecla(KeyCode::Right));
    assert_eq!(b.app.editor.texto, "roda os testes");
    assert_eq!(b.app.editor.cursor, b.app.editor.texto.len());
    assert!(b.sessao().inicio_turno.is_none());
    b.app.editor.limpar();
    b.app.apos_editar();
    // Uma sugestão de duas linhas fica numa só, na tela e no que o Enter mandaria.
    let chave = b.app.ativa.clone();
    b.app.desenhar_evento(&chave, rats_claude::modelo::Evento::Sugestao("roda os testes\ne o build".into()));
    assert_eq!(b.app.sugestao_visivel(), Some("roda os testes e o build"));
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(tela_texto(&t).contains("roda os testes e o build"));
    // A que chegou depois do último desenho a pessoa ainda não viu: nem o Tab nem o Enter a pegam.
    // O Tab faz o que faria no prompt vazio: vai para a lista, e o seguinte volta.
    b.app.ativa_mut().unwrap().sugestao = Some("roda os testes".into());
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Sessoes);
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.editor.vazio());
    assert!(b.sessao().inicio_turno.is_none());
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.editor.texto, "roda os testes");
    assert!(b.sessao().inicio_turno.is_none());
    b.app.editor.limpar();
    b.app.apos_editar();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.sessao().sugestao.is_none());
    assert!(b.app.editor.vazio());
    b.ate(turnos(2)).await;
    assert!(b.log().contains(r#""content":"roda os testes""#));
    assert_eq!(b.app.sugestao_visivel(), None);
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.sessao().inicio_turno.is_none());
    // Uma sugestão que é um comando só vai para o prompt: o Enter não a roda.
    b.app.ativa_mut().unwrap().sugestao = Some("/model haiku".into());
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(tela_texto(&t).contains(DICA_SUGESTAO_PREENCHE));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.editor.texto, "/model haiku");
    assert!(b.sessao().modelo.is_none());
    b.app.editor.limpar();
    b.app.apos_editar();
    // A que saiu cortada na tela também: o Enter não manda o que não se leu inteiro, e a dica diz
    // que ele só a põe no prompt.
    let longa = "x".repeat(b.app.largura_prompt);
    b.app.ativa_mut().unwrap().sugestao = Some(longa.clone());
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert_eq!(b.app.sugestao_vista(), Some((longa.clone(), true)));
    assert!(tela_texto(&t).contains(DICA_SUGESTAO_PREENCHE));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.editor.texto, longa);
    assert!(b.sessao().inicio_turno.is_none());
    b.app.editor.limpar();
    b.app.apos_editar();
    b.app.ativa_mut().unwrap().sugestao = None;
    // As mensagens que saem no meio do turno tornam velha a sugestão do fim dele e a dos turnos
    // delas, até a última da fila ter a vez: chegando antes disso, ela não aparece.
    b.enviar("SUGESTAO");
    b.enviar("outra");
    b.enviar("mais");
    assert_eq!(b.sessao().na_fila, 2);
    let inicio = b.app.ativa_mut().unwrap().inicio_turno.take();
    b.app.desenhar_evento(&chave, rats_claude::modelo::Evento::Sugestao("velha".into()));
    assert!(b.sessao().sugestao.is_none());
    // O turno da primeira da fila começa e acaba; a segunda ainda espera.
    let iniciado = rats_claude::modelo::Evento::Iniciado {
        session_id: String::new(),
        modelo: String::new(),
        mcp: vec![],
        ferramentas: 0,
        origem_chave: None,
        modo: None,
    };
    b.app.desenhar_evento(&chave, iniciado);
    assert_eq!(b.sessao().na_fila, 1);
    b.app.ativa_mut().unwrap().inicio_turno = None;
    b.app.desenhar_evento(&chave, rats_claude::modelo::Evento::Sugestao("velha".into()));
    assert!(b.sessao().sugestao.is_none());
    b.app.ativa_mut().unwrap().inicio_turno = inicio;
    b.ate(turnos(5)).await;
    assert_eq!(b.sessao().na_fila, 0);
    b.app.encerrar_tudo().await;
}

/// O ``Read`` de um PNG mostra a imagem no cartão da ferramenta. Onde a tela desenha imagens
/// (``celula_px``, que o modo janela põe), ela reserva o retângulo e vai para o quadro; com a
/// ajuda aberta por cima, sai do quadro; o clique nela a abre no programa do sistema. No
/// terminal, fica só o resumo.
#[tokio::test]
async fn imagem_do_read_vai_para_o_quadro() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("IMAGEM_READ");
    b.ate(turnos(1)).await;
    assert_eq!(b.textos_claude(), vec!["li a imagem"]);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(b.app.quadro_imagens.lock().unwrap().imagens.is_empty());
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("imagem 40×20"));

    // Células de 10×20 px: a imagem de 40×20 ocupa 4 colunas e 1 linha.
    b.app.celula_px = Some((10, 20));
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let quadro = b.app.quadro_imagens.lock().unwrap().clone();
    assert_eq!(quadro.imagens.len(), 1, "{quadro:?}");
    let im = &quadro.imagens[0];
    assert_eq!((im.colunas, im.linhas, im.imagem.largura), (4, 1, 40));
    assert_eq!(im.visivel, (im.x as u16, im.y as u16, 4, 1));
    assert!(t.backend().buffer().cell((im.x as u16, im.y as u16)).is_some_and(imagem::celula_reservada));

    b.app.ajuda = true;
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(b.app.quadro_imagens.lock().unwrap().imagens.is_empty());
    b.app.ajuda = false;
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();

    let (x, y) = (im.x as u16 + 1, im.y as u16);
    b.app.mouse(crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    });
    let abertos = b.abertos.clone();
    let prazo = std::time::Instant::now() + Duration::from_secs(10);
    while abertos.lock().unwrap().is_empty() && std::time::Instant::now() < prazo {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let aberto = abertos.lock().unwrap().first().cloned().expect("a imagem não abriu");
    assert!(aberto.starts_with(b.raiz().join("cache").join("imagens")), "{aberto:?}");
    assert_eq!(image::image_dimensions(&aberto).unwrap(), (40, 20));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn ctrl_v_sem_imagem_cola_texto() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.app.tecla(ctrl('v'));
    b.ate(|a| a.editor.texto == "colado\nem duas linhas").await;
    b.ate(conectada).await;
    b.app.encerrar_tudo().await;
}

/// Um transcript em disco, como o Claude Code grava.
fn gravar_transcript(pasta_projetos: &Path, cwd: &str, id: &str) {
    let dir = pasta_projetos.join(rats_claude::sessoes::sanitizar_caminho(cwd));
    std::fs::create_dir_all(&dir).unwrap();
    let linhas = [
        format!(r#"{{"type":"user","uuid":"u1","parentUuid":null,"sessionId":"{id}","cwd":"{cwd}","timestamp":"2026-12-01T10:00:00Z","message":{{"role":"user","content":"pergunta antiga"}}}}"#),
        format!(r#"{{"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":"{id}","message":{{"id":"m1","role":"assistant","content":[{{"type":"text","text":"resposta antiga"}}]}}}}"#),
    ];
    std::fs::write(dir.join(format!("{id}.jsonl")), linhas.join("\n") + "\n").unwrap();
}

#[tokio::test]
async fn sessao_do_disco_abre_sem_processo_e_conecta_na_primeira_mensagem() {
    let mut b = Banco::novo("assinatura");
    let id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.em_disco.iter().any(|i| i.session_id == id)).await;
    b.app.atualizar_entradas();
    assert_eq!(b.app.entradas[0].titulo, "pergunta antiga");
    b.app.escolher_fileira(id);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    let s = b.sessao();
    assert!(s.adiada && s.conexao.is_none() && !s.conectando);
    assert_eq!(b.textos_claude(), vec!["resposta antiga"]);
    // A primeira mensagem abre o processo retomando a sessão.
    b.enviar("continua");
    b.ate(turnos(1)).await;
    assert!(b.log().contains(&format!("--resume={id}")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_viva_em_outro_terminal_abre_so_para_leitura() {
    let mut b = Banco::novo("assinatura");
    let id = "aaaaaaaa-bbbb-cccc-dddd-ffffffffffff";
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    // O registro diz que um processo vivo (este) tem a sessão aberta.
    let registro = format!(r#"{{"pid":{},"sessionId":"{id}","cwd":"{cwd}","status":"busy","statusUpdatedAt":1}}"#, std::process::id());
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.app.iniciar();
    b.ate(|a| a.registro.contains_key(id)).await;
    b.app.atualizar_entradas();
    assert!(b.app.entradas.iter().any(|e| e.chave == id && e.viva_fora && e.meta.contains("outro terminal")));
    b.app.escolher_fileira(id);
    b.ate(|a| a.ativa().unwrap().cartao_assumir.is_some()).await;
    let s = b.sessao();
    assert!(s.so_leitura && s.conexao.is_none());
    assert_eq!(s.estado().as_deref(), Some("processando"));
    assert!(matches!(b.app.foco, Foco::Cartao(_)));
    // O prompt está desligado: nada é digitado nem enviado.
    b.app.foco = Foco::Prompt;
    b.enviar("ignorado");
    assert!(b.app.editor.vazio());
    assert!(b.sessao().so_leitura);
    // O Tab sai do prompt desligado para a lista, e volta.
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Sessoes);
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.foco, Foco::Prompt);
    // F6 assume: abre o processo e libera o prompt.
    b.app.tecla(tecla(KeyCode::F(6)));
    assert!(!b.sessao().so_leitura);
    assert_eq!(b.app.foco, Foco::Prompt);
    b.ate(conectada).await;
    b.app.encerrar_tudo().await;
}

const ID_A: &str = "aaaaaaaa-0000-0000-0000-00000000000a";
const ID_B: &str = "aaaaaaaa-0000-0000-0000-00000000000b";
const ID_C: &str = "aaaaaaaa-0000-0000-0000-00000000000c";

/// Guarda nas preferências as sessões abertas de uma vez anterior do app.
fn guardar_abertas(b: &Banco, abertas: &[(&str, &str)], ativa: Option<&str>) {
    use rats_claude::preferencias::{Preferencias, SessaoAberta, gravar};
    let sessoes_abertas = abertas.iter().map(|(id, cwd)| SessaoAberta { id: id.to_string(), cwd: cwd.to_string() }).collect();
    let p = Preferencias { sessoes_abertas, sessao_ativa: ativa.map(str::to_string), ..Default::default() };
    gravar(&b.raiz().join("preferencias.json"), &p).unwrap();
}

/// As sessões abertas que estão no arquivo de preferências, como pares (id, pasta).
fn abertas_no_arquivo(b: &Banco) -> (Vec<(String, String)>, Option<String>) {
    let p = rats_claude::preferencias::ler(&b.raiz().join("preferencias.json"));
    (p.sessoes_abertas.into_iter().map(|s| (s.id, s.cwd)).collect(), p.sessao_ativa)
}

#[tokio::test]
async fn sessoes_guardadas_reabrem_sem_processo_e_com_a_ativa_certa() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let outro = format!("{}/outro", Path::new(&cwd).parent().unwrap().display());
    std::fs::create_dir_all(&outro).unwrap();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    gravar_transcript(&b.raiz().join("projetos"), &outro, ID_B);
    guardar_abertas(&b, &[(ID_A, &cwd), (ID_B, &outro)], Some(ID_B));
    b.app.iniciar();
    let ids: Vec<Option<String>> = b.app.sessoes.iter().map(|s| s.session_id.clone()).collect();
    assert_eq!(ids, vec![Some(ID_A.to_string()), Some(ID_B.to_string())]);
    assert_eq!(b.sessao().session_id.as_deref(), Some(ID_B));
    assert!(b.sessao().cwd.ends_with("/outro"));
    // Só a conversa volta: nenhum processo do Claude Code sobe, nem o da sessão nova vazia.
    b.ate(|a| a.sessoes.iter().all(|s| s.lidas == 2)).await;
    assert!(b.app.sessoes.iter().all(|s| s.adiada && !s.so_leitura && s.conexao.is_none() && !s.conectando));
    assert_eq!(b.textos_claude(), vec!["resposta antiga"]);
    assert_eq!(b.log(), "");
    // A lista guardada não muda só por abrir o app.
    let (abertas, ativa) = abertas_no_arquivo(&b);
    assert_eq!(abertas.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), [ID_A, ID_B]);
    assert_eq!(ativa.as_deref(), Some(ID_B));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn primeira_mensagem_numa_restaurada_passa_pela_trava() {
    let mut b = Banco::novo("chave");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    assert!(b.sessao().adiada);
    b.enviar("continua");
    // O processo sobe retomando a sessão, e a conta é conferida antes de a mensagem sair.
    b.ate(|a| a.ativa().unwrap().conexao.is_some()).await;
    assert!(b.log().contains(&format!("--resume={ID_A}")));
    assert!(b.log().contains(r#""subtype":"initialize""#));
    assert!(!b.log().contains(r#""type":"user""#));
    assert!(!b.sessao().liberado());
    assert!(b.avisos_no_chat().iter().any(|t| t == "não enviado: a trava de cobrança está fechada"));
    assert_eq!(b.app.editor.texto, "continua");
    // Com o AUTORIZO, a mensagem que voltou para o prompt sai.
    b.enviar("autorizo");
    assert!(b.sessao().liberado());
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(turnos(1)).await;
    assert!(b.log().contains(r#""content":"continua""#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn f8_tira_a_sessao_da_lista_guardada_e_sair_nao() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_B);
    guardar_abertas(&b, &[(ID_A, &cwd), (ID_B, &cwd)], Some(ID_A));
    b.app.iniciar();
    assert_eq!(b.sessao().session_id.as_deref(), Some(ID_A));
    // Trocar de sessão troca a ativa guardada.
    let chave_b = b.app.sessoes[1].chave.clone();
    b.app.abrir(&chave_b);
    b.app.tique();
    assert_eq!(abertas_no_arquivo(&b).1.as_deref(), Some(ID_B));
    // O F8 tira a sessão da lista, mesmo com o ^q logo depois, sem nenhum tique no meio: a
    // saída grava.
    b.app.tecla(tecla(KeyCode::F(8)));
    b.app.tecla(ctrl('q'));
    assert!(b.app.sair);
    b.app.encerrar_tudo().await;
    let (abertas, ativa) = abertas_no_arquivo(&b);
    assert_eq!(abertas.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), [ID_A]);
    assert_eq!(ativa.as_deref(), Some(ID_A));
    // E sair não tira a que ficou.
    b.app.tique();
    assert_eq!(abertas_no_arquivo(&b).0.len(), 1);
}

#[tokio::test]
async fn gravacao_que_falhou_tenta_de_novo_na_saida() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_B);
    guardar_abertas(&b, &[(ID_A, &cwd), (ID_B, &cwd)], Some(ID_A));
    b.app.iniciar();
    // O arquivo não pode ser gravado (aqui, uma pasta no lugar dele): o aviso sai uma vez.
    let arquivo = b.raiz().join("preferencias.json");
    std::fs::remove_file(&arquivo).unwrap();
    std::fs::create_dir(&arquivo).unwrap();
    let chave_b = b.app.sessoes[1].chave.clone();
    b.app.abrir(&chave_b);
    b.app.tique();
    b.app.tique();
    assert_eq!(b.app.toasts.iter().filter(|t| t.texto.contains("não consegui guardar as sessões abertas")).count(), 1);
    // Com o arquivo de volta, a saída grava, mesmo sem outra mudança.
    std::fs::remove_dir(&arquivo).unwrap();
    b.app.encerrar_tudo().await;
    assert_eq!(abertas_no_arquivo(&b).1.as_deref(), Some(ID_B));
}

#[tokio::test]
async fn adiada_que_outro_processo_abriu_nao_faz_resume() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    // A primeira leitura da conversa ainda está correndo: o cartão de assumir espera por ela.
    assert!(b.sessao().adiada && b.sessao().lendo);
    // Outra janela do rtc (ou um terminal) abriu a mesma sessão depois que ela voltou aqui.
    let registro = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"idle","statusUpdatedAt":1}}"#, std::process::id());
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.enviar("oi");
    // Nada sobe: a sessão vira só leitura, com o cartão de assumir, e a mensagem volta ao prompt.
    let s = b.sessao();
    assert!(s.so_leitura && !s.adiada && s.conexao.is_none() && !s.conectando);
    assert_eq!(b.app.editor.texto, "oi");
    b.ate(|a| a.ativa().unwrap().cartao_assumir.is_some()).await;
    assert_eq!(b.textos_claude(), vec!["resposta antiga"]);
    assert_eq!(b.log(), "");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_na_adiada_que_outro_processo_abriu_nao_faz_resume() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    b.ate(|a| a.ativa().unwrap().lidas > 0 && !a.ativa().unwrap().lendo).await;
    let registro = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"idle","statusUpdatedAt":1}}"#, std::process::id());
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.enviar("/btw do que tratava?");
    // Como a mensagem: nada sobe, a sessão vira só leitura e a pergunta volta ao prompt.
    let s = b.sessao();
    assert!(s.so_leitura && !s.adiada && s.conexao.is_none() && !s.conectando);
    assert_eq!(b.app.editor.texto, "/btw do que tratava?");
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("a pergunta não foi enviada")));
    assert!(apartes(&b.app).is_empty());
    b.ate(|a| a.ativa().unwrap().cartao_assumir.is_some()).await;
    assert_eq!(b.log(), "");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn f6_logo_depois_do_bloqueio_nao_ganha_outro_cartao() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    let registro = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"idle","statusUpdatedAt":1}}"#, std::process::id());
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.enviar("oi");
    assert!(b.sessao().so_leitura && b.sessao().lendo);
    // A pessoa assume antes de a leitura voltar: nenhum cartão de assumir aparece depois.
    b.app.tecla(tecla(KeyCode::F(6)));
    b.ate(|a| conectada(a) && a.ativa().unwrap().lidas == 2 && !a.ativa().unwrap().lendo).await;
    let cartoes = b.sessao().conversa.itens.iter().filter(|i| matches!(&i.item, Item::Assumir(k) if !k.resolvido)).count();
    assert_eq!(cartoes, 0);
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn processo_do_proprio_app_nao_conta_como_outro() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    // Um processo filho deste (como o Claude Code de uma sessão que o app fechou há pouco e
    // ainda está saindo) tem a sessão no registro.
    let mut filho = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let registro = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"idle","statusUpdatedAt":1}}"#, filho.id());
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    assert!(b.sessao().adiada && !b.sessao().so_leitura);
    b.enviar("continua");
    b.ate(turnos(1)).await;
    assert!(b.log().contains(&format!("--resume={ID_A}")));
    filho.kill().unwrap();
    filho.wait().unwrap();
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn transcript_sem_titulo_tambem_volta() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    // Um transcript só com a resposta do Claude: a lista não tira título dele (o ``info_sessao``
    // devolve ``None``), mas a sessão existe e volta.
    let dir = b.raiz().join("projetos").join(rats_claude::sessoes::sanitizar_caminho(&cwd));
    std::fs::create_dir_all(&dir).unwrap();
    let linha = format!(r#"{{"type":"assistant","uuid":"a1","parentUuid":null,"sessionId":"{ID_A}","message":{{"id":"m1","role":"assistant","content":[{{"type":"text","text":"só resposta"}}]}}}}"#);
    std::fs::write(dir.join(format!("{ID_A}.jsonl")), linha + "\n").unwrap();
    assert!(rats_claude::sessoes::info_sessao(&b.raiz().join("projetos"), ID_A, Some(&cwd)).is_none());
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    assert_eq!(b.sessao().session_id.as_deref(), Some(ID_A));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn processo_de_fora_nao_se_esconde_atras_de_um_do_app() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    // Um terminal (este processo, que não é filho do app) e, mais novo, um processo do app que
    // ainda está saindo têm a mesma sessão.
    let mut filho = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let de_fora = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"idle","statusUpdatedAt":1}}"#, std::process::id());
    let do_app = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"idle","statusUpdatedAt":2}}"#, filho.id());
    std::fs::write(b.raiz().join("registro").join("1.json"), de_fora).unwrap();
    std::fs::write(b.raiz().join("registro").join("2.json"), do_app).unwrap();
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    assert!(b.sessao().so_leitura);
    filho.kill().unwrap();
    filho.wait().unwrap();
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn adiada_na_tela_mostra_o_que_outro_processo_escreveu() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.ler_a_cada = Duration::ZERO;
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    // Outra janela retomou a sessão, conversou e já fechou: o registro está vazio de novo.
    let arquivo = b.raiz().join("projetos").join(rats_claude::sessoes::sanitizar_caminho(&cwd)).join(format!("{ID_A}.jsonl"));
    let mais = [
        format!(r#"{{"type":"user","uuid":"u2","parentUuid":"a1","sessionId":"{ID_A}","message":{{"role":"user","content":"pergunta da outra janela"}}}}"#),
        format!(r#"{{"type":"assistant","uuid":"a2","parentUuid":"u2","sessionId":"{ID_A}","message":{{"id":"m2","role":"assistant","content":[{{"type":"text","text":"resposta na outra janela"}}]}}}}"#),
    ];
    let antes = std::fs::read_to_string(&arquivo).unwrap();
    std::fs::write(&arquivo, antes + &mais.join("\n") + "\n").unwrap();
    // A data de modificação do arquivo muda, e a lista de sessões a vê.
    let depois = std::time::SystemTime::now() + Duration::from_secs(5);
    std::fs::File::options().write(true).open(&arquivo).unwrap().set_modified(depois).unwrap();
    b.app.cfg.atualizar_a_cada = Duration::ZERO;
    b.ate(|a| a.ativa().unwrap().lidas == 4).await;
    assert_eq!(b.textos_claude(), vec!["resposta antiga", "resposta na outra janela"]);
    assert!(b.sessao().adiada);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_que_perdeu_a_conexao_nao_reconecta_em_cima_de_outro_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let id = b.sessao().session_id.clone().unwrap();
    // O processo caiu, e um terminal abriu a sessão.
    let c = b.app.ativa_mut().unwrap().conexao.take().unwrap();
    c.encerrar().await;
    let registro = format!(r#"{{"pid":{},"sessionId":"{id}","cwd":"{}","status":"idle","statusUpdatedAt":1}}"#, std::process::id(), b.app.cwd);
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.enviar("de novo");
    // Nada sobe, a mensagem volta para o prompt, e a conversa não se repete.
    let s = b.sessao();
    assert!(!s.so_leitura && s.conexao.is_none() && !s.conectando);
    assert_eq!(b.app.editor.texto, "de novo");
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("Outro processo está com esta sessão")));
    assert_eq!(b.log().matches("ARGS").count(), 1);
    assert_eq!(b.textos_claude(), vec!["resposta"]);
    b.app.encerrar_tudo().await;
}

/// Abre outra sessão, conectada, que fica na tela. Ela ainda não recebeu mensagem, e solta o
/// processo junto com a de antes quando o prazo é zero.
async fn outra_sessao(b: &mut Banco) -> String {
    let chave = b.app.nova_sessao(None, None, false, true);
    b.ate(conectada).await;
    chave
}

fn conexao_de(b: &Banco, chave: &str) -> bool {
    b.app.sessoes.iter().find(|s| s.chave == chave).unwrap().conexao.is_some()
}

/// Grava o transcript da conversa "oi"/"resposta" da sessão ``id``, como o Claude Code gravaria.
fn gravar_conversa(b: &Banco, id: &str) -> PathBuf {
    let dir = b.raiz().join("projetos").join(rats_claude::sessoes::sanitizar_caminho(&b.app.cwd));
    std::fs::create_dir_all(&dir).unwrap();
    let arquivo = dir.join(format!("{id}.jsonl"));
    let linhas = [
        format!(r#"{{"type":"user","uuid":"u1","parentUuid":null,"sessionId":"{id}","message":{{"role":"user","content":"oi"}}}}"#),
        format!(r#"{{"type":"assistant","uuid":"a1","parentUuid":"u1","sessionId":"{id}","message":{{"id":"m1","role":"assistant","content":[{{"type":"text","text":"resposta"}}]}}}}"#),
    ];
    std::fs::write(&arquivo, linhas.join("\n") + "\n").unwrap();
    arquivo
}

fn sem_conexao(chave: &str) -> impl Fn(&App) -> bool + '_ {
    move |app: &App| app.sessoes.iter().any(|s| s.chave == chave && s.conexao.is_none())
}

#[tokio::test]
async fn sessao_parada_solta_o_processo_e_retoma_na_proxima_mensagem() {
    let mut b = Banco::novo("assinatura");
    assert_eq!(b.app.cfg.hibernar_apos, Duration::from_secs(30 * 60));
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    gravar_conversa(&b, &id);
    let outra = outra_sessao(&mut b).await;
    // Antes do prazo, o processo fica.
    b.app.tique();
    assert!(conexao_de(&b, &a));
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    // A outra, parada também, solta junto: nenhuma fica por causa do uso do plano.
    assert!(!conexao_de(&b, &outra));
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.app.abrir(&a);
    let s = b.sessao();
    assert!(s.conexao.is_none() && !s.conectando && !s.liberado());
    // Na lista, ela é uma sessão parada, e não uma que acabou de terminar.
    assert!(s.estado().is_none() && !s.no_app().processo);
    assert!(b.avisos_no_chat().iter().any(|t| t.contains("saiu depois de 0 min parado")));
    // A próxima mensagem abre outro processo, que retoma a mesma sessão, e a conversa segue.
    // Mandada antes de o processo de antes sair, a mensagem espera por ele: os dois não ficam
    // abertos juntos na mesma sessão.
    assert!(b.app.saindo.contains_key(&id));
    b.enviar("de novo");
    assert!(b.sessao().conectar_ao_sair && b.sessao().conectando);
    b.ate(turnos(2)).await;
    let log = b.log();
    assert_eq!(log.matches("ARGS").count(), 3);
    assert!(log.find("FIM").unwrap() < log.match_indices("ARGS").nth(2).unwrap().0);
    assert!(log.contains(&format!("--resume={id}")));
    assert_eq!(b.textos_claude(), vec!["resposta", "resposta"]);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_que_soltou_o_processo_mostra_o_que_outro_processo_escreveu_antes_de_retomar() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    let arquivo = gravar_conversa(&b, &id);
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    // Com o processo fora, ela vira uma adiada que já leu as duas mensagens da tela.
    b.ate(|app| app.sessoes.iter().any(|s| s.chave == a && s.adiada)).await;
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    assert_eq!(b.app.sessoes.iter().find(|s| s.chave == a).unwrap().lidas, 2);
    // Um terminal retomou a sessão, conversou e fechou.
    let mais = [
        format!(r#"{{"type":"user","uuid":"u2","parentUuid":"a1","sessionId":"{id}","message":{{"role":"user","content":"pergunta do terminal"}}}}"#),
        format!(r#"{{"type":"assistant","uuid":"a2","parentUuid":"u2","sessionId":"{id}","message":{{"id":"m2","role":"assistant","content":[{{"type":"text","text":"resposta no terminal"}}]}}}}"#),
    ];
    let antes = std::fs::read_to_string(&arquivo).unwrap();
    std::fs::write(&arquivo, antes + &mais.join("\n") + "\n").unwrap();
    b.app.cfg.atualizar_a_cada = Duration::ZERO;
    b.app.cfg.ler_a_cada = Duration::ZERO;
    b.app.abrir(&a);
    b.ate(|app| app.ativa().unwrap().lidas == 4).await;
    assert_eq!(b.textos_claude(), vec!["resposta", "resposta no terminal"]);
    assert!(!conexao_de(&b, &outra));
    // A próxima mensagem retoma a sessão, já com a conversa do terminal na tela.
    b.enviar("de novo");
    b.ate(turnos(2)).await;
    assert_eq!(b.textos_claude(), vec!["resposta", "resposta no terminal", "resposta"]);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_fechada_e_reaberta_espera_o_processo_que_ela_soltou_sair() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    gravar_conversa(&b, &id);
    outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    assert!(b.app.saindo.contains_key(&id));
    // Fechada (F8) e reaberta pela lista antes de o processo sair, ela não abre outro em cima.
    b.app.fechar(&a);
    let nova = b.app.nova_sessao(Some(id.clone()), Some(b.app.cwd.clone()), false, true);
    assert!(b.app.sessoes.iter().any(|s| s.chave == nova && s.conectar_ao_sair));
    b.ate(|app| app.sessoes.iter().any(|s| s.chave == nova && s.conexao.is_some())).await;
    let log = b.log();
    assert!(log.find("FIM").unwrap() < log.match_indices("ARGS").nth(2).unwrap().0);
    assert!(log.contains(&format!("--resume={id}")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn mensagem_que_esperou_o_processo_sair_confere_de_novo_se_outro_abriu_a_sessao() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    gravar_conversa(&b, &id);
    outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.app.abrir(&a);
    b.enviar("de novo");
    assert!(b.sessao().conectar_ao_sair);
    // Enquanto o processo de antes sai, um terminal abre a sessão.
    let registro = format!(r#"{{"pid":{},"sessionId":"{id}","cwd":"{}","status":"idle","statusUpdatedAt":1}}"#, std::process::id(), b.app.cwd);
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.ate(|app| !app.saindo.contains_key(&id)).await;
    // Nada sobe, e a mensagem volta para o prompt. A sessão também não conta o transcript, que
    // já tem o que o terminal escreveu: ela não vira adiada com essa conta.
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(m) = b.rx.try_recv() {
        b.app.receber(m);
    }
    let s = b.sessao();
    assert!(s.conexao.is_none() && !s.conectando && s.fila.is_empty() && !s.adiada);
    assert_eq!(b.app.editor.texto, "de novo");
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("Outro processo")));
    assert_eq!(b.log().matches("ARGS").count(), 2);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn mensagem_devolvida_com_outra_sessao_na_tela_vai_para_o_rascunho() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    gravar_conversa(&b, &id);
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.app.abrir(&a);
    b.enviar("de novo");
    // A pessoa volta para a outra antes de o processo de antes sair, e um terminal abre a sessão.
    b.app.abrir(&outra);
    let registro = format!(r#"{{"pid":{},"sessionId":"{id}","cwd":"{}","status":"idle","statusUpdatedAt":1}}"#, std::process::id(), b.app.cwd);
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.ate(|app| !app.saindo.contains_key(&id)).await;
    // A mensagem não sai nem se perde: fica no rascunho da sessão.
    assert!(b.app.editor.vazio());
    b.app.abrir(&a);
    assert_eq!(b.app.editor.texto, "de novo");
    assert_eq!(b.log().matches("ARGS").count(), 2);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_com_remote_control_nao_solta_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    gravar_conversa(&b, &id);
    // O registro do Claude Code diz que a sessão tem a ponte do Remote Control.
    let registro = serde_json::json!({"pid": std::process::id(), "sessionId": id, "cwd": b.app.cwd, "bridgeSessionId": "session_01abc"});
    std::fs::write(b.raiz().join("registro").join("1.json"), registro.to_string()).unwrap();
    b.ate(|a| !a.lista_em_voo.load(Ordering::SeqCst)).await;
    b.app.agendar_lista();
    b.ate(|app| app.registro.get(&id).is_some_and(|r| r.remoto)).await;
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    // Ela fica; a outra, parada, solta.
    let s = b.app.sessoes.iter().find(|s| s.chave == a).unwrap();
    assert!(!s.medindo && conexao_de(&b, &a) && !conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_sem_conversa_no_transcript_nao_solta_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    // Uma conversa cujo transcript só tem o comando, como o Claude Code grava depois de um
    // ``/clear``: o aviso com ``isMeta``, e a linha do comando e a saída dele sem. O ``--resume``
    // não acharia o que retomar.
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    let id = b.sessao().session_id.clone().unwrap();
    let arquivo = gravar_conversa(&b, &id);
    let linhas = [
        format!(r#"{{"type":"user","uuid":"m1","parentUuid":null,"isMeta":true,"sessionId":"{id}","message":{{"role":"user","content":"<local-command-caveat>Caveat</local-command-caveat>"}}}}"#),
        format!(r#"{{"type":"user","uuid":"m2","parentUuid":"m1","sessionId":"{id}","message":{{"role":"user","content":"<command-name>/clear</command-name>"}}}}"#),
        format!(r#"{{"type":"user","uuid":"m3","parentUuid":"m2","sessionId":"{id}","message":{{"role":"user","content":"<local-command-stdout></local-command-stdout>"}}}}"#),
    ];
    std::fs::write(&arquivo, linhas.join("\n") + "\n").unwrap();
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::from_secs(60);
    let i = b.app.idx(&a).unwrap();
    b.app.sessoes[i].ultimo_uso = Instant::now().checked_sub(Duration::from_secs(120)).unwrap_or_else(Instant::now);
    b.app.tique();
    // A medida volta sem transcript, e a sessão ganha outro prazo.
    b.ate(|app| app.sessoes.iter().any(|s| s.chave == a && !s.medindo && s.ultimo_uso.elapsed() < Duration::from_secs(60))).await;
    assert!(conexao_de(&b, &a) && conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn todas_as_sessoes_paradas_soltam_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    // Nenhuma fica por causa do uso do plano, nem a da tela.
    assert!(!conexao_de(&b, &a) && !conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_com_turno_ou_pedido_esperando_nao_solta_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    // A do pedido fica; a outra, parada, sai.
    assert!(conexao_de(&b, &a) && !conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_respondido_conta_como_uso_da_sessao() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    b.enviar("oi");
    b.ate(turnos(1)).await;
    // Parada há dois minutos, com prazo de um; o ``/btw`` respondido agora zera a conta.
    b.app.ativa_mut().unwrap().ultimo_uso = Instant::now().checked_sub(Duration::from_secs(120)).unwrap_or_else(Instant::now);
    b.enviar("/btw qual arquivo?");
    b.ate(|a| !a.ativa().unwrap().conversa.aparte_em_andamento()).await;
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::from_secs(60);
    b.app.tique();
    assert!(conexao_de(&b, &a) && conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_com_modo_trocado_no_turno_so_solta_o_processo_depois_do_init_seguinte() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    let id = {
        b.enviar("PLANO");
        b.ate(turnos(1)).await;
        b.sessao().session_id.clone().unwrap()
    };
    gravar_conversa(&b, &id);
    // O ``ExitPlanMode`` aprovado tirou o Claude Code do modo plan no meio do turno.
    assert!(b.sessao().modo_incerto);
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    assert!(conexao_de(&b, &a) && !b.app.sessoes.iter().any(|s| s.chave == a && s.medindo));
    // O "Sim, e não perguntar de novo" também pode trocar o modo.
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.app.abrir(&a);
    b.enviar("oi");
    b.ate(turnos(2)).await;
    assert!(!b.sessao().modo_incerto);
    // O ``EnterPlanMode`` também.
    b.enviar("ENTRA_PLANO");
    b.ate(turnos(3)).await;
    assert!(b.sessao().modo_incerto);
    b.enviar("PERMISSAO");
    b.ate(|app| app.ativa().unwrap().esperando()).await;
    b.app.tecla(tecla(KeyCode::Char('a')));
    b.ate(turnos(4)).await;
    assert!(b.sessao().modo_incerto);
    // O ``init`` do turno seguinte traz o modo de verdade, e aí ela solta.
    b.enviar("oi");
    b.ate(turnos(5)).await;
    // A outra já soltou o processo, parada.
    assert!(!conexao_de(&b, &outra));
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_que_entrou_num_worktree_nao_solta_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    b.enviar("ENTRA_WORKTREE");
    b.ate(turnos(1)).await;
    gravar_conversa(&b, &b.sessao().session_id.clone().unwrap());
    // O processo trabalha em outra pasta, que o processo novo, aberto no ``cwd``, não teria.
    assert!(b.sessao().em_worktree);
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    assert!(conexao_de(&b, &a) && !conexao_de(&b, &outra));
    assert!(!b.app.sessoes.iter().any(|s| s.chave == a && s.medindo));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_com_add_dir_nao_solta_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    // A pasta a mais só vive no processo: o ``--resume`` não a traria de volta.
    b.enviar("/add-dir ../outro");
    b.ate(turnos(1)).await;
    gravar_conversa(&b, &b.sessao().session_id.clone().unwrap());
    assert!(b.sessao().estado_no_processo);
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    assert!(conexao_de(&b, &a) && !conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn mensagem_volta_para_o_prompt_quando_o_processo_novo_nao_abre() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let a = b.app.ativa.clone();
    gravar_conversa(&b, &b.sessao().session_id.clone().unwrap());
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.ate(|app| app.saindo.is_empty()).await;
    // O processo novo não abre (o executável sumiu): a mensagem não se perde.
    b.app.cfg.executavel = b.raiz().join("nao-existe").to_string_lossy().into_owned();
    b.app.abrir(&a);
    b.enviar("mensagem longa");
    b.ate(|app| app.ativa().unwrap().conversa.itens.iter().any(|i| matches!(&i.item, Item::Aviso(t) if t.contains("não consegui abrir a sessão")))).await;
    assert_eq!(b.app.editor.texto, "mensagem longa");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_que_agendou_trabalho_nao_solta_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    b.enviar("AGENDA");
    b.ate(turnos(1)).await;
    assert!(b.sessao().agendou);
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    assert!(conexao_de(&b, &a) && !conexao_de(&b, &outra));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_travada_pela_cobranca_so_solta_o_processo_depois_do_autorizo_e_perde_o_autorizo_ao_soltar() {
    let mut b = Banco::novo("chave");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    // O cartão da trava espera o AUTORIZO: a sessão não está parada.
    assert!(!b.sessao().liberado() && b.sessao().esperando());
    let outra = outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.app.tique();
    assert!(conexao_de(&b, &a) && conexao_de(&b, &outra));
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.app.abrir(&a);
    b.enviar("autorizo");
    b.enviar("oi");
    b.ate(turnos(1)).await;
    gravar_conversa(&b, &b.sessao().session_id.clone().unwrap());
    // A outra, travada, espera o AUTORIZO e fica com o processo; esta solta, e o AUTORIZO dela
    // expira junto: na dúvida, a sessão trava.
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    assert!(conexao_de(&b, &outra));
    b.app.abrir(&a);
    assert!(!b.sessao().liberado());
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela = tela_texto(&t);
    assert!(tela.contains("confere na 1ª mensagem") && !tela.contains("cobrança extra autorizada"), "{tela}");
    // O processo novo confere a conta de novo (a camada 1): ainda é a chave de API, e a
    // mensagem não sai; volta para o prompt, com o cartão da trava.
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    let antes = b.log().len();
    b.enviar("de novo");
    b.ate(|app| app.ativa().unwrap().conexao.is_some() && !app.ativa().unwrap().veredito.pendente).await;
    assert!(b.log()[antes..].contains(r#""subtype":"initialize""#));
    assert!(!b.log()[antes..].contains(r#""content":"de novo""#));
    assert!(!b.sessao().liberado() && b.sessao().esperando());
    assert_eq!(b.app.editor.texto, "de novo");
    // Com o AUTORIZO de novo, a mensagem sai.
    b.app.editor = Editor::default();
    b.enviar("autorizo");
    assert!(b.sessao().liberado());
    b.enviar("de novo");
    b.ate(turnos(2)).await;
    assert!(b.log()[antes..].contains(r#""content":"de novo""#));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_que_soltou_o_processo_com_uso_extra_em_uso_trava_antes_de_retomar() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    // O plano estoura com o uso extra ligado (a camada 3), e a pessoa autoriza.
    b.enviar("LIMITE");
    b.ate(turnos(1)).await;
    assert!(!b.sessao().liberado());
    b.enviar("autorizo");
    assert!(b.sessao().liberado());
    b.enviar("oi");
    b.ate(turnos(2)).await;
    gravar_conversa(&b, &b.sessao().session_id.clone().unwrap());
    outra_sessao(&mut b).await;
    b.app.cfg.hibernar_apos = Duration::ZERO;
    b.ate(sem_conexao(&a)).await;
    b.app.cfg.hibernar_apos = HIBERNAR_APOS;
    b.ate(|app| app.saindo.is_empty()).await;
    // O AUTORIZO saiu com o processo. A conta (a camada 1) libera a assinatura, mas o app sabe
    // que o uso extra está em uso: a sessão trava antes de a mensagem sair.
    b.app.abrir(&a);
    let antes = b.log().len();
    b.enviar("de novo");
    b.ate(|app| app.ativa().unwrap().conexao.is_some() && !app.ativa().unwrap().veredito.pendente).await;
    assert!(b.log()[antes..].contains(r#""subtype":"initialize""#));
    assert!(!b.log()[antes..].contains(r#""content":"de novo""#));
    assert!(!b.sessao().liberado() && b.sessao().esperando());
    assert_eq!(b.app.editor.texto, "de novo");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn restauradas_mostram_os_comandos_da_ultima_conexao() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    // A conexão guarda no cache só os comandos e os modelos, sem a conta.
    let arquivo = rats_claude::catalogo::arquivo(&b.raiz().join("cache"));
    let guardado = std::fs::read_to_string(&arquivo).unwrap();
    assert!(guardado.contains("compact") && guardado.contains("Sonnet 5.5") && !guardado.contains("subscriptionType"));
    // A conexão seguinte, com os mesmos comandos e modelos, não grava o arquivo de novo.
    std::fs::write(&arquivo, guardado.replace("compact", "compact-marcado")).unwrap();
    b.app.nova_sessao(None, None, false, true);
    b.ate(conectada).await;
    assert!(std::fs::read_to_string(&arquivo).unwrap().contains("compact-marcado"));
    std::fs::write(&arquivo, &guardado).unwrap();
    b.app.encerrar_tudo().await;

    // Na abertura seguinte, com uma sessão guardada e nenhum processo, o menu já tem os comandos.
    let mut b2 = Banco::novo("assinatura");
    let cwd = b2.app.cwd.clone();
    gravar_transcript(&b2.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b2, &[(ID_A, &cwd)], Some(ID_A));
    std::fs::create_dir_all(b2.raiz().join("cache")).unwrap();
    std::fs::copy(&arquivo, rats_claude::catalogo::arquivo(&b2.raiz().join("cache"))).unwrap();
    b2.app.iniciar();
    // Os dois do Claude Code e o ``/btw``, que é do app.
    assert_eq!(b2.app.comandos.len(), 3);
    assert_eq!(b2.app.modelos.len(), 3);
    b2.digitar("/comp");
    assert!(b2.app.menu.visivel && !b2.app.menu.itens.is_empty());
    b2.app.editor.limpar();
    b2.app.apos_editar();
    b2.digitar("/bt");
    assert!(matches!(b2.app.menu.escolhido(), Some(ItemMenu::Comando(c)) if c.nome == "btw"));
    assert_eq!(b2.log(), "");
    b2.app.encerrar_tudo().await;

    // Sem o cache, o menu ainda tem o ``/btw``.
    let mut b3 = Banco::novo("assinatura");
    let cwd = b3.app.cwd.clone();
    gravar_transcript(&b3.raiz().join("projetos"), &cwd, ID_A);
    guardar_abertas(&b3, &[(ID_A, &cwd)], Some(ID_A));
    b3.app.iniciar();
    assert_eq!(b3.app.comandos.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["btw"]);
    assert_eq!(b3.log(), "");
    b3.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_nova_entra_na_lista_guardada_quando_ganha_id() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    // A sessão nova que nunca recebeu mensagem fica de fora.
    b.app.tique();
    assert_eq!(abertas_no_arquivo(&b), (vec![], None));
    b.enviar("oi");
    b.ate(turnos(1)).await;
    b.app.tique();
    let id = "11111111-2222-3333-4444-555555555555".to_string();
    assert_eq!(abertas_no_arquivo(&b), (vec![(id.clone(), b.app.cwd.clone())], Some(id)));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_sem_transcript_ou_sem_pasta_nao_volta() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let sumiu = format!("{}/worktree-removido", Path::new(&cwd).parent().unwrap().display());
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    // A pasta do worktree já foi removida, mas o transcript continua.
    gravar_transcript(&b.raiz().join("projetos"), &sumiu, ID_C);
    // A de ID_B nunca teve transcript (ou ele foi apagado).
    guardar_abertas(&b, &[(ID_B, &cwd), (ID_C, &sumiu), (ID_A, &cwd)], Some(ID_C));
    b.app.iniciar();
    assert_eq!(b.app.sessoes.len(), 1);
    assert_eq!(b.sessao().session_id.as_deref(), Some(ID_A));
    // As que ficaram de fora saem também do arquivo.
    b.app.tique();
    assert_eq!(abertas_no_arquivo(&b), (vec![(ID_A.to_string(), b.app.cwd.clone())], Some(ID_A.to_string())));
    b.app.encerrar_tudo().await;

    // Sem nenhuma que volte, o app abre uma sessão nova, como sem lista guardada.
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    guardar_abertas(&b, &[(ID_B, &cwd)], Some(ID_B));
    b.app.iniciar();
    assert_eq!(b.app.sessoes.len(), 1);
    assert!(b.sessao().session_id.is_none());
    b.ate(conectada).await;
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn restaurada_aberta_em_outro_terminal_volta_so_para_leitura() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, ID_A);
    let registro = format!(r#"{{"pid":{},"sessionId":"{ID_A}","cwd":"{cwd}","status":"busy","statusUpdatedAt":1}}"#, std::process::id());
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    guardar_abertas(&b, &[(ID_A, &cwd)], Some(ID_A));
    b.app.iniciar();
    // Já na abertura, antes de a lista de sessões chegar: só leitura, e não adiada.
    assert!(b.app.entradas.is_empty());
    let s = b.sessao();
    assert!(s.so_leitura && !s.adiada && s.conexao.is_none());
    b.ate(|a| a.ativa().unwrap().cartao_assumir.is_some()).await;
    assert!(matches!(b.app.foco, Foco::Cartao(_)));
    assert_eq!(b.log(), "");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn fechar_sessao_abre_outra() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let primeira = b.app.ativa.clone();
    // ^n abre o seletor com o projeto da sessão aberta em cima: Enter abre a sessão nova nele.
    b.app.tecla(ctrl('n'));
    assert!(b.app.pastas_visivel());
    assert_eq!(b.app.pastas.escolhida(), Some(&b.app.cwd));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_ne!(b.app.ativa, primeira);
    assert_eq!(b.app.sessoes.len(), 2);
    b.app.tecla(tecla(KeyCode::F(8)));
    assert_eq!(b.app.ativa, primeira);
    assert_eq!(b.app.sessoes.len(), 1);
    b.app.tecla(tecla(KeyCode::F(8)));
    assert_eq!(b.app.sessoes.len(), 1); // sem nenhuma, abre uma nova
    assert_ne!(b.app.ativa, primeira);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn ctrl_n_e_a_linha_de_nova_sessao_abrem_o_seletor_de_projeto() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.tecla(ctrl('n'));
    assert!(b.app.pastas_visivel());
    b.app.tecla(ctrl('n')); // de novo, fecha
    assert!(!b.app.pastas_visivel() && b.app.foco == Foco::Prompt);
    // Com um pedido de permissão esperando, fechar o seletor devolve o foco ao cartão.
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    b.app.tecla(ctrl('n'));
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(matches!(b.app.foco, Foco::Cartao(_)), "{:?}", b.app.foco);
    b.app.tecla(tecla(KeyCode::Char('s')));
    b.ate(turnos(1)).await;
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = "+".into();
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.pastas_visivel());
    assert_eq!(b.app.sessoes.len(), 1);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn ultimo_projeto_fica_guardado_e_f8_reabre_no_projeto() {
    let mut b = Banco::novo("assinatura");
    let outro = format!("{}/outro", Path::new(&b.app.cwd).parent().unwrap().display());
    std::fs::create_dir_all(&outro).unwrap();
    b.app.iniciar();
    b.ate(conectada).await;
    // Outra janela do rtc guardou um modelo depois que esta abriu: guardar o projeto não o desfaz.
    let arquivo = b.raiz().join("preferencias.json");
    let outra = rats_claude::preferencias::Preferencias { modelo: Some("opus".into()), ..Default::default() };
    rats_claude::preferencias::gravar(&arquivo, &outra).unwrap();
    b.app.nova_sessao_em(outro.clone());
    b.ate(conectada).await;
    // O projeto só fica guardado depois que a lista diz de que projeto a pasta é.
    b.ate(|a| !a.lista_em_voo.load(Ordering::SeqCst)).await;
    b.app.agendar_lista();
    b.ate(|a| a.projetos.contains_key(&outro)).await;
    // A mensagem enviada guarda o projeto dela: é onde o app abre sem pasta.
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let guardado = rats_claude::preferencias::ler(&b.raiz().join("preferencias.json"));
    assert_eq!(guardado.ultimo_projeto.as_deref(), Some(outro.as_str()));
    assert_eq!(guardado.modelo.as_deref(), Some("opus"));
    // Fechar a última sessão abre outra no projeto dela, não na pasta em que o app abriu.
    b.app.tecla(tecla(KeyCode::F(8)));
    assert_eq!(b.app.sessoes.len(), 1);
    assert_eq!(b.sessao().cwd, outro);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sem_avisos_nao_toca_nem_notifica() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.avisos = false;
    b.app.app_focado = false;
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    assert!(!b.app.sino);
    assert!(b.avisos.lock().unwrap().is_empty());
    assert!(b.sons.lock().unwrap().is_empty());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn clique_na_notificacao_abre_a_sessao_que_avisou() {
    let mut b = Banco::novo("assinatura");
    b.app.app_focado = false;
    b.app.iniciar();
    b.ate(conectada).await;
    let avisou = b.app.ativa.clone();
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    // Enquanto isso, você foi para outra sessão e abriu a ajuda.
    let outra = b.app.nova_sessao(None, None, false, false);
    b.app.abrir(&outra);
    b.app.ajuda = true;
    assert!(!b.app.pedir_foco);
    let cliques = std::mem::take(&mut *b.cliques.lock().unwrap());
    assert_eq!(cliques.len(), 1);
    // O clique chega de outra thread (a do D-Bus), pela fila de mensagens do app.
    std::thread::spawn(move || cliques.into_iter().for_each(|c| c())).join().unwrap();
    b.ate(|a| a.pedir_foco).await;
    assert_eq!(b.app.ativa, avisou);
    assert!(!b.app.ajuda);
    assert!(matches!(b.app.foco, Foco::Cartao(_)), "{:?}", b.app.foco);
    // O clique na notificação da sessão aberta tira o foco do terminal dela e o leva ao cartão.
    b.app.foco = Foco::Terminal;
    b.app.receber(Msg::NotificacaoClicada { chave: avisou });
    assert!(matches!(b.app.foco, Foco::Cartao(_)), "{:?}", b.app.foco);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn notificacao_sem_clique_onde_a_janela_nao_vem_para_a_frente() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.notificacao_abre_sessao = false;
    b.app.app_focado = false;
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    assert_eq!(b.avisos.lock().unwrap().len(), 1);
    assert!(b.cliques.lock().unwrap().is_empty());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn esperando_toca_som_mesmo_com_voce_olhando() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    assert!(b.app.sino);
    assert!(b.avisos.lock().unwrap().is_empty());
    assert_eq!(*b.sons.lock().unwrap(), [avisos::SOM_ESPERANDO]);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn terminou_toca_som_so_para_quem_nao_esta_olhando() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    assert!(b.sons.lock().unwrap().is_empty());
    b.app.app_focado = false;
    b.enviar("oi");
    b.ate(turnos(2)).await;
    assert_eq!(*b.sons.lock().unwrap(), [avisos::SOM_TERMINOU]);
    assert_eq!(b.avisos.lock().unwrap().iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>(), ["terminou"]);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sem_som_avisa_calado() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.som = false;
    b.app.app_focado = false;
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    assert!(b.app.sino);
    assert_eq!(b.avisos.lock().unwrap().len(), 1);
    assert!(b.sons.lock().unwrap().is_empty());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn lateral_mostra_o_ambiente() {
    let mut b = Banco::novo("assinatura");
    let pasta = b.app.cwd.clone();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(["-C", &pasta, "-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "card-42"]);
    git(&["commit", "-q", "--allow-empty", "-m", "inicio"]);
    std::fs::write(Path::new(&pasta).join("novo.txt"), "x").unwrap();
    // A lateral daqui é a do clone: a sessão não vai para um worktree.
    b.app.cfg.worktree = false;
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    // O registro do Claude Code diz que a sessão tem a ponte do Remote Control.
    let registro = serde_json::json!({
        "pid": std::process::id(), "sessionId": "11111111-2222-3333-4444-555555555555",
        "cwd": pasta, "bridgeSessionId": "session_01abc",
    });
    std::fs::write(b.raiz().join("registro").join("1.json"), registro.to_string()).unwrap();
    // Com uma leitura da lista em voo, o agendar_lista não faz nada; espera ela acabar.
    b.ate(|a| !a.lista_em_voo.load(Ordering::SeqCst)).await;
    b.app.agendar_lista();
    b.ate(|a| a.git.contains_key(&a.cwd) && a.registro.contains_key("11111111-2222-3333-4444-555555555555")).await;

    let linhas: Vec<String> = desenho::ambiente_linhas(&b.app, 24)
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(linhas[0].starts_with("máquina"), "{linhas:?}");
    assert!(linhas[2].starts_with("branch") && linhas[2].ends_with("card-42"), "{linhas:?}");
    assert!(linhas[3].ends_with("clone · 1 alterado"), "{linhas:?}");
    // Sem o ``gh``, a linha do PR fica e diz por que não sabe.
    assert!(linhas[4].starts_with("PR") && linhas[4].ends_with("sem gh"), "{linhas:?}");
    assert!(linhas[5].starts_with("Remote Control") && linhas[5].ends_with("ligado"), "{linhas:?}");
    assert!(linhas.iter().all(|l| super::texto::largura(l) <= 24), "{linhas:?}");

    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(180, 60)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("AMBIENTE") && tela.contains("card-42") && tela.contains("USO"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn tela_desenha_sem_quebrar() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    for (w, h) in [(180, 50), (100, 30), (60, 20), (20, 5)] {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
        let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        if w >= 100 {
            assert!(tela.contains("PERMISSÃO"), "{w}x{h}");
            assert!(tela.contains(&format!(" rtc  global  {}", crate::agente::VERSAO)), "{w}x{h}");
        }
    }
    b.app.tecla(tecla(KeyCode::Char('s')));
    b.ate(turnos(1)).await;
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn lista_agrupa_por_projeto_e_recolhe_o_grupo() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    // Um worktree removido ao lado da pasta do projeto: entra no grupo dela pelo nome.
    let worktree = format!("{cwd}-729");
    let (id1, id2) = ("aaaaaaaa-bbbb-cccc-dddd-000000000001", "aaaaaaaa-bbbb-cccc-dddd-000000000002");
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id1);
    gravar_transcript(&b.raiz().join("projetos"), &worktree, id2);
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 2 && a.projetos.contains_key(&worktree)).await;
    b.app.atualizar_entradas();
    assert!(b.app.entradas.iter().all(|e| e.projeto == cwd));
    assert_eq!(b.app.entradas.iter().filter(|e| !e.grupo.is_empty()).map(|e| e.grupo.as_str()).collect::<Vec<_>>(), vec!["projeto"]);
    assert!(b.app.entradas.iter().any(|e| e.chave == id2 && e.meta.contains("projeto-729")));
    let sessoes_visiveis = |a: &App| fileiras(a).iter().filter(|f| matches!(f, Fileira::Sessao(_))).count();
    assert_eq!(sessoes_visiveis(&b.app), 2);

    // ← numa sessão recolhe o grupo dela e leva o destaque ao cabeçalho.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = id2.into();
    b.app.tecla(tecla(KeyCode::Left));
    assert!(b.app.recolhidos.contains(&cwd));
    assert_eq!(b.app.lista_destaque, format!("#{cwd}"));
    assert_eq!(sessoes_visiveis(&b.app), 0);
    let prefs = std::fs::read_to_string(b.raiz().join("preferencias.json")).unwrap();
    assert!(prefs.contains(&cwd), "{prefs}");
    assert_eq!(rats_claude::preferencias::ler(&b.raiz().join("preferencias.json")).recolhidos, vec![cwd.clone()]);

    // Enter no cabeçalho abre de novo.
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.recolhidos.is_empty());
    assert_eq!(sessoes_visiveis(&b.app), 2);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn grupo_mostra_seis_sessoes_e_a_linha_de_ver_todas() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let ids: Vec<String> = (1..=9).map(|n| format!("aaaaaaaa-bbbb-cccc-dddd-00000000005{n}")).collect();
    for id in &ids {
        gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    }
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 9).await;
    b.app.atualizar_entradas();
    let sessoes = |a: &App| fileiras(a).iter().filter(|f| matches!(f, Fileira::Sessao(_))).count();
    let mais = |a: &App| fileiras(a).iter().find_map(|f| match f {
        Fileira::Mais { escondidas, .. } => Some(*escondidas),
        _ => None,
    });
    let ver_todas = format!("*{cwd}");
    assert_eq!((sessoes(&b.app), mais(&b.app)), (6, Some(3)));
    assert_eq!(fileiras(&b.app).last().map(|f| f.chave(&b.app)), Some(ver_todas.clone()));

    // A linha aparece na tela com quantas ficaram de fora.
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 80)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("… mais 3 sessões"));

    // Enter nela mostra o grupo inteiro, e a linha passa a voltar ao corte.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = ver_todas.clone();
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!((sessoes(&b.app), mais(&b.app)), (9, Some(0)));
    assert_eq!(b.app.lista_destaque, ver_todas);
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!((sessoes(&b.app), mais(&b.app)), (6, Some(3)));

    // A pesquisa acha também as que o corte escondeu.
    let visiveis: Vec<String> = fileiras(&b.app).iter().filter(|f| matches!(f, Fileira::Sessao(_))).map(|f| f.chave(&b.app)).collect();
    let escondida = ids.iter().find(|id| !visiveis.contains(id)).unwrap().clone();
    b.app.busca.inserir("antiga");
    assert_eq!((sessoes(&b.app), mais(&b.app)), (9, None));

    // Destacada pela pesquisa, a sessão escondida deixa o destaque na linha de ver todas do grupo
    // quando a pesquisa acaba, e não na sessão aberta nem em outro grupo.
    b.app.lista_destaque = escondida;
    b.app.busca.limpar();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert_eq!(b.app.lista_destaque, ver_todas);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn reabertas_ao_iniciar_nao_seguram_lugar_no_grupo() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let ids: Vec<String> = (1..=9).map(|n| format!("aaaaaaaa-bbbb-cccc-dddd-00000000006{n}")).collect();
    let (x, y) = ("aaaaaaaa-bbbb-cccc-dddd-000000000071", "aaaaaaaa-bbbb-cccc-dddd-000000000072");
    gravar_transcript(&b.raiz().join("projetos"), &cwd, x);
    gravar_transcript(&b.raiz().join("projetos"), &cwd, y);
    // Nove sessões paradas há três dias, todas abertas da última vez que o app rodou.
    let tres_dias = std::time::SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
    for (n, id) in ids.iter().enumerate() {
        gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
        let arquivo = b.raiz().join("projetos").join(rats_claude::sessoes::sanitizar_caminho(&cwd)).join(format!("{id}.jsonl"));
        // Um minuto mais velha a cada uma: a última é a mais antiga.
        let quando = tres_dias - Duration::from_secs(60 * n as u64);
        std::fs::File::options().write(true).open(arquivo).unwrap().set_modified(quando).unwrap();
    }
    let abertas: Vec<(&str, &str)> = ids.iter().map(|id| (id.as_str(), cwd.as_str())).collect();
    guardar_abertas(&b, &abertas, Some(&ids[0]));
    // A última está viva em outro terminal, com um status que a lista não conhece.
    let registro = format!(r#"{{"pid":{},"sessionId":"{}","cwd":"{cwd}","status":"outro","statusUpdatedAt":1}}"#, std::process::id(), ids[8]);
    std::fs::write(b.raiz().join("registro").join("1.json"), registro).unwrap();
    b.app.iniciar();
    // Antes de a lista do disco chegar, as reabertas estão só no app, sem atividade.
    b.app.atualizar_entradas();
    assert_eq!(b.app.entradas.iter().filter(|e| ids.contains(&e.chave)).count(), 9);
    b.ate(|a| a.em_disco.len() == 11).await;
    b.app.atualizar_entradas();
    // Sem processo, nenhuma aparece como terminada nem com a hora em que o app abriu (o
    // transcript de teste acaba no meio do turno, e por isso elas ficam interrompidas).
    assert!(b.app.entradas.iter().filter(|e| ids[..8].contains(&e.chave)).all(|e| e.estado.as_deref() == Some("interrompida") && !e.meta.starts_with("agora")));
    // O grupo fica cortado como se elas não estivessem abertas, e a da tela e a viva em outro
    // terminal continuam nele.
    let visiveis: Vec<String> = fileiras(&b.app).iter().filter(|f| matches!(f, Fileira::Sessao(_))).map(|f| f.chave(&b.app)).collect();
    assert_eq!(visiveis.len(), 6);
    assert!(visiveis.contains(&ids[0]) && visiveis.contains(&ids[8]));

    // Dentro do app, abrir continua contando: fechar a sessão da tela volta para a aberta antes
    // dela, e não para a primeira reaberta.
    tokio::time::sleep(Duration::from_millis(5)).await;
    b.app.escolher_fileira(x);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    b.app.escolher_fileira(y);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    let chave_y = b.app.ativa.clone();
    b.app.fechar(&chave_y);
    assert_eq!(b.sessao().session_id.as_deref(), Some(x));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn environment_do_app_do_claude_da_nome_ao_grupo() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    // Um environment local na pasta do projeto, como o app do Claude grava; o de SSH fica de fora.
    let presets = serde_json::json!({"byAccount": {"conta": {"presets": [
        {"id": "1", "name": "Meu Env", "color": "orange", "createdAt": 1, "target": {"kind": "local", "cwd": cwd}},
        {"id": "2", "name": "Devbox", "color": "red", "createdAt": 2, "target": {"kind": "ssh", "host": "devbox"}},
    ]}}});
    std::fs::write(b.raiz().join("ccd-session-presets.json"), presets.to_string()).unwrap();
    let worktree = format!("{cwd}-729");
    let (id1, id2) = ("aaaaaaaa-bbbb-cccc-dddd-000000000031", "aaaaaaaa-bbbb-cccc-dddd-000000000032");
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id1);
    gravar_transcript(&b.raiz().join("projetos"), &worktree, id2);
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 2 && a.projetos.contains_key(&worktree) && !a.rotulos.is_empty()).await;
    b.app.atualizar_entradas();
    // O worktree entra no grupo do projeto, e o grupo leva o nome do environment.
    assert!(b.app.entradas.iter().all(|e| e.projeto == cwd && e.environment == "Meu Env" && e.cor == "orange"));
    assert_eq!(b.app.entradas.iter().filter(|e| !e.grupo.is_empty()).map(|e| e.grupo.as_str()).collect::<Vec<_>>(), vec!["Meu Env"]);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("● Meu Env") && !tela.contains("Devbox"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn environment_novo_no_seletor_da_nome_ao_grupo_e_e_maiusculo_apaga() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let id = "aaaaaaaa-bbbb-cccc-dddd-000000000041";
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 1 && a.pastas_que_existem.contains(&cwd)).await;
    b.app.atualizar_entradas();
    // ^n e ↓ até a última linha, a do environment novo: Enter troca a caixa pela dele, com a
    // pasta do projeto da sessão aberta já no campo.
    b.app.tecla(ctrl('n'));
    for _ in 0..=b.app.pastas.itens.len() {
        b.app.tecla(tecla(KeyCode::Down));
    }
    assert!(b.app.pastas.na_linha_env());
    assert!(desenhar_tela(&mut b.app, 160, 50).contains("+ novo environment"));
    b.app.tecla(tecla(KeyCode::Enter));
    let casa = std::env::var("HOME").unwrap_or_default();
    let curta = rats_claude::pastas::completar(&cwd, &casa).trim_end_matches('/').to_string();
    assert_eq!(b.app.pastas.env.as_ref().map(|f| f.pasta.texto.clone()), Some(curta));
    assert!(b.app.pastas_visivel());
    // Sem nome, não cria.
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(toasts(&b.app).contains("o environment precisa de um nome"), "{}", toasts(&b.app));
    assert!(b.app.pastas.env.is_some());
    b.digitar("Meu Env");
    // ↓↓ vai à cor; → e o clique passam à seguinte.
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Down));
    let cor0 = b.app.pastas.env.as_ref().unwrap().cor;
    b.app.tecla(tecla(KeyCode::Right));
    b.app.tecla(tecla(KeyCode::Left));
    b.app.tecla(tecla(KeyCode::Left));
    let tela = desenhar_tela(&mut b.app, 160, 50);
    assert!(tela.contains("ENVIRONMENT") && tela.contains("Meu Env") && !tela.contains("a sessão nova abre em"), "{tela}");
    let r = b.app.alvos.iter().find(|(_, a)| *a == Alvo::CampoEnv(environment_novo::CampoEnv::Cor)).map(|(r, _)| *r).unwrap();
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x, row: r.y, modifiers: KeyModifiers::NONE });
    let cor = b.app.pastas.env.as_ref().unwrap().cor;
    assert_eq!(cor, cor0);
    let (nome_cor, _) = rats_claude::environments::CORES[cor];
    // Um clique na caixa, fora dos campos (no título), não a fecha.
    let caixa = b.app.alvos.iter().find(|(_, a)| *a == Alvo::CaixaEnv).map(|(r, _)| *r).expect("a caixa");
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: caixa.x + 3, row: caixa.y + 1, modifiers: KeyModifiers::NONE });
    assert!(b.app.pastas_visivel() && b.app.pastas.env.as_ref().unwrap().nome.texto == "Meu Env");
    // O botão de criar: o projeto da pasta vem em segundo plano, e a caixa fecha quando chega.
    desenhar_tela(&mut b.app, 160, 50);
    let r = b.app.alvos.iter().find(|(_, a)| *a == Alvo::CriarEnv).map(|(r, _)| *r).expect("o botão de criar");
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x, row: r.y, modifiers: KeyModifiers::NONE });
    assert!(b.app.pastas.env.as_ref().is_some_and(|f| f.pedido.is_some()));
    // Enquanto ela roda, os campos esperam: o que se digitasse não entraria na criação.
    b.app.tecla(tecla(KeyCode::Char('x')));
    assert!(toasts(&b.app).contains("Ainda criando o environment"), "{}", toasts(&b.app));
    assert_eq!(b.app.pastas.env.as_ref().map(|f| f.nome.texto.as_str()), Some("Meu Env"));
    b.ate(|a| !a.pastas_visivel()).await;
    // Gravado no arquivo do rtc, e já no grupo, sem esperar a lista.
    let guardados = rats_claude::environments::ler_do_rtc(&b.raiz().join("environments.json"));
    assert_eq!(guardados.iter().map(|e| (e.nome.as_str(), e.cwd.as_str(), e.cor.as_str())).collect::<Vec<_>>(), vec![("Meu Env", cwd.as_str(), nome_cor)]);
    assert!(b.app.entradas.iter().all(|e| e.environment == "Meu Env" && e.cor == nome_cor));
    assert!(desenhar_tela(&mut b.app, 160, 50).contains("● Meu Env"));
    // A lista pedida antes de criar chega sem ele: os rótulos de agora ficam.
    b.app.receber(Msg::Lista {
        em_disco: b.app.em_disco.clone(),
        registro: HashMap::new(),
        projetos: b.app.projetos.clone(),
        existem: b.app.pastas_que_existem.clone(),
        rotulos: HashMap::new(),
        ids: vec![],
        da_pesquisa: HashSet::new(),
        codigos: vec![],
        versao_envs: 0,
    });
    b.app.atualizar_entradas();
    assert!(b.app.entradas.iter().all(|e| e.environment == "Meu Env"));
    // A lista nova, que relê o arquivo, também o traz.
    b.ate(|a| !a.lista_em_voo.load(Ordering::SeqCst)).await;
    b.app.agendar_lista();
    let versao = b.app.versao_envs;
    b.ate(|a| !a.lista_em_voo.load(Ordering::SeqCst)).await;
    b.ate(|a| a.rotulos.get(&a.cwd).is_some_and(|r| r.do_rtc && r.nome == "Meu Env") && a.versao_envs == versao).await;
    // O projeto já tem um: o e da lista abre a caixa, e ela recusa outro.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = id.into();
    b.app.tecla(tecla(KeyCode::Char('e')));
    assert!(b.app.pastas.env.is_some());
    b.digitar("Outro");
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| toasts(a).contains("já tem o environment Meu Env")).await;
    assert!(b.app.pastas.env.as_ref().is_some_and(|f| f.pedido.is_none()));
    assert_eq!(rats_claude::environments::ler_do_rtc(&b.raiz().join("environments.json")).len(), 1);
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(!b.app.pastas_visivel());
    // E apaga, só no segundo.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = id.into();
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    assert!(toasts(&b.app).contains("E de novo apaga o environment Meu Env"), "{}", toasts(&b.app));
    assert_eq!(rats_claude::environments::ler_do_rtc(&b.raiz().join("environments.json")).len(), 1);
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    // A gravação roda em segundo plano.
    b.ate(|a| toasts(a).contains("Environment Meu Env apagado")).await;
    assert!(rats_claude::environments::ler_do_rtc(&b.raiz().join("environments.json")).is_empty());
    assert!(b.app.entradas.iter().all(|e| e.environment.is_empty()));
    // O segundo E só vale para o environment do aviso: trocado no meio (por outra janela), ele
    // avisa de novo, e não apaga.
    let rotulo = |nome: &str, cwd: &str| environments::Rotulo { nome: nome.into(), cor: "red".into(), cwd: cwd.into(), do_rtc: true, ..Default::default() };
    b.app.rotulos.insert(cwd.clone(), rotulo("Outro", "/outra/pasta"));
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    b.app.rotulos.insert(cwd.clone(), rotulo("Velho", &cwd));
    b.app.toasts.clear();
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    assert!(toasts(&b.app).contains("E de novo apaga o environment Velho"), "{}", toasts(&b.app));
    // Com a lista velha (outra janela já apagou), o E não diz que apagou o que não estava lá.
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    b.ate(|a| toasts(a).contains("O environment Velho já não estava no arquivo")).await;
    assert!(!toasts(&b.app).contains("Environment Velho apagado"));
    assert!(!b.app.rotulos.contains_key(&cwd));
    b.app.encerrar_tudo().await;
}

/// Os argumentos de cada processo que o app abriu: o que vai do ``ARGS`` ao ``CWD`` seguinte no
/// log (o prompt de sistema tem mais de uma linha).
fn argumentos_no_log(b: &Banco) -> Vec<String> {
    let log = format!("\n{}", b.log());
    log.split("\nARGS ").skip(1).map(|a| a.split("\nCWD ").next().unwrap_or_default().to_string()).collect()
}

/// Um environment do app do Claude na pasta do projeto do teste, com uma pasta extra que existe
/// e uma que não existe. Devolve a pasta extra que existe.
fn environment_com_configuracao(b: &Banco) -> String {
    let cwd = b.app.cwd.clone();
    let extra = b.raiz().join("front");
    std::fs::create_dir_all(&extra).unwrap();
    let extra = extra.to_string_lossy().into_owned();
    let presets = serde_json::json!({"byAccount": {"conta": {
        "presets": [{"id": "1", "name": "Proj", "color": "blue", "createdAt": 1,
            "target": {"kind": "local", "cwd": cwd, "additionalFolders": [extra, "/nao/existe"]},
            "settings": {"modelId": "sonnet", "effort": "low", "fastMode": true, "worktree": false}}],
        "builtIns": {"local": {"settings": {"modelId": "haiku", "effort": "high"}}}
    }}});
    std::fs::write(b.raiz().join("ccd-session-presets.json"), presets.to_string()).unwrap();
    // O modelo do environment só vale se o catálogo o conhece: o da última conexão, no cache.
    let catalogo = serde_json::json!({"commands": [], "models": [
        {"value": "default", "displayName": "Default", "supportsEffort": true},
        {"value": "sonnet", "displayName": "Sonnet 5.5", "resolvedModel": "claude-sonnet-5-5", "supportedEffortLevels": ["low", "medium", "high"]},
        {"value": "haiku", "displayName": "Haiku"},
    ]});
    rats_claude::catalogo::gravar(&rats_claude::catalogo::arquivo(&b.raiz().join("cache")), &catalogo).unwrap();
    extra
}

#[tokio::test]
async fn environment_do_app_configura_a_sessao_nova_do_projeto() {
    let mut b = Banco::novo("assinatura");
    let extra = environment_com_configuracao(&b);
    // A primeira sessão nasce antes de os environments serem lidos: o processo dela espera por
    // eles e abre uma vez só, com o modelo, o esforço e a pasta extra do environment.
    b.app.iniciar();
    assert!(b.sessao().conectando && b.sessao().esperando_environments);
    b.ate(|a| a.rotulos_lidos && conectada(a)).await;
    let args = argumentos_no_log(&b);
    assert_eq!(args.len(), 1, "{args:?}");
    assert!(args[0].contains(&format!("--add-dir {extra} ")), "{args:?}");
    assert!(args[0].contains("--model sonnet") && args[0].contains("--effort low"), "{args:?}");
    // A pasta extra que não existe (ou não responde) fica de fora; o ``fastMode`` e o
    // ``worktree`` não valem.
    let respondem = pastas_que_respondem(&[extra.clone(), "/nao/existe".into(), extra.clone()]);
    assert_eq!(respondem, HashSet::from([extra.clone()]));
    assert!(!args.iter().any(|a| a.contains("/nao/existe") || a.contains("fast")), "{args:?}");
    let s = b.sessao();
    assert_eq!((s.modelo.as_deref(), s.esforco.as_deref(), s.pastas_extras.clone()), (Some("sonnet"), Some("low"), vec![extra.clone()]));
    assert!(s.worktree && !s.modelo_escolhido && !s.environment_pendente && !s.esperando_environments);
    assert!(s.liberado(), "o processo passou pela trava de cobrança");
    // O F2 guarda o Haiku para as sessões novas, e avisa que as do projeto seguem o environment.
    b.app.tecla(tecla(KeyCode::F(2)));
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.modelo_inicial.as_deref(), Some("haiku"));
    assert!(toasts(&b.app).contains("as novas deste projeto seguem o modelo e o esforço do environment"), "{}", toasts(&b.app));
    // Com os environments lidos, a sessão nova já nasce com a configuração, num processo só.
    b.app.nova_sessao(None, None, false, true);
    assert_eq!((b.sessao().modelo.as_deref(), b.sessao().esforco.as_deref()), (Some("sonnet"), Some("low")));
    b.ate(conectada).await;
    let args = argumentos_no_log(&b);
    assert_eq!(args.len(), 2, "{args:?}");
    assert!(args[1].contains(&format!("--add-dir {extra} ")) && args[1].contains("--model sonnet"), "{args:?}");
    // Numa pasta sem environment, a sessão intocada vai para o modelo guardado pelo F2.
    let outra = b.raiz().join("outra");
    std::fs::create_dir_all(&outra).unwrap();
    let chave = b.app.nova_sessao_em(outra.to_string_lossy().into_owned());
    assert_eq!(b.app.ativa, chave);
    assert_eq!((b.sessao().modelo.as_deref(), b.sessao().esforco.as_deref()), (Some("haiku"), None));
    b.ate(|a| conectada(a) && a.ativa().unwrap().pastas_extras.is_empty()).await;
    assert!(!argumentos_no_log(&b).last().unwrap().contains("--add-dir"));
    // A escolha da pessoa fica, mesmo quando a sessão volta para a pasta do environment.
    b.enviar("/model default");
    assert!(b.sessao().modelo_escolhido);
    b.app.nova_sessao_em(b.app.cfg.cwd.clone());
    assert_eq!(b.sessao().modelo, None);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn mensagem_antes_dos_environments_espera_o_processo_com_as_pastas_extras() {
    let mut b = Banco::novo("assinatura");
    let extra = environment_com_configuracao(&b);
    b.app.iniciar();
    // Escrita antes de os environments chegarem: a mensagem espera na fila, e o processo abre
    // uma vez só, com o environment, e passa pela trava antes de ela sair.
    b.enviar("logo de cara");
    assert!(!b.app.rotulos_lidos && b.sessao().conexao.is_none());
    b.ate(turnos(1)).await;
    let args = argumentos_no_log(&b);
    assert_eq!(args.len(), 1, "{args:?}");
    assert!(args[0].contains(&format!("--add-dir {extra} ")) && args[0].contains("--model sonnet"), "{args:?}");
    let log = b.log();
    assert!(log.find(r#""subtype":"initialize""#).unwrap() < log.find("logo de cara").unwrap());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn subpasta_do_projeto_espera_o_projeto_dela_para_abrir() {
    let mut b = Banco::novo("assinatura");
    let extra = environment_com_configuracao(&b);
    // O projeto é um repositório: a subpasta é dele, e só o git diz isso.
    let projeto = PathBuf::from(&b.app.cwd);
    git(&projeto, &["init", "-q"]);
    let sub = projeto.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    let sub = sub.to_string_lossy().into_owned();
    b.app.iniciar();
    b.ate(|a| a.rotulos_lidos && conectada(a)).await;
    // Com os environments já lidos, a pasta que o mapa não tem espera o projeto dela.
    assert!(!b.app.projetos.contains_key(&sub));
    b.app.nova_sessao(None, Some(sub.clone()), false, true);
    assert!(b.sessao().esperando_environments && b.sessao().environment_pendente);
    b.ate(conectada).await;
    let s = b.sessao();
    assert_eq!((s.cwd.as_str(), s.modelo.as_deref(), s.pastas_extras.clone()), (sub.as_str(), Some("sonnet"), vec![extra.clone()]));
    assert!(argumentos_no_log(&b).last().unwrap().contains(&format!("--add-dir {extra} ")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sem_os_environments_o_processo_abre_assim_mesmo() {
    let mut b = Banco::novo("assinatura");
    environment_com_configuracao(&b);
    b.app.iniciar();
    let chave = b.app.ativa.clone();
    assert!(b.sessao().esperando_environments);
    // O prazo de outra espera não vale para esta.
    let geracao = b.sessao().geracao;
    b.app.receber(Msg::PrazoEnvironments { chave: chave.clone(), geracao: geracao - 1 });
    assert!(b.sessao().esperando_environments);
    // O prazo passou: o processo abre sem o environment, com um aviso.
    b.app.receber(Msg::PrazoEnvironments { chave: chave.clone(), geracao });
    assert!(!b.sessao().esperando_environments && !b.sessao().environment_pendente);
    b.ate(|a| a.rotulos_lidos && conectada(a)).await;
    assert!(b.avisos_no_chat().iter().any(|t| t.starts_with("os environments demoraram")), "{:?}", b.avisos_no_chat());
    let args = argumentos_no_log(&b);
    assert_eq!(args.len(), 1, "{args:?}");
    assert!(!args[0].contains("--add-dir") && !args[0].contains("--model"), "{args:?}");
    // Os environments que chegam depois não trocam o modelo que o processo recebeu.
    assert_eq!(b.sessao().modelo, None);
    // A leitura que falhou também solta quem esperava.
    b.app.rotulos_lidos = false;
    b.app.nova_sessao(None, None, false, true);
    assert!(b.sessao().esperando_environments);
    b.app.environments_em_voo = Some((99, std::time::Instant::now()));
    b.app.environments_lidos(None, b.app.versao_envs, 99);
    assert!(b.avisos_no_chat().iter().any(|t| t.starts_with("não consegui ler os environments")), "{:?}", b.avisos_no_chat());
    b.ate(conectada).await;
    // A raiz (``/``) não tem projeto, e não espera por um.
    b.app.rotulos_lidos = true;
    b.app.nova_sessao(None, Some("/".into()), false, true);
    assert!(!b.sessao().esperando_environments && b.sessao().conectando);
    b.ate(conectada).await;
    // Com a leitura presa depois do prazo, as próximas sessões não esperam por ela, até alguma
    // leitura terminar.
    b.app.rotulos_lidos = false;
    b.app.environments_pedido += 1;
    let presa = b.app.environments_pedido;
    b.app.environments_em_voo = Some((presa, std::time::Instant::now()));
    b.app.nova_sessao(None, None, false, true);
    let (chave, geracao) = (b.app.ativa.clone(), b.sessao().geracao);
    b.app.receber(Msg::PrazoEnvironments { chave, geracao });
    assert!(b.app.environments_presos);
    b.app.nova_sessao(None, None, false, true);
    assert!(!b.sessao().esperando_environments && b.sessao().conectando);
    assert!(b.avisos_no_chat().iter().any(|t| t.starts_with("a leitura dos environments está presa")), "{:?}", b.avisos_no_chat());
    // A resposta atrasada de uma leitura que já não vale é ignorada; a da que vale solta tudo.
    b.app.environments_em_voo = Some((presa + 1, std::time::Instant::now()));
    b.app.environments_lidos(Some((HashMap::new(), HashMap::new())), b.app.versao_envs, presa);
    assert!(b.app.environments_presos && !b.app.rotulos_lidos);
    b.app.environments_lidos(Some((HashMap::new(), HashMap::new())), b.app.versao_envs, presa + 1);
    assert!(!b.app.environments_presos && b.app.rotulos_lidos);
    b.ate(conectada).await;
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn modelo_do_environment_so_vale_se_o_catalogo_o_conhece() {
    let mut b = Banco::novo("assinatura");
    environment_com_configuracao(&b);
    b.app.iniciar();
    b.ate(|a| a.rotulos_lidos && conectada(a)).await;
    // O catálogo da conta, com o id completo de cada modelo (o do Claude Code de mentira não tem).
    let catalogo = serde_json::json!({"models": [
        {"value": "default", "displayName": "Default", "supportsEffort": true},
        {"value": "sonnet", "displayName": "Sonnet 5.5", "resolvedModel": "claude-sonnet-5-5", "supportedEffortLevels": ["low", "medium", "high"]},
        {"value": "haiku", "displayName": "Haiku", "resolvedModel": "claude-haiku-5-5"},
    ]});
    b.app.modelos = ler_modelos(Some(&catalogo));
    let projeto = b.app.cwd.clone();
    let com_modelo = |modelo: &str, b: &mut Banco| {
        let r = b.app.rotulos.get_mut(&projeto).unwrap();
        r.config.modelo = Some(modelo.into());
        r.config.esforco = (modelo == "opus[1m]").then(|| "low".to_string());
        b.app.nova_sessao(None, None, false, false);
        (b.sessao().modelo.clone(), b.sessao().esforco.clone())
    };
    // Pelo id completo, ele vai pelo nome do catálogo, e o esforço do F2 não vai junto.
    b.app.esforco_inicial = Some("max".into());
    assert_eq!(com_modelo("claude-sonnet-5-5", &mut b), (Some("sonnet".into()), None));
    // O ``default`` é o padrão do Claude Code, sem ``--model``.
    assert_eq!(com_modelo("default", &mut b), (None, None));
    // Fora do catálogo, vale o par do F2: o esforço do environment vai junto com o modelo dele.
    b.app.modelo_inicial = Some("haiku".into());
    assert_eq!(com_modelo("opus[1m]", &mut b), (Some("haiku".into()), Some("max".into())));
    // A lista de reserva, de antes de o rtc ver a conta, não conta como catálogo.
    b.app.modelos_da_conta = false;
    assert_eq!(com_modelo("sonnet", &mut b), (Some("haiku".into()), Some("max".into())));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn apagar_o_environment_do_rtc_nao_tira_a_configuracao_do_app() {
    let mut b = Banco::novo("assinatura");
    let extra = environment_com_configuracao(&b);
    let projeto = b.app.cwd.clone();
    // Um environment do rtc mais antigo dá o nome ao grupo; a configuração é a do app.
    let do_rtc = serde_json::json!({"environments": [{"nome": "Meu", "cor": "red", "cwd": projeto, "criado_ms": 0}]});
    std::fs::write(b.raiz().join("environments.json"), do_rtc.to_string()).unwrap();
    b.app.iniciar();
    b.ate(|a| a.rotulos_lidos && conectada(a)).await;
    let r = b.app.rotulos[&projeto].clone();
    assert_eq!((r.nome.as_str(), r.do_rtc, r.config.pastas_extras.clone()), ("Meu", true, vec![extra.clone()]));
    // O ``E`` apagou o do rtc: até os environments serem lidos de novo, quem abre espera.
    std::fs::write(b.raiz().join("environments.json"), r#"{"environments": []}"#).unwrap();
    b.app.concluir_apagar_environment(projeto.clone(), r, Ok(true));
    assert!(!b.app.rotulos_lidos);
    b.app.nova_sessao(None, None, false, true);
    assert!(b.sessao().esperando_environments);
    b.ate(conectada).await;
    assert_eq!(b.app.rotulos[&projeto].nome, "Proj");
    assert!(argumentos_no_log(&b).last().unwrap().contains(&format!("--add-dir {extra} ")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sessao_retomada_ganha_as_pastas_extras_e_fica_com_o_modelo_dela() {
    let mut b = Banco::novo("assinatura");
    let extra = environment_com_configuracao(&b);
    let id = "aaaaaaaa-bbbb-cccc-dddd-000000000077";
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.rotulos_lidos && a.em_disco.iter().any(|i| i.session_id == id)).await;
    b.app.atualizar_entradas();
    b.app.escolher_fileira(id);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    assert_eq!(b.sessao().modelo, None);
    b.enviar("continua");
    b.ate(turnos(1)).await;
    let args = argumentos_no_log(&b);
    let retomada = args.iter().find(|a| a.contains(&format!("--resume={id}"))).expect("sem o --resume");
    assert!(retomada.contains(&format!("--add-dir {extra} ")), "{retomada}");
    assert!(!retomada.contains("--model"), "{retomada}");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn environment_do_app_do_claude_nao_se_apaga_nem_se_repete_no_rtc() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let presets = serde_json::json!({"byAccount": {"conta": {"presets": [
        {"id": "1", "name": "Do App", "color": "blue", "createdAt": 1, "target": {"kind": "local", "cwd": cwd}},
    ]}}});
    std::fs::write(b.raiz().join("ccd-session-presets.json"), presets.to_string()).unwrap();
    let id = "aaaaaaaa-bbbb-cccc-dddd-000000000042";
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 1 && !a.rotulos.is_empty() && a.pastas_que_existem.contains(&cwd)).await;
    b.app.atualizar_entradas();
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = id.into();
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    b.app.tecla(KeyEvent::new(KeyCode::Char('E'), KeyModifiers::SHIFT));
    assert!(toasts(&b.app).contains("O environment Do App é do app do Claude"), "{}", toasts(&b.app));
    assert!(b.app.entradas.iter().all(|e| e.environment == "Do App"));
    // A caixa começa numa cor que nenhum grupo usa, e recusa o projeto que já tem um.
    b.app.tecla(tecla(KeyCode::Char('e')));
    let cor = b.app.pastas.env.as_ref().unwrap().cor;
    assert_ne!(rats_claude::environments::CORES[cor].0, "blue");
    b.app.colar("Novo\n".into());
    assert_eq!(b.app.pastas.env.as_ref().unwrap().nome.texto, "Novo");
    // O ctrl+v (o da janela) lê a área de transferência e cola no campo, numa linha.
    b.app.tecla(ctrl('v'));
    b.ate(|a| a.pastas.env.as_ref().unwrap().nome.texto == "Novocolado em duas linhas").await;
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| toasts(a).contains("já tem o environment Do App")).await;
    // O Enter confirma: com a caixa fechada (Esc) e outra aberta antes da resposta, a resposta
    // vira aviso e não mexe na caixa nova.
    b.app.toasts.clear();
    b.app.tecla(tecla(KeyCode::Enter));
    b.app.tecla(tecla(KeyCode::Esc));
    b.app.abrir_novo_environment(None);
    b.digitar("Novo");
    b.ate(|a| toasts(a).contains("já tem o environment Do App")).await;
    assert!(b.app.pastas_visivel() && b.app.pastas.env.as_ref().is_some_and(|f| f.pedido.is_none() && f.nome.texto == "Novo"));
    assert!(rats_claude::environments::ler_do_rtc(&b.raiz().join("environments.json")).is_empty());
    // A pasta que não existe.
    b.app.tecla(tecla(KeyCode::Tab));
    b.app.tecla(ctrl('u'));
    b.digitar("/nao/existe");
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(toasts(&b.app).contains("a pasta /nao/existe não existe"), "{}", toasts(&b.app));
    // Do texto colado de várias linhas, a pasta é a primeira com algo.
    b.app.tecla(ctrl('u'));
    b.app.colar(format!("\n  {cwd}\nls\n"));
    assert_eq!(b.app.pastas.env.as_ref().unwrap().pasta.texto, cwd);
    // O Tab completa a pasta e, com o / no fim, desce para dentro dela (ao lado há a "projetos").
    std::fs::create_dir(format!("{cwd}/sub")).unwrap();
    let casa = std::env::var("HOME").unwrap_or_default();
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.pastas.env.as_ref().unwrap().pasta.texto, rats_claude::pastas::completar(&cwd, &casa));
    b.app.tecla(tecla(KeyCode::Tab));
    assert_eq!(b.app.pastas.env.as_ref().unwrap().pasta.texto, rats_claude::pastas::completar(&format!("{cwd}/sub"), &casa));
    // Na raiz também: o Tab no / desce para uma pasta dela.
    b.app.tecla(ctrl('u'));
    b.digitar("/");
    b.app.tecla(tecla(KeyCode::Tab));
    let pasta = b.app.pastas.env.as_ref().unwrap().pasta.texto.clone();
    assert!(pasta.len() > 1 && pasta.ends_with('/'), "{pasta}");
    // A cor não recebe texto colado, e avisa.
    b.app.tecla(tecla(KeyCode::Down));
    b.app.colar("texto".into());
    assert!(toasts(&b.app).contains("A cor não recebe texto"), "{}", toasts(&b.app));
    b.app.tecla(tecla(KeyCode::Up));
    b.app.tecla(tecla(KeyCode::Esc));
    // O ctrl+v que chega depois de a caixa fechar e outra abrir não entra na nova.
    b.app.abrir_novo_environment(None);
    b.app.tecla(ctrl('v'));
    b.app.tecla(tecla(KeyCode::Esc));
    b.app.abrir_novo_environment(None);
    b.ate(|a| toasts(a).contains("ficou de fora")).await;
    assert_eq!(b.app.pastas.env.as_ref().map(|f| f.nome.texto.as_str()), Some(""));
    b.app.tecla(tecla(KeyCode::Esc));
    // O e numa linha sem pasta de projeto avisa, e não abre a caixa com outro projeto.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = "+".into();
    b.app.tecla(tecla(KeyCode::Char('e')));
    assert!(toasts(&b.app).contains("Este grupo não tem uma pasta de projeto"), "{}", toasts(&b.app));
    assert!(!b.app.pastas_visivel());
    // ctrl+e na lista não abre nada.
    b.app.lista_destaque = id.into();
    b.app.tecla(ctrl('e'));
    assert!(!b.app.pastas_visivel());
    // No ^n, um filtro sem pasta: Enter avisa, e não abre a caixa.
    b.app.tecla(ctrl('n'));
    b.digitar("zzzz");
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(toasts(&b.app).contains("nenhuma pasta com esse nome"), "{}", toasts(&b.app));
    assert!(b.app.pastas.env.is_none() && b.app.pastas_visivel());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn pesquisa_filtra_a_lista_e_abre_a_primeira() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let worktree = format!("{cwd}-729");
    let (id1, id2) = ("aaaaaaaa-bbbb-cccc-dddd-000000000011", "aaaaaaaa-bbbb-cccc-dddd-000000000012");
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id1);
    gravar_transcript(&b.raiz().join("projetos"), &worktree, id2);
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 2 && a.projetos.contains_key(&worktree)).await;
    b.app.atualizar_entradas();
    let sessoes = |a: &App| fileiras(a).iter().filter(|f| matches!(f, Fileira::Sessao(_))).map(|f| f.chave(a)).collect::<Vec<_>>();
    assert!(matches!(fileiras(&b.app)[1], Fileira::Busca));
    // A lateral, como texto: a coluna das sessões, linha a linha.
    let lateral = |a: &mut App| {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
        t.draw(|f| desenho::desenhar(f, a)).unwrap();
        let buf = t.backend().buffer().clone();
        (0..40u16).map(|y| (0..34u16).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>()
    };
    let tela = lateral(&mut b.app);
    let i = tela.iter().position(|l| l.contains("+ nova sessão")).expect("nova sessão");
    assert!(tela[i + 1].contains("/ pesquisar"), "{tela:#?}");

    // / na lista leva à pesquisa; o texto filtra pela pasta da linha de baixo, sem acento.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = id1.into();
    b.app.tecla(tecla(KeyCode::Char('/')));
    assert_eq!(b.app.foco, Foco::Busca);
    for c in "729".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    assert_eq!(sessoes(&b.app), vec![id2.to_string()]);
    let tela = lateral(&mut b.app);
    assert!(tela.iter().any(|l| l.contains("/ 729")), "{tela:#?}");
    // Um grupo recolhido abre na pesquisa.
    b.app.recolher_grupo(&cwd, Some(true));
    assert_eq!(sessoes(&b.app), vec![id2.to_string()]);
    b.app.recolher_grupo(&cwd, Some(false));
    // Nada encontrado: só a linha de aviso.
    b.app.tecla(tecla(KeyCode::Char('x')));
    assert!(sessoes(&b.app).is_empty());
    assert!(matches!(fileiras(&b.app).last(), Some(Fileira::Vazia)));
    // Esc apaga o texto, e a lista volta inteira; outro Esc volta à lista.
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(b.app.busca.vazio());
    assert_eq!(sessoes(&b.app).len(), 2);
    b.app.tecla(tecla(KeyCode::Esc));
    assert_eq!(b.app.foco, Foco::Sessoes);

    // Na linha da pesquisa, digitar já pesquisa; Enter abre a primeira encontrada.
    b.app.lista_destaque = "?".into();
    for c in "PERGUNTA 729".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    assert_eq!(b.app.busca.texto, "PERGUNTA 729");
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| a.ativa().is_some_and(|s| s.session_id.as_deref() == Some(id2))).await;
    assert_eq!(b.app.lista_destaque, id2);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn pesquisa_acha_pelo_codigo_a_sessao_antiga() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let pasta = b.raiz().join("projetos");
    // As recentes enchem a lista; a antiga, de outro projeto, fica de fora dela.
    for n in 0..LIMITE_LISTA {
        gravar_transcript(&pasta, &cwd, &format!("aaaaaaaa-bbbb-cccc-dddd-{n:012}"));
    }
    let antiga = "95cef2ff-9540-4c55-9faf-512841dbcffe";
    let velho = format!("{cwd}-velho");
    gravar_transcript(&pasta, &velho, antiga);
    let arquivo = std::fs::File::options().write(true).open(pasta.join(rats_claude::sessoes::sanitizar_caminho(&velho)).join(format!("{antiga}.jsonl")));
    arquivo.unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000)).unwrap();
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == LIMITE_LISTA).await;
    assert!(!b.app.em_disco.iter().any(|i| i.session_id == antiga));
    let sessoes = |a: &App| fileiras(a).iter().filter(|f| matches!(f, Fileira::Sessao(_))).map(|f| f.chave(a)).collect::<Vec<_>>();
    let tem_antiga = |a: &App| a.em_disco.iter().any(|i| i.session_id == antiga);

    // O código copiado da conversa, colado com ctrl+v (a janela não tem o colar do terminal).
    // A cópia de um navegador traz imagem e texto: a pesquisa pega o texto.
    b.app.cfg.area_de_transferencia = Arc::new(|| (Some(vec![1, 2, 3]), None));
    b.app.cfg.texto_da_area_de_transferencia = Arc::new(|| Ok(Some(format!("  {}\n", "95cef2ff-9540-4c55-9faf-512841dbcffe"))));
    b.app.foco = Foco::Sessoes;
    b.app.tecla(tecla(KeyCode::Char('/')));
    b.app.tecla(ctrl('v'));
    b.ate(tem_antiga).await;
    assert_eq!(b.app.busca.texto, antiga);
    b.app.atualizar_entradas();
    assert_eq!(sessoes(&b.app), vec![antiga.to_string()]);
    // O projeto dela aparece na lista, mas não entra na ordem guardada dos grupos.
    assert!(!b.app.ordem_projetos.contains(&velho), "{:?}", b.app.ordem_projetos);

    // Um pedaço do código também acha (a lista de antes, que a trouxe pelo id inteiro, sai antes);
    // um pedaço curto não casa com o id de ninguém.
    b.app.busca.limpar();
    b.app.em_disco.clear();
    for c in "512841DBCF".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    b.ate(|a| tem_antiga(a) && a.codigos_recebidos == ["512841dbcf"]).await;
    b.app.atualizar_entradas();
    assert_eq!(sessoes(&b.app), vec![antiga.to_string()]);
    // Esc apaga o código, e a antiga sai da lista na hora, sem esperar a lista nova. A lista não
    // fica atrasada: um código que só saiu da pesquisa não precisa de sessão nova.
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(!tem_antiga(&b.app));
    assert_eq!(b.app.em_disco.len(), LIMITE_LISTA);
    assert!(!b.app.lista_atrasada());
    // Um pedaço curto não casa com o id de ninguém.
    for c in "cccc".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    b.app.atualizar_entradas();
    assert!(sessoes(&b.app).is_empty());
    b.app.busca.limpar();

    // Uma lista pedida com um código que sai da pesquisa antes de ela chegar não traz a antiga
    // de volta para a lista inteira.
    b.app.pesquisa_mudou();
    b.ate(|a| !a.lista_em_voo.load(Ordering::SeqCst) && !a.lista_atrasada()).await;
    for c in "95cef2ff".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    b.app.tecla(tecla(KeyCode::Esc));
    b.ate(|a| a.codigos_recebidos == ["95cef2ff"]).await;
    assert!(!tem_antiga(&b.app));
    b.ate(|a| !a.lista_atrasada()).await;

    // Colado pelo terminal, o texto vira uma linha só.
    b.app.colar("95cef2ff\nantiga".into());
    assert_eq!(b.app.busca.texto, "95cef2ff antiga");
    b.app.busca.limpar();
    // Enter logo depois do ctrl+v, antes do texto colado e da lista com o código, não abre nada:
    // avisa, e não fica guardado para abrir mais tarde.
    let ativa = b.app.ativa.clone();
    b.app.tecla(ctrl('v'));
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("aperte Enter de novo")));
    // ↓ também espera: ele levaria às linhas da lista velha.
    b.app.tecla(tecla(KeyCode::Down));
    assert_eq!(b.app.foco, Foco::Busca);
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("aperte ↓ de novo")));
    b.ate(|a| !a.lista_atrasada()).await;
    assert_eq!(b.app.ativa, ativa);
    assert_eq!(b.app.foco, Foco::Busca);
    // Com a lista em dia, Enter abre a sessão achada.
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| a.ativa().is_some_and(|s| s.session_id.as_deref() == Some(antiga))).await;
    assert_eq!(b.app.lista_destaque, antiga);

    // Aberta, ela fica na lista com o nome depois que a pesquisa acaba: na hora, e na lista nova.
    b.app.busca.limpar();
    b.app.pesquisa_mudou();
    assert!(tem_antiga(&b.app));
    // A espera é por uma lista pedida sem o código: uma pedida antes de abrir a sessão a traria
    // só pela pesquisa.
    b.app.em_disco.clear();
    b.app.pesquisa_mudou();
    b.ate(|a| !a.em_disco.is_empty() && a.codigos_recebidos.is_empty() && a.da_pesquisa.is_empty()).await;
    assert!(tem_antiga(&b.app));
    b.app.atualizar_entradas();
    let e = b.app.entradas.iter().find(|e| e.chave == antiga).expect("a aberta saiu da lista");
    assert_eq!(e.titulo, "pergunta antiga");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn enter_na_pesquisa_usa_a_lista_que_acabou_de_chegar() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let id = "1234abcd-bbbb-cccc-dddd-000000000001";
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.em_disco.iter().any(|i| i.session_id == id)).await;
    // A lista chegou, mas nenhum desenho montou as linhas dela ainda.
    assert!(b.app.entradas.is_empty());
    b.app.foco = Foco::Sessoes;
    b.app.tecla(tecla(KeyCode::Char('/')));
    for c in "1234abcd".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    // A lista com o código ainda não chegou, mas a sessão recente que o tem já está nela: Enter
    // abre sem esperar a procura no disco.
    assert!(b.app.lista_atrasada());
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(!b.app.toasts.iter().any(|t| t.texto.contains("de novo")));
    b.ate(|a| a.ativa().is_some_and(|s| s.session_id.as_deref() == Some(id))).await;

    // Um código que o id de nenhuma sessão da lista tem espera a procura no disco, mesmo com uma
    // sessão que o cita no nome: ela casa com a pesquisa, mas a sessão do código é outra.
    b.app.foco = Foco::Sessoes;
    b.app.tecla(tecla(KeyCode::Char('/')));
    b.app.busca.limpar();
    for c in "pergunta abcdef99".chars() {
        b.app.tecla(tecla(KeyCode::Char(c)));
    }
    b.app.em_disco.iter_mut().find(|i| i.session_id == id).unwrap().custom_title = Some("pergunta sobre a abcdef99".into());
    b.app.atualizar_entradas();
    assert!(fileiras(&b.app).iter().any(|f| matches!(f, Fileira::Sessao(_))));
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("Procurando o código")));
    b.ate(|a| !a.lista_atrasada()).await;

    // Esc depois do ctrl+v, antes de o texto chegar, desiste da colagem.
    b.app.foco = Foco::Sessoes;
    b.app.tecla(tecla(KeyCode::Char('/')));
    b.app.busca.limpar();
    b.app.tecla(tecla(KeyCode::Char('x')));
    b.app.tecla(ctrl('v'));
    b.app.tecla(tecla(KeyCode::Esc));
    b.ate(|a| a.colando == 0).await;
    assert!(b.app.busca.vazio());

    // ctrl+v na linha da pesquisa, com a lista em foco, cola na pesquisa.
    b.app.busca.limpar();
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = "?".into();
    b.app.tecla(ctrl('v'));
    assert_eq!(b.app.foco, Foco::Busca);
    b.ate(|a| !a.busca.vazio()).await;
    assert_eq!(b.app.busca.texto, "colado em duas linhas");

    // ctrl+u que apaga a pesquisa depois do ctrl+v também desiste da colagem, como o Esc.
    b.app.tecla(ctrl('v'));
    b.app.tecla(ctrl('u'));
    b.ate(|a| a.colando == 0).await;
    assert!(b.app.busca.vazio());

    // Sem programa que leia a área de transferência, o aviso diz o que falta, e não que ela está vazia.
    b.app.cfg.texto_da_area_de_transferencia = Arc::new(|| Err("falta o wl-paste, o xclip ou o xsel para colar".into()));
    b.app.tecla(ctrl('v'));
    b.ate(|a| a.colando == 0).await;
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("falta o wl-paste")));
    assert!(!b.app.toasts.iter().any(|t| t.texto.contains("não tem texto")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn temporarias_comecam_recolhidas() {
    let mut b = Banco::novo("assinatura");
    let tmp = rats_claude::projetos::TEMPORARIAS;
    assert!(b.app.recolhido(tmp));
    assert!(!b.app.recolhido("/x/rtc"));
    // Abrir guarda a escolha; recolher de novo volta ao padrão.
    b.app.recolher_grupo(tmp, Some(false));
    assert!(!b.app.recolhido(tmp));
    assert_eq!(rats_claude::preferencias::ler(&b.raiz().join("preferencias.json")).recolhidos, vec![tmp.to_string()]);
    b.app.recolher_grupo(tmp, None);
    assert!(b.app.recolhido(tmp));
    assert!(b.app.recolhidos.is_empty());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn f7_escolhe_a_pasta_da_sessao_nova() {
    let mut b = Banco::novo("assinatura");
    let mae = Path::new(&b.app.cwd).parent().unwrap().to_string_lossy().into_owned();
    let outro = format!("{mae}/outro-repo");
    std::fs::create_dir_all(&outro).unwrap();
    b.app.iniciar();
    b.ate(conectada).await;
    let primeira = b.app.ativa.clone();
    b.digitar("rascunho");

    // A mesma pasta não reabre nada nem perde o rascunho.
    b.app.nova_sessao_em(b.app.cwd.clone());
    assert_eq!((b.app.ativa.as_str(), b.app.editor.texto.as_str()), (primeira.as_str(), "rascunho"));
    b.app.tecla(tecla(KeyCode::F(7)));
    assert_eq!(b.app.foco, Foco::Pastas);
    // Sem filtro: a pasta do app (recente) primeiro, depois as vizinhas dela.
    assert_eq!(b.app.pastas.itens.first(), Some(&b.app.cwd));
    assert!(b.app.pastas.itens.contains(&outro), "{:?}", b.app.pastas.itens);
    b.digitar("OUTRO");
    assert_eq!(b.app.pastas.itens, vec![outro.clone()]);
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("PASTA") && tela.contains("outro-repo"));

    // A sessão vazia muda de pasta em vez de ficar para trás: o rascunho e as imagens coladas
    // continuam nela, e o processo do Claude Code reabre na pasta nova.
    let i = b.app.idx(&primeira).unwrap();
    b.app.sessoes[i].imagens.insert(1, rats_claude::anexos::preparar(&png_minimo()).unwrap());
    let geracao = b.sessao().geracao;
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(!b.app.pastas.aberto);
    assert_eq!(b.app.sessoes.len(), 1);
    assert_eq!(b.app.ativa, primeira);
    assert_eq!(b.sessao().cwd, outro);
    // O processo novo espera o projeto da pasta nova (o environment dela) e então abre; a
    // geração nova já descarta o que ainda chegar do processo da pasta de antes.
    assert!(b.sessao().geracao > geracao && b.sessao().conexao.is_none() && b.sessao().conectando);
    assert!(b.sessao().imagens.contains_key(&1));
    assert_eq!(b.app.editor.texto, "rascunho");
    b.ate(conectada).await;
    b.app.editor = Editor::default();
    b.enviar("oi");
    b.ate(turnos(1)).await;
    // Na lista, a sessão nova fica no grupo da pasta dela, não no da pasta do app.
    b.app.atualizar_entradas();
    let e = b.app.entradas.iter().find(|e| Some(&e.chave) == b.app.chave_ativa_na_lista().as_ref()).unwrap();
    assert_eq!(e.projeto, outro);

    // Com a sessão já usada, a próxima é outra; o filtro aceita um caminho.
    b.app.tecla(tecla(KeyCode::F(7)));
    b.digitar(&format!("{mae}/proj"));
    // ``projeto`` e ``projetos`` (a pasta dos transcripts do banco de testes), nessa ordem.
    assert_eq!(b.app.pastas.itens.first(), Some(&b.app.cwd));
    b.app.tecla(tecla(KeyCode::Tab));
    assert!(b.app.pastas.filtro.texto.ends_with("/projeto/"));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.sessoes.len(), 2);
    assert_eq!(b.sessao().cwd, b.app.cwd);
    // Esc fecha sem abrir nada.
    b.app.tecla(tecla(KeyCode::F(7)));
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(!b.app.pastas.aberto && b.app.foco == Foco::Prompt);
    assert_eq!(b.app.sessoes.len(), 2);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn alt_e_arrasto_mudam_a_ordem_dos_grupos() {
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let outro = format!("{}/outro", Path::new(&cwd).parent().unwrap().display());
    // Com a pasta, o cabeçalho ganha o ``+``.
    std::fs::create_dir_all(&outro).unwrap();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, "aaaaaaaa-bbbb-cccc-dddd-000000000001");
    gravar_transcript(&b.raiz().join("projetos"), &outro, "aaaaaaaa-bbbb-cccc-dddd-000000000002");
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 2).await;
    b.app.atualizar_entradas();
    let guardada = |b: &Banco| rats_claude::preferencias::ler(&b.raiz().join("preferencias.json")).ordem_projetos;
    let inicial = b.app.grupos_moviveis();
    assert_eq!(inicial.len(), 2, "{inicial:?}");
    assert_eq!(guardada(&b), inicial);
    let (cima, baixo) = (inicial[0].clone(), inicial[1].clone());

    // alt+↓ numa sessão do grupo de cima o leva para baixo; o destaque vai junto. No fim, não anda.
    b.app.foco = Foco::Sessoes;
    let sessao_de_cima = b.app.entradas.iter().find(|e| e.projeto == cima).unwrap().chave.clone();
    b.app.lista_destaque = sessao_de_cima.clone();
    let alt = |c| KeyEvent::new(c, KeyModifiers::ALT);
    b.app.tecla(alt(KeyCode::Down));
    assert_eq!(b.app.grupos_moviveis(), vec![baixo.clone(), cima.clone()]);
    assert_eq!(guardada(&b), vec![baixo.clone(), cima.clone()]);
    assert_eq!(b.app.lista_destaque, sessao_de_cima);
    b.app.tecla(alt(KeyCode::Down));
    assert_eq!(b.app.grupos_moviveis(), vec![baixo.clone(), cima.clone()]);
    // alt+↑ no cabeçalho volta.
    b.app.lista_destaque = format!("#{cima}");
    b.app.tecla(alt(KeyCode::Up));
    assert_eq!(guardada(&b), inicial);

    // Arrastar o cabeçalho de cima até o meio do grupo de baixo troca os dois, e soltar não recolhe.
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    let mouse = |b: &mut Banco, kind, (x, y): (u16, u16)| b.app.mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE });
    // A primeira e a última linha do bloco de um grupo (o cabeçalho e as sessões), na coluna 2.
    let bloco = |b: &Banco, projeto: &str| {
        let linhas: Vec<ratatui::layout::Rect> = b.app.alvos.iter().filter_map(|(r, a)| match a {
            Alvo::Fileira(c) if b.app.projeto_da_linha(c).as_deref() == Some(projeto) => Some(*r),
            _ => None,
        }).collect();
        let topo = linhas.iter().map(|r| r.y).min().expect("o grupo na tela");
        let fim = linhas.iter().map(|r| r.y + r.height).max().unwrap();
        (linhas[0].x + 2, topo, fim - 1)
    };
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let (x, de, _) = bloco(&b, &cima);
    let (_, topo_baixo, fim_baixo) = bloco(&b, &baixo);
    assert!(fim_baixo > topo_baixo + 1, "o grupo de baixo tem mais de uma linha");
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), (x, de));
    // Na borda do grupo de baixo, ele ainda não passa.
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, topo_baixo));
    assert_eq!(b.app.grupos_moviveis(), inicial);
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, fim_baixo));
    assert_eq!(b.app.grupos_moviveis(), vec![baixo.clone(), cima.clone()]);
    // A ordem só vai para o arquivo quando o botão sobe.
    assert_eq!(guardada(&b), inicial);
    // Um projeto novo que chega no meio do arrasto não traz de volta a ordem do arquivo.
    let terceiro = format!("{}/terceiro", Path::new(&cwd).parent().unwrap().display());
    gravar_transcript(&b.raiz().join("projetos"), &terceiro, "aaaaaaaa-bbbb-cccc-dddd-000000000003");
    b.app.agendar_lista();
    b.ate(|a| a.em_disco.len() == 3).await;
    b.app.atualizar_entradas();
    assert_eq!(b.app.grupos_moviveis(), vec![baixo.clone(), cima.clone(), terceiro.clone()]);
    assert_eq!(guardada(&b), vec![cima.clone(), baixo.clone(), terceiro.clone()]);
    // Até a tela ser desenhada de novo, os alvos são os de antes: o grupo não volta.
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, topo_baixo));
    assert_eq!(b.app.grupos_moviveis(), vec![baixo.clone(), cima.clone(), terceiro.clone()]);
    // Desenhado de novo, um tremor de uma linha para cima também não o leva de volta.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, fim_baixo - 1));
    assert_eq!(b.app.grupos_moviveis(), vec![baixo.clone(), cima.clone(), terceiro.clone()]);
    mouse(&mut b, MouseEventKind::Up(MouseButton::Left), (x, fim_baixo - 1));
    assert!(b.app.recolhidos.is_empty());
    assert_eq!(guardada(&b), vec![baixo.clone(), cima.clone(), terceiro.clone()]);

    // Um arrasto cujo soltar não chegou guarda a ordem no clique seguinte.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let (x, _, _) = bloco(&b, &cima);
    let (_, topo_baixo, _) = bloco(&b, &baixo);
    let cabecalho_cima = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Fileira(format!("#{cima}"))).map(|(r, _)| *r).unwrap();
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), (x, cabecalho_cima.y + cabecalho_cima.height - 1));
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, topo_baixo));
    assert_eq!(b.app.grupos_moviveis(), vec![cima.clone(), baixo.clone(), terceiro.clone()]);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let conversa = b.app.area_conversa;
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), (conversa.x + 1, conversa.y + 1));
    assert!(b.app.arrasto_grupo.is_none());
    assert_eq!(guardada(&b), vec![cima.clone(), baixo.clone(), terceiro.clone()]);
    // Volta a ordem de antes, para o resto do teste.
    b.app.lista_destaque = format!("#{cima}");
    b.app.tecla(alt(KeyCode::Down));
    assert_eq!(guardada(&b), vec![baixo.clone(), cima.clone(), terceiro.clone()]);

    // O cabeçalho solto fora dele, sem trocar de lugar, não recolhe nada.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let (x, topo_cima, _) = bloco(&b, &cima);
    let cabecalho = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Fileira(format!("#{cima}"))).map(|(r, _)| *r).unwrap();
    let p = (x, cabecalho.y + cabecalho.height - 1);
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), p);
    mouse(&mut b, MouseEventKind::Up(MouseButton::Left), (x, topo_cima.saturating_sub(40)));
    assert!(b.app.recolhidos.is_empty());
    // Solto no ``+`` do cabeçalho, também não.
    let mais = b.app.alvos.iter().find(|(_, a)| *a == Alvo::NovaNoProjeto(cima.clone())).map(|(r, _)| *r).expect("o + do grupo");
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), p);
    mouse(&mut b, MouseEventKind::Up(MouseButton::Left), (mais.x + 1, mais.y));
    assert!(b.app.recolhidos.is_empty());
    // O clique parado no cabeçalho recolhe o grupo quando o botão sobe, a tela se redesenha e a
    // lista continua seguindo o destaque.
    b.app.lista_fixa = false;
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), p);
    assert!(b.app.recolhidos.is_empty());
    b.app.sujo = false;
    mouse(&mut b, MouseEventKind::Up(MouseButton::Left), p);
    assert!(b.app.recolhidos.contains(&cima));
    assert!(b.app.sujo);
    assert!(!b.app.lista_fixa);

    // Outra janela pôs o terceiro em cima. A troca desta vai para o arquivo sem desfazer a dela.
    rats_claude::preferencias::mudar(&b.raiz().join("preferencias.json"), |p| {
        p.ordem_projetos = vec![terceiro.clone(), baixo.clone(), cima.clone()];
    })
    .unwrap();
    b.app.lista_destaque = format!("#{baixo}");
    b.app.tecla(alt(KeyCode::Down));
    assert_eq!(guardada(&b), vec![terceiro.clone(), cima.clone(), baixo.clone()]);
    assert_eq!(b.app.grupos_moviveis(), vec![terceiro.clone(), cima.clone(), baixo.clone()]);

    // Um arrasto rápido: o ponteiro passa do meio de dois grupos antes de a tela ser desenhada,
    // e o botão sobe também antes. Depois dos desenhos, o grupo fica onde o ponteiro parou.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let (x, _, _) = bloco(&b, &terceiro);
    let (_, _, fim_cima) = bloco(&b, &cima);
    let (_, _, fim_baixo) = bloco(&b, &baixo);
    let cabecalho = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Fileira(format!("#{terceiro}"))).map(|(r, _)| *r).unwrap();
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), (x, cabecalho.y + cabecalho.height - 1));
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, fim_cima));
    assert_eq!(b.app.grupos_moviveis(), vec![cima.clone(), terceiro.clone(), baixo.clone()]);
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, fim_baixo));
    mouse(&mut b, MouseEventKind::Up(MouseButton::Left), (x, fim_baixo));
    assert!(b.app.arrasto_grupo.is_some() && b.app.animando());
    // Um desenho só basta: o que a conta muda vai para a tela no mesmo quadro.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(b.app.arrasto_grupo.is_none() && !b.app.animando());
    // O que está na tela já é a ordem nova.
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    let nome = |p: &str| p.rsplit('/').next().unwrap().to_string();
    // O cabeçalho do grupo, aberto ou recolhido (o nome também aparece na pasta, no topo).
    let lugar = |p: &str| ["⌄ ", "› "].iter().filter_map(|m| tela.find(&format!("{m}{}", nome(p)))).min().unwrap_or(usize::MAX);
    assert!(lugar(&cima) < lugar(&baixo) && lugar(&baixo) < lugar(&terceiro), "{tela}");
    assert_eq!(b.app.grupos_moviveis(), vec![cima.clone(), baixo.clone(), terceiro.clone()]);
    assert_eq!(guardada(&b), vec![cima.clone(), baixo.clone(), terceiro.clone()]);

    // Um arrasto que começa antes do ``F9`` acaba quando o botão sobe, com o seletor de tema
    // aberto por cima.
    let cabecalho = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Fileira(format!("#{terceiro}"))).map(|(r, _)| *r).unwrap();
    mouse(&mut b, MouseEventKind::Down(MouseButton::Left), (x, cabecalho.y + cabecalho.height - 1));
    mouse(&mut b, MouseEventKind::Drag(MouseButton::Left), (x, fim_cima));
    assert!(b.app.arrasto_grupo.is_some());
    b.app.tecla(tecla(KeyCode::F(9)));
    mouse(&mut b, MouseEventKind::Up(MouseButton::Left), (x, fim_cima));
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(b.app.arrasto_grupo.is_none() && b.app.seletor_temas.is_some());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn mais_no_grupo_abre_sessao_na_pasta_do_projeto() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let mut b = Banco::novo("assinatura");
    let cwd = b.app.cwd.clone();
    let outro = format!("{}/outro", Path::new(&cwd).parent().unwrap().display());
    std::fs::create_dir_all(&outro).unwrap();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, "aaaaaaaa-bbbb-cccc-dddd-000000000001");
    gravar_transcript(&b.raiz().join("projetos"), &outro, "aaaaaaaa-bbbb-cccc-dddd-000000000002");
    b.app.iniciar();
    b.ate(|a| a.em_disco.len() == 2).await;
    b.ate(conectada).await;
    b.app.atualizar_entradas();

    // "+" no cabeçalho destacado: a sessão vazia vira uma sessão na pasta do projeto.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = format!("#{outro}");
    b.app.tecla(tecla(KeyCode::Char('+')));
    assert_eq!(b.app.sessoes.len(), 1);
    assert_eq!(b.sessao().cwd, outro);
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;

    // O clique no "+" do cabeçalho do outro grupo abre mais uma, na pasta dele.
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let r = b.app.alvos.iter().find(|(_, a)| *a == Alvo::NovaNoProjeto(cwd.clone())).map(|(r, _)| *r).expect("o + do grupo");
    let tela = t.backend().buffer();
    assert_eq!(tela[(r.x + 1, r.y)].symbol(), "+");
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
    assert_eq!(b.app.sessoes.len(), 2);
    assert_eq!(b.sessao().cwd, cwd);
    // O cabeçalho do app mostra a pasta da sessão aberta.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = "aaaaaaaa-bbbb-cccc-dddd-000000000002".into();
    b.app.tecla(tecla(KeyCode::Enter));
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let topo: String = (0..160).map(|x| t.backend().buffer()[(x, 0)].symbol().to_string()).collect();
    assert!(topo.contains("/outro"), "{topo}");
    b.app.encerrar_tudo().await;
}

/// Um PNG de 1x1, para as imagens coladas dos testes.
fn png_minimo() -> Vec<u8> {
    let mut v = vec![];
    image::RgbImage::new(1, 1).write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png).unwrap();
    v
}

#[tokio::test]
async fn cliques_abrem_o_seletor_de_pasta_e_outro_foco_o_fecha() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    let clicar = |b: &mut Banco, alvo: &dyn Fn(&Alvo) -> bool| {
        let r = b.app.alvos.iter().find(|(_, a)| alvo(a)).map(|(r, _)| *r).expect("o alvo");
        b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x, row: r.y, modifiers: KeyModifiers::NONE });
    };
    // A pasta no cabeçalho do app.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let r = b.app.alvos.iter().find(|(_, a)| *a == Alvo::TrocarPasta).map(|(r, _)| *r).unwrap();
    let texto: String = (r.x..r.x + r.width).map(|x| t.backend().buffer()[(x, r.y)].symbol().to_string()).collect();
    assert!(texto.starts_with("pasta "), "{texto}");
    clicar(&mut b, &|a| *a == Alvo::TrocarPasta);
    assert!(b.app.pastas_visivel());
    b.app.tecla(tecla(KeyCode::Esc));
    // A linha das boas-vindas.
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    clicar(&mut b, &|a| *a == Alvo::Conversa(conversa::AlvoConversa::Pasta));
    assert!(b.app.pastas_visivel());
    // O F2 leva o foco para o seletor de modelo e fecha o de pasta.
    b.app.tecla(tecla(KeyCode::F(2)));
    assert!(!b.app.pastas.aberto && b.app.foco == Foco::Seletor);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains("MODELO") && !tela.contains("a sessão nova abre em"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn seletor_de_pasta_baixo_mantem_a_destacada_a_vista() {
    let mut b = Banco::novo("assinatura");
    let mae = Path::new(&b.app.cwd).parent().unwrap().to_path_buf();
    for n in 0..15 {
        std::fs::create_dir_all(mae.join(format!("pasta-{n:02}"))).unwrap();
    }
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.tecla(tecla(KeyCode::F(7)));
    assert_eq!(b.app.pastas.itens.len(), rats_claude::pastas::LIMITE);
    for _ in 0..11 {
        b.app.tecla(tecla(KeyCode::Down));
    }
    let destacada = rats_claude::projetos::nome_projeto(b.app.pastas.escolhida().unwrap());
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 24)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(tela.contains(&destacada), "{destacada} fora da tela");
    // Nenhum alvo de pasta cai fora da tela.
    assert!(b.app.alvos.iter().filter(|(_, a)| matches!(a, Alvo::Pasta(_))).all(|(r, _)| r.y < 23));
    assert!(b.app.alvos.iter().any(|(_, a)| *a == Alvo::Pasta(11)));
    b.app.encerrar_tudo().await;
}

// --------------------------------------------------------------------------- worktree

fn git(pasta: &Path, args: &[&str]) {
    let s = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
        .arg(pasta)
        .args(args)
        .output()
        .unwrap();
    assert!(s.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&s.stderr));
}

/// Faz da pasta do banco um clone de um remoto nu com a ``develop``.
fn virar_clone(b: &Banco) -> PathBuf {
    let raiz = b.raiz().canonicalize().unwrap();
    let remoto = raiz.join("remoto.git");
    std::fs::create_dir_all(&remoto).unwrap();
    git(&remoto, &["init", "--bare", "-b", "develop"]);
    let projeto = raiz.join("projeto");
    git(&projeto, &["init", "-b", "develop"]);
    std::fs::write(projeto.join("a.txt"), "a").unwrap();
    git(&projeto, &["add", "."]);
    git(&projeto, &["commit", "-m", "um"]);
    git(&projeto, &["remote", "add", "origin", remoto.to_str().unwrap()]);
    git(&projeto, &["push", "origin", "develop"]);
    projeto
}

fn linha_worktree(app: &App) -> Option<String> {
    app.ativa()?.conversa.itens.iter().find_map(|i| if let Item::BoasVindas { worktree } = &i.item { worktree.clone() } else { None })
}

#[tokio::test]
async fn primeira_mensagem_vai_para_um_worktree() {
    let mut b = Banco::novo("assinatura");
    let projeto = virar_clone(&b);
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| linha_worktree(a).is_some()).await;
    assert!(linha_worktree(&b.app).unwrap().contains("worktree novo"));
    b.enviar("arruma a tela");
    b.ate(turnos(1)).await;
    let pasta = projeto.parent().unwrap().join("projeto-arruma-tela");
    assert!(pasta.join("a.txt").exists());
    assert_eq!(b.sessao().cwd, pasta.to_string_lossy());
    assert!(b.avisos_no_chat().iter().any(|t| t.contains("trabalha no worktree") && t.contains("origin/develop")));
    assert_eq!(b.textos_claude(), vec!["resposta"]);
    // A mensagem saiu uma vez só, pelo processo aberto no worktree, que sabe onde está.
    let log = b.log();
    let cwd_worktree = format!("CWD {}", pasta.display());
    let abriu = log.find(&cwd_worktree).expect("o Claude Code não abriu no worktree");
    let saiu = log.find(r#""content":"arruma a tela""#).unwrap();
    assert!(abriu < saiu);
    assert_eq!(log.matches(r#""content":"arruma a tela""#).count(), 1);
    assert!(log.contains(&format!("Esta sessão já trabalha num worktree próprio, {}", pasta.display())));
    // O clone continua no que estava, sem branch nova.
    let cabeca = std::process::Command::new("git").arg("-C").arg(&projeto).args(["branch", "--list"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&cabeca.stdout).trim(), "* develop");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn f5_deixa_a_sessao_no_clone() {
    let mut b = Banco::novo("assinatura");
    let projeto = virar_clone(&b);
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| linha_worktree(a).is_some()).await;
    b.app.tecla(tecla(KeyCode::F(5)));
    assert!(!b.sessao().worktree);
    assert!(linha_worktree(&b.app).unwrap().starts_with("fica no clone"));
    b.enviar("arruma a tela");
    b.ate(turnos(1)).await;
    assert_eq!(b.sessao().cwd, projeto.to_string_lossy());
    assert!(!projeto.parent().unwrap().join("projeto-arruma-tela").exists());
    // Depois da primeira mensagem o F5 não troca mais nada.
    b.app.tecla(tecla(KeyCode::F(5)));
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("antes da primeira mensagem")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn worktree_que_falha_devolve_a_mensagem() {
    let mut b = Banco::novo("assinatura");
    let projeto = virar_clone(&b);
    git(&projeto, &["remote", "set-url", "origin", "/nao/existe.git"]);
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| linha_worktree(a).is_some()).await;
    b.enviar("arruma a tela");
    // O que se escreve enquanto o worktree é criado fica, depois da mensagem que volta.
    b.digitar("e o menu");
    b.ate(|a| a.ativa().unwrap().criando_worktree.is_none()).await;
    assert_eq!(b.app.editor.texto, "arruma a tela\n\ne o menu");
    assert!(b.avisos_no_chat().iter().any(|t| t.starts_with("não consegui criar o worktree") && t.contains("fetch")));
    assert!(!b.log().contains(r#""type":"user""#));
    // F5 deixa no clone, e o Enter manda de novo, agora lá.
    b.app.editor.definir("arruma a tela");
    b.app.tecla(tecla(KeyCode::F(5)));
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(turnos(1)).await;
    assert_eq!(b.sessao().cwd, projeto.to_string_lossy());
    assert_eq!(b.textos_claude(), vec!["resposta"]);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn fora_do_git_nao_ha_worktree() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| a.git.contains_key(&a.cwd)).await;
    assert_eq!(linha_worktree(&b.app), None);
    b.app.tecla(tecla(KeyCode::F(5)));
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("não é um repositório")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn trava_fechada_nao_cria_worktree() {
    let mut b = Banco::novo("chave");
    let projeto = virar_clone(&b);
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.foco = Foco::Prompt;
    b.enviar("arruma a tela");
    // A mensagem é recusada pela trava na hora, e nenhum worktree nasce para ela.
    assert!(b.avisos_no_chat().iter().any(|t| t == "não enviado: a trava de cobrança está fechada"));
    assert!(b.sessao().criando_worktree.is_none());
    assert!(!projeto.parent().unwrap().join("projeto-arruma-tela").exists());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn interrogacao_abre_a_ajuda() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let clique = |x, y| MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE };
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let tela = |a: &mut App| {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
        t.draw(|f| desenho::desenhar(f, a)).unwrap();
        t.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>()
    };

    // ? com o prompt vazio abre a ajuda, sem escrever nada; esc fecha.
    b.app.tecla(tecla(KeyCode::Char('?')));
    assert!(b.app.ajuda && b.app.editor.vazio());
    let t = tela(&mut b.app);
    assert!(t.contains("AJUDA") && t.contains("NO PROMPT") && t.contains("esc fecha"), "{t}");
    // Aberta, a ajuda pega as teclas: o que se digita ou cola não vai para o prompt.
    b.app.tecla(tecla(KeyCode::Char('x')));
    b.app.colar("colado".into());
    assert!(b.app.editor.vazio());
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(!b.app.ajuda);

    // Com texto no prompt, o ? é só um caractere.
    b.digitar("e agora?");
    assert!(!b.app.ajuda);
    assert_eq!(b.app.editor.texto, "e agora?");

    // F1 abre com qualquer foco; a rolagem para no fim do texto.
    b.app.tecla(tecla(KeyCode::F(1)));
    assert!(b.app.ajuda);
    b.app.tecla(tecla(KeyCode::End));
    let fim = b.app.ajuda_rolagem;
    tela(&mut b.app);
    assert!(b.app.ajuda_rolagem < fim);
    // Um clique fora do painel fecha.
    b.app.mouse(clique(0, 0));
    assert!(!b.app.ajuda);

    // Na lista, ? abre a ajuda; na linha da pesquisa, vai para a pesquisa.
    b.app.foco = Foco::Sessoes;
    b.app.lista_destaque = "+".into();
    b.app.tecla(tecla(KeyCode::Char('?')));
    assert!(b.app.ajuda);
    b.app.tecla(tecla(KeyCode::Char('?')));
    assert!(!b.app.ajuda);
    b.app.lista_destaque = "?".into();
    b.app.tecla(tecla(KeyCode::Char('?')));
    assert!(!b.app.ajuda);
    assert_eq!(b.app.foco, Foco::Busca);
    assert_eq!(b.app.busca.texto, "?");

    // O botão "? ajuda" no rodapé abre a ajuda com um clique.
    tela(&mut b.app);
    b.app.mouse(clique(1, 39));
    assert!(b.app.ajuda);
    b.app.encerrar_tudo().await;
}

// --------------------------------------------------------------------------- seleção

fn arrastar(b: &mut Banco, kind: crossterm::event::MouseEventKind, x: u16, y: u16) {
    b.app.mouse(crossterm::event::MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE });
}

#[tokio::test]
async fn arrastar_seleciona_e_soltar_copia() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    // A linha da resposta do Claude, dentro da conversa.
    let conversa = b.app.area_conversa;
    let achar = |t: &ratatui::Terminal<ratatui::backend::TestBackend>| {
        let buf = t.backend().buffer();
        (conversa.top()..conversa.bottom()).find_map(|y| {
            let linha: String = (conversa.left()..conversa.right()).map(|x| buf[(x, y)].symbol().to_string()).collect();
            linha.find("resposta").map(|i| (conversa.left() + linha[..i].chars().count() as u16, y))
        })
    };
    let (x, y) = achar(&t).expect("a resposta na tela");
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), x, y);
    assert!(b.app.selecao.is_some());
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    arrastar(&mut b, MouseEventKind::Drag(MouseButton::Left), x + 4, y);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    // As células selecionadas aparecem invertidas; as de fora, não.
    let buf = t.backend().buffer();
    assert!(buf[(x + 2, y)].modifier.contains(ratatui::style::Modifier::REVERSED));
    assert!(!buf[(x + 6, y)].modifier.contains(ratatui::style::Modifier::REVERSED));
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), x + 7, y);
    b.ate(|a| a.toasts.iter().any(|t| t.texto.starts_with("copiado"))).await;
    assert_eq!(b.copiados.lock().unwrap().clone(), vec!["resposta".to_string()]);
    assert!(b.app.toasts.iter().any(|t| t.texto == "copiado: 8 caracteres"));
    // Uma tecla tira o destaque.
    b.app.tecla(tecla(KeyCode::Char('a')));
    assert!(b.app.selecao.is_none());
    // A roda do mouse também, e uma tela de outro tamanho descarta a seleção que sobrou.
    b.app.selecao = Some(super::selecao::Selecao::nova(conversa, x, y));
    arrastar(&mut b, MouseEventKind::ScrollDown, x, y);
    assert!(b.app.selecao.is_none());
    b.app.selecao = Some(super::selecao::Selecao::nova(conversa, x, y));
    let mut menor = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
    menor.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(b.app.selecao.is_none() && b.app.tela_da_selecao.is_none());
    b.app.encerrar_tudo().await;
}

/// O botão ``copiar`` de um bloco de código na resposta copia o código inteiro com um clique.
#[tokio::test]
async fn botao_copiar_do_bloco_de_codigo() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("BLOCO_CODIGO");
    b.ate(turnos(1)).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let r = b.app.alvos.iter().find(|(_, a)| matches!(a, Alvo::Conversa(conversa::AlvoConversa::Copiar(_)))).map(|(r, _)| *r).expect("o botão copiar");
    let rotulo: String = (r.x..r.right()).map(|x| t.backend().buffer()[(x, r.y)].symbol().to_string()).collect();
    assert_eq!(rotulo, " copiar ");
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), r.x + 2, r.y);
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), r.x + 2, r.y);
    b.ate(|a| a.toasts.iter().any(|t| t.texto.starts_with("copiado"))).await;
    assert_eq!(b.copiados.lock().unwrap().clone(), vec!["echo oi\nls".to_string()]);
    assert!(b.app.toasts.iter().any(|t| t.texto == "copiado: 2 linhas"));
    assert!(b.app.selecao.is_none());
    // Arrastar por cima do bloco copia o código sem o rótulo do botão.
    b.app.toasts.clear();
    let c = b.app.area_conversa;
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), c.x, r.y);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    arrastar(&mut b, MouseEventKind::Drag(MouseButton::Left), c.right() - 1, r.y + 1);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), c.right() - 1, r.y + 1);
    b.ate(|a| a.toasts.iter().any(|t| t.texto.starts_with("copiado"))).await;
    let copiado = b.copiados.lock().unwrap().last().unwrap().clone();
    assert_eq!(copiado.lines().map(str::trim).collect::<Vec<_>>(), ["echo oi", "ls"], "{copiado:?}");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn clique_parado_ou_num_alvo_nao_copia() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    // Um clique sem arrastar, no meio da conversa.
    let c = b.app.area_conversa;
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), c.x + 1, c.bottom() - 1);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), c.x + 1, c.bottom() - 1);
    assert!(b.app.selecao.is_none());
    // Arrastar a partir de um alvo (a linha da pasta nas boas-vindas) age como clique, sem seleção.
    let r = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Conversa(conversa::AlvoConversa::Pasta)).map(|(r, _)| *r).unwrap();
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), r.x, r.y);
    assert!(b.app.pastas_visivel() && b.app.selecao.is_none());
    arrastar(&mut b, MouseEventKind::Drag(MouseButton::Left), r.x + 5, r.y);
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), r.x + 5, r.y);
    tokio::time::sleep(Duration::from_millis(100)).await;
    while let Ok(m) = b.rx.try_recv() {
        b.app.receber(m);
    }
    assert!(b.copiados.lock().unwrap().is_empty());
    b.app.encerrar_tudo().await;
}

/// O retângulo do alvo de um link de sessão na tela.
fn alvo_sessao(app: &App, id: &str) -> Option<ratatui::layout::Rect> {
    app.alvos.iter().find(|(_, a)| *a == Alvo::Conversa(conversa::AlvoConversa::Sessao(id.into()))).map(|(r, _)| *r)
}

#[tokio::test]
async fn clique_num_link_de_sessao_abre_a_sessao() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let mut b = Banco::novo("assinatura");
    // As duas sessões citadas são de outro projeto.
    let outro = b.raiz().join("outro");
    std::fs::create_dir_all(&outro).unwrap();
    let outro = outro.to_string_lossy().into_owned();
    let (id_a, id_b) = ("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "bbbbbbbb-cccc-dddd-eeee-ffffffffffff");
    gravar_transcript(&b.raiz().join("projetos"), &outro, id_a);
    gravar_transcript(&b.raiz().join("projetos"), &outro, id_b);
    b.app.iniciar();
    b.ate(|a| a.ids_sessoes.len() == 2).await;
    b.ate(conectada).await;
    let primeira = b.app.ativa.clone();
    b.enviar("LINK_SESSAO");
    b.ate(turnos(1)).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    // O link markdown aparece só com o nome, sublinhado, e o clique nele abre a sessão.
    assert!(tela_texto(&t).contains("veja LAUDIA-1 e o id bbbbbbbb"));
    let r = alvo_sessao(&b.app, "aaaaaaaa").expect("o link da sessão é clicável");
    assert_eq!(r.width, "LAUDIA-1".len() as u16);
    assert!(t.backend().buffer()[(r.x, r.y)].modifier.contains(ratatui::style::Modifier::UNDERLINED));
    // Arrastar a partir do link seleciona e copia, sem abrir.
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), r.x, r.y);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    arrastar(&mut b, MouseEventKind::Drag(MouseButton::Left), r.x + 5, r.y);
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), r.x + 5, r.y);
    b.ate(|a| a.toasts.iter().any(|t| t.texto.starts_with("copiado"))).await;
    assert_eq!(b.copiados.lock().unwrap().clone(), vec!["LAUDIA".to_string()]);
    assert_eq!(b.app.ativa, primeira);
    // O clique parado abre.
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), r.x + 2, r.y);
    assert_eq!(b.app.ativa, primeira);
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), r.x + 2, r.y);
    assert!(b.app.selecao.is_none());
    assert_eq!(b.sessao().session_id.as_deref(), Some(id_a));
    assert_eq!(b.sessao().cwd, outro);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    // O id solto também abre, pelo id inteiro que ele resolveu.
    b.app.abrir(&primeira);
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let r = alvo_sessao(&b.app, id_b).expect("o id solto é clicável");
    assert_eq!(r.width, 8);
    arrastar(&mut b, MouseEventKind::Down(MouseButton::Left), r.x, r.y);
    arrastar(&mut b, MouseEventKind::Up(MouseButton::Left), r.x, r.y);
    assert_eq!(b.sessao().session_id.as_deref(), Some(id_b));
    // Clicar de novo num link de uma sessão já aberta só volta para ela.
    let abertas = b.app.sessoes.len();
    b.app.abrir_link_sessao("aaaaaaaa");
    assert_eq!((b.app.sessoes.len(), b.sessao().session_id.as_deref()), (abertas, Some(id_a)));
    // Um id que não bate com nenhuma sessão só avisa (o que bate com mais de uma está nos testes
    // de ``link_sessao``).
    b.app.abrir_link_sessao("cccccccc");
    assert!(toasts(&b.app).contains("nenhuma sessão tem o id cccccccc"));
    assert_eq!(b.sessao().session_id.as_deref(), Some(id_a));
    b.app.abrir_link_sessao("");
    assert_eq!(b.sessao().session_id.as_deref(), Some(id_a));
    b.app.encerrar_tudo().await;
}

// --------------------------------------------------------------------------- painel de diff

fn tela_texto(t: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
    let buf = t.backend().buffer();
    (0..buf.area.height)
        .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn ctrl_d_mostra_o_diff_da_sessao() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.worktree = false;
    let projeto = virar_clone(&b);
    // Duas mudanças depois da base: uma linha nova no a.txt e um arquivo que o git não conhece.
    std::fs::write(projeto.join("a.txt"), "a\nlinha nova\n").unwrap();
    std::fs::write(projeto.join("novo.rs"), "fn novo() {}\n").unwrap();
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.tecla(ctrl('d'));
    assert_eq!(b.app.foco, Foco::Diff);
    b.ate(|a| matches!(a.diff.as_ref().map(|d| &d.estado), Some(painel_diff::EstadoDiff::Pronto { .. }))).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela = tela_texto(&t);
    assert!(tela.contains("diff desde origin/develop"), "{tela}");
    assert!(tela.contains("2 arquivos · +3 −1"), "{tela}");
    assert!(tela.contains("a.txt  +2 −1") && tela.contains("+linha nova"), "{tela}");
    assert!(tela.contains("novo.rs (novo)  +1 −0") && tela.contains("+fn novo() {}"), "{tela}");
    // Tab vai para o arquivo seguinte; shift+tab volta.
    b.app.tecla(tecla(KeyCode::Tab));
    let inicios = match &b.app.diff.as_ref().unwrap().estado {
        painel_diff::EstadoDiff::Pronto { inicios, .. } => inicios.clone(),
        _ => unreachable!(),
    };
    assert_eq!(b.app.diff.as_ref().unwrap().rolagem, inicios[1].min(b.app.diff.as_ref().unwrap().total().saturating_sub(b.app.diff.as_ref().unwrap().altura)));
    b.app.tecla(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    assert_eq!(b.app.diff.as_ref().unwrap().rolagem, 0);
    // Esc fecha e devolve o foco ao prompt; ^d de novo abre, e ^d fecha.
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(b.app.diff.is_none() && b.app.foco == Foco::Prompt);
    b.app.tecla(ctrl('d'));
    assert!(b.app.diff.is_some());
    b.app.tecla(ctrl('d'));
    assert!(b.app.diff.is_none());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn diff_fora_do_git_e_relido_no_fim_do_turno() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.tecla(ctrl('d'));
    b.ate(|a| matches!(a.diff.as_ref().map(|d| &d.estado), Some(painel_diff::EstadoDiff::ForaDoGit))).await;
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    assert!(tela_texto(&t).contains("não é um repositório git"));
    // O fim de um turno da sessão pede uma leitura nova (a geração sobe).
    let antes = b.app.diff.as_ref().unwrap().geracao;
    b.app.tecla(ctrl('l'));
    b.enviar("oi");
    b.ate(turnos(1)).await;
    assert!(b.app.diff.as_ref().unwrap().geracao > antes);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn diff_aberto_segue_a_sessao_para_o_worktree() {
    let mut b = Banco::novo("assinatura");
    let projeto = virar_clone(&b);
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| linha_worktree(a).is_some()).await;
    // O painel abre ainda no clone; a primeira mensagem leva a sessão para o worktree.
    b.app.tecla(ctrl('d'));
    b.ate(|a| matches!(a.diff.as_ref().map(|d| &d.estado), Some(painel_diff::EstadoDiff::Pronto { .. }))).await;
    b.app.tecla(ctrl('l'));
    b.enviar("arruma a tela");
    b.ate(turnos(1)).await;
    let pasta = projeto.parent().unwrap().join("projeto-arruma-tela");
    // O fim do turno relê o diff já na pasta do worktree.
    assert_eq!(b.app.diff.as_ref().unwrap().cwd, pasta.to_string_lossy());
    b.app.encerrar_tudo().await;
}

/// Um clone em ``<raiz>/clone`` e a pasta do banco (``<raiz>/projeto``) como um worktree dele,
/// na branch ``tela``. Devolve o clone.
fn virar_worktree(b: &Banco) -> PathBuf {
    let raiz = b.raiz().canonicalize().unwrap();
    let remoto = raiz.join("remoto.git");
    std::fs::create_dir_all(&remoto).unwrap();
    git(&remoto, &["init", "--bare", "-b", "develop"]);
    let clone = raiz.join("clone");
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-b", "develop"]);
    std::fs::write(clone.join("a.txt"), "a").unwrap();
    git(&clone, &["add", "."]);
    git(&clone, &["commit", "-m", "um"]);
    git(&clone, &["remote", "add", "origin", remoto.to_str().unwrap()]);
    git(&clone, &["push", "origin", "develop"]);
    std::fs::remove_dir(raiz.join("projeto")).unwrap();
    git(&clone, &["worktree", "add", "-b", "tela", raiz.join("projeto").to_str().unwrap(), "HEAD"]);
    clone
}

/// Um ``gh`` de mentira: o estado do PR sai do arquivo ``estado-pr`` ao lado dele, e cada
/// chamada fica anotada no ``gh.log``.
fn gh_falso(b: &mut Banco, estado: &str) -> PathBuf {
    let raiz = b.raiz();
    let gh = raiz.join("gh");
    std::fs::write(raiz.join("estado-pr"), estado).unwrap();
    escrever_executavel(
        &gh,
        &format!(
            "#!/bin/sh\necho \"$@\" >> '{log}'\nestado=$(cat '{estado}')\n\
             printf '{{\"number\":7,\"state\":\"%s\",\"headRefName\":\"tela\",\"mergeable\":\"MERGEABLE\",\
             \"statusCheckRollup\":[{{\"__typename\":\"CheckRun\",\"status\":\"COMPLETED\",\"conclusion\":\"FAILURE\"}}]}}\\n' \"$estado\"\n",
            log = raiz.join("gh.log").display(),
            estado = raiz.join("estado-pr").display()
        ),
    );
    b.app.cfg.gh = Some(gh.to_string_lossy().into_owned());
    gh
}

fn toasts(app: &App) -> String {
    app.toasts.iter().map(|t| t.texto.as_str()).collect::<Vec<_>>().join(" | ")
}

fn lateral_texto(b: &mut Banco) -> String {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    tela_texto(&t)
}

#[tokio::test]
async fn lateral_mostra_o_pr_e_ctrl_g_so_remove_depois_do_merge() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.worktree = false;
    let clone = virar_worktree(&b);
    gh_falso(&mut b, "OPEN");
    let pasta = b.raiz().canonicalize().unwrap().join("projeto");
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| a.pr_ativo().is_some()).await;
    let tela = lateral_texto(&mut b);
    assert!(tela.contains("#7 aberto") && tela.contains("1 falhou"), "{tela}");
    assert!(std::fs::read_to_string(b.raiz().join("gh.log")).unwrap().contains("pr view tela --json"));
    // Com o PR aberto, o ^g só explica por que não.
    b.app.tecla(ctrl('g'));
    assert!(toasts(&b.app).contains("O PR #7 está aberto") && !b.app.remocao_armada(), "{}", toasts(&b.app));

    // O merge aparece depois de um turno.
    std::fs::write(b.raiz().join("estado-pr"), "MERGED").unwrap();
    b.enviar("oi");
    b.ate(turnos(1)).await;
    b.ate(|a| a.pr_ativo().is_some_and(|p| matches!(&p.res, Ok(Some(pr)) if pr.estado == rats_claude::pr::EstadoPr::Mergeado))).await;
    let tela = lateral_texto(&mut b);
    assert!(tela.contains("#7 mergeado") && tela.contains("^g remove o worktree") && !tela.contains("1 falhou"), "{tela}");

    // Um arquivo sem commit: o git recusa, e a pasta e a sessão ficam.
    std::fs::write(pasta.join("rascunho.txt"), "x").unwrap();
    b.app.tecla(ctrl('g'));
    assert!(b.app.remocao_armada() && toasts(&b.app).contains("^g de novo"));
    assert!(lateral_texto(&mut b).contains("^g de novo remove"));
    b.app.tecla(ctrl('g'));
    b.ate(|a| toasts(a).contains("não removi o worktree")).await;
    assert!(pasta.exists() && b.app.removendo.is_empty());
    let chave = b.app.ativa.clone();

    std::fs::remove_file(pasta.join("rascunho.txt")).unwrap();
    b.app.tecla(ctrl('g'));
    b.app.tecla(ctrl('g'));
    b.ate(|a| a.idx(&chave).is_none()).await;
    assert!(!pasta.exists());
    assert!(toasts(&b.app).contains("removido e branch tela apagada"), "{}", toasts(&b.app));
    let branches = std::process::Command::new("git").arg("-C").arg(&clone).args(["branch", "--list", "tela"]).output().unwrap();
    assert!(branches.stdout.is_empty());
    // A sessão que abre no lugar fica no clone.
    assert_eq!(b.sessao().cwd, clone.to_string_lossy());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn ctrl_g_nao_remove_o_worktree_de_uma_sessao_que_soltou_o_processo() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.worktree = false;
    virar_worktree(&b);
    gh_falso(&mut b, "MERGED");
    let pasta = b.raiz().canonicalize().unwrap().join("projeto");
    b.app.iniciar();
    b.ate(conectada).await;
    let a = b.app.ativa.clone();
    // Outra sessão na mesma pasta, que fica na tela.
    b.app.nova_sessao(None, Some(pasta.to_string_lossy().into_owned()), false, true);
    b.ate(conectada).await;
    b.ate(|app| app.pr_ativo().is_some_and(|p| matches!(&p.res, Ok(Some(pr)) if pr.estado == rats_claude::pr::EstadoPr::Mergeado))).await;
    // A primeira soltou o processo por ficar parada: a próxima mensagem dela retoma ali.
    let i = b.app.idx(&a).unwrap();
    let c = b.app.sessoes[i].conexao.take().unwrap();
    c.encerrar().await;
    b.app.sessoes[i].soltou = true;
    b.app.tecla(ctrl('g'));
    assert!(toasts(&b.app).contains("Outra sessão do Claude Code está nesta pasta") && !b.app.remocao_armada(), "{}", toasts(&b.app));
    assert!(pasta.exists());
    b.app.encerrar_tudo().await;
}

/// A linha do PR da caixa AMBIENTE.
fn linha_pr(app: &App) -> String {
    let linhas: Vec<String> =
        desenho::ambiente_linhas(app, 40).iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
    linhas.into_iter().find(|l| l.starts_with("PR ")).unwrap_or_default()
}

#[tokio::test]
async fn sem_gh_a_lateral_diz_que_nao_sabe_do_pr() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.worktree = false;
    b.app.cfg.gh = None;
    virar_worktree(&b);
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| a.branch_ativa().is_some()).await;
    assert!(linha_pr(&b.app).ends_with("sem gh"), "{}", linha_pr(&b.app));
    b.app.tecla(ctrl('g'));
    assert!(toasts(&b.app).contains("Sem o gh instalado"), "{}", toasts(&b.app));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn com_o_head_solto_a_lateral_diz_que_nao_ha_pr_sem_perguntar_ao_gh() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.worktree = false;
    virar_worktree(&b);
    gh_falso(&mut b, "MERGED");
    let pasta = b.raiz().canonicalize().unwrap().join("projeto");
    git(&pasta, &["switch", "--detach"]);
    b.app.iniciar();
    b.ate(conectada).await;
    b.ate(|a| a.git.get(&a.pasta_da(a.ativa().unwrap())).is_some_and(Option::is_some)).await;
    assert!(linha_pr(&b.app).ends_with("nenhum"), "{}", linha_pr(&b.app));
    // O ``gh`` nem sai: o que ele escreveria no log chegaria tarde para este teste.
    b.app.agendar_pr();
    assert!(b.app.pr_em_voo.is_empty() && !b.raiz().join("gh.log").exists());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn mensagem_nao_sai_enquanto_o_worktree_e_removido() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.worktree = false;
    b.app.iniciar();
    b.ate(conectada).await;
    let chave = b.app.ativa.clone();
    b.app.removendo.insert(chave.clone());
    b.app.enviar(&chave, "não pode sair");
    assert!(toasts(&b.app).contains("sendo removido"), "{}", toasts(&b.app));
    assert_eq!(b.app.editor.texto, "não pode sair");
    assert!(!b.log().contains("não pode sair"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn fim_de_turno_com_leitura_do_pr_em_voo_rele_depois() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    let pasta = b.app.pasta_da(b.app.ativa().unwrap());
    b.app.pr_em_voo.insert(pasta.clone());
    b.app.pr_velho(&pasta);
    b.app.pr_lido(pasta.clone(), "tela".into(), Ok(None));
    assert!(b.app.prs[&pasta].lido.is_none() && b.app.pr_velho_em_voo.is_empty());
    // Sem turno no meio, a leitura vale.
    b.app.pr_em_voo.insert(pasta.clone());
    b.app.pr_lido(pasta.clone(), "tela".into(), Ok(None));
    assert!(b.app.prs[&pasta].lido.is_some());
    b.app.encerrar_tudo().await;
}

fn apartes(app: &App) -> Vec<(String, RespostaAparte)> {
    let itens = &app.ativa().unwrap().conversa.itens;
    itens.iter().filter_map(|i| if let Item::Aparte { pergunta, resposta, .. } = &i.item { Some((pergunta.clone(), resposta.clone())) } else { None }).collect()
}

fn respondidos(n: usize) -> impl Fn(&App) -> bool {
    move |app: &App| apartes(app).iter().filter(|(_, r)| *r != RespostaAparte::Esperando).count() >= n
}

#[tokio::test]
async fn btw_pergunta_pelo_canal_de_controle() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    // Antes da primeira mensagem não há conversa sobre a qual perguntar: o texto fica no prompt.
    b.enviar("/btw cedo demais");
    assert_eq!(b.app.editor.texto, "/btw cedo demais");
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("mande a primeira mensagem antes")));
    assert!(apartes(&b.app).is_empty());
    b.app.editor.limpar();
    b.app.apos_editar();
    b.enviar("oi");
    b.ate(turnos(1)).await;
    // O menu mostra o ``/btw``, e o Enter nele completa e espera a pergunta.
    b.digitar("/bt");
    assert!(matches!(b.app.menu.escolhido(), Some(ItemMenu::Comando(c)) if c.nome == "btw"));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.editor.texto, "/btw ");
    assert_eq!(b.app.dica, "/btw <pergunta> · enter envia");
    // Sem pergunta, não sai.
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.editor.texto, "/btw ");
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("escreva a pergunta")));
    b.enviar("quanto custa?");
    assert!(b.app.editor.vazio());
    assert_eq!(apartes(&b.app), vec![("quanto custa?".to_string(), RespostaAparte::Esperando)]);
    b.ate(respondidos(1)).await;
    // O segundo leva o primeiro como contexto.
    b.enviar("/btw e agora?");
    b.ate(respondidos(2)).await;
    let r: Vec<RespostaAparte> = apartes(&b.app).into_iter().map(|(_, r)| r).collect();
    assert_eq!(r, vec![RespostaAparte::Pronta("aparte com 0 antes".into()), RespostaAparte::Pronta("aparte com 1 antes".into())]);
    let log = b.log();
    assert!(log.contains(r#""question":"quanto custa?","subtype":"side_question""#), "{log}");
    assert!(log.contains(r#""history":[{"question":"quanto custa?","response":"aparte com 0 antes"}]"#), "{log}");
    // Nenhum aparte foi como mensagem, e a conversa não ganhou turno.
    assert!(!log.contains(r#""content":"/btw"#));
    assert_eq!(b.sessao().uso.turnos, 1);
    // Os dois ficam no histórico do prompt, como as mensagens.
    let hist = std::fs::read_to_string(b.raiz().join("historico.jsonl")).unwrap();
    assert!(hist.contains(r#""display":"/btw e agora?""#));
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, &mut b.app)).unwrap();
    let tela = tela_texto(&t);
    assert!(tela.contains("btw · pergunta à parte") && tela.contains("aparte com 1 antes"), "{tela}");
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_numa_sessao_do_disco_abre_a_conexao_e_espera_ela() {
    let mut b = Banco::novo("assinatura");
    let id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.em_disco.iter().any(|i| i.session_id == id)).await;
    b.app.escolher_fileira(id);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    b.enviar("/btw do que tratava?");
    assert!(b.sessao().conectando);
    b.ate(respondidos(1)).await;
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Pronta("aparte com 0 antes".into()));
    assert!(b.log().contains(&format!("--resume={id}")));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_com_a_trava_fechada_nao_sai() {
    let mut b = Banco::novo("chave");
    let id = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let cwd = b.app.cwd.clone();
    gravar_transcript(&b.raiz().join("projetos"), &cwd, id);
    b.app.iniciar();
    b.ate(|a| a.em_disco.iter().any(|i| i.session_id == id)).await;
    b.app.escolher_fileira(id);
    b.ate(|a| a.ativa().unwrap().lidas == 2).await;
    b.enviar("/btw do que tratava?");
    b.ate(respondidos(1)).await;
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Falhou("não enviada: a trava de cobrança está fechada".into()));
    assert!(matches!(b.app.foco, Foco::Cartao(_)));
    // Como numa mensagem, a pergunta volta para o prompt.
    assert_eq!(b.app.editor.texto, "/btw do que tratava?");
    // Também com a sessão já conectada, quando a recusa vem na hora.
    assert!(conectada(&b.app));
    b.app.editor.limpar();
    b.app.apos_editar();
    b.app.foco = Foco::Prompt;
    b.enviar("/btw de novo");
    assert_eq!(b.app.editor.texto, "/btw de novo");
    assert_eq!(apartes(&b.app)[1].1, RespostaAparte::Falhou("não enviada: a trava de cobrança está fechada".into()));
    assert!(!b.log().contains("side_question"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn trava_no_meio_cancela_o_btw_em_andamento() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    b.enviar("/btw DEMORA");
    let prazo = std::time::Instant::now() + Duration::from_secs(3);
    while !b.log().contains("DEMORA") && std::time::Instant::now() < prazo {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // O plano estoura no turno seguinte: o aparte para junto, no Claude Code e na tela.
    b.enviar("LIMITE");
    b.ate(respondidos(1)).await;
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Falhou("não deu certo: interrompida pela trava de cobrança".into()));
    let log = b.log();
    let id = log.lines().find(|l| l.contains("DEMORA")).and_then(|l| l.split(r#""request_id":""#).nth(1)).and_then(|r| r.split('"').next()).unwrap();
    let prazo = std::time::Instant::now() + Duration::from_secs(3);
    let cancelado = format!(r#"{{"request_id":"{id}","type":"control_cancel_request"}}"#);
    while !b.log().contains(&cancelado) && std::time::Instant::now() < prazo {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(b.log().contains(&cancelado), "{}", b.log());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_depois_do_clear_nao_leva_os_anteriores() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    b.enviar("/btw um");
    b.ate(respondidos(1)).await;
    assert_eq!(b.sessao().apartes.len(), 1);
    // A mesma sessão no turno seguinte mantém o contexto; outra sessão (o ``/clear``) o zera.
    b.enviar("de novo");
    b.ate(turnos(2)).await;
    assert_eq!(b.sessao().apartes.len(), 1);
    b.enviar("NOVA_SESSAO");
    b.ate(turnos(3)).await;
    assert!(b.sessao().apartes.is_empty());
    b.enviar("/btw dois");
    b.ate(respondidos(2)).await;
    assert_eq!(apartes(&b.app)[1].1, RespostaAparte::Pronta("aparte com 0 antes".into()));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_vale_com_a_primeira_mensagem_na_fila_e_recusa_imagem() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    // A conexão ainda abre: a primeira mensagem fica na fila, e o ``/btw`` também.
    assert!(b.sessao().conectando);
    b.enviar("oi");
    b.enviar("/btw logo depois");
    assert!(b.app.editor.vazio(), "{:?}", b.app.toasts.iter().map(|t| &t.texto).collect::<Vec<_>>());
    b.ate(respondidos(1)).await;
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Pronta("aparte com 0 antes".into()));
    b.ate(turnos(1)).await;
    // A resposta vale como contexto, mesmo com a pergunta saindo antes do id da sessão chegar.
    assert_eq!(b.sessao().apartes.len(), 1);
    // A mensagem que ia na frente chegou antes ao Claude Code.
    let log = b.log();
    let (msg, aparte) = (log.find(r#""content":"oi""#).unwrap(), log.find("side_question").unwrap());
    assert!(msg < aparte, "{log}");
    // Com uma imagem colada, não sai: o texto fica no prompt.
    let i = b.app.idx(&b.app.ativa.clone()).unwrap();
    b.app.sessoes[i].imagens.insert(1, rats_claude::anexos::preparar(&png_minimo()).unwrap());
    b.enviar("/btw o que tem em [Imagem #1]?");
    assert_eq!(b.app.editor.texto, "/btw o que tem em [Imagem #1]?");
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("não leva imagens")));
    assert_eq!(apartes(&b.app).len(), 1);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_com_o_plano_estourado_nao_sai() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    // O app já sabe, por um ``rate_limit_event`` de antes, que o uso extra entrou.
    let limite = LimiteUso {
        tipo: "five_hour".into(),
        utilizacao: Some(1.0),
        renova_em: Some(4071006000),
        status: "allowed".into(),
        usando_extra: true,
        status_extra: Some("allowed".into()),
    };
    b.app.limites.insert("five_hour".into(), limite);
    b.enviar("/btw ainda dá?");
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Falhou("não enviada: a trava de cobrança está fechada".into()));
    assert!(!b.sessao().liberado());
    assert_eq!(b.app.editor.texto, "/btw ainda dá?");
    assert!(!b.log().contains("side_question"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_com_resposta_do_proprio_claude_code_nao_vira_contexto() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    b.enviar("/btw SINTETICA");
    b.ate(respondidos(1)).await;
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Falhou("não deu certo: API Error: sobrecarga".into()));
    assert!(b.sessao().apartes.is_empty());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn btw_com_o_uso_do_plano_em_100_nao_sai() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    // O ``get_usage`` leu a janela de 5h cheia, e nenhum ``rate_limit_event`` chegou.
    b.app.uso_plano.insert("five_hour".into(), Medida { utilizacao: 1.0, renova_em: Some(4071006000), em_ms: agora_ms() });
    b.enviar("/btw ainda dá?");
    let falha = "não enviada: o plano está em 100% (five_hour), e ela poderia virar uso extra; espere a janela renovar";
    assert_eq!(apartes(&b.app)[0].1, RespostaAparte::Falhou(falha.into()));
    assert_eq!(b.app.editor.texto, "/btw ainda dá?");
    assert!(!b.log().contains("side_question"));
    // Sem saber do uso extra, só o /btw fica: as mensagens seguem.
    assert!(b.sessao().liberado());
    b.app.editor.limpar();
    b.app.apos_editar();
    b.enviar("continua");
    b.ate(turnos(2)).await;
    b.app.encerrar_tudo().await;
}

/// O texto da tela num desenho de ``w`` por ``h``.
fn desenhar_tela(app: &mut App, w: u16, h: u16) -> String {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    t.draw(|f| desenho::desenhar(f, app)).unwrap();
    let buf = t.backend().buffer();
    (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn terminal_abre_na_pasta_da_sessao_e_esconde_com_a_mesma_tecla() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    let chave = b.app.ativa.clone();
    let cwd = b.sessao().cwd.clone();
    let terminal_ctrl = KeyEvent::new(KeyCode::Char('`'), KeyModifiers::CONTROL);
    b.app.tecla(terminal_ctrl);
    assert_eq!(b.app.foco, Foco::Terminal);
    assert!(b.app.terminal_visivel().is_some());
    let tela = desenhar_tela(&mut b.app, 160, 40);
    assert!(tela.contains("TERMINAL"), "{tela}");
    assert!(b.app.area_terminal.height >= 8);

    // As teclas vão para o shell, até o ^l e o esc, que no prompt fariam outra coisa.
    b.digitar("echo $((6*7)); pwd");
    b.app.tecla(tecla(KeyCode::Enter));
    let texto = |a: &App| a.terminais.get(&a.ativa).map(|t| t.terminal.texto()).unwrap_or_default();
    b.ate(|a| texto(a).contains("42")).await;
    assert!(texto(&b.app).contains(&cwd), "{}", texto(&b.app));
    assert!(b.app.editor.vazio());
    b.app.tecla(ctrl('l'));
    assert_eq!(b.app.foco, Foco::Terminal);
    // O ``sh`` dos testes não limpa a tela com o ^l: ele vira uma linha que não roda.
    b.app.tecla(tecla(KeyCode::Enter));

    // ``^``` com o foco esconde (o shell continua); de novo, volta como estava.
    b.app.tecla(terminal_ctrl);
    assert_eq!(b.app.foco, Foco::Prompt);
    assert!(b.app.terminal_visivel().is_none());
    assert!(b.app.terminais.contains_key(&chave));
    assert!(!desenhar_tela(&mut b.app, 160, 40).contains("TERMINAL"));
    b.app.tecla(tecla(KeyCode::F(12)));
    assert_eq!(b.app.foco, Foco::Terminal);
    assert!(texto(&b.app).contains("42"));

    // Um clique fora do terminal tira o foco dele sem esconder, e ``^``` o traz de volta.
    desenhar_tela(&mut b.app, 160, 40);
    let conversa = b.app.area_conversa;
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: conversa.x + 2, row: conversa.y + 1, modifiers: KeyModifiers::NONE });
    assert_eq!(b.app.foco, Foco::Prompt);
    assert!(b.app.terminal_visivel().is_some());
    b.app.tecla(terminal_ctrl);
    assert_eq!(b.app.foco, Foco::Terminal);

    // Colar vai para o shell, com as quebras viradas em Enter.
    b.app.colar("echo colado\n".into());
    // A saída pode sair grudada no prompt (``$ colado``) quando a colagem chega antes dele.
    b.ate(|a| texto(a).lines().any(|l| l.ends_with("colado") && !l.contains("echo"))).await;

    // exit fecha o shell e o painel, e o foco fica parado no lugar dele.
    b.digitar("exit");
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| a.terminais.is_empty()).await;
    // O foco fica parado até a pessoa agir: o que ainda se digita não vai ao prompt.
    assert_eq!(b.app.foco, Foco::Terminal);
    b.digitar("ls");
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.editor.vazio());
    b.app.tecla(terminal_ctrl);
    assert_eq!(b.app.foco, Foco::Prompt);
    assert!(b.app.terminais.is_empty());
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn fechar_a_sessao_fecha_o_terminal_dela() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.app.tecla(tecla(KeyCode::F(12)));
    assert_eq!(b.app.terminais.len(), 1);
    b.app.tecla(tecla(KeyCode::F(12)));
    b.app.tecla(tecla(KeyCode::F(8)));
    assert!(b.app.terminais.is_empty());
    b.app.encerrar_tudo().await;
}

/// Um pedido de permissão que chega com o foco no terminal não rouba o foco: o que se digita
/// no shell não pode responder o cartão. Esconder o terminal leva ao cartão.
#[tokio::test]
async fn pedido_com_o_foco_no_terminal_nao_rouba_o_foco() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.ate(conectada).await;
    b.app.tecla(tecla(KeyCode::F(12)));
    assert_eq!(b.app.foco, Foco::Terminal);
    let chave = b.app.ativa.clone();
    b.app.enviar(&chave, "PERMISSAO");
    b.ate(|a| a.ativa().unwrap().esperando()).await;
    assert_eq!(b.app.foco, Foco::Terminal);
    assert!(b.app.toasts.iter().any(|t| t.texto.contains("espera você")));
    // Um clique no prompt escolhe o prompt, e não o cartão.
    desenhar_tela(&mut b.app, 160, 40);
    let prompt = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Prompt).map(|(r, _)| *r).expect("o alvo do prompt");
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: prompt.x + 1, row: prompt.y, modifiers: KeyModifiers::NONE });
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.tecla(tecla(KeyCode::F(12)));
    assert_eq!(b.app.foco, Foco::Terminal);
    // Esconder o terminal é escolher sair dele: o foco vai ao cartão.
    b.app.tecla(tecla(KeyCode::F(12)));
    assert!(matches!(b.app.foco, Foco::Cartao(_)), "{:?}", b.app.foco);
    // Já o shell que sai sozinho deixa o foco parado, nem no cartão nem no prompt.
    b.app.tecla(tecla(KeyCode::F(12)));
    assert_eq!(b.app.foco, Foco::Terminal);
    desenhar_tela(&mut b.app, 160, 40);
    b.digitar("exit");
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| a.terminais.is_empty()).await;
    // O foco fica parado: o ``s`` seguinte não responde o cartão nem vai ao prompt.
    assert_eq!(b.app.foco, Foco::Terminal);
    b.app.tecla(tecla(KeyCode::Char('s')));
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.ativa().unwrap().esperando());
    assert!(b.app.editor.vazio());
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(matches!(b.app.foco, Foco::Cartao(_)), "{:?}", b.app.foco);
    b.app.tecla(tecla(KeyCode::Char('s')));
    b.ate(turnos(1)).await;
    b.app.encerrar_tudo().await;
}

/// O aviso de um shell que já saiu não fecha o seguinte, e o terminal escondido não suja a tela.
#[tokio::test]
async fn avisos_do_terminal_valem_so_para_o_shell_a_vista() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    let chave = b.app.ativa.clone();
    b.app.tecla(tecla(KeyCode::F(12)));
    let id = b.app.terminais[&chave].id;
    b.app.receber(Msg::Terminal { chave: chave.clone(), id: id + 100, aviso: rats_claude::terminal::Aviso::Saiu });
    assert!(b.app.terminais.contains_key(&chave));

    b.app.sujo = false;
    b.app.receber(Msg::Terminal { chave: chave.clone(), id, aviso: rats_claude::terminal::Aviso::Mudou });
    assert!(b.app.sujo);
    b.app.tecla(tecla(KeyCode::F(12)));
    b.app.sujo = false;
    b.app.receber(Msg::Terminal { chave: chave.clone(), id, aviso: rats_claude::terminal::Aviso::Mudou });
    assert!(!b.app.sujo);
    b.app.encerrar_tudo().await;
}

/// A sessão sem mensagem com um shell aberto não muda de pasta para a sessão nova: o shell (um
/// ``npm run dev``, por exemplo) continua vivo na sessão dele.
#[tokio::test]
async fn sessao_com_terminal_aberto_nao_e_reaproveitada() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    let chave = b.app.ativa.clone();
    b.app.tecla(tecla(KeyCode::F(12)));
    let outra = b.raiz().join("outro-projeto");
    std::fs::create_dir_all(&outra).unwrap();
    let nova = b.app.nova_sessao_em(outra.to_string_lossy().into_owned());
    assert_ne!(nova, chave);
    assert!(b.app.terminais.contains_key(&chave));
    assert_eq!(b.app.sessoes.len(), 2);
    // A troca de sessão tirou o foco do terminal da anterior.
    assert_ne!(b.app.foco, Foco::Terminal);
    // Fechar a sessão que não está aberta (o ``^g`` fecha as do worktree removido) leva o shell.
    b.app.fechar(&chave);
    assert!(!b.app.terminais.contains_key(&chave));
    b.app.encerrar_tudo().await;
}

/// Sem lugar para o painel, as teclas do terminal esperam: não vão ao shell nem ao prompt.
#[tokio::test]
async fn terminal_sem_lugar_segura_as_teclas() {
    let mut b = Banco::novo("assinatura");
    b.app.iniciar();
    b.app.tecla(tecla(KeyCode::F(12)));
    // Antes do primeiro quadro, as teclas já vão para o shell (o modo janela desenha depois).
    assert!(!b.app.terminal_sem_lugar);
    desenhar_tela(&mut b.app, 100, 6);
    assert!(b.app.terminal_sem_lugar);
    b.digitar("oi");
    b.app.colar("rm -rf build\n".into());
    assert!(b.app.editor.vazio());
    assert_eq!(b.app.foco, Foco::Terminal);
    // Com lugar de novo, o painel volta como estava.
    desenhar_tela(&mut b.app, 160, 40);
    assert!(b.app.area_terminal.height > 0);
    assert!(!b.app.terminal_sem_lugar);
    let texto = b.app.terminais.get(&b.app.ativa).unwrap().terminal.texto();
    assert!(!texto.contains("oi") && !texto.contains("rm"), "{texto}");
    b.app.tecla(tecla(KeyCode::F(12)));
    assert_eq!(b.app.foco, Foco::Prompt);
    b.app.encerrar_tudo().await;
}

// --------------------------------------------------------------------------- tela de contas

fn tela_em_texto(app: &mut App) -> String {
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    t.draw(|f| desenho::desenhar(f, app)).unwrap();
    t.backend().buffer().content().iter().map(|c| c.symbol()).collect()
}

#[tokio::test]
async fn abre_na_tela_de_contas_e_so_le_a_conta_depois_da_escolha() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.escolher_conta = true;
    // As preferências da global têm uma sessão aberta, que só volta depois da escolha.
    let prefs = b.app.cfg.base_contas.config.join("preferencias.json");
    std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
    let antes = r#"{"sessoes_abertas":[{"id":"ab","cwd":"/sumiu"}],"sessao_ativa":"ab"}"#;
    std::fs::write(&prefs, antes).unwrap();
    b.app.iniciar();
    assert!(b.app.contas.is_some() && b.app.sessoes.is_empty());
    b.ate(|a| a.contas.as_ref().is_some_and(|t| t.status.contains_key("global"))).await;
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains("contas") && tela.contains("global") && tela.contains("eu@exemplo.com · max") && tela.contains("+ conta nova"), "{tela}");
    // O ``claude`` só rodou para o ``auth status``, sem o ``CLAUDE_CONFIG_DIR`` na global, e nada
    // foi gravado nas preferências.
    assert_eq!(b.log().lines().filter(|l| l.starts_with("ARGS")).collect::<Vec<_>>(), vec!["ARGS auth status --json"]);
    assert!(b.log().contains("CONFIG sem"));
    b.app.tique();
    assert_eq!(std::fs::read_to_string(&prefs).unwrap(), antes);

    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.contas.is_none());
    assert_eq!(b.app.cfg.conta, "global");
    assert_eq!(b.app.cfg.config_claude, None);
    assert_eq!(b.app.cfg.pasta_projetos, b.app.cfg.base_contas.casa.join(".claude/projects"));
    b.ate(conectada).await;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    assert!(!b.log().contains("CONFIG /"));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn sair_da_tela_de_contas_nao_mexe_nas_preferencias() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.escolher_conta = true;
    b.app.iniciar();
    b.app.tecla(ctrl('q'));
    assert!(b.app.sair);
    b.app.encerrar_tudo().await;
    assert!(!b.app.cfg.base_contas.config.join("preferencias.json").exists());
}

#[tokio::test]
async fn cria_a_conta_e_abre_com_o_login_no_terminal() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.escolher_conta = true;
    b.app.iniciar();
    b.app.tecla(tecla(KeyCode::Char('n')));
    // Nome que não serve: a caixa recusa e diz por quê, sem criar nada.
    b.digitar("com espaço");
    b.app.tecla(tecla(KeyCode::Enter));
    let t = b.app.contas.as_ref().unwrap();
    assert!(t.erro.as_deref().is_some_and(|e| e.contains("só leva letras")), "{:?}", t.erro);
    assert!(!b.app.cfg.base_contas.raiz().exists());
    for _ in 0.."com espaço".chars().count() {
        b.app.tecla(tecla(KeyCode::Backspace));
    }
    b.digitar("cliente");
    b.ate(|a| a.contas.as_ref().is_some_and(|t| t.status.contains_key("global"))).await;
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains("nome") && tela.contains("[ ] skills, comandos, plugins e tema da global") && tela.contains("criar"), "{tela}");
    b.app.tecla(tecla(KeyCode::Enter));
    b.ate(|a| a.contas.is_none()).await;

    let pasta = b.app.cfg.base_contas.raiz().join("cliente");
    assert!(pasta.is_dir());
    assert_eq!(b.app.cfg.conta, "cliente");
    assert_eq!(b.app.cfg.config_claude.as_deref(), Some(pasta.as_path()));
    assert_eq!(b.app.cfg.pasta_projetos, pasta.join("projects"));
    assert_eq!(b.app.cfg.preferencias, pasta.join("rtc/preferencias.json"));
    assert_eq!(b.app.cfg.arquivo_environments, None);
    // Sem login, a sessão nova espera a primeira mensagem, e o terminal faz o login da conta.
    assert!(b.sessao().adiada && b.sessao().conexao.is_none());
    assert!(b.app.terminais.contains_key(&b.app.ativa));
    let prazo = std::time::Instant::now() + Duration::from_secs(15);
    while !pasta.join("logado").exists() && std::time::Instant::now() < prazo {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(b.log().contains("ARGS auth login --claudeai"), "{}", b.log());
    assert!(pasta.join("logado").exists());
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains(" rtc  cliente "), "{tela}");

    b.app.foco = Foco::Prompt;
    b.enviar("oi");
    b.ate(turnos(1)).await;
    assert!(b.log().contains(&format!("CONFIG {}", pasta.display())));
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn a_conta_sem_login_conferida_tambem_abre_o_login() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.escolher_conta = true;
    std::fs::create_dir_all(b.app.cfg.base_contas.raiz().join("cliente")).unwrap();
    b.app.iniciar();
    b.ate(|a| a.contas.as_ref().is_some_and(|t| t.status.len() == 2)).await;
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains("sem login"), "{tela}");
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.cfg.conta, "cliente");
    assert!(b.app.terminais.contains_key(&b.app.ativa));
    assert!(b.sessao().adiada);
    b.app.encerrar_tudo().await;
}

#[tokio::test]
async fn a_conta_escolhida_antes_do_status_espera_a_primeira_mensagem() {
    let mut b = Banco::novo("assinatura");
    b.app.cfg.escolher_conta = true;
    std::fs::create_dir_all(b.app.cfg.base_contas.raiz().join("cliente")).unwrap();
    b.app.iniciar();
    // O ``auth status`` ainda não chegou ao app: sem login confirmado, nada sobe, e o terminal
    // do login também não abre (não se sabe se falta).
    b.app.tecla(tecla(KeyCode::Down));
    b.app.tecla(tecla(KeyCode::Enter));
    assert_eq!(b.app.cfg.conta, "cliente");
    assert!(b.sessao().adiada && !b.sessao().conectando && b.sessao().conexao.is_none());
    assert!(b.app.terminais.is_empty());
    b.app.encerrar_tudo().await;
}

/// O ``F9`` abre o seletor com o destaque no tema em uso; andar pela lista já veste a tela com o
/// tema do destaque, sem trocar o tema em uso, e o ``esc``, um clique fora ou o ``F9`` de novo
/// voltam ao tema de antes sem guardar nada.
#[tokio::test]
async fn f9_mostra_a_previa_e_o_esc_volta_ao_tema_de_antes() {
    let mut b = Banco::novo("assinatura");
    let antes = b.app.paleta;
    assert_eq!(b.app.fosforo, "ambar");
    b.app.tecla(tecla(KeyCode::F(9)));
    let s = b.app.seletor_temas.as_ref().expect("o seletor abriu");
    assert_eq!(s.lista.temas[s.destaque].id, "ambar");
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains("TEMA") && tela.contains("Âmbar") && tela.contains("E-ink papel") && tela.contains("enter usa e guarda"), "{tela}");
    let tema = b.app.tema;
    b.app.tecla(tecla(KeyCode::Down));
    assert_eq!(b.app.paleta, rats_claude::tema::paleta("laranja"));
    assert_eq!(b.app.fosforo, "ambar");
    assert!(b.app.tema > tema, "o que foi desenhado com as cores velhas sai do cache");
    // Aberto, o seletor pega as teclas e o que se cola: nada vai para o prompt atrás dele.
    b.app.tecla(tecla(KeyCode::Char('x')));
    b.app.colar("colado".into());
    assert!(b.app.editor.vazio());
    b.app.tecla(tecla(KeyCode::Esc));
    assert!(b.app.seletor_temas.is_none());
    assert_eq!(b.app.paleta, antes);
    let escolhido = rats_claude::temas::arquivo_escolhido(&b.app.cfg.base_contas.config);
    assert!(!escolhido.exists());

    // Um clique fora da caixa também volta.
    b.app.tecla(tecla(KeyCode::F(9)));
    b.app.tecla(tecla(KeyCode::Home));
    assert_eq!(b.app.paleta, rats_claude::tema::paleta("rats-original"));
    tela_em_texto(&mut b.app);
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 0, row: 0, modifiers: KeyModifiers::NONE });
    assert!(b.app.seletor_temas.is_none());
    assert_eq!(b.app.paleta, antes);

    // E o F9 de novo.
    b.app.tecla(tecla(KeyCode::F(9)));
    b.app.tecla(tecla(KeyCode::End));
    b.app.tecla(tecla(KeyCode::F(9)));
    assert!(b.app.seletor_temas.is_none());
    assert_eq!((b.app.paleta, b.app.fosforo.as_str()), (antes, "ambar"));
    assert!(!escolhido.exists());
}

/// Um tema de arquivo aparece no seletor sem reabrir nada, o arquivo com defeito aparece com o
/// motivo, e o Enter (ou o clique num tema) fica com o tema e o guarda: a próxima abertura já
/// começa nele.
#[tokio::test]
async fn f9_usa_um_tema_de_arquivo_e_guarda_a_escolha() {
    let mut b = Banco::novo("assinatura");
    let pasta = b.app.pasta_temas();
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::write(pasta.join("meu.json"), r##"{"nome": "Meu papel", "herda": "eink-papel", "cores": {"erro": "#7A3040"}}"##).unwrap();
    std::fs::write(pasta.join("ruim.json"), "{").unwrap();
    b.app.tecla(tecla(KeyCode::F(9)));
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains("Meu papel") && tela.contains("arquivo") && tela.contains("⚠ ruim.json: JSON inválido"), "{tela}");
    b.app.tecla(tecla(KeyCode::End));
    let erro = ratatui::style::Color::Rgb(0x7A, 0x30, 0x40);
    assert_eq!(b.app.paleta.erro, erro);
    b.app.tecla(tecla(KeyCode::Enter));
    assert!(b.app.seletor_temas.is_none());
    assert_eq!((b.app.fosforo.as_str(), b.app.paleta.erro, b.app.matizes), ("meu", erro, rats_claude::tema::matizes("eink-papel")));
    let escolhido = rats_claude::temas::arquivo_escolhido(&b.app.cfg.base_contas.config);
    assert_eq!(rats_claude::temas::ler_escolhido(&escolhido).as_deref(), Some("meu"));

    // A próxima abertura, com o nome guardado (o ``main`` o passa no ``Config``), começa nele.
    let (tx, _rx) = unbounded_channel();
    let (tx_agente, _rx_agente) = unbounded_channel();
    let mut cfg = b.app.cfg.clone();
    cfg.fosforo = "meu".into();
    let outro = App::new(cfg, tx, tx_agente);
    assert_eq!((outro.fosforo.as_str(), outro.paleta.erro), ("meu", erro));
    // Um nome que não existe mais cai no rats Original.
    let (tx, _rx) = unbounded_channel();
    let (tx_agente, _rx_agente) = unbounded_channel();
    let mut cfg = b.app.cfg.clone();
    cfg.fosforo = "apagado".into();
    assert_eq!(App::new(cfg, tx, tx_agente).fosforo, "rats-original");
    // E, com um ``rats-original.json`` no lugar do rats Original, no arquivo.
    std::fs::write(pasta.join("rats-original.json"), r#"{"herda": "gruvbox"}"#).unwrap();
    let (tx, _rx) = unbounded_channel();
    let (tx_agente, _rx_agente) = unbounded_channel();
    let mut cfg = b.app.cfg.clone();
    cfg.fosforo = "apagado".into();
    assert_eq!(App::new(cfg, tx, tx_agente).paleta, rats_claude::tema::paleta("gruvbox"));
    std::fs::remove_file(pasta.join("rats-original.json")).unwrap();

    // O arquivo do tema em uso mudou: o seletor abre nele, já com as cores novas.
    std::fs::write(pasta.join("meu.json"), r##"{"herda": "eink-papel", "cores": {"erro": "#602030"}}"##).unwrap();
    b.app.tecla(tecla(KeyCode::F(9)));
    assert_eq!(b.app.paleta.erro, ratatui::style::Color::Rgb(0x60, 0x20, 0x30));
    b.app.tecla(tecla(KeyCode::Esc));
    assert_eq!(b.app.paleta.erro, erro);
    // Com mais de 4 arquivos com defeito, a caixa mostra 3 e diz quantos faltam.
    for n in 1..=5 {
        std::fs::write(pasta.join(format!("ruim{n}.json")), "[]").unwrap();
    }
    b.app.tecla(tecla(KeyCode::F(9)));
    let tela = tela_em_texto(&mut b.app);
    assert!(tela.contains("⚠ e mais 3 arquivos com defeito"), "{tela}");
    b.app.tecla(tecla(KeyCode::Esc));

    // O tema em uso some da pasta: o seletor abre no primeiro, já com a prévia dele.
    std::fs::write(pasta.join("meu.json"), "{").unwrap();
    b.app.tecla(tecla(KeyCode::F(9)));
    assert_eq!((b.app.seletor_temas.as_ref().unwrap().destaque, b.app.paleta), (0, rats_claude::tema::paleta("rats-original")));
    b.app.tecla(tecla(KeyCode::Esc));
    assert_eq!(b.app.paleta.erro, erro);

    // Numa janela pequena demais, o seletor não aparece: ele fecha, de volta ao tema de antes.
    b.app.tecla(tecla(KeyCode::F(9)));
    b.app.tecla(tecla(KeyCode::Down));
    desenhar_tela(&mut b.app, 20, 6);
    assert!(b.app.seletor_temas.is_none());
    assert_eq!(b.app.paleta.erro, erro);

    // O clique num tema fica com ele.
    b.app.tecla(tecla(KeyCode::F(9)));
    tela_em_texto(&mut b.app);
    let r = b.app.alvos.iter().find(|(_, a)| *a == Alvo::Tema(0)).map(|(r, _)| *r).expect("o primeiro tema");
    b.app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 2, row: r.y, modifiers: KeyModifiers::NONE });
    assert!(b.app.seletor_temas.is_none());
    assert_eq!((b.app.fosforo.as_str(), b.app.paleta), ("rats-original", rats_claude::tema::paleta("rats-original")));
    assert_eq!(rats_claude::temas::ler_escolhido(&escolhido).as_deref(), Some("rats-original"));
}
