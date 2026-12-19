//! Links da conversa para outras sessões do Claude Code.
//!
//! Uma resposta que fala de outra sessão vira um atalho para ela de dois jeitos: o Claude escreve
//! um link markdown com o id (``[LAUDIA-134](sessao:843d07b1)``, como o rtc pede no prompt de
//! sistema), ou o texto traz o id solto (``843d07b1``), que só vira link quando bate com uma
//! sessão do disco. O id pode vir inteiro ou só o começo, e o clique o resolve contra as sessões
//! conhecidas: um começo que serve para mais de uma não abre nenhuma.

use std::ops::Range;

/// O esquema dos links markdown que apontam para uma sessão.
pub const ESQUEMA: &str = "sessao:";

/// O menor pedaço de id solto que vira link: com menos, um número qualquer do texto passaria.
pub const MINIMO_SOLTO: usize = 8;

/// O começo de id de um link ``sessao:``, em minúsculas; ``None`` em qualquer outro link.
pub fn destino(url: &str) -> Option<String> {
    let resto = url.strip_prefix(ESQUEMA)?.trim().trim_start_matches('/');
    (!resto.is_empty()).then(|| resto.to_lowercase())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Achado {
    Uma(String),
    Nenhuma,
    /// Quantas sessões começam com o pedaço dado.
    Varias(usize),
}

/// A sessão cujo id começa com ``prefixo``. ``ids`` vem em ordem e sem repetição, em minúsculas,
/// como os nomes dos arquivos do Claude Code.
pub fn resolver(ids: &[String], prefixo: &str) -> Achado {
    let prefixo = prefixo.trim().to_lowercase();
    if prefixo.is_empty() {
        return Achado::Nenhuma;
    }
    let inicio = ids.partition_point(|id| id.as_str() < prefixo.as_str());
    let achados: Vec<&String> = ids[inicio..].iter().take_while(|id| id.starts_with(&prefixo)).take(2).collect();
    match achados.as_slice() {
        [] => Achado::Nenhuma,
        [um] => Achado::Uma((*um).clone()),
        _ => Achado::Varias(ids[inicio..].iter().take_while(|id| id.starts_with(&prefixo)).count()),
    }
}

fn de_id(c: char) -> bool {
    c.is_ascii_hexdigit() || c == '-'
}

/// Os ids soltos no texto que batem com uma sessão só: (bytes no texto, id inteiro). Um pedaço
/// colado numa palavra (``LAUDIA-134``, ``abc_12345678``) não conta.
pub fn ids_no_texto(texto: &str, ids: &[String]) -> Vec<(Range<usize>, String)> {
    let mut saida = Vec::new();
    if ids.is_empty() {
        return saida;
    }
    let de_palavra = |c: char| c.is_alphanumeric() || c == '_';
    let mut anterior: Option<char> = None;
    let mut chars = texto.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !de_id(c) {
            anterior = Some(c);
            continue;
        }
        // O trecho inteiro de caracteres de id, e só depois a checagem das pontas: em
        // ``LAUDIA-843d07b1``, o trecho é ``A-843d07b1``, colado no ``I``.
        let colado = anterior.is_some_and(de_palavra);
        let mut fim = i + c.len_utf8();
        while let Some(&(j, d)) = chars.peek().filter(|(_, d)| de_id(*d)) {
            fim = j + d.len_utf8();
            chars.next();
        }
        anterior = texto[..fim].chars().next_back();
        if colado || chars.peek().is_some_and(|(_, d)| de_palavra(*d)) {
            continue;
        }
        // Os hífens das pontas são pontuação, e não parte do id.
        let pedaco = &texto[i..fim];
        let antes = pedaco.len() - pedaco.trim_start_matches('-').len();
        let pedaco = pedaco.trim_matches('-');
        if pedaco.len() < MINIMO_SOLTO {
            continue;
        }
        if let Achado::Uma(id) = resolver(ids, pedaco) {
            saida.push((i + antes..i + antes + pedaco.len(), id));
        }
    }
    saida
}

#[cfg(test)]
mod testes {
    use super::*;

    fn ids() -> Vec<String> {
        let mut v: Vec<String> = ["843d07b1-1111-2222-3333-444444444444", "d04b27e9-aaaa-bbbb-cccc-dddddddddddd", "d04b27e9-ffff-bbbb-cccc-dddddddddddd"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn destino_so_do_esquema_sessao() {
        assert_eq!(destino("sessao:843D07B1").as_deref(), Some("843d07b1"));
        assert_eq!(destino("sessao://843d07b1").as_deref(), Some("843d07b1"));
        assert_eq!(destino("sessao:"), None);
        assert_eq!(destino("https://exemplo.com"), None);
    }

    #[test]
    fn resolve_pelo_comeco_do_id() {
        let ids = ids();
        assert_eq!(resolver(&ids, "843d07b1"), Achado::Uma(ids[0].clone()));
        assert_eq!(resolver(&ids, "843D07B1-1111-2222-3333-444444444444"), Achado::Uma(ids[0].clone()));
        assert_eq!(resolver(&ids, "d04b27e9"), Achado::Varias(2));
        assert_eq!(resolver(&ids, "d04b27e9-a"), Achado::Uma(ids[1].clone()));
        assert_eq!(resolver(&ids, "2c49ca56"), Achado::Nenhuma);
        assert_eq!(resolver(&ids, " "), Achado::Nenhuma);
    }

    #[test]
    fn acha_ids_soltos_que_batem_com_uma_sessao() {
        let ids = ids();
        let texto = "Pelos IDs (843d07b1, d04b27e9 e 2c49ca56), LAUDIA-843d07b1, x843d07b1 e -843d07b1-.";
        let achados = ids_no_texto(texto, &ids);
        // O d04b27e9 serve para duas sessões, o 2c49ca56 para nenhuma, e os outros dois estão colados
        // numa palavra.
        assert_eq!(achados.len(), 2);
        assert_eq!(&texto[achados[0].0.clone()], "843d07b1");
        assert_eq!(achados[0].1, ids[0]);
        assert_eq!(&texto[achados[1].0.clone()], "843d07b1");
        assert!(achados[1].0.start > texto.find('x').unwrap());
        // Curto demais, mesmo batendo.
        assert!(ids_no_texto("o 843d07 caiu", &ids).is_empty());
        // O id inteiro também vale, e o texto com acento não atrapalha os bytes.
        let t = format!("sessão {} terminou", ids[1]);
        let a = ids_no_texto(&t, &ids);
        assert_eq!(&t[a[0].0.clone()], ids[1]);
        assert!(ids_no_texto(texto, &[]).is_empty());
    }
}
