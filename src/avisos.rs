//! Avisos do sistema quando uma sessão espera você ou termina: a notificação, para quem não está
//! olhando, e o som. O sino do terminal não basta: no modo janela ele só pede atenção na barra, e o
//! GNOME Terminal costuma vir com o sino calado.
//!
//! A notificação sai por uma conexão do próprio app com o D-Bus, aberta no primeiro aviso e mantida
//! até o app fechar, e não por um ``notify-send`` a cada aviso. O gnome-shell liga a notificação
//! ao app ``rtc`` (pelo ``rtc.desktop`` do atalho do menu) e a apaga quando quem a mandou sai do
//! D-Bus. O ``notify-send`` sai logo depois de mandar, e a notificação sumia antes de aparecer:
//! ficava só o som.
//!
//! O clique na notificação abre a sessão que avisou. Para isso ela leva a ação ``default``, e a
//! mesma conexão escuta o ``ActionInvoked``. Sem essa ação, o GNOME só ativa o app pelo
//! ``desktop-entry`` e o app nem fica sabendo do clique; com ela, o GNOME deixa de focar a janela
//! e quem a foca é o próprio app (veja ``src/janela.rs``).

use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use zbus::zvariant::Value;

use crate::processo::existe;

/// O nome do app nas notificações: o do ``rtc.desktop``, que dá o ícone e o grupo no GNOME.
pub const APP: &str = "rtc";

pub const TEMPO_NA_TELA_MS: i32 = 8000;

/// Os sons do tema do sistema, pelos nomes da especificação de sons do freedesktop.
pub const SOM_ESPERANDO: &str = "message-new-instant";
pub const SOM_TERMINOU: &str = "complete";

/// O ganho dos sons, em dB, aplicado só ao som do rtc, sem mexer no volume do sistema. Os sons do
/// tema saem no volume cheio, alto demais para um aviso que toca a cada turno; −6 dB é metade da
/// amplitude.
pub const VOLUME_DO_SOM_DB: &str = "-6";

/// A ação que o servidor de notificações invoca no clique no corpo da notificação. O GNOME não a
/// mostra como botão, e o rótulo só aparece em outros servidores.
pub const ACAO_PADRAO: &str = "default";
const ROTULO_ACAO_PADRAO: &str = "Abrir a sessão";

/// O que o app faz quando você clica na notificação.
pub type AoClicar = Box<dyn FnOnce() + Send>;

/// As urgências da especificação de notificações do freedesktop.
const URGENCIA_NORMAL: u8 = 1;
const URGENCIA_CRITICA: u8 = 2;

/// Os argumentos do método ``Notify`` do ``org.freedesktop.Notifications``, na ordem da
/// especificação: app, id a substituir, ícone, título, corpo, ações, dicas e tempo na tela.
pub type ArgumentosNotify<'a> = (&'a str, u32, &'a str, &'a str, &'a str, Vec<&'a str>, HashMap<&'a str, Value<'a>>, i32);

/// Os argumentos do ``Notify`` para um aviso. A dica ``desktop-entry`` diz ao GNOME de que app é a
/// notificação mesmo quando o rtc roda dentro de um terminal, sem janela própria. A ação
/// ``default`` só vai na notificação ``clicavel``: sem ela, o clique fica com o GNOME.
pub fn argumentos_do_notify<'a>(titulo: &'a str, corpo: &'a str, urgente: bool, clicavel: bool) -> ArgumentosNotify<'a> {
    let urgencia = if urgente { URGENCIA_CRITICA } else { URGENCIA_NORMAL };
    let dicas = HashMap::from([("urgency", Value::from(urgencia)), ("desktop-entry", Value::from(APP))]);
    let acoes = if clicavel { vec![ACAO_PADRAO, ROTULO_ACAO_PADRAO] } else { Vec::new() };
    (APP, 0, APP, titulo, corpo, acoes, dicas, TEMPO_NA_TELA_MS)
}

/// Os sinais do ``org.freedesktop.Notifications`` que importam ao app.
#[derive(Debug, PartialEq, Eq)]
pub enum Sinal {
    /// ``ActionInvoked``: o id da notificação e a ação.
    Acao(u32, String),
    /// ``NotificationClosed``: a notificação saiu da tela, clicada ou não.
    Fechou(u32),
}

/// Quantos cliques ficam guardados. Um servidor que nunca avisa que a notificação fechou não faz
/// a lista crescer sem fim: as mais velhas saem antes.
const MAXIMO_PENDENTES: usize = 64;

/// O que fazer no clique de cada notificação ainda na tela, pelo id que o ``Notify`` devolveu.
#[derive(Default)]
pub struct Pendentes(HashMap<u32, AoClicar>);

impl Pendentes {
    /// Guarda o clique. O servidor dá os ids em ordem crescente, e o menor é o da mais velha.
    pub fn guardar(&mut self, id: u32, ao_clicar: AoClicar) {
        if self.0.len() >= MAXIMO_PENDENTES
            && let Some(velha) = self.0.keys().min().copied()
        {
            self.0.remove(&velha);
        }
        self.0.insert(id, ao_clicar);
    }

