//! Rodar um comando externo com prazo, sem travar se ele não termina.

use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(crate) struct Saida {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

/// Roda ``programa`` com ``args`` e espera até ``prazo``; depois disso mata o processo.
///
/// ``None`` quando o programa não existe, não abre ou estoura o prazo.
pub(crate) fn rodar_com_prazo(programa: &str, args: &[&str], prazo: Duration) -> Option<Saida> {
    rodar_com_prazo_e_ambiente(programa, args, &[], prazo)
}

/// O ``rodar_com_prazo`` com o ambiente mudado: cada variável de ``ambiente`` entra com o valor
/// dado, ou sai do ambiente com ``None``.
pub(crate) fn rodar_com_prazo_e_ambiente(programa: &str, args: &[&str], ambiente: &[(&str, Option<&std::ffi::OsStr>)], prazo: Duration) -> Option<Saida> {
    let mut comando = Command::new(programa);
    for (nome, valor) in ambiente {
        match valor {
            Some(v) => comando.env(nome, v),
            None => comando.env_remove(nome),
        };
    }
    let mut filho = comando
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // A saída é lida numa thread: com muita saída, o processo trava esperando alguém ler o pipe.
    let mut stdout = filho.stdout.take()?;
    let leitor = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let limite = Instant::now() + prazo;
    let status = loop {
        match filho.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < limite => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = filho.kill();
                let _ = filho.wait();
                let _ = leitor.join();
                return None;
            }
        }
    };
    let stdout = leitor.join().unwrap_or_default();
    Some(Saida { status, stdout })
}

/// Quanto o ``rodar_sem_terminal`` espera os pipes depois de o comando sair.
const FOLGA_PIPES: Duration = Duration::from_secs(2);

/// O que um comando rodado por ``rodar_git`` ou ``rodar_sem_terminal`` devolveu.
pub(crate) struct SaidaGit {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Roda o ``git`` com ``args`` e espera até ``prazo``, guardando também o stderr (a mensagem de
/// erro do git vai para a tela).
///
/// O git roda numa sessão própria, sem terminal: um ssh ou um https que pedisse senha escreveria
/// por cima da tela do rtc e travaria esperando. Assim ele falha na hora.
/// ``Err`` quando o git não abre ou estoura o prazo.
pub(crate) fn rodar_git(args: &[&str], prazo: Duration) -> Result<SaidaGit, String> {
    rodar_sem_terminal("git", args, None, &[("GIT_TERMINAL_PROMPT", "0")], prazo)
}

/// Roda ``programa`` com ``args`` (em ``pasta``, se dada) do jeito que o ``rodar_git`` roda o
/// git: numa sessão própria, sem terminal, com prazo e guardando o stderr.
pub(crate) fn rodar_sem_terminal(
    programa: &str,
    args: &[&str],
    pasta: Option<&std::path::Path>,
    ambiente: &[(&str, &str)],
    prazo: Duration,
) -> Result<SaidaGit, String> {
    use std::os::unix::process::CommandExt;
    let mut comando = Command::new(programa);
    comando.args(args).envs(ambiente.iter().copied());
    if let Some(p) = pasta {
        comando.current_dir(p);
    }
    comando
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: entre o fork e o exec só roda o setsid, que é seguro nesse intervalo.
    unsafe {
        comando.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut filho = comando.spawn().map_err(|e| format!("não consegui rodar o {programa}: {e}"))?;
    // Os pipes são lidos aos pedaços, num buffer que dá para pegar mesmo antes do fim: um neto
    // do git que siga vivo (o master de um ssh com ``ControlPersist``, um daemon de credencial)
    // pode segurar o pipe aberto muito depois de o git sair.
    let (fim_tx, fim_rx) = std::sync::mpsc::channel::<()>();
    let ler = |fluxo: Option<Box<dyn Read + Send>>| {
        let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (b, fim) = (buf.clone(), fim_tx.clone());
        std::thread::spawn(move || {
            if let Some(mut f) = fluxo {
                let mut pedaco = [0u8; 8192];
                while let Ok(n) = f.read(&mut pedaco) {
                    if n == 0 {
                        break;
                    }
                    b.lock().unwrap().extend_from_slice(&pedaco[..n]);
                }
            }
            let _ = fim.send(());
        });
        buf
    };
    let out = ler(filho.stdout.take().map(|f| Box::new(f) as Box<dyn Read + Send>));
    let err = ler(filho.stderr.take().map(|f| Box::new(f) as Box<dyn Read + Send>));
    // Espera as duas leituras acabarem, mas no máximo ``FOLGA_PIPES`` depois de o git sair.
    let esperar_pipes = || {
        let ate = Instant::now() + FOLGA_PIPES;
        for _ in 0..2 {
            if fim_rx.recv_timeout(ate.saturating_duration_since(Instant::now())).is_err() {
                break;
            }
        }
    };
    let texto = |b: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>| String::from_utf8_lossy(&b.lock().unwrap()).into_owned();
    let limite = Instant::now() + prazo;
    let status = loop {
        match filho.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < limite => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // O setsid fez do git o líder de um grupo próprio: o kill no grupo leva junto o
                // ssh que ele abriu, que senão seguraria os pipes abertos.
                // SAFETY: só manda um sinal ao grupo que o próprio filho criou.
                unsafe {
                    libc::kill(-(filho.id() as libc::pid_t), libc::SIGKILL);
                }
                let _ = filho.kill();
                let _ = filho.wait();
                esperar_pipes();
                return Err(format!("{programa} {} passou de {} s e foi parado", args.first().unwrap_or(&""), prazo.as_secs()));
            }
        }
    };
    esperar_pipes();
    Ok(SaidaGit { ok: status.success(), stdout: texto(&out), stderr: texto(&err) })
}

/// O programa está no ``PATH``?
pub(crate) fn existe(programa: &str) -> bool {
    let Some(caminhos) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&caminhos).any(|p| {
        let c = p.join(programa);
        std::fs::metadata(&c).map(|m| m.is_file()).unwrap_or(false)
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn git_devolve_saida_e_erro() {
        let s = rodar_git(&["--version"], Duration::from_secs(10)).unwrap();
        assert!(s.ok && s.stdout.starts_with("git version"));
        let e = rodar_git(&["-C", "/nao/existe", "status"], Duration::from_secs(10)).unwrap();
        assert!(!e.ok && e.stderr.contains("/nao/existe"), "{}", e.stderr);
    }

    #[test]
    fn neto_que_segura_o_pipe_nao_trava() {
        // Um alias do git que deixa um ``sleep`` em segundo plano com o stdout herdado.
        let comeco = Instant::now();
        let s = rodar_git(&["-c", "alias.demora=!sleep 30 & echo pronto", "demora"], Duration::from_secs(10)).unwrap();
        assert!(s.ok && s.stdout.contains("pronto"), "{}", s.stdout);
        assert!(comeco.elapsed() < Duration::from_secs(8), "{:?}", comeco.elapsed());
    }
}
