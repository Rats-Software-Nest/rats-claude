//! O terminal embutido: um shell de verdade num PTY, como o terminal do VS Code.
//!
//! A emulação (o que cada sequência de escape faz na tela, o histórico, os modos de tecla) é a
//! do ``alacritty_terminal``, o motor do Alacritty. Ele lê o PTY numa thread própria e mantém a
//! grade atrás de um mutex; daqui saem só três coisas para o app: a tecla em bytes, o texto
//! colado e o desenho da grade num ``Buffer`` do ratatui, com as cores da ``Paleta``.
//!
//! Fica na biblioteca, sem nada da tela do app, para os testes rodarem um ``sh`` de verdade.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty::{self, Options, Shell};
use alacritty_terminal::vte::ansi::{Color as CorAnsi, CursorShape, NamedColor};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

use crate::tema::{CoresTerminal, Paleta};

/// Quantas linhas o histórico guarda.
const HISTORICO: usize = 10_000;

/// O que o terminal avisa ao app, da thread que lê o PTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aviso {
    /// A tela mudou. Só sai outro depois de o app chamar ``visto``, para não inundar o canal
    /// quando um programa escreve muito.
    Mudou,
    /// O programa tocou o sino.
    Sino,
    /// O shell saiu.
    Saiu,
}

type Avisar = Arc<dyn Fn(Aviso) + Send + Sync>;

/// Recebe os eventos do emulador. As respostas que o emulador manda ao programa (a posição do
/// cursor, por exemplo) voltam ao PTY por aqui.
#[derive(Clone)]
struct Ouvinte {
    avisar: Avisar,
    pendente: Arc<AtomicBool>,
    titulo: Arc<Mutex<String>>,
    /// O canal do PTY só existe depois do ``Term``, que já precisa do ouvinte.
    canal: Arc<OnceLock<EventLoopSender>>,
    saiu: Arc<AtomicBool>,
    cores: Arc<Mutex<CoresRespondidas>>,
}

/// As cores que o terminal dá a um programa que pergunta por elas (OSC 4, 10, 11 e 12): as do
/// tema. Sem a resposta, o ``nvim``, o ``claude`` e outros supõem fundo escuro e, num tema claro,
/// escrevem em cinza-claro sobre o papel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoresRespondidas {
    pub frente: (u8, u8, u8),
    pub fundo: (u8, u8, u8),
    /// As 256 indexadas como a tela as pinta: as 16 ANSI do tema, e as outras como são, ou num
    /// tom do fósforo.
    pub indexadas: [(u8, u8, u8); 256],
    pub clara: bool,
}

impl CoresRespondidas {
    pub fn do_tema(p: &Paleta, ct: &CoresTerminal) -> Self {
        let tupla = |c: Color| match c {
            Color::Rgb(r, g, b) => (r, g, b),
            _ => (0, 0, 0),
        };
        let indexadas = std::array::from_fn(|i| tupla(cor(CorAnsi::Indexed(i as u8), p, ct, true)));
        CoresRespondidas { frente: tupla(p.fg), fundo: tupla(p.fundo), indexadas, clara: p.clara() }
    }

    /// A cor pelo índice do ``alacritty_terminal``: 0 a 255 as indexadas, depois o texto, o fundo
    /// e o cursor.
    fn de(&self, indice: usize) -> Option<(u8, u8, u8)> {
        match indice {
            0..=255 => Some(self.indexadas[indice]),
            i if i == NamedColor::Background as usize => Some(self.fundo),
            i if i == NamedColor::Foreground as usize || i == NamedColor::Cursor as usize => Some(self.frente),
            _ => None,
        }
    }
}

impl Ouvinte {
    /// O shell acabou (ou a thread do PTY parou): o aviso sai uma vez só.
    fn avisar_saida(&self) {
        if !self.saiu.swap(true, Ordering::SeqCst) {
            (self.avisar)(Aviso::Saiu);
        }
    }
}

impl EventListener for Ouvinte {
    fn send_event(&self, ev: Event) {
        match ev {
            Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => {
                if !self.pendente.swap(true, Ordering::SeqCst) {
                    (self.avisar)(Aviso::Mudou);
                }
            }
            Event::Title(t) => *self.titulo.lock().unwrap() = t,
            Event::ResetTitle => self.titulo.lock().unwrap().clear(),
            Event::PtyWrite(texto) => {
                if let Some(c) = self.canal.get() {
                    let _ = c.send(Msg::Input(Cow::Owned(texto.into_bytes())));
                }
            }
            Event::Bell => (self.avisar)(Aviso::Sino),
            // Quando o shell sai, chegam o ``ChildExit`` (só com o status) e depois o ``Exit``
            // (sempre): o aviso sai uma vez, no ``Exit``.
            Event::Exit => self.avisar_saida(),
            Event::ColorRequest(indice, formato) => {
                let cor = self.cores.lock().unwrap().de(indice);
                if let (Some((r, g, b)), Some(c)) = (cor, self.canal.get()) {
                    let resposta = formato(alacritty_terminal::vte::ansi::Rgb { r, g, b });
                    let _ = c.send(Msg::Input(Cow::Owned(resposta.into_bytes())));
                }
            }
            // A área de transferência pelo OSC 52 e a pergunta do tamanho em pixels ficam sem
            // resposta, como num terminal que não as aceita.
            _ => {}
        }
    }
}

