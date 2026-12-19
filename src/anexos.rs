//! Imagens coladas no prompt: área de transferência, arquivos arrastados e o envio ao Claude.
//! Aqui também fica a escrita na área de transferência, do texto selecionado com o mouse.

use std::io::Cursor;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use base64::Engine;
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use regex::Regex;
use serde_json::{Value, json};

use crate::processo::{existe, rodar_com_prazo, rodar_sem_terminal};

/// O Claude reduz imagens maiores que isso; reduzir antes deixa o envio mais leve.
pub const LADO_MAXIMO: u32 = 1568;
/// A API aceita até 5 MB por imagem em base64 (cerca de 3,75 MB de bytes).
pub const BYTES_MAXIMOS: usize = 3_750_000;
pub const EXTENSOES: [&str; 6] = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"];
pub const TIPOS_PREFERIDOS: [&str; 5] = ["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp"];

static MARCADOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[Imagem #(\d+)\]").unwrap());

#[derive(Clone, Debug, PartialEq)]
pub struct Imagem {
    pub dados: Vec<u8>,
    /// Media type: image/png, image/jpeg…
    pub tipo: String,
    pub largura: u32,
    pub altura: u32,
}

impl Imagem {
    pub fn resumo(&self) -> String {
        let kb = self.dados.len() as f64 / 1024.0;
        let tamanho = if kb < 1024.0 { format!("{kb:.0} KB") } else { format!("{:.1} MB", kb / 1024.0).replace('.', ",") };
        format!("{}×{} · {tamanho}", self.largura, self.altura)
    }

    /// O bloco de imagem da API de mensagens.
    pub fn bloco(&self) -> Value {
        json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": self.tipo,
                "data": base64::engine::general_purpose::STANDARD.encode(&self.dados),
            },
        })
    }
}

fn codificar(imagem: &DynamicImage, formato: ImageFormat) -> Option<Vec<u8>> {
    let mut saida = Cursor::new(Vec::new());
    imagem.write_to(&mut saida, formato).ok()?;
    Some(saida.into_inner())
}

/// Abre, reduz se for grande e reencoda num formato que a API aceita.
pub fn preparar(dados: &[u8]) -> Result<Imagem, String> {
    const ILEGIVEL: &str = "não é uma imagem que eu consiga abrir";
    let formato = image::guess_format(dados).map_err(|_| ILEGIVEL.to_string())?;
    let mut imagem = image::load_from_memory_with_format(dados, formato).map_err(|_| ILEGIVEL.to_string())?;
    let mut formato = Some(formato);
    if imagem.width().max(imagem.height()) > LADO_MAXIMO {
        imagem = imagem.resize(LADO_MAXIMO, LADO_MAXIMO, FilterType::Triangle);
        formato = None; // foi reduzida: precisa reencodar
    }
    let tipo_aceito = match formato {
        Some(ImageFormat::Png) => Some("image/png"),
        Some(ImageFormat::Jpeg) => Some("image/jpeg"),
        Some(ImageFormat::Gif) => Some("image/gif"),
        Some(ImageFormat::WebP) => Some("image/webp"),
        _ => None,
    };
    let (largura, altura) = (imagem.width(), imagem.height());
    if let Some(tipo) = tipo_aceito
        && dados.len() <= BYTES_MAXIMOS
    {
        return Ok(Imagem { dados: dados.to_vec(), tipo: tipo.into(), largura, altura });
    }
    // O PNG não guarda imagens em ponto flutuante: essas viram RGBA de 8 bits.
    let para_png = match imagem {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => DynamicImage::ImageRgba8(imagem.to_rgba8()),
        ref outra => outra.clone(),
    };
    if let Some(png) = codificar(&para_png, ImageFormat::Png)
        && png.len() <= BYTES_MAXIMOS
    {
        return Ok(Imagem { dados: png, tipo: "image/png".into(), largura, altura });
    }
    let mut jpeg = Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode_image(&DynamicImage::ImageRgb8(imagem.to_rgb8()))
        .map_err(|_| ILEGIVEL.to_string())?;
    let jpeg = jpeg.into_inner();
    if jpeg.len() > BYTES_MAXIMOS {
        return Err("a imagem é grande demais mesmo depois de reduzida".into());
    }
    Ok(Imagem { dados: jpeg, tipo: "image/jpeg".into(), largura, altura })
}

