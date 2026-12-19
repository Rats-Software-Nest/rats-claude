//! Paletas: as cores de cada tema. A padrão é a do rats Original, o tema oficial do ecossistema
//! rats, que vem do ``rats-theme``. Os outros temas (Dracula, Gruvbox, Everforest, Catppuccin, Kanagawa, Osaka, Nightfox e Material), os e-ink, o
//! orbital e as de fósforo âmbar ficam como opção no ``--fosforo`` e no ``F9``.
//!
//! Como num tema do VS Code, a paleta tem duas camadas. A base (``fg``, ``brilho``, os fundos)
//! pinta a tela, e as cores de papel (``erro``, ``sucesso``, ``link`` etc.) dizem para que
//! serve cada cor de destaque. A tela pede o papel, e cada paleta escolhe a cor dele: no
//! Dracula, cada papel segue o tema oficial do VS Code (``dracula.yml``); nos outros temas de
//! várias cores, o papel vai na cor que o próprio tema usa para aquilo (o erro e o aviso dos
//! diagnósticos, o verde e o vermelho do diff); nos fósforos, que são de uma cor só, os papéis
//! caem nos três tons do fósforo.
//!
//! Cada tema de várias cores fica num módulo com as cores da especificação dele, copiadas do
//! repositório oficial, e não inventa tom: o teste ``so_com_cores_da_especificacao`` confere. Os
//! e-ink, desenhados no rtc, têm a especificação no próprio módulo (``eink``).

use ratatui::style::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paleta {
    pub fg: Color,
    pub brilho: Color,
    pub apagado: Color,
    pub fundo: Color,
    pub superficie: Color,
    pub superficie2: Color,
    pub linha: Color,
    /// O fundo da linha em foco das listas e dos menus, e o dos chips dos cartões resolvidos. Quase
    /// sempre é a própria ``linha``. No ``orbital`` e no ``eink-dracula``, de linhas claras para o
    /// texto que vai por cima, é um tom mais escuro, para esse texto se ler.
    pub selecao: Color,
    pub trilho: Color,
    /// O fundo mais escuro, da barra de status embaixo.
    pub escuro: Color,

    // Cores de papel da interface.
    /// O que deu certo: ``✓``, servidor conectado, worktree limpo.
    pub sucesso: Color,
    /// O que falhou: ``✗``, cobrança travada, limite atingido.
    pub erro: Color,
    /// O que pede atenção: espera você, limite perto do fim, pedido de permissão.
    pub aviso: Color,
    /// Informação neutra: avisos do app, cabeçalho de trecho do diff, arquivos alterados.
    pub info: Color,
    /// O que está ativo: a borda do painel em foco, a seta do prompt, as teclas e os comandos.
    pub acento: Color,
    /// O que está rodando agora: pensando, tarefa em andamento, servidor conectando.
    pub andamento: Color,
    /// A linha que entra num diff.
    pub mais: Color,
    /// A linha que sai num diff.
    pub menos: Color,

    // Cores de papel do markdown das respostas.
    pub negrito: Color,
    pub italico: Color,
    pub link: Color,
    pub citacao: Color,
    /// Os marcadores de lista e a barra das citações.
    pub marcador: Color,

    // Cores de papel do realce de sintaxe dos blocos de código (``rats_claude::realce``).
    pub sintaxe_chave: Color,
    pub sintaxe_cadeia: Color,
    /// Números e constantes da linguagem.
    pub sintaxe_numero: Color,
    pub sintaxe_comentario: Color,
    pub sintaxe_funcao: Color,
    /// Tipos e as palavras que declaram (``fn``, ``let``, ``def``), como nos temas do Sublime.
    pub sintaxe_tipo: Color,
}

/// As cores de destaque de um tema pelo nome da cor. Dão a marca dos environments do app do
/// Claude, que vêm com o nome da cor (``"orange"``), e não com o papel. Um tema sem algum
/// matiz (o Dracula não tem azul, o Gruvbox não tem rosa) põe ali o mais perto que tem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matizes {
    pub vermelho: Color,
    pub laranja: Color,
    pub amarelo: Color,
    pub verde: Color,
    pub azul: Color,
    pub ciano: Color,
    pub rosa: Color,
    pub roxo: Color,
    pub cinza: Color,
}

const fn rgb(c: u32) -> Color {
    Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Uma paleta de fósforo: os papéis caem nos três tons dele. O que pede atenção vai no tom
/// mais claro, e o que sai de um diff, no apagado, como antes de haver papéis.
#[allow(clippy::too_many_arguments)]
const fn de_fosforo(fg: u32, brilho: u32, apagado: u32, fundo: u32, superficie: u32, superficie2: u32, linha: u32, trilho: u32) -> Paleta {
    let (fg, brilho, apagado) = (rgb(fg), rgb(brilho), rgb(apagado));
    Paleta {
        fg,
        brilho,
        apagado,
        fundo: rgb(fundo),
        superficie: rgb(superficie),
        superficie2: rgb(superficie2),
        linha: rgb(linha),
        selecao: rgb(linha),
        trilho: rgb(trilho),
        escuro: rgb(fundo),
        sucesso: fg,
        erro: brilho,
        aviso: brilho,
        info: fg,
        acento: brilho,
        andamento: brilho,
        mais: brilho,
        menos: apagado,
        negrito: brilho,
        italico: fg,
        link: brilho,
        citacao: apagado,
        marcador: apagado,
        sintaxe_chave: brilho,
        sintaxe_cadeia: fg,
        sintaxe_numero: brilho,
        sintaxe_comentario: apagado,
        sintaxe_funcao: fg,
        sintaxe_tipo: brilho,
    }
}

// Nos temas abaixo, a base segue a mesma regra do Dracula: os painéis (``superficie``) usam um
// fundo mais escuro que o da conversa, os cartões (``superficie2``) um mais claro, e a ``linha``
// (borda e linha em foco das listas) é a cor de seleção ou de borda do tema, diferente do
// ``apagado``, que escreve por cima dela. A barra de status usa o fundo mais escuro do tema. O
// Osaka, cujo fundo já é o mais escuro, é a exceção: os painéis vão num fundo mais claro.
//
// As cores com nome próprio na especificação de cada tema (``bg0_h`` do Gruvbox, ``sumiInk3`` do
// Kanagawa, ``mantle`` do Catppuccin) ficam com esse nome, para achar a cor no repositório do tema;
// as de nome comum vão em português.

/// Dracula, a paleta padrão: só cores da especificação oficial (https://draculatheme.com/spec),
/// com os papéis do tema do VS Code.
/// O tema oficial do ecossistema rats, o rats Original, lido do ``rats-theme``: as cores e os
/// papéis vêm de lá (``rats-original.toml``), e não de valores copiados para cá. Os papéis do rtc
/// caem nos papéis semânticos do tema (``[ui]``) e no realce aprovado (``[syntax]``, o Rust Gold);
/// o que o tema não define (o markdown, os matizes) usa as cores nomeadas da ``[palette]``.
///
/// O ``primary_action`` (oliva) é o realce principal (``brilho``) e o ``focus`` (mostarda), o que
/// está ativo (``acento``). O ``brand_accent`` (ferrugem) fica só nos marcadores de lista e na
/// barra das citações, elementos gráficos, como pede a identidade visual.
mod rats {
    use super::{Matizes, Paleta};
    use ratatui::style::Color;
    use std::sync::LazyLock;

    static TEMA: LazyLock<rats_theme::Theme> = LazyLock::new(rats_theme::Theme::original);

    /// As 26 cores da ``[palette]`` oficial.
    #[cfg(test)]
    pub const NOMES: [&str; 26] = [
        "charcoal", "cream", "olive", "mustard", "rust", "surface", "overlay", "selection", "border", "muted", "coral", "sage", "honey", "sky", "orchid", "mint",
        "rose", "peach", "lavender", "ivory", "bright_coral", "bright_sage", "bright_honey", "bright_sky", "bright_orchid", "bright_mint",
    ];

    // Um nome que a ``rats-theme`` deixar de ter (o esquema dela ainda é proposta) faz o tema
    // inteiro voltar ``None``, e quem chama cai no Dracula, em vez de o rtc não abrir.
    fn cor(nome: &str) -> Option<Color> {
        TEMA.color(nome)
    }

    fn ui(papel: &str) -> Option<Color> {
        TEMA.ui(papel)
    }

    fn sintaxe(papel: &str) -> Option<Color> {
        TEMA.syntax(papel)
    }

    pub fn paleta() -> Option<Paleta> {
        Some(Paleta {
            fg: ui("foreground")?,
            brilho: ui("primary_action")?,
            apagado: ui("muted")?,
            fundo: ui("background")?,
            superficie: ui("surface")?,
            superficie2: ui("overlay")?,
            linha: ui("selection")?,
            selecao: ui("selection")?,
            trilho: ui("border")?,
            escuro: ui("surface")?,
            sucesso: ui("success")?,
            erro: ui("error")?,
            aviso: ui("warning")?,
            info: ui("info")?,
            acento: ui("focus")?,
            andamento: cor("peach")?,
            mais: ui("success")?,
            menos: ui("error")?,
            negrito: cor("bright_honey")?,
            italico: cor("orchid")?,
            link: cor("sky")?,
            citacao: cor("mint")?,
            marcador: ui("brand_accent")?,
            sintaxe_chave: sintaxe("keyword")?,
            sintaxe_cadeia: sintaxe("string")?,
            sintaxe_numero: sintaxe("number")?,
            sintaxe_comentario: sintaxe("comment")?,
            sintaxe_funcao: sintaxe("function")?,
            sintaxe_tipo: sintaxe("type")?,
        })
    }

    pub fn matizes() -> Option<Matizes> {
        Some(Matizes {
            vermelho: cor("coral")?,
            laranja: cor("peach")?,
            amarelo: cor("honey")?,
            verde: cor("sage")?,
            azul: cor("sky")?,
            ciano: cor("mint")?,
            rosa: cor("rose")?,
            roxo: cor("orchid")?,
            cinza: cor("muted")?,
        })
    }

    #[cfg(test)]
    pub fn espec() -> Vec<Color> {
        NOMES.iter().map(|n| cor(n).expect("cor oficial")).collect()
    }
}

mod dracula {
    use super::{Matizes, Paleta, rgb};

    pub const FG: u32 = 0xF8F8F2;
    pub const BG: u32 = 0x282A36;
    pub const BG_ESCURO: u32 = 0x21222C;
    pub const BG_MAIS_ESCURO: u32 = 0x191A21;
    pub const BG_CLARO: u32 = 0x343746;
    pub const BG_MAIS_CLARO: u32 = 0x424450;
    pub const SELECAO: u32 = 0x44475A;
    pub const COMENTARIO: u32 = 0x6272A4;
    pub const CIANO: u32 = 0x8BE9FD;
    pub const VERDE: u32 = 0x50FA7B;
    pub const LARANJA: u32 = 0xFFB86C;
    pub const ROSA: u32 = 0xFF79C6;
    pub const ROXO: u32 = 0xBD93F9;
    pub const VERMELHO: u32 = 0xFF5555;
    pub const AMARELO: u32 = 0xF1FA8C;

    #[cfg(test)]
    pub const ESPEC: &[u32] =
        &[FG, BG, BG_ESCURO, BG_MAIS_ESCURO, BG_CLARO, BG_MAIS_CLARO, SELECAO, COMENTARIO, CIANO, VERDE, LARANJA, ROSA, ROXO, VERMELHO, AMARELO];

    // O realce (``brilho``) é o roxo, o acento principal do tema. A ``linha`` é a "Selection"
    // (#44475A) e não o "Comment" do ``apagado``: a linha em foco das listas pinta o fundo com a
    // ``linha`` e escreve por cima com o ``apagado``, e as duas iguais apagariam o texto. Os
    // painéis usam os fundos escuro (#21222C) e claro (#343746) da especificação, para a borda
    // (``linha``) aparecer sobre os dois, e a barra de status usa o mais escuro (#191A21), como
    // no VS Code.
    //
    // Os papéis vêm do ``dracula.yml`` do VS Code: erro em vermelho, as marcas ativas (aba,
    // barra de progresso) em rosa, o diff em verde e vermelho, e as decorações do git em ciano
    // (alterado) e verde (novo). O aviso fica no laranja, a cor de "atenção" do tema
    // (``markup.changed``, conflito no git), e o que roda, no amarelo. O markdown segue os
    // ``markup.*`` do tema: negrito laranja, itálico e citação amarelos, texto de link rosa e
    // marcadores de lista em ciano.
    // O realce segue a especificação: palavras-chave em rosa, textos em amarelo, constantes em
    // roxo, funções em verde e tipos (o ``storage.type``) em ciano.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FG),
        brilho: rgb(ROXO),
        apagado: rgb(COMENTARIO),
        fundo: rgb(BG),
        superficie: rgb(BG_ESCURO),
        superficie2: rgb(BG_CLARO),
        linha: rgb(SELECAO),
        selecao: rgb(SELECAO),
        trilho: rgb(BG_MAIS_CLARO),
        escuro: rgb(BG_MAIS_ESCURO),
        sucesso: rgb(VERDE),
        erro: rgb(VERMELHO),
        aviso: rgb(LARANJA),
        info: rgb(CIANO),
        acento: rgb(ROSA),
        andamento: rgb(AMARELO),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(LARANJA),
        italico: rgb(AMARELO),
        link: rgb(ROSA),
        citacao: rgb(AMARELO),
        marcador: rgb(CIANO),
        sintaxe_chave: rgb(ROSA),
        sintaxe_cadeia: rgb(AMARELO),
        sintaxe_numero: rgb(ROXO),
        sintaxe_comentario: rgb(COMENTARIO),
        sintaxe_funcao: rgb(VERDE),
        sintaxe_tipo: rgb(CIANO),
    };

    // O Dracula não tem azul: o azul e o verde-azulado do app caem no ciano.
    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(LARANJA),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(CIANO),
        ciano: rgb(CIANO),
        rosa: rgb(ROSA),
        roxo: rgb(ROXO),
        cinza: rgb(COMENTARIO),
    };
}

