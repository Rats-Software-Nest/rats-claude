//! O diff de uma sessão: tudo o que mudou na pasta dela desde o ramo de onde ela saiu.
//!
//! A base é o ``merge-base`` do HEAD com o ``origin/develop`` (sem ele, com o ``origin/HEAD``),
//! que num worktree criado pelo rtc é o commit de onde ele nasceu. O diff vai da base até
//! a árvore de trabalho: entram os commits da sessão e o que ainda não tem commit. Os arquivos
//! novos que o git ainda não conhece (fora do ``.gitignore``) entram inteiros, como no
//! ``git status``. Sem remoto, a base é o HEAD, e o diff é só o que não tem commit.
//!
//! O git roda fora da thread da tela; o painel só desenha as linhas já prontas.

use std::path::Path;
use std::time::Duration;

use crate::processo::rodar_git;

const PRAZO: Duration = Duration::from_secs(20);
const BASES: [&str; 2] = ["origin/develop", "origin/HEAD"];
/// A árvore vazia do git: a base de um repositório que ainda não tem commit.
const ARVORE_VAZIA: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Quantas linhas o painel leva no máximo; o resto é cortado com um aviso.
pub const MAX_LINHAS: usize = 20_000;
/// Arquivos novos maiores que isto aparecem só pelo nome.
const MAX_BYTES_NOVO: u64 = 256 * 1024;
const MAX_NOVOS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArquivoDiff {
    /// O caminho a partir da raiz do repositório (``antigo → novo`` num arquivo renomeado).
    pub caminho: String,
    pub novo: bool,
    pub apagado: bool,
    /// Binário, ou novo grande demais: só o nome aparece.
    pub sem_texto: bool,
    pub mais: usize,
    pub menos: usize,
    /// As linhas do diff a partir do primeiro ``@@``, com o sinal na frente.
    pub linhas: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffSessao {
    /// O ramo da base (``origin/develop``), ou ``HEAD`` sem remoto.
    pub base: String,
    /// O commit curto da base.
    pub commit: String,
    /// Quantos commits a sessão tem por cima da base.
    pub commits: usize,
    pub arquivos: Vec<ArquivoDiff>,
    /// Passou de ``MAX_LINHAS`` e parte ficou de fora.
    pub cortado: bool,
}

impl DiffSessao {
    pub fn mais(&self) -> usize {
        self.arquivos.iter().map(|a| a.mais).sum()
    }

    pub fn menos(&self) -> usize {
        self.arquivos.iter().map(|a| a.menos).sum()
    }
}

/// O tipo de cada linha do painel, que decide a cor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    /// O cabeçalho de um arquivo.
    Arquivo,
    /// ``@@ -1,3 +1,4 @@``.
    Trecho,
    Mais,
    Menos,
    Contexto,
    /// Uma linha de aviso (binário, cortado, ``\ No newline at end of file``).
    Nota,
}

/// Lê ``saida`` do ``git diff`` (formato unificado) em arquivos.
pub fn interpretar(saida: &str) -> Vec<ArquivoDiff> {
    let mut arquivos: Vec<ArquivoDiff> = vec![];
    let mut nos_trechos = false;
    let mut renomeado: (Option<String>, Option<String>) = (None, None);
    for linha in saida.lines() {
        if let Some(cabeca) = linha.strip_prefix("diff --git ") {
            // ``a/x b/x``: o nome certo vem depois, do ``---``/``+++`` ou do ``rename``; este é
            // só o de reserva (um binário não tem ``+++``).
            let nome = cabeca.split_once(" b/").map(|(_, b)| b).unwrap_or(cabeca);
            arquivos.push(ArquivoDiff { caminho: nome.to_string(), ..Default::default() });
            nos_trechos = false;
            renomeado = (None, None);
            continue;
        }
        let Some(a) = arquivos.last_mut() else { continue };
        if nos_trechos {
            match linha.as_bytes().first() {
                Some(b'+') => a.mais += 1,
                Some(b'-') => a.menos += 1,
                _ => {}
            }
            a.linhas.push(linha.to_string());
            continue;
        }
        if linha.starts_with("@@") {
            nos_trechos = true;
            a.linhas.push(linha.to_string());
        } else if linha.starts_with("new file mode") {
            a.novo = true;
        } else if linha.starts_with("deleted file mode") {
            a.apagado = true;
        } else if linha.starts_with("Binary files") || linha.starts_with("GIT binary patch") {
            a.sem_texto = true;
        } else if let Some(c) = linha.strip_prefix("rename from ") {
            renomeado.0 = Some(c.to_string());
        } else if let Some(c) = linha.strip_prefix("rename to ") {
            renomeado.1 = Some(c.to_string());
            if let (Some(de), Some(para)) = &renomeado {
                a.caminho = format!("{de} → {para}");
            }
        } else if let Some(c) = linha.strip_prefix("+++ b/") {
            if renomeado.1.is_none() {
                a.caminho = c.to_string();
            }
        } else if let Some(c) = linha.strip_prefix("--- a/")
            && a.apagado
        {
            a.caminho = c.to_string();
        }
    }
    arquivos
}

