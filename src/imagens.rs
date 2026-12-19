//! Imagens na conversa: as que você cola, as que o Claude lê com o ``Read``, as do markdown e os
//! diagramas do Mermaid.
//!
//! A conversa continua sendo uma lista de linhas de texto. Uma imagem reserva um retângulo de
//! células em branco (com o ``HIDDEN``, que marca a reserva) e entra numa lista à parte, com a
//! linha e a coluna onde caiu, como os alvos de clique. Quem sabe desenhar pixels (o modo
//! janela) cola a imagem por cima do retângulo depois que o texto está pronto; no terminal, a
//! conversa não reserva nada e mostra a imagem como uma linha de texto.
//!
//! Aqui fica o que não depende da tela: o tamanho da imagem em células, o corte pela rolagem,
//! o quadro que o app entrega à janela e a imagem já reduzida para o tamanho em que aparece.

use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use image::imageops::FilterType;
use image::{ImageReader, RgbaImage};

/// De onde saem os pixels de uma imagem.
#[derive(Clone)]
pub enum Fonte {
    /// O arquivo codificado (PNG, JPEG…) já na memória: as imagens coladas e as que vêm do
    /// Claude Code em base64.
    Bytes(Arc<Vec<u8>>),
    /// Um arquivo do disco, lido só quando a imagem aparece: as do markdown e os diagramas.
    Arquivo(PathBuf),
}

/// Uma imagem que a conversa mostra. O tamanho vem do cabeçalho do arquivo, sem decodificar os
/// pixels, para a conversa saber quantas linhas reservar.
pub struct ImagemTela {
    /// Identifica os pixels: o hash dos bytes, ou do caminho com o tamanho e a data do arquivo.
    pub chave: u64,
    pub fonte: Fonte,
    pub largura: u32,
    pub altura: u32,
    /// Pixels da imagem por pixel da tela. Os diagramas saem do ``mmdc`` em escala 2, para
    /// ficarem nítidos, e aparecem na metade do tamanho.
    pub densidade: u32,
}

pub type RefImagem = Arc<ImagemTela>;

impl fmt::Debug for ImagemTela {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImagemTela({:016x}, {}×{})", self.chave, self.largura, self.altura)
    }
}

impl PartialEq for ImagemTela {
    fn eq(&self, outra: &Self) -> bool {
        self.chave == outra.chave
    }
}

impl Eq for ImagemTela {}

fn hash_de(coisa: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    coisa.hash(&mut h);
    h.finish()
}

impl ImagemTela {
    /// Uma imagem codificada que já está na memória. ``None`` quando o formato não é de imagem.
    pub fn de_bytes(dados: Vec<u8>) -> Option<RefImagem> {
        let (largura, altura) = ImageReader::new(Cursor::new(&dados)).with_guessed_format().ok()?.into_dimensions().ok()?;
        if largura == 0 || altura == 0 {
            return None;
        }
        Some(Arc::new(ImagemTela { chave: hash_de(&dados), fonte: Fonte::Bytes(Arc::new(dados)), largura, altura, densidade: 1 }))
    }

    /// Um bloco de imagem da API de mensagens (``{"type": "image", "source": {"type":
    /// "base64", "data": …}}``), como o Claude Code grava e manda.
    pub fn de_bloco(bloco: &serde_json::Value) -> Option<RefImagem> {
        let fonte = bloco.get("source")?;
        if fonte.get("type").and_then(|t| t.as_str()) != Some("base64") {
            return None;
        }
        let dados = base64::engine::general_purpose::STANDARD.decode(fonte.get("data")?.as_str()?).ok()?;
        Self::de_bytes(dados)
    }

    /// Um arquivo de imagem do disco. Só o cabeçalho é lido agora.
    pub fn de_arquivo(caminho: &Path, densidade: u32) -> Option<RefImagem> {
        let meta = std::fs::metadata(caminho).ok().filter(|m| m.is_file())?;
        let (largura, altura) = image::image_dimensions(caminho).ok()?;
        if largura == 0 || altura == 0 {
            return None;
        }
        let chave = hash_de((caminho, meta.len(), meta.modified().ok()));
        Some(Arc::new(ImagemTela { chave, fonte: Fonte::Arquivo(caminho.to_path_buf()), largura, altura, densidade: densidade.max(1) }))
    }

