//! O painel do terminal (``^```): um shell da sessão aberta, embaixo do prompt, como o
//! terminal do VS Code.
//!
//! Cada sessão tem o seu shell, aberto na pasta dela na primeira vez que o painel abre. Fechar
//! o painel só o esconde: o shell continua rodando, e o painel volta como estava. Trocar de
//! sessão mostra o terminal da outra. O shell acaba com ``exit``, quando a sessão fecha (``F8``)
//! ou quando o app sai.

use rats_claude::terminal::{Aviso, Terminal};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Foco, Msg, Sev};

pub struct PainelTerminal {
    pub terminal: Terminal,
    /// Cada shell aberto ganha um número: o aviso de um shell que já saiu não fecha o seguinte.
    pub id: u64,
    /// O painel aparece (o shell roda mesmo escondido).
    pub visivel: bool,
}

/// A tecla que abre, foca e fecha o painel: ``^``` (que muitos terminais mandam como
/// ``^espaço``) ou ``F12``.
pub fn e_tecla_do_terminal(k: &KeyEvent) -> bool {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    matches!(k.code, KeyCode::Char('`') | KeyCode::Char(' ') if ctrl) || k.code == KeyCode::F(12)
}

impl App {
    /// O terminal da sessão aberta, quando ele aparece.
    pub fn terminal_visivel(&self) -> Option<&PainelTerminal> {
        self.terminais.get(&self.ativa).filter(|t| t.visivel)
    }

    /// ``^```: sem terminal, abre um na pasta da sessão; escondido, mostra; à vista sem o foco,
    /// leva o foco para ele; com o foco, esconde e volta ao prompt.
    pub fn alternar_terminal(&mut self) {
        self.sujo = true;
        let chave = self.ativa.clone();
        if let Some(t) = self.terminais.get_mut(&chave) {
            if !t.visivel || self.foco != Foco::Terminal {
                t.visivel = true;
                self.focar_terminal();
            } else {
                t.visivel = false;
                self.sair_do_terminal();
            }
            return;
        }
        // O foco parado no terminal que fechou: a tecla só o tira de lá (de novo, abre outro).
        if self.foco == Foco::Terminal {
            return self.sair_do_terminal();
        }
        let Some(s) = self.ativa() else { return };
        let cwd = s.cwd.clone();
        // O tamanho certo vem no primeiro desenho; até lá, o do último painel desenhado.
        let (linhas, colunas) = self.tamanho_terminal;
        let tx = self.tx.clone();
        let c = chave.clone();
        self.proximo_terminal += 1;
        let id = self.proximo_terminal;
        let avisar = move |aviso| {
            let _ = tx.send(Msg::Terminal { chave: c.clone(), id, aviso });
        };
        let cores = rats_claude::terminal::CoresRespondidas::do_tema(&self.paleta, &rats_claude::tema::cores_terminal_de(&self.paleta, self.matizes.as_ref()));
        match Terminal::abrir(&cwd, self.cfg.shell.as_deref(), self.cfg.config_claude.as_deref(), cores, linhas, colunas, avisar) {
            Ok(terminal) => {
                self.terminais.insert(chave, PainelTerminal { terminal, id, visivel: true });
                self.focar_terminal();
            }
            // O que estava aberto (um seletor, o menu) continua com o foco.
            Err(e) => self.notificar(format!("não consegui abrir o terminal: {e}"), Sev::Erro),
        }
    }

    /// O terminal pega o foco: os menus e seletores que esperavam teclas fecham, como no ``^l``.
    /// Até o próximo desenho dizer o contrário, ele tem lugar na tela: no modo janela, as teclas
    /// digitadas logo depois do ``^``` chegam antes do quadro e não podem se perder.
    pub(super) fn focar_terminal(&mut self) {
        self.menu.fechar();
        self.seletor.aberto = false;
        self.pastas.aberto = false;
        self.terminal_sem_lugar = false;
        self.foco = Foco::Terminal;
    }

    /// A pessoa sai do terminal: o foco vai ao cartão que espera ou ao prompt.
    pub(super) fn sair_do_terminal(&mut self) {
        self.foco = Foco::Prompt;
        self.focar_pendente_ou_prompt();
    }

