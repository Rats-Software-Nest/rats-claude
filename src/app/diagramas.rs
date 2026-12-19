//! Os diagramas do Mermaid que a conversa pediu: o estado de cada um e a fila do ``mmdc``.
//!
//! O markdown pergunta pelo diagrama enquanto desenha (por isso o estado fica num
//! ``RefCell``): o que ainda não existe vira um pedido, e o relógio do app manda os pedidos
//! para o ``mmdc`` em segundo plano. Quando um fica pronto ou falha, a ``versao`` anda e as
//! respostas se desenham de novo, agora com a imagem.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use rats_claude::imagens::ImagemTela;
use rats_claude::mermaid::{self, ESCALA, EstadoDiagrama};
use rats_claude::tema::Paleta;

/// Um diagrama que ainda não foi desenhado: a chave no cache, o código e as cores.
pub struct Pedido {
    pub chave: String,
    pub codigo: String,
    pub paleta: Paleta,
}

pub struct Diagramas {
    /// O ``mmdc``; ``None`` quando ele não está instalado.
    pub mmdc: Option<PathBuf>,
    /// A pasta do cache dos PNGs.
    pub pasta: Option<PathBuf>,
    estados: RefCell<HashMap<String, EstadoDiagrama>>,
    pedidos: RefCell<Vec<Pedido>>,
    /// Muda quando um diagrama fica pronto ou falha.
    pub versao: u64,
}

impl Diagramas {
    pub fn new(mmdc: Option<PathBuf>, pasta: Option<PathBuf>) -> Self {
        Self { mmdc, pasta, estados: RefCell::default(), pedidos: RefCell::default(), versao: 0 }
    }

    /// Onde está o diagrama deste código nas cores de ``p``. O que já está no cache em disco
    /// fica pronto na hora; o que não está vira um pedido.
    pub fn consultar(&self, codigo: &str, p: &Paleta) -> EstadoDiagrama {
        let chave = mermaid::chave(codigo, p);
        if let Some(e) = self.estados.borrow().get(&chave) {
            return e.clone();
        }
        let no_cache = self.pasta.as_ref().and_then(|pasta| mermaid::no_cache(pasta, &chave)).and_then(|png| ImagemTela::de_arquivo(&png, ESCALA));
        let estado = match (no_cache, &self.mmdc, &self.pasta) {
            (Some(img), _, _) => EstadoDiagrama::Pronto(img),
            (None, Some(_), Some(_)) => {
                self.pedidos.borrow_mut().push(Pedido { chave: chave.clone(), codigo: codigo.to_string(), paleta: *p });
                EstadoDiagrama::Desenhando
            }
            _ => EstadoDiagrama::SemMmdc,
        };
        self.estados.borrow_mut().insert(chave, estado.clone());
        estado
    }

    /// Os pedidos que ainda não foram para o ``mmdc``.
    pub fn tomar_pedidos(&self) -> Vec<Pedido> {
        std::mem::take(&mut self.pedidos.borrow_mut())
    }

    /// O diagrama ``chave`` não foi desenhado (a paleta dele saiu): da próxima vez que ele
    /// aparecer, é pedido de novo.
    pub fn esquecer(&self, chave: &str) {
        if matches!(self.estados.borrow().get(chave), Some(EstadoDiagrama::Desenhando)) {
            self.estados.borrow_mut().remove(chave);
        }
    }

    /// O ``mmdc`` acabou o diagrama ``chave``: o PNG pronto, ou o motivo da falha.
    pub fn concluir(&mut self, chave: &str, res: Result<PathBuf, String>) {
        let estado = match res.and_then(|png| ImagemTela::de_arquivo(&png, ESCALA).ok_or_else(|| "o PNG do diagrama não abriu".to_string())) {
            Ok(img) => EstadoDiagrama::Pronto(img),
            Err(motivo) => EstadoDiagrama::Falhou(motivo),
        };
        self.estados.borrow_mut().insert(chave.to_string(), estado);
        self.versao += 1;
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use rats_claude::tema::paleta;

    #[test]
    fn pedido_uma_vez_e_pronto_depois() {
        let dir = tempfile::tempdir().unwrap();
        let p = paleta("dracula");
        let mut d = Diagramas::new(Some(PathBuf::from("/bin/true")), Some(dir.path().to_path_buf()));
        assert_eq!(d.consultar("graph TD\nA-->B", &p), EstadoDiagrama::Desenhando);
        assert_eq!(d.consultar("graph TD\nA-->B", &p), EstadoDiagrama::Desenhando);
        let pedidos = d.tomar_pedidos();
        assert_eq!(pedidos.len(), 1);
        assert!(d.tomar_pedidos().is_empty());

        let png = dir.path().join(format!("{}.png", pedidos[0].chave));
        image::RgbaImage::new(8, 6).save(&png).unwrap();
        d.concluir(&pedidos[0].chave, Ok(png));
        assert_eq!(d.versao, 1);
        let EstadoDiagrama::Pronto(img) = d.consultar("graph TD\nA-->B", &p) else { panic!() };
        assert_eq!((img.largura, img.densidade), (8, ESCALA));

        // Outra sessão (ou o app reaberto) acha o PNG no cache sem pedir.
        let outro = Diagramas::new(Some(PathBuf::from("/bin/true")), Some(dir.path().to_path_buf()));
        assert!(matches!(outro.consultar("graph TD\nA-->B", &p), EstadoDiagrama::Pronto(_)));
        assert!(outro.tomar_pedidos().is_empty());

        d.concluir("x", Err("Error: Parse error".into()));
        assert_eq!(d.versao, 2);
    }

    /// Um pedido esquecido (a paleta dele saiu) volta a ser pedido; um pronto não é esquecido.
    #[test]
    fn esquecido_volta_a_ser_pedido() {
        let dir = tempfile::tempdir().unwrap();
        let p = paleta("gruvbox");
        let d = Diagramas::new(Some(PathBuf::from("/bin/true")), Some(dir.path().to_path_buf()));
        d.consultar("graph LR", &p);
        let pedido = d.tomar_pedidos().pop().unwrap();
        d.esquecer(&pedido.chave);
        assert_eq!(d.consultar("graph LR", &p), EstadoDiagrama::Desenhando);
        assert_eq!(d.tomar_pedidos().len(), 1);
    }

    #[test]
    fn sem_mmdc_nao_pede() {
        let d = Diagramas::new(None, Some(PathBuf::from("/nao/existe")));
        assert_eq!(d.consultar("graph TD", &paleta("dracula")), EstadoDiagrama::SemMmdc);
        assert!(d.tomar_pedidos().is_empty());
    }
}
