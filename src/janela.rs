//! Modo janela (``--janela``): o rtc numa janela própria, sem terminal.
//!
//! A tela é a mesma do modo terminal: o ratatui desenha a grade de células e o
//! ``ratatui-wgpu`` pinta essa grade na janela pela GPU. O winit entrega o teclado e o
//! mouse, que viram os mesmos ``KeyEvent``/``MouseEvent`` do crossterm que o app já
//! entende. As mensagens do app e do agente chegam pelo ``EventLoopProxy``, que acorda a
//! janela na hora.
//!
//! As imagens da conversa vão por cima do texto, pelo pós-processador de
//! ``crate::janela_imagens``: é por ele que o app sabe o tamanho da célula em pixels
//! (``App::celula_px``) e passa a reservar espaço para as imagens.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui_wgpu::{Builder, Dimensions, Font, WgpuBackend};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, KeyEvent as WKey, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{UserAttentionType, Window, WindowAttributes, WindowId};

use crate::app::{self, App, Msg};
use crate::agente::MsgAgente;
use crate::janela_imagens::{PosImagens, Ponte};

/// O tamanho da letra, em pontos, quando o GNOME não diz o dele.
const FONTE_PT_PADRAO: f64 = 13.0;
/// Quantos pontos a janela soma ao tamanho do sistema: a letra do tamanho do terminal ficava
/// pequena para ler a conversa inteira.
const PONTOS_A_MAIS: f64 = 1.0;
const TIQUE: Duration = Duration::from_millis(100);

