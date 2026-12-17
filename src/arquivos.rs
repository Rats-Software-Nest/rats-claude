//! Sugestões de arquivos para o ``@`` do prompt, como no Claude Code.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::processo::rodar_com_prazo;

pub const LIMITE_SUGESTOES: usize = 50;
pub const LIMITE_INDICE: usize = 20_000;
pub const PROFUNDIDADE_MAXIMA: usize = 4;
/// Pastas pesadas que não entram no índice quando a pasta não é um repositório git.
pub const IGNORADAS: [&str; 18] = [
    ".git", "node_modules", ".venv", "venv", "__pycache__", ".cache", ".mypy_cache", ".pytest_cache", ".ruff_cache", "dist",
    "build", ".next", ".tox", "target", ".local", ".npm", ".cargo", "snap",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arquivo {
    /// Relativo à pasta da sessão; pastas terminam com "/".
    pub caminho: String,
}

impl Arquivo {
    pub fn new(caminho: impl Into<String>) -> Self {
        Self { caminho: caminho.into() }
    }

    pub fn pasta(&self) -> bool {
        self.caminho.ends_with('/')
    }
}

/// O ``@`` que está sendo digitado: (posição do ``@``, o que vem depois dele até o cursor).
///
/// Posições em bytes. Só vale no começo de uma palavra, para não confundir com e-mails.
pub fn token_arroba(texto: &str, cursor: usize) -> Option<(usize, String)> {
    let antes = texto.get(..cursor.min(texto.len()))?;
    let inicio = antes.rfind('@')?;
    if let Some(anterior) = antes[..inicio].chars().last()
        && !anterior.is_whitespace()
    {
        return None;
    }
    let fragmento = &antes[inicio + 1..];
    if fragmento.chars().any(char::is_whitespace) {
        return None;
    }
    Some((inicio, fragmento.to_string()))
}

fn nome_final(caminho: &str) -> &str {
    caminho.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

/// Visíveis antes das ocultas; dentro de cada grupo, ordem alfabética.
fn ordenar(nomes: &mut [String]) {
    nomes.sort_by_cached_key(|n| (nome_final(n).starts_with('.'), n.to_lowercase()));
}

fn eh_pasta(caminho: &Path) -> bool {
    fs::metadata(caminho).map(|m| m.is_dir()).unwrap_or(false)
}

/// O conteúdo de uma pasta, relativo a ``cwd``. Pastas terminam com ``/``.
pub fn listar_pasta(cwd: &str, sub: &str) -> Vec<Arquivo> {
    let alvo = Path::new(cwd).join(sub);
    let Ok(entradas) = fs::read_dir(&alvo) else { return Vec::new() };
    let mut nomes: Vec<String> = entradas
        .flatten()
        .map(|e| {
            let nome = e.file_name().to_string_lossy().into_owned();
            let barra = if eh_pasta(&e.path()) { "/" } else { "" };
            format!("{sub}{nome}{barra}")
        })
        .collect();
    ordenar(&mut nomes);
    nomes.into_iter().map(Arquivo::new).collect()
}

/// Os arquivos da pasta para a busca: ``git ls-files`` num repositório; senão, uma varredura rasa.
pub fn indexar(cwd: &str) -> Vec<String> {
    let args = ["-C", cwd, "ls-files", "--cached", "--others", "--exclude-standard"];
    if let Some(saida) = rodar_com_prazo("git", &args, Duration::from_secs(5))
        && saida.status.success()
    {
        {
            let texto = String::from_utf8_lossy(&saida.stdout);
            let arquivos: Vec<String> = texto.lines().filter(|x| !x.is_empty()).take(LIMITE_INDICE).map(str::to_string).collect();
            let mut pastas: BTreeSet<String> = BTreeSet::new();
            for a in &arquivos {
                if let Some((p, _)) = a.rsplit_once('/') {
                    let partes: Vec<&str> = p.split('/').collect();
                    for i in 1..=partes.len() {
                        pastas.insert(format!("{}/", partes[..i].join("/")));
                    }
                }
            }
            return pastas.into_iter().chain(arquivos).collect();
        }
    }
    let mut achados = Vec::new();
    varrer(Path::new(cwd), "", 0, &mut achados);
    achados.truncate(LIMITE_INDICE);
    achados
}

/// Como o ``os.walk`` de cima para baixo: lista a pasta, depois desce em cada subpasta.
/// Devolve falso quando o limite foi atingido e a varredura deve parar.
fn varrer(raiz: &Path, rel: &str, profundidade: usize, achados: &mut Vec<String>) -> bool {
    let Ok(entradas) = fs::read_dir(raiz) else { return true };
    let mut pastas: Vec<(String, bool)> = Vec::new(); // (nome, é link)
    let mut arquivos: Vec<String> = Vec::new();
    for e in entradas.flatten() {
        let nome = e.file_name().to_string_lossy().into_owned();
        let link = e.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if eh_pasta(&e.path()) {
            pastas.push((nome, link));
        } else {
            arquivos.push(nome);
        }
    }
    pastas.sort();
    arquivos.sort();
    pastas.retain(|(p, _)| !IGNORADAS.contains(&p.as_str()) && !p.starts_with('.'));
    if profundidade >= PROFUNDIDADE_MAXIMA {
        pastas.clear();
    }
    let prefixo = if rel.is_empty() { String::new() } else { format!("{rel}/") };
    achados.extend(pastas.iter().map(|(p, _)| format!("{prefixo}{p}/")));
    achados.extend(arquivos.iter().map(|a| format!("{prefixo}{a}")));
    if achados.len() >= LIMITE_INDICE {
        return false;
    }
    for (p, link) in &pastas {
        if *link {
            continue; // o os.walk não segue links para pastas
        }
        if !varrer(&raiz.join(p), &format!("{prefixo}{p}"), profundidade + 1, achados) {
            return false;
        }
    }
    true
}

/// O que mostrar depois do ``@``.
///
/// Com ``/`` no texto, navega na pasta (``src/ap`` lista ``src/`` filtrando por ``ap``).
/// Sem ``/``, mostra a pasta da sessão filtrada e, com texto, também os arquivos do
/// índice cujo nome ou caminho contenha o texto.
pub fn sugerir(cwd: &str, fragmento: &str, indice: Option<&[String]>) -> Vec<Arquivo> {
    if let Some((sub, nome)) = fragmento.rsplit_once('/') {
        let sub = format!("{sub}/");
        let entradas = listar_pasta(cwd, &sub);
        let busca = nome.to_lowercase();
        let resto = |a: &Arquivo| a.caminho[sub.len()..].to_lowercase();
        let comeca: Vec<&Arquivo> = entradas.iter().filter(|a| resto(a).starts_with(&busca)).collect();
        let contem = entradas.iter().filter(|a| !comeca.contains(a) && resto(a).contains(&busca));
        return comeca.iter().copied().chain(contem).take(LIMITE_SUGESTOES).cloned().collect();
    }

    let busca = fragmento.to_lowercase();
    let topo = listar_pasta(cwd, "");
    if busca.is_empty() {
        return topo.into_iter().take(LIMITE_SUGESTOES).collect();
    }
    let mut vistos: HashSet<String> = HashSet::new();
    let mut resultado: Vec<Arquivo> = Vec::new();
    let mut juntar = |caminhos: Vec<&str>| {
        for c in caminhos {
            if resultado.len() >= LIMITE_SUGESTOES {
                break;
            }
            if vistos.insert(c.to_string()) {
                resultado.push(Arquivo::new(c));
            }
        }
    };
    let nomes = indice.unwrap_or(&[]);
    let nome = |c: &str| nome_final(c).to_lowercase();
    juntar(topo.iter().filter(|a| a.caminho.to_lowercase().starts_with(&busca)).map(|a| a.caminho.as_str()).collect());
    juntar(nomes.iter().filter(|c| nome(c).starts_with(&busca)).map(String::as_str).collect());
    juntar(nomes.iter().filter(|c| nome(c).contains(&busca)).map(String::as_str).collect());
    juntar(topo.iter().filter(|a| a.caminho.to_lowercase().contains(&busca)).map(|a| a.caminho.as_str()).collect());
    juntar(nomes.iter().filter(|c| c.to_lowercase().contains(&busca)).map(String::as_str).collect());
    resultado
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn arroba() {
        assert_eq!(token_arroba("@", 1), Some((0, String::new())));
        assert_eq!(token_arroba("olha @src/ap", 12), Some((5, "src/ap".into())));
        assert_eq!(token_arroba("olha @src/ap e mais", 12), Some((5, "src/ap".into())));
        assert_eq!(token_arroba("email a@b.com", 13), None);
        assert_eq!(token_arroba("@src/app.py depois", 18), None);
        assert_eq!(token_arroba("sem arroba", 10), None);
        // Posições em bytes, com acentos antes do @.
        assert_eq!(token_arroba("ção @a", "ção @a".len()), Some((6, "a".into())));
    }

    fn projeto() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        fs::create_dir_all(p.join("src/app")).unwrap();
        fs::write(p.join("src/app/pedidos.py"), "").unwrap();
        fs::write(p.join("src/apoio.py"), "").unwrap();
        fs::write(p.join("README.md"), "").unwrap();
        fs::write(p.join(".env"), "").unwrap();
        fs::create_dir(p.join("docs")).unwrap();
        tmp
    }

    fn caminhos(v: Vec<Arquivo>) -> Vec<String> {
        v.into_iter().map(|a| a.caminho).collect()
    }

    #[test]
    fn listar() {
        let tmp = projeto();
        let p = tmp.path().to_str().unwrap();
        assert_eq!(caminhos(listar_pasta(p, "")), vec!["docs/", "README.md", "src/", ".env"]);
        assert_eq!(caminhos(listar_pasta(p, "src/")), vec!["src/apoio.py", "src/app/"]);
        assert!(listar_pasta(p, "nao-existe/").is_empty());
        assert!(Arquivo::new("src/").pasta() && !Arquivo::new("a.py").pasta());
    }

    #[test]
    fn sugerir_navega_em_pastas() {
        let tmp = projeto();
        let p = tmp.path().to_str().unwrap();
        assert_eq!(caminhos(sugerir(p, "", None)), vec!["docs/", "README.md", "src/", ".env"]);
        assert_eq!(caminhos(sugerir(p, "src/", None)), vec!["src/apoio.py", "src/app/"]);
        assert_eq!(caminhos(sugerir(p, "src/app", None)), vec!["src/app/"]);
        assert_eq!(caminhos(sugerir(p, "src/app/", None)), vec!["src/app/pedidos.py"]);
    }

    #[test]
    fn sugerir_busca_no_indice() {
        let tmp = projeto();
        let p = tmp.path().to_str().unwrap();
        let indice = indexar(p);
        assert!(indice.contains(&"src/app/pedidos.py".to_string()) && indice.contains(&"src/app/".to_string()));
        assert_eq!(caminhos(sugerir(p, "ped", Some(&indice))), vec!["src/app/pedidos.py"]);
        assert_eq!(caminhos(sugerir(p, "READ", Some(&indice)))[0], "README.md");
    }

    #[test]
    fn indice_usa_git_quando_e_repositorio() {
        if !crate::processo::existe("git") {
            return;
        }
        let tmp = projeto();
        let p = tmp.path();
        fs::write(p.join(".gitignore"), "docs/\nignorado.txt\n").unwrap();
        fs::write(p.join("ignorado.txt"), "").unwrap();
        let ok = std::process::Command::new("git").args(["init", "-q"]).arg(p).status().unwrap();
        assert!(ok.success());
        let indice = indexar(p.to_str().unwrap());
        assert!(!indice.contains(&"ignorado.txt".to_string()));
        assert!(indice.contains(&"src/app/pedidos.py".to_string()) && indice.contains(&"src/".to_string()));
    }
}
