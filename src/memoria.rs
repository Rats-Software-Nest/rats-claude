//! Devolve ao sistema a memória que o app já liberou.
//!
//! O malloc da glibc dá a cada thread que aloca muito uma arena própria, de 64 MB, e guarda
//! nela o que é liberado, para a próxima alocação. As leituras de histórico rodam nas threads
//! do ``spawn_blocking``: cada leitura grande deixava a arena da thread no tamanho do pico, e
//! o rtc ficava com centenas de MB que não usava mais, que o sistema acabava mandando para o
//! swap. O ``malloc_trim`` devolve as páginas livres de todas as arenas.

/// Devolve ao sistema as páginas livres do malloc. Fora da glibc, não faz nada.
pub fn devolver_ao_sistema() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: o ``malloc_trim`` só mexe nas páginas livres das arenas, sob as travas delas.
    unsafe {
        libc::malloc_trim(0);
    }
}
