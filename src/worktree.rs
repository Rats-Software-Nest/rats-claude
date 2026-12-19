//! O worktree de cada sessão nova.
//!
//! Uma sessão nova aberta no clone original de um repositório não trabalha nele: na primeira
//! mensagem, o rtc cria um worktree ao lado do clone (``~/Projects/rtc`` →
//! ``~/Projects/rtc-<sufixo>``) e abre o Claude Code lá. O worktree nasce com o HEAD solto no
//! ramo pai do remoto, depois de um ``git fetch``: o ``origin/develop`` e, sem ele, o ramo
//! padrão do remoto (``origin/HEAD``). A branch fica por conta da sessão, que dá a ela o nome
//! que o trabalho pedir.
//!
//! O sufixo vem da primeira mensagem: o número da chave de um card (``LAUDIA-729`` →
//! ``laudia-server-729``) ou, sem chave, as primeiras palavras dela (``rtc-worktree-sessao``).
//! Com chave de card, um worktree desse card que já existe é reaproveitado: a sessão entra nele.
//! Só serve o worktree que está numa branch do card (com a chave dele no nome). Com o HEAD
//! solto, ou noutra branch, a pasta pode ser de outro trabalho: a sessão que terminou um card
//! reusa o worktree dela para o próximo, e a pasta guarda o nome do primeiro.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;

use crate::processo::rodar_git;

const PRAZO_LEITURA: Duration = Duration::from_secs(5);
const PRAZO_FETCH: Duration = Duration::from_secs(90);
const PRAZO_ADD: Duration = Duration::from_secs(180);
/// Um worktree de Rust leva um ``target/`` de gigabytes; parado no meio, ficaria meio apagado.
const PRAZO_REMOVER: Duration = Duration::from_secs(1800);

/// Os ramos que o worktree pode tomar como base, na ordem em que são tentados.
const BASES_REMOTAS: [&str; 2] = ["origin/develop", "origin/HEAD"];

/// Palavras que não dizem do que a sessão trata e ficam fora do nome da pasta.
const PARADAS: &[&str] = &[
    "que", "para", "com", "uma", "umas", "uns", "dos", "das", "nos", "nas", "por", "pelo", "pela", "pelos", "pelas",
    "como", "mais", "mas", "isso", "isto", "esse", "essa", "este", "esta", "aqui", "ali", "qual", "quais", "quando",
    "onde", "porque", "seu", "sua", "seus", "suas", "meu", "minha", "voce", "nao", "sim", "tem", "ter", "ser", "sao",
    "foi", "vai", "vou", "pode", "podes", "poderia", "quero", "queria", "preciso", "favor", "agora", "depois", "antes",
    "ele", "ela", "eles", "elas", "lhe", "num", "numa", "entre", "sobre", "sem", "tambem", "ainda", "the", "and",
    "for", "with", "this", "that", "from", "you", "please", "can", "could", "would", "should", "what", "which",
];

/// Siglas que vêm com número e não são chave de card (``UTF-8``, ``SHA-256``, ``CVE-2024``…).
/// Uma delas tomada por chave levaria a sessão para o worktree de outro card.
const SIGLAS: &[&str] = &[
    "UTF", "UCS", "SHA", "MD", "ISO", "RFC", "CVE", "CWE", "HTTP", "HTTPS", "TLS", "SSL", "IPV", "UTC", "GMT", "AES", "RSA",
    "PEP", "ECMA", "ES", "IEEE", "ANSI", "ASCII", "CP", "WIN", "ARM", "ARMV", "GPT", "PDF", "MP", "H", "X", "COVID", "SARS",
];

/// Quantas palavras e quantos caracteres o sufixo leva, no máximo.
const MAX_PALAVRAS: usize = 3;
const MAX_SUFIXO: usize = 32;

/// O clone original de um repositório e a subpasta dele onde a sessão abriu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clone {
    pub raiz: PathBuf,
    /// Vazia quando a sessão abriu na raiz do clone.
    pub sub: PathBuf,
}

/// De onde vem o fim do nome da pasta do worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sufixo {
    /// O número de uma chave de card (``LAUDIA-729`` → ``729``).
    Card(String),
    /// As primeiras palavras da mensagem, sem acento, ligadas por ``-``.
    Palavras(String),
}