/// Gruvbox escuro, contraste médio (https://github.com/morhetz/gruvbox), com as cores "bright",
/// que são as do texto no fundo escuro.
mod gruvbox {
    use super::{Matizes, Paleta, rgb};

    pub const BG0_H: u32 = 0x1D2021;
    pub const BG0: u32 = 0x282828;
    pub const BG1: u32 = 0x3C3836;
    pub const BG2: u32 = 0x504945;
    pub const CINZA: u32 = 0x928374;
    pub const FG1: u32 = 0xEBDBB2;
    pub const VERMELHO: u32 = 0xFB4934;
    pub const VERDE: u32 = 0xB8BB26;
    pub const AMARELO: u32 = 0xFABD2F;
    pub const AZUL: u32 = 0x83A598;
    pub const ROXO: u32 = 0xD3869B;
    pub const AQUA: u32 = 0x8EC07C;
    pub const LARANJA: u32 = 0xFE8019;

    #[cfg(test)]
    pub const ESPEC: &[u32] = &[BG0_H, BG0, BG1, BG2, CINZA, FG1, VERMELHO, VERDE, AMARELO, AZUL, ROXO, AQUA, LARANJA];

    // O aviso é o amarelo do ``ALEWarning`` e do ``SyntasticWarning`` do tema. O Gruvbox não
    // tem rosa, e os sete papéis precisam de sete cores: o realce vai no roxo, o que está ativo
    // no aqua e o que roda no laranja. O marcador e a citação ficam no cinza
    // (``markdownListMarker``, ``markdownBlockquote``), e o link no aqua.
    // O realce é o do ``gruvbox.vim``: ``Statement`` vermelho, ``String`` e ``Function`` verdes,
    // ``Number`` roxo e ``Type`` amarelo.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FG1),
        brilho: rgb(ROXO),
        apagado: rgb(CINZA),
        fundo: rgb(BG0),
        superficie: rgb(BG0_H),
        superficie2: rgb(BG1),
        linha: rgb(BG2),
        selecao: rgb(BG2),
        trilho: rgb(BG2),
        escuro: rgb(BG0_H),
        sucesso: rgb(VERDE),
        erro: rgb(VERMELHO),
        aviso: rgb(AMARELO),
        info: rgb(AZUL),
        acento: rgb(AQUA),
        andamento: rgb(LARANJA),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(LARANJA),
        italico: rgb(ROXO),
        link: rgb(AQUA),
        citacao: rgb(CINZA),
        marcador: rgb(CINZA),
        sintaxe_chave: rgb(VERMELHO),
        sintaxe_cadeia: rgb(VERDE),
        sintaxe_numero: rgb(ROXO),
        sintaxe_comentario: rgb(CINZA),
        sintaxe_funcao: rgb(VERDE),
        sintaxe_tipo: rgb(AMARELO),
    };

    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(LARANJA),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(AZUL),
        ciano: rgb(AQUA),
        rosa: rgb(ROXO),
        roxo: rgb(ROXO),
        cinza: rgb(CINZA),
    };
}

/// Everforest escuro, contraste médio (https://github.com/sainnhe/everforest, ``palette.md``).
mod everforest {
    use super::{Matizes, Paleta, rgb};

    pub const BG_DIM: u32 = 0x232A2E;
    pub const BG0: u32 = 0x2D353B;
    pub const BG1: u32 = 0x343F44;
    pub const BG2: u32 = 0x3D484D;
    pub const BG3: u32 = 0x475258;
    pub const FG: u32 = 0xD3C6AA;
    pub const VERMELHO: u32 = 0xE67E80;
    pub const LARANJA: u32 = 0xE69875;
    pub const AMARELO: u32 = 0xDBBC7F;
    pub const VERDE: u32 = 0xA7C080;
    pub const AQUA: u32 = 0x83C092;
    pub const AZUL: u32 = 0x7FBBB3;
    pub const ROXO: u32 = 0xD699B6;
    pub const GREY1: u32 = 0x859289;

    #[cfg(test)]
    pub const ESPEC: &[u32] = &[BG_DIM, BG0, BG1, BG2, BG3, FG, VERMELHO, LARANJA, AMARELO, VERDE, AQUA, AZUL, ROXO, GREY1];

