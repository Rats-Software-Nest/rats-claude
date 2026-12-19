//! Medida e quebra de texto em colunas de terminal.

use rats_claude::largura::largura_estavel;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub fn largura(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Texto pronto para a tela: emojis com largura estável (ver ``largura``) e sem tabulações.
pub fn limpo(s: &str) -> String {
    let s = largura_estavel(s);
    if s.contains('\t') || s.contains('\r') { s.replace('\t', "    ").replace('\r', "") } else { s.into_owned() }
}

pub fn span(s: &str, estilo: Style) -> Span<'static> {
    Span::styled(limpo(s), estilo)
}

/// Corta em ``max`` colunas, terminando com "…" quando não cabe.
pub fn cortar(s: &str, max: usize) -> String {
    if largura(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut saida = String::new();
    let mut w = 0;
    for g in s.graphemes(true) {
        let gw = largura(g);
        if w + gw > max - 1 {
            break;
        }
        saida.push_str(g);
        w += gw;
    }
    saida.push('…');
    saida
}

/// Completa com espaços até ``n`` colunas (ou corta, se passar).
pub fn ajustar(s: &str, n: usize) -> String {
    let s = cortar(s, n);
    let falta = n.saturating_sub(largura(&s));
    format!("{s}{}", " ".repeat(falta))
}

pub fn largura_spans(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| largura(&s.content)).sum()
}

