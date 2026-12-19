//! Campo de texto de várias linhas: o prompt e os campos dos cartões.
//!
//! O cursor é um índice em bytes, sempre numa fronteira de grafema.

use unicode_segmentation::UnicodeSegmentation;

use super::texto::largura;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Editor {
    pub texto: String,
    pub cursor: usize,
}

/// Uma linha na tela: o trecho ``[inicio, fim)`` do texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fileira {
    pub inicio: usize,
    pub fim: usize,
}

fn eh_palavra(g: &str) -> bool {
    g.chars().any(|c| c.is_alphanumeric() || c == '_')
}

impl Editor {
    #[cfg(test)]
    pub fn com(texto: &str) -> Self {
        Self { texto: texto.to_string(), cursor: texto.len() }
    }

    /// Troca o texto todo e põe o cursor no fim.
    pub fn definir(&mut self, texto: &str) {
        self.texto = texto.to_string();
        self.cursor = self.texto.len();
    }

    pub fn limpar(&mut self) {
        self.definir("");
    }

    pub fn vazio(&self) -> bool {
        self.texto.is_empty()
    }

    pub fn inserir(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        self.texto.insert_str(self.cursor, &s);
        self.cursor += s.len();
    }

    fn anterior(&self, pos: usize) -> usize {
        self.texto[..pos].grapheme_indices(true).next_back().map(|(i, _)| i).unwrap_or(0)
    }

    fn seguinte(&self, pos: usize) -> usize {
        self.texto[pos..].graphemes(true).next().map(|g| pos + g.len()).unwrap_or(pos)
    }

    pub fn esquerda(&mut self) {
        self.cursor = self.anterior(self.cursor);
    }

    pub fn direita(&mut self) {
        self.cursor = self.seguinte(self.cursor);
    }

    pub fn apagar_antes(&mut self) {
        let a = self.anterior(self.cursor);
        self.texto.replace_range(a..self.cursor, "");
        self.cursor = a;
    }

    pub fn apagar_depois(&mut self) {
        let s = self.seguinte(self.cursor);
        self.texto.replace_range(self.cursor..s, "");
    }