    // O realce é o verde, a cor da barra de status no modo normal do tema. Com o verde no
    // realce, o que deu certo vai no aqua, que no tema também é verde; o diff continua no verde
    // e no vermelho. O aviso é o amarelo do ``DiagnosticWarn`` do tema, e o que roda vai no
    // laranja. O cinza é o ``grey1`` dos comentários, e o que está ativo e os links vão no roxo
    // (``markdownLinkText``).
    // O realce é o do ``everforest.vim``: ``Keyword`` vermelho, ``String`` aqua, ``Number`` roxo,
    // ``Function`` verde e ``Type`` amarelo.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FG),
        brilho: rgb(VERDE),
        apagado: rgb(GREY1),
        fundo: rgb(BG0),
        superficie: rgb(BG_DIM),
        superficie2: rgb(BG1),
        linha: rgb(BG3),
        selecao: rgb(BG3),
        trilho: rgb(BG2),
        escuro: rgb(BG_DIM),
        sucesso: rgb(AQUA),
        erro: rgb(VERMELHO),
        aviso: rgb(AMARELO),
        info: rgb(AZUL),
        acento: rgb(ROXO),
        andamento: rgb(LARANJA),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(LARANJA),
        italico: rgb(AMARELO),
        link: rgb(ROXO),
        citacao: rgb(GREY1),
        marcador: rgb(AZUL),
        sintaxe_chave: rgb(VERMELHO),
        sintaxe_cadeia: rgb(AQUA),
        sintaxe_numero: rgb(ROXO),
        sintaxe_comentario: rgb(GREY1),
        sintaxe_funcao: rgb(VERDE),
        sintaxe_tipo: rgb(AMARELO),
    };

    // Sem rosa no tema: o rosa do app cai no roxo.
    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(LARANJA),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(AZUL),
        ciano: rgb(AQUA),
        rosa: rgb(ROXO),
        roxo: rgb(ROXO),
        cinza: rgb(GREY1),
    };
}

/// Catppuccin Mocha, o sabor escuro (https://catppuccin.com/palette).
mod catppuccin {
    use super::{Matizes, Paleta, rgb};

    // As cores com nome próprio no Catppuccin (``mauve``, ``peach``, ``sky``, ``base``, ``mantle``
    // etc.) ficam com o nome do tema; as de nome comum, em português.
    pub const ROSA: u32 = 0xF5C2E7;
    pub const MAUVE: u32 = 0xCBA6F7;
    pub const VERMELHO: u32 = 0xF38BA8;
    pub const PEACH: u32 = 0xFAB387;
    pub const AMARELO: u32 = 0xF9E2AF;
    pub const VERDE: u32 = 0xA6E3A1;
    pub const TEAL: u32 = 0x94E2D5;
    pub const SKY: u32 = 0x89DCEB;
    pub const AZUL: u32 = 0x89B4FA;
    pub const TEXTO: u32 = 0xCDD6F4;
    pub const OVERLAY2: u32 = 0x9399B2;
    pub const OVERLAY1: u32 = 0x7F849C;
    pub const SURFACE1: u32 = 0x45475A;
    pub const SURFACE0: u32 = 0x313244;
    pub const BASE: u32 = 0x1E1E2E;
    pub const MANTLE: u32 = 0x181825;
    pub const CRUST: u32 = 0x11111B;

    #[cfg(test)]
    pub const ESPEC: &[u32] =
        &[ROSA, MAUVE, VERMELHO, PEACH, AMARELO, VERDE, TEAL, SKY, AZUL, TEXTO, OVERLAY2, OVERLAY1, SURFACE1, SURFACE0, BASE, MANTLE, CRUST];

    // Os fundos seguem o guia de estilo do Catppuccin: ``base`` na conversa, ``mantle`` nos
    // painéis, ``crust`` na barra de status e ``surface0``/``surface1`` nos cartões e na
    // seleção. O realce é o ``mauve``, o acento do tema, e o que está ativo vai no ``pink``. O
    // aviso é o ``yellow`` dos diagnósticos do tema, e o que roda vai no ``peach``. Os links são
    // ``blue``, como no guia.
    // O realce segue o guia de estilo: palavras-chave em ``mauve``, textos em ``green``, números
    // em ``peach``, comentários em ``overlay2``, funções em ``blue`` e tipos em ``yellow``.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(TEXTO),
        brilho: rgb(MAUVE),
        apagado: rgb(OVERLAY1),
        fundo: rgb(BASE),
        superficie: rgb(MANTLE),
        superficie2: rgb(SURFACE0),
        linha: rgb(SURFACE1),
        selecao: rgb(SURFACE1),
        trilho: rgb(SURFACE1),
        escuro: rgb(CRUST),
        sucesso: rgb(VERDE),
        erro: rgb(VERMELHO),
        aviso: rgb(AMARELO),
        info: rgb(SKY),
        acento: rgb(ROSA),
        andamento: rgb(PEACH),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(PEACH),
        italico: rgb(AMARELO),
        link: rgb(AZUL),
        citacao: rgb(OVERLAY2),
        marcador: rgb(TEAL),
        sintaxe_chave: rgb(MAUVE),
        sintaxe_cadeia: rgb(VERDE),
        sintaxe_numero: rgb(PEACH),
        sintaxe_comentario: rgb(OVERLAY2),
        sintaxe_funcao: rgb(AZUL),
        sintaxe_tipo: rgb(AMARELO),
    };

    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(PEACH),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(AZUL),
        ciano: rgb(SKY),
        rosa: rgb(ROSA),
        roxo: rgb(MAUVE),
        cinza: rgb(OVERLAY1),
    };
}

/// Kanagawa Wave, o padrão do tema (https://github.com/rebelot/kanagawa.nvim, ``colors.lua`` e
/// ``themes.lua``).
mod kanagawa {
    use super::{Matizes, Paleta, rgb};

    pub const SUMI_INK0: u32 = 0x16161D;
    pub const SUMI_INK1: u32 = 0x181820;
    pub const SUMI_INK3: u32 = 0x1F1F28;
    pub const SUMI_INK4: u32 = 0x2A2A37;
    pub const SUMI_INK5: u32 = 0x363646;
    pub const WAVE_BLUE2: u32 = 0x2D4F67;
    pub const AUTUMN_GREEN: u32 = 0x76946A;
    pub const AUTUMN_RED: u32 = 0xC34043;
    pub const SAMURAI_RED: u32 = 0xE82424;
    pub const RONIN_YELLOW: u32 = 0xFF9E3B;
    pub const DRAGON_BLUE: u32 = 0x658594;
    pub const FUJI_WHITE: u32 = 0xDCD7BA;
    pub const FUJI_GRAY: u32 = 0x727169;
    pub const ONI_VIOLET: u32 = 0x957FB8;
    pub const CRYSTAL_BLUE: u32 = 0x7E9CD8;
    pub const SPRING_BLUE: u32 = 0x7FB4CA;
    pub const SPRING_GREEN: u32 = 0x98BB6C;
    pub const CARP_YELLOW: u32 = 0xE6C384;
    pub const SAKURA_PINK: u32 = 0xD27E99;
    pub const WAVE_RED: u32 = 0xE46876;
    pub const SURIMI_ORANGE: u32 = 0xFFA066;
    pub const WAVE_AQUA2: u32 = 0x7AA89F;

    #[cfg(test)]
    pub const ESPEC: &[u32] = &[
        SUMI_INK0, SUMI_INK1, SUMI_INK3, SUMI_INK4, SUMI_INK5, WAVE_BLUE2, AUTUMN_GREEN, AUTUMN_RED, SAMURAI_RED, RONIN_YELLOW, DRAGON_BLUE, FUJI_WHITE,
        FUJI_GRAY, ONI_VIOLET, CRYSTAL_BLUE, SPRING_BLUE, SPRING_GREEN, CARP_YELLOW, SAKURA_PINK, WAVE_RED, SURIMI_ORANGE, WAVE_AQUA2,
    ];