    /// Roda o clique da notificação na ação ``default``. A que fechou sai da lista: o GNOME a
    /// fecha logo depois do clique, e as que você fecha sem clicar não ficam guardadas.
    pub fn receber(&mut self, sinal: Sinal) {
        match sinal {
            Sinal::Acao(id, acao) if acao == ACAO_PADRAO => {
                if let Some(ao_clicar) = self.0.remove(&id) {
                    ao_clicar();
                }
            }
            Sinal::Acao(..) => {}
            Sinal::Fechou(id) => {
                self.0.remove(&id);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Um aviso na fila da thread do D-Bus.
struct Pedido {
    titulo: String,
    corpo: String,
    urgente: bool,
    ao_clicar: Option<AoClicar>,
}

/// Notificação do sistema (GNOME e afins). Não espera: o aviso entra na fila de uma thread que
/// guarda a conexão com o D-Bus. Com ``ao_clicar``, o clique na notificação o chama, de outra
/// thread. Sem D-Bus, não faz nada.
pub fn notificar_desktop(titulo: &str, corpo: &str, urgente: bool, ao_clicar: Option<AoClicar>) {
    let _ = fila().send(Pedido { titulo: titulo.into(), corpo: corpo.into(), urgente, ao_clicar });
}

const SERVICO: &str = "org.freedesktop.Notifications";
const CAMINHO: &str = "/org/freedesktop/Notifications";

/// A fila dos avisos. A thread que a esvazia abre a conexão uma vez e a segura até o app fechar,
/// para o gnome-shell não apagar as notificações que ela mandou. Se a conexão não abre, a thread
/// sai, a fila fecha e os avisos seguintes se perdem sem erro.
fn fila() -> &'static Sender<Pedido> {
    static FILA: OnceLock<Sender<Pedido>> = OnceLock::new();
    FILA.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Pedido>();
        let _ = std::thread::Builder::new().name("avisos".into()).spawn(move || {
            let Ok(conexao) = zbus::blocking::Connection::session() else { return };
            let pendentes: Arc<Mutex<Pendentes>> = Arc::default();
            // A escuta começa antes da primeira notificação: um clique não chega antes dela.
            let escutando = escutar_cliques(&conexao, pendentes.clone());
            for p in rx {
                let clicavel = escutando && p.ao_clicar.is_some();
                let resposta =
                    conexao.call_method(Some(SERVICO), CAMINHO, Some(SERVICO), "Notify", &argumentos_do_notify(&p.titulo, &p.corpo, p.urgente, clicavel));
                let id = resposta.ok().and_then(|r| r.body().deserialize::<u32>().ok());
                if let (true, Some(id), Some(ao_clicar)) = (clicavel, id, p.ao_clicar) {
                    pendentes.lock().unwrap_or_else(|e| e.into_inner()).guardar(id, ao_clicar);
                }
            }
        });
        tx
    })
}

/// Escuta o ``ActionInvoked`` e o ``NotificationClosed`` numa thread própria, já que a dos avisos
/// fica parada na fila. Diz se a escuta começou: sem ela, as notificações saem sem a ação, e o
/// clique fica com o GNOME, que ao menos foca o app.
fn escutar_cliques(conexao: &zbus::blocking::Connection, pendentes: Arc<Mutex<Pendentes>>) -> bool {
    let sinais = zbus::blocking::Proxy::new(conexao, SERVICO, CAMINHO, SERVICO).and_then(|p| p.receive_all_signals());
    let Ok(sinais) = sinais else { return false };
    std::thread::Builder::new()
        .name("avisos-cliques".into())
        .spawn(move || {
            for m in sinais {
                let corpo = m.body();
                let sinal = match m.header().member().map(|n| n.as_str()) {
                    Some("ActionInvoked") => corpo.deserialize::<(u32, String)>().ok().map(|(id, acao)| Sinal::Acao(id, acao)),
                    Some("NotificationClosed") => corpo.deserialize::<(u32, u32)>().ok().map(|(id, _)| Sinal::Fechou(id)),
                    _ => None,
                };
                if let Some(sinal) = sinal {
                    pendentes.lock().unwrap_or_else(|e| e.into_inner()).receber(sinal);
                }
            }
        })
        .is_ok()
}

/// Os argumentos do ``notify-send`` para um aviso de quem está saindo.
pub fn argumentos_ao_sair(titulo: &str, corpo: &str) -> Vec<String> {
    vec![
        "--wait".into(),
        format!("--app-name={APP}"),
        format!("--icon={APP}"),
        "--urgency=critical".into(),
        titulo.into(),
        corpo.into(),
    ]
}

/// Notificação urgente de quem sai logo em seguida, como o rtc que não abriu. A conexão do app
/// fecharia com ele e levaria a notificação junto. O ``notify-send --wait`` fica no D-Bus até
/// você fechar a notificação, e roda solto, sobrevivendo ao app. Sem ele, não faz nada.
pub fn notificar_ao_sair(titulo: &str, corpo: &str) {
    soltar("notify-send", &argumentos_ao_sair(titulo, corpo));
}

/// Os argumentos do ``canberra-gtk-play`` para um som do tema.
pub fn argumentos_do_som(nome: &str) -> Vec<String> {
    // ``--volume=`` junto com o valor: separado, o ``-6`` seria lido como uma opção.
    vec!["--id".into(), nome.into(), "--description=rtc".into(), format!("--volume={VOLUME_DO_SOM_DB}")]
}

/// Toca um som do tema do sistema pelo ``canberra-gtk-play`` (o mesmo que o GNOME usa para os
/// sons de evento). Sem ele, não faz nada.
pub fn tocar_som(nome: &str) {
    soltar("canberra-gtk-play", &argumentos_do_som(nome));
}

/// Roda um programa sem esperar por ele: o aviso não pode travar a interface. Uma thread recolhe
/// o processo quando ele termina, para não deixar zumbi.
fn soltar(programa: &str, argumentos: &[String]) {
    if !existe(programa) {
        return;
    }
    let filho = Command::new(programa)
        .args(argumentos)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0) // sessão própria: um ctrl+c no terminal não chega nele
        .spawn();
    if let Ok(mut filho) = filho {
        std::thread::spawn(move || {
            let _ = filho.wait();
        });
    }
}

