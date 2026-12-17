//! Leitura do registro de sessões vivas do Claude Code (``~/.claude/sessions/<pid>.json``).
//!
//! Cada processo do Claude Code, do terminal ou do SDK, mantém ali o próprio status
//! (``busy``, ``shell``, ``waiting``, ``idle``) e a hora da última mudança. É o que
//! deixa o rtc mostrar o status também das sessões abertas em outro terminal.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::modelo::SessaoRegistrada;
use crate::processo::rodar_com_prazo;

/// O registro na pasta ``claude`` da conta (``contas::Locais::claude``).
pub fn pasta_registro(claude: &Path) -> PathBuf {
    claude.join("sessions")
}

pub fn processo_vivo(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: kill com o sinal 0 só confere se o processo existe; não manda nada.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Quando a máquina ligou, em ms; ``0`` sem ``/proc``. Lido uma vez: não muda até o próximo boot.
pub fn inicio_do_boot_ms() -> i64 {
    static BOOT: std::sync::LazyLock<i64> = std::sync::LazyLock::new(|| {
        let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
        let btime = stat.lines().find_map(|l| l.strip_prefix("btime ")).and_then(|s| s.trim().parse::<i64>().ok());
        btime.unwrap_or(0) * 1000
    });
    *BOOT
}

/// O início do processo, em tiques desde o boot: o campo 22 de ``/proc/<pid>/stat``, o mesmo que
/// o Claude Code grava em ``procStart``. ``None`` sem ``/proc``.
fn inicio_do_processo(pid: i32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // O nome do processo vem entre parênteses e pode ter espaço: conta a partir do último ``)``.
    let resto = &stat[stat.rfind(')')? + 1..];
    resto.split_whitespace().nth(19).map(str::to_string)
}

/// O pai do processo: o campo 4 de ``/proc/<pid>/stat``. ``None`` sem ``/proc`` ou com o
/// processo já morto.
pub fn pai_do_processo(pid: i32) -> Option<i32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let resto = &stat[stat.rfind(')')? + 1..];
    resto.split_whitespace().nth(1)?.parse().ok()
}

/// O processo do registro ainda é o mesmo: está vivo e, quando o registro guarda o início dele,
/// começou nessa hora. Depois de um reboot, o PID de uma sessão morta pode estar com outro
/// processo, e só o início mostra a diferença.
fn mesmo_processo(pid: i32, inicio: &str) -> bool {
    if !processo_vivo(pid) {
        return false;
    }
    inicio.is_empty() || inicio_do_processo(pid).is_none_or(|agora| agora == inicio)
}

fn texto(d: &Value, chave: &str) -> String {
    match d.get(chave) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(outro) => outro.to_string(),
    }
}