    // Os papéis seguem o tema Wave do ``themes.lua``: o erro, o aviso, a informação e o que deu
    // certo são os ``diag.*`` (``samuraiRed``, ``roninYellow``, ``dragonBlue``, ``springGreen``),
    // e o diff, os ``vcs.*`` (``autumnGreen`` e ``autumnRed``). Os fundos são os ``ui.bg*`` (a
    // conversa no ``sumiInk3``, os painéis no ``bg_dim``, os cartões no ``bg_p1``) e a linha em
    // foco é a seleção do menu (``waveBlue2``). O realce é o ``oniViolet`` das palavras-chave e o
    // que está ativo, o ``sakuraPink``.
    // O realce é o do ``themes.lua`` (``syn.*``): ``oniViolet`` nas palavras-chave, ``springGreen``
    // nos textos, ``sakuraPink`` nos números, ``crystalBlue`` nas funções e ``waveAqua2`` nos tipos.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FUJI_WHITE),
        brilho: rgb(ONI_VIOLET),
        apagado: rgb(FUJI_GRAY),
        fundo: rgb(SUMI_INK3),
        superficie: rgb(SUMI_INK1),
        superficie2: rgb(SUMI_INK4),
        linha: rgb(WAVE_BLUE2),
        selecao: rgb(WAVE_BLUE2),
        trilho: rgb(SUMI_INK5),
        escuro: rgb(SUMI_INK0),
        sucesso: rgb(SPRING_GREEN),
        erro: rgb(SAMURAI_RED),
        aviso: rgb(RONIN_YELLOW),
        info: rgb(DRAGON_BLUE),
        acento: rgb(SAKURA_PINK),
        andamento: rgb(CARP_YELLOW),
        mais: rgb(AUTUMN_GREEN),
        menos: rgb(AUTUMN_RED),
        negrito: rgb(SURIMI_ORANGE),
        italico: rgb(CARP_YELLOW),
        link: rgb(CRYSTAL_BLUE),
        citacao: rgb(FUJI_GRAY),
        marcador: rgb(SPRING_BLUE),
        sintaxe_chave: rgb(ONI_VIOLET),
        sintaxe_cadeia: rgb(SPRING_GREEN),
        sintaxe_numero: rgb(SAKURA_PINK),
        sintaxe_comentario: rgb(FUJI_GRAY),
        sintaxe_funcao: rgb(CRYSTAL_BLUE),
        sintaxe_tipo: rgb(WAVE_AQUA2),
    };

    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(WAVE_RED),
        laranja: rgb(SURIMI_ORANGE),
        amarelo: rgb(CARP_YELLOW),
        verde: rgb(SPRING_GREEN),
        azul: rgb(CRYSTAL_BLUE),
        ciano: rgb(SPRING_BLUE),
        rosa: rgb(SAKURA_PINK),
        roxo: rgb(ONI_VIOLET),
        cinza: rgb(FUJI_GRAY),
    };
}

/// Solarized Osaka (https://github.com/craftzdog/solarized-osaka.nvim). O tema escreve as cores
/// em HSL (``colors.lua``) e as converte truncando cada canal; os valores abaixo saem dessa
/// conversão, e os que estão no ``extras/kitty/solarized_osaka_dark.conf`` do tema batem com ele.
mod osaka {
    use super::{Matizes, Paleta, rgb};

    pub const BASE04: u32 = 0x001419;
    pub const BASE03: u32 = 0x002C38;
    pub const BASE02: u32 = 0x063540;
    pub const AZUL900: u32 = 0x0F3856;
    pub const BASE01: u32 = 0x576D74;
    pub const FG: u32 = 0x839395;
    pub const AMARELO: u32 = 0xB28500;
    pub const LARANJA: u32 = 0xC94C16;
    pub const VERMELHO: u32 = 0xDB302D;
    pub const MAGENTA: u32 = 0xD23681;
    pub const VIOLETA: u32 = 0x6D71C4;
    pub const AZUL: u32 = 0x268BD3;
    pub const CIANO: u32 = 0x29A298;
    pub const VERDE: u32 = 0x849900;

    #[cfg(test)]
    pub const ESPEC: &[u32] = &[BASE04, BASE03, BASE02, AZUL900, BASE01, FG, AMARELO, LARANJA, VERMELHO, MAGENTA, VIOLETA, AZUL, CIANO, VERDE];

    // O fundo do tema (``bg``) já é o mais escuro (``base04``), e não há um mais escuro para os
    // painéis: eles vão no ``base03`` da linha do cursor, e os cartões no ``base02`` do menu. A
    // barra de status fica no ``base04``, para as teclas do rodapé (nos fundos dos cartões)
    // aparecerem. Com o ``base02`` nos cartões, a borda e a linha em foco vão no ``blue900``,
    // o azul mais escuro do tema (``hsl(205, 69, 20)``). O apagado é o ``base01`` dos
    // comentários do Solarized. Os diagnósticos dão o erro (vermelho), o aviso (amarelo), a
    // informação (azul, que aqui é o realce) e a dica (ciano, a informação daqui); o que roda
    // vai no laranja.
    // O realce segue o do Solarized: ``Statement`` verde, ``Constant`` (textos e números) ciano,
    // ``Identifier`` e funções azuis e ``Type`` amarelo.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FG),
        brilho: rgb(AZUL),
        apagado: rgb(BASE01),
        fundo: rgb(BASE04),
        superficie: rgb(BASE03),
        superficie2: rgb(BASE02),
        linha: rgb(AZUL900),
        selecao: rgb(AZUL900),
        trilho: rgb(BASE02),
        escuro: rgb(BASE04),
        sucesso: rgb(VERDE),
        erro: rgb(VERMELHO),
        aviso: rgb(AMARELO),
        info: rgb(CIANO),
        acento: rgb(MAGENTA),
        andamento: rgb(LARANJA),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(LARANJA),
        italico: rgb(AMARELO),
        link: rgb(VIOLETA),
        citacao: rgb(BASE01),
        marcador: rgb(CIANO),
        sintaxe_chave: rgb(VERDE),
        sintaxe_cadeia: rgb(CIANO),
        sintaxe_numero: rgb(CIANO),
        sintaxe_comentario: rgb(BASE01),
        sintaxe_funcao: rgb(AZUL),
        sintaxe_tipo: rgb(AMARELO),
    };

    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(LARANJA),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(AZUL),
        ciano: rgb(CIANO),
        rosa: rgb(MAGENTA),
        roxo: rgb(VIOLETA),
        cinza: rgb(BASE01),
    };
}

/// Nightfox, o estilo padrão do Nightfox (https://github.com/EdenEast/nightfox.nvim,
/// ``palette/nightfox.lua``), com as cores base, e não as ``bright``/``dim`` que o tema calcula.
mod nightfox {
    use super::{Matizes, Paleta, rgb};

    pub const VERMELHO: u32 = 0xC94F6D;
    pub const VERDE: u32 = 0x81B29A;
    pub const AMARELO: u32 = 0xDBC074;
    pub const AZUL: u32 = 0x719CD6;
    pub const MAGENTA: u32 = 0x9D79D6;
    pub const CIANO: u32 = 0x63CDCF;
    pub const LARANJA: u32 = 0xF4A261;
    pub const ROSA: u32 = 0xD67AD2;
    pub const COMENTARIO: u32 = 0x738091;
    pub const BG0: u32 = 0x131A24;
    pub const BG1: u32 = 0x192330;
    pub const BG2: u32 = 0x212E3F;
    pub const BG3: u32 = 0x29394F;
    pub const FG1: u32 = 0xCDCECF;
    pub const SEL1: u32 = 0x3C5372;

    #[cfg(test)]
    pub const ESPEC: &[u32] = &[VERMELHO, VERDE, AMARELO, AZUL, MAGENTA, CIANO, LARANJA, ROSA, COMENTARIO, BG0, BG1, BG2, BG3, FG1, SEL1];

    // Os fundos são os ``bg0`` a ``bg3`` do tema (``bg1`` é o do editor, ``bg0`` o das barras),
    // e a linha em foco é a ``sel1`` do menu. O realce é o azul, a cor do modo normal na barra
    // de status do tema, e o que está ativo vai no rosa. O aviso é o amarelo do ``diag.warn`` do
    // tema, e o que roda vai no laranja.
    // O realce é o ``syntax`` do tema: ``keyword`` magenta, ``string`` verde, ``number`` laranja,
    // ``func`` azul e ``type`` amarelo.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FG1),
        brilho: rgb(AZUL),
        apagado: rgb(COMENTARIO),
        fundo: rgb(BG1),
        superficie: rgb(BG0),
        superficie2: rgb(BG2),
        linha: rgb(SEL1),
        selecao: rgb(SEL1),
        trilho: rgb(BG3),
        escuro: rgb(BG0),
        sucesso: rgb(VERDE),
        erro: rgb(VERMELHO),
        aviso: rgb(AMARELO),
        info: rgb(CIANO),
        acento: rgb(ROSA),
        andamento: rgb(LARANJA),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(LARANJA),
        italico: rgb(AMARELO),
        link: rgb(MAGENTA),
        citacao: rgb(COMENTARIO),
        marcador: rgb(CIANO),
        sintaxe_chave: rgb(MAGENTA),
        sintaxe_cadeia: rgb(VERDE),
        sintaxe_numero: rgb(LARANJA),
        sintaxe_comentario: rgb(COMENTARIO),
        sintaxe_funcao: rgb(AZUL),
        sintaxe_tipo: rgb(AMARELO),
    };

    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(LARANJA),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(AZUL),
        ciano: rgb(CIANO),
        rosa: rgb(ROSA),
        roxo: rgb(MAGENTA),
        cinza: rgb(COMENTARIO),
    };
}

/// Material Oceanic, o estilo padrão do Material (https://github.com/marko-cerovac/material.nvim,
/// ``colors/init.lua``).
mod material {
    use super::{Matizes, Paleta, rgb};

    pub const VERMELHO: u32 = 0xF07178;
    pub const ERRO: u32 = 0xFF5370;
    pub const VERDE: u32 = 0xC3E88D;
    pub const AMARELO: u32 = 0xFFCB6B;
    pub const AZUL: u32 = 0x82AAFF;
    pub const CIANO: u32 = 0x89DDFF;
    pub const ROXO: u32 = 0xC792EA;
    pub const LARANJA: u32 = 0xF78C6C;
    pub const LINK: u32 = 0x80CBC4;
    pub const BG: u32 = 0x25363B;
    pub const BG_ALT: u32 = 0x1C2C30;
    pub const FG: u32 = 0xB0BEC5;
    pub const FG_DARK: u32 = 0x7C9EAD;
    pub const SELECAO: u32 = 0x395B65;
    pub const CONTRASTE: u32 = 0x1E272C;
    pub const ATIVO: u32 = 0x314549;
    pub const BORDA: u32 = 0x355058;
    pub const ACENTO: u32 = 0x11BBA3;
    pub const COMENTARIO: u32 = 0x546E7A;