pub fn resumir(texto: &str, limite: usize) -> String {
    let texto = texto.split_whitespace().collect::<Vec<_>>().join(" ");
    if texto.chars().count() <= limite {
        return texto;
    }
    let mut s: String = texto.chars().take(limite.saturating_sub(1)).collect();
    s.push('…');
    s
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn argumentos_do_notify_pelo_dbus() {
        let (app, substitui, icone, titulo, corpo, acoes, dicas, tempo) = argumentos_do_notify("rtc · x", "terminou", false, false);
        assert_eq!((app, substitui, icone, titulo, corpo), ("rtc", 0, "rtc", "rtc · x", "terminou"));
        assert!(acoes.is_empty());
        assert_eq!(tempo, TEMPO_NA_TELA_MS);
        assert_eq!(dicas["urgency"], Value::from(URGENCIA_NORMAL));
        assert_eq!(dicas["desktop-entry"], Value::from("rtc"));
        assert_eq!(argumentos_do_notify("t", "c", true, false).6["urgency"], Value::from(URGENCIA_CRITICA));
        // A clicável leva a ação ``default`` (o id e o rótulo, em pares, como pede a especificação).
        assert_eq!(argumentos_do_notify("t", "c", false, true).5, ["default", "Abrir a sessão"]);
    }

    #[test]
    fn clique_roda_uma_vez_so_na_acao_padrao() {
        let cliques: Arc<Mutex<Vec<&str>>> = Arc::default();
        let anota = |nome: &'static str| -> AoClicar {
            let c = cliques.clone();
            Box::new(move || c.lock().unwrap().push(nome))
        };
        let mut p = Pendentes::default();
        p.guardar(7, anota("s1"));
        p.guardar(8, anota("s2"));
        p.guardar(9, anota("s3"));
        // Outra ação, ou o id de uma notificação de outro app, não faz nada.
        p.receber(Sinal::Acao(7, "outra".into()));
        p.receber(Sinal::Acao(42, ACAO_PADRAO.into()));
        assert!(cliques.lock().unwrap().is_empty());
        p.receber(Sinal::Acao(8, ACAO_PADRAO.into()));
        p.receber(Sinal::Fechou(8));
        p.receber(Sinal::Acao(8, ACAO_PADRAO.into()));
        assert_eq!(*cliques.lock().unwrap(), ["s2"]);
        // A que você fecha sem clicar sai da lista.
        p.receber(Sinal::Fechou(9));
        assert_eq!(p.len(), 1);
        // Sem o aviso de fechada, a lista não passa do máximo, e a mais velha sai primeiro.
        for id in 100..100 + MAXIMO_PENDENTES as u32 {
            p.guardar(id, anota("muitas"));
        }
        assert_eq!(p.len(), MAXIMO_PENDENTES);
        p.receber(Sinal::Acao(7, ACAO_PADRAO.into()));
        assert_eq!(*cliques.lock().unwrap(), ["s2"]);
    }

    #[test]
    fn argumentos_do_notify_send_ao_sair() {
        let a = argumentos_ao_sair("rtc não abriu", "erro");
        // Sem ``--wait`` o ``notify-send`` sai na hora e o gnome-shell apaga a notificação.
        assert_eq!(a[0], "--wait");
        assert!(a.contains(&"--app-name=rtc".to_string()));
        assert!(a.contains(&"--urgency=critical".to_string()));
        assert_eq!(&a[a.len() - 2..], ["rtc não abriu", "erro"]);
    }

    #[test]
    fn argumentos_do_canberra() {
        assert_eq!(argumentos_do_som(SOM_ESPERANDO), ["--id", "message-new-instant", "--description=rtc", "--volume=-6"]);
    }

    #[test]
    fn resumo() {
        assert_eq!(resumir("a\n  b", 120), "a b");
        assert_eq!(resumir(&"x".repeat(10), 5), "xxxx…");
    }
}
