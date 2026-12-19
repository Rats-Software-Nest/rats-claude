//! Largura dos emojis com seletor de variação (U+FE0F) igual no app e no terminal.
//!
//! Um símbolo estreito seguido do U+FE0F, como o ⚠️, ocupa 2 colunas para a medida do app e para
//! o tmux 3.4, mas só 1 para o GNOME Terminal (VTE). O resto da linha sai uma coluna à esquerda do
//! lugar, e a última coluna fica com o que estava na tela antes (sobras de bordas e divisórias).
//!
//! Antes de ir para a tela, cada um desses pares vira o símbolo seguido de um espaço: 1 + 1 coluna
//! para todos, as mesmas 2 com que a tela foi montada. O símbolo passa a sair em preto e branco.

use std::borrow::Cow;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const VS16: char = '\u{FE0F}';
pub const ZWJ: char = '\u{200D}';

/// O U+FE0F faz este caractere contar uma coluna a mais.
fn alarga(c: char) -> bool {
    let mut par = String::with_capacity(8);
    par.push(c);
    par.push(VS16);
    par.as_str().width() > c.width().unwrap_or(0)
}

/// Troca cada símbolo estreito + U+FE0F pelo símbolo + espaço, sem mudar a largura medida.
///
/// Sequências com ZWJ (bandeiras, famílias), que o terminal junta num glifo só, ficam intactas.
pub fn largura_estavel(texto: &str) -> Cow<'_, str> {
    if !texto.contains(VS16) {
        return Cow::Borrowed(texto);
    }
    let chars: Vec<char> = texto.chars().collect();
    let mut saida = String::with_capacity(texto.len());
    let mut mudou = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let par = i + 1 < chars.len()
            && chars[i + 1] == VS16
            && c != VS16
            && c != ZWJ
            && (i == 0 || chars[i - 1] != ZWJ)
            && chars.get(i + 2) != Some(&ZWJ);
        if par {
            saida.push(c);
            if alarga(c) {
                saida.push(' ');
                mudou = true;
            } else {
                saida.push(VS16);
            }
            i += 2;
            continue;
        }
        saida.push(c);
        i += 1;
    }
    if mudou { Cow::Owned(saida) } else { Cow::Borrowed(texto) }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn simbolo_estreito_com_seletor_vira_simbolo_e_espaco() {
        let texto = "Concluído ⚠\u{FE0F} fim";
        let saida = largura_estavel(texto);
        assert_eq!(saida, "Concluído ⚠  fim");
        assert!(!saida.contains(VS16));
        assert_eq!(saida.width(), texto.width());
    }

    #[test]
    fn outros_estreitos_com_seletor() {
        for simbolo in ['ℹ', '⏸', '✔', '❤'] {
            let texto = format!("a{simbolo}\u{FE0F}b");
            let saida = largura_estavel(&texto);
            assert_eq!(saida, format!("a{simbolo} b"));
            assert_eq!(saida.width(), texto.width());
        }
    }

    #[test]
    fn largos_e_texto_sem_seletor_ficam_como_estao() {
        for texto in ["⚪ \u{1F7E2} ✅ ❌", "texto comum", "⚠ sem seletor", ""] {
            assert_eq!(largura_estavel(texto), texto);
        }
    }

    #[test]
    fn largo_com_seletor_nao_ganha_espaco() {
        let texto = "⚪\u{FE0F}";
        assert_eq!(largura_estavel(texto), texto);
    }

    #[test]
    fn sequencia_com_zwj_fica_intacta() {
        let bandeira = "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}";
        let texto = format!("x {bandeira} y");
        assert_eq!(largura_estavel(&texto), texto);
    }

    #[test]
    fn sequencias_de_escape_ficam_intactas() {
        let texto = "\x1b[3;10H\x1b[38;2;255;176;0m⚠\u{FE0F}\x1b[0m|";
        assert_eq!(largura_estavel(texto), "\x1b[3;10H\x1b[38;2;255;176;0m⚠ \x1b[0m|");
    }
}
