//! Confere que o ``CHANGELOG.md`` acompanha o ``Cargo.toml``: a versão do pacote tem a seção dela,
//! no formato que o ``scripts/lancar-versao.sh`` lê para as notas da release, e a seção
//! ``Não lançado`` existe para os PRs anotarem o que muda, nas subseções de tipo de que o script
//! tira o número da próxima versão. Assim o PR que anota fora do formato cai aqui, e não na hora
//! de lançar. E a seção de uma versão já lançada fica como estava na tag: o PR aberto durante o
//! lançamento, que trouxe a ``develop`` sem conflito, não esconde a linha dele numa versão que já
//! saiu sem ela.

const CHANGELOG: &str = include_str!("../CHANGELOG.md");

#[test]
fn tem_a_secao_nao_lancado() {
    assert!(CHANGELOG.lines().any(|l| l == "## Não lançado"), "falta a seção '## Não lançado' no CHANGELOG.md");
}

#[test]
fn tem_a_secao_da_versao_do_cargo_com_a_data() {
    let cabecalho = format!("## {} — ", env!("CARGO_PKG_VERSION"));
    let linha = CHANGELOG.lines().find(|l| l.starts_with(&cabecalho));
    let data = linha.map(|l| &l[cabecalho.len()..]);
    assert!(
        data.is_some_and(|d| chrono::NaiveDate::parse_from_str(d, "%d/%m/%Y").is_ok()),
        "falta no CHANGELOG.md a linha '{cabecalho}dd/mm/aaaa' (achei: {linha:?})"
    );
}

/// As subseções de ``Não lançado``, na ordem em que vão. O ``scripts/lancar-versao.sh`` tira o
/// número da versão delas, pelos mesmos nomes.
const TIPOS: [&str; 3] = ["Mudanças incompatíveis", "Novidades", "Correções"];

/// Confere ``Não lançado``: só as subseções de ``TIPOS``, na ordem, sem repetir e sem ficar vazia,
/// e todo item numa delas. A linha que começa com espaço continua o item de cima.
fn erro_no_nao_lancado(changelog: &str) -> Option<String> {
    let linhas = changelog.lines().skip_while(|l| *l != "## Não lançado").skip(1);
    let mut ultimo: Option<usize> = None;
    let mut itens = 0;
    for linha in linhas.take_while(|l| !l.starts_with("## ")) {
        if let Some(nome) = linha.strip_prefix("### ") {
            let Some(i) = TIPOS.iter().position(|t| *t == nome) else {
                return Some(format!("subseção '{nome}' fora dos tipos {TIPOS:?}"));
            };
            if let Some(u) = ultimo.filter(|_| itens == 0) {
                return Some(format!("subseção '{}' vazia", TIPOS[u]));
            }
            if ultimo.is_some_and(|u| u >= i) {
                return Some(format!("subseção '{nome}' fora da ordem {TIPOS:?}, ou repetida"));
            }
            ultimo = Some(i);
            itens = 0;
        } else if linha.starts_with("- ") {
            if ultimo.is_none() {
                return Some(format!("item fora de uma subseção: '{linha}'"));
            }
            itens += 1;
        } else if !linha.trim().is_empty() && !(linha.starts_with(' ') && itens > 0) {
            return Some(format!("linha que não é subseção nem item: '{linha}'"));
        }
    }
    if let Some(u) = ultimo.filter(|_| itens == 0) {
        return Some(format!("subseção '{}' vazia", TIPOS[u]));
    }
    None
}

#[test]
fn nao_lancado_so_tem_itens_nas_subsecoes_de_tipo() {
    assert_eq!(erro_no_nao_lancado(CHANGELOG), None, "a seção '## Não lançado' do CHANGELOG.md está fora do formato");
}

#[test]
fn a_conferencia_do_nao_lancado_acha_cada_erro() {
    let com = |corpo: &str| erro_no_nao_lancado(&format!("# Changelog\n\n## Não lançado\n{corpo}\n## 0.1.0 — 08/12/2026\n\n- velho\n"));
    assert_eq!(com(""), None);
    assert_eq!(com("\n### Novidades\n\n- um\n  continua\n\n### Correções\n\n- dois\n"), None);
    assert!(com("\n- solto\n").is_some_and(|e| e.contains("fora de uma subseção")));
    assert!(com("\n### Melhorias\n\n- um\n").is_some_and(|e| e.contains("fora dos tipos")));
    assert!(com("\n### Correções\n\n- um\n\n### Novidades\n\n- dois\n").is_some_and(|e| e.contains("ordem")));
    assert!(com("\n### Novidades\n\n- um\n\n### Novidades\n\n- dois\n").is_some_and(|e| e.contains("repetida")));
    assert!(com("\n### Novidades\n\n### Correções\n\n- um\n").is_some_and(|e| e.contains("vazia")));
    assert!(com("\n### Correções\n").is_some_and(|e| e.contains("vazia")));
    assert!(com("\ntexto solto\n").is_some_and(|e| e.contains("nem item")));
}

/// A seção ``cabecalho`` (``## X.Y.Z — ``), do cabeçalho até o próximo ``## ``.
fn secao<'a>(changelog: &'a str, cabecalho: &str) -> Vec<&'a str> {
    changelog.lines().skip_while(|l| !l.starts_with(cabecalho)).skip(1).take_while(|l| !l.starts_with("## ")).collect()
}

#[test]
fn as_versoes_lancadas_ficam_como_na_tag() {
    let versoes = CHANGELOG.lines().filter_map(|l| l.strip_prefix("## ")?.split_once(" — ").map(|(v, _)| v));
    for versao in versoes {
        // Sem o ``git`` ou sem a tag (a versão que o script está preparando, ou um pacote sem o
        // ``.git``), não há com que comparar.
        let Ok(saida) = std::process::Command::new("git")
            .args(["show", &format!("refs/tags/v{versao}:CHANGELOG.md")])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(std::process::Stdio::null())
            .output()
        else {
            continue;
        };
        if !saida.status.success() {
            continue;
        }
        let da_tag = String::from_utf8_lossy(&saida.stdout);
        let cabecalho = format!("## {versao} — ");
        assert_eq!(
            secao(CHANGELOG, &cabecalho),
            secao(&da_tag, &cabecalho),
            "a seção da {versao} no CHANGELOG.md mudou depois da tag v{versao}: a linha nova vai em '## Não lançado'"
        );
    }
}
