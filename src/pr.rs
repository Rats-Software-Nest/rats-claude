//! O pull request da branch de uma sessão, lido pelo ``gh``.
//!
//! A caixa AMBIENTE da lateral mostra o PR da branch em que a sessão está: o número, o estado,
//! o resumo do CI e se há conflito. É o que falta ver sem sair do rtc depois do painel
//! de diff: o PR foi aberto, o CI passou, foi mergeado. Com o PR mergeado e a sessão num
//! worktree, o app oferece remover o worktree e a branch local (``worktree::remover``).
//!
//! O ``gh`` roda na pasta da sessão, sem terminal e com prazo, como o git do painel de diff: ele
//! vai à rede e não pode travar a tela nem pedir nada a ninguém.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::processo::rodar_sem_terminal;

const PRAZO: Duration = Duration::from_secs(20);

/// Os campos que o ``gh pr view --json`` devolve.
const CAMPOS: &str = "number,title,url,state,isDraft,mergeable,headRefName,statusCheckRollup";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EstadoPr {
    Aberto,
    Rascunho,
    Mergeado,
    Fechado,
}

impl EstadoPr {
    pub fn texto(self) -> &'static str {
        match self {
            EstadoPr::Aberto => "aberto",
            EstadoPr::Rascunho => "rascunho",
            EstadoPr::Mergeado => "mergeado",
            EstadoPr::Fechado => "fechado",
        }
    }
}

/// Quantos checks do CI passaram, falharam ou ainda rodam. Os que não dizem nada (pulados,
/// neutros) ficam de fora.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ci {
    pub passou: usize,
    pub falhou: usize,
    pub rodando: usize,
}

impl Ci {
    pub fn vazio(&self) -> bool {
        self.passou + self.falhou + self.rodando == 0
    }

