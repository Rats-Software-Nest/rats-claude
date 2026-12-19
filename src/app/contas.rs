//! A tela de contas, que abre junto com o rtc, mesmo quando só existe a global: a pessoa escolhe
//! a conta das sessões ou cria uma nova (``rats_claude::contas``).
//!
//! Até a escolha, o app não mostra nem grava nada de conta nenhuma, e não lê as sessões nem o
//! histórico (o ``App`` que mostra a tela nasce com as preferências da global, que ele não usa).
//! A escolha monta o app de novo com as pastas da conta (``Config::aplicar_conta``), e a conta
//! vale até o rtc fechar. Outra janela do rtc pode estar em outra conta.
//!
//! A conta que ainda não tem login abre com o terminal embutido rodando o
//! ``claude auth login --claudeai`` da conta, e a sessão nova espera a primeira mensagem para
//! subir o processo: subindo antes, ela travaria por falta de assinatura.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use rats_claude::contas::{self, Status};

use super::editor::Editor;
use super::teclas::editar;
use super::{Alvo, App, Msg, Sev};

/// A dica embaixo da lista de contas.
pub const DICA_CONTAS: &str = "↑↓ escolhe · enter abre · n conta nova · ^q sai";
/// A dica embaixo da caixa da conta nova.
pub const DICA_CONTA_NOVA: &str = "↑↓ campo · espaço marca · enter cria · esc volta";

/// O campo da caixa da conta nova.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CampoConta {
    #[default]
    Nome,
    Copiar,
}

/// O que a pessoa já preencheu na caixa da conta nova.
#[derive(Clone, Debug, Default)]
pub struct FormConta {
    pub campo: CampoConta,
    pub nome: Editor,
    /// Copia da global as skills, os comandos, os plugins e o tema (``contas::COPIADOS_DA_GLOBAL``).
    /// A conta nasce vazia, a não ser que a pessoa marque.
    pub copiar: bool,
    /// A criação roda em segundo plano: os campos esperam a resposta.
    pub criando: bool,
}

/// A tela de contas aberta.
#[derive(Clone, Debug, Default)]
pub struct TelaContas {
    pub nomes: Vec<String>,
    /// O login de cada conta, quando o ``claude auth status`` já respondeu (``None``: não deu
    /// para saber).
    pub status: HashMap<String, Option<Status>>,
    /// A linha em destaque: uma conta, ou ``nomes.len()``, a linha da conta nova.
    pub destaque: usize,
    pub nova: Option<FormConta>,
    /// O motivo da última recusa, embaixo da lista.
    pub erro: Option<String>,
}

impl App {
    /// Abre a tela de contas e pergunta o login de cada uma em segundo plano.
    pub(super) fn abrir_tela_contas(&mut self) {
        let nomes = contas::listar(&self.cfg.base_contas);
        for nome in &nomes {
            self.pedir_status_conta(nome);
        }
        self.contas = Some(TelaContas { nomes, ..Default::default() });
        self.sujo = true;
    }

    fn pedir_status_conta(&self, nome: &str) {
        let (tx, executavel, locais, nome) =
            (self.tx.clone(), self.cfg.executavel.clone(), contas::locais(nome, &self.cfg.base_contas), nome.to_string());
        tokio::task::spawn_blocking(move || {
            let status = contas::pedir_status(&executavel, &locais);
            let _ = tx.send(Msg::StatusConta { nome, status });
        });
    }

    pub(super) fn receber_status_conta(&mut self, nome: String, status: Option<Status>) {
        if let Some(t) = self.contas.as_mut() {
            t.status.insert(nome, status);
        }
    }

    pub(super) fn tecla_contas(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('q') {
            self.sair = true;
            return;
        }
        let Some(t) = self.contas.as_mut() else { return };
        if t.nova.is_some() {
            return self.tecla_conta_nova(k);
        }
        let ultima = t.nomes.len();
        match k.code {
            KeyCode::Up => t.destaque = t.destaque.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => t.destaque = (t.destaque + 1).min(ultima),
            KeyCode::BackTab => t.destaque = t.destaque.saturating_sub(1),
            KeyCode::Home => t.destaque = 0,
            KeyCode::End => t.destaque = ultima,
            KeyCode::Char('n' | '+') => self.abrir_conta_nova(),
            KeyCode::Enter => self.ativar_linha_conta(),
            _ => {}
        }
    }