/// As fontes de reserva, na ordem em que são tentadas, para os símbolos que a principal não tem
/// (``✓``, ``⚪``, ``ℹ``).
///
/// O ``ratatui-wgpu`` tira a largura da célula da menor largura de ``m`` entre todas as fontes e
/// encolhe os glifos mais largos que ela. Uma fonte sem ``m`` mede pelo glifo vazio: a Noto Sans
/// Symbols 2 baixava a célula de 8 para 6 px e encolhia tudo para 75% (as bordas ficavam com
/// frestas). Por isso ``criar_tela`` mede cada fonte e só usa as reservas e a negrito com ``m``
/// pelo menos tão largo quanto o da principal.
const FONTES_RESERVA: &[&str] = &["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];
const FONTES_NEGRITO_RESERVA: &[&str] = &["/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"];

/// A fonte monoespaçada do sistema (a do GNOME, ou a ``monospace`` do fontconfig): o arquivo da
/// regular, o da negrito e o tamanho em pontos.
struct FonteSistema {
    regular: Option<String>,
    negrito: Option<String>,
    pt: Option<f64>,
}

fn saida(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

fn fonte_do_sistema() -> FonteSistema {
    // ``'GoMono Nerd Font Mono 13'``: o nome e o tamanho em pontos.
    let gnome = saida("gsettings", &["get", "org.gnome.desktop.interface", "monospace-font-name"]).map(|s| s.trim_matches('\'').to_string());
    // O tamanho só existe quando a última palavra é um número: ``'Source Code Pro'`` é só nome.
    let (nome, pt) = match gnome.as_deref() {
        Some(s) => match s.rsplit_once(' ').and_then(|(n, t)| Some((n, t.parse::<f64>().ok()?))) {
            Some((n, pt)) => (n.to_string(), Some(pt)),
            None => (s.to_string(), None),
        },
        None => ("monospace".to_string(), None),
    };
    let arquivo = |padrao: &str| saida("fc-match", &["-f", "%{file}", padrao]).filter(|f| f.ends_with(".ttf") || f.ends_with(".otf"));
    FonteSistema { regular: arquivo(&nome), negrito: arquivo(&format!("{nome}:bold")), pt }
}

/// A fonte oficial do ecossistema rats (``rats_assets::FONT_FAMILY``, a Monaspice Xe Nerd Font
/// Mono), quando está instalada: os arquivos da regular e da negrito. O ``fc-match`` sempre
/// responde com alguma fonte, e por isso a família que ele achou tem de ser a pedida.
fn fonte_rats() -> Option<(String, Option<String>)> {
    let familia = rats_assets::FONT_FAMILY;
    let achada = |padrao: &str| {
        let f = saida("fc-match", &["-f", "%{family}\t%{file}", padrao])?;
        let (nomes, arquivo) = f.split_once('\t')?;
        (mesma_familia(nomes, familia) && (arquivo.ends_with(".ttf") || arquivo.ends_with(".otf"))).then(|| arquivo.to_string())
    };
    Some((achada(familia)?, achada(&format!("{familia}:bold"))))
}

/// Se uma das famílias que o ``fc-match`` deu (separadas por vírgula) é ``familia``, comparando
/// como o fontconfig compara: sem os espaços e sem caixa. O Nerd Fonts instala a fonte oficial
/// como "MonaspiceXe Nerd Font Mono", e não com o espaço do nome da identidade visual.
fn mesma_familia(nomes: &str, familia: &str) -> bool {
    let normal = |s: &str| s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect::<String>();
    let alvo = normal(familia);
    nomes.split(',').any(|n| normal(n) == alvo)
}

enum Evento {
    App(Msg),
    Agente(MsgAgente),
    /// Uma imagem ficou pronta para subir para a GPU.
    Redesenhar,
}

type Tela = Terminal<WgpuBackend<'static, 'static, PosImagens>>;

struct Janela {
    app: App,
    runtime: Arc<tokio::runtime::Runtime>,
    window: Option<Arc<Window>>,
    tela: Option<Tela>,
    /// O texto e o fundo com que a tela foi criada: são as cores das células sem cor própria, e
    /// a borda fora da grade é do fundo.
    cores_da_tela: (ratatui::style::Color, ratatui::style::Color),
    /// Os arquivos de fonte já lidos, vivos até o fim do programa (o backend pede ``'static``).
    fontes_lidas: HashMap<String, Option<&'static [u8]>>,
    mods: ModifiersState,
    ponteiro: PhysicalPosition<f64>,
    /// Fração de linha de rolagem que ainda não deu um evento.
    rolagem: f64,
    /// O botão esquerdo está apertado e a célula onde o ponteiro estava: andar para outra célula
    /// com ele apertado é arrastar (a seleção de texto).
    arrastando: Option<(u16, u16)>,
    proximo_tique: Instant,
    ultimo_desenho: Instant,
    erro: Option<anyhow::Error>,
    /// O token de ativação do lançador, gasto na criação da janela.
    token: Option<TokenAtivacao>,
    /// Acorda a janela de outra thread (a das imagens).
    proxy: EventLoopProxy<Evento>,
}

/// O token de ativação que o lançador (o menu do GNOME) deixa no ambiente quando o atalho tem
/// ``StartupNotify=true``. A janela criada com ele ganha o foco e encerra o cursor de
/// carregamento; sem ele, o Wayland abre a janela sem foco e avisa "rtc está pronto".
pub struct TokenAtivacao {
    wayland: Option<String>,
    x11: Option<String>,
}

const VAR_TOKEN_WAYLAND: &str = "XDG_ACTIVATION_TOKEN";
const VAR_TOKEN_X11: &str = "DESKTOP_STARTUP_ID";

/// Tira o token de ativação do ambiente, para os processos filhos (o Claude Code e o que ele
/// abrir) não o herdarem. Tem de rodar no começo do ``main``, antes do runtime do tokio criar
/// as threads: mexer no ambiente com outras threads vivas é inseguro.
pub fn tomar_token_de_ativacao() -> TokenAtivacao {
    let token = TokenAtivacao { wayland: std::env::var(VAR_TOKEN_WAYLAND).ok(), x11: std::env::var(VAR_TOKEN_X11).ok() };
    // SAFETY: o main chama esta função antes de criar o runtime do tokio e qualquer outra
    // thread, então ninguém lê o ambiente ao mesmo tempo.
    unsafe {
        std::env::remove_var(VAR_TOKEN_WAYLAND);
        std::env::remove_var(VAR_TOKEN_X11);
    }
    token
}

/// A largura da célula que a fonte daria com a letra de ``px`` de altura, na mesma conta do
/// ``ratatui-wgpu``: o avanço do ``m`` (ou do glifo vazio, se não houver ``m``) na escala da altura.
fn largura_m(dados: &[u8], px: u32) -> Option<u32> {
    let face = ttf_parser::Face::parse(dados, 0).ok()?;
    let glifo = face.glyph_index('m').unwrap_or(ttf_parser::GlyphId(0));
    let avanco = face.glyph_hor_advance(glifo).unwrap_or_default() as f32;
    Some((avanco * (px as f32 / face.height() as f32)) as u32)
}

impl Janela {
    /// Lê um arquivo de fonte uma vez só e o deixa vivo até o fim do programa.
    fn ler_fonte(&mut self, caminho: &str) -> Option<&'static [u8]> {
        *self.fontes_lidas.entry(caminho.to_string()).or_insert_with(|| std::fs::read(caminho).ok().map(|d| &*Box::leak(d.into_boxed_slice())))
    }

    fn criar_tela(&mut self, window: Arc<Window>) -> anyhow::Result<Tela> {
        let sistema = fonte_do_sistema();
        let escolhida = std::env::var("RTC_FONTE").ok();
        // O ``RTC_FONTE_PX`` vale como veio; o tamanho do sistema, ou o padrão quando o
        // GNOME não diz o dele, ganha ``PONTOS_A_MAIS``.
        let do_sistema = (sistema.pt.unwrap_or(FONTE_PT_PADRAO) + PONTOS_A_MAIS) * 96.0 / 72.0;
        let px = std::env::var("RTC_FONTE_PX").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(do_sistema);
        let px = (px * window.scale_factor()).round().max(6.0) as u32;

        // A principal é a primeira que abrir: a escolhida no ``RTC_FONTE``, a oficial do rats, a
        // do sistema ou uma das reservas.
        // A oficial só entra se a regular dela abre de verdade; senão, vale a do sistema inteira
        // (a regular e a negrito), sem misturar a negrito da oficial com outra família.
        let rats = if escolhida.is_none() { fonte_rats() } else { None };
        let rats = rats.filter(|(regular, _)| self.ler_fonte(regular).is_some_and(|d| Font::new(d).is_some() && largura_m(d, px).is_some()));
        let (principal, negrito_sistema) = match (escolhida, rats) {
            (Some(e), _) => (Some(e), None),
            (None, Some((regular, negrito))) => (Some(regular), negrito),
            (None, None) => (sistema.regular, sistema.negrito),
        };
        let candidatas: Vec<String> = principal.into_iter().chain(FONTES_RESERVA.iter().map(|c| c.to_string())).collect();
        let mut lidas = Vec::new();
        for c in &candidatas {
            if let Some(d) = self.ler_fonte(c)
                && let (Some(f), Some(l)) = (Font::new(d), largura_m(d, px))
            {
                lidas.push((f, l));
            }
        }
        let largura = lidas.first().map(|(_, l)| *l).ok_or_else(|| anyhow::anyhow!("nenhuma fonte monoespaçada encontrada (instale fonts-dejavu)"))?;
        // Uma fonte mais estreita que a principal encolheria a célula e todos os glifos.
        let larga = |l: u32| l >= largura;
        let regulares: Vec<Font<'static>> = lidas.into_iter().enumerate().filter(|(i, (_, l))| *i == 0 || larga(*l)).map(|(_, (f, _))| f).collect();
        let mut negritos = Vec::new();
        for c in negrito_sistema.into_iter().chain(FONTES_NEGRITO_RESERVA.iter().map(|c| c.to_string())) {
            if let Some(d) = self.ler_fonte(&c)
                && let (Some(f), Some(l)) = (Font::new(d), largura_m(d, px))
                && larga(l)
            {
                negritos.push(f);
            }
        }

        let tam = window.inner_size();
        let p = self.app.paleta;
        // A thread das imagens acorda a janela quando uma fica pronta.
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        let ponte = Ponte {
            quadro: self.app.quadro_imagens.clone(),
            acordar: Arc::new(move || {
                if let Ok(p) = proxy.lock() {
                    let _ = p.send_event(Evento::Redesenhar);
                }
            }),
        };
        // A principal entra também como a primeira da lista: a fonte do construtor só vale como
        // último recurso, e a ``with_fonts`` reordenaria as de reserva pela largura.
        let backend = futures::executor::block_on(
            Builder::<PosImagens>::from_font_and_user_data(regulares[0].clone(), ponte)
                .with_regular_fonts(regulares)
                .with_bold_fonts(negritos)
                .with_font_size_px(px)
                .with_fg_color(p.fg)
                .with_bg_color(p.fundo)
                .with_width_and_height(Dimensions {
                    width: NonZeroU32::new(tam.width.max(1)).unwrap(),
                    height: NonZeroU32::new(tam.height.max(1)).unwrap(),
                })
                .build_with_target(window),
        )?;
        self.cores_da_tela = (p.fg, p.fundo);
        Ok(Terminal::new(backend)?)
    }

    /// Refaz a tela: a escala da tela mudou (o tamanho da letra em pixels) ou o texto e o fundo
    /// do tema, que o backend só recebe ao ser criado. A superfície antiga sai antes de a nova ser criada na mesma janela.
    fn refazer_tela(&mut self) {
        let Some(window) = self.window.clone() else { return };
        self.tela = None;
        match self.criar_tela(window) {
            Ok(t) => self.tela = Some(t),
            Err(e) => self.erro = Some(e),
        }
        self.app.sujo = true;
    }

    /// Célula (coluna, linha) sob o ponteiro.
    fn celula(&mut self) -> Option<(u16, u16)> {
        let tela = self.tela.as_mut()?;
        let t = tela.backend_mut().window_size().ok()?;
        let (cols, lins) = (t.columns_rows.width.max(1), t.columns_rows.height.max(1));
        // A grade começa no canto e a sobra fica à direita e embaixo: a divisão inteira dá a
        // largura exata da célula.
        let (cw, ch) = ((t.pixels.width / cols).max(1) as f64, (t.pixels.height / lins).max(1) as f64);
        let (x, y) = (self.ponteiro.x.max(0.0), self.ponteiro.y.max(0.0));
        Some((((x / cw) as u16).min(cols - 1), ((y / ch) as u16).min(lins - 1)))
    }

    fn mouse(&mut self, kind: MouseEventKind) {
        let Some((column, row)) = self.celula() else { return };
        self.app.mouse(MouseEvent { kind, column, row, modifiers: modificadores(self.mods) });
    }

    fn desenhar(&mut self) {
        // Com o seletor de tema aberto, o fundo é uma prévia: a tela só se refaz quando ele fecha
        // (veja ``app::seletor_temas``).
        if self.app.seletor_temas.is_none() && (self.app.paleta.fg, self.app.paleta.fundo) != self.cores_da_tela {
            self.refazer_tela();
        }
        let Some(tela) = self.tela.as_mut() else { return };
        // O tamanho da célula em pixels: a grade começa no canto, e a divisão inteira dá a
        // largura exata dela (a sobra fica à direita e embaixo).
        if let Ok(t) = tela.backend_mut().window_size() {
            let (cols, lins) = (t.columns_rows.width.max(1) as u32, t.columns_rows.height.max(1) as u32);
            self.app.celula_px = Some(((t.pixels.width as u32 / cols).max(1), (t.pixels.height as u32 / lins).max(1)));
        }
        if let Err(e) = tela.draw(|f| app::desenho::desenhar(f, &mut self.app)) {
            self.erro = Some(e.into());
        }
        self.app.sujo = false;
        self.ultimo_desenho = Instant::now();
    }

    /// Pede um quadro novo se o app mudou, e trata o sino e a saída.
    fn depois_de_evento(&mut self, el: &ActiveEventLoop) {
        if std::mem::take(&mut self.app.sino)
            && let Some(w) = &self.window
        {
            w.request_user_attention(Some(UserAttentionType::Informational));
        }
        if std::mem::take(&mut self.app.pedir_foco)
            && let Some(w) = &self.window
        {
            // No X11, os dois mandam o ``_NET_ACTIVE_WINDOW``, mas o ``focus_window`` não faz nada
            // com a janela minimizada.
            if w.is_minimized() == Some(true) {
                w.set_minimized(false);
            } else {
                w.focus_window();
            }
        }
        if self.app.sair || self.erro.is_some() {
            self.encerrar(el);
            return;
        }
        if self.app.sujo
            && let Some(w) = &self.window
        {
            w.request_redraw();
        }
    }

    fn encerrar(&mut self, el: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.set_visible(false);
        }
        // Fecha os processos do Claude Code antes de sair, como no modo terminal.
        let rt = self.runtime.clone();
        let _ = rt.block_on(tokio::time::timeout(Duration::from_secs(6), self.app.encerrar_tudo()));
        el.exit();
    }

    fn tecla(&mut self, ev: WKey) {
        let mods = modificadores(self.mods);
        // A tecla morta com Ctrl ou Alt vira atalho (o ``^``` do ABNT2), mas o winit já a pôs na
        // composição: sem limpar, a vogal seguinte sairia acentuada (``ècho``).
        if matches!(ev.logical_key, Key::Dead(_))
            && mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && let Some(w) = &self.window
        {
            w.reset_dead_keys();
        }
        let kind = match (ev.state, ev.repeat) {
            (ElementState::Released, _) => KeyEventKind::Release,
            (ElementState::Pressed, true) => KeyEventKind::Repeat,
            (ElementState::Pressed, false) => KeyEventKind::Press,
        };
        // Uma tecla pode produzir mais de uma letra: a tecla morta que não combina com a
        // seguinte (``´`` + ``t`` dá ``´t``). Cada letra vai como uma tecla, como no terminal.
        if kind != KeyEventKind::Release
            && !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && let Some(texto) = ev.text.as_deref().filter(|t| t.chars().count() > 1)
        {
            for c in texto.chars().filter(|c| !c.is_control()) {
                self.app.tecla(KeyEvent { code: KeyCode::Char(c), modifiers: KeyModifiers::NONE, kind, state: KeyEventState::NONE });
            }
            return;
        }
        let Some((code, mods)) = codigo(&ev, mods) else { return };
        self.app.tecla(KeyEvent { code, modifiers: mods, kind, state: KeyEventState::NONE });
    }
}

