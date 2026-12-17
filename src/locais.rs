//! As pastas do rtc no disco, dentro das pastas do ecossistema rats.
//!
//! O que a pessoa escolhe fica em ``~/.config/rats/claude/`` (as preferências, o tema e os
//! environments criados no rtc), o histórico do prompt em ``~/.local/state/rats/claude/`` e o
//! cache em ``~/.cache/rats/claude/``, cada um pela variável XDG dele. A pasta de configuração
//! sai do ``rats-config`` (``rats_config::config_dir``), a mesma das outras aplicações rats.
//!
//! O rtc não lê nem copia as pastas do RBC (``~/.config/rbc``): os dois podem ficar instalados
//! lado a lado, sem um mexer no que é do outro.

use std::path::PathBuf;

use crate::historico::casa;

/// O nome da pasta do rtc dentro da pasta ``rats`` de cada tipo.
pub const NOME: &str = "claude";

/// A pasta base de uma variável XDG, ou ``padrao`` dentro da pasta pessoal. Caminho relativo na
/// variável não vale, como manda a especificação.
fn base_xdg(variavel: &str, padrao: &str) -> PathBuf {
    std::env::var_os(variavel).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| casa().join(padrao))
}

/// ``$XDG_CONFIG_HOME/rats/claude``, ou ``~/.config/rats/claude``.
pub fn pasta_config() -> PathBuf {
    rats_config::config_dir().unwrap_or_else(|| base_xdg("XDG_CONFIG_HOME", ".config").join("rats")).join(NOME)
}

/// ``$XDG_STATE_HOME/rats/claude``, ou ``~/.local/state/rats/claude``.
pub fn pasta_estado() -> PathBuf {
    base_xdg("XDG_STATE_HOME", ".local/state").join("rats").join(NOME)
}

/// ``$XDG_CACHE_HOME/rats/claude``, ou ``~/.cache/rats/claude``. Sem as duas variáveis, nenhuma: o
/// app roda sem cache, em vez de gravar em ``/.cache``.
pub fn pasta_cache() -> Option<PathBuf> {
    if std::env::var_os("XDG_CACHE_HOME").is_none_or(|v| !PathBuf::from(v).is_absolute()) && std::env::var_os("HOME").is_none() {
        return None;
    }
    Some(base_xdg("XDG_CACHE_HOME", ".cache").join("rats").join(NOME))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn as_pastas_ficam_dentro_das_do_ecossistema() {
        assert!(pasta_config().ends_with("rats/claude"));
        assert!(pasta_estado().ends_with("rats/claude"));
        if let Some(c) = pasta_cache() {
            assert!(c.ends_with("rats/claude"));
        }
    }
}
