//! O environment criado no próprio rtc: a caixa que pede o nome, a pasta e a cor, no lugar do
//! seletor de projeto (a última linha do ``^n``, ou o ``e`` da lista), e o ``E`` da lista, que
//! apaga o environment do rtc do grupo.
//!
//! O environment do rtc fica num arquivo dele (``environments::arquivo_do_rtc``), e não no do
//! app do Claude, que o rtc só lê (veja ``rats_claude::environments``). Diferente dos do app, que
//! também dão o modelo, o esforço e as pastas extras das sessões do projeto, ele só dá nome e
//! cor ao grupo do projeto da pasta: não muda nada do que vai para o ``claude``.

use std::time::{Duration, Instant};

use rats_claude::environments::{self, CORES, Environment, Rotulo};
use rats_claude::{pastas, projetos};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::editor::Editor;
use super::teclas::editar;
use super::{App, Msg, Sev, agora_ms};

/// Quanto tempo o primeiro ``E`` espera o segundo, que apaga.
const CONFIRMAR_EM: Duration = Duration::from_secs(8);

/// O campo da caixa do environment novo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CampoEnv {
    #[default]
    Nome,
    Pasta,
    Cor,
}

impl CampoEnv {
    pub const TODOS: [CampoEnv; 3] = [CampoEnv::Nome, CampoEnv::Pasta, CampoEnv::Cor];

    fn andar(self, passo: i64) -> Self {
        let i = Self::TODOS.iter().position(|c| *c == self).unwrap_or(0) as i64;
        Self::TODOS[(i + passo).rem_euclid(Self::TODOS.len() as i64) as usize]
    }
}

/// O que a pessoa já preencheu na caixa do environment novo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormEnvironment {
    pub campo: CampoEnv,
    pub nome: Editor,
    pub pasta: Editor,
    /// A posição da cor em ``CORES``.
    pub cor: usize,
    /// O Enter já foi, e a criação deste pedido roda em segundo plano: os campos esperam.
    pub pedido: Option<u64>,
    /// Qual caixa é esta, entre as abertas desde que o app abriu: o texto do ctrl+v que chega
    /// atrasado só entra na caixa em que foi pedido.
    pub caixa: u64,
}

impl FormEnvironment {
    pub fn trocar_cor(&mut self, passo: i64) {
        self.cor = (self.cor as i64 + passo).rem_euclid(CORES.len() as i64) as usize;
    }
}

impl App {
    /// Abre a caixa do environment novo no lugar do seletor de projeto, com a ``pasta`` no
    /// campo; sem ela, a primeira do seletor (o projeto da sessão aberta). A cor começa na
    /// primeira que nenhum grupo usa, para o grupo novo não se confundir com os outros.
    pub fn abrir_novo_environment(&mut self, pasta: Option<String>) {
        if !self.pastas_visivel() {
            self.abrir_pastas();
        }
        let casa = std::env::var("HOME").unwrap_or_default();
        let pasta = pasta.or_else(|| self.pastas.itens.first().cloned()).unwrap_or_default();
        let pasta = match pastas::completar(&pasta, &casa).trim_end_matches('/') {
            _ if pasta.is_empty() => String::new(),
            // A raiz é ``/``, e não o campo vazio.
            "" => "/".to_string(),
            curta => curta.to_string(),
        };
        let mut campo = Editor::default();
        campo.definir(&pasta);
        let usadas: Vec<&str> = self.rotulos.values().map(|r| r.cor.as_str()).collect();
        let cor = CORES.iter().position(|(c, _)| !usadas.contains(c)).unwrap_or(0);
        self.caixas_env += 1;
        self.pastas.env = Some(FormEnvironment { pasta: campo, cor, caixa: self.caixas_env, ..Default::default() });
        self.sujo = true;
    }