fn modificadores(m: ModifiersState) -> KeyModifiers {
    let mut k = KeyModifiers::NONE;
    if m.shift_key() {
        k |= KeyModifiers::SHIFT;
    }
    if m.control_key() {
        k |= KeyModifiers::CONTROL;
    }
    if m.alt_key() {
        k |= KeyModifiers::ALT;
    }
    if m.super_key() {
        k |= KeyModifiers::SUPER;
    }
    k
}

/// A tecla do winit no formato do crossterm, como um terminal a mandaria.
fn codigo(ev: &WKey, mods: KeyModifiers) -> Option<(KeyCode, KeyModifiers)> {
    let code = match &ev.logical_key {
        Key::Named(n) => match n {
            NamedKey::Enter => KeyCode::Enter,
            NamedKey::Escape => KeyCode::Esc,
            NamedKey::Tab if mods.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
            NamedKey::Tab => KeyCode::Tab,
            NamedKey::Backspace => KeyCode::Backspace,
            NamedKey::Delete => KeyCode::Delete,
            // Shift+Insert vai como é: o prompt cola com ele, e o terminal embutido também.
            NamedKey::Insert => KeyCode::Insert,
            NamedKey::ArrowUp => KeyCode::Up,
            NamedKey::ArrowDown => KeyCode::Down,
            NamedKey::ArrowLeft => KeyCode::Left,
            NamedKey::ArrowRight => KeyCode::Right,
            NamedKey::Home => KeyCode::Home,
            NamedKey::End => KeyCode::End,
            NamedKey::PageUp => KeyCode::PageUp,
            NamedKey::PageDown => KeyCode::PageDown,
            NamedKey::Space => KeyCode::Char(' '),
            NamedKey::F1 => KeyCode::F(1),
            NamedKey::F2 => KeyCode::F(2),
            NamedKey::F3 => KeyCode::F(3),
            NamedKey::F4 => KeyCode::F(4),
            NamedKey::F5 => KeyCode::F(5),
            NamedKey::F6 => KeyCode::F(6),
            NamedKey::F7 => KeyCode::F(7),
            NamedKey::F8 => KeyCode::F(8),
            NamedKey::F9 => KeyCode::F(9),
            NamedKey::F10 => KeyCode::F(10),
            NamedKey::F11 => KeyCode::F(11),
            NamedKey::F12 => KeyCode::F(12),
            _ => return None,
        },
        // Com Ctrl ou Alt, a tecla morta vale como a letra: no ABNT2 a crase é morta, e o ``^```
        // do terminal embutido chega assim.
        Key::Dead(Some(c)) if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => KeyCode::Char(*c),
        Key::Character(s) => {
            // Com Ctrl ou Alt vale a tecla (``q`` de Ctrl+Q); sem eles, o texto que ela
            // produz, que já traz o acento das teclas mortas (``é``).
            let fonte = if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) { Some(s.as_str()) } else { ev.text.as_deref().or(Some(s.as_str())) };
            let c = fonte?.chars().next()?;
            if c.is_control() {
                return None;
            }
            // O terminal manda a letra maiúscula sem o Shift para os atalhos com Ctrl.
            let c = if mods.contains(KeyModifiers::CONTROL) { c.to_ascii_lowercase() } else { c };
            KeyCode::Char(c)
        }
        _ => return None,
    };
    // Um caractere já traz o Shift em si (``A``); o crossterm não marca SHIFT nele.
    let mods = match code {
        KeyCode::Char(_) if !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => mods - KeyModifiers::SHIFT,
        _ => mods,
    };
    Some((code, mods))
}