    /// ``"1 falhou · 2 rodando · 5 ok"``: o que pede atenção vem primeiro.
    pub fn texto(&self) -> String {
        let mut partes = vec![];
        if self.falhou > 0 {
            partes.push(format!("{} falhou", self.falhou));
        }
        if self.rodando > 0 {
            partes.push(format!("{} rodando", self.rodando));
        }
        if self.passou > 0 {
            partes.push(format!("{} ok", self.passou));
        }
        partes.join(" · ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoPr {
    pub numero: u64,
    pub titulo: String,
    pub url: String,
    pub estado: EstadoPr,
    /// A branch de onde o PR sai.
    pub branch: String,
    pub ci: Ci,
    /// O GitHub diz que o PR não entra sem resolver conflito.
    pub conflito: bool,
}

/// ``"gh"`` quando ele está no ``PATH``.
pub fn gh_instalado() -> Option<String> {
    crate::processo::existe("gh").then(|| "gh".to_string())
}

/// O PR de ``branch``, perguntado ao ``gh`` (``programa``) na pasta ``cwd``. ``Ok(None)``
/// quando a branch não tem PR.
///
/// Vai à rede: chame fora da thread da tela.
pub fn ler(programa: &str, cwd: &str, branch: &str) -> Result<Option<InfoPr>, String> {
    let ambiente = [("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1"), ("NO_COLOR", "1"), ("GIT_TERMINAL_PROMPT", "0")];
    let s = rodar_sem_terminal(programa, &["pr", "view", branch, "--json", CAMPOS], Some(Path::new(cwd)), &ambiente, PRAZO)?;
    if !s.ok {
        if s.stderr.contains("no pull requests found") {
            return Ok(None);
        }
        let erro = s.stderr.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("o gh falhou");
        return Err(erro.to_string());
    }
    // O ``gh pr view`` toma um número ou uma URL por PR, e não por branch: uma branch ``729``
    // traria o PR #729. Um PR de outra branch é como nenhum.
    interpretar(&s.stdout).map(|pr| Some(pr).filter(|pr| pr.branch == branch))
}

/// O JSON do ``gh pr view --json``.
pub fn interpretar(saida: &str) -> Result<InfoPr, String> {
    let v: Value = serde_json::from_str(saida.trim()).map_err(|e| format!("o gh devolveu algo que não entendi: {e}"))?;
    let texto = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let numero = v.get("number").and_then(Value::as_u64).ok_or("o gh não disse o número do PR")?;
    let estado = match texto("state").as_str() {
        "MERGED" => EstadoPr::Mergeado,
        "CLOSED" => EstadoPr::Fechado,
        _ if v.get("isDraft").and_then(Value::as_bool) == Some(true) => EstadoPr::Rascunho,
        _ => EstadoPr::Aberto,
    };
    let mut ci = Ci::default();
    for check in v.get("statusCheckRollup").and_then(Value::as_array).into_iter().flatten() {
        let campo = |k: &str| check.get(k).and_then(Value::as_str).unwrap_or_default();
        // Os checks do Actions vêm como ``CheckRun`` (status e conclusão); os de fora, como o
        // Vercel, como ``StatusContext`` (só o estado).
        let resultado = if campo("__typename") == "StatusContext" {
            campo("state")
        } else if campo("status") != "COMPLETED" {
            "PENDING"
        } else {
            campo("conclusion")
        };
        match resultado {
            "SUCCESS" => ci.passou += 1,
            "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => ci.falhou += 1,
            "PENDING" | "EXPECTED" | "QUEUED" | "IN_PROGRESS" | "WAITING" | "REQUESTED" => ci.rodando += 1,
            _ => {}
        }
    }
    Ok(InfoPr {
        numero,
        titulo: texto("title"),
        url: texto("url"),
        estado,
        branch: texto("headRefName"),
        ci,
        conflito: texto("mergeable") == "CONFLICTING",
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn le_o_estado_o_ci_e_o_conflito() {
        let pr = interpretar(
            r#"{"headRefName":"painel-diff","isDraft":false,"mergeable":"CONFLICTING","number":21,"state":"OPEN",
            "statusCheckRollup":[
              {"__typename":"StatusContext","context":"Vercel","state":"FAILURE"},
              {"__typename":"CheckRun","conclusion":"SUCCESS","name":"lint","status":"COMPLETED"},
              {"__typename":"CheckRun","conclusion":"SKIPPED","name":"deploy","status":"COMPLETED"},
              {"__typename":"CheckRun","conclusion":"","name":"build","status":"IN_PROGRESS"},
              {"__typename":"CheckRun","conclusion":"","name":"test","status":"QUEUED"}],
            "title":"Mostra o diff","url":"https://github.com/o/r/pull/21"}"#,
        )
        .unwrap();
        assert_eq!(pr.numero, 21);
        assert_eq!(pr.estado, EstadoPr::Aberto);
        assert_eq!(pr.branch, "painel-diff");
        assert_eq!(pr.ci, Ci { passou: 1, falhou: 1, rodando: 2 });
        assert_eq!(pr.ci.texto(), "1 falhou · 2 rodando · 1 ok");
        assert!(pr.conflito);
    }

    #[test]
    fn rascunho_mergeado_e_sem_ci() {
        let rascunho = interpretar(r#"{"number":3,"state":"OPEN","isDraft":true,"statusCheckRollup":[],"mergeable":"MERGEABLE"}"#).unwrap();
        assert_eq!(rascunho.estado, EstadoPr::Rascunho);
        assert!(rascunho.ci.vazio() && !rascunho.conflito);
        // Um PR mergeado que foi rascunho um dia é mergeado.
        let mergeado = interpretar(r#"{"number":3,"state":"MERGED","isDraft":true,"mergeable":"UNKNOWN"}"#).unwrap();
        assert_eq!(mergeado.estado, EstadoPr::Mergeado);
        assert_eq!(interpretar(r#"{"number":4,"state":"CLOSED"}"#).unwrap().estado, EstadoPr::Fechado);
        assert!(interpretar("não é json").is_err());
        assert!(interpretar("{}").is_err());
    }

    #[test]
    fn branch_sem_pr_e_gh_que_falha() {
        let dir = tempfile::tempdir().unwrap();
        let gh = dir.path().join("gh");
        std::fs::write(
            &gh,
            "#!/bin/sh\ncase \"$3\" in\n  sem-pr) echo 'no pull requests found for branch \"sem-pr\"' >&2; exit 1 ;;\n  \
             com-pr) echo '{\"number\":9,\"state\":\"OPEN\",\"headRefName\":\"com-pr\"}' ;;\n  \
             729) echo '{\"number\":729,\"state\":\"MERGED\",\"headRefName\":\"outra-coisa\"}' ;;\n  \
             *) echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4 ;;\nesac\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (gh, cwd) = (gh.to_str().unwrap(), dir.path().to_str().unwrap());
        assert_eq!(ler(gh, cwd, "sem-pr").unwrap(), None);
        assert_eq!(ler(gh, cwd, "com-pr").unwrap().unwrap().numero, 9);
        // A branch ``729`` não é o PR #729.
        assert_eq!(ler(gh, cwd, "729").unwrap(), None);
        assert!(ler(gh, cwd, "outra").unwrap_err().contains("gh auth login"));
        assert!(ler("/nao/existe/gh", cwd, "x").is_err());
    }
}
