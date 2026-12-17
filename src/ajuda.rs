//! O conteúdo do painel de ajuda (``?`` ou ``F1``) e os atalhos do rodapé.
//!
//! Fica fora da tela para que os dois andem juntos: um teste confere que toda tecla do rodapé
//! está explicada na ajuda, e assim um atalho novo no rodapé não fica sem explicação.

/// Uma seção da ajuda: o título e as linhas (tecla, o que faz).
pub struct Secao {
    pub titulo: &'static str,
    pub teclas: &'static [(&'static str, &'static str)],
}

/// Os atalhos do rodapé, na ordem em que aparecem. O primeiro é o próprio botão da ajuda.
pub const RODAPE: [(&str, &str); 15] = [
    ("?", "ajuda"),
    ("^n", "nova sessão"),
    ("^b", "sessões"),
    ("^l", "prompt"),
    ("F8", "fecha sessão"),
    ("F6", "assume sessão"),
    ("F2", "modelo"),
    ("F3", "permissões"),
    ("F4", "segundo plano"),
    ("F5", "worktree"),
    ("^d", "diff"),
    ("^`", "terminal"),
    ("F9", "tema"),
    ("esc", "interromper"),
    ("^q", "sair"),
];

pub const SECOES: &[Secao] = &[
    Secao {
        titulo: "Em qualquer lugar",
        teclas: &[
            ("? ou F1", "abre e fecha esta ajuda (o ? vale com o prompt vazio e sem sugestão)"),
            ("^n ou F7", "sessão nova: escolhe o projeto em que ela abre"),
            ("^b", "vai para a lista de sessões"),
            ("^l", "volta ao prompt"),
            ("F2", "modelo e esforço"),
            ("F3", "troca o modo de permissão (toda sessão abre em auto)"),
            ("F4", "tarefas em segundo plano: Enter para a escolhida"),
            ("F5", "liga ou desliga o worktree da sessão nova (antes da 1ª mensagem)"),
            ("F6", "assume aqui a sessão aberta em outro terminal"),
            ("F8", "fecha a sessão aberta"),
            ("^d", "abre e fecha o painel de diff: o que a sessão mudou desde a base"),
            ("^` ou F12", "terminal da sessão, embaixo do prompt: abre, leva o foco e esconde"),
            ("^g", "depois do merge do PR, remove o worktree da sessão e a branch local (duas vezes)"),
            ("F9", "escolhe o tema, com prévia ao andar pela lista; Enter usa e guarda"),
            ("PgUp PgDn", "rolam a conversa (a roda do mouse também)"),
            ("clique", "num nome sublinhado ou id de sessão na resposta, abre a sessão"),
            ("clique", "numa imagem da conversa (modo janela), abre no visualizador do sistema"),
            ("clique", "no copiar de um bloco de código, copia o código inteiro"),
            ("esc", "interrompe o Claude"),
            ("^q", "sai do rtc"),
        ],
    },
    Secao {
        titulo: "No prompt",
        teclas: &[
            ("Enter", "envia a mensagem (no prompt vazio, a sugestão; a de comando ou cortada vai ao prompt)"),
            ("Tab →", "põem no prompt a sugestão do Claude, para mudar antes de enviar; sem sugestão, o Tab no prompt vazio vai para a lista de sessões"),
            ("^j ou \\ Enter", "quebra a linha (Shift+Enter nos terminais que o mandam)"),
            ("↑ ↓", "mensagens anteriores, na primeira e na última linha"),
            ("^r", "busca no histórico pelo texto (de novo, passa para o próximo)"),
            ("/", "menu de comandos da sessão (Tab completa, Enter usa)"),
            ("@", "menu de arquivos e pastas da sessão"),
            ("^v", "cola a imagem da área de transferência (sem imagem, o texto)"),
            ("^a ^e", "começo e fim da linha"),
            ("^w alt+⌫", "apaga a palavra antes do cursor"),
            ("^u ^k", "apaga até o começo ou o fim da linha"),
            ("^← ^→", "anda palavra a palavra"),
        ],
    },
    Secao {
        titulo: "Na lista de sessões",
        teclas: &[
            ("↑ ↓", "escolhem a sessão"),
            ("Enter", "abre a sessão; no cabeçalho, recolhe ou abre o grupo"),
            ("Enter em … mais", "mostra as sessões que o corte do grupo escondeu (de novo, corta)"),
            ("← →", "recolhe e abre o grupo da linha"),
            ("alt+↑ alt+↓", "sobem e descem o grupo da linha"),
            ("+ ou n", "sessão nova no projeto da linha"),
            ("e", "environment novo (nome e cor do grupo) para o projeto da linha"),
            ("E", "apaga o environment do rtc do grupo da linha (duas vezes)"),
            ("/", "pesquisa pelo nome, pela pasta e pelo código"),
            ("Tab", "volta ao prompt"),
        ],
    },
    Secao {
        titulo: "Nos cartões do chat",
        teclas: &[
            ("S A N", "permissão: sim, sempre, não"),
            ("1-9 ou Enter", "escolhem a resposta de uma pergunta do Claude"),
            ("esc", "deixa a pergunta sem resposta"),
            ("AUTORIZO", "digitado no cartão da trava, libera cobrança fora da assinatura"),
        ],
    },
    Secao {
        titulo: "No painel de diff (^d)",
        teclas: &[
            ("↑ ↓ j k", "rolam uma linha"),
            ("PgUp PgDn espaço", "rolam uma página (a roda do mouse também)"),
            ("Home End", "começo e fim do diff"),
            ("Tab Shift+Tab", "arquivo seguinte e anterior"),
            ("r", "lê o diff de novo"),
            ("esc q ^d", "fecham o painel"),
        ],
    },
    Secao {
        titulo: "No terminal (^`)",
        teclas: &[
            ("teclas", "vão todas para o shell (esc, ^c, ^l, ^q, as F), menos ^` ^espaço e F12"),
            ("^` F12", "escondem o terminal (o shell continua rodando) e voltam ao chat: ao cartão que espera, ou ao prompt"),
            ("Shift+PgUp PgDn", "rolam o histórico (a roda do mouse também)"),
            ("Shift+Ins ^S-v", "colam a área de transferência (Shift+Insert, ctrl+shift+v)"),
            ("clique fora", "leva o foco para fora sem esconder o terminal"),
            ("exit", "fecha o shell; o foco espera ali até ^` ou esc voltarem ao chat"),
        ],
    },
    Secao {
        titulo: "No environment novo (e, ou a última linha do ^n)",
        teclas: &[
            ("↑ ↓", "trocam de campo: nome, pasta e cor"),
            ("Tab", "completa a pasta"),
            ("← →", "escolhem a cor"),
            ("Enter", "cria o environment, que dá nome e cor ao grupo do projeto"),
            ("esc", "fecha sem criar"),
        ],
    },
    Secao {
        titulo: "No seletor de modelo (F2)",
        teclas: &[
            ("↑ ↓", "escolhem o modelo"),
            ("← →", "escolhem o esforço"),
            ("Enter", "troca na sessão e guarda para as sessões novas"),
            ("S", "troca só nesta sessão"),
            ("esc", "fecha sem mudar nada"),
        ],
    },
];

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn toda_tecla_do_rodape_esta_na_ajuda() {
        let explicadas: Vec<&str> = SECOES.iter().flat_map(|s| s.teclas.iter()).flat_map(|(t, _)| t.split(' ')).collect();
        for (tecla, _) in RODAPE {
            assert!(explicadas.contains(&tecla), "a tecla {tecla} do rodapé não está na ajuda");
        }
    }

    #[test]
    fn nenhuma_secao_vazia() {
        assert!(SECOES.iter().all(|s| !s.teclas.is_empty() && !s.titulo.is_empty()));
    }
}
