//! Ponto de entrada: ``rtc [pasta] [--fosforo …] [--modelo …] [--sem-avisos] [--sem-som]``.

// Os ``if`` aninhados deixam o comentário de cada condição no lugar dela; o clippy recente
// sugere juntá-los com ``let`` chains, o que só muda o estilo.
#![allow(clippy::collapsible_if, clippy::collapsible_match)]

mod agente;
mod app;
#[cfg(feature = "janela")]
mod janela;
#[cfg(feature = "janela")]
mod janela_imagens;

use std::io::{Write, stdout};
use std::time::{Duration, Instant};

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste, EnableFocusChange, EnableMouseCapture, Event,
    EventStream, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement};
use crossterm::{cursor, execute};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

const AJUDA: &str = "uso: rtc [-h] [--fosforo PALETA] [--modelo MODELO] [--sem-avisos] [--sem-som] [--sem-worktree] [--janela] [pasta]

Terminal de agente para o Claude.

argumentos:
  pasta                 pasta onde o Claude trabalha (padrão: a atual; na pasta pessoal, o último projeto usado)

opções:
  -h, --help            mostra esta ajuda e sai
  --version             mostra a versão e sai
  --fosforo PALETA      tema desta abertura, sem guardar (padrão: o escolhido no F9, ou rats-original):
                        rats-original, dracula, gruvbox, everforest, catppuccin, kanagawa, osaka, nightfox,
                        material, eink-grafite, eink-papel, eink-gruvbox, eink-gruvbox-claro,
                        eink-everforest, eink-everforest-claro, eink-dracula, eink-dracula-claro,
                        orbital, ambar, laranja, ambar-claro ou
                        o nome de um arquivo seu em ~/.config/rats/claude/temas/ (sem o .json)
  --modelo MODELO       modelo das sessões novas, ex.: opus, sonnet, haiku (vence o guardado pelo F2)
  --sem-avisos          sem sino, som nem notificação do sistema quando uma sessão espera você ou termina
  --sem-som             os avisos continuam, mas sem som
  --sem-worktree        as sessões novas ficam no clone (o F5 ainda leva uma delas para um worktree)
  --janela              abre numa janela própria, sem terminal (só com a feature janela)";

struct Argumentos {
    pasta: String,
    /// O tema pedido no ``--fosforo``; sem ele, vale o guardado no seletor do ``F9``.
    fosforo: Option<String>,
    modelo: Option<String>,
    avisos: bool,
    som: bool,
    /// As sessões novas num clone vão para um worktree próprio na primeira mensagem.
    worktree: bool,
    janela: bool,
    /// A pasta veio na linha de comando (sem ela, vale o último projeto da conta escolhida).
    pasta_dada: bool,
}

fn sair_com_erro(msg: &str) -> ! {
    eprintln!("{}", AJUDA.lines().next().unwrap());
    eprintln!("rtc: erro: {msg}");
    std::process::exit(2);
}

/// O tema da abertura: o do ``--fosforo``, o guardado no seletor do ``F9``, ou o padrão (o app
/// cai no rats Original com um nome que não acha).
fn tema_pedido(fosforo: Option<String>) -> String {
    let guardado = || rats_claude::temas::ler_escolhido(&rats_claude::temas::arquivo_escolhido(&rats_claude::contas::Base::do_sistema().config));
    fosforo.or_else(guardado).unwrap_or_else(|| rats_claude::tema::ORDEM_FOSFORO[0].into())
}