impl ApplicationHandler<Evento> for Janela {
    fn new_events(&mut self, el: &ActiveEventLoop, causa: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = causa {
            self.app.tique();
            if self.app.animando() || self.ultimo_desenho.elapsed() >= Duration::from_secs(15) {
                self.app.sujo = true;
            }
            self.proximo_tique = Instant::now() + TIQUE;
            self.depois_de_evento(el);
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.proximo_tique));
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut atributos = WindowAttributes::default().with_title("rtc").with_maximized(true);
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            atributos = WindowAttributesExtWayland::with_name(atributos, "rtc", "rtc");
        }
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        {
            use winit::platform::x11::WindowAttributesExtX11;
            atributos = WindowAttributesExtX11::with_name(atributos, "rtc", "rtc");
        }
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
        if let Some(token) = self.token.take() {
            use winit::platform::startup_notify::WindowAttributesExtStartupNotify;
            use winit::platform::wayland::ActiveEventLoopExtWayland;
            if let Some(t) = if el.is_wayland() { token.wayland } else { token.x11 } {
                atributos = atributos.with_activation_token(winit::window::ActivationToken::from_raw(t));
            }
        }
        let window = match el.create_window(atributos) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.erro = Some(e.into());
                return el.exit();
            }
        };
        match self.criar_tela(window.clone()) {
            Ok(t) => self.tela = Some(t),
            Err(e) => {
                self.erro = Some(e);
                return el.exit();
            }
        }
        window.set_maximized(true);
        self.window = Some(window.clone());
        self.app.sujo = true;
        window.request_redraw();
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: Evento) {
        match ev {
            Evento::App(m) => self.app.receber(m),
            Evento::Agente(m) => self.app.receber_agente(m),
            Evento::Redesenhar => {
                self.app.sujo = true;
                return self.depois_de_evento(el);
            }
        }
        let terminal = std::mem::take(&mut self.app.terminal_mudou);
        // Como no modo terminal: o que chega aos pedaços espera o próximo tique para
        // redesenhar, exceto a saída e o terminal embutido (o eco do que se digita). O winit
        // junta os pedidos de quadro, e o terminal não desenha mais que a tela mostra.
        if self.app.sair || terminal {
            self.depois_de_evento(el);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => self.app.sair = true,
            WindowEvent::RedrawRequested => self.desenhar(),
            WindowEvent::Resized(t) => {
                if let Some(tela) = self.tela.as_mut() {
                    tela.backend_mut().resize(t.width, t.height);
                    let _ = tela.autoresize();
                }
                self.app.sujo = true;
            }
            WindowEvent::ScaleFactorChanged { .. } => self.refazer_tela(),
            WindowEvent::Focused(f) => {
                self.app.app_focado = f;
                // Sem o foco, o soltar do botão pode não chegar: o arrasto acaba aqui, senão só
                // passar o mouse por cima depois estenderia a seleção.
                if !f {
                    self.arrastando = None;
                    self.app.largar_arrasto_grupo();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => self.tecla(event),
            WindowEvent::CursorMoved { position, .. } => {
                self.ponteiro = position;
                // O winit manda o movimento em pixels; o app só quer saber quando muda de célula,
                // como o terminal manda.
                let Some(antes) = self.arrastando else { return };
                let Some(agora) = self.celula() else { return };
                if agora == antes {
                    return;
                }
                self.arrastando = Some(agora);
                self.mouse(MouseEventKind::Drag(MouseButton::Left));
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                let b = match button {
                    winit::event::MouseButton::Left => MouseButton::Left,
                    winit::event::MouseButton::Right => MouseButton::Right,
                    winit::event::MouseButton::Middle => MouseButton::Middle,
                    _ => return,
                };
                if b == MouseButton::Left {
                    self.arrastando = self.celula();
                }
                self.mouse(MouseEventKind::Down(b));
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: winit::event::MouseButton::Left, .. } => {
                self.arrastando = None;
                self.mouse(MouseEventKind::Up(MouseButton::Left));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // Uma linha da roda vira um evento de rolagem, como no terminal. O touchpad manda
                // frações de linha (X11) ou pixels (Wayland), que se juntam até dar uma linha.
                let passo_px = 20.0 * self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0);
                self.rolagem += match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / passo_px,
                };
                let linhas = self.rolagem.trunc();
                self.rolagem -= linhas;
                let kind = if linhas > 0.0 { MouseEventKind::ScrollUp } else { MouseEventKind::ScrollDown };
                for _ in 0..(linhas.abs() as usize).min(10) {
                    self.mouse(kind);
                }
            }
            WindowEvent::DroppedFile(caminho) => self.app.colar(caminho.to_string_lossy().into_owned()),
            _ => return,
        }
        self.depois_de_evento(el);
    }
}

