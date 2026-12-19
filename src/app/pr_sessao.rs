//! O PR da sessão aberta, na caixa AMBIENTE, e a remoção do worktree depois do merge (``^g``).
//!
//! O ``gh`` só é perguntado sobre a sessão aberta e roda fora da thread da tela. Ele roda
//! quando a branch dela aparece ou muda, depois de cada turno (o turno pode ter aberto o PR) e
//! de tempo em tempo. Enquanto o CI roda, relê mais depressa. Um PR mergeado ou fechado quase
//! não muda e é relido devagar, como a falta do ``gh auth``.
//!
//! A remoção pede o ``^g`` duas vezes, porque apaga uma pasta. Ela só vale para o worktree de um
//! PR mergeado, com a sessão parada e sem outro Claude Code na pasta. O resto segue a regra de
//! remoção depois do merge (``worktree::remover``). Depois dela, a sessão fecha: a pasta não
//! existe mais.

use std::path::Path;
use std::time::{Duration, Instant};

use rats_claude::pr::{self, EstadoPr, InfoPr};
use rats_claude::worktree::{self, Removido};

use super::{pasta_curta, App, Msg, Sev};

/// Quanto tempo o primeiro ``^g`` espera o segundo.
const CONFIRMAR_EM: Duration = Duration::from_secs(8);

/// O que o ``gh`` disse do PR da branch de uma pasta.
pub struct PrDaPasta {
    pub branch: String,
    /// ``None`` depois de um turno: a próxima olhada relê na hora.
    pub lido: Option<Instant>,
    pub res: Result<Option<InfoPr>, String>,
}

impl PrDaPasta {
    /// Quanto tempo o que se leu vale.
    fn validade(&self) -> Duration {
        match &self.res {
            Ok(Some(p)) if matches!(p.estado, EstadoPr::Mergeado | EstadoPr::Fechado) => Duration::from_secs(300),
            Ok(Some(p)) if p.ci.rodando > 0 => Duration::from_secs(20),
            // Um erro pode ser a rede que caiu ou o ``gh auth login`` que acabou de sair.
            _ => Duration::from_secs(60),
        }
    }
}

impl App {
    /// A pasta e a branch da sessão aberta; ``None`` fora do git, com o HEAD solto ou com o git
    /// ainda por ler.
    pub fn branch_ativa(&self) -> Option<(String, String)> {
        let pasta = self.pasta_da(self.ativa()?);
        let branch = self.git.get(&pasta)?.as_ref()?.branch.clone()?;
        Some((pasta, branch))
    }

    /// O PR lido para a sessão aberta, se ele é da branch em que ela está agora.
    pub fn pr_ativo(&self) -> Option<&PrDaPasta> {
        let (pasta, branch) = self.branch_ativa()?;
        self.prs.get(&pasta).filter(|p| p.branch == branch)
    }

