//! As pastas que o seletor de pasta (F7) oferece para abrir uma sessão nova.
//!
//! Sem filtro, vêm os projetos recentes (os da lista de sessões) e, depois deles, as outras
//! pastas que moram ao lado deles (``~/Projects/*``), menos os worktrees, que são do repositório
//! de onde saíram. Um filtro com nome busca nessas mesmas pastas pelo nome. Um filtro que é
//! caminho (começa com ``/`` ou ``~``) lista as subpastas dele, como o completar do shell.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Quantas pastas o seletor mostra de uma vez.
pub const LIMITE: usize = 12;

/// ``~`` no começo vira a pasta pessoal.
pub fn expandir(caminho: &str, casa: &str) -> String {
    if caminho == "~" {
        return casa.to_string();
    }
    match caminho.strip_prefix("~/") {
        Some(resto) if !casa.is_empty() => format!("{}/{resto}", casa.trim_end_matches('/')),
        _ => caminho.to_string(),
    }
}

/// O filtro é um caminho, não um nome.
pub fn eh_caminho(filtro: &str) -> bool {
    filtro.starts_with('/') || filtro.starts_with('~')
}

/// Um worktree tem ``.git`` como arquivo, não como pasta.
fn eh_worktree(pasta: &Path) -> bool {
    pasta.join(".git").is_file()
}