const PRAZO: Duration = Duration::from_secs(3);

/// (bytes da imagem, None) se houver imagem; senão (None, texto) ou (None, None).
pub fn ler_area_de_transferencia() -> (Option<Vec<u8>>, Option<String>) {
    let wayland = std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") && existe("wl-paste");
    let (programa, tipos_args, imagem_args, texto_args): (&str, &[&str], &[&str], &[&str]) = if wayland {
        ("wl-paste", &["--list-types"], &["--type"], &["--no-newline"])
    } else {
        ("xclip", &["-selection", "clipboard", "-t", "TARGETS", "-o"], &["-selection", "clipboard", "-o", "-t"], &["-selection", "clipboard", "-o"])
    };
    if !existe(programa) {
        return (None, None);
    }
    if let Some(tipos) = rodar_com_prazo(programa, tipos_args, PRAZO).filter(|s| s.status.success()) {
        let disponiveis = String::from_utf8_lossy(&tipos.stdout).into_owned();
        let disponiveis: Vec<&str> = disponiveis.split_whitespace().collect();
        if let Some(tipo) = TIPOS_PREFERIDOS.iter().find(|t| disponiveis.contains(t)) {
            let mut args = imagem_args.to_vec();
            args.push(tipo);
            if let Some(saida) = rodar_com_prazo(programa, &args, PRAZO)
                && saida.status.success()
                && !saida.stdout.is_empty()
            {
                return (Some(saida.stdout), None);
            }
        }
    }
    match rodar_com_prazo(programa, texto_args, PRAZO) {
        Some(saida) if saida.status.success() => (None, Some(String::from_utf8_lossy(&saida.stdout).into_owned())),
        _ => (None, None),
    }
}

/// Só o texto da área de transferência, mesmo quando ela também tem imagem: quem copia de um
/// navegador leva os dois, e um campo de texto (a pesquisa da lista) quer o texto. ``Ok(None)``
/// quando ela não tem texto, e o erro quando falta o programa que a lê, ou quando ele falha ou
/// não responde: nesses casos ela pareceria vazia, e a pessoa iria procurar o defeito no lugar
/// errado.
pub fn ler_texto_da_area_de_transferencia() -> Result<Option<String>, String> {
    let wayland = std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") && existe("wl-paste");
    // Como no ``escrever_area_de_transferencia``: no X11, o ``xsel`` quando falta o ``xclip``.
    let (programa, args): (&str, &[&str]) = if wayland {
        ("wl-paste", &["--no-newline", "--type", "text"])
    } else if existe("xclip") {
        ("xclip", &["-selection", "clipboard", "-o"])
    } else if existe("xsel") {
        ("xsel", &["--clipboard", "--output"])
    } else {
        return Err("falta o wl-paste, o xclip ou o xsel para colar".into());
    };
    let saida = rodar_sem_terminal(programa, args, None, &[], PRAZO)?;
    texto_lido(programa, saida.ok, saida.stdout, &saida.stderr)
}

/// O que o programa que lê a área de transferência devolveu. Sem texto nela, o ``wl-paste`` e o
/// ``xclip`` saem com erro, e uma destas mensagens; qualquer outro erro (um ``xclip`` sem
/// ``DISPLAY``, por exemplo) é falha de verdade, e vai para a tela.
fn texto_lido(programa: &str, ok: bool, stdout: String, stderr: &str) -> Result<Option<String>, String> {
    const SEM_TEXTO: &[&str] = &["Nothing is copied", "No selection", "No suitable type", "not available"];
    let erro = stderr.trim();
    if ok {
        Ok(Some(stdout))
    } else if erro.is_empty() || SEM_TEXTO.iter().any(|m| erro.contains(m)) {
        Ok(None)
    } else {
        Err(format!("o {programa} falhou: {}", erro.lines().next().unwrap_or(erro)))
    }
}

