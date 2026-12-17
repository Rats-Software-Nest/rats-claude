//! Os diagramas do Mermaid das respostas, desenhados pelo ``mmdc`` (o mermaid-cli) num PNG.
//!
//! O ``mmdc`` abre um Chrome sem janela, que leva uns segundos: o desenho roda em segundo
//! plano, e a conversa mostra o código até o PNG ficar pronto. Os PNGs ficam num cache em
//! disco (``~/.cache/rats/claude/mermaid/``, ou o da conta, ver ``contas::Locais::cache``), pelo hash do código e das cores, e a sessão
//! reaberta não desenha de novo. As cores do diagrama saem da paleta: trocar o tema desenha
//! outro PNG.
//!
//! O ``mmdc`` não vem com o app (precisa do Node). Sem ele, a conversa mostra o código e diz
//! como instalar. O Chrome é o do sistema, quando há um, para o mermaid-cli não precisar
//! baixar o dele.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ratatui::style::Color;
use serde_json::{Value, json};

use crate::imagens::RefImagem;
use crate::processo::rodar_sem_terminal;
use crate::tema::Paleta;

/// O ``mmdc`` desenha na escala 2, e a conversa mostra o PNG na metade: o texto do diagrama
/// fica nítido.
pub const ESCALA: u32 = 2;
/// O primeiro desenho abre o Chrome, e uma máquina ocupada pode levar um tempo.
const PRAZO: Duration = Duration::from_secs(90);
/// Onde procurar o Chrome do sistema, antes de deixar o mermaid-cli usar o dele.
const CHROMES: [&str; 5] = ["/usr/bin/google-chrome-stable", "/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser", "/opt/google/chrome/chrome"];
pub const DICA_INSTALAR: &str = "para ver o diagrama, instale o mermaid-cli: npm install -g @mermaid-js/mermaid-cli";

/// Onde está um diagrama.
#[derive(Clone, Debug, PartialEq)]
pub enum EstadoDiagrama {
    Pronto(RefImagem),
    /// O ``mmdc`` está desenhando.
    Desenhando,
    /// O ``mmdc`` recusou o código (um erro de sintaxe) ou não rodou.
    Falhou(String),
    /// Não há ``mmdc`` nesta máquina.
    SemMmdc,
}

fn hex(c: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        // As paletas só têm cores RGB; outra cor deixaria o Mermaid escolher.
        _ => String::new(),
    }
}

/// O tema do diagrama, nas cores da paleta: o ``base`` do Mermaid é o que aceita todas as
/// variáveis. Os nós ficam no fundo dos cartões, as bordas no realce e as setas na cor de
/// informação, como os cartões da conversa.
pub fn configuracao(p: &Paleta) -> Value {
    json!({
        "theme": "base",
        "themeVariables": {
            "darkMode": !p.clara(),
            "background": hex(p.fundo),
            "primaryColor": hex(p.superficie2),
            "primaryTextColor": hex(p.fg),
            "primaryBorderColor": hex(p.brilho),
            "secondaryColor": hex(p.superficie),
            "secondaryTextColor": hex(p.fg),
            "secondaryBorderColor": hex(p.linha),
            "tertiaryColor": hex(p.trilho),
            "tertiaryTextColor": hex(p.fg),
            "tertiaryBorderColor": hex(p.linha),
            "lineColor": hex(p.info),
            "textColor": hex(p.fg),
            "mainBkg": hex(p.superficie2),
            "nodeBorder": hex(p.brilho),
            "clusterBkg": hex(p.superficie),
            "clusterBorder": hex(p.linha),
            "titleColor": hex(p.brilho),
            "edgeLabelBackground": hex(p.fundo),
            "noteBkgColor": hex(p.trilho),
            "noteTextColor": hex(p.fg),
            "noteBorderColor": hex(p.aviso),
            "actorBkg": hex(p.superficie2),
            "actorBorder": hex(p.brilho),
            "actorTextColor": hex(p.fg),
            "actorLineColor": hex(p.apagado),
            "signalColor": hex(p.fg),
            "signalTextColor": hex(p.fg),
            "labelBoxBkgColor": hex(p.superficie2),
            "labelTextColor": hex(p.fg),
            "loopTextColor": hex(p.fg),
            "activationBkgColor": hex(p.trilho),
            "sequenceNumberColor": hex(p.fundo),
        },
    })
}