    fn ativar_linha_conta(&mut self) {
        let Some(t) = self.contas.as_ref() else { return };
        match t.nomes.get(t.destaque).cloned() {
            Some(nome) => self.escolher_conta(&nome, false),
            None => self.abrir_conta_nova(),
        }
    }

    fn abrir_conta_nova(&mut self) {
        if let Some(t) = self.contas.as_mut() {
            t.destaque = t.nomes.len();
            t.erro = None;
            t.nova = Some(FormConta::default());
        }
    }

    fn tecla_conta_nova(&mut self, k: KeyEvent) {
        let Some(t) = self.contas.as_mut() else { return };
        let Some(f) = t.nova.as_mut() else { return };
        if f.criando {
            return self.notificar("Ainda criando a conta: espere a resposta.", Sev::Info);
        }
        match k.code {
            KeyCode::Esc => {
                t.nova = None;
                t.erro = None;
            }
            KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => {
                f.campo = if f.campo == CampoConta::Nome { CampoConta::Copiar } else { CampoConta::Nome };
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if f.campo == CampoConta::Copiar => f.copiar = !f.copiar,
            KeyCode::Enter => self.criar_conta(),
            _ if f.campo == CampoConta::Nome && editar(&mut f.nome, &k) => t.erro = None,
            _ => {}
        }
    }

    /// Texto colado: vai para o nome da conta nova, numa linha só.
    pub(super) fn colar_contas(&mut self, texto: &str) {
        let Some(f) = self.contas.as_mut().and_then(|t| t.nova.as_mut()) else { return };
        if !f.criando && f.campo == CampoConta::Nome {
            f.nome.inserir(&super::uma_linha(texto));
        }
    }

    pub(super) fn mouse_contas(&mut self, m: MouseEvent) {
        if m.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        let (x, y) = (m.column, m.row);
        let alvo = self.alvos.iter().rev().find(|(r, _)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height).map(|(_, a)| a.clone());
        self.sujo = true;
        let Some(t) = self.contas.as_mut() else { return };
        let criando = t.nova.as_ref().is_some_and(|f| f.criando);
        match alvo {
            _ if criando => {}
            Some(Alvo::Conta(n)) if n < t.nomes.len() => {
                t.destaque = n;
                t.nova = None;
                self.ativar_linha_conta();
            }
            Some(Alvo::Conta(_)) if t.nova.is_none() => self.abrir_conta_nova(),
            Some(Alvo::CampoConta(campo)) => {
                if let Some(f) = t.nova.as_mut() {
                    if campo == CampoConta::Copiar && f.campo == CampoConta::Copiar {
                        f.copiar = !f.copiar;
                    }
                    f.campo = campo;
                }
            }
            Some(Alvo::CriarConta) => self.criar_conta(),
            _ => {}
        }
    }

    /// Confere o nome e cria a conta em segundo plano (a cópia da global pode levar uns
    /// segundos); a resposta chega em ``Msg::ContaCriada``.
    fn criar_conta(&mut self) {
        let base = self.cfg.base_contas.clone();
        let Some(t) = self.contas.as_mut() else { return };
        let Some(f) = t.nova.as_mut() else { return };
        let nome = f.nome.texto.trim().to_string();
        if let Err(e) = contas::validar_nome(&nome, &t.nomes) {
            t.erro = Some(e);
            return;
        }
        f.criando = true;
        t.erro = None;
        let (copiar, tx) = (f.copiar, self.tx.clone());
        tokio::task::spawn_blocking(move || {
            let res = contas::criar(&base, &nome, copiar).map(|_| nome);
            let _ = tx.send(Msg::ContaCriada { res });
        });
    }

    pub(super) fn receber_conta_criada(&mut self, res: Result<String, String>) {
        match res {
            Ok(nome) => self.escolher_conta(&nome, true),
            Err(e) => {
                let Some(t) = self.contas.as_mut() else { return };
                if let Some(f) = t.nova.as_mut() {
                    f.criando = false;
                }
                t.erro = Some(e);
            }
        }
    }

    /// Fecha a tela e monta o app de novo com as pastas da conta ``nome``. O que é da janela, e
    /// não da conta (a paleta, o tamanho da célula, o quadro das imagens), passa para o app novo.
    /// Sem login (a conta acabou de nascer, ou o ``claude auth status`` disse que não tem), o
    /// terminal abre com o login da conta. A sessão nova só sobe o processo logo quando o login
    /// foi confirmado: sem a resposta (a pessoa foi mais rápida, ou o ``claude`` não respondeu),
    /// ela espera a primeira mensagem, que passa pela trava como sempre.
    fn escolher_conta(&mut self, nome: &str, nova: bool) {
        let Some(t) = self.contas.take() else { return };
        let sem_login = nova || matches!(t.status.get(nome), Some(Some(s)) if !s.logado);
        let logado = !nova && matches!(t.status.get(nome), Some(Some(s)) if s.logado);
        let mut cfg = self.cfg.clone();
        cfg.aplicar_conta(nome);
        cfg.escolher_conta = false;
        let mut app = App::new(cfg, self.tx.clone(), self.tx_agente.clone());
        app.fosforo = self.fosforo.clone();
        app.matizes = self.matizes;
        app.paleta = self.paleta;
        app.tema = self.tema + 1;
        app.celula_px = self.celula_px;
        app.quadro_imagens = self.quadro_imagens.clone();
        app.quadro = self.quadro;
        app.app_focado = self.app_focado;
        app.tamanho_terminal = self.tamanho_terminal;
        *self = app;
        self.iniciar_sessoes(logado);
        if sem_login {
            self.entrar_na_conta();
        }
    }

    /// Abre o terminal da sessão com o ``claude auth login --claudeai`` da conta (o terminal já
    /// tem o ``CLAUDE_CONFIG_DIR`` dela).
    fn entrar_na_conta(&mut self) {
        self.alternar_terminal();
        let comando = comando_de_login(&self.cfg.executavel, self.cfg.config_claude.as_deref());
        // O terminal pode não abrir (a pasta da sessão reaberta sumiu), e o que o shell lê ao
        // abrir pode engolir a linha digitada: o aviso traz o comando inteiro.
        let aviso = format!("A conta {} ainda não tem login: rode {comando} no terminal do rtc (^`), e depois mande a primeira mensagem.", self.cfg.conta);
        let Some(t) = self.terminais.get(&self.ativa) else { return self.notificar(aviso, Sev::Aviso) };
        t.terminal.escrever(format!("{comando}\r").into_bytes());
        self.notificar(aviso, Sev::Info);
    }
}

/// O login da conta pelo ``executavel``. A pasta da conta vai na própria linha, e não só no
/// ambiente do terminal: um ``CLAUDE_CONFIG_DIR`` exportado no ``~/.zshrc`` passaria por cima
/// dele, e o login cairia em outra pasta.
fn comando_de_login(executavel: &str, config_claude: Option<&std::path::Path>) -> String {
    let variavel = match config_claude {
        Some(pasta) => {
            let tirar: String = rats_claude::contas::CREDENCIAIS_DO_AMBIENTE.iter().map(|v| format!("-u {v} ")).collect();
            format!("{tirar}CLAUDE_CONFIG_DIR={}", citar_no_shell(&pasta.to_string_lossy()))
        }
        None => "-u CLAUDE_CONFIG_DIR".to_string(),
    };
    format!("env {variavel} {} auth login --claudeai", citar_no_shell(executavel))
}

/// ``texto`` como uma palavra só para o shell: entre aspas simples, quando tem algo além de
/// letras, números e ``/._-``.
fn citar_no_shell(texto: &str) -> String {
    if !texto.is_empty() && texto.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) {
        return texto.to_string();
    }
    format!("'{}'", texto.replace('\'', r"'\''"))
}

#[cfg(test)]
mod testes {
    use super::{citar_no_shell, comando_de_login};

    #[test]
    fn o_login_leva_a_pasta_da_conta_na_linha() {
        let pasta = std::path::Path::new("/c/contas/cliente a");
        assert_eq!(
            comando_de_login("claude", Some(pasta)),
            "env -u CLAUDE_CODE_OAUTH_TOKEN -u ANTHROPIC_API_KEY -u ANTHROPIC_AUTH_TOKEN CLAUDE_CONFIG_DIR='/c/contas/cliente a' claude auth login --claudeai"
        );
        assert_eq!(comando_de_login("claude", None), "env -u CLAUDE_CONFIG_DIR claude auth login --claudeai");
    }

    #[test]
    fn cita_o_executavel_so_quando_precisa() {
        assert_eq!(citar_no_shell("claude"), "claude");
        assert_eq!(citar_no_shell("/opt/bin/claude-2.1"), "/opt/bin/claude-2.1");
        assert_eq!(citar_no_shell("/tmp/meu claude"), "'/tmp/meu claude'");
        assert_eq!(citar_no_shell("a'b"), r"'a'\''b'");
    }
}