    pub(super) fn tecla_novo_environment(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let Some(f) = self.pastas.env.as_mut() else { return };
        // Com a criação em andamento, o que se mudasse nos campos não entraria nela: eles esperam
        // a resposta, e só o Esc fecha a caixa (a criação segue).
        if f.pedido.is_some() && k.code != KeyCode::Esc {
            return self.notificar("Ainda criando o environment: espere a resposta.", Sev::Info);
        }
        match k.code {
            // A janela não tem a colagem do terminal: ctrl+v (e shift+insert) leem a área de
            // transferência, como na pesquisa da lista.
            KeyCode::Char('v') if ctrl => self.colar_da_area_no_environment(),
            KeyCode::Insert if shift => self.colar_da_area_no_environment(),
            KeyCode::Up | KeyCode::BackTab => f.campo = f.campo.andar(-1),
            KeyCode::Down => f.campo = f.campo.andar(1),
            KeyCode::Tab if f.campo == CampoEnv::Pasta => self.completar_pasta_env(),
            KeyCode::Tab => f.campo = f.campo.andar(1),
            KeyCode::Left if f.campo == CampoEnv::Cor => f.trocar_cor(-1),
            KeyCode::Right | KeyCode::Char(' ') if f.campo == CampoEnv::Cor => f.trocar_cor(1),
            KeyCode::Enter => self.criar_environment(),
            KeyCode::Esc => self.fechar_pastas(),
            _ => {
                match f.campo {
                    CampoEnv::Nome => editar(&mut f.nome, &k),
                    CampoEnv::Pasta => editar(&mut f.pasta, &k),
                    CampoEnv::Cor => false,
                };
            }
        }
    }

    /// Lê a área de transferência em segundo plano; o texto vai para o campo em que o cursor
    /// está agora (``Msg::ColadoNoEnvironment``).
    fn colar_da_area_no_environment(&mut self) {
        let Some((campo, caixa)) = self.pastas.env.as_ref().map(|f| (f.campo, f.caixa)) else { return };
        if campo == CampoEnv::Cor {
            return self.avisar_cor_sem_texto();
        }
        let (tx, ler) = (self.tx.clone(), self.cfg.texto_da_area_de_transferencia.clone());
        tokio::task::spawn_blocking(move || {
            let _ = tx.send(Msg::ColadoNoEnvironment { texto: ler(), campo, caixa });
        });
    }

    /// O texto da área de transferência chegou: vai para o ``campo`` do ctrl+v, se a ``caixa``
    /// em que ele foi apertado ainda está aberta, e não outra aberta depois.
    pub(super) fn receber_colado_no_environment(&mut self, texto: Result<Option<String>, String>, campo: CampoEnv, caixa: u64) {
        let aberta = self.pastas_visivel() && self.pastas.env.as_ref().is_some_and(|f| f.caixa == caixa);
        let motivo = if !aberta {
            Some("O texto colado chegou depois que a caixa do environment fechou, e ficou de fora.")
        } else if self.pastas.env.as_ref().is_some_and(|f| f.pedido.is_some()) {
            Some("O texto colado chegou com o environment já sendo criado, e ficou de fora.")
        } else if self.ajuda || self.seletor_temas.is_some() {
            Some("O texto colado chegou com a ajuda ou o seletor de tema por cima da caixa, e ficou de fora.")
        } else {
            None
        };
        if let Some(motivo) = motivo {
            if matches!(&texto, Ok(Some(t)) if !t.trim().is_empty()) {
                self.notificar(motivo, Sev::Aviso);
            }
            return;
        }
        match texto {
            Ok(Some(t)) if !t.trim().is_empty() => self.colar_no_campo(&t, campo),
            Ok(_) => self.notificar("A área de transferência não tem texto.", Sev::Aviso),
            Err(e) => self.notificar(format!("Não consegui ler a área de transferência: {e}."), Sev::Erro),
        }
    }

    /// O texto colado no terminal vai para o campo de texto em que o cursor está.
    pub(super) fn colar_no_environment(&mut self, texto: &str) {
        let Some(f) = self.pastas.env.as_ref() else { return };
        if f.pedido.is_some() {
            return self.notificar("Ainda criando o environment: espere a resposta.", Sev::Info);
        }
        let campo = f.campo;
        self.colar_no_campo(texto, campo);
    }

    fn avisar_cor_sem_texto(&mut self) {
        self.notificar("A cor não recebe texto: ←→ trocam a cor, e ↑↓ levam a outro campo.", Sev::Aviso);
    }