impl Sufixo {
    pub fn texto(&self) -> &str {
        match self {
            Sufixo::Card(s) | Sufixo::Palavras(s) => s,
        }
    }
}

/// O worktree em que a sessão vai trabalhar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preparado {
    /// A pasta em que o Claude Code abre: o worktree, ou a mesma subpasta dentro dele.
    pub cwd: String,
    /// A raiz do worktree.
    pub pasta: String,
    /// O clone original.
    pub clone: String,
    /// O ramo de onde o worktree saiu (``origin/develop``); ``None`` num worktree que já existia.
    pub base: Option<String>,
    /// O commit curto em que o worktree está.
    pub commit: String,
    /// O worktree do card já existia e a sessão só entrou nele.
    pub existente: bool,
}

impl Preparado {
    /// O aviso que vai no chat.
    pub fn aviso(&self, pasta_curta: impl Fn(&str) -> String) -> String {
        match &self.base {
            Some(base) if !self.existente => format!(
                "esta sessão trabalha no worktree {}, criado do {base} ({}) com o HEAD solto; o clone fica como está",
                pasta_curta(&self.pasta),
                self.commit
            ),
            _ => format!("esta sessão entrou no worktree {}, que já existia ({})", pasta_curta(&self.pasta), self.commit),
        }
    }

    /// O que vai no prompt de sistema da sessão: onde ela está e de quem é o worktree.
    pub fn instrucao(&self) -> String {
        let origem = match &self.base {
            Some(base) if !self.existente => format!(
                "O RTC criou este worktree para esta sessão ao abrir, depois de um git fetch, com o HEAD solto em {base} \
                 ({}). Ele é desta sessão: crie nele a branch do trabalho (git switch -c <nome>) antes do primeiro commit.",
                self.commit
            ),
            _ => "O worktree já existia (é o do mesmo card, na branch dele); a sessão entrou nele.".to_string(),
        };
        format!(
            "Esta sessão já trabalha num worktree próprio, {}, e não no clone original {}. {origem}",
            self.pasta, self.clone
        )
    }
}

/// Uma olhada só no disco, sem rodar o git: ``cwd`` fica dentro de uma pasta com um ``.git``
/// que é diretório (o de um clone). Fora do git, ou num worktree ligado (onde o ``.git`` é um
/// arquivo), dá ``false``. Serve enquanto o git da pasta ainda não foi lido.
pub fn parece_clone(cwd: &str) -> bool {
    Path::new(cwd).ancestors().find_map(|p| {
        let git = p.join(".git");
        git.exists().then(|| git.is_dir())
    }) == Some(true)
}

/// O clone original de ``cwd``; ``None`` fora de um repositório, num worktree ligado ou num
/// repositório nu.
pub fn clone_de(cwd: &str) -> Option<Clone> {
    let s = rodar_git(
        &["-C", cwd, "rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"],
        PRAZO_LEITURA,
    )
    .ok()?;
    if !s.ok {
        return None;
    }
    let limpa = |l: &str| l.trim().trim_end_matches('/').to_string();
    let linhas: Vec<String> = s.stdout.lines().map(limpa).collect();
    let [topo, dir, comum] = linhas.as_slice() else { return None };
    // Num worktree ligado o ``--git-dir`` fica em ``.git/worktrees/<nome>`` e não é o comum.
    if topo.is_empty() || dir != comum {
        return None;
    }
    // Num submódulo o ``--git-dir`` também é o comum (``.git/modules/<nome>``), mas o worktree
    // cairia dentro da árvore do repositório de cima.
    let de_cima = rodar_git(&["-C", cwd, "rev-parse", "--show-superproject-working-tree"], PRAZO_LEITURA).ok()?;
    if !de_cima.ok || !de_cima.stdout.trim().is_empty() {
        return None;
    }
    let raiz = PathBuf::from(topo);
    let aqui = Path::new(cwd).canonicalize().unwrap_or_else(|_| PathBuf::from(cwd));
    let sub = aqui.strip_prefix(&raiz).map(Path::to_path_buf).unwrap_or_default();
    Some(Clone { raiz, sub })
}