/// O tamanho da grade, no formato que o emulador pede.
#[derive(Clone, Copy)]
struct Tamanho {
    linhas: u16,
    colunas: u16,
}

impl Dimensions for Tamanho {
    fn total_lines(&self) -> usize {
        self.linhas as usize
    }
    fn screen_lines(&self) -> usize {
        self.linhas as usize
    }
    fn columns(&self) -> usize {
        self.colunas as usize
    }
}

impl Tamanho {
    fn janela(self) -> WindowSize {
        WindowSize { num_lines: self.linhas, num_cols: self.colunas, cell_width: 1, cell_height: 1 }
    }
}

pub struct Terminal {
    term: Arc<FairMutex<Term<Ouvinte>>>,
    canal: EventLoopSender,
    pendente: Arc<AtomicBool>,
    titulo: Arc<Mutex<String>>,
    tamanho: Tamanho,
    pid: u32,
    ouvinte: Ouvinte,
}

/// As variáveis que descrevem o terminal de fora (o tmux, o GNOME Terminal, o kitty…): o shell
/// do painel não roda dentro deles, e um ``tmux`` ou um ``nvim`` que as visse se enganaria.
const VARIAVEIS_DE_FORA: &[&str] = &[
    "TMUX",
    "TMUX_PANE",
    "STY",
    "VTE_VERSION",
    "GNOME_TERMINAL_SCREEN",
    "GNOME_TERMINAL_SERVICE",
    "KONSOLE_VERSION",
    "KONSOLE_DBUS_SESSION",
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "KITTY_LISTEN_ON",
    "WEZTERM_PANE",
    "WEZTERM_UNIX_SOCKET",
    "WT_SESSION",
    "ITERM_SESSION_ID",
    "ALACRITTY_SOCKET",
    "ALACRITTY_LOG",
    "LINES",
    "COLUMNS",
    // O app tira esta do ``claude`` das sessões; um ``claude`` aberto no painel também não é
    // uma sessão dentro de outra.
    "CLAUDECODE",
    // O alacritty_terminal marca o shell com o id da janela dele, que aqui não existe.
    "WINDOWID",
    "ALACRITTY_WINDOW_ID",
];