    /// O texto que fica no lugar da imagem onde ela não aparece (no terminal).
    pub fn descricao(&self) -> String {
        format!("{}×{}", self.largura, self.altura)
    }

    /// Os pixels da imagem, reduzidos para ``largura``×``altura`` (o tamanho em que ela aparece
    /// na tela). Reduzir aqui, com um filtro bom, deixa o texto de uma captura de tela legível,
    /// o que a GPU, reduzindo na hora de desenhar, não faria.
    pub fn pixels(&self, largura: u32, altura: u32) -> Option<RgbaImage> {
        let imagem = match &self.fonte {
            Fonte::Bytes(dados) => ImageReader::new(Cursor::new(dados.as_slice())).with_guessed_format().ok()?.decode().ok()?,
            Fonte::Arquivo(caminho) => ImageReader::open(caminho).ok()?.with_guessed_format().ok()?.decode().ok()?,
        };
        let (largura, altura) = (largura.max(1), altura.max(1));
        if imagem.width() == largura && imagem.height() == altura {
            return Some(imagem.into_rgba8());
        }
        Some(imagem.resize_exact(largura, altura, FilterType::CatmullRom).into_rgba8())
    }
}

/// O tamanho da célula da tela em pixels. Só existe onde dá para desenhar imagem.
pub type Celula = (u32, u32);

/// Quantas colunas e linhas a imagem ocupa: o tamanho natural dela (dividido pela densidade),
/// reduzido sem distorcer para caber em ``max_colunas`` × ``max_linhas``. Nunca amplia.
pub fn tamanho_em_celulas(imagem: &ImagemTela, celula: Celula, max_colunas: usize, max_linhas: usize) -> (usize, usize) {
    let (cw, ch) = (celula.0.max(1) as f64, celula.1.max(1) as f64);
    let d = imagem.densidade.max(1) as f64;
    let (w, h) = (imagem.largura as f64 / d, imagem.altura as f64 / d);
    let (max_w, max_h) = (max_colunas.max(1) as f64 * cw, max_linhas.max(1) as f64 * ch);
    let escala = (max_w / w).min(max_h / h).min(1.0);
    let colunas = ((w * escala / cw).ceil() as usize).clamp(1, max_colunas.max(1));
    let linhas = ((h * escala / ch).ceil() as usize).clamp(1, max_linhas.max(1));
    (colunas, linhas)
}

/// Uma imagem no desenho de um item da conversa (ou do markdown): a linha e a coluna do canto
/// de cima, e o retângulo que ela reserva, em células.
#[derive(Clone, Debug, PartialEq)]
pub struct Regiao {
    pub linha: usize,
    pub coluna: usize,
    pub colunas: usize,
    pub linhas: usize,
    pub imagem: RefImagem,
}

/// Uma imagem no quadro da tela. ``x`` e ``y`` são o canto do retângulo inteiro, que pode
/// começar acima da conversa (a rolagem cortou o topo); ``visivel`` é o pedaço que aparece,
/// em células da tela: (coluna, linha, colunas, linhas).
#[derive(Clone, Debug, PartialEq)]
pub struct NaTela {
    pub imagem: RefImagem,
    pub x: i32,
    pub y: i32,
    pub colunas: u16,
    pub linhas: u16,
    pub visivel: (u16, u16, u16, u16),
}

/// O que o app entrega a quem desenha os pixels a cada quadro: as imagens e o tamanho da grade.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quadro {
    pub imagens: Vec<NaTela>,
    pub colunas: u16,
    pub linhas: u16,
    /// Muda quando as imagens mudam, para quem desenha saber que precisa refazer a tela.
    pub geracao: u64,
}