fn ler_argumentos() -> Argumentos {
    let mut a = Argumentos {
        pasta: std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into()),
        fosforo: None,
        modelo: None,
        avisos: true,
        som: true,
        worktree: true,
        janela: false,
        pasta_dada: false,
    };
    let mut pasta_dada = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (nome, valor_junto) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut valor = |nome: &str| valor_junto.clone().or_else(|| args.next()).unwrap_or_else(|| sair_com_erro(&format!("{nome}: falta o valor")));
        match nome.as_str() {
            "-h" | "--help" => {
                println!("{AJUDA}");
                std::process::exit(0);
            }
            "--version" => {
                println!("{} {}", rats_claude::APP.name, rats_claude::APP.version);
                std::process::exit(0);
            }
            "--fosforo" => {
                let v = valor("--fosforo");
                let pasta = rats_claude::temas::pasta(&rats_claude::contas::Base::do_sistema().config);
                // Um arquivo com defeito no lugar de um tema do rtc não impede a abertura (vale o do
                // rtc), mas a pessoa fica sabendo por que o ajuste dela não apareceu.
                if rats_claude::temas::do_rtc(&v).is_some()
                    && let Some(d) = rats_claude::temas::listar(&pasta).defeitos.into_iter().find(|d| d.arquivo.file_stem().is_some_and(|s| s.to_string_lossy() == v))
                {
                    eprintln!("rtc: o arquivo {} tem defeito ({}), e vale o tema {v} do rtc", d.arquivo.display(), d.motivo);
                }
                if rats_claude::temas::achar(&v, &pasta).is_none() {
                    let lista = rats_claude::temas::listar(&pasta);
                    // O arquivo existe mas tem defeito: o motivo diz mais que a lista dos nomes.
                    if let Some(d) = lista.defeitos.iter().find(|d| d.arquivo.file_stem().is_some_and(|s| s.to_string_lossy() == v)) {
                        sair_com_erro(&format!("--fosforo: o tema '{v}' ({}) tem defeito: {}", d.arquivo.display(), d.motivo));
                    }
                    let nomes: Vec<String> = lista.temas.into_iter().map(|t| t.id).collect();
                    sair_com_erro(&format!("--fosforo: escolha inválida: '{v}' (escolha entre {})", nomes.join(", ")));
                }
                a.fosforo = Some(v);
            }
            "--modelo" => a.modelo = Some(valor("--modelo")),
            "--sem-avisos" => a.avisos = false,
            "--sem-som" => a.som = false,
            "--sem-worktree" => a.worktree = false,
            "--janela" if cfg!(feature = "janela") => a.janela = true,
            "--janela" => sair_com_erro("--janela: este binário foi compilado sem a feature janela (cargo build --features janela)"),
            outro if outro.starts_with('-') && outro.len() > 1 => sair_com_erro(&format!("argumento desconhecido: {outro}")),
            _ if !pasta_dada => {
                a.pasta = arg;
                pasta_dada = true;
            }
            _ => sair_com_erro(&format!("argumento a mais: {arg}")),
        }
    }
    a.pasta_dada = pasta_dada;
    a
}