impl Terminal {
    /// Abre ``shell`` (sem ele, o ``$SHELL``, e sem esse, o ``/bin/sh``) num PTY na pasta
    /// ``cwd``, com a grade de ``linhas`` por ``colunas``. O ``config_claude`` é o
    /// ``CLAUDE_CONFIG_DIR`` da conta (``rats_claude::contas``), para um ``claude`` rodado no shell ser o
    /// da mesma conta das sessões, e sem as credenciais da máquina; ``None`` tira só a variável
    /// (a conta global).
    pub fn abrir(
        cwd: &str,
        shell: Option<&str>,
        config_claude: Option<&Path>,
        cores: CoresRespondidas,
        linhas: u16,
        colunas: u16,
        avisar: impl Fn(Aviso) + Send + Sync + 'static,
    ) -> io::Result<Terminal> {
        // O alacritty_terminal ignora um ``chdir`` que falha, e o shell abriria na pasta do app
        // (o clone, talvez) sem ninguém saber: uma pasta que sumiu (um worktree removido) é erro.
        if !std::path::Path::new(cwd).is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("a pasta não existe: {cwd}")));
        }
        let tamanho = Tamanho { linhas: linhas.max(2), colunas: colunas.max(2) };
        let programa = shell.map(str::to_string).or_else(|| std::env::var("SHELL").ok().filter(|s| !s.is_empty())).unwrap_or_else(|| "/bin/sh".into());
        // O shell abre pelo ``env``, que sempre roda: um shell que não existe só daria um painel
        // que abre e fecha. Ele é procurado antes, como o ``env`` faria.
        if !executavel(&programa) {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("o shell não existe ou não roda: {programa}")));
        }
        let mut env = HashMap::from([
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("COLORTERM".to_string(), "truecolor".to_string()),
            ("TERM_PROGRAM".to_string(), "rtc".to_string()),
            ("TERM_PROGRAM_VERSION".to_string(), env!("CARGO_PKG_VERSION").to_string()),
            // O texto e o fundo, pelo número ANSI: o ``vim`` e outros escolhem as cores por ele.
            ("COLORFGBG".to_string(), if cores.clara { "0;15" } else { "15;0" }.to_string()),
        ]);
        // O alacritty_terminal só acrescenta variáveis; para tirar as de fora, o shell abre pelo
        // ``env -u``, que some no ``exec`` (o pid continua o do shell).
        let mut args: Vec<String> = VARIAVEIS_DE_FORA.iter().flat_map(|v| ["-u".to_string(), v.to_string()]).collect();
        match config_claude {
            Some(pasta) => {
                env.insert("CLAUDE_CONFIG_DIR".to_string(), pasta.to_string_lossy().into_owned());
                args.extend(crate::contas::CREDENCIAIS_DO_AMBIENTE.iter().flat_map(|v| ["-u".to_string(), v.to_string()]));
            }
            None => args.extend(["-u".to_string(), "CLAUDE_CONFIG_DIR".to_string()]),
        }
        args.push(programa);
        let opcoes = Options { shell: Some(Shell::new("/usr/bin/env".into(), args)), working_directory: Some(PathBuf::from(cwd)), drain_on_exit: false, env };
        let pty = tty::new(&opcoes, tamanho.janela(), 0)?;
        let pid = pty.child().id();
        let pendente = Arc::new(AtomicBool::new(false));
        let titulo = Arc::new(Mutex::new(String::new()));
        let canal_pronto = Arc::new(OnceLock::new());
        let ouvinte = Ouvinte {
            avisar: Arc::new(avisar),
            pendente: pendente.clone(),
            titulo: titulo.clone(),
            canal: canal_pronto.clone(),
            saiu: Arc::new(AtomicBool::new(false)),
            cores: Arc::new(Mutex::new(cores)),
        };
        let config = Config { scrolling_history: HISTORICO, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &tamanho, ouvinte.clone())));
        let laco = EventLoop::new(term.clone(), ouvinte.clone(), pty, false, false)?;
        let canal = laco.channel();
        let _ = canal_pronto.set(canal.clone());
        let thread = laco.spawn();
        // A thread do PTY também para num erro de leitura ou escrita, sem o ``Exit``: quem
        // espera por ela avisa que o terminal acabou (o aviso sai uma vez só).
        let vigia = ouvinte.clone();
        std::thread::spawn(move || {
            let _ = thread.join();
            vigia.avisar_saida();
        });
        Ok(Terminal { term, canal, pendente, titulo, tamanho, pid, ouvinte })
    }

    /// O tema mudou: as perguntas de cor passam a ter as cores dele. O ``COLORFGBG`` fica o da
    /// abertura, porque o shell já o leu (o README avisa).
    pub fn informar_cores(&self, cores: CoresRespondidas) {
        *self.ouvinte.cores.lock().unwrap() = cores;
    }

    /// O app desenhou o que mudou: o próximo ``Mudou`` pode sair.
    pub fn visto(&self) {
        self.pendente.store(false, Ordering::SeqCst);
    }

    /// O título que o programa deu à janela (o ``zsh`` e o ``bash`` costumam pôr a pasta).
    pub fn titulo(&self) -> String {
        self.titulo.lock().unwrap().clone()
    }

    /// A pasta em que o shell está agora (no Linux, pelo ``/proc``).
    pub fn pasta(&self) -> Option<String> {
        std::fs::read_link(format!("/proc/{}/cwd", self.pid)).ok().map(|p| p.to_string_lossy().into_owned())
    }

    /// Manda bytes ao programa, voltando a tela ao fim do histórico, como num terminal.
    pub fn escrever(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.term.lock().scroll_display(Scroll::Bottom);
        self.mandar(Msg::Input(Cow::Owned(bytes)));
    }

    /// Manda à thread do PTY. Se ela parou sem o shell avisar (um erro de leitura ou escrita no
    /// PTY), o painel fica sabendo que o terminal acabou, em vez de engolir as teclas.
    fn mandar(&self, msg: Msg) {
        if self.canal.send(msg).is_err() {
            self.ouvinte.avisar_saida();
        }
    }

    /// O programa está na tela alternativa (um ``less``, um ``vim``), sem histórico para rolar.
    pub fn tela_alternativa(&self) -> bool {
        self.term.lock().mode().contains(TermMode::ALT_SCREEN)
    }

    /// Uma tecla, nos bytes que um xterm mandaria. Falso quando a tecla não tem tradução.
    pub fn tecla(&self, k: &KeyEvent) -> bool {
        let cursor_app = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        match bytes_da_tecla(k, cursor_app) {
            Some(b) => {
                self.escrever(b);
                true
            }
            None => false,
        }
    }

    /// Texto colado: entre as marcas do bracketed paste quando o programa as pediu.
    pub fn colar(&self, texto: &str) {
        let marcado = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        self.escrever(bytes_colados(texto, marcado));
    }

    /// A roda do mouse: rola o histórico; na tela alternativa (um ``less``, um ``vim``), manda
    /// setas, como os terminais fazem.
    pub fn rolar(&self, linhas: i32) {
        let mut term = self.term.lock();
        let modo = *term.mode();
        if modo.contains(TermMode::ALT_SCREEN) {
            if !modo.contains(TermMode::ALTERNATE_SCROLL) {
                return;
            }
            drop(term);
            let seta = if linhas > 0 { KeyCode::Up } else { KeyCode::Down };
            let um = bytes_da_tecla(&KeyEvent::from(seta), modo.contains(TermMode::APP_CURSOR)).unwrap_or_default();
            self.mandar(Msg::Input(Cow::Owned(um.repeat(linhas.unsigned_abs() as usize))));
            return;
        }
        term.scroll_display(Scroll::Delta(linhas));
    }

    /// Quantas linhas acima do fim a tela está (0: no fim).
    pub fn rolagem(&self) -> usize {
        self.term.lock().grid().display_offset()
    }

    /// Acerta a grade e o PTY ao tamanho do painel. Sem mudança, não faz nada.
    pub fn redimensionar(&mut self, linhas: u16, colunas: u16) {
        let novo = Tamanho { linhas: linhas.max(2), colunas: colunas.max(2) };
        if (novo.linhas, novo.colunas) == (self.tamanho.linhas, self.tamanho.colunas) {
            return;
        }
        self.tamanho = novo;
        self.term.lock().resize(novo);
        self.mandar(Msg::Resize(novo.janela()));
    }

    /// O texto da tela, linha a linha, sem os espaços do fim (para os testes e para ler).
    pub fn texto(&self) -> String {
        let term = self.term.lock();
        let grade = term.grid();
        let mut linhas = vec![];
        for l in 0..grade.screen_lines() {
            let linha = &grade[Line(l as i32)];
            let s: String = (0..grade.columns()).map(|c| linha[Column(c)].c).collect();
            linhas.push(s.trim_end().to_string());
        }
        while linhas.last().is_some_and(|l| l.is_empty()) {
            linhas.pop();
        }
        linhas.join("\n")
    }

    /// Desenha a tela (ou o trecho do histórico que está à vista) em ``area``. O cursor aparece
    /// invertido quando o painel tem o foco, e sublinhado quando não tem.
    pub fn desenhar(&self, buf: &mut Buffer, area: Rect, p: &Paleta, ct: &CoresTerminal, focado: bool) {
        let term = self.term.lock();
        let conteudo = term.renderable_content();
        let deslocamento = conteudo.display_offset as i32;
        for celula in conteudo.display_iter {
            let (linha, coluna) = (celula.point.line.0 + deslocamento, celula.point.column.0);
            if linha < 0 || linha >= area.height as i32 || coluna >= area.width as usize {
                continue;
            }
            let Some(c) = buf.cell_mut((area.x + coluna as u16, area.y + linha as u16)) else { continue };
            let flags = celula.flags;
            let (mut fg, mut bg) = (cor(celula.fg, p, ct, true), cor(celula.bg, p, ct, false));
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if ct.monocromatica {
                fg = contraste_no_fosforo(fg, bg, p, ct);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            c.set_fg(fg).set_bg(bg);
            let mut m = Modifier::empty();
            for (f, md) in [
                (Flags::BOLD, Modifier::BOLD),
                (Flags::ITALIC, Modifier::ITALIC),
                (Flags::DIM, Modifier::DIM),
                (Flags::STRIKEOUT, Modifier::CROSSED_OUT),
            ] {
                if flags.contains(f) {
                    m |= md;
                }
            }
            if flags.intersects(Flags::ALL_UNDERLINES) {
                m |= Modifier::UNDERLINED;
            }
            c.modifier = m;
            // A segunda metade de um caractere largo fica em branco, como o ratatui faz: o
            // desenho pula essa célula, que o caractere da anterior já cobre.
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) || celula.c.is_control() {
                c.set_char(' ');
                continue;
            }
            match celula.zerowidth() {
                Some(extras) => {
                    let s: String = std::iter::once(celula.c).chain(extras.iter().copied()).collect();
                    c.set_symbol(&s);
                }
                None => {
                    c.set_char(celula.c);
                }
            }
        }
        let cursor = conteudo.cursor;
        if cursor.shape == CursorShape::Hidden {
            return;
        }
        let Point { line, column } = cursor.point;
        let linha = line.0 + deslocamento;
        if linha >= 0
            && linha < area.height as i32
            && column.0 < area.width as usize
            && let Some(c) = buf.cell_mut((area.x + column.0 as u16, area.y + linha as u16))
        {
            // As cores trocam na mão: o ``REVERSED`` desfaria a troca de uma célula que já vem
            // invertida (a seleção do ``less``, o modo visual do ``vim``), e o cursor sumiria.
            if focado {
                let (fg, bg) = (c.fg, c.bg);
                c.set_fg(bg).set_bg(if fg == bg { p.fg } else { fg });
            } else {
                c.modifier.insert(Modifier::UNDERLINED);
            }
        }
    }
}