fn sem_acento(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        outro => outro.to_ascii_lowercase(),
    }
}

/// A chave do card na primeira mensagem da sessão (``LAUDIA-729``), sem as siglas que vêm com
/// número.
pub fn chave(texto: &str) -> Option<(String, String)> {
    static CHAVE: OnceLock<Regex> = OnceLock::new();
    let re = CHAVE.get_or_init(|| Regex::new(r"\b([A-Z][A-Z0-9]+)-(\d+)\b").unwrap());
    re.captures_iter(texto).find(|c| !SIGLAS.contains(&&c[1])).map(|c| (c[1].to_string(), c[2].to_string()))
}

/// O sufixo da pasta pela primeira mensagem da sessão.
pub fn sufixo(texto: &str) -> Sufixo {
    if let Some((_, numero)) = chave(texto) {
        return Sufixo::Card(numero);
    }
    let limpo: String = texto.chars().map(sem_acento).collect();
    let mut nome = String::new();
    // Imagens coladas (``[Imagem #1]``) não são assunto.
    let sem_imagens = limpo.replace("[imagem #", " ");
    for palavra in sem_imagens
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| p.len() >= 3 && !p.chars().all(|c| c.is_ascii_digit()) && !PARADAS.contains(p))
        .take(MAX_PALAVRAS)
    {
        let proximo = if nome.is_empty() { palavra.to_string() } else { format!("{nome}-{palavra}") };
        if proximo.len() > MAX_SUFIXO {
            if nome.is_empty() {
                nome = palavra[..MAX_SUFIXO].to_string();
            }
            break;
        }
        nome = proximo;
    }
    Sufixo::Palavras(if nome.is_empty() { "sessao".into() } else { nome })
}

/// A pasta do worktree ao lado de ``raiz`` e se ela já existe e serve (``serve`` diz se uma
/// pasta é um worktree deste repositório na branch do card). Com card, o worktree que serve é
/// reaproveitado, em qualquer dos nomes (``-2``, ``-3``…), mesmo depois de um nome que ficou
/// livre; sem nenhum que sirva, e sem card, vale o primeiro nome livre.
pub fn destino(raiz: &Path, sufixo: &Sufixo, serve: impl Fn(&Path) -> bool) -> Option<(PathBuf, bool)> {
    let pai = raiz.parent()?;
    let nome = raiz.file_name()?.to_str()?;
    let primeira = std::iter::once(pai.join(format!("{nome}-{}", sufixo.texto())));
    let seguintes = (2..100).map(|n| pai.join(format!("{nome}-{}-{n}", sufixo.texto())));
    let nomes: Vec<PathBuf> = primeira.chain(seguintes).collect();
    if matches!(sufixo, Sufixo::Card(_))
        && let Some(p) = nomes.iter().find(|p| p.exists() && serve(p)) {
            return Some((p.clone(), true));
        }
    nomes.into_iter().find(|p| !p.exists()).map(|p| (p, false))
}

/// A branch ``branch`` é do card ``prefixo``-``numero``? Decide a primeira chave que aparece
/// nela, em qualquer caixa (``LAUDIA-729``, ``feat/laudia-729-agenda``): a branch
/// ``LAUDIA-742-segue-729`` é do 742, e a ``OUTRO-729``, de outro projeto. Sem chave nenhuma,
/// decide o primeiro número (``feat/729-agenda``). Na dúvida, a branch não é do card, e a
/// sessão ganha um worktree próprio.
pub fn branch_do_card(branch: &str, prefixo: &str, numero: &str) -> bool {
    static CHAVE: OnceLock<Regex> = OnceLock::new();
    let re = CHAVE.get_or_init(|| Regex::new(r"\b([A-Za-z][A-Za-z0-9]*)-(\d+)\b").unwrap());
    if numero.is_empty() {
        return false;
    }
    if let Some(c) = re.captures(branch) {
        return c[1].eq_ignore_ascii_case(prefixo) && &c[2] == numero;
    }
    branch.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty()) == Some(numero)
}