    #[cfg(test)]
    pub const ESPEC: &[u32] = &[
        VERMELHO, ERRO, VERDE, AMARELO, AZUL, CIANO, ROXO, LARANJA, LINK, BG, BG_ALT, FG, FG_DARK, SELECAO, CONTRASTE, ATIVO, BORDA, ACENTO, COMENTARIO,
    ];

    // Os fundos são os do editor no estilo Oceanic: ``bg`` na conversa, ``bg_alt`` nos painéis,
    // ``active`` nos cartões, ``contrast`` na barra de status e ``selection`` na linha em foco. O
    // apagado é o ``fg_dark``: o ``comments`` (#546E7A) some sobre a seleção, e fica só na
    // citação. O realce é o roxo das palavras-chave, o que está ativo é o ``accent`` do estilo e
    // os links têm a cor ``link`` do tema. O erro e o aviso são os ``lsp.error`` (#FF5370) e
    // ``lsp.warning`` (o amarelo) do tema, e o que roda vai no laranja; o diff fica no vermelho
    // ``main.red``.
    // O realce é o do tema: palavras-chave roxas, textos verdes, números laranja, funções azuis e
    // tipos amarelos.
    pub const PALETA: Paleta = Paleta {
        fg: rgb(FG),
        brilho: rgb(ROXO),
        apagado: rgb(FG_DARK),
        fundo: rgb(BG),
        superficie: rgb(BG_ALT),
        superficie2: rgb(ATIVO),
        linha: rgb(SELECAO),
        selecao: rgb(SELECAO),
        trilho: rgb(BORDA),
        escuro: rgb(CONTRASTE),
        sucesso: rgb(VERDE),
        erro: rgb(ERRO),
        aviso: rgb(AMARELO),
        info: rgb(CIANO),
        acento: rgb(ACENTO),
        andamento: rgb(LARANJA),
        mais: rgb(VERDE),
        menos: rgb(VERMELHO),
        negrito: rgb(LARANJA),
        italico: rgb(AMARELO),
        link: rgb(LINK),
        citacao: rgb(COMENTARIO),
        marcador: rgb(AZUL),
        sintaxe_chave: rgb(ROXO),
        sintaxe_cadeia: rgb(VERDE),
        sintaxe_numero: rgb(LARANJA),
        sintaxe_comentario: rgb(COMENTARIO),
        sintaxe_funcao: rgb(AZUL),
        sintaxe_tipo: rgb(AMARELO),
    };

    // O rosa está comentado na paleta do tema: o rosa do app cai no roxo.
    pub const MATIZES: Matizes = Matizes {
        vermelho: rgb(VERMELHO),
        laranja: rgb(LARANJA),
        amarelo: rgb(AMARELO),
        verde: rgb(VERDE),
        azul: rgb(AZUL),
        ciano: rgb(CIANO),
        rosa: rgb(ROXO),
        roxo: rgb(ROXO),
        cinza: rgb(COMENTARIO),
    };
}

/// Os temas e-ink, desenhados no rtc, sem repositório de fora: a especificação deles é a lista
/// de cores de cada um, abaixo. Eles imitam uma tela de tinta eletrônica. Há uma superfície só:
/// os painéis, as barras e a conversa ficam no mesmo fundo, e só as linhas os separam. A tinta
/// é fosca, sem preto nem branco puros, e um único cinza de destaque (``superficie2``) marca o
/// que está escolhido. A cor fica só nos papéis de destaque (o diff, os estados e o realce), em
/// tons apagados, como num e-ink colorido.
///
/// O ``grafite`` e o ``papel`` partem de cinzas quentes. Os do Gruvbox e do Everforest tiram o
/// fundo, as linhas e a tinta da especificação desses temas (o ``bg0``, o ``bg1``, o ``fg1`` do
/// Gruvbox; o ``bg0``, o ``bg2``, o ``fg`` do Everforest), e os matizes dos papéis saem dos
/// deles misturados com o cinza do tema, para ficarem foscos. Os do Dracula tiram do Dracula, no
/// escuro, o fundo e o destaque, e do Alucard, a variante clara dele, o fundo bege, escurecido; as
/// linhas e a tinta deles foram feitas no rtc, e os matizes saem dos de cada um, apagados.
///
/// O ``orbital`` usa a mesma estrutura num grafite neutro e frio, inspirado num terminal de
/// console, com mais destaque que o e-ink: as linhas e o texto secundário são claros, para quase
/// tudo ficar no mesmo tom claro sobre o fundo escuro.
mod eink {
    use super::{Matizes, Paleta, rgb};

    /// As cores de um tema e-ink. O que está ativo (a borda em foco, as teclas) vai na tinta, e
    /// não na tinta forte do realce, para os papéis não repetirem a mesma cor.
    pub struct Tinta {
        pub fundo: u32,
        /// O cinza de destaque: a sessão escolhida, a mensagem da pessoa, as teclas.
        pub destaque: u32,
        pub linha: u32,
        /// O fundo da linha em foco: a ``linha``, menos onde ela é clara demais para o texto que vai
        /// por cima (no ``orbital`` e no ``eink-dracula``).
        pub selecao: u32,
        pub trilho: u32,
        pub tinta: u32,
        pub forte: u32,
        pub apagado: u32,
        /// O que roda, o itálico e o pensamento: um cinza entre a tinta e o apagado.
        pub meio: u32,
        pub comentario: u32,
        pub verde: u32,
        pub vermelho: u32,
        pub amarelo: u32,
        pub azul: u32,
        pub ameixa: u32,
        pub agua: u32,
        /// Só das marcas dos environments.
        pub laranja: u32,
    }

    impl Tinta {
        pub const fn paleta(&self) -> Paleta {
            let (fundo, tinta, forte, apagado, meio) = (rgb(self.fundo), rgb(self.tinta), rgb(self.forte), rgb(self.apagado), rgb(self.meio));
            let (verde, vermelho, amarelo, azul) = (rgb(self.verde), rgb(self.vermelho), rgb(self.amarelo), rgb(self.azul));
            Paleta {
                fg: tinta,
                brilho: forte,
                apagado,
                fundo,
                superficie: fundo,
                superficie2: rgb(self.destaque),
                linha: rgb(self.linha),
                selecao: rgb(self.selecao),
                trilho: rgb(self.trilho),
                escuro: fundo,
                sucesso: verde,
                erro: vermelho,
                aviso: amarelo,
                info: azul,
                acento: tinta,
                andamento: meio,
                mais: verde,
                menos: vermelho,
                negrito: forte,
                italico: meio,
                link: azul,
                citacao: meio,
                marcador: apagado,
                sintaxe_chave: rgb(self.ameixa),
                sintaxe_cadeia: verde,
                sintaxe_numero: amarelo,
                sintaxe_comentario: rgb(self.comentario),
                sintaxe_funcao: azul,
                sintaxe_tipo: rgb(self.agua),
            }
        }

        pub const fn matizes(&self) -> Matizes {
            Matizes {
                vermelho: rgb(self.vermelho),
                laranja: rgb(self.laranja),
                amarelo: rgb(self.amarelo),
                verde: rgb(self.verde),
                azul: rgb(self.azul),
                ciano: rgb(self.agua),
                rosa: rgb(self.ameixa),
                roxo: rgb(self.ameixa),
                cinza: rgb(self.apagado),
            }
        }

        #[cfg(test)]
        pub const fn espec(&self) -> [u32; 17] {
            [
                self.fundo, self.destaque, self.linha, self.selecao, self.trilho, self.tinta, self.forte, self.apagado, self.meio, self.comentario, self.verde,
                self.vermelho, self.amarelo, self.azul, self.ameixa, self.agua, self.laranja,
            ]
        }
    }

    pub const GRAFITE: Tinta = Tinta {
        fundo: 0x2A2A28,
        destaque: 0x3A3937,
        linha: 0x575653,
        selecao: 0x575653,
        trilho: 0x3A3937,
        tinta: 0xBDBBB5,
        forte: 0xD8D6D0,
        apagado: 0x7E7C77,
        meio: 0x9B9993,
        comentario: 0x6B6A66,
        verde: 0x93A585,
        vermelho: 0xC4897F,
        amarelo: 0xC7A970,
        azul: 0x8AA1B4,
        ameixa: 0xB292A6,
        agua: 0x88ABA6,
        laranja: 0xC49A7C,
    };