impl Drop for Terminal {
    /// Para a thread do PTY; ao sair, ela manda SIGHUP ao shell e espera ele terminar.
    fn drop(&mut self) {
        let _ = self.canal.send(Msg::Shutdown);
    }
}

/// A cor de uma célula. As 16 ANSI e as do texto e do fundo vêm da paleta; as outras (as 256 e
/// as RGB) são as do programa, exceto numa paleta de fósforo, onde viram um tom dela.
pub fn cor(c: CorAnsi, p: &Paleta, ct: &CoresTerminal, frente: bool) -> Color {
    use NamedColor as N;
    let direta = match c {
        CorAnsi::Named(n) => {
            return match n {
                N::Foreground | N::Cursor => p.fg,
                N::BrightForeground => p.brilho,
                N::DimForeground => p.apagado,
                // O fundo da conversa, e não o dos painéis (``superficie``), que nos temas de fora
                // é o preto ANSI e apagaria o texto preto (nos e-ink, o preto é outro tom).
                N::Background => p.fundo,
                // As escuras (``DimBlack``…) seguem a ordem das 8 primeiras ANSI; o escurecido
                // vem do ``DIM`` da célula.
                _ if (n as usize) < 16 => ct.ansi[n as usize],
                _ => ct.ansi[(n as usize).saturating_sub(N::DimBlack as usize) % 8],
            };
        }
        CorAnsi::Indexed(i) if i < 16 => return ct.ansi[i as usize],
        CorAnsi::Indexed(i) => rgb_do_indice(i),
        CorAnsi::Spec(rgb) => (rgb.r, rgb.g, rgb.b),
    };
    if !ct.monocromatica {
        return Color::Rgb(direta.0, direta.1, direta.2);
    }
    // Fósforo: a luminância escolhe o tom.
    let (r, g, b) = (direta.0 as f32, direta.1 as f32, direta.2 as f32);
    let luz = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
    match luz {
        l if l < 0.18 => {
            if frente {
                p.linha
            } else {
                p.superficie2
            }
        }
        l if l < 0.45 => p.apagado,
        l if l < 0.8 => p.fg,
        _ => p.brilho,
    }
}

