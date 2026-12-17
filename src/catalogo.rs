//! Os comandos e os modelos que o último Claude Code aberto pelo app informou no ``initialize``,
//! guardados no cache (``~/.cache/rats/claude/catalogo.json``).
//!
//! O app que reabre as sessões guardadas não sobe nenhum processo do Claude Code até a primeira
//! mensagem, e é desse processo que vêm a lista do menu ``/`` e a do seletor de modelo. Sem o
//! cache, o menu ficaria vazio até lá. Ele só serve para mostrar as listas: a conexão nova as
//! substitui, e nada da conta (assinatura, chave, provedor) vai para o arquivo.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub fn arquivo(pasta_cache: &Path) -> PathBuf {
    pasta_cache.join("catalogo.json")
}

/// Só os campos ``commands`` e ``models`` da resposta ao ``initialize``.
pub fn so_catalogo(info: &Value) -> Value {
    let mut m = Map::new();
    for campo in ["commands", "models"] {
        if let Some(v) = info.get(campo).filter(|v| v.is_array()) {
            m.insert(campo.to_string(), v.clone());
        }
    }
    Value::Object(m)
}

/// O catálogo guardado, no formato do ``initialize``; ``None`` sem arquivo ou com ele estragado.
pub fn ler(caminho: &Path) -> Option<Value> {
    let dados: Value = serde_json::from_str(&fs::read_to_string(caminho).ok()?).ok()?;
    dados.is_object().then(|| so_catalogo(&dados))
}

/// Grava por cima, de uma vez, só os comandos e os modelos de ``info``.
pub fn gravar(caminho: &Path, info: &Value) -> std::io::Result<()> {
    if let Some(pai) = caminho.parent() {
        fs::create_dir_all(pai)?;
    }
    let temporario = caminho.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporario, format!("{}\n", so_catalogo(info)))?;
    fs::rename(&temporario, caminho).inspect_err(|_| {
        let _ = fs::remove_file(&temporario);
    })
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;

    #[test]
    fn guarda_so_comandos_e_modelos() {
        let tmp = tempfile::tempdir().unwrap();
        let arq = arquivo(&tmp.path().join("cache"));
        assert_eq!(ler(&arq), None);
        let info = json!({
            "account": {"apiKeySource": "ANTHROPIC_API_KEY"},
            "commands": [{"name": "compact"}],
            "models": [{"value": "sonnet"}],
        });
        gravar(&arq, &info).unwrap();
        assert_eq!(ler(&arq), Some(json!({"commands": [{"name": "compact"}], "models": [{"value": "sonnet"}]})));
        assert!(!fs::read_to_string(&arq).unwrap().contains("account"));
        fs::write(&arq, "[1, 2]").unwrap();
        assert_eq!(ler(&arq), None);
        fs::write(&arq, r#"{"commands": "compact"}"#).unwrap();
        assert_eq!(ler(&arq), Some(json!({})));
    }
}