impl Quadro {
    /// Troca as imagens e a grade; a geração só anda quando algo mudou.
    pub fn trocar(&mut self, imagens: Vec<NaTela>, colunas: u16, linhas: u16) {
        if self.imagens != imagens || self.colunas != colunas || self.linhas != linhas {
            self.imagens = imagens;
            self.colunas = colunas;
            self.linhas = linhas;
            self.geracao += 1;
        }
    }
}

pub type QuadroCompartilhado = Arc<Mutex<Quadro>>;

/// A maior faixa seguida de linhas inteiras (``true``) e onde ela começa. Uma janela por cima
/// (a ajuda, um aviso, o "mais abaixo") apaga a reserva de algumas linhas da imagem: ela aparece
/// só na maior faixa que sobrou, e nunca por cima do que foi desenhado depois.
pub fn faixa_intacta(linhas: &[bool]) -> Option<(usize, usize)> {
    let mut melhor: Option<(usize, usize)> = None;
    let mut inicio = None;
    for (i, ok) in linhas.iter().copied().chain(std::iter::once(false)).enumerate() {
        match (ok, inicio) {
            (true, None) => inicio = Some(i),
            (false, Some(c)) => {
                if melhor.is_none_or(|(_, n)| i - c > n) {
                    melhor = Some((c, i - c));
                }
                inicio = None;
            }
            _ => {}
        }
    }
    melhor
}

/// O retângulo onde a imagem aparece dentro do espaço reservado, em pixels: do tamanho natural
/// (pela densidade), reduzida sem distorcer para caber, encostada no canto de cima à esquerda.
/// ``espaco`` e o resultado são (x, y, largura, altura).
pub fn encaixar(imagem: &ImagemTela, espaco: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let (x, y, w, h) = espaco;
    let d = imagem.densidade.max(1) as f64;
    let (iw, ih) = (imagem.largura as f64 / d, imagem.altura as f64 / d);
    let escala = (w / iw).min(h / ih).min(1.0);
    (x, y, (iw * escala).max(1.0), (ih * escala).max(1.0))
}

/// Onde uma imagem do quadro cai na tela, em pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmPixels {
    /// O canto da imagem, que pode ficar acima da tela quando a rolagem cortou o topo.
    pub x: i32,
    pub y: i32,
    /// O tamanho em que ela aparece, que é o tamanho da textura.
    pub largura: u32,
    pub altura: u32,
    /// O pedaço que aparece: (x, y, largura, altura), dentro da tela.
    pub tesoura: (u32, u32, u32, u32),
}