fn restaurar_terminal(aprimorado: bool) {
    let mut out = stdout();
    if aprimorado {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    let _ = execute!(out, DisableFocusChange, DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen, cursor::Show);
    let _ = disable_raw_mode();
}

fn main() {
    let args = ler_argumentos();
    if !std::path::Path::new(&args.pasta).is_dir() {
        eprintln!("rtc: pasta não existe: {}", args.pasta);
        std::process::exit(1);
    }
    let pasta = std::fs::canonicalize(&args.pasta).map(|p| p.to_string_lossy().into_owned()).unwrap_or(args.pasta.clone());
    // Antes do runtime: tirar o token do ambiente só é seguro sem outras threads.
    #[cfg(feature = "janela")]
    let token = args.janela.then(janela::tomar_token_de_ativacao);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime do tokio");
    #[cfg(feature = "janela")]
    if let Some(token) = token {
        let cfg = app::Config {
            worktree: args.worktree,
            som: args.som,
            pasta_dada: args.pasta_dada,
            ..app::Config::padrao(&pasta, &tema_pedido(args.fosforo), args.modelo, args.avisos)
        };
        if let Err(e) = janela::rodar(cfg, runtime, token) {
            eprintln!("rtc: {e}");
            // Aberto pelo menu, sem terminal, o stderr não aparece em lugar nenhum. O aviso sai
            // mesmo com --sem-avisos, que cala o sino e os avisos das sessões, não os erros.
            rats_claude::avisos::notificar_ao_sair("rtc não abriu", &e.to_string());
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = runtime.block_on(rodar(pasta, args)) {
        eprintln!("rtc: {e}");
        std::process::exit(1);
    }
    // Não espera tarefas presas em leituras de disco ou da área de transferência.
    runtime.shutdown_timeout(Duration::from_millis(200));
}

/// O menor intervalo entre dois desenhos pedidos pela saída do terminal embutido.
const INTERVALO_TERMINAL: Duration = Duration::from_millis(15);

async fn rodar(pasta: String, args: Argumentos) -> anyhow::Result<()> {
    let aprimorado = matches!(supports_keyboard_enhancement(), Ok(true));
    let gancho = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restaurar_terminal(aprimorado);
        gancho(info);
    }));

    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste, EnableFocusChange, cursor::Hide)?;
    if aprimorado {
        // Shift+Enter diferente do Enter nos terminais que sabem (kitty, WezTerm, foot…).
        execute!(out, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
    }
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    terminal.clear()?;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (tx_agente, mut rx_agente) = tokio::sync::mpsc::unbounded_channel();
    let cfg = app::Config {
        worktree: args.worktree,
        som: args.som,
        pasta_dada: args.pasta_dada,
        ..app::Config::padrao(&pasta, &tema_pedido(args.fosforo), args.modelo, args.avisos)
    };
    let mut app = app::App::new(cfg, tx, tx_agente);
    app.iniciar();

    let mut eventos = EventStream::new();
    let mut tique = tokio::time::interval(Duration::from_millis(100));
    tique.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut ultimo_desenho = Instant::now();
    // O desenho que a saída do terminal pediu cedo demais: ele sai quando os 15 ms acabam.
    let mut desenho_marcado: Option<tokio::time::Instant> = None;
    let resultado: anyhow::Result<()> = loop {
        let mut desenhar_ja = false;
        tokio::select! {
            ev = eventos.next() => match ev {
                Some(Ok(Event::Key(k))) => { app.tecla(k); desenhar_ja = true; }
                Some(Ok(Event::Mouse(m))) => { app.mouse(m); desenhar_ja = app.sujo; }
                Some(Ok(Event::Paste(t))) => { app.colar(t); desenhar_ja = true; }
                Some(Ok(Event::FocusGained)) => app.app_focado = true,
                Some(Ok(Event::FocusLost)) => {
                    app.app_focado = false;
                    // Sem o foco, o soltar do botão pode não chegar.
                    app.largar_arrasto_grupo();
                }
                Some(Ok(Event::Resize(..))) => { app.sujo = true; desenhar_ja = true; }
                Some(Err(e)) => break Err(e.into()),
                None => break Ok(()),
            },
            Some(m) = rx.recv() => {
                // A saída do terminal desenha logo (o eco do que se digita não espera o tique),
                // mas no máximo uma vez a cada 15 ms: antes disso, o desenho fica marcado.
                app.receber(m);
                if std::mem::take(&mut app.terminal_mudou) {
                    let prazo = ultimo_desenho + INTERVALO_TERMINAL;
                    if Instant::now() >= prazo {
                        desenhar_ja = true;
                    } else {
                        desenho_marcado.get_or_insert(tokio::time::Instant::from_std(prazo));
                    }
                }
            }
            _ = async { tokio::time::sleep_until(desenho_marcado.unwrap()).await }, if desenho_marcado.is_some() => {
                desenho_marcado = None;
                desenhar_ja = true;
            }
            Some(m) = rx_agente.recv() => app.receber_agente(m),
            _ = tique.tick() => {
                app.tique();
                if app.animando() || ultimo_desenho.elapsed() >= Duration::from_secs(15) {
                    app.sujo = true;
                }
                desenhar_ja = app.sujo;
            }
        }
        if app.sair {
            break Ok(());
        }
        // O que chega do agente aos pedaços só redesenha no próximo tique (10 vezes por segundo).
        if desenhar_ja && app.sujo {
            terminal.draw(|f| app::desenho::desenhar(f, &mut app))?;
            app.sujo = false;
            ultimo_desenho = Instant::now();
            desenho_marcado = None;
        }
        if std::mem::take(&mut app.sino) {
            let mut o = stdout();
            let _ = o.write_all(b"\x07");
            let _ = o.flush();
        }
    };

    // Fecha os processos do Claude Code antes de devolver o terminal.
    let _ = tokio::time::timeout(Duration::from_secs(6), app.encerrar_tudo()).await;
    restaurar_terminal(aprimorado);
    resultado
}