    /// O que um terminal avisou. Só o terminal à vista suja a tela: um escondido (um ``tail -f``
    /// esquecido) ou o de outra sessão não fazem o app redesenhar.
    pub(super) fn aviso_do_terminal(&mut self, chave: &str, id: u64, aviso: Aviso) {
        let Some(t) = self.terminais.get(chave).filter(|t| t.id == id) else { return };
        // Sem lugar na tela, o painel não aparece: o desenho que voltar a mostrá-lo dá o ``visto``.
        let a_vista = self.ativa == chave && t.visivel && !self.terminal_sem_lugar;
        match aviso {
            // Um terminal escondido (um ``yes``, um ``tail -f``) manda um aviso e fica quieto: o
            // ``visto`` dele sai do desenho que voltar a mostrá-lo.
            Aviso::Mudou => {
                if a_vista {
                    t.terminal.visto();
                    self.sujo = true;
                    self.terminal_mudou = true;
                }
            }
            Aviso::Sino => {
                if a_vista {
                    self.sino = self.cfg.avisos;
                    self.terminal_mudou = true;
                }
            }
            Aviso::Saiu => {
                self.terminais.remove(chave);
                self.sujo = true;
                self.terminal_mudou = true;
                // O foco fica parado onde estava o terminal, sem receber nada, até a pessoa agir:
                // as teclas que ainda vinham para o shell não podem responder um pedido de
                // permissão, nem cair no prompt e ir ao Claude com o Enter.
                if self.ativa == chave && self.foco == Foco::Terminal {
                    self.notificar("o terminal fechou: ^` ou esc voltam ao chat", Sev::Info);
                } else if self.ativa == chave {
                    self.notificar("o terminal fechou", Sev::Info);
                } else if let Some(i) = self.idx(chave) {
                    let titulo = self.sessoes[i].conversa.titulo.clone();
                    self.notificar(format!("o terminal da sessão {titulo} fechou"), Sev::Info);
                }
            }
        }
    }

    /// Com o foco no terminal, toda tecla vai para o shell, exceto as do painel: ``^``` e
    /// ``F12`` (esconde), ``Shift+PgUp``/``Shift+PgDn`` (rolam o histórico),
    /// ``Shift+Insert``/``^Shift+v`` (colam a área de transferência) e ``^Shift+c``, que nos
    /// terminais copia: aqui o mouse já copiou, e ela não pode virar um ``^c`` que para o programa.
    pub(super) fn tecla_terminal(&mut self, k: KeyEvent) {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let altura = self.area_terminal.height.max(2) as i32;
        // Sem lugar na tela (uma janela baixa), o terminal guarda o foco mas não recebe nada: a
        // tecla não vai a um shell que não aparece nem cai no prompt. O ``^``` sai dele.
        if self.terminal_sem_lugar {
            return;
        }
        // Sem terminal à vista (o shell saiu), o foco está parado: só o ``esc`` (ou o ``^```)
        // o tira de lá, e o resto (até a colagem) não vai a lugar nenhum.
        if self.terminal_visivel().is_none() {
            if k.code == KeyCode::Esc {
                self.sair_do_terminal();
            }
            return;
        }
        if matches!(k.code, KeyCode::Insert if shift) || matches!(k.code, KeyCode::Char('v' | 'V') if ctrl && shift) {
            return self.colar_no_terminal();
        }
        if matches!(k.code, KeyCode::Char('c' | 'C') if ctrl && shift) {
            return;
        }
        let Some(t) = self.terminais.get(&self.ativa).filter(|t| t.visivel) else { return };
        // Na tela alternativa (um ``vim``), o Shift+PgUp é do programa.
        let historico = !t.terminal.tela_alternativa();
        match k.code {
            KeyCode::PageUp if shift && historico => t.terminal.rolar(altura - 1),
            KeyCode::PageDown if shift && historico => t.terminal.rolar(-(altura - 1)),
            _ => {
                t.terminal.tecla(&k);
            }
        }
    }

    /// Lê a área de transferência e cola o texto no terminal.
    fn colar_no_terminal(&mut self) {
        let (tx, chave, ler) = (self.tx.clone(), self.ativa.clone(), self.cfg.area_de_transferencia.clone());
        tokio::task::spawn_blocking(move || {
            let (_, texto) = ler();
            let _ = tx.send(Msg::ColadoNoTerminal { chave, texto });
        });
    }

    /// O texto chega depois de ler a área de transferência: se nesse meio-tempo o terminal
    /// sumiu ou perdeu o foco, a colagem não vai para um shell que ninguém está vendo.
    pub(super) fn colado_no_terminal(&mut self, chave: &str, texto: Option<String>) {
        if self.ativa != chave || !self.foco_preso_no_terminal() || self.terminal_sem_lugar {
            return;
        }
        match (self.terminal_visivel(), texto) {
            (Some(t), Some(texto)) => t.terminal.colar(&texto),
            (Some(_), None) => self.notificar("A área de transferência não tem texto.", Sev::Aviso),
            // O shell saiu enquanto a área de transferência era lida: não há onde colar.
            (None, _) => {}
        }
    }

    /// A roda do mouse sobre o terminal: rola o histórico (ou manda setas a um ``less``).
    pub fn rolar_terminal(&mut self, passo: i32) {
        if let Some(t) = self.terminais.get(&self.ativa).filter(|t| t.visivel) {
            t.terminal.rolar(passo);
            self.sujo = true;
        }
    }
}
