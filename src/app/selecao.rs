//! Seleção de texto com o mouse: arrastar marca as células, soltar copia o texto.
//!
//! O app captura o mouse (no terminal e na janela), e por isso a seleção do próprio terminal
//! não funciona sem o Shift, e na janela não existe. A seleção daqui funciona igual nos dois
//! modos: ela anda como a de um terminal (da célula onde começou até onde o ponteiro está,
//! linha a linha), mas fica presa ao painel onde começou, para a lista de sessões e a lateral
//! não entrarem no meio de um trecho da conversa.
//!
//! O que é só da tela, como o botão ``copiar`` dos blocos de código, fica fora do texto copiado:
//! quem chama passa os retângulos dele em ``ignorar``.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selecao {
    /// O painel onde a seleção começou; o fim não sai dele.
    pub area: Rect,
    pub inicio: (u16, u16),
    pub fim: (u16, u16),
    /// O ponteiro saiu da célula do começo: um clique parado não seleciona nada.
    pub arrastou: bool,
}

impl Selecao {
    pub fn nova(area: Rect, x: u16, y: u16) -> Self {
        Self { area, inicio: (x, y), fim: (x, y), arrastou: false }
    }

    /// Leva o fim para (``x``, ``y``), preso ao painel.
    pub fn estender(&mut self, x: u16, y: u16) {
        let a = self.area;
        let x = x.clamp(a.x, a.right().saturating_sub(1));
        let y = y.clamp(a.y, a.bottom().saturating_sub(1));
        self.fim = (x, y);
        if self.fim != self.inicio {
            self.arrastou = true;
        }
    }

    /// O começo e o fim na ordem de leitura (linha, depois coluna).
    fn ordenada(&self) -> ((u16, u16), (u16, u16)) {
        let (a, b) = (self.inicio, self.fim);
        if (a.1, a.0) <= (b.1, b.0) { (a, b) } else { (b, a) }
    }

    /// As colunas selecionadas da linha ``y`` (fim incluído), ou ``None`` fora da seleção.
    fn colunas(&self, y: u16) -> Option<(u16, u16)> {
        let ((x0, y0), (x1, y1)) = self.ordenada();
        if !self.arrastou || y < y0 || y > y1 {
            return None;
        }
        let ini = if y == y0 { x0 } else { self.area.x };
        let fim = if y == y1 { x1 } else { self.area.right().saturating_sub(1) };
        Some((ini, fim))
    }

    pub fn contem(&self, x: u16, y: u16) -> bool {
        self.colunas(y).is_some_and(|(a, b)| x >= a && x <= b)
    }

    /// O texto selecionado em ``tela``: cada linha sem os espaços do fim, e um caractere largo
    /// (que ocupa duas células) uma vez só. As células dentro de ``ignorar`` viram espaço, e a
    /// linha que só tinha elas sai inteira.
    pub fn texto(&self, tela: &Buffer, ignorar: &[Rect]) -> String {
        let ((_, y0), (_, y1)) = self.ordenada();
        let mut linhas = vec![];
        for y in y0..=y1 {
            let Some((ini, fim)) = self.colunas(y) else { continue };
            let mut linha = String::new();
            let mut pulou = false;
            let mut x = ini;
            while x <= fim {
                if ignorar.iter().any(|r| r.contains((x, y).into())) {
                    linha.push(' ');
                    pulou = true;
                    x += 1;
                    continue;
                }
                let Some(celula) = tela.cell((x, y)) else { break };
                let simbolo = celula.symbol();
                linha.push_str(simbolo);
                x += (simbolo.width() as u16).max(1);
            }
            if pulou && linha.trim().is_empty() {
                continue;
            }
            linhas.push(linha.trim_end().to_string());
        }
        while linhas.last().is_some_and(String::is_empty) {
            linhas.pop();
        }
        linhas.join("\n")
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use ratatui::text::Line;
    use ratatui::widgets::{Paragraph, Widget};

    fn tela(linhas: &[&str]) -> Buffer {
        let area = Rect::new(0, 0, 20, linhas.len() as u16);
        let mut b = Buffer::empty(area);
        let texto: Vec<Line> = linhas.iter().map(|l| Line::from(*l)).collect();
        Paragraph::new(texto).render(area, &mut b);
        b
    }

    #[test]
    fn clique_parado_nao_seleciona() {
        let mut s = Selecao::nova(Rect::new(0, 0, 20, 3), 2, 1);
        s.estender(2, 1);
        assert!(!s.arrastou && !s.contem(2, 1));
        assert_eq!(s.texto(&tela(&["abc", "def"]), &[]), "");
    }

    #[test]
    fn seleciona_como_um_terminal() {
        let b = tela(&["primeira linha", "segunda", "terceira linha"]);
        let mut s = Selecao::nova(Rect::new(0, 0, 20, 3), 3, 0);
        s.estender(4, 2);
        assert_eq!(s.texto(&b, &[]), "meira linha\nsegunda\nterce");
        // De trás para a frente dá o mesmo trecho.
        let mut r = Selecao::nova(Rect::new(0, 0, 20, 3), 4, 2);
        r.estender(3, 0);
        assert_eq!(r.texto(&b, &[]), s.texto(&b, &[]));
        assert!(s.contem(19, 1) && !s.contem(2, 0) && !s.contem(5, 2));
    }

    #[test]
    fn fica_presa_ao_painel() {
        let b = tela(&["lista | conversa aqui", "lista | mais texto"]);
        let painel = Rect::new(8, 0, 12, 2);
        let mut s = Selecao::nova(painel, 8, 0);
        s.estender(0, 5); // o ponteiro foi para a lista e para baixo da tela
        assert_eq!(s.fim, (8, 1));
        s.estender(19, 1);
        assert_eq!(s.texto(&b, &[]), "conversa aqu\nmais texto");
    }

    #[test]
    fn caractere_largo_entra_uma_vez() {
        let b = tela(&["olá 世界 fim"]);
        let mut s = Selecao::nova(Rect::new(0, 0, 20, 1), 0, 0);
        s.estender(19, 0);
        assert_eq!(s.texto(&b, &[]), "olá 世界 fim");
    }

    /// O botão ``copiar`` fica fora do texto: no fim de uma linha some com os espaços, e a linha
    /// que só tinha ele sai inteira.
    #[test]
    fn pula_o_que_e_so_da_tela() {
        let b = tela(&["   copiar", " echo oi   copiar", " ls"]);
        let mut s = Selecao::nova(Rect::new(0, 0, 20, 3), 0, 0);
        s.estender(19, 2);
        let botoes = [Rect::new(2, 0, 8, 1), Rect::new(10, 1, 8, 1)];
        assert_eq!(s.texto(&b, &botoes), " echo oi\n ls");
    }
}
