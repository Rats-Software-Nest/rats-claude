//! Histórico do prompt: o ``↑`` traz as mensagens anteriores da pasta, como no Claude Code.
//!
//! Junta o histórico do próprio Claude Code (``~/.claude/history.jsonl``, só lido) com o que
//! foi mandado pelo rtc, que fica num arquivo próprio para não mexer no do Claude Code.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Entradas por pasta, as mais recentes.
pub const LIMITE: usize = 500;
pub const LIMITE_BUSCA: usize = 50;

pub(crate) fn casa() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// O histórico do Claude Code na pasta ``claude`` da conta (``contas::Locais::claude``).
pub fn arquivo_do_claude_code(claude: &Path) -> PathBuf {
    claude.join("history.jsonl")
}

/// O histórico do rtc na pasta ``estado`` da conta (``contas::Locais::estado``).
pub fn arquivo_proprio(estado: &Path) -> PathBuf {
    estado.join("historico.jsonl")
}

struct Entrada {
    texto: String,
    quando_ms: i64,
}

fn ler_arquivo(arquivo: &Path, pasta: &str) -> Vec<Entrada> {
    let Ok(bytes) = fs::read(arquivo) else { return Vec::new() };
    let conteudo = String::from_utf8_lossy(&bytes);
    let mut entradas = Vec::new();
    for linha in conteudo.lines() {
        let Ok(dado) = serde_json::from_str::<Value>(linha) else { continue };
        if !dado.is_object() || dado.get("project").and_then(Value::as_str) != Some(pasta) {
            continue;
        }
        if let Some(texto) = dado.get("display").and_then(Value::as_str)
            && !texto.trim().is_empty()
        {
            let quando_ms = dado
                .get("timestamp")
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .unwrap_or(0);
            entradas.push(Entrada { texto: texto.to_string(), quando_ms });
        }
    }
    entradas
}

/// As mensagens da pasta, da mais antiga para a mais recente, sem repetir em sequência.
pub fn ler(pasta: &str, arquivos: &[PathBuf]) -> Vec<String> {
    let mut todas: Vec<Entrada> = arquivos.iter().flat_map(|a| ler_arquivo(a, pasta)).collect();
    // Ordenação estável: empates ficam na ordem dos arquivos, como no Python.
    todas.sort_by_key(|e| e.quando_ms);
    let mut textos: Vec<String> = Vec::new();
    for e in todas {
        if textos.last() != Some(&e.texto) {
            textos.push(e.texto);
        }
    }
    if textos.len() > LIMITE {
        textos.drain(..textos.len() - LIMITE);
    }
    textos
}

/// Acrescenta uma mensagem, no mesmo formato do Claude Code. Falhar aqui não atrapalha o envio.
pub fn gravar(arquivo: &Path, pasta: &str, texto: &str, session_id: Option<&str>) {
    let agora = chrono::Utc::now().timestamp_millis();
    let dado = json!({"display": texto, "timestamp": agora, "project": pasta, "sessionId": session_id});
    let _ = (|| -> std::io::Result<()> {
        if let Some(pai) = arquivo.parent() {
            fs::create_dir_all(pai)?;
        }
        let mut f = fs::OpenOptions::new().create(true).append(true).open(arquivo)?;
        f.write_all(format!("{dado}\n").as_bytes())
    })();
}

/// Para o ``ctrl+r``: as mais recentes primeiro, sem repetir, contendo o texto (sem caixa).
pub fn buscar(historico: &[String], texto: &str) -> Vec<String> {
    let busca = texto.trim().to_lowercase();
    let mut vistos: HashSet<&str> = HashSet::new();
    let mut achados = Vec::new();
    for item in historico.iter().rev() {
        if vistos.contains(item.as_str()) || (!busca.is_empty() && !item.to_lowercase().contains(&busca)) {
            continue;
        }
        vistos.insert(item);
        achados.push(item.clone());
        if achados.len() >= LIMITE_BUSCA {
            break;
        }
    }
    achados
}

#[cfg(test)]
mod testes {
    use super::*;

    fn linha(texto: &str, quando: i64, pasta: &str) -> String {
        json!({"display": texto, "pastedContents": {}, "timestamp": quando, "project": pasta}).to_string()
    }

    #[test]
    fn junta_os_arquivos_por_data_e_filtra_a_pasta() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("history.jsonl");
        fs::write(
            &claude,
            [linha("primeira", 100, "/p"), linha("de outra pasta", 150, "/outra"), linha("terceira", 300, "/p"), "linha quebrada {".into()]
                .join("\n")
                + "\n",
        )
        .unwrap();
        let proprio = tmp.path().join("beck").join("historico.jsonl");
        gravar(&proprio, "/p", "segunda", None);
        fs::write(&proprio, linha("segunda", 200, "/p") + "\n").unwrap();
        let lidos = ler("/p", &[claude, proprio, tmp.path().join("nao-existe")]);
        assert_eq!(lidos, vec!["primeira", "segunda", "terceira"]);
    }

    #[test]
    fn repetidas_em_sequencia_viram_uma() {
        let tmp = tempfile::tempdir().unwrap();
        let arq = tmp.path().join("h.jsonl");
        fs::write(&arq, [linha("oi", 1, "/p"), linha("oi", 2, "/p"), linha("tchau", 3, "/p"), linha("oi", 4, "/p")].join("\n") + "\n").unwrap();
        assert_eq!(ler("/p", &[arq]), vec!["oi", "tchau", "oi"]);
    }

    #[test]
    fn gravar_cria_a_pasta_e_acrescenta() {
        let tmp = tempfile::tempdir().unwrap();
        let arq = tmp.path().join("a").join("b").join("h.jsonl");
        gravar(&arq, "/p", "um", Some("sid-1"));
        gravar(&arq, "/p", "dois\ncom linha", None);
        assert_eq!(ler("/p", std::slice::from_ref(&arq)), vec!["um", "dois\ncom linha"]);
        let primeira: Value = serde_json::from_str(fs::read_to_string(&arq).unwrap().lines().next().unwrap()).unwrap();
        assert_eq!(primeira["sessionId"], "sid-1");
    }

    #[test]
    fn buscar_mais_recentes_primeiro_sem_repetir() {
        let h: Vec<String> = ["git status", "roda os testes", "git log", "roda os testes"].iter().map(|s| s.to_string()).collect();
        assert_eq!(buscar(&h, ""), vec!["roda os testes", "git log", "git status"]);
        assert_eq!(buscar(&h, "GIT"), vec!["git log", "git status"]);
        assert!(buscar(&h, "nada").is_empty());
    }
}
