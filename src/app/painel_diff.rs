//! O painel de diff (``^d``): o que a sessão aberta mudou desde o ramo de onde saiu.
//!
//! Ele toma o lugar da conversa, com o prompt embaixo como sempre. O git roda fora da thread
//! da tela (``rats_claude::diff``), quando o painel abre, com ``r`` e quando um turno da sessão
//! termina com ele aberto. Trocar de sessão fecha o painel: o diff é de uma sessão só.

use rats_claude::diff::{self, DiffSessao, Tipo};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Foco, Msg, Sev};

pub enum EstadoDiff {
    Lendo,
    Pronto {
        diff: DiffSessao,
        linhas: Vec<(Tipo, String)>,
        /// A linha onde começa cada arquivo.
        inicios: Vec<usize>,
    },
    ForaDoGit,
    Erro(String),
}

pub struct PainelDiff {
    /// A sessão do diff.
    pub chave: String,
    pub cwd: String,
    pub estado: EstadoDiff,
    pub rolagem: usize,
    /// A altura do último desenho, para o ``PgUp``/``PgDn`` e para não rolar além do fim.
    pub altura: usize,
    /// Cada leitura ganha um número; a resposta de uma leitura velha é descartada.
    pub geracao: u64,
}

impl PainelDiff {
    pub fn total(&self) -> usize {
        match &self.estado {
            EstadoDiff::Pronto { linhas, .. } => linhas.len(),
            _ => 0,
        }
    }

    fn rolar(&mut self, passo: i64) {
        let max = self.total().saturating_sub(self.altura.max(1));
        self.rolagem = (self.rolagem as i64 + passo).clamp(0, max as i64) as usize;
    }

    /// Vai para o começo do arquivo seguinte (``frente``) ou do anterior.
    fn pular_arquivo(&mut self, frente: bool) {
        let EstadoDiff::Pronto { inicios, .. } = &self.estado else { return };
        let alvo = if frente {
            inicios.iter().find(|i| **i > self.rolagem).copied()
        } else {
            inicios.iter().rev().find(|i| **i < self.rolagem).copied()
        };
        if let Some(i) = alvo {
            self.rolagem = 0;
            self.rolar(i as i64);
        }
    }
}

impl App {
    /// ``^d``: abre o painel de diff da sessão aberta, ou fecha se já está aberto.
    pub fn alternar_diff(&mut self) {
        if self.diff.as_ref().is_some_and(|d| d.chave == self.ativa) {
            return self.fechar_diff();
        }
        let Some(s) = self.ativa() else { return };
        let (chave, cwd) = (s.chave.clone(), s.cwd.clone());
        self.diff = Some(PainelDiff { chave, cwd, estado: EstadoDiff::Lendo, rolagem: 0, altura: 0, geracao: 0 });
        self.foco = Foco::Diff;
        self.recarregar_diff();
    }

    pub fn fechar_diff(&mut self) {
        self.diff = None;
        if self.foco == Foco::Diff {
            self.foco = Foco::Prompt;
        }
        self.sujo = true;
    }

    /// Lê o diff de novo, guardando a rolagem.
    pub fn recarregar_diff(&mut self) {
        let Some(p) = self.diff.as_mut() else { return };
        // A pasta é a da sessão agora: na primeira mensagem ela pode ter ido para um worktree.
        if let Some(s) = self.sessoes.iter().find(|s| s.chave == p.chave) {
            p.cwd = s.cwd.clone();
        }
        p.geracao += 1;
        if !matches!(p.estado, EstadoDiff::Pronto { .. }) {
            p.estado = EstadoDiff::Lendo;
        }
        let (tx, cwd, chave, geracao) = (self.tx.clone(), p.cwd.clone(), p.chave.clone(), p.geracao);
        tokio::task::spawn_blocking(move || {
            let res = diff::ler(&cwd);
            let _ = tx.send(Msg::Diff { chave, geracao, res });
        });
        self.sujo = true;
    }

    pub(super) fn diff_lido(&mut self, chave: &str, geracao: u64, res: Result<Option<DiffSessao>, String>) {
        if !self.diff.as_ref().is_some_and(|p| p.chave == chave && p.geracao == geracao) {
            return;
        }
        let estado = match res {
            Ok(Some(d)) => {
                let (linhas, inicios) = diff::linhas(&d);
                EstadoDiff::Pronto { diff: d, linhas, inicios }
            }
            Ok(None) => EstadoDiff::ForaDoGit,
            Err(e) => {
                self.notificar(format!("não consegui ler o diff: {e}"), Sev::Erro);
                EstadoDiff::Erro(e)
            }
        };
        if let Some(p) = self.diff.as_mut() {
            p.estado = estado;
            p.rolar(0);
        }
        self.sujo = true;
    }

    /// Rola o painel (``PgUp``/``PgDn`` e a roda do mouse valem com qualquer foco).
    pub fn rolar_diff(&mut self, passo: i64) {
        if let Some(p) = self.diff.as_mut() {
            p.rolar(passo);
            self.sujo = true;
        }
    }

    /// A página do painel: a altura dele menos duas linhas, que ficam de contexto.
    pub fn pagina_diff(&self) -> i64 {
        self.diff.as_ref().map(|p| (p.altura as i64 - 2).max(1)).unwrap_or(1)
    }

    pub(super) fn tecla_diff(&mut self, k: KeyEvent) {
        if self.diff.is_none() {
            self.foco = Foco::Prompt;
            return;
        }
        let pagina = self.pagina_diff();
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let Some(p) = self.diff.as_mut() else { return };
        match k.code {
            KeyCode::Up | KeyCode::Char('k') => p.rolar(-1),
            KeyCode::Down | KeyCode::Char('j') => p.rolar(1),
            KeyCode::Char(' ') => p.rolar(pagina),
            KeyCode::Home | KeyCode::Char('g') => p.rolagem = 0,
            KeyCode::End | KeyCode::Char('G') => p.rolar(i64::MAX / 2),
            KeyCode::Tab | KeyCode::Char('n') if !shift => p.pular_arquivo(true),
            KeyCode::BackTab | KeyCode::Tab | KeyCode::Char('p') => p.pular_arquivo(false),
            KeyCode::Char('r') => self.recarregar_diff(),
            KeyCode::Esc | KeyCode::Char('q') => self.fechar_diff(),
            _ => {}
        }
    }
}