/// O nome do diagrama no cache: muda com o código e com as cores.
pub fn chave(codigo: &str, p: &Paleta) -> String {
    let mut h = DefaultHasher::new();
    codigo.trim().hash(&mut h);
    configuracao(p).to_string().hash(&mut h);
    ESCALA.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// O PNG do diagrama no cache, quando já foi desenhado.
pub fn no_cache(pasta: &Path, chave: &str) -> Option<PathBuf> {
    let png = pasta.join(format!("{chave}.png"));
    png.is_file().then_some(png)
}

/// O ``mmdc``: o do ``RTC_MMDC``, o do ``PATH`` ou o do ``~/.local/bin`` (onde o
/// ``npm install -g --prefix ~/.local`` o põe, e que o atalho do menu pode não ter no ``PATH``).
pub fn achar_mmdc() -> Option<PathBuf> {
    if let Some(m) = std::env::var_os("RTC_MMDC").map(PathBuf::from) {
        return m.is_file().then_some(m);
    }
    let mut lugares: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(casa) = std::env::var_os("HOME").map(PathBuf::from) {
        lugares.push(casa.join(".local/bin"));
    }
    lugares.into_iter().map(|p| p.join("mmdc")).find(|c| c.is_file())
}

/// O Chrome do sistema: o do ``RTC_CHROME``, ou o primeiro dos lugares de sempre.
fn achar_chrome() -> Option<PathBuf> {
    if let Some(c) = std::env::var_os("RTC_CHROME").map(PathBuf::from) {
        return c.is_file().then_some(c);
    }
    CHROMES.iter().map(PathBuf::from).find(|c| c.is_file())
}

/// A primeira linha que explica o erro do ``mmdc``: a do ``Error``, ou a primeira com texto.
fn motivo(stderr: &str) -> String {
    let linhas: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let l = linhas.iter().find(|l| l.contains("Error")).or(linhas.first()).copied().unwrap_or("o mmdc falhou sem dizer por quê");
    let l: String = l.chars().take(160).collect();
    l
}

/// Os arquivos de trabalho de um desenho, que saem quando ele acaba, de qualquer jeito.
struct Temporarios(Vec<PathBuf>);

impl Drop for Temporarios {
    fn drop(&mut self) {
        for c in &self.0 {
            let _ = std::fs::remove_file(c);
        }
    }
}

/// Desenha o diagrama com o ``mmdc`` e devolve o PNG no cache. Bloqueia até o ``mmdc`` acabar:
/// roda numa thread de fundo.
///
/// O PNG sai num nome temporário e só ganha o nome final inteiro, para um desenho cortado no
/// meio não passar por pronto.
pub fn desenhar(mmdc: &Path, codigo: &str, p: &Paleta, pasta: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(pasta).map_err(|e| format!("não consegui criar {}: {e}", pasta.display()))?;
    let chave = chave(codigo, p);
    // Os arquivos de trabalho levam o processo e um número: duas janelas do rtc desenhando o
    // mesmo diagrama não apagam os arquivos uma da outra. Todos saem no fim, dê certo ou não.
    static SEQUENCIA: AtomicU64 = AtomicU64::new(0);
    let sufixo = format!("{}-{}", std::process::id(), SEQUENCIA.fetch_add(1, Ordering::Relaxed));
    let arquivo = |ext: &str| pasta.join(format!("{chave}.{sufixo}.{ext}"));
    let (entrada, config, navegador, temporario) = (arquivo("mmd"), arquivo("json"), arquivo("puppeteer.json"), arquivo("tmp.png"));
    let final_ = pasta.join(format!("{chave}.png"));
    let _limpeza = Temporarios(vec![entrada.clone(), config.clone(), navegador.clone(), temporario.clone()]);
    let escrever = |c: &Path, t: &str| std::fs::write(c, t).map_err(|e| format!("não consegui escrever {}: {e}", c.display()));
    escrever(&entrada, codigo)?;
    escrever(&config, &configuracao(p).to_string())?;
    let fundo = hex(p.fundo);
    let escala = ESCALA.to_string();
    let mut args: Vec<String> = ["-q", "-i"].map(String::from).to_vec();
    args.extend([entrada.display().to_string(), "-o".into(), temporario.display().to_string(), "-c".into(), config.display().to_string()]);
    args.extend(["-b".into(), if fundo.is_empty() { "transparent".into() } else { fundo }, "-s".into(), escala]);
    if let Some(chrome) = achar_chrome() {
        escrever(&navegador, &json!({"executablePath": chrome, "headless": "shell"}).to_string())?;
        args.extend(["-p".into(), navegador.display().to_string()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let programa = mmdc.to_string_lossy();
    let saida = rodar_sem_terminal(&programa, &args, None, &[], PRAZO)?;
    if !saida.ok || !temporario.is_file() {
        return Err(motivo(&saida.stderr));
    }
    std::fs::rename(&temporario, &final_).map_err(|e| format!("não consegui guardar o diagrama: {e}"))?;
    Ok(final_)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::tema::paleta;

    #[test]
    fn chave_muda_com_o_codigo_e_com_o_tema() {
        let (d, g) = (paleta("dracula"), paleta("gruvbox"));
        assert_eq!(chave("graph TD\nA-->B", &d), chave("graph TD\nA-->B\n", &d));
        assert_ne!(chave("graph TD\nA-->B", &d), chave("graph TD\nA-->C", &d));
        assert_ne!(chave("graph TD\nA-->B", &d), chave("graph TD\nA-->B", &g));
        assert_eq!(chave("x", &d).len(), 16);
    }

    #[test]
    fn tema_nas_cores_da_paleta() {
        let c = configuracao(&paleta("dracula"));
        assert_eq!(c["theme"], "base");
        assert_eq!(c["themeVariables"]["background"], "#282a36");
        assert_eq!(c["themeVariables"]["primaryTextColor"], "#f8f8f2");
        assert_eq!(c["themeVariables"]["lineColor"], "#8be9fd");
        assert_eq!(c["themeVariables"]["darkMode"], true);
        assert_eq!(configuracao(&paleta("eink-papel"))["themeVariables"]["darkMode"], false);
        assert_eq!(configuracao(&paleta("eink-grafite"))["themeVariables"]["darkMode"], true);
    }

    #[test]
    fn motivo_do_erro() {
        assert_eq!(motivo("\n  Error: Parse error on line 2:\n...\n"), "Error: Parse error on line 2:");
        assert_eq!(motivo("algo deu errado\n"), "algo deu errado");
        assert_eq!(motivo(""), "o mmdc falhou sem dizer por quê");
    }

    /// Um ``mmdc`` de mentira em shell: copia o PNG de ``FALSO_PNG`` para o ``-o``, ou falha
    /// com um erro de sintaxe quando o código tem ``ruim``.
    #[test]
    fn desenha_com_o_mmdc_e_guarda_no_cache() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("fixo.png");
        image::RgbaImage::new(6, 4).save(&png).unwrap();
        let mmdc = dir.path().join("mmdc");
        let script = format!(
            "#!/bin/sh\nentrada=''\nsaida=''\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    -i) entrada=\"$2\"; shift ;;\n    -o) saida=\"$2\"; shift ;;\n  esac\n  shift\ndone\nif grep -q ruim \"$entrada\"; then echo 'Error: Parse error on line 1:' >&2; exit 1; fi\ncp '{}' \"$saida\"\n",
            png.display()
        );
        std::fs::write(&mmdc, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&mmdc, std::fs::Permissions::from_mode(0o755)).unwrap();

        let p = paleta("dracula");
        let cache = dir.path().join("cache");
        let feito = desenhar(&mmdc, "graph TD\nA-->B", &p, &cache).unwrap();
        assert_eq!(no_cache(&cache, &chave("graph TD\nA-->B", &p)), Some(feito.clone()));
        assert_eq!(image::image_dimensions(&feito).unwrap(), (6, 4));
        // Só o PNG fica na pasta: a entrada e a configuração saem.
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);

        assert_eq!(desenhar(&mmdc, "ruim", &p, &cache), Err("Error: Parse error on line 1:".into()));
        assert_eq!(no_cache(&cache, &chave("ruim", &p)), None);
        // A falha também não deixa arquivo de trabalho para trás.
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    }
}