fn inteiro(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn ler_um(arquivo: &Path) -> Option<SessaoRegistrada> {
    let d: Value = serde_json::from_str(&fs::read_to_string(arquivo).ok()?).ok()?;
    let pid = i32::try_from(inteiro(d.get("pid"))?).ok()?;
    let session_id = match d.get("sessionId")? {
        Value::Null => return None,
        Value::String(s) => s.clone(),
        outro => outro.to_string(),
    };
    if !mesmo_processo(pid, &texto(&d, "procStart")) {
        return None;
    }
    let desde = |chave: &str| inteiro(d.get(chave)).filter(|n| *n != 0);
    Some(SessaoRegistrada {
        session_id,
        status: texto(&d, "status"),
        desde_ms: desde("statusUpdatedAt").or_else(|| desde("updatedAt")).unwrap_or(0),
        pid,
        nome: texto(&d, "name"),
        cwd: texto(&d, "cwd"),
        entrypoint: texto(&d, "entrypoint"),
        tmux: texto(&d, "tmux"),
        remoto: !texto(&d, "bridgeSessionId").is_empty(),
    })
}

/// Sessões vivas por ``session_id``. Arquivos de processos mortos são ignorados.
pub fn ler_registro(pasta: &Path) -> HashMap<String, SessaoRegistrada> {
    agrupar(ler_todos(pasta))
}

/// Todos os processos vivos do registro, inclusive dois com a mesma sessão.
pub fn ler_todos(pasta: &Path) -> Vec<SessaoRegistrada> {
    let Ok(entradas) = fs::read_dir(pasta) else { return vec![] };
    entradas
        .flatten()
        .map(|e| e.path())
        .filter(|c| c.extension().and_then(|x| x.to_str()) == Some("json"))
        .filter_map(|c| ler_um(&c))
        .collect()
}

/// O processo mais novo de cada sessão.
pub fn agrupar(todos: Vec<SessaoRegistrada>) -> HashMap<String, SessaoRegistrada> {
    let mut vivas: HashMap<String, SessaoRegistrada> = HashMap::new();
    for registrada in todos {
        let mais_nova = vivas.get(&registrada.session_id).is_none_or(|a| registrada.desde_ms > a.desde_ms);
        if mais_nova {
            vivas.insert(registrada.session_id.clone(), registrada);
        }
    }
    vivas
}

/// Converte o painel do registro (``0:@6.%6``) em ``6:LAUDIA-126``; ``None`` sem tmux.
pub fn janela_tmux(tmux: &str) -> Option<String> {
    let painel = tmux.rsplit('.').next().unwrap_or("");
    if painel.is_empty() {
        return None;
    }
    let saida = rodar_com_prazo(
        "tmux",
        &["display-message", "-p", "-t", painel, "#{window_index}:#{window_name}"],
        Duration::from_secs(2),
    )?;
    let texto = String::from_utf8_lossy(&saida.stdout).trim().to_string();
    (saida.status.success() && !texto.is_empty()).then_some(texto)
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;

    #[test]
    fn pai_do_processo_le_o_proc() {
        let mut filho = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        assert_eq!(pai_do_processo(filho.id() as i32), Some(std::process::id() as i32));
        filho.kill().unwrap();
        filho.wait().unwrap();
        // O PID pode já ter ido para outro processo, mas não para um filho deste.
        assert_ne!(pai_do_processo(filho.id() as i32), Some(std::process::id() as i32));
    }

    fn grava(pasta: &Path, nome: &str, pid: i64, sid: &str, extra: Value) {
        let mut d = json!({"pid": pid, "sessionId": sid, "cwd": "/x", "entrypoint": "cli"});
        for (k, v) in extra.as_object().unwrap() {
            d[k] = v.clone();
        }
        fs::write(pasta.join(nome), d.to_string()).unwrap();
    }

    #[test]
    fn le_so_processos_vivos() {
        let tmp = tempfile::tempdir().unwrap();
        let vivo = std::process::id() as i64;
        grava(tmp.path(), "1.json", vivo, "a", json!({"status": "busy", "statusUpdatedAt": 200, "name": "LAUDIA-1"}));
        grava(tmp.path(), "2.json", 999_999_999, "b", json!({"status": "idle", "statusUpdatedAt": 100}));
        fs::write(tmp.path().join("lixo.json"), "{não é json").unwrap();
        let reg = ler_registro(tmp.path());
        assert_eq!(reg.keys().collect::<Vec<_>>(), vec!["a"]);
        let a = &reg["a"];
        assert_eq!((a.status.as_str(), a.estado(), a.desde_ms, a.nome.as_str()), ("busy", Some("processando"), 200, "LAUDIA-1"));
        assert!(!a.remoto);
    }

    #[test]
    fn pid_reaproveitado_nao_conta() {
        let tmp = tempfile::tempdir().unwrap();
        let vivo = std::process::id() as i64;
        let inicio = inicio_do_processo(vivo as i32).unwrap();
        grava(tmp.path(), "1.json", vivo, "mesmo", json!({"procStart": inicio}));
        grava(tmp.path(), "2.json", vivo, "sem-inicio", json!({}));
        // O PID é de um processo vivo, mas que começou em outra hora: é outro processo.
        grava(tmp.path(), "3.json", vivo, "outro", json!({"procStart": "1"}));
        let reg = ler_registro(tmp.path());
        let mut ids: Vec<&str> = reg.keys().map(String::as_str).collect();
        ids.sort();
        assert_eq!(ids, vec!["mesmo", "sem-inicio"]);
    }

    #[test]
    fn remote_control_pelo_bridge() {
        let tmp = tempfile::tempdir().unwrap();
        let vivo = std::process::id() as i64;
        grava(tmp.path(), "1.json", vivo, "ligada", json!({"bridgeSessionId": "session_01abc"}));
        grava(tmp.path(), "2.json", vivo, "nula", json!({"bridgeSessionId": null}));
        let reg = ler_registro(tmp.path());
        assert!(reg["ligada"].remoto);
        assert!(!reg["nula"].remoto);
    }

    #[test]
    fn estados_e_mais_recente() {
        let tmp = tempfile::tempdir().unwrap();
        let vivo = std::process::id() as i64;
        for (i, status) in ["busy", "shell", "waiting", "idle", "outro"].iter().enumerate() {
            grava(tmp.path(), &format!("{i}.json"), vivo, status, json!({"status": status, "statusUpdatedAt": i}));
        }
        grava(tmp.path(), "velho.json", vivo, "idle", json!({"status": "busy", "updatedAt": 1}));
        let reg = ler_registro(tmp.path());
        let estados: HashMap<&str, Option<&str>> = reg.iter().map(|(k, v)| (k.as_str(), v.estado())).collect();
        assert_eq!(
            estados,
            HashMap::from([
                ("busy", Some("processando")),
                ("shell", Some("processando")),
                ("waiting", Some("esperando")),
                ("idle", Some("terminou")),
                ("outro", None),
            ])
        );
    }

    #[test]
    fn pasta_inexistente() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(ler_registro(&tmp.path().join("nao-existe")).is_empty());
        assert!(!processo_vivo(0));
        assert!(janela_tmux("").is_none());
    }
}