/// A branch em que o worktree ``pasta`` está; ``None`` com o HEAD solto.
fn branch_de(pasta: &Path) -> Option<String> {
    git_em(pasta, &["symbolic-ref", "--quiet", "--short", "HEAD"], PRAZO_LEITURA).ok().filter(|b| !b.is_empty())
}

/// ``pasta`` é a raiz de um worktree ligado ao repositório de ``raiz``?
fn eh_worktree_de(pasta: &Path, raiz: &Path) -> bool {
    let Some(p) = pasta.to_str() else { return false };
    let Ok(s) = rodar_git(&["-C", p, "rev-parse", "--path-format=absolute", "--show-toplevel", "--git-common-dir"], PRAZO_LEITURA) else {
        return false;
    };
    let linhas: Vec<&str> = s.stdout.lines().map(|l| l.trim().trim_end_matches('/')).collect();
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    s.ok && linhas.len() == 2
        && canon(Path::new(linhas[0])) == canon(pasta)
        && canon(Path::new(linhas[1])) == canon(&raiz.join(".git"))
}

fn git_em(pasta: &Path, args: &[&str], prazo: Duration) -> Result<String, String> {
    let p = pasta.to_string_lossy();
    let mut todos = vec!["-C", p.as_ref()];
    todos.extend_from_slice(args);
    let s = rodar_git(&todos, prazo)?;
    if s.ok {
        Ok(s.stdout.trim().to_string())
    } else {
        let erro = s.stderr.trim();
        Err(if erro.is_empty() { format!("git {} falhou", args.first().unwrap_or(&"")) } else { erro.to_string() })
    }
}

/// O ramo e o commit de onde o worktree sai. Com o remoto ``origin``, depois de um fetch; sem
/// remoto, o HEAD do clone.
fn base(raiz: &Path) -> Result<(String, String), String> {
    let remotos = git_em(raiz, &["remote"], PRAZO_LEITURA)?;
    let candidatos: Vec<&str> = if remotos.lines().any(|r| r.trim() == "origin") {
        git_em(raiz, &["fetch", "origin"], PRAZO_FETCH).map_err(|e| format!("o git fetch falhou: {e}"))?;
        BASES_REMOTAS.to_vec()
    } else {
        vec!["HEAD"]
    };
    for c in candidatos {
        let Ok(sha) = git_em(raiz, &["rev-parse", "--verify", "--quiet", &format!("{c}^{{commit}}")], PRAZO_LEITURA) else {
            continue;
        };
        // ``origin/HEAD`` aparece pelo nome do ramo para onde aponta (``origin/main``).
        let nome = git_em(raiz, &["rev-parse", "--abbrev-ref", c], PRAZO_LEITURA).ok().filter(|n| !n.is_empty() && n != "HEAD");
        return Ok((nome.unwrap_or_else(|| c.to_string()), sha));
    }
    Err("o remoto não tem origin/develop nem um ramo padrão (origin/HEAD)".into())
}

fn curto(pasta: &Path, rev: &str) -> String {
    git_em(pasta, &["rev-parse", "--short", rev], PRAZO_LEITURA).unwrap_or_else(|_| rev.chars().take(7).collect())
}

