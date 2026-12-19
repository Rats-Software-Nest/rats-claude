//! rats-claude (``rtc``): interface do ecossistema rats para o Claude, sobre o Claude Code em
//! stream-json, no terminal (crossterm) e numa janela própria (wgpu).
//!
//! A biblioteca guarda a lógica sem interface (testável sem terminal e sem rede);
//! o binário (`src/main.rs`) monta o agente e a tela.

// Os ``if`` aninhados deixam o comentário de cada condição no lugar dela; o clippy recente
// sugere juntá-los com ``let`` chains, o que só muda o estilo.
#![allow(clippy::collapsible_if, clippy::collapsible_match)]

/// A identificação do rtc no ecossistema rats (``rats-core``).
pub const APP: rats_core::AppInfo = rats_core::AppInfo { id: "rats-claude", name: "rtc", version: env!("CARGO_PKG_VERSION") };

pub mod cobranca;
pub mod diff;
pub mod modelo;
pub mod tema;
pub mod temas;
pub mod terminal;
pub mod uso_texto;

pub mod ajuda;
pub mod ambiente;
pub mod anexos;
pub mod arquivos;
pub mod avisos;
pub mod catalogo;
pub mod contas;
pub mod environments;
pub mod historico;
pub mod imagens;
pub mod largura;
pub mod link_sessao;
pub mod locais;
pub mod memoria;
pub mod mermaid;
pub mod pastas;
pub mod pr;
pub mod preferencias;
mod processo;
pub mod projetos;
pub mod realce;
pub mod registro;
pub mod sessoes;
pub mod worktree;