/// As linhas do painel: um cabeçalho por arquivo e o diff dele embaixo. Devolve também em que
/// linha começa cada arquivo, para pular de um para o outro.
pub fn linhas(d: &DiffSessao) -> (Vec<(Tipo, String)>, Vec<usize>) {
    let mut v = vec![];
    let mut inicios = vec![];
    for a in &d.arquivos {
        inicios.push(v.len());
        let marca = if a.novo {
            " (novo)"
        } else if a.apagado {
            " (apagado)"
        } else {
            ""
        };
        v.push((Tipo::Arquivo, format!("{}{marca}  +{} −{}", a.caminho, a.mais, a.menos)));
        if a.sem_texto {
            v.push((Tipo::Nota, "  binário ou grande demais: só o nome".into()));
        }
        for l in &a.linhas {
            let tipo = match l.as_bytes().first() {
                _ if l.starts_with("@@") => Tipo::Trecho,
                Some(b'+') => Tipo::Mais,
                Some(b'-') => Tipo::Menos,
                Some(b'\\') => Tipo::Nota,
                _ => Tipo::Contexto,
            };
            v.push((tipo, l.clone()));
        }
        v.push((Tipo::Contexto, String::new()));
    }
    if d.cortado {
        v.push((Tipo::Nota, format!("… o diff passou de {MAX_LINHAS} linhas e o resto ficou de fora")));
    }
    (v, inicios)
}

fn git(cwd: &str, args: &[&str]) -> Result<String, String> {
    let mut todos = vec!["-C", cwd];
    todos.extend_from_slice(args);
    let s = rodar_git(&todos, PRAZO)?;
    if s.ok {
        Ok(s.stdout)
    } else {
        let erro = s.stderr.trim();
        Err(if erro.is_empty() { format!("git {} falhou", args.first().unwrap_or(&"")) } else { erro.to_string() })
    }
}