/// Põe ``texto`` na área de transferência: ``wl-copy`` no Wayland, senão ``xclip`` ou ``xsel``.
///
/// Os três deixam um processo em segundo plano servindo o texto e devolvem logo; o stdout e o
/// stderr vão para o ``/dev/null`` para esse processo não segurar pipe nenhum do app.
pub fn escrever_area_de_transferencia(texto: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let wayland = std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") && existe("wl-copy");
    let (programa, args): (&str, &[&str]) = if wayland {
        ("wl-copy", &[])
    } else if existe("xclip") {
        ("xclip", &["-selection", "clipboard", "-in"])
    } else if existe("xsel") {
        ("xsel", &["--clipboard", "--input"])
    } else {
        return Err("falta o wl-copy, o xclip ou o xsel para copiar".into());
    };
    let mut filho = Command::new(programa)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não consegui rodar o {programa}: {e}"))?;
    if let Some(mut entrada) = filho.stdin.take()
        && let Err(e) = entrada.write_all(texto.as_bytes())
    {
        // O programa morreu antes de ler tudo: espera ele, para não deixar um zumbi.
        let _ = filho.kill();
        let _ = filho.wait();
        return Err(format!("o {programa} não recebeu o texto: {e}"));
    }
    let limite = std::time::Instant::now() + PRAZO;
    loop {
        match filho.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("o {programa} falhou ({status})")),
            Ok(None) if std::time::Instant::now() < limite => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = filho.kill();
                let _ = filho.wait();
                return Err(format!("o {programa} não respondeu"));
            }
        }
    }
}

fn decodificar_por_cento(texto: &str) -> String {
    let bytes = texto.as_bytes();
    let mut saida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(a), Some(b)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                saida.push((a * 16 + b) as u8);
                i += 3;
                continue;
            }
        }
        saida.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&saida).into_owned()
}

fn extensao(caminho: &str) -> String {
    let nome = caminho.rsplit('/').next().unwrap_or("");
    let sem_pontos = nome.trim_start_matches('.');
    match sem_pontos.rfind('.') {
        Some(i) => sem_pontos[i..].to_lowercase(),
        None => String::new(),
    }
}

/// Se o texto colado é o caminho de um arquivo de imagem (arrastado para o terminal), devolve o caminho.
pub fn caminho_de_imagem(texto: &str) -> Option<String> {
    let mut t = texto.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
    if let Some(resto) = t.strip_prefix("file://") {
        let resto = resto.split('#').next().unwrap_or("");
        let resto = resto.split('?').next().unwrap_or("");
        // file://maquina/caminho: o que vem antes da primeira barra é o host.
        let caminho = match resto.find('/') {
            Some(i) => &resto[i..],
            None => "",
        };
        t = decodificar_por_cento(caminho);
    }
    t = t.replace("\\ ", " ");
    if t == "~" || t.starts_with("~/") {
        let casa = std::env::var("HOME").unwrap_or_default();
        t = format!("{casa}{}", &t[1..]);
    }
    if t.contains('\n') || !EXTENSOES.contains(&extensao(&t).as_str()) {
        return None;
    }
    Path::new(&t).is_file().then_some(t)
}

/// Os números das imagens citadas no texto, na ordem em que aparecem, sem repetir.
pub fn marcadores(texto: &str) -> Vec<u32> {
    let mut vistos = Vec::new();
    for m in MARCADOR.captures_iter(texto) {
        if let Ok(n) = m[1].parse::<u32>()
            && !vistos.contains(&n)
        {
            vistos.push(n);
        }
    }
    vistos
}

#[cfg(test)]
mod testes {
    use super::*;

    fn png(largura: u32, altura: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(largura, altura, image::Rgb([255, 176, 0]));
        codificar(&DynamicImage::ImageRgb8(img), ImageFormat::Png).unwrap()
    }