    // Um papel cor de pedra: o primeiro, ``#E3E1DB``, ficou claro demais na tela.
    pub const PAPEL: Tinta = Tinta {
        fundo: 0xC9C7C0,
        destaque: 0xB9B7B0,
        linha: 0x8A8882,
        selecao: 0x8A8882,
        trilho: 0xB7B5AE,
        tinta: 0x33322F,
        forte: 0x1B1A18,
        apagado: 0x615F5A,
        meio: 0x514F4C,
        comentario: 0x75736E,
        verde: 0x4D6948,
        vermelho: 0x8A4840,
        amarelo: 0x7A5C22,
        azul: 0x435F77,
        ameixa: 0x774766,
        agua: 0x3B6866,
        laranja: 0x85583A,
    };

    // Gruvbox escuro: ``bg0``, ``bg1``, ``bg3``, ``fg2``, ``fg1``, ``gray``, ``fg4``. Os matizes
    // são os "bright" com 55% do ``gray``.
    pub const GRUVBOX: Tinta = Tinta {
        fundo: 0x282828,
        destaque: 0x3C3836,
        linha: 0x665C54,
        selecao: 0x665C54,
        trilho: 0x3C3836,
        tinta: 0xD5C4A1,
        forte: 0xEBDBB2,
        apagado: 0x928374,
        meio: 0xA89984,
        comentario: 0x928374,
        verde: 0xA39C51,
        vermelho: 0xC16957,
        amarelo: 0xC19D55,
        azul: 0x8B9284,
        ameixa: 0xAF8486,
        agua: 0x909E78,
        laranja: 0xC3824B,
    };

    // Gruvbox claro: ``bg1``, ``bg2``, ``bg4``, ``fg1``, ``fg0``, ``fg4``, ``fg3``. Os matizes
    // são os "faded" com 45% do ``fg4``.
    pub const GRUVBOX_CLARO: Tinta = Tinta {
        fundo: 0xEBDBB2,
        destaque: 0xD5C4A1,
        linha: 0xA89984,
        selecao: 0xA89984,
        trilho: 0xD5C4A1,
        tinta: 0x3C3836,
        forte: 0x282828,
        apagado: 0x7C6F64,
        meio: 0x665C54,
        comentario: 0x7C6F64,
        verde: 0x7A7235,
        vermelho: 0x8E3230,
        amarelo: 0x9B7338,
        azul: 0x3C6A6F,
        ameixa: 0x86556B,
        agua: 0x5C765D,
        laranja: 0x98522F,
    };

    // Everforest escuro: ``bg0``, ``bg2``, ``bg5``, ``fg``, ``grey1``, ``grey2``, e uma tinta
    // forte um pouco mais clara que o ``fg``, que o tema não tem. Os matizes são os do tema com
    // 25% do ``grey1``.
    pub const EVERFOREST: Tinta = Tinta {
        fundo: 0x2D353B,
        destaque: 0x3D484D,
        linha: 0x56635F,
        selecao: 0x56635F,
        trilho: 0x3D484D,
        tinta: 0xD3C6AA,
        forte: 0xE4DCC8,
        apagado: 0x859289,
        meio: 0x9DA9A0,
        comentario: 0x859289,
        verde: 0x9EB482,
        vermelho: 0xCE8382,
        amarelo: 0xC6B282,
        azul: 0x80B1A8,
        ameixa: 0xC297AB,
        agua: 0x84B490,
        laranja: 0xCE967A,
    };

    // Dracula escuro: o fundo é o ``Background`` e o destaque é o ``Current Line`` da especificação,
    // e os matizes são os do Dracula apagados. As linhas, a linha em foco e a tinta foram feitas
    // no rtc: as linhas um pouco mais claras que o destaque, para se separarem dele, e a linha em
    // foco no tom das linhas da prévia, mais escuro, para o texto apagado se ler por cima dela.
    pub const DRACULA: Tinta = Tinta {
        fundo: 0x282A36,
        destaque: 0x44475A,
        linha: 0x596690,
        selecao: 0x4E597E,
        trilho: 0x44475A,
        tinta: 0xD9D9D6,
        forte: 0xECECE7,
        apagado: 0x79829C,
        meio: 0xA9AEB9,
        comentario: 0x707B9F,
        verde: 0x73C089,
        vermelho: 0xC27678,
        amarelo: 0xBCC090,
        azul: 0xA492C1,
        ameixa: 0xC286AA,
        agua: 0x8EB9C3,
        laranja: 0xC9A27E,
    };

    // Dracula claro, sobre o Alucard (a variante clara do Dracula): o fundo bege dele, escurecido
    // como o do papel, e os matizes dele, escurecidos para ler no fundo mais escuro (perto de
    // 3,9:1). As linhas e a tinta foram feitas no rtc.
    pub const DRACULA_CLARO: Tinta = Tinta {
        fundo: 0xC2BDAB,
        destaque: 0xA8A7B0,
        linha: 0x8C869A,
        selecao: 0x8C869A,
        trilho: 0xB3B1AF,
        tinta: 0x343431,
        forte: 0x1B1B1B,
        apagado: 0x5A566E,
        meio: 0x4B4953,
        comentario: 0x555078,
        verde: 0x316028,
        vermelho: 0x884037,
        amarelo: 0x5F5529,
        azul: 0x5A4C8A,
        ameixa: 0x8D3857,
        agua: 0x285C70,
        laranja: 0x754D2F,
    };

    pub const ORBITAL: Tinta = Tinta {
        fundo: 0x18191A,
        destaque: 0x2C2E2F,
        linha: 0x8A8E8F,
        selecao: 0x3A3D3E,
        trilho: 0x3A3D3E,
        tinta: 0xD2D5D5,
        forte: 0xECEEEE,
        apagado: 0xA3A7A7,
        meio: 0xBCC0C0,
        comentario: 0x868A8A,
        verde: 0xA3B5A1,
        vermelho: 0xCC9A94,
        amarelo: 0xCEBD98,
        azul: 0x9DB0BF,
        ameixa: 0xB7A6BD,
        agua: 0x98B6B3,
        laranja: 0xCFA98C,
    };

    // Everforest claro, contraste suave: ``bg2``, ``bg4``, ``grey0``, ``bg3``, ``fg``, ``grey2``,
    // e dois tons que o tema não tem: uma tinta forte mais escura que o ``fg``, para o papel, e um
    // cinza médio entre o ``fg`` e o ``grey2``, para o que roda. Os matizes são os do tema com 52%
    // de um cinza escuro, porque os do tema claro são vivos demais para o e-ink.
    pub const EVERFOREST_CLARO: Tinta = Tinta {
        fundo: 0xE5DFC5,
        destaque: 0xD8D3BA,
        linha: 0xA6B0A0,
        selecao: 0xA6B0A0,
        trilho: 0xDDD8BE,
        tinta: 0x5C6A72,
        forte: 0x3D474D,
        apagado: 0x829181,
        meio: 0x708089,
        comentario: 0x829181,
        verde: 0x6A7930,
        vermelho: 0x9E5557,
        amarelo: 0x92792F,
        azul: 0x42738E,
        ameixa: 0x925F89,
        agua: 0x407C6B,
        laranja: 0x9C6842,
    };

    #[cfg(test)]
    pub const ESPEC_GRAFITE: [u32; 17] = GRAFITE.espec();
    #[cfg(test)]
    pub const ESPEC_PAPEL: [u32; 17] = PAPEL.espec();
    #[cfg(test)]
    pub const ESPEC_GRUVBOX: [u32; 17] = GRUVBOX.espec();
    #[cfg(test)]
    pub const ESPEC_GRUVBOX_CLARO: [u32; 17] = GRUVBOX_CLARO.espec();
    #[cfg(test)]
    pub const ESPEC_EVERFOREST: [u32; 17] = EVERFOREST.espec();
    #[cfg(test)]
    pub const ESPEC_EVERFOREST_CLARO: [u32; 17] = EVERFOREST_CLARO.espec();
    #[cfg(test)]
    pub const ESPEC_ORBITAL: [u32; 17] = ORBITAL.espec();
    #[cfg(test)]
    pub const ESPEC_DRACULA: [u32; 17] = DRACULA.espec();
    #[cfg(test)]
    pub const ESPEC_DRACULA_CLARO: [u32; 17] = DRACULA_CLARO.espec();
}

/// Os temas na estrutura dos e-ink (os e-ink e o orbital): o nome no ``--fosforo`` e as cores.
const EINK: [(&str, &eink::Tinta); 9] = [
    ("eink-grafite", &eink::GRAFITE),
    ("eink-papel", &eink::PAPEL),
    ("eink-gruvbox", &eink::GRUVBOX),
    ("eink-gruvbox-claro", &eink::GRUVBOX_CLARO),
    ("eink-everforest", &eink::EVERFOREST),
    ("eink-everforest-claro", &eink::EVERFOREST_CLARO),
    ("eink-dracula", &eink::DRACULA),
    ("eink-dracula-claro", &eink::DRACULA_CLARO),
    ("orbital", &eink::ORBITAL),
];

fn tinta(fosforo: &str) -> Option<&'static eink::Tinta> {
    EINK.iter().find(|(nome, _)| *nome == fosforo).map(|(_, t)| *t)
}

impl Paleta {
    /// Se o fundo é claro, como nos temas e-ink ``papel`` e nos claros: pela luminância do
    /// fundo, e não pelo nome do tema. O Mermaid precisa saber disso para escolher o contraste.
    pub fn clara(&self) -> bool {
        match self.fundo {
            Color::Rgb(r, g, b) => 299 * r as u32 + 587 * g as u32 + 114 * b as u32 > 128_000,
            _ => false,
        }
    }
}

