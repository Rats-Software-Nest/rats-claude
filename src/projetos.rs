//! A que projeto uma pasta pertence, para agrupar as sessões na lista.
//!
//! Um worktree (``~/Projects/laudia-server-729``) pertence ao repositório de onde saiu
//! (``~/Projects/laudia-server``): o git diz qual é pelo ``--git-common-dir``. Quando o git não
//! responde (o worktree já foi removido, ou a pasta não é repositório), vale o nome: uma pasta
//! ``<base>-<número>…`` pertence a ``<base>`` se essa pasta existe ao lado dela.
//!
//! As pastas temporárias (``/tmp``, ``/var/tmp`` e os rascunhos do app do Claude em
//! ``~/.config/Claude/scratch-workspaces``) vão todas para um projeto só, ``TEMPORARIAS``.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::processo::rodar_com_prazo;

/// O projeto que junta as sessões de pastas temporárias. Não é caminho: começa com ``:``.
pub const TEMPORARIAS: &str = ":temporarias";

/// As pastas de onde tudo o que está dentro é temporário.
pub fn raizes_temporarias() -> Vec<PathBuf> {
    let mut v = vec![std::env::temp_dir(), PathBuf::from("/tmp"), PathBuf::from("/var/tmp")];
    if let Some(casa) = std::env::var_os("HOME") {
        v.push(PathBuf::from(casa).join(".config/Claude/scratch-workspaces"));
    }
    v
}

/// ``cwd`` é uma das ``raizes`` temporárias ou fica dentro de uma delas.
pub fn eh_temporaria(cwd: &str, raizes: &[PathBuf]) -> bool {
    let cwd = Path::new(cwd);
    raizes.iter().any(|r| cwd.starts_with(r))
}

/// O nome que aparece no cabeçalho do grupo: a última parte do caminho.
pub fn nome_projeto(caminho: &str) -> String {
    let limpo = caminho.trim_end_matches('/');
    let nome = limpo.rsplit('/').next().unwrap_or("");
    if nome.is_empty() { limpo.to_string() } else { nome.to_string() }
}

/// A raiz do repositório principal pelo git, ou ``None`` se o git não sabe.
fn pelo_git(cwd: &str) -> Option<String> {
    let saida = rodar_com_prazo(
        "git",
        &["-C", cwd, "rev-parse", "--path-format=absolute", "--git-common-dir"],
        Duration::from_secs(3),
    )?;
    if !saida.status.success() {
        return None;
    }
    let comum = String::from_utf8_lossy(&saida.stdout).trim().trim_end_matches('/').to_string();
    if comum.is_empty() {
        return None;
    }
    // ``/x/repo/.git`` → ``/x/repo``; um repositório nu (``/x/repo.git``) fica como está.
    let raiz = comum.strip_suffix("/.git").map(str::to_string).unwrap_or(comum);
    Some(raiz)
}

/// ``laudia-server-729`` e ``laudia-server-132-gates`` pertencem a ``laudia-server``, se ela existe.
pub fn pelo_nome(cwd: &str) -> Option<String> {
    let caminho = Path::new(cwd.trim_end_matches('/'));
    let nome = caminho.file_name()?.to_str()?;
    let pai = caminho.parent()?;
    let partes: Vec<&str> = nome.split('-').collect();
    // A primeira parte só de dígitos marca onde termina o nome do projeto.
    let corte = partes.iter().skip(1).position(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))? + 1;
    let base = partes[..corte].join("-");
    let irma = pai.join(&base);
    irma.is_dir().then(|| irma.to_string_lossy().into_owned())
}

/// O projeto de ``cwd``: ``TEMPORARIAS`` dentro de uma das ``raizes``; senão o repositório
/// principal, senão o projeto pelo nome, senão a própria pasta.
pub fn projeto_de(cwd: &str, raizes: &[PathBuf]) -> String {
    let cwd = cwd.trim_end_matches('/');
    if eh_temporaria(cwd, raizes) {
        return TEMPORARIAS.into();
    }
    if Path::new(cwd).is_dir()
        && let Some(raiz) = pelo_git(cwd)
    {
        return raiz;
    }
    pelo_nome(cwd).unwrap_or_else(|| cwd.to_string())
}

/// Guarda o projeto de cada pasta já vista: o git só roda uma vez por pasta.
pub struct Projetos {
    cache: HashMap<String, String>,
    raizes: Vec<PathBuf>,
}

impl Default for Projetos {
    fn default() -> Self {
        Self::com_raizes(raizes_temporarias())
    }
}