/// Uma linha com fundo até a largura toda.
pub fn preencher(mut spans: Vec<Span<'static>>, total: usize, fundo: Style) -> Line<'static> {
    let w = largura_spans(&spans);
    if w < total {
        spans.push(Span::styled(" ".repeat(total - w), fundo));
    }
    Line::from(spans)
}

/// Corta uma linha de spans em ``max`` colunas.
pub fn cortar_spans(spans: Vec<Span<'static>>, max: usize) -> Vec<Span<'static>> {
    let mut saida = Vec::new();
    let mut w = 0;
    for s in spans {
        let sw = largura(&s.content);
        if w + sw <= max {
            w += sw;
            saida.push(s);
            continue;
        }
        let resto = max - w;
        if resto > 0 {
            saida.push(Span::styled(cortar(&s.content, resto), s.style));
        }
        break;
    }
    saida
}

/// Um pedaço do texto, com o índice do span de onde veio.
enum Peca {
    Palavra(String, Style, usize),
    Espaco(String, Style, usize),
    Quebra,
}

fn pecas(spans: &[Span<'static>]) -> Vec<Peca> {
    let mut saida = Vec::new();
    for (n, s) in spans.iter().enumerate() {
        let mut atual = String::new();
        let mut espaco = false;
        for g in s.content.graphemes(true) {
            if g == "\n" || g == "\r\n" {
                if !atual.is_empty() {
                    let t = std::mem::take(&mut atual);
                    saida.push(if espaco { Peca::Espaco(t, s.style, n) } else { Peca::Palavra(t, s.style, n) });
                }
                saida.push(Peca::Quebra);
                continue;
            }
            let e = g.chars().all(char::is_whitespace);
            if !atual.is_empty() && e != espaco {
                let t = std::mem::take(&mut atual);
                saida.push(if espaco { Peca::Espaco(t, s.style, n) } else { Peca::Palavra(t, s.style, n) });
            }
            espaco = e;
            atual.push_str(g);
        }
        if !atual.is_empty() {
            saida.push(if espaco { Peca::Espaco(atual, s.style, n) } else { Peca::Palavra(atual, s.style, n) });
        }
    }
    saida
}

/// Quebra por palavras em linhas de até ``max`` colunas. ``\n`` quebra a linha; uma palavra
/// maior que a linha é cortada onde for preciso.
pub fn envolver(spans: &[Span<'static>], max: usize) -> Vec<Vec<Span<'static>>> {
    envolver_com_origem(spans, max).into_iter().map(|l| l.into_iter().map(|(s, _)| s).collect()).collect()
}

/// O mesmo que ``envolver``, com o índice em ``spans`` de onde veio cada pedaço (o markdown o usa
/// para achar os links depois da quebra).
pub fn envolver_com_origem(spans: &[Span<'static>], max: usize) -> Vec<Vec<(Span<'static>, usize)>> {
    let max = max.max(1);
    let mut linhas: Vec<Vec<(Span<'static>, usize)>> = Vec::new();
    let mut linha: Vec<(Span<'static>, usize)> = Vec::new();
    let mut w = 0usize;
    let mut espacos: Vec<(String, Style, usize)> = Vec::new();
    let mut comeco_de_paragrafo = true;

    let fechar = |linha: &mut Vec<(Span<'static>, usize)>, w: &mut usize, linhas: &mut Vec<Vec<(Span<'static>, usize)>>| {
        linhas.push(std::mem::take(linha));
        *w = 0;
    };

    for p in pecas(spans) {
        match p {
            Peca::Quebra => {
                espacos.clear();
                fechar(&mut linha, &mut w, &mut linhas);
                comeco_de_paragrafo = true;
            }
            Peca::Espaco(t, st, n) => {
                if w == 0 && !comeco_de_paragrafo {
                    continue; // espaço no começo de uma linha quebrada some
                }
                espacos.push((t, st, n));
            }
            Peca::Palavra(t, st, n) => {
                let pw = largura(&t);
                let ew: usize = espacos.iter().map(|(e, ..)| largura(e)).sum();
                if w + ew + pw <= max {
                    for (e, est, ne) in espacos.drain(..) {
                        linha.push((Span::styled(e, est), ne));
                    }
                    w += ew + pw;
                    linha.push((Span::styled(t, st), n));
                } else {
                    espacos.clear();
                    if w > 0 {
                        fechar(&mut linha, &mut w, &mut linhas);
                    }
                    if pw <= max {
                        w = pw;
                        linha.push((Span::styled(t, st), n));
                    } else {
                        let mut pedaco = String::new();
                        for g in t.graphemes(true) {
                            let gw = largura(g);
                            if w + gw > max && w > 0 {
                                linha.push((Span::styled(std::mem::take(&mut pedaco), st), n));
                                fechar(&mut linha, &mut w, &mut linhas);
                            }
                            pedaco.push_str(g);
                            w += gw;
                        }
                        if !pedaco.is_empty() {
                            linha.push((Span::styled(pedaco, st), n));
                        }
                    }
                }
                comeco_de_paragrafo = false;
            }
        }
    }
    if !linha.is_empty() || linhas.is_empty() {
        linhas.push(linha);
    }
    linhas
}

/// O ``envolver_duro`` de uma linha de pedaços com estilo: quebra em ``max`` colunas, no meio
/// da palavra, e cada pedaço leva o estilo dele para a linha onde caiu.
pub fn envolver_duro_spans(pedacos: &[Span<'static>], max: usize) -> Vec<Vec<Span<'static>>> {
    let max = max.max(1);
    let mut saida = vec![Vec::new()];
    let mut w = 0;
    for p in pedacos {
        let mut atual = String::new();
        for g in p.content.graphemes(true) {
            let gw = largura(g);
            if w + gw > max && w > 0 {
                if !atual.is_empty() {
                    saida.last_mut().unwrap().push(Span::styled(std::mem::take(&mut atual), p.style));
                }
                saida.push(Vec::new());
                w = 0;
            }
            atual.push_str(g);
            w += gw;
        }
        if !atual.is_empty() {
            saida.last_mut().unwrap().push(Span::styled(atual, p.style));
        }
    }
    saida
}

/// Quebra sem procurar palavras: cada linha leva até ``max`` colunas (para código).
pub fn envolver_duro(texto: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut saida = Vec::new();
    for linha in texto.split('\n') {
        let mut atual = String::new();
        let mut w = 0;
        for g in linha.graphemes(true) {
            let gw = largura(g);
            if w + gw > max && w > 0 {
                saida.push(std::mem::take(&mut atual));
                w = 0;
            }
            atual.push_str(g);
            w += gw;
        }
        saida.push(atual);
    }
    saida
}

#[cfg(test)]
mod testes {
    use super::*;

    fn texto(linhas: Vec<Vec<Span<'static>>>) -> Vec<String> {
        linhas.into_iter().map(|l| l.iter().map(|s| s.content.to_string()).collect()).collect()
    }

    #[test]
    fn quebra_por_palavra() {
        let s = vec![Span::raw("um dois tres quatro")];
        assert_eq!(texto(envolver(&s, 8)), vec!["um dois", "tres", "quatro"]);
        assert_eq!(texto(envolver(&[Span::raw("abcdefghij")], 4)), vec!["abcd", "efgh", "ij"]);
        assert_eq!(texto(envolver(&[Span::raw("a\n\nb")], 10)), vec!["a", "", "b"]);
        assert_eq!(texto(envolver(&[Span::raw("")], 10)), vec![""]);
        assert_eq!(texto(envolver(&[Span::raw("  recuo")], 10)), vec!["  recuo"]);
    }

    #[test]
    fn corta_com_reticencias() {
        assert_eq!(cortar("abcdef", 4), "abc…");
        assert_eq!(cortar("abc", 4), "abc");
        assert_eq!(ajustar("ab", 4), "ab  ");
        assert_eq!(envolver_duro("abcde", 2), vec!["ab", "cd", "e"]);
    }
}