/// A primeira é a padrão: é a que vale quando o nome não bate com nenhuma. É também a ordem do
/// seletor do ``F9``: os temas de várias cores antes dos fósforos, e os desenhados no rtc (os e-ink
/// e o orbital) depois dos de fora.
pub const ORDEM_FOSFORO: [&str; 21] = [
    "rats-original",
    "dracula",
    "gruvbox",
    "everforest",
    "catppuccin",
    "kanagawa",
    "osaka",
    "nightfox",
    "material",
    "eink-grafite",
    "eink-papel",
    "eink-gruvbox",
    "eink-gruvbox-claro",
    "eink-everforest",
    "eink-everforest-claro",
    "eink-dracula",
    "eink-dracula-claro",
    "orbital",
    "ambar",
    "laranja",
    "ambar-claro",
];

pub fn paleta(fosforo: &str) -> Paleta {
    if let Some(t) = tinta(fosforo) {
        return t.paleta();
    }
    match fosforo {
        "ambar" => de_fosforo(0xFFB000, 0xFFD58A, 0xB8811E, 0x0F0902, 0x181006, 0x241809, 0x4D3511, 0x33230B),
        "laranja" => de_fosforo(0xFF8A1F, 0xFFBE80, 0xC26A1E, 0x100702, 0x1A0E06, 0x26150A, 0x523015, 0x361E0C),
        "ambar-claro" => de_fosforo(0xFFC966, 0xFFE6B8, 0xC29C55, 0x110D07, 0x1B150C, 0x261E12, 0x524227, 0x372C1A),
        "gruvbox" => gruvbox::PALETA,
        "everforest" => everforest::PALETA,
        "catppuccin" => catppuccin::PALETA,
        "kanagawa" => kanagawa::PALETA,
        "osaka" => osaka::PALETA,
        "nightfox" => nightfox::PALETA,
        "material" => material::PALETA,
        "dracula" => dracula::PALETA,
        _ => rats::paleta().unwrap_or(dracula::PALETA),
    }
}

/// Os matizes de um tema de várias cores. Os fósforos, que são de uma cor só, não têm.
pub fn matizes(fosforo: &str) -> Option<Matizes> {
    if let Some(t) = tinta(fosforo) {
        return Some(t.matizes());
    }
    match fosforo {
        "ambar" | "laranja" | "ambar-claro" => None,
        "gruvbox" => Some(gruvbox::MATIZES),
        "everforest" => Some(everforest::MATIZES),
        "catppuccin" => Some(catppuccin::MATIZES),
        "kanagawa" => Some(kanagawa::MATIZES),
        "osaka" => Some(osaka::MATIZES),
        "nightfox" => Some(nightfox::MATIZES),
        "material" => Some(material::MATIZES),
        "dracula" => Some(dracula::MATIZES),
        _ => Some(rats::matizes().unwrap_or(dracula::MATIZES)),
    }
}

/// A cor da marca de um environment do app do Claude no cabeçalho do grupo, pelo nome da cor
/// no app, nos matizes do tema. Nos fósforos, que são de uma cor só, vale o realce. Uma cor que
/// o rtc não conhece também fica com o realce.
pub fn cor_environment(fosforo: &str, cor: &str) -> Color {
    cor_environment_de(&paleta(fosforo), matizes(fosforo).as_ref(), cor)
}

/// O ``cor_environment`` de um tema qualquer, também o de um arquivo (``crate::temas``).
pub fn cor_environment_de(p: &Paleta, m: Option<&Matizes>, cor: &str) -> Color {
    let Some(m) = m else { return p.brilho };
    match cor {
        "red" => m.vermelho,
        "orange" => m.laranja,
        "yellow" => m.amarelo,
        "green" => m.verde,
        "blue" => m.azul,
        "cyan" | "teal" => m.ciano,
        "pink" => m.rosa,
        "purple" | "violet" => m.roxo,
        "gray" | "grey" => m.cinza,
        _ => p.brilho,
    }
}

/// As cores do terminal embutido além das da ``Paleta``.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoresTerminal {
    /// As 16 cores ANSI (preto, vermelho… branco, e as 8 claras).
    pub ansi: [Color; 16],
    /// Fósforo de uma cor só: o terminal leva as cores dos programas para tons dele.
    pub monocromatica: bool,
}

/// As cores ANSI de um tema, tiradas dos matizes dele: assim elas também são da especificação do
/// tema, sem uma lista à parte. O preto é o fundo escuro dos painéis, o preto claro é o texto
/// apagado (no Dracula, os dois são os da especificação ANSI), e as claras repetem as normais. Um
/// tema sem azul (o Dracula) põe o azul no roxo, como o terminal do próprio Dracula. Nos fósforos,
/// as 16 caem nos tons do fósforo, como num monitor de uma cor só.
///
/// Nos e-ink, os painéis têm o fundo da conversa, e o preto vai no cinza de destaque. Num fundo
/// claro, o preto e o branco trocam de lado, como num terminal claro: o preto é a tinta forte, e o
/// branco, a cor das linhas, um cinza médio. Assim o texto preto se lê no papel, e o branco
/// aparece tanto no papel quanto sobre um fundo de cor (o de um ``dialog``).
pub fn cores_terminal(fosforo: &str) -> CoresTerminal {
    cores_terminal_de(&paleta(fosforo), matizes(fosforo).as_ref())
}

/// O ``cores_terminal`` de um tema qualquer, também o de um arquivo (``crate::temas``).
pub fn cores_terminal_de(p: &Paleta, m: Option<&Matizes>) -> CoresTerminal {
    let Some(m) = m else {
        let (escuro, apagado, fg, brilho) = (p.superficie2, p.apagado, p.fg, p.brilho);
        let ansi = [escuro, fg, fg, fg, fg, fg, fg, fg, apagado, brilho, brilho, brilho, brilho, brilho, brilho, brilho];
        return CoresTerminal { ansi, monocromatica: true };
    };
    let azul = if m.azul == m.ciano { m.roxo } else { m.azul };
    let (preto, branco) = if p.clara() {
        (p.brilho, p.linha)
    } else if p.superficie == p.fundo {
        (p.superficie2, p.fg)
    } else {
        (p.superficie, p.fg)
    };
    let normais = [preto, m.vermelho, m.verde, m.amarelo, azul, m.rosa, m.ciano, branco];
    let mut ansi = [p.fg; 16];
    ansi[..8].copy_from_slice(&normais);
    ansi[8..].copy_from_slice(&normais);
    ansi[8] = p.apagado;
    CoresTerminal { ansi, monocromatica: false }
}