/// As subpastas de ``pasta`` (sem as escondidas, a não ser que ``escondidas``), em ordem.
fn subpastas(pasta: &Path, escondidas: bool) -> Vec<PathBuf> {
    let Ok(ler) = std::fs::read_dir(pasta) else { return vec![] };
    let mut v: Vec<PathBuf> = ler
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| escondidas || !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

fn texto(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn nome(p: &str) -> String {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_lowercase()
}

/// As pastas para o ``filtro``. ``recentes`` são os projetos da lista, o mais ativo primeiro.
pub fn sugerir(recentes: &[String], filtro: &str, casa: &str) -> Vec<String> {
    let filtro = filtro.trim();
    if eh_caminho(filtro) {
        return pelo_caminho(filtro, casa);
    }
    let mut vistos: HashSet<String> = HashSet::new();
    let mut todas: Vec<String> = vec![];
    for r in recentes {
        let r = r.trim_end_matches('/');
        if r.starts_with('/') && Path::new(r).is_dir() && vistos.insert(r.to_string()) {
            todas.push(r.to_string());
        }
    }
    let mut maes: Vec<PathBuf> = vec![];
    for r in &todas {
        if let Some(m) = Path::new(r).parent()
            && !maes.iter().any(|x| x == m) {
                maes.push(m.to_path_buf());
            }
    }
    for m in maes {
        for p in subpastas(&m, false) {
            if !eh_worktree(&p) && vistos.insert(texto(&p)) {
                todas.push(texto(&p));
            }
        }
    }
    let f = filtro.to_lowercase();
    // Quem começa com o filtro vem antes de quem só o contém; dentro de cada um, a ordem de antes.
    let (comeca, contem): (Vec<String>, Vec<String>) =
        todas.into_iter().filter(|p| nome(p).contains(&f)).partition(|p| nome(p).starts_with(&f));
    comeca.into_iter().chain(contem).take(LIMITE).collect()
}

/// ``~/Pro`` lista ``~/Projects``; ``~/Projects/`` lista o que está dentro (e a própria pasta).
fn pelo_caminho(filtro: &str, casa: &str) -> Vec<String> {
    // Sem pasta pessoal conhecida, ``~`` não aponta para lugar nenhum.
    if filtro.starts_with('~') && casa.is_empty() {
        return vec![];
    }
    let cheio = expandir(filtro, casa);
    let (mae, comeco) = if cheio.ends_with('/') || filtro == "~" {
        (cheio.trim_end_matches('/').to_string(), String::new())
    } else {
        match cheio.rsplit_once('/') {
            Some((m, c)) => (m.to_string(), c.to_string()),
            None => return vec![],
        }
    };
    let mae_path = if mae.is_empty() { PathBuf::from("/") } else { PathBuf::from(&mae) };
    let mut v = vec![];
    if comeco.is_empty() && mae_path.is_dir() {
        v.push(texto(&mae_path));
    }
    let c = comeco.to_lowercase();
    v.extend(
        subpastas(&mae_path, comeco.starts_with('.'))
            .into_iter()
            .filter(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase().starts_with(&c)).unwrap_or(false))
            .map(|p| texto(&p)),
    );
    v.truncate(LIMITE);
    v
}

/// O que o Tab põe no filtro para uma pasta: o caminho, curto com ``~``, terminado em ``/``.
pub fn completar(pasta: &str, casa: &str) -> String {
    let casa = casa.trim_end_matches('/');
    let curto = if !casa.is_empty() && (pasta == casa || pasta.starts_with(&format!("{casa}/"))) {
        format!("~{}", &pasta[casa.len()..])
    } else {
        pasta.to_string()
    };
    if curto.ends_with('/') { curto } else { format!("{curto}/") }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn arvore() -> (tempfile::TempDir, String) {
        let d = tempfile::tempdir().unwrap();
        let raiz = d.path().to_string_lossy().into_owned();
        for p in ["Projects/rtc/.git", "Projects/laudia-server/.git", "Projects/lr", "Projects/.escondida", "Projects/rtc-usage", "outra/coisa"] {
            std::fs::create_dir_all(d.path().join(p)).unwrap();
        }
        // ``rtc-usage`` é um worktree: ``.git`` é um arquivo.
        std::fs::write(d.path().join("Projects/rtc-usage/.git"), "gitdir: ../rtc/.git/worktrees/x").unwrap();
        (d, raiz)
    }

    #[test]
    fn sem_filtro_vem_os_recentes_e_depois_os_vizinhos() {
        let (_d, raiz) = arvore();
        let recentes = vec![format!("{raiz}/Projects/lr"), format!("{raiz}/outra/coisa"), String::new(), "/nao/existe".into()];
        let v = sugerir(&recentes, "", &raiz);
        assert_eq!(
            v,
            vec![
                format!("{raiz}/Projects/lr"),
                format!("{raiz}/outra/coisa"),
                format!("{raiz}/Projects/laudia-server"),
                format!("{raiz}/Projects/rtc"),
            ]
        );
    }

    #[test]
    fn filtro_por_nome_poe_quem_comeca_com_ele_antes() {
        let (_d, raiz) = arvore();
        let recentes = vec![format!("{raiz}/Projects/lr")];
        assert_eq!(sugerir(&recentes, "RT", &raiz), vec![format!("{raiz}/Projects/rtc")]);
        assert_eq!(
            sugerir(&recentes, "r", &raiz),
            vec![format!("{raiz}/Projects/rtc"), format!("{raiz}/Projects/lr"), format!("{raiz}/Projects/laudia-server")]
        );
        assert_eq!(sugerir(&recentes, "lr", &raiz), vec![format!("{raiz}/Projects/lr")]);
    }

    #[test]
    fn filtro_que_e_caminho_lista_as_subpastas() {
        let (_d, raiz) = arvore();
        assert_eq!(sugerir(&[], "~/Pro", &raiz), vec![format!("{raiz}/Projects")]);
        let dentro = sugerir(&[], "~/Projects/", &raiz);
        assert_eq!(dentro[0], format!("{raiz}/Projects"));
        assert!(dentro.contains(&format!("{raiz}/Projects/rtc-usage")), "pelo caminho, o worktree aparece: {dentro:?}");
        assert!(!dentro.iter().any(|p| p.ends_with(".escondida")));
        assert_eq!(sugerir(&[], "~/Projects/.e", &raiz), vec![format!("{raiz}/Projects/.escondida")]);
        assert_eq!(sugerir(&[], &format!("{raiz}/outra/c"), "/casa"), vec![format!("{raiz}/outra/coisa")]);
        assert!(sugerir(&[], "~/nada/", &raiz).is_empty());
        assert!(sugerir(&[], "~", "").is_empty() && sugerir(&[], "~/Projects/", "").is_empty());
    }

    #[test]
    fn completar_encurta_com_til_e_termina_em_barra() {
        assert_eq!(completar("/home/x/Projects", "/home/x"), "~/Projects/");
        assert_eq!(completar("/opt/y", "/home/x"), "/opt/y/");
        assert_eq!(expandir("~/a", "/home/x/"), "/home/x/a");
        assert_eq!(expandir("~", "/home/x"), "/home/x");
    }
}