/// Roda o rtc numa janela. Volta quando a janela fecha.
pub fn rodar(cfg: app::Config, runtime: tokio::runtime::Runtime, token: TokenAtivacao) -> anyhow::Result<()> {
    let runtime = Arc::new(runtime);
    let resultado = {
        let _dentro = runtime.enter();
        rodar_janela(cfg, runtime.clone(), token)
    };
    // Como no modo terminal: não espera tarefas presas em leituras de disco ou da área de
    // transferência. Derrubar o runtime pelo Drop esperaria por elas para sempre.
    if let Ok(runtime) = Arc::try_unwrap(runtime) {
        runtime.shutdown_timeout(Duration::from_millis(200));
    }
    resultado
}

fn rodar_janela(mut cfg: app::Config, runtime: Arc<tokio::runtime::Runtime>, token: TokenAtivacao) -> anyhow::Result<()> {
    let el: EventLoop<Evento> = EventLoop::with_user_event().build()?;
    // A janela se põe na frente no clique da notificação, menos no Wayland: lá, só um token de
    // ativação põe uma janela que já existe na frente, e o winit só o usa ao criar a janela (o
    // ``focus_window`` de lá não faz nada). A notificação fica sem a ação, e o GNOME continua
    // focando o app no clique.
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    {
        use winit::platform::wayland::EventLoopExtWayland;
        cfg.notificacao_abre_sessao = !el.is_wayland();
    }

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (tx_agente, mut rx_agente) = tokio::sync::mpsc::unbounded_channel();
    let proxy: EventLoopProxy<Evento> = el.create_proxy();
    let p = proxy.clone();
    runtime.spawn(async move {
        while let Some(m) = rx.recv().await {
            if p.send_event(Evento::App(m)).is_err() {
                break;
            }
        }
    });
    runtime.spawn(async move {
        while let Some(m) = rx_agente.recv().await {
            if proxy.send_event(Evento::Agente(m)).is_err() {
                break;
            }
        }
    });

    let mut app = App::new(cfg, tx, tx_agente);
    app.iniciar();
    let mut janela = Janela {
        cores_da_tela: (app.paleta.fg, app.paleta.fundo),
        app,
        runtime,
        window: None,
        tela: None,
        fontes_lidas: HashMap::new(),
        mods: ModifiersState::empty(),
        ponteiro: PhysicalPosition::new(0.0, 0.0),
        rolagem: 0.0,
        arrastando: None,
        proximo_tique: Instant::now() + TIQUE,
        ultimo_desenho: Instant::now(),
        erro: None,
        token: Some(token),
        proxy: el.create_proxy(),
    };
    el.run_app(&mut janela)?;
    match janela.erro.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod testes {
    use super::mesma_familia;

    /// O nome que o Nerd Fonts instala, sem o espaço, e o apelido curto contam como a fonte
    /// oficial; outra família, não.
    #[test]
    fn familia_oficial_sem_espacos_e_sem_caixa() {
        let oficial = rats_assets::FONT_FAMILY;
        assert!(mesma_familia("MonaspiceXe Nerd Font Mono,MonaspiceXe NFM", oficial));
        assert!(mesma_familia("monaspice xe nerd font mono", oficial));
        assert!(!mesma_familia("MonaspiceXe Nerd Font,MonaspiceXe NF", oficial));
        assert!(!mesma_familia("DejaVu Sans Mono", oficial));
    }
}