    fn inicio_da_linha(&self) -> usize {
        self.texto[..self.cursor].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    fn fim_da_linha(&self) -> usize {
        self.texto[self.cursor..].find('\n').map(|i| self.cursor + i).unwrap_or(self.texto.len())
    }

    pub fn ir_inicio_linha(&mut self) {
        self.cursor = self.inicio_da_linha();
    }

    pub fn ir_fim_linha(&mut self) {
        self.cursor = self.fim_da_linha();
    }

    pub fn apagar_ate_inicio(&mut self) {
        let i = self.inicio_da_linha();
        self.texto.replace_range(i..self.cursor, "");
        self.cursor = i;
    }

    pub fn apagar_ate_fim(&mut self) {
        let f = self.fim_da_linha();
        self.texto.replace_range(self.cursor..f, "");
    }

    fn palavra_antes(&self) -> usize {
        let mut pos = self.cursor;
        let gs: Vec<(usize, &str)> = self.texto[..self.cursor].grapheme_indices(true).collect();
        let mut i = gs.len();
        while i > 0 && !eh_palavra(gs[i - 1].1) {
            i -= 1;
            pos = gs[i].0;
        }
        while i > 0 && eh_palavra(gs[i - 1].1) {
            i -= 1;
            pos = gs[i].0;
        }
        pos
    }

    fn palavra_depois(&self) -> usize {
        let mut pos = self.cursor;
        let mut gs = self.texto[self.cursor..].graphemes(true).peekable();
        while let Some(g) = gs.peek().copied().filter(|g| !eh_palavra(g)) {
            pos += g.len();
            gs.next();
        }
        while let Some(g) = gs.peek().copied().filter(|g| eh_palavra(g)) {
            pos += g.len();
            gs.next();
        }
        pos
    }

    pub fn palavra_esquerda(&mut self) {
        self.cursor = self.palavra_antes();
    }

    pub fn palavra_direita(&mut self) {
        self.cursor = self.palavra_depois();
    }

    pub fn apagar_palavra_antes(&mut self) {
        let p = self.palavra_antes();
        self.texto.replace_range(p..self.cursor, "");
        self.cursor = p;
    }

    pub fn apagar_palavra_depois(&mut self) {
        let p = self.palavra_depois();
        self.texto.replace_range(self.cursor..p, "");
    }

    /// Troca o trecho ``[inicio, fim)`` e põe o cursor logo depois do texto novo.
    pub fn trocar(&mut self, inicio: usize, fim: usize, novo: &str) {
        self.texto.replace_range(inicio..fim, novo);
        self.cursor = inicio + novo.len();
    }

    /// A linha do documento (separada por ``\n``) em que o cursor está, e quantas há.
    pub fn linha_do_cursor(&self) -> (usize, usize) {
        (self.texto[..self.cursor].matches('\n').count(), self.texto.matches('\n').count() + 1)
    }

    /// As linhas como aparecem na tela, com quebra automática em ``largura`` colunas.
    /// Uma coluna fica livre no fim para o cursor.
    pub fn fileiras(&self, largura_total: usize) -> Vec<Fileira> {
        let max = largura_total.saturating_sub(1).max(1);
        let mut saida = Vec::new();
        let mut base = 0;
        for linha in self.texto.split('\n') {
            let mut inicio = base;
            let mut w = 0;
            for (i, g) in linha.grapheme_indices(true) {
                let gw = largura(g);
                if w + gw > max && w > 0 {
                    saida.push(Fileira { inicio, fim: base + i });
                    inicio = base + i;
                    w = 0;
                }
                w += gw;
            }
            saida.push(Fileira { inicio, fim: base + linha.len() });
            base += linha.len() + 1;
        }
        saida
    }

    /// (fileira, coluna) do cursor na tela.
    pub fn posicao(&self, largura_total: usize) -> (usize, usize) {
        let fileiras = self.fileiras(largura_total);
        let mut fileira = 0;
        for (i, f) in fileiras.iter().enumerate() {
            if self.cursor >= f.inicio && self.cursor <= f.fim {
                fileira = i;
                // No fim exato de uma fileira quebrada, o cursor vai para a de baixo.
                if self.cursor == f.fim && i + 1 < fileiras.len() && fileiras[i + 1].inicio == f.fim {
                    continue;
                }
                break;
            }
        }
        let f = fileiras[fileira];
        (fileira, largura(&self.texto[f.inicio..self.cursor]))
    }

    /// Sobe ou desce uma fileira na tela; falso quando já está na primeira/última.
    pub fn mover_vertical(&mut self, largura_total: usize, passo: i64) -> bool {
        let fileiras = self.fileiras(largura_total);
        let (fileira, coluna) = self.posicao(largura_total);
        let alvo = fileira as i64 + passo;
        if alvo < 0 || alvo >= fileiras.len() as i64 {
            return false;
        }
        let f = fileiras[alvo as usize];
        let mut pos = f.inicio;
        let mut w = 0;
        for g in self.texto[f.inicio..f.fim].graphemes(true) {
            let gw = largura(g);
            if w + gw > coluna {
                break;
            }
            w += gw;
            pos += g.len();
        }
        self.cursor = pos;
        true
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn edicao_basica() {
        let mut e = Editor::default();
        e.inserir("olá mundo");
        e.esquerda();
        e.apagar_antes();
        assert_eq!(e.texto, "olá muno");
        let mut e = Editor::com("abc def");
        e.apagar_palavra_antes();
        assert_eq!(e.texto, "abc ");
        e.ir_inicio_linha();
        e.palavra_direita();
        assert_eq!(e.cursor, 3);
        e.trocar(0, 3, "xyz!");
        assert_eq!((e.texto.as_str(), e.cursor), ("xyz! ", 4));
    }

    #[test]
    fn fileiras_e_movimento() {
        let mut e = Editor::com("abcdef\nxy");
        let f = e.fileiras(4); // 3 colunas de texto
        assert_eq!(f, vec![Fileira { inicio: 0, fim: 3 }, Fileira { inicio: 3, fim: 6 }, Fileira { inicio: 7, fim: 9 }]);
        assert_eq!(e.posicao(4), (2, 2));
        assert!(e.mover_vertical(4, -1));
        assert_eq!(e.cursor, 5);
        assert!(e.mover_vertical(4, -1));
        assert_eq!(e.cursor, 2);
        assert!(!e.mover_vertical(4, -1));
        assert_eq!(e.linha_do_cursor(), (0, 2));
        e.cursor = 3;
        assert_eq!(e.posicao(4), (1, 0));
    }
}