/// O programa existe e roda: um caminho, ou um nome achado no ``PATH``.
fn executavel(programa: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let roda = |p: &std::path::Path| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if programa.contains('/') {
        return roda(std::path::Path::new(programa));
    }
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| roda(&d.join(programa))))
}

/// Num fósforo, as cores ANSI caem em poucos tons, e texto e fundo podem cair no mesmo (o
/// branco sobre azul de um ``dialog`` vira âmbar sobre âmbar). Como num monitor de uma cor só,
/// um fundo aceso leva o texto escuro, e um fundo escuro, o texto aceso.
fn contraste_no_fosforo(fg: Color, bg: Color, p: &Paleta, ct: &CoresTerminal) -> Color {
    let escuro = |c: Color| [p.fundo, p.superficie, p.superficie2, p.linha, p.trilho, p.escuro, ct.ansi[0]].contains(&c);
    match (escuro(fg), escuro(bg)) {
        (false, false) => p.fundo,
        (true, true) => p.apagado,
        _ => fg,
    }
}

/// A cor de 16 a 255 da tabela do xterm: o cubo 6×6×6 e depois os 24 cinzas.
fn rgb_do_indice(i: u8) -> (u8, u8, u8) {
    if i >= 232 {
        let v = 8 + 10 * (i - 232);
        return (v, v, v);
    }
    let n = i - 16;
    let passo = |x: u8| if x == 0 { 0 } else { 55 + 40 * x };
    (passo(n / 36), passo((n / 6) % 6), passo(n % 6))
}

/// O texto colado nos bytes que vão ao programa. As quebras viram ``\r``, como a tecla Enter;
/// com o bracketed paste, o texto vai entre as marcas sem nenhum ESC dentro, como no xterm e no
/// Alacritty: tirar só as marcas deixaria um texto montado (``ESC[20`` + marca + ``1~``) formar
/// outra marca, fechar a colagem e mandar comandos.
pub fn bytes_colados(texto: &str, marcado: bool) -> Vec<u8> {
    let texto = texto.replace("\r\n", "\r").replace('\n', "\r");
    if !marcado {
        return texto.into_bytes();
    }
    let limpo = texto.replace('\x1b', "");
    let mut b = b"\x1b[200~".to_vec();
    b.extend(limpo.as_bytes());
    b.extend(b"\x1b[201~");
    b
}