pub fn nome_fosforo(fosforo: &str) -> &'static str {
    match fosforo {
        "laranja" => "Laranja",
        "ambar" => "Âmbar",
        "ambar-claro" => "Âmbar claro",
        "gruvbox" => "Gruvbox",
        "everforest" => "Everforest",
        "catppuccin" => "Catppuccin Mocha",
        "kanagawa" => "Kanagawa Wave",
        "osaka" => "Solarized Osaka",
        "nightfox" => "Nightfox",
        "material" => "Material Oceanic",
        "eink-grafite" => "E-ink grafite",
        "eink-papel" => "E-ink papel",
        "eink-gruvbox" => "E-ink Gruvbox",
        "eink-gruvbox-claro" => "E-ink Gruvbox claro",
        "eink-everforest" => "E-ink Everforest",
        "eink-everforest-claro" => "E-ink Everforest claro",
        "eink-dracula" => "E-ink Dracula",
        "eink-dracula-claro" => "E-ink Dracula claro",
        "orbital" => "Orbital",
        "dracula" => "Dracula",
        _ => "rats Original",
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    const FOSFOROS: [&str; 3] = ["ambar", "laranja", "ambar-claro"];

    /// Os temas de várias cores, com as cores da especificação de cada um.
    const TEMAS: [(&str, &[u32]); 17] = [
        ("dracula", dracula::ESPEC),
        ("gruvbox", gruvbox::ESPEC),
        ("everforest", everforest::ESPEC),
        ("catppuccin", catppuccin::ESPEC),
        ("kanagawa", kanagawa::ESPEC),
        ("osaka", osaka::ESPEC),
        ("nightfox", nightfox::ESPEC),
        ("material", material::ESPEC),
        ("eink-grafite", &eink::ESPEC_GRAFITE),
        ("eink-papel", &eink::ESPEC_PAPEL),
        ("eink-gruvbox", &eink::ESPEC_GRUVBOX),
        ("eink-gruvbox-claro", &eink::ESPEC_GRUVBOX_CLARO),
        ("eink-everforest", &eink::ESPEC_EVERFOREST),
        ("eink-everforest-claro", &eink::ESPEC_EVERFOREST_CLARO),
        ("eink-dracula", &eink::ESPEC_DRACULA),
        ("eink-dracula-claro", &eink::ESPEC_DRACULA_CLARO),
        ("orbital", &eink::ESPEC_ORBITAL),
    ];

    /// Todas as cores de um tema de várias cores: as da paleta e as dos matizes.
    fn todas(f: &str) -> [Color; 38] {
        let (p, m) = (paleta(f), matizes(f).unwrap());
        [
            p.fg, p.brilho, p.apagado, p.fundo, p.superficie, p.superficie2, p.linha, p.selecao, p.trilho, p.escuro, p.sucesso, p.erro, p.aviso, p.info, p.acento,
            p.andamento, p.mais, p.menos, p.negrito, p.italico, p.link, p.citacao, p.marcador, p.sintaxe_chave, p.sintaxe_cadeia, p.sintaxe_numero,
            p.sintaxe_comentario, p.sintaxe_funcao, p.sintaxe_tipo, m.vermelho, m.laranja, m.amarelo, m.verde, m.azul, m.ciano, m.rosa, m.roxo, m.cinza,
        ]
    }

    #[test]
    fn paleta_e_nome_pelo_tema() {
        assert_eq!(ORDEM_FOSFORO[0], "rats-original");
        assert_eq!(paleta("rats-original").fundo, Color::Rgb(0x28, 0x21, 0x1C));
        assert_eq!(nome_fosforo("rats-original"), "rats Original");
        assert_eq!(paleta("ambar").fg, Color::Rgb(0xFF, 0xB0, 0x00));
        assert_eq!(paleta("dracula").fundo, Color::Rgb(0x28, 0x2A, 0x36));
        assert_eq!(paleta("gruvbox").fundo, Color::Rgb(0x28, 0x28, 0x28));
        assert_eq!(paleta("xyz"), paleta("rats-original"));
        assert_eq!(nome_fosforo("dracula"), "Dracula");
        assert_eq!(nome_fosforo("osaka"), "Solarized Osaka");
        assert_eq!(nome_fosforo("eink-papel"), "E-ink papel");
        assert_eq!(paleta("eink-papel").fundo, Color::Rgb(0xC9, 0xC7, 0xC0));
        assert_eq!((paleta("orbital").fundo, nome_fosforo("orbital")), (Color::Rgb(0x18, 0x19, 0x1A), "Orbital"));
        // No orbital e no e-ink Dracula, a linha em foco tem um fundo próprio; nos outros, é a
        // própria linha.
        assert_eq!(paleta("orbital").selecao, Color::Rgb(0x3A, 0x3D, 0x3E));
        assert_eq!(paleta("eink-dracula").selecao, Color::Rgb(0x4E, 0x59, 0x7E));
        for f in ORDEM_FOSFORO.iter().filter(|f| !["orbital", "eink-dracula"].contains(*f)) {
            assert_eq!(paleta(f).selecao, paleta(f).linha, "{f}");
        }
    }

    /// Os e-ink claros têm o fundo claro, e os escuros e os outros temas, o escuro.
    #[test]
    fn fundo_claro_so_nos_claros() {
        for f in ORDEM_FOSFORO {
            let clara = matches!(f, "eink-papel" | "eink-gruvbox-claro" | "eink-everforest-claro" | "eink-dracula-claro");
            assert_eq!(paleta(f).clara(), clara, "{f}");
        }
    }

    /// Nos e-ink há uma superfície só: os painéis e as barras ficam no fundo da conversa, e o
    /// cinza de destaque é a única cor de fundo a mais.
    #[test]
    fn eink_numa_superficie_so() {
        for (f, _) in EINK {
            let p = paleta(f);
            assert_eq!((p.superficie, p.escuro), (p.fundo, p.fundo), "{f}");
            assert_ne!(p.superficie2, p.fundo, "{f}");
        }
    }

    /// Todo nome da ordem tem paleta e nome próprios, e só o Dracula cai no padrão.
    #[test]
    fn todo_tema_tem_paleta_e_nome() {
        assert_eq!(ORDEM_FOSFORO.len(), 1 + TEMAS.len() + FOSFOROS.len());
        for f in ORDEM_FOSFORO {
            assert!(f == "rats-original" || TEMAS.iter().any(|(t, _)| *t == f) || FOSFOROS.contains(&f), "{f}");
            if f != "rats-original" {
                assert_ne!(paleta(f), paleta("rats-original"), "{f}");
                assert_ne!(nome_fosforo(f), "rats Original", "{f}");
            }
        }
    }

    #[test]
    fn cor_do_environment_nos_matizes_do_tema() {
        assert_eq!(cor_environment("dracula", "orange"), Color::Rgb(0xFF, 0xB8, 0x6C));
        assert_eq!(cor_environment("dracula", "blue"), Color::Rgb(0x8B, 0xE9, 0xFD));
        assert_eq!(cor_environment("gruvbox", "orange"), Color::Rgb(0xFE, 0x80, 0x19));
        assert_eq!(cor_environment("catppuccin", "blue"), Color::Rgb(0x89, 0xB4, 0xFA));
        assert_eq!(cor_environment("dracula", "roxo-esquisito"), paleta("dracula").brilho);
        assert_eq!(cor_environment("nightfox", "roxo-esquisito"), paleta("nightfox").brilho);
        for f in FOSFOROS {
            assert_eq!(cor_environment(f, "orange"), paleta(f).brilho, "{f}");
        }
    }

    /// A linha em foco pinta o fundo com a ``selecao`` e escreve com o ``apagado`` e o ``brilho``,
    /// e os cartões desenham a borda (``linha``) sobre a ``superficie2``: nenhum par pode ser igual.
    #[test]
    fn cores_que_se_sobrepoem_sao_diferentes() {
        for f in ORDEM_FOSFORO {
            let p = paleta(f);
            assert_ne!(p.selecao, p.apagado, "{f}");
            assert_ne!(p.selecao, p.brilho, "{f}");
            assert_ne!(p.selecao, p.fg, "{f}");
            assert_ne!(p.linha, p.superficie2, "{f}");
            assert_ne!(p.linha, p.superficie, "{f}");
            assert_ne!(p.fg, p.fundo, "{f}");
            // Os painéis e os cartões resolvidos (``superficie``) se separam da conversa, menos
            // nos e-ink, que têm uma superfície só, e as teclas do rodapé (``superficie2``) da
            // barra de status (``escuro``).
            if tinta(f).is_none() {
                assert_ne!(p.superficie, p.fundo, "{f}");
            }
            assert_ne!(p.superficie2, p.escuro, "{f}");
            // Os chips de papel escrevem com o ``fundo`` sobre a cor do papel.
            for c in [p.sucesso, p.erro, p.aviso, p.info, p.acento, p.brilho] {
                assert_ne!(c, p.fundo, "{f}");
            }
        }
    }

    /// Toda cor de um tema de várias cores, de base, de papel ou de matiz, sai da especificação
    /// dele, e os papéis não são todos a mesma cor: é isso que tira o tema do monocromático.
    /// O rats Original só usa as 26 cores oficiais do ``rats-theme``.
    #[test]
    fn rats_original_so_com_as_cores_oficiais() {
        assert!(rats::paleta().is_some() && rats::matizes().is_some(), "a rats-theme tem todos os nomes que o rtc usa");
        let espec = rats::espec();
        assert_eq!(espec.len(), 26);
        for c in todas("rats-original") {
            assert!(espec.contains(&c), "rats-original: {c:?}");
        }
    }

    #[test]
    fn so_com_cores_da_especificacao() {
        for (f, espec) in TEMAS {
            let p = paleta(f);
            for c in todas(f) {
                assert!(espec.iter().any(|s| rgb(*s) == c), "{f}: {c:?}");
            }
            let papeis = [p.sucesso, p.erro, p.aviso, p.info, p.acento, p.andamento, p.brilho];
            for (i, a) in papeis.iter().enumerate() {
                assert!(papeis[i + 1..].iter().all(|b| b != a), "{f}: {a:?}");
            }
        }
    }

    /// Nenhuma cor da especificação fica sobrando: a lista é a das cores que o tema usa.
    #[test]
    fn especificacao_sem_cor_sobrando() {
        for (f, espec) in TEMAS {
            let todas = todas(f);
            for s in espec {
                assert!(todas.contains(&rgb(*s)), "{f}: #{s:06X}");
            }
        }
    }

    /// As cores ANSI do terminal: em todo tema, o preto não é o fundo do terminal (o texto preto
    /// ainda aparece), e nos de várias cores vermelho, verde e azul são cores diferentes. Num fundo
    /// claro, o preto é escuro e o branco é claro, para os dois se lerem.
    #[test]
    fn cores_do_terminal_em_todo_tema() {
        for f in ORDEM_FOSFORO {
            let (p, t) = (paleta(f), cores_terminal(f));
            assert_ne!(t.ansi[0], p.fundo, "{f}");
            assert_eq!(t.monocromatica, matizes(f).is_none(), "{f}");
            if !t.monocromatica {
                assert!(t.ansi[1] != t.ansi[2] && t.ansi[2] != t.ansi[4] && t.ansi[1] != t.ansi[4], "{f}");
            }
            // O preto claro é o texto apagado (as sugestões do ``fish``, o que um programa esmaece).
            assert_eq!(t.ansi[8], p.apagado, "{f}");
            if p.clara() {
                let luz = |c: Color| Paleta { fundo: c, ..p }.clara();
                assert!(!luz(t.ansi[0]) && luz(t.ansi[7]) && luz(t.ansi[15]), "{f}");
            }
        }
    }
}