    #[test]
    fn mantem_imagem_pequena() {
        let dados = png(200, 100);
        let img = preparar(&dados).unwrap();
        assert_eq!((img.tipo.as_str(), img.largura, img.altura), ("image/png", 200, 100));
        assert_eq!(img.dados, dados);
        let bloco = img.bloco();
        assert_eq!(bloco["type"], "image");
        assert_eq!(bloco["source"]["media_type"], "image/png");
        let volta = base64::engine::general_purpose::STANDARD.decode(bloco["source"]["data"].as_str().unwrap()).unwrap();
        assert_eq!(volta, dados);
    }

    #[test]
    fn reduz_imagem_grande() {
        let img = preparar(&png(4000, 2000)).unwrap();
        assert_eq!(img.largura.max(img.altura), LADO_MAXIMO);
        assert_eq!(img.tipo, "image/png");
        assert!(img.resumo().contains("1568×784"), "{}", img.resumo());
    }

    #[test]
    fn converte_formato_nao_aceito() {
        let bmp = codificar(&DynamicImage::ImageRgb8(image::RgbImage::new(50, 50)), ImageFormat::Bmp).unwrap();
        assert_eq!(preparar(&bmp).unwrap().tipo, "image/png");
    }

    #[test]
    fn recusa_lixo() {
        assert_eq!(preparar(b"isto nao e imagem").unwrap_err(), "não é uma imagem que eu consiga abrir");
    }

    #[test]
    fn resumo_em_mb() {
        let img = Imagem { dados: vec![0; 1_258_291], tipo: "image/png".into(), largura: 1, altura: 2 };
        assert_eq!(img.resumo(), "1×2 · 1,2 MB");
        let img = Imagem { dados: vec![0; 2048], ..img };
        assert_eq!(img.resumo(), "1×2 · 2 KB");
    }

    #[test]
    fn marcadores_na_ordem() {
        assert_eq!(marcadores("veja [Imagem #2] e [Imagem #1], de novo [Imagem #2]"), vec![2, 1]);
        assert!(marcadores("sem imagem").is_empty());
    }

    #[test]
    fn caminho_de_imagem_arrastada() {
        let tmp = tempfile::tempdir().unwrap();
        let foto = tmp.path().join("minha foto.png");
        std::fs::write(&foto, png(10, 10)).unwrap();
        let f = foto.to_str().unwrap();
        assert_eq!(caminho_de_imagem(f).as_deref(), Some(f));
        assert_eq!(caminho_de_imagem(&format!("'{f}'")).as_deref(), Some(f));
        assert_eq!(caminho_de_imagem(&format!("file://{}", f.replace(' ', "%20"))).as_deref(), Some(f));
        assert_eq!(caminho_de_imagem(&f.replace(' ', "\\ ")).as_deref(), Some(f));
        assert_eq!(caminho_de_imagem(tmp.path().join("nao-existe.png").to_str().unwrap()), None);
        assert_eq!(caminho_de_imagem("texto qualquer"), None);
    }

    #[test]
    fn texto_lido_separa_area_vazia_de_falha() {
        assert_eq!(texto_lido("wl-paste", true, "95cef2ff".into(), ""), Ok(Some("95cef2ff".into())));
        // Sem texto na área de transferência, os programas saem com erro: não é falha.
        assert_eq!(texto_lido("wl-paste", false, String::new(), "Nothing is copied\n"), Ok(None));
        assert_eq!(texto_lido("wl-paste", false, String::new(), "No suitable type of content copied\n"), Ok(None));
        assert_eq!(texto_lido("xclip", false, String::new(), "Error: target STRING not available\n"), Ok(None));
        assert_eq!(texto_lido("xsel", false, String::new(), ""), Ok(None));
        // Qualquer outro erro vai para a tela, com a primeira linha do programa.
        assert_eq!(
            texto_lido("xclip", false, String::new(), "Error: Can't open display: (null)\noutra linha\n"),
            Err("o xclip falhou: Error: Can't open display: (null)".into())
        );
    }
}