/// Uma tecla nos bytes que um xterm mandaria. ``cursor_app``: o programa pediu as setas no modo
/// de aplicação (``ESC O A`` em vez de ``ESC [ A``), como o ``vim`` e o ``less`` pedem.
pub fn bytes_da_tecla(k: &KeyEvent, cursor_app: bool) -> Option<Vec<u8>> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
    // O modificador das teclas especiais no formato do xterm: ``ESC [ 1 ; m A``.
    let m = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let com_alt = |mut b: Vec<u8>| {
        if alt {
            b.insert(0, 0x1b);
        }
        b
    };
    let letra = |l: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{}", l as char).into_bytes()
        } else if cursor_app {
            vec![0x1b, b'O', l]
        } else {
            vec![0x1b, b'[', l]
        }
    };
    let til = |n: u8| -> Vec<u8> { if m > 1 { format!("\x1b[{n};{m}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() } };
    let b = match k.code {
        KeyCode::Char(c) if ctrl => {
            let byte = match c.to_ascii_lowercase() {
                l @ 'a'..='z' => l as u8 - b'a' + 1,
                '@' | ' ' | '2' | '`' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '-' | '7' | '/' => 0x1f,
                '8' | '?' => 0x7f,
                _ => return Some(com_alt(c.to_string().into_bytes())),
            };
            com_alt(vec![byte])
        }
        KeyCode::Char(c) => com_alt(c.to_string().into_bytes()),
        KeyCode::Enter => com_alt(vec![b'\r']),
        KeyCode::Tab if shift => b"\x1b[Z".to_vec(),
        KeyCode::Tab => com_alt(vec![b'\t']),
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace if ctrl => com_alt(vec![0x08]),
        KeyCode::Backspace => com_alt(vec![0x7f]),
        KeyCode::Esc => com_alt(vec![0x1b]),
        KeyCode::Up => letra(b'A'),
        KeyCode::Down => letra(b'B'),
        KeyCode::Right => letra(b'C'),
        KeyCode::Left => letra(b'D'),
        KeyCode::Home => letra(b'H'),
        KeyCode::End => letra(b'F'),
        KeyCode::Insert => til(2),
        KeyCode::Delete => til(3),
        KeyCode::PageUp => til(5),
        KeyCode::PageDown => til(6),
        KeyCode::F(n @ 1..=4) => {
            let l = b"PQRS"[n as usize - 1];
            if m > 1 { format!("\x1b[1;{m}{}", l as char).into_bytes() } else { vec![0x1b, b'O', l] }
        }
        KeyCode::F(n @ 5..=12) => til([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        _ => return None,
    };
    Some(b)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::tema::{cores_terminal, paleta};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn escuras() -> CoresRespondidas {
        CoresRespondidas::do_tema(&paleta("dracula"), &cores_terminal("dracula"))
    }

    /// Num tema claro, o shell recebe o ``COLORFGBG`` de fundo claro, e a pergunta do fundo (OSC
    /// 11) volta com o fundo do tema: a resposta chega como entrada, e o ``sh`` a mostra no eco.
    #[test]
    fn responde_as_perguntas_de_cor_com_o_tema() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let papel = CoresRespondidas::do_tema(&paleta("eink-papel"), &cores_terminal("eink-papel"));
        assert!(papel.clara && !escuras().clara);
        assert_eq!(papel.de(257), Some((0xC9, 0xC7, 0xC0)));
        assert_eq!(papel.de(0), Some((0x1B, 0x1A, 0x18)));
        assert_eq!(papel.de(196), Some((0xFF, 0x00, 0x00)));
        // Num fósforo, a resposta é o tom que a tela pinta, e não o vermelho da tabela do xterm.
        let ambar = CoresRespondidas::do_tema(&paleta("ambar"), &cores_terminal("ambar"));
        assert_ne!(ambar.de(196), Some((0xFF, 0x00, 0x00)));
        assert_eq!(papel.de(300), None);
        let t = Terminal::abrir(dir.path().to_str().unwrap(), Some("/bin/sh"), None, papel, 10, 60, move |a| {
            let _ = tx.send(a);
        })
        .unwrap();
        let esperar = |texto: &str| {
            let prazo = Instant::now() + Duration::from_secs(10);
            while !t.texto().contains(texto) {
                assert!(Instant::now() < prazo, "a tela não chegou a {texto}:\n{}", t.texto());
                let _ = rx.recv_timeout(Duration::from_millis(50));
                t.visto();
            }
        };
        t.escrever(b"echo \"[$COLORFGBG]\"\r".to_vec());
        esperar("[0;15]");
        t.escrever(b"printf '\\033]11;?\\007'\r".to_vec());
        esperar("11;rgb:c9c9/c7c7/c0c0");
    }

    fn k(c: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(c, m)
    }

    #[test]
    fn teclas_viram_os_bytes_do_xterm() {
        let n = KeyModifiers::NONE;
        assert_eq!(bytes_da_tecla(&k(KeyCode::Char('a'), n), false).unwrap(), b"a");
        assert_eq!(bytes_da_tecla(&k(KeyCode::Char('é'), n), false).unwrap(), "é".as_bytes());
        assert_eq!(bytes_da_tecla(&k(KeyCode::Char('c'), KeyModifiers::CONTROL), false).unwrap(), [3]);
        assert_eq!(bytes_da_tecla(&k(KeyCode::Char('b'), KeyModifiers::ALT), false).unwrap(), b"\x1bb");
        assert_eq!(bytes_da_tecla(&k(KeyCode::Enter, n), false).unwrap(), b"\r");
        assert_eq!(bytes_da_tecla(&k(KeyCode::Backspace, n), false).unwrap(), [0x7f]);
        assert_eq!(bytes_da_tecla(&k(KeyCode::Up, n), false).unwrap(), b"\x1b[A");
        assert_eq!(bytes_da_tecla(&k(KeyCode::Up, n), true).unwrap(), b"\x1bOA");
        assert_eq!(bytes_da_tecla(&k(KeyCode::Right, KeyModifiers::CONTROL), true).unwrap(), b"\x1b[1;5C");
        assert_eq!(bytes_da_tecla(&k(KeyCode::Delete, n), false).unwrap(), b"\x1b[3~");
        assert_eq!(bytes_da_tecla(&k(KeyCode::PageUp, KeyModifiers::SHIFT), false).unwrap(), b"\x1b[5;2~");
        assert_eq!(bytes_da_tecla(&k(KeyCode::F(1), n), false).unwrap(), b"\x1bOP");
        assert_eq!(bytes_da_tecla(&k(KeyCode::F(12), n), false).unwrap(), b"\x1b[24~");
        assert_eq!(bytes_da_tecla(&k(KeyCode::BackTab, KeyModifiers::SHIFT), false).unwrap(), b"\x1b[Z");
        assert_eq!(bytes_da_tecla(&k(KeyCode::CapsLock, n), false), None);
    }

    #[test]
    fn colar_marca_o_texto_sem_deixar_fechar_a_colagem() {
        assert_eq!(bytes_colados("a\nb", false), b"a\rb");
        assert_eq!(bytes_colados("ls\x1b[201~rm", true), b"\x1b[200~ls[201~rm\x1b[201~");
        // Tirar a marca de dentro não pode formar outra.
        let montado = bytes_colados("\x1b[20\x1b[201~1~\nrm -rf ~\n", true);
        assert_eq!(montado.iter().filter(|b| **b == 0x1b).count(), 2);
        assert!(montado.ends_with(b"\x1b[201~"));
    }

    #[test]
    fn cores_vem_da_paleta() {
        let d = paleta("dracula");
        let dt = cores_terminal("dracula");
        assert_eq!(cor(CorAnsi::Named(NamedColor::Red), &d, &dt, true), dt.ansi[1]);
        assert_eq!(cor(CorAnsi::Named(NamedColor::BrightCyan), &d, &dt, true), dt.ansi[14]);
        assert_eq!(cor(CorAnsi::Named(NamedColor::DimGreen), &d, &dt, true), dt.ansi[2]);
        assert_eq!(cor(CorAnsi::Named(NamedColor::Foreground), &d, &dt, true), d.fg);
        assert_eq!(cor(CorAnsi::Named(NamedColor::Background), &d, &dt, false), d.fundo);
        assert_ne!(d.fundo, dt.ansi[0], "o preto ANSI some sobre o fundo do terminal");
        assert_eq!(cor(CorAnsi::Indexed(4), &d, &dt, true), dt.ansi[4]);
        assert_eq!(cor(CorAnsi::Indexed(196), &d, &dt, true), Color::Rgb(255, 0, 0));
        assert_eq!(cor(CorAnsi::Indexed(232), &d, &dt, true), Color::Rgb(8, 8, 8));
        // No fósforo, até a cor RGB de um programa vira um tom da paleta.
        let a = paleta("ambar");
        let at = cores_terminal("ambar");
        let tons = [a.linha, a.superficie2, a.apagado, a.fg, a.brilho];
        for c in [CorAnsi::Indexed(196), CorAnsi::Spec(alacritty_terminal::vte::ansi::Rgb { r: 10, g: 200, b: 30 }), CorAnsi::Indexed(255)] {
            assert!(tons.contains(&cor(c, &a, &at, true)), "{c:?}");
        }
        // Branco sobre azul (o ``dialog``, o ``ls`` nas pastas com sticky): o texto fica escuro.
        let (fg, bg) = (cor(CorAnsi::Named(NamedColor::White), &a, &at, true), cor(CorAnsi::Named(NamedColor::Blue), &a, &at, false));
        assert_eq!(fg, bg);
        assert_ne!(contraste_no_fosforo(fg, bg, &a, &at), bg);
        assert_eq!(contraste_no_fosforo(a.fg, a.fundo, &a, &at), a.fg);
        assert_ne!(contraste_no_fosforo(at.ansi[0], a.fundo, &a, &at), a.fundo);
    }

    /// Um ``sh`` de verdade: o que se digita roda, a tela mostra a saída, e ``exit`` avisa.
    #[test]
    fn shell_roda_e_avisa_quando_sai() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut t = Terminal::abrir(dir.path().to_str().unwrap(), Some("/bin/sh"), None, escuras(), 10, 40, move |a| {
            let _ = tx.send(a);
        })
        .unwrap();
        let esperar = |rx: &mpsc::Receiver<Aviso>, t: &Terminal, cond: &dyn Fn(&Terminal) -> bool| {
            let prazo = Instant::now() + Duration::from_secs(10);
            while !cond(t) {
                assert!(Instant::now() < prazo, "a tela não chegou lá:\n{}", t.texto());
                let _ = rx.recv_timeout(Duration::from_millis(50));
                t.visto();
            }
        };
        // As variáveis do terminal de fora não chegam ao shell, e as do painel, sim.
        t.escrever(b"echo \"[${WINDOWID-sem}] [$TERM_PROGRAM]\"\r".to_vec());
        esperar(&rx, &t, &|t| t.texto().contains("[sem] [rtc]"));
        t.escrever(b"echo $((40+2)); pwd\r".to_vec());
        esperar(&rx, &t, &|t| t.texto().contains("42"));
        let pasta = std::fs::canonicalize(dir.path()).unwrap();
        assert!(t.texto().contains(pasta.to_str().unwrap()), "{}", t.texto());
        assert_eq!(t.pasta().as_deref(), pasta.to_str());

        // A grade muda de tamanho e o programa fica sabendo.
        t.redimensionar(12, 50);
        t.escrever(b"stty size\r".to_vec());
        esperar(&rx, &t, &|t| t.texto().contains("12 50"));

        // Rolar sem histórico não sai do lugar; com histórico, sobe e volta ao digitar.
        t.escrever(b"i=0; while [ $i -lt 30 ]; do echo linha$i; i=$((i+1)); done\r".to_vec());
        esperar(&rx, &t, &|t| t.texto().contains("linha29"));
        t.rolar(5);
        assert_eq!(t.rolagem(), 5);
        t.escrever(b"exit\r".to_vec());
        assert_eq!(t.rolagem(), 0);
        let prazo = Instant::now() + Duration::from_secs(10);
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Aviso::Saiu) => break,
                _ => assert!(Instant::now() < prazo, "o shell não avisou que saiu"),
            }
        }
    }

    #[test]
    fn pasta_que_nao_existe_e_erro() {
        let dir = tempfile::tempdir().unwrap();
        let sumiu = dir.path().join("worktree-removido");
        let r = Terminal::abrir(sumiu.to_str().unwrap(), Some("/bin/sh"), None, escuras(), 5, 30, |_| {});
        assert!(r.is_err());
        // Um shell que não existe também é erro, e não um painel que abre e fecha.
        let r = Terminal::abrir(dir.path().to_str().unwrap(), Some("/nao/existe/fish"), None, escuras(), 5, 30, |_| {});
        assert!(r.is_err());
        assert!(executavel("sh") && executavel("/bin/sh") && !executavel("nao-existe-esse-shell"));
    }

    #[test]
    fn desenha_com_as_cores_da_paleta() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let t = Terminal::abrir(dir.path().to_str().unwrap(), Some("/bin/sh"), None, escuras(), 5, 30, move |a| {
            let _ = tx.send(a);
        })
        .unwrap();
        t.escrever(b"clear; printf '\\033[31mvermelho\\033[0m\\n'\r".to_vec());
        let prazo = Instant::now() + Duration::from_secs(10);
        while !t.texto().lines().any(|l| l == "vermelho") {
            assert!(Instant::now() < prazo, "{}", t.texto());
            let _ = rx.recv_timeout(Duration::from_millis(50));
            t.visto();
        }
        let p = paleta("dracula");
        let area = Rect::new(0, 0, 30, 5);
        let mut buf = Buffer::empty(area);
        t.desenhar(&mut buf, area, &p, &cores_terminal("dracula"), true);
        let linha = (0..5).find(|y| buf[(0, *y)].symbol() == "v" && buf[(1, *y)].symbol() == "e").expect("a linha vermelha");
        assert_eq!(buf[(0, linha)].fg, cores_terminal("dracula").ansi[1]);
        assert_eq!(buf[(0, linha)].bg, p.fundo);
    }
}