/// Leva a sessão de ``cwd`` para um worktree próprio, criando-o se preciso.
///
/// ``Ok(None)`` quando ``cwd`` não é o clone original de um repositório (fora do git, ou já num
/// worktree): a sessão fica onde está. Roda o git e pode demorar (o fetch vai à rede); chame
/// fora da thread da tela.
pub fn preparar(cwd: &str, primeira_mensagem: &str) -> Result<Option<Preparado>, String> {
    let Some(clone) = clone_de(cwd) else { return Ok(None) };
    let suf = sufixo(primeira_mensagem);
    let card = chave(primeira_mensagem);
    // O ``.git`` de um worktree ligado é um arquivo: a olhada no disco poupa o git nas pastas
    // que não são worktree.
    let serve = |p: &Path| {
        card.as_ref().is_some_and(|(prefixo, numero)| {
            p.join(".git").is_file()
                && eh_worktree_de(p, &clone.raiz)
                && branch_de(p).is_some_and(|b| branch_do_card(&b, prefixo, numero))
        })
    };
    let escolher = || {
        destino(&clone.raiz, &suf, serve)
            .ok_or_else(|| format!("não achei um nome livre para o worktree ao lado de {}", clone.raiz.display()))
    };
    let (mut pasta, mut existente) = escolher()?;
    let mut base_usada = None;
    if !existente {
        let (nome, sha) = base(&clone.raiz)?;
        let mut tentativas = 0;
        loop {
            let alvo = pasta.to_string_lossy().into_owned();
            match git_em(&clone.raiz, &["worktree", "add", "--detach", &alvo, &sha], PRAZO_ADD) {
                Ok(_) => {
                    base_usada = Some(nome);
                    break;
                }
                // Outra sessão criou a mesma pasta entre a escolha do nome e o add: o nome é
                // escolhido de novo. O worktree que ela criou tem o HEAD solto e não serve, e a
                // sessão vai para o próximo nome livre.
                Err(_) if pasta.exists() && tentativas < 3 => {
                    tentativas += 1;
                    (pasta, existente) = escolher()?;
                    if existente {
                        break;
                    }
                }
                Err(e) => return Err(format!("o git worktree add falhou: {e}")),
            }
        }
    }
    let base = base_usada;
    let dentro = pasta.join(&clone.sub);
    let cwd = if !clone.sub.as_os_str().is_empty() && dentro.is_dir() { dentro } else { pasta.clone() };
    Ok(Some(Preparado {
        cwd: cwd.to_string_lossy().into_owned(),
        pasta: pasta.to_string_lossy().into_owned(),
        clone: clone.raiz.to_string_lossy().into_owned(),
        base,
        commit: curto(&pasta, "HEAD"),
        existente,
    }))
}

/// O que ``remover`` fez.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removido {
    /// A pasta do worktree, que não existe mais.
    pub pasta: String,
    pub branch: String,
    /// O clone original de onde o worktree saiu.
    pub clone: String,
    /// A recusa do ``git branch -d`` (a branch não está mergeada onde o git olha). A pasta já
    /// saiu; a branch local fica para a pessoa decidir.
    pub erro_branch: Option<String>,
}