/// O ramo e o commit da base do diff de ``cwd``.
///
/// Primeiro o ramo que a branch segue (``git switch -c x origin/<épico>`` segue o épico), a não
/// ser que ele seja a própria branch no remoto, que depois de um ``push -u`` daria só o que não
/// subiu. Depois o ``origin/develop`` e o ``origin/HEAD``.
fn base(cwd: &str) -> (String, String) {
    let branch = git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map(|b| b.trim().to_string()).unwrap_or_default();
    let segue = git(cwd, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
        .map(|u| u.trim().to_string())
        .ok()
        .filter(|u| !u.is_empty() && !branch.is_empty() && u.split_once('/').map(|(_, b)| b) != Some(branch.as_str()));
    for c in segue.iter().map(String::as_str).chain(BASES) {
        if let Ok(sha) = git(cwd, &["merge-base", "HEAD", c]) {
            let nome = git(cwd, &["rev-parse", "--abbrev-ref", c]).map(|n| n.trim().to_string()).ok().filter(|n| !n.is_empty() && n != "HEAD");
            return (nome.unwrap_or_else(|| c.to_string()), sha.trim().to_string());
        }
    }
    ("HEAD".into(), "HEAD".into())
}

/// Um arquivo novo, ainda fora do git, como um diff de linhas que entram.
fn arquivo_novo(raiz: &Path, caminho: &str) -> ArquivoDiff {
    let mut a = ArquivoDiff { caminho: caminho.to_string(), novo: true, ..Default::default() };
    let p = raiz.join(caminho);
    let grande = std::fs::metadata(&p).map(|m| m.len() > MAX_BYTES_NOVO).unwrap_or(true);
    let texto = if grande { None } else { std::fs::read(&p).ok().filter(|b| !b.contains(&0)) };
    match texto {
        Some(bytes) => {
            let texto = String::from_utf8_lossy(&bytes);
            let n = texto.lines().count();
            a.linhas.push(format!("@@ -0,0 +1,{n} @@"));
            a.linhas.extend(texto.lines().map(|l| format!("+{l}")));
            a.mais = n;
        }
        None => a.sem_texto = true,
    }
    a
}

/// O diff da sessão em ``cwd``; ``Ok(None)`` fora de um repositório git.
pub fn ler(cwd: &str) -> Result<Option<DiffSessao>, String> {
    let Ok(raiz) = git(cwd, &["rev-parse", "--show-toplevel"]) else { return Ok(None) };
    let raiz = raiz.trim().to_string();
    // Sem nenhum commit ainda, o diff é contra a árvore vazia: tudo o que está no índice entra.
    let sem_commit = git(&raiz, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err();
    let (nome_base, sha) = if sem_commit { ("nenhum commit".to_string(), ARVORE_VAZIA.to_string()) } else { base(&raiz) };
    let commits = if sem_commit {
        0
    } else {
        git(&raiz, &["rev-list", "--count", &format!("{sha}..HEAD")]).ok().and_then(|n| n.trim().parse().ok()).unwrap_or(0)
    };
    // Os prefixos e as aspas fixos: o ``interpretar`` conta com ``a/`` e ``b/`` e com o nome
    // sem escapes, seja qual for a configuração do git da pessoa (``diff.noprefix``,
    // ``diff.mnemonicPrefix``, ``diff.relative``, nomes com acento).
    let saida = git(
        &raiz,
        &["-c", "core.quotePath=false", "diff", "--no-color", "--no-ext-diff", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/", "-M", &sha],
    )?;
    let mut arquivos = interpretar(&saida);
    let novos = git(&raiz, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let mut novos: Vec<&str> = novos.split('\0').filter(|c| !c.is_empty()).collect();
    novos.sort_unstable();
    let sobra = novos.len().saturating_sub(MAX_NOVOS);
    arquivos.extend(novos.into_iter().take(MAX_NOVOS).map(|c| arquivo_novo(Path::new(&raiz), c)));
    arquivos.sort_by(|a, b| a.caminho.cmp(&b.caminho));
    // O corte: os arquivos entram inteiros enquanto couberem.
    let mut total = 0;
    let mut cortado = sobra > 0;
    for a in arquivos.iter_mut() {
        if total + a.linhas.len() > MAX_LINHAS {
            a.linhas.truncate(MAX_LINHAS.saturating_sub(total));
            cortado = true;
        }
        total += a.linhas.len();
    }
    let commit = if sem_commit {
        "vazio".to_string()
    } else {
        git(&raiz, &["rev-parse", "--short", &sha]).map(|c| c.trim().to_string()).unwrap_or_else(|_| sha.chars().take(7).collect())
    };
    Ok(Some(DiffSessao { base: nome_base, commit, commits, arquivos, cortado }))
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::process::Command;

    const DIFF: &str = "\
diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,3 @@
 fn a() {
-    velho();
+    novo();
 }
diff --git a/velho.txt b/velho.txt
deleted file mode 100644
index 3333333..0000000
--- a/velho.txt
+++ /dev/null
@@ -1 +0,0 @@
-tchau
\\ No newline at end of file
diff --git a/img.png b/img.png
new file mode 100644
index 0000000..4444444
Binary files /dev/null and b/img.png differ
diff --git a/de.rs b/para.rs
similarity index 90%
rename from de.rs
rename to para.rs
index 5555555..6666666 100644
--- a/de.rs
+++ b/para.rs
@@ -1 +1 @@
-x
+y
";

    #[test]
    fn interpreta_o_diff_unificado() {
        let a = interpretar(DIFF);
        assert_eq!(a.len(), 4);
        assert_eq!((a[0].caminho.as_str(), a[0].mais, a[0].menos), ("src/a.rs", 1, 1));
        assert_eq!(a[0].linhas.len(), 5);
        assert!(a[1].apagado && a[1].caminho == "velho.txt" && a[1].menos == 1);
        assert!(a[2].novo && a[2].sem_texto && a[2].caminho == "img.png");
        assert_eq!(a[3].caminho, "de.rs → para.rs");
        // As linhas ``---``/``+++`` do cabeçalho não contam como linhas que saem ou entram.
        assert_eq!((a[3].mais, a[3].menos), (1, 1));
    }

    #[test]
    fn linhas_do_painel() {
        let d = DiffSessao { arquivos: interpretar(DIFF), cortado: true, ..Default::default() };
        let (v, inicios) = linhas(&d);
        assert_eq!(inicios.len(), 4);
        assert_eq!(v[inicios[0]], (Tipo::Arquivo, "src/a.rs  +1 −1".into()));
        assert_eq!(v[inicios[0] + 1].0, Tipo::Trecho);
        assert_eq!(v[inicios[0] + 3], (Tipo::Menos, "-    velho();".into()));
        assert_eq!(v[inicios[0] + 4], (Tipo::Mais, "+    novo();".into()));
        assert!(v[inicios[1]].1.contains("(apagado)"));
        assert_eq!(v[inicios[1] + 3].0, Tipo::Nota);
        assert_eq!(v[inicios[2] + 1].0, Tipo::Nota);
        assert!(v.last().unwrap().1.contains("ficou de fora"));
    }

    fn rodar(pasta: &Path, args: &[&str]) {
        let s = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
            .arg(pasta)
            .args(args)
            .output()
            .unwrap();
        assert!(s.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&s.stderr));
    }

    #[test]
    fn le_o_diff_desde_a_base_do_remoto() {
        let dir = tempfile::tempdir().unwrap();
        let raiz = dir.path().canonicalize().unwrap();
        let remoto = raiz.join("remoto.git");
        std::fs::create_dir_all(&remoto).unwrap();
        rodar(&remoto, &["init", "--bare", "-b", "develop"]);
        let clone = raiz.join("app");
        std::fs::create_dir_all(&clone).unwrap();
        rodar(&clone, &["init", "-b", "develop"]);
        std::fs::write(clone.join("a.txt"), "um\ndois\n").unwrap();
        rodar(&clone, &["add", "."]);
        rodar(&clone, &["commit", "-m", "base"]);
        rodar(&clone, &["remote", "add", "origin", remoto.to_str().unwrap()]);
        rodar(&clone, &["push", "-u", "origin", "develop"]);
        // A sessão: um commit e uma mudança sem commit por cima da base, e um arquivo novo.
        rodar(&clone, &["switch", "-c", "trabalho"]);
        std::fs::write(clone.join("a.txt"), "um\ndois\ntres\n").unwrap();
        rodar(&clone, &["commit", "-am", "tres"]);
        std::fs::write(clone.join("a.txt"), "UM\ndois\ntres\n").unwrap();
        std::fs::create_dir_all(clone.join("src")).unwrap();
        std::fs::write(clone.join("src/novo.rs"), "fn x() {}\n").unwrap();
        std::fs::write(clone.join("bin.dat"), [0u8, 1, 2]).unwrap();

        let d = ler(clone.join("src").to_str().unwrap()).unwrap().expect("é um repositório");
        assert_eq!(d.base, "origin/develop");
        assert_eq!(d.commits, 1);
        let nomes: Vec<&str> = d.arquivos.iter().map(|a| a.caminho.as_str()).collect();
        assert_eq!(nomes, vec!["a.txt", "bin.dat", "src/novo.rs"]);
        assert_eq!((d.arquivos[0].mais, d.arquivos[0].menos), (2, 1));
        assert!(d.arquivos[1].novo && d.arquivos[1].sem_texto);
        assert_eq!(d.arquivos[2].linhas, vec!["@@ -0,0 +1,1 @@".to_string(), "+fn x() {}".to_string()]);
        assert_eq!((d.mais(), d.menos()), (3, 1));

        // A configuração do git da pessoa não muda os nomes; um nome com acento sai sem escapes.
        rodar(&clone, &["config", "diff.noprefix", "true"]);
        rodar(&clone, &["config", "diff.mnemonicPrefix", "true"]);
        std::fs::write(clone.join("ação.txt"), "x\n").unwrap();
        rodar(&clone, &["add", "ação.txt"]);
        let d = ler(clone.to_str().unwrap()).unwrap().unwrap();
        let nomes: Vec<&str> = d.arquivos.iter().map(|a| a.caminho.as_str()).collect();
        assert_eq!(nomes, vec!["a.txt", "ação.txt", "bin.dat", "src/novo.rs"]);

        // Uma branch que segue um épico tem a base nele, e não na develop.
        rodar(&clone, &["stash", "-u"]);
        rodar(&clone, &["switch", "-c", "epico"]);
        std::fs::write(clone.join("e.txt"), "e\n").unwrap();
        rodar(&clone, &["add", "."]);
        rodar(&clone, &["commit", "-m", "epico"]);
        rodar(&clone, &["push", "-u", "origin", "epico"]);
        rodar(&clone, &["switch", "-c", "subtask", "--track", "origin/epico"]);
        std::fs::write(clone.join("s.txt"), "s\n").unwrap();
        let d = ler(clone.to_str().unwrap()).unwrap().unwrap();
        assert_eq!(d.base, "origin/epico");
        let nomes: Vec<&str> = d.arquivos.iter().map(|a| a.caminho.as_str()).collect();
        assert_eq!(nomes, vec!["s.txt"]);
        // Depois de um push -u, a branch segue a si mesma no remoto: a base volta a ser a develop.
        rodar(&clone, &["add", "."]);
        rodar(&clone, &["commit", "-m", "s"]);
        rodar(&clone, &["push", "-u", "origin", "subtask"]);
        let d = ler(clone.to_str().unwrap()).unwrap().unwrap();
        assert_eq!(d.base, "origin/develop");

        // Fora do git, nada.
        let solto = raiz.join("solto");
        std::fs::create_dir_all(&solto).unwrap();
        assert_eq!(ler(solto.to_str().unwrap()).unwrap(), None);
    }

    #[test]
    fn sem_remoto_e_o_que_nao_tem_commit() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().canonicalize().unwrap();
        rodar(&p, &["init", "-b", "develop"]);
        // Sem nenhum commit: o que está no índice e os arquivos novos, sem erro.
        std::fs::write(p.join("a.txt"), "x\n").unwrap();
        rodar(&p, &["add", "."]);
        std::fs::write(p.join("b.txt"), "b\n").unwrap();
        let vazio = ler(p.to_str().unwrap()).unwrap().unwrap();
        assert_eq!((vazio.base.as_str(), vazio.commit.as_str(), vazio.commits), ("nenhum commit", "vazio", 0));
        let nomes: Vec<&str> = vazio.arquivos.iter().map(|a| a.caminho.as_str()).collect();
        assert_eq!(nomes, vec!["a.txt", "b.txt"]);
        std::fs::remove_file(p.join("b.txt")).unwrap();
        std::fs::write(p.join("a.txt"), "x\n").unwrap();
        rodar(&p, &["add", "."]);
        rodar(&p, &["commit", "-m", "um"]);
        let limpo = ler(p.to_str().unwrap()).unwrap().unwrap();
        assert_eq!((limpo.base.as_str(), limpo.commits), ("HEAD", 0));
        assert!(limpo.arquivos.is_empty());
        std::fs::write(p.join("a.txt"), "y\n").unwrap();
        let d = ler(p.to_str().unwrap()).unwrap().unwrap();
        assert_eq!(d.arquivos.len(), 1);
        assert_eq!((d.arquivos[0].mais, d.arquivos[0].menos), (1, 1));
    }
}
