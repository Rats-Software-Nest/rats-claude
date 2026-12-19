//! A reserva de uma imagem nas linhas da conversa: células em branco marcadas com o
//! ``HIDDEN``, que nenhum outro desenho do app usa. Depois do quadro pronto, só as linhas da
//! reserva que continuam marcadas recebem a imagem: o que foi desenhado por cima (a ajuda, um
//! aviso, o "mais abaixo") apaga a marca e fica na frente.

use rats_claude::imagens::{Celula, RefImagem, Regiao, tamanho_em_celulas};
use ratatui::buffer::Cell;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

/// O que marca uma célula reservada para imagem.
pub const MARCA: Modifier = Modifier::HIDDEN;

/// Os pedaços de uma linha da reserva, com ``colunas`` células sobre o ``fundo``.
pub fn pedaco_reservado(colunas: usize, fundo: Style) -> Span<'static> {
    Span::styled(" ".repeat(colunas), fundo.add_modifier(MARCA))
}

/// A célula continua como a reserva a deixou: em branco e marcada.
pub fn celula_reservada(c: &Cell) -> bool {
    c.modifier.contains(MARCA) && c.symbol() == " "
}

/// O retângulo de uma imagem que começa na ``linha`` e na ``coluna`` e cabe em ``max_colunas``
/// × ``max_linhas``.
pub fn regiao(imagem: &RefImagem, celula: Celula, linha: usize, coluna: usize, max_colunas: usize, max_linhas: usize) -> Regiao {
    let (colunas, linhas) = tamanho_em_celulas(imagem, celula, max_colunas, max_linhas);
    Regiao { linha, coluna, colunas, linhas, imagem: imagem.clone() }
}