/// Remove o worktree onde ``cwd`` está e depois a branch local ``branch``, rodando o git a
/// partir do clone original, como manda a regra de remoção depois do merge.
///
/// Nada é forçado: o ``git worktree remove`` recusa com arquivo sem commit, e o
/// ``git branch -d`` com a branch não mergeada. O clone original nunca é removido, e o worktree
/// precisa estar em ``branch``, a branch do PR que a pessoa viu mergeado.
pub fn remover(cwd: &str, branch: &str) -> Result<Removido, String> {
    let linhas = git_em(Path::new(cwd), &["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"], PRAZO_LEITURA)?;
    let linhas: Vec<&str> = linhas.lines().map(|l| l.trim().trim_end_matches('/')).collect();
    let [topo, dir, comum] = linhas.as_slice() else { return Err("o git não disse onde fica o worktree".into()) };
    if dir == comum {
        return Err("a sessão está no clone original, e não num worktree".into());
    }
    // O ``--git-common-dir`` de um worktree é o ``.git`` do clone; o clone é a pasta dele.
    let comum = Path::new(comum);
    let raiz = match comum.parent() {
        Some(r) if comum.file_name().is_some_and(|n| n == ".git") && comum.is_dir() => r,
        _ => return Err(format!("não achei o clone original do worktree ({})", comum.display())),
    };
    let atual = git_em(Path::new(topo), &["symbolic-ref", "--quiet", "--short", "HEAD"], PRAZO_LEITURA).unwrap_or_default();
    if atual != branch {
        let agora = if atual.is_empty() { "com o HEAD solto".to_string() } else { format!("na branch {atual}") };
        return Err(format!("o worktree está {agora}, e não em {branch}"));
    }
    git_em(raiz, &["worktree", "remove", topo], PRAZO_REMOVER).map_err(|e| format!("o git worktree remove recusou: {e}"))?;
    let erro_branch = git_em(raiz, &["branch", "-d", branch], PRAZO_LEITURA).err();
    Ok(Removido { pasta: topo.to_string(), branch: branch.to_string(), clone: raiz.to_string_lossy().into_owned(), erro_branch })
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::process::Command;

    fn git(pasta: &Path, args: &[&str]) {
        let s = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=develop", "-C"])
            .arg(pasta)
            .args(args)
            .output()
            .unwrap();
        assert!(s.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&s.stderr));
    }

    /// Um remoto nu com a ``develop`` e um clone dele em ``<tmp>/projetos/app``.
    fn repositorio() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let raiz = dir.path().canonicalize().unwrap();
        let remoto = raiz.join("remoto.git");
        std::fs::create_dir_all(&remoto).unwrap();
        git(&remoto, &["init", "--bare", "-b", "develop"]);
        let semente = raiz.join("semente");
        std::fs::create_dir_all(semente.join("src")).unwrap();
        git(&semente, &["init", "-b", "develop"]);
        std::fs::write(semente.join("src/a.txt"), "a").unwrap();
        git(&semente, &["add", "."]);
        git(&semente, &["commit", "-m", "um"]);
        git(&semente, &["remote", "add", "origin", remoto.to_str().unwrap()]);
        git(&semente, &["push", "origin", "develop"]);
        let projetos = raiz.join("projetos");
        std::fs::create_dir_all(&projetos).unwrap();
        git(&projetos, &["clone", remoto.to_str().unwrap(), "app"]);
        // Um commit novo no remoto, que o clone só vê depois do fetch.
        std::fs::write(semente.join("src/b.txt"), "b").unwrap();
        git(&semente, &["add", "."]);
        git(&semente, &["commit", "-m", "dois"]);
        git(&semente, &["push", "origin", "develop"]);
        (dir, projetos.join("app"))
    }

    #[test]
    fn sufixo_pela_chave_ou_pelas_palavras() {
        assert_eq!(sufixo("/card LAUDIA-729"), Sufixo::Card("729".into()));
        assert_eq!(sufixo("olha o LAUDIA-12 e o LAUDIA-13"), Sufixo::Card("12".into()));
        // Sigla com número não é card, nem passa na frente da chave de verdade.
        assert_eq!(sufixo("corrige a leitura em UTF-8"), Sufixo::Palavras("corrige-leitura-utf".into()));
        assert_eq!(sufixo("o SHA-256 do LAUDIA-90"), Sufixo::Card("90".into()));
        assert_eq!(sufixo("Worktree por sessão no rtc"), Sufixo::Palavras("worktree-sessao-rtc".into()));
        assert_eq!(sufixo("quais features faltam para implementar?"), Sufixo::Palavras("features-faltam-implementar".into()));
        assert_eq!(sufixo("Corrige a ação do botão"), Sufixo::Palavras("corrige-acao-botao".into()));
        assert_eq!(sufixo("[Imagem #1] o que é isso?"), Sufixo::Palavras("sessao".into()));
        assert_eq!(sufixo("ok"), Sufixo::Palavras("sessao".into()));
        assert_eq!(sufixo("2026 versão 3"), Sufixo::Palavras("versao".into()));
        let longo = sufixo("abcdefghijabcdefghijabcdefghijabcdefghij curta");
        assert_eq!(longo.texto().len(), MAX_SUFIXO);
        assert_eq!(sufixo("palavraenorme1234567890 outrapalavragrande ultima").texto(), "palavraenorme1234567890");
    }

    #[test]
    fn destino_ao_lado_do_clone() {
        let dir = tempfile::tempdir().unwrap();
        let raiz = dir.path().join("app");
        std::fs::create_dir_all(&raiz).unwrap();
        let card = Sufixo::Card("7".into());
        let palavras = Sufixo::Palavras("tela".into());
        assert_eq!(destino(&raiz, &card, |_| false), Some((dir.path().join("app-7"), false)));
        std::fs::create_dir_all(dir.path().join("app-7")).unwrap();
        std::fs::create_dir_all(dir.path().join("app-tela")).unwrap();
        // O worktree do card é reaproveitado; uma pasta qualquer de mesmo nome não.
        assert_eq!(destino(&raiz, &card, |_| true), Some((dir.path().join("app-7"), true)));
        assert_eq!(destino(&raiz, &card, |_| false), Some((dir.path().join("app-7-2"), false)));
        assert_eq!(destino(&raiz, &palavras, |_| true), Some((dir.path().join("app-tela-2"), false)));
        // O app-7 está noutro trabalho; o app-7-2, na branch do card, serve.
        std::fs::create_dir_all(dir.path().join("app-7-2")).unwrap();
        let segunda = dir.path().join("app-7-2");
        assert_eq!(destino(&raiz, &card, |p| p == segunda), Some((segunda.clone(), true)));
        assert_eq!(destino(&raiz, &card, |_| false), Some((dir.path().join("app-7-3"), false)));
        // Removido o app-7, o worktree do card no app-7-2 ainda ganha do nome que ficou livre.
        std::fs::remove_dir(dir.path().join("app-7")).unwrap();
        assert_eq!(destino(&raiz, &card, |p| p == segunda), Some((segunda.clone(), true)));
        assert_eq!(destino(&raiz, &card, |_| false), Some((dir.path().join("app-7"), false)));
    }

    #[test]
    fn branch_do_card_pela_primeira_chave() {
        let do_729 = |b: &str| branch_do_card(b, "LAUDIA", "729");
        assert!(do_729("LAUDIA-729"));
        assert!(do_729("feat/LAUDIA-729-agenda"));
        assert!(do_729("laudia-729"));
        assert!(do_729("feat/729-agenda"));
        assert!(!do_729("LAUDIA-7290"));
        assert!(!do_729("LAUDIA-1729"));
        assert!(!do_729("LAUDIA-730"));
        assert!(!do_729("feat/agenda"));
        // A primeira chave decide: o 742 que cita o 729, e o 729 de outro projeto.
        assert!(!do_729("LAUDIA-742-segue-729"));
        assert!(!do_729("OUTRO-729"));
        assert!(!do_729("feat/730-depois-do-729"));
        assert!(!branch_do_card("LAUDIA-2", "LAUDIA", ""));
        assert_eq!(chave("/card LAUDIA-729 e o UTF-8"), Some(("LAUDIA".into(), "729".into())));
        assert_eq!(chave("o UTF-8 e o SHA-256"), None);
    }

    #[test]
    fn cria_o_worktree_do_remoto_e_reaproveita_o_do_card() {
        let (_dir, clone) = repositorio();
        let cwd = clone.join("src");
        let p = preparar(cwd.to_str().unwrap(), "/card LAUDIA-41").unwrap().expect("devia criar o worktree");
        let pasta = clone.parent().unwrap().join("app-41");
        assert_eq!(p.pasta, pasta.to_string_lossy());
        assert_eq!(p.cwd, pasta.join("src").to_string_lossy());
        assert_eq!(p.base.as_deref(), Some("origin/develop"));
        assert!(!p.existente);
        // Saiu do remoto depois do fetch: tem o commit que o clone ainda não tinha.
        assert!(pasta.join("src/b.txt").exists());
        assert!(!clone.join("src/b.txt").exists());
        let cabeca = Command::new("git").arg("-C").arg(&pasta).args(["symbolic-ref", "-q", "HEAD"]).output().unwrap();
        assert!(!cabeca.status.success(), "o HEAD devia estar solto");
        assert!(p.instrucao().contains(&p.pasta) && p.aviso(|s| s.to_string()).contains("origin/develop"));

        assert!(parece_clone(cwd.to_str().unwrap()) && !parece_clone(&p.cwd));
        // No worktree, nada a fazer.
        assert_eq!(preparar(&p.cwd, "outra coisa").unwrap(), None);
        // Com o HEAD solto, o worktree do card não serve: pode ser o de outra sessão que ainda
        // não criou a branch, ou o de um card que acabou e vai para o próximo.
        let solto = preparar(clone.to_str().unwrap(), "segue o LAUDIA-41").unwrap().unwrap();
        assert!(!solto.existente);
        assert!(solto.pasta.ends_with("/app-41-2"));
        // Na branch do card, o mesmo card entra no que já existe.
        git(&pasta, &["switch", "-q", "-c", "LAUDIA-41-tela"]);
        let de_novo = preparar(clone.to_str().unwrap(), "segue o LAUDIA-41").unwrap().unwrap();
        assert!(de_novo.existente && de_novo.base.is_none());
        assert_eq!(de_novo.pasta, p.pasta);
        // Noutra branch (o worktree reusado para o card 42), não; o app-41-2 segue solto.
        git(&pasta, &["switch", "-q", "-c", "LAUDIA-42-lista"]);
        let outro = preparar(clone.to_str().unwrap(), "segue o LAUDIA-41").unwrap().unwrap();
        assert!(!outro.existente);
        assert!(outro.pasta.ends_with("/app-41-3"));

        let palavras = preparar(clone.to_str().unwrap(), "arruma a tela").unwrap().unwrap();
        assert!(palavras.pasta.ends_with("/app-arruma-tela"));
    }

    #[test]
    fn sem_remoto_usa_o_head_e_fora_do_git_nada() {
        let dir = tempfile::tempdir().unwrap();
        let raiz = dir.path().canonicalize().unwrap();
        let solto = raiz.join("solto");
        std::fs::create_dir_all(&solto).unwrap();
        assert_eq!(preparar(solto.to_str().unwrap(), "oi").unwrap(), None);
        assert!(!parece_clone(solto.to_str().unwrap()));
        git(&solto, &["init", "-b", "develop"]);
        git(&solto, &["commit", "--allow-empty", "-m", "um"]);
        let p = preparar(solto.to_str().unwrap(), "testa local").unwrap().unwrap();
        assert_eq!(p.base.as_deref(), Some("develop"));
        assert!(Path::new(&p.pasta).ends_with("solto-testa-local"));
    }

    #[test]
    fn fetch_que_falha_nao_cria_nada() {
        let (_dir, clone) = repositorio();
        git(&clone, &["remote", "set-url", "origin", "/nao/existe.git"]);
        let erro = preparar(clone.to_str().unwrap(), "qualquer coisa").unwrap_err();
        assert!(erro.contains("fetch"), "{erro}");
        assert!(!clone.parent().unwrap().join("app-qualquer-coisa").exists());
    }

    #[test]
    fn remove_o_worktree_mergeado_sem_forcar() {
        let (_dir, clone) = repositorio();
        let pasta = clone.parent().unwrap().join("app-tela");
        let alvo = pasta.to_str().unwrap();
        git(&clone, &["worktree", "add", "-b", "tela", alvo, "HEAD"]);
        let sub = pasta.join("src");
        // Fora da branch do PR, nada sai; no clone, nunca.
        assert!(remover(sub.to_str().unwrap(), "outra").unwrap_err().contains("na branch tela"));
        assert!(remover(clone.to_str().unwrap(), "develop").unwrap_err().contains("clone original"));
        // Com arquivo sem commit, o git recusa e a pasta fica.
        std::fs::write(pasta.join("novo.txt"), "x").unwrap();
        assert!(remover(sub.to_str().unwrap(), "tela").unwrap_err().contains("worktree remove"));
        assert!(pasta.exists());
        std::fs::remove_file(pasta.join("novo.txt")).unwrap();
        // A branch está na develop do clone (nasceu do HEAD dele): sai junto.
        let r = remover(sub.to_str().unwrap(), "tela").unwrap();
        assert_eq!((r.pasta.as_str(), r.erro_branch.as_deref()), (alvo, None));
        assert!(!pasta.exists());
        let branches = Command::new("git").arg("-C").arg(&clone).args(["branch", "--list", "tela"]).output().unwrap();
        assert!(branches.stdout.is_empty());
    }

    #[test]
    fn branch_nao_mergeada_fica() {
        let (_dir, clone) = repositorio();
        let pasta = clone.parent().unwrap().join("app-solta");
        git(&clone, &["worktree", "add", "-b", "solta", pasta.to_str().unwrap(), "HEAD"]);
        git(&pasta, &["commit", "--allow-empty", "-m", "só aqui"]);
        let r = remover(pasta.to_str().unwrap(), "solta").unwrap();
        assert!(!pasta.exists());
        assert!(r.erro_branch.as_deref().is_some_and(|e| e.contains("solta")), "{r:?}");
    }
}
