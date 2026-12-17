//! O ambiente da sessão para a lateral: a máquina e o estado do git na pasta.
//!
//! O git roda fora da thread da tela, com prazo, porque numa pasta grande o ``git status``
//! pode demorar.

use std::time::Duration;

use crate::processo::rodar_com_prazo;

const PRAZO_GIT: Duration = Duration::from_secs(2);

/// O estado do git numa pasta.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfoGit {
    /// ``None`` com o HEAD solto (checkout de um commit, rebase no meio).
    pub branch: Option<String>,
    /// A pasta é um worktree ligado (``git worktree add``), e não o clone original.
    pub worktree: bool,
    /// Arquivos alterados, novos ou em conflito.
    pub alterados: usize,
    /// Commits à frente e atrás da branch remota; ``None`` sem branch remota.
    pub frente_atras: Option<(u64, u64)>,
}

/// O nome da máquina, como o ``hostname`` mostra.
pub fn maquina() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: o buffer é nosso e o tamanho passado é o dele; o gethostname só escreve ali dentro.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    if !ok {
        return String::new();
    }
    let fim = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..fim]).into_owned()
}

/// O estado do git em ``cwd``; ``None`` quando a pasta não é um repositório ou o git não responde.
pub fn ler_git(cwd: &str) -> Option<InfoGit> {
    let dirs = rodar_com_prazo(
        "git",
        &["-C", cwd, "rev-parse", "--path-format=absolute", "--git-dir", "--git-common-dir"],
        PRAZO_GIT,
    )?;
    if !dirs.status.success() {
        return None;
    }
    let dirs = String::from_utf8_lossy(&dirs.stdout).into_owned();
    let mut linhas = dirs.lines();
    let worktree = eh_worktree(linhas.next().unwrap_or(""), linhas.next().unwrap_or(""));
    let status = rodar_com_prazo("git", &["-C", cwd, "status", "--porcelain=v2", "--branch"], PRAZO_GIT)?;
    if !status.status.success() {
        return None;
    }
    let mut info = interpretar_status(&String::from_utf8_lossy(&status.stdout));
    info.worktree = worktree;
    Some(info)
}

/// Num worktree ligado o ``--git-dir`` fica dentro de ``.git/worktrees/`` do clone, e não é o comum.
fn eh_worktree(git_dir: &str, comum: &str) -> bool {
    let limpa = |s: &str| s.trim().trim_end_matches('/').to_string();
    !git_dir.trim().is_empty() && !comum.trim().is_empty() && limpa(git_dir) != limpa(comum)
}

/// Lê a saída do ``git status --porcelain=v2 --branch``.
fn interpretar_status(saida: &str) -> InfoGit {
    let mut info = InfoGit::default();
    for linha in saida.lines() {
        if let Some(cabeca) = linha.strip_prefix("# branch.head ") {
            info.branch = (cabeca != "(detached)").then(|| cabeca.to_string());
        } else if let Some(ab) = linha.strip_prefix("# branch.ab ") {
            let mut partes = ab.split_whitespace();
            let frente = partes.next().and_then(|a| a.strip_prefix('+')).and_then(|a| a.parse().ok());
            let atras = partes.next().and_then(|b| b.strip_prefix('-')).and_then(|b| b.parse().ok());
            if let (Some(f), Some(a)) = (frente, atras) {
                info.frente_atras = Some((f, a));
            }
        } else if !linha.starts_with('#') && !linha.trim().is_empty() {
            info.alterados += 1;
        }
    }
    info
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn le_a_branch_as_alteracoes_e_a_distancia() {
        let saida = "# branch.oid abc\n# branch.head develop\n# branch.upstream origin/develop\n# branch.ab +2 -1\n\
                     1 .M N... 100644 100644 100644 a a src/a.rs\n? novo.txt\nu UU N... 1 2 3 4 a b c x.rs\n";
        let info = interpretar_status(saida);
        assert_eq!(info, InfoGit { branch: Some("develop".into()), worktree: false, alterados: 3, frente_atras: Some((2, 1)) });
    }

    #[test]
    fn head_solto_e_sem_remoto() {
        let info = interpretar_status("# branch.oid abc\n# branch.head (detached)\n");
        assert_eq!(info, InfoGit::default());
    }

    #[test]
    fn worktree_pelos_diretorios() {
        assert!(!eh_worktree("/p/rtc/.git", "/p/rtc/.git/"));
        assert!(eh_worktree("/p/rtc/.git/worktrees/rtc-x", "/p/rtc/.git"));
        assert!(!eh_worktree("", ""));
    }

    fn git(pasta: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(pasta)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=principal"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn clone_e_worktree_de_verdade() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = tmp.path().join("clone");
        std::fs::create_dir(&clone).unwrap();
        git(&clone, &["init", "-q"]);
        git(&clone, &["commit", "-q", "--allow-empty", "-m", "inicio"]);
        std::fs::write(clone.join("novo.txt"), "x").unwrap();
        let wt = tmp.path().join("clone-1");
        git(&clone, &["worktree", "add", "-q", "-b", "card-1", wt.to_str().unwrap()]);

        let c = ler_git(clone.to_str().unwrap()).unwrap();
        assert_eq!((c.branch.as_deref(), c.worktree, c.alterados), (Some("principal"), false, 1));
        let w = ler_git(wt.to_str().unwrap()).unwrap();
        assert_eq!((w.branch.as_deref(), w.worktree, w.alterados), (Some("card-1"), true, 0));
        assert!(ler_git(tmp.path().to_str().unwrap()).is_none());
    }

    #[test]
    fn maquina_tem_nome() {
        assert!(!maquina().is_empty());
    }
}