    /// Pergunta ao ``gh`` pelo PR da sessão aberta quando o que se sabe dele venceu. Roda a cada
    /// tique, e por isso só olha o relógio na maioria das vezes.
    pub fn agendar_pr(&mut self) {
        let Some(gh) = self.cfg.gh.clone() else { return };
        let Some((pasta, branch)) = self.branch_ativa() else { return };
        if self.pr_em_voo.contains(&pasta) {
            return;
        }
        if self.prs.get(&pasta).is_some_and(|p| p.branch == branch && p.lido.is_some_and(|l| l.elapsed() < p.validade())) {
            return;
        }
        self.pr_em_voo.insert(pasta.clone());
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let res = pr::ler(&gh, &pasta, &branch);
            let _ = tx.send(Msg::Pr { pasta, branch, res });
        });
    }

    pub(super) fn pr_lido(&mut self, pasta: String, branch: String, res: Result<Option<InfoPr>, String>) {
        self.pr_em_voo.remove(&pasta);
        // Um turno que terminou enquanto o ``gh`` rodava pode ter mudado o PR depois da leitura.
        let lido = if self.pr_velho_em_voo.remove(&pasta) { None } else { Some(Instant::now()) };
        self.prs.insert(pasta, PrDaPasta { branch, lido, res });
        self.sujo = true;
    }

    /// Um turno terminou em ``pasta``: o PR dela é relido na próxima olhada.
    pub(super) fn pr_velho(&mut self, pasta: &str) {
        if let Some(p) = self.prs.get_mut(pasta) {
            p.lido = None;
        }
        if self.pr_em_voo.contains(pasta) {
            self.pr_velho_em_voo.insert(pasta.to_string());
        }
    }

    /// O ``^g`` está esperando a confirmação para a sessão aberta?
    pub fn remocao_armada(&self) -> bool {
        self.remocao_pedida.as_ref().is_some_and(|(c, t)| *c == self.ativa && t.elapsed() < CONFIRMAR_EM)
    }

    /// Por que o worktree da sessão aberta não pode sair agora; ``None`` quando pode.
    fn impedimento_remocao(&self, pasta: &str) -> Option<String> {
        let s = self.ativa()?;
        if self.removendo.contains(&s.chave) {
            return Some("O worktree desta sessão já está sendo removido.".into());
        }
        if !self.git.get(pasta).and_then(Option::as_ref).is_some_and(|g| g.worktree) {
            return Some("Esta sessão está no clone original; só o worktree de uma sessão sai.".into());
        }
        if self.cfg.gh.is_none() {
            return Some("Sem o gh instalado, o rtc não sabe se o PR foi mergeado.".into());
        }
        match self.pr_ativo().map(|p| &p.res) {
            Some(Ok(Some(p))) if p.estado == EstadoPr::Mergeado => {}
            Some(Ok(Some(p))) => return Some(format!("O PR #{} está {}; o worktree só sai depois do merge.", p.numero, p.estado.texto())),
            Some(Ok(None)) => return Some("Esta branch não tem PR; o worktree só sai depois do merge.".into()),
            Some(Err(e)) => return Some(format!("Não consegui ler o PR: {e}")),
            None => return Some("Ainda lendo o PR desta branch; tente de novo num instante.".into()),
        }
        if s.so_leitura {
            return Some("Esta sessão está aberta em outro terminal; feche-a lá antes.".into());
        }
        if s.inicio_turno.is_some() || !s.fundo.is_empty() {
            return Some("A sessão ainda está trabalhando; espere o turno e as tarefas em segundo plano terminarem.".into());
        }
        // Outro Claude Code na mesma pasta ficaria sem chão. A sessão que soltou o processo por
        // ficar parada (``hibernar_paradas``) conta como se ainda o tivesse: a próxima mensagem
        // dela retoma ali.
        let mesma = |outra: &str| !outra.is_empty() && (Path::new(outra).starts_with(pasta) || Path::new(pasta).starts_with(outra));
        let outra_aqui = self.sessoes.iter().any(|o| o.chave != s.chave && (o.tem_processo() || o.so_leitura || o.soltou) && mesma(&o.cwd))
            || self.registro.values().any(|r| s.session_id.as_deref() != Some(r.session_id.as_str()) && mesma(&r.cwd));
        if outra_aqui {
            return Some("Outra sessão do Claude Code está nesta pasta; feche-a antes.".into());
        }
        None
    }

    /// ``^g``: remove o worktree da sessão aberta e a branch local, depois do merge do PR. O
    /// primeiro ``^g`` diz o que vai sair; o segundo, em até 8 s, remove.
    pub fn remover_worktree(&mut self) {
        let Some((pasta, branch)) = self.branch_ativa() else {
            let Some(s) = self.ativa() else { return };
            let motivo = match self.git.get(&self.pasta_da(s)) {
                None => "Ainda lendo o git desta pasta; tente de novo num instante.",
                Some(None) => "Esta sessão não está num repositório git.",
                Some(Some(_)) => "Esta sessão não está numa branch (HEAD solto).",
            };
            return self.notificar(motivo, Sev::Aviso);
        };
        if let Some(motivo) = self.impedimento_remocao(&pasta) {
            self.remocao_pedida = None;
            return self.notificar(motivo, Sev::Aviso);
        }
        if !self.remocao_armada() {
            self.remocao_pedida = Some((self.ativa.clone(), Instant::now()));
            self.notificar(
                format!("^g de novo remove a pasta {} e a branch local {}, sem forçar, e fecha a sessão.", pasta_curta(&pasta), branch),
                Sev::Aviso,
            );
            return;
        }
        self.remocao_pedida = None;
        let chave = self.ativa.clone();
        self.removendo.insert(chave.clone());
        self.notificar("removendo o worktree…", Sev::Info);
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let res = worktree::remover(&pasta, &branch);
            let _ = tx.send(Msg::WorktreeRemovido { chave, res });
        });
    }

    pub(super) fn worktree_removido(&mut self, chave: String, res: Result<Removido, String>) {
        self.removendo.remove(&chave);
        let r = match res {
            Ok(r) => r,
            Err(e) => return self.notificar(format!("não removi o worktree: {e}"), Sev::Erro),
        };
        // Nada mais roda na pasta que saiu: a sessão fecha, e o que se sabia da pasta some.
        let dentro = |p: &String| Path::new(p).starts_with(&r.pasta);
        self.git.retain(|p, _| !dentro(p));
        self.prs.retain(|p, _| !dentro(p));
        // Aberto de dentro do worktree, o app não tem mais pasta: a sessão nova vai para o clone.
        if dentro(&self.cwd) {
            self.cwd = r.clone.clone();
        }
        // As outras sessões abertas na pasta (só para ler, sem processo) fecham junto.
        let mut na_pasta: Vec<String> =
            self.sessoes.iter().filter(|s| s.chave == chave || (!s.cwd.is_empty() && dentro(&s.cwd))).map(|s| s.chave.clone()).collect();
        // A aberta fecha por último: fechar a aberta abre outra no lugar, que não deve ser destas.
        na_pasta.sort_by_key(|c| *c == self.ativa);
        for c in na_pasta {
            self.fechar(&c);
        }
        match &r.erro_branch {
            None => self.notificar(format!("worktree {} removido e branch {} apagada", pasta_curta(&r.pasta), r.branch), Sev::Info),
            Some(e) => self.notificar(format!("worktree {} removido, mas a branch {} ficou: {e}", pasta_curta(&r.pasta), r.branch), Sev::Aviso),
        }
        self.agendar_lista();
    }
}