    fn colar_no_campo(&mut self, texto: &str, campo: CampoEnv) {
        if campo == CampoEnv::Cor {
            return self.avisar_cor_sem_texto();
        }
        let Some(f) = self.pastas.env.as_mut() else { return };
        self.sujo = true;
        match campo {
            CampoEnv::Nome => f.nome.inserir(&super::uma_linha(texto)),
            // Um caminho é uma linha só: de um texto de várias, vale a primeira com algo.
            CampoEnv::Pasta => f.pasta.inserir(texto.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")),
            CampoEnv::Cor => {}
        }
    }

    /// Um clique num campo leva o cursor a ele; na cor, já com o cursor nela, passa à seguinte
    /// (``←`` volta).
    pub(super) fn clicar_campo_env(&mut self, campo: CampoEnv) {
        let Some(f) = self.pastas.env.as_mut().filter(|f| f.pedido.is_none()) else { return };
        if campo == CampoEnv::Cor && f.campo == CampoEnv::Cor {
            f.trocar_cor(1);
        }
        f.campo = campo;
    }

    /// Tab no campo da pasta: completa com a primeira pasta que o seletor de projeto sugere
    /// para o texto, como o Tab do seletor. Num caminho terminado em ``/``, a primeira sugestão é
    /// a própria pasta: vale a seguinte, a primeira de dentro, para o Tab descer.
    fn completar_pasta_env(&mut self) {
        let casa = std::env::var("HOME").unwrap_or_default();
        let recentes = self.pastas_recentes();
        let Some(f) = self.pastas.env.as_mut() else { return };
        let texto = f.pasta.texto.trim();
        // A raiz sem as barras do fim ficaria vazia, e não casaria com o ``/`` que vem sugerido.
        let atual = match pastas::expandir(texto, &casa).trim_end_matches('/') {
            "" => "/".to_string(),
            a => a.to_string(),
        };
        let descer = texto.ends_with('/');
        let sugeridas = pastas::sugerir(&recentes, texto, &casa);
        if let Some(p) = sugeridas.iter().find(|p| !descer || **p != atual).or(sugeridas.first()) {
            f.pasta.definir(&pastas::completar(p, &casa));
        }
    }

    /// Enter na caixa: confere o nome e a pasta e cria o environment em segundo plano
    /// (``environments::criar_do_rtc``), que resolve o projeto da pasta pelo git e confere os
    /// environments que já existem nele, com os arquivos de agora, e não com os rótulos da última
    /// lista. O git pode demorar, e no laço da tela a espera travaria a tela. O Enter confirma: a
    /// criação segue mesmo se a caixa fechar antes de ela terminar (Esc, ou um cartão que pega o
    /// foco), e o resultado vem num aviso (``concluir_environment``).
    pub fn criar_environment(&mut self) {
        let Some(f) = self.pastas.env.as_ref() else { return };
        if f.pedido.is_some() {
            return;
        }
        let casa = std::env::var("HOME").unwrap_or_default();
        let env = match environments::novo(&f.nome.texto, CORES[f.cor].0, &f.pasta.texto, &casa, agora_ms()) {
            Ok(e) => e,
            Err(motivo) => return self.notificar(motivo, Sev::Aviso),
        };
        self.pedidos_env += 1;
        let pedido = self.pedidos_env;
        if let Some(f) = self.pastas.env.as_mut() {
            f.pedido = Some(pedido);
        }
        self.sujo = true;
        let tx = self.tx.clone();
        let (rtc, app, raizes) = (self.cfg.arquivo_environments_rtc.clone(), self.cfg.arquivo_environments.clone(), self.cfg.pastas_temporarias.clone());
        tokio::task::spawn_blocking(move || {
            let res = environments::criar_do_rtc(&env, &rtc, app.as_deref(), &raizes);
            let _ = tx.send(Msg::EnvironmentCriado { pedido, env, res });
        });
    }

    /// A criação do ``pedido`` terminou: com ``Ok``, o projeto da pasta, que ganha o nome e a
    /// cor na hora; com ``Err``, o motivo da recusa. Só a caixa do mesmo pedido fecha ou volta a
    /// aceitar o Enter: a de outro pedido, aberta depois, fica como está.
    pub(super) fn concluir_environment(&mut self, pedido: u64, env: Environment, res: Result<String, String>) {
        let da_caixa = self.pastas.env.as_ref().is_some_and(|f| f.pedido == Some(pedido));
        if da_caixa && let Some(f) = self.pastas.env.as_mut() {
            f.pedido = None;
        }
        self.sujo = true;
        let projeto = match res {
            Ok(p) => p,
            Err(motivo) => return self.notificar(motivo, Sev::Aviso),
        };
        self.notificar(format!("Environment {} criado no projeto {}.", env.nome, projetos::nome_projeto(&projeto)), Sev::Info);
        self.rotulos.insert(projeto, Rotulo { nome: env.nome, cor: env.cor, cwd: env.cwd, do_rtc: true, config: env.config });
        self.environments_mudaram();
        if da_caixa {
            self.fechar_pastas();
        }
    }

    /// ``E`` na lista: apaga o environment do rtc do grupo da linha ``chave``, no segundo ``E``.
    /// O do app do Claude fica: o rtc só lê o arquivo dele.
    pub fn apagar_environment(&mut self, chave: &str) {
        let projeto = self.projeto_da_linha(chave);
        let Some((projeto, r)) = projeto.and_then(|p| self.rotulos.get(&p).cloned().map(|r| (p, r))) else {
            self.env_apagar_pedido = None;
            return self.notificar("Este grupo não tem environment.", Sev::Aviso);
        };
        if !r.do_rtc {
            self.env_apagar_pedido = None;
            return self.notificar(format!("O environment {} é do app do Claude: ele se muda e se apaga por lá.", r.nome), Sev::Aviso);
        }
        // O segundo E só vale para o mesmo environment do aviso: se outra janela trocou o do
        // grupo nesse meio-tempo, ele avisa de novo, em vez de apagar um que ninguém confirmou.
        let armado = self.env_apagar_pedido.as_ref().is_some_and(|(p, cwd, t)| *p == projeto && *cwd == r.cwd && t.elapsed() < CONFIRMAR_EM);
        if !armado {
            self.env_apagar_pedido = Some((projeto.clone(), r.cwd.clone(), Instant::now()));
            let aviso = format!("E de novo apaga o environment {} deste grupo.", r.nome);
            return self.notificar(aviso, Sev::Aviso);
        }
        self.env_apagar_pedido = None;
        // O arquivo fica travado enquanto grava, e outra janela pode estar com ele: a espera vai
        // para fora do laço da tela, como na criação.
        let (tx, arquivo) = (self.tx.clone(), self.cfg.arquivo_environments_rtc.clone());
        tokio::task::spawn_blocking(move || {
            let mut apagou = false;
            let res = environments::mudar_do_rtc(&arquivo, |v| {
                let antes = v.len();
                v.retain(|e| e.cwd != r.cwd);
                apagou = v.len() < antes;
            })
            .map(|()| apagou)
            .map_err(|e| e.to_string());
            let _ = tx.send(Msg::EnvironmentApagado { projeto, rotulo: r, res });
        });
    }

    /// A gravação do ``E`` terminou: ``Ok(true)`` apagou, ``Ok(false)`` não achou (outra janela
    /// já o tinha apagado). O rótulo só sai se o grupo ainda está com o mesmo environment.
    pub(super) fn concluir_apagar_environment(&mut self, projeto: String, r: Rotulo, res: Result<bool, String>) {
        match res {
            Err(e) => return self.notificar(format!("não consegui apagar o environment: {e}"), Sev::Erro),
            // A lista desta janela estava velha, e a próxima diz o que vale agora.
            Ok(false) => self.notificar(format!("O environment {} já não estava no arquivo: outra janela o apagou.", r.nome), Sev::Aviso),
            Ok(true) => self.notificar(format!("Environment {} apagado.", r.nome), Sev::Info),
        }
        if self.rotulos.get(&projeto).is_some_and(|atual| atual.cwd == r.cwd) {
            self.rotulos.remove(&projeto);
        }
        self.environments_mudaram();
    }

    /// Os rótulos desta janela mudaram antes da lista: a lista que já está a caminho foi lida
    /// antes da mudança, e não troca os rótulos (veja ``Msg::Lista``); a próxima traz o resto
    /// (um environment mais novo do mesmo projeto, que agora aparece). Até a leitura rápida
    /// trazer os rótulos de agora, os processos esperam: o environment do rtc apagado podia
    /// estar dando nome a um grupo cuja configuração vem de um do app, que saiu junto com ele.
    fn environments_mudaram(&mut self) {
        self.versao_envs += 1;
        self.rotulos_lidos = false;
        self.pedir_environments();
        self.atualizar_entradas();
        self.agendar_lista();
    }
}