/// Leva a imagem das células para os pixels de uma superfície de ``superficie`` pixels, onde a
/// grade de ``grade`` células se estica (como o texto do modo janela). ``None`` quando nada
/// dela aparece.
pub fn em_pixels(im: &NaTela, grade: (u16, u16), superficie: (u32, u32)) -> Option<EmPixels> {
    let (cw, ch) = (superficie.0 as f64 / grade.0.max(1) as f64, superficie.1 as f64 / grade.1.max(1) as f64);
    let espaco = (im.x as f64 * cw, im.y as f64 * ch, im.colunas as f64 * cw, im.linhas as f64 * ch);
    let (x, y, w, h) = encaixar(&im.imagem, espaco);
    let (x, y, largura, altura) = (x.round() as i64, y.round() as i64, w.round().max(1.0) as i64, h.round().max(1.0) as i64);
    let (vx, vy, vw, vh) = im.visivel;
    let x0 = ((vx as f64 * cw).floor() as i64).max(x).max(0);
    let y0 = ((vy as f64 * ch).floor() as i64).max(y).max(0);
    let x1 = (((vx + vw) as f64 * cw).ceil() as i64).min(x + largura).min(superficie.0 as i64);
    let y1 = (((vy + vh) as f64 * ch).ceil() as i64).min(y + altura).min(superficie.1 as i64);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let tesoura = (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
    Some(EmPixels { x: x as i32, y: y as i32, largura: largura as u32, altura: altura as u32, tesoura })
}

/// Um arquivo com a imagem, para abrir num programa de fora: o próprio arquivo, ou uma cópia
/// dos bytes em ``<cache>/imagens/``, com o nome pela chave e a extensão do formato.
pub fn arquivo_para_abrir(imagem: &ImagemTela, cache: Option<&Path>) -> Result<PathBuf, String> {
    let dados = match &imagem.fonte {
        Fonte::Arquivo(c) => return Ok(c.clone()),
        Fonte::Bytes(d) => d,
    };
    let pasta = cache.ok_or("sem pasta de cache (falta o HOME)")?.join("imagens");
    let formato = image::guess_format(dados).map_err(|e| e.to_string())?;
    let ext = formato.extensions_str().first().copied().unwrap_or("img");
    let caminho = pasta.join(format!("{:016x}.{ext}", imagem.chave));
    if !caminho.is_file() {
        std::fs::create_dir_all(&pasta).map_err(|e| format!("{}: {e}", pasta.display()))?;
        std::fs::write(&caminho, dados.as_slice()).map_err(|e| format!("{}: {e}", caminho.display()))?;
    }
    Ok(caminho)
}

/// Abre o arquivo no programa padrão do sistema (``xdg-open``), sem esperar ele fechar.
pub fn abrir_no_sistema(caminho: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut filho = Command::new("xdg-open")
        .arg(caminho)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não consegui rodar o xdg-open: {e}"))?;
    // O ``xdg-open`` volta logo; alguém espera por ele, para não ficar um zumbi.
    std::thread::spawn(move || filho.wait());
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn copia_os_bytes_para_abrir_fora() {
        let dir = tempfile::tempdir().unwrap();
        let img = ImagemTela::de_bytes(png(3, 2)).unwrap();
        let c = arquivo_para_abrir(&img, Some(dir.path())).unwrap();
        assert_eq!(c, dir.path().join("imagens").join(format!("{:016x}.png", img.chave)));
        assert_eq!(image::image_dimensions(&c).unwrap(), (3, 2));
        // De novo, o mesmo arquivo.
        assert_eq!(arquivo_para_abrir(&img, Some(dir.path())).unwrap(), c);
        let arquivo = ImagemTela::de_arquivo(&c, 1).unwrap();
        assert_eq!(arquivo_para_abrir(&arquivo, None).unwrap(), c);
        assert!(arquivo_para_abrir(&img, None).is_err());
    }

    fn png(largura: u32, altura: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(largura, altura, image::Rgba([10, 20, 30, 255]));
        let mut saida = Cursor::new(Vec::new());
        img.write_to(&mut saida, image::ImageFormat::Png).unwrap();
        saida.into_inner()
    }

    #[test]
    fn le_o_tamanho_sem_decodificar_e_compara_pela_chave() {
        let a = ImagemTela::de_bytes(png(30, 20)).unwrap();
        assert_eq!((a.largura, a.altura, a.densidade), (30, 20, 1));
        assert_eq!(a, ImagemTela::de_bytes(png(30, 20)).unwrap());
        assert_ne!(a, ImagemTela::de_bytes(png(31, 20)).unwrap());
        assert!(ImagemTela::de_bytes(b"nada de imagem".to_vec()).is_none());
        let pixels = a.pixels(15, 10).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (15, 10));
        assert_eq!(pixels.get_pixel(7, 5).0, [10, 20, 30, 255]);
    }

    #[test]
    fn bloco_em_base64_e_arquivo() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(png(8, 4));
        let bloco = serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b64}});
        assert_eq!(ImagemTela::de_bloco(&bloco).unwrap().largura, 8);
        assert!(ImagemTela::de_bloco(&serde_json::json!({"type": "image", "source": {"type": "url", "url": "x"}})).is_none());

        let dir = tempfile::tempdir().unwrap();
        let caminho = dir.path().join("a.png");
        std::fs::write(&caminho, png(40, 10)).unwrap();
        let img = ImagemTela::de_arquivo(&caminho, 2).unwrap();
        assert_eq!((img.largura, img.altura, img.densidade), (40, 10, 2));
        assert!(matches!(img.fonte, Fonte::Arquivo(_)));
        assert_eq!(img.pixels(20, 5).unwrap().width(), 20);
        assert!(ImagemTela::de_arquivo(&dir.path().join("nao.png"), 1).is_none());
    }

    #[test]
    fn tamanho_em_celulas_sem_ampliar_e_sem_distorcer() {
        let img = |w, h, d| ImagemTela { chave: 0, fonte: Fonte::Bytes(Arc::new(vec![])), largura: w, altura: h, densidade: d };
        // 100×40 px em células de 10×20: 10 colunas e 2 linhas.
        assert_eq!(tamanho_em_celulas(&img(100, 40, 1), (10, 20), 80, 30), (10, 2));
        // Larga demais: reduz para 50 colunas, e a altura acompanha.
        assert_eq!(tamanho_em_celulas(&img(1000, 400, 1), (10, 20), 50, 30), (50, 10));
        // Alta demais: o limite de linhas manda.
        assert_eq!(tamanho_em_celulas(&img(200, 2000, 1), (10, 20), 80, 25), (5, 25));
        // Na densidade 2, metade do tamanho.
        assert_eq!(tamanho_em_celulas(&img(200, 80, 2), (10, 20), 80, 30), (10, 2));
        // Nunca menos de uma célula.
        assert_eq!(tamanho_em_celulas(&img(1, 1, 1), (10, 20), 80, 30), (1, 1));
    }

    #[test]
    fn encaixa_sem_ampliar() {
        let img = ImagemTela { chave: 0, fonte: Fonte::Bytes(Arc::new(vec![])), largura: 200, altura: 100, densidade: 1 };
        assert_eq!(encaixar(&img, (5.0, 6.0, 400.0, 400.0)), (5.0, 6.0, 200.0, 100.0));
        assert_eq!(encaixar(&img, (0.0, 0.0, 100.0, 400.0)), (0.0, 0.0, 100.0, 50.0));
    }

    /// Numa grade de 10×5 células esticada em 100×100 px (células de 10×20), uma imagem de
    /// 40×40 px num espaço de 6×2 células fica no tamanho natural; com a primeira linha cortada
    /// pela rolagem, o canto sobe para fora da tela e a tesoura pega só o que aparece.
    #[test]
    fn das_celulas_para_os_pixels() {
        let img = Arc::new(ImagemTela { chave: 0, fonte: Fonte::Bytes(Arc::new(vec![])), largura: 40, altura: 40, densidade: 1 });
        let inteira = NaTela { imagem: img, x: 2, y: 1, colunas: 6, linhas: 2, visivel: (2, 1, 6, 2) };
        let p = em_pixels(&inteira, (10, 5), (100, 100)).unwrap();
        assert_eq!(p, EmPixels { x: 20, y: 20, largura: 40, altura: 40, tesoura: (20, 20, 40, 40) });
        let cortada = NaTela { y: -1, visivel: (2, 0, 6, 1), ..inteira.clone() };
        assert_eq!(em_pixels(&cortada, (10, 5), (100, 100)).unwrap(), EmPixels { x: 20, y: -20, largura: 40, altura: 40, tesoura: (20, 0, 40, 20) });
        let fora = NaTela { visivel: (2, 1, 0, 0), ..inteira };
        assert_eq!(em_pixels(&fora, (10, 5), (100, 100)), None);
    }

    #[test]
    fn maior_faixa_de_linhas_inteiras() {
        assert_eq!(faixa_intacta(&[]), None);
        assert_eq!(faixa_intacta(&[false, false]), None);
        assert_eq!(faixa_intacta(&[true, true, true]), Some((0, 3)));
        assert_eq!(faixa_intacta(&[true, false, true, true, false]), Some((2, 2)));
        assert_eq!(faixa_intacta(&[true, true, false, true]), Some((0, 2)));
    }

    #[test]
    fn geracao_so_anda_quando_o_quadro_muda() {
        let mut q = Quadro::default();
        q.trocar(vec![], 80, 24);
        assert_eq!(q.geracao, 1);
        q.trocar(vec![], 80, 24);
        assert_eq!(q.geracao, 1);
        q.trocar(vec![], 81, 24);
        assert_eq!(q.geracao, 2);
    }
}