impl Projetos {
    /// Com outras pastas temporárias (os testes, que rodam dentro do ``/tmp``, passam nenhuma).
    pub fn com_raizes(raizes: Vec<PathBuf>) -> Self {
        Self { cache: HashMap::new(), raizes }
    }

    pub fn resolver(&mut self, cwd: &str) -> String {
        if let Some(p) = self.cache.get(cwd) {
            return p.clone();
        }
        let p = projeto_de(cwd, &self.raizes);
        self.cache.insert(cwd.to_string(), p.clone());
        p
    }

    /// O projeto de cada pasta de ``cwds``.
    pub fn mapa<'a>(&mut self, cwds: impl IntoIterator<Item = &'a str>) -> HashMap<String, String> {
        cwds.into_iter().filter(|c| !c.is_empty()).map(|c| (c.to_string(), self.resolver(c))).collect()
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::fs;
    use std::process::Command;

    #[test]
    fn nome() {
        assert_eq!(nome_projeto("/home/x/Projects/rtc"), "rtc");
        assert_eq!(nome_projeto("/home/x/Projects/rtc/"), "rtc");
        assert_eq!(nome_projeto("/"), "");
    }

    #[test]
    fn temporarias_vao_para_um_grupo_so() {
        let casa = std::env::var("HOME").unwrap_or_default();
        for c in [
            "/tmp".to_string(),
            "/tmp/fila-teste".into(),
            "/tmp/claude-1003/x/scratchpad/pasta-teste".into(),
            "/var/tmp/a".into(),
            format!("{casa}/.config/Claude/scratch-workspaces/f1/05/scratch-2026-12-01-2bcd8a"),
        ] {
            assert!(eh_temporaria(&c, &raizes_temporarias()), "{c}");
            assert_eq!(projeto_de(&c, &raizes_temporarias()), TEMPORARIAS, "{c}");
        }
        for c in ["/tmpx/a", "/home/x/Projects/tmp", "/home/x/.config/Claude"] {
            assert!(!eh_temporaria(c, &raizes_temporarias()), "{c}");
        }
        assert!(!eh_temporaria("/tmp/a", &[]));
    }

    #[test]
    fn worktree_removido_vai_pelo_nome() {
        let tmp = tempfile::tempdir().unwrap();
        let raiz = tmp.path();
        fs::create_dir(raiz.join("laudia-server")).unwrap();
        let s = |p: &str| raiz.join(p).to_string_lossy().into_owned();
        assert_eq!(pelo_nome(&s("laudia-server-729")), Some(s("laudia-server")));
        assert_eq!(pelo_nome(&s("laudia-server-132-gates")), Some(s("laudia-server")));
        assert_eq!(pelo_nome(&s("laudia-server-682-base86")), Some(s("laudia-server")));
        // Sem parte numérica, ou sem a pasta base ao lado: fica sozinha.
        assert_eq!(pelo_nome(&s("laudia-server-fila")), None);
        assert_eq!(pelo_nome(&s("laudia-app-663")), None);
        assert_eq!(pelo_nome(&s("123")), None);
        assert_eq!(projeto_de(&s("laudia-app-663"), &[]), s("laudia-app-663"));
        assert_eq!(projeto_de(&s("laudia-server-729"), &[]), s("laudia-server"));
    }

    #[test]
    fn worktree_vivo_vai_pelo_git() {
        let tmp = tempfile::tempdir().unwrap();
        let raiz = fs::canonicalize(tmp.path()).unwrap();
        let repo = raiz.join("repo");
        let git = |dir: &Path, args: &[&str]| {
            Command::new("git")
                .current_dir(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
                .args(args)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        fs::create_dir(&repo).unwrap();
        if !git(&repo, &["init", "-q"]) {
            return; // sem git na máquina
        }
        assert!(git(&repo, &["commit", "-q", "--allow-empty", "-m", "x"]));
        let wt = raiz.join("outro-nome");
        assert!(git(&repo, &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "card"]));
        fs::create_dir(repo.join("sub")).unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(projeto_de(&s(&wt), &[]), s(&repo));
        assert_eq!(projeto_de(&s(&repo.join("sub")), &[]), s(&repo));
        assert_eq!(projeto_de(&s(&repo), &[]), s(&repo));
        let mut p = Projetos::com_raizes(vec![]);
        let m = p.mapa([s(&wt).as_str(), ""]);
        assert_eq!(m.len(), 1);
        assert_eq!(m[&s(&wt)], s(&repo));
    }
}
