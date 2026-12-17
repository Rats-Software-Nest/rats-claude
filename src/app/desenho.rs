//! A tela: cabeçalho, sessões, conversa e prompt, painel lateral, rodapé, avisos e a ajuda.

use rats_claude::ajuda::{RODAPE, SECOES};
use rats_claude::imagens::{NaTela, faixa_intacta};
use rats_claude::modelo::{LIMITES_FIXOS, SESSOES_POR_GRUPO, casa_busca, visiveis_no_grupo, fmt_duracao, fmt_mil, fmt_renova, nome_esforco, nome_limite, tipo_tarefa};
use rats_claude::tema::Paleta;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Sparkline};
use unicode_segmentation::UnicodeSegmentation;

use super::texto::{ajustar, cortar, cortar_spans, envolver, largura, largura_spans, limpo, span};
use super::{Alvo, App, Foco, ItemMenu, ModoMenu, Sev};
use crate::agente::{VERSAO, nome_modo};

pub const QUADROS: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const LARGURA_SESSOES: u16 = 36;
const LARGURA_LATERAL: u16 = 32;

fn st(c: ratatui::style::Color) -> Style {
    Style::default().fg(c)
}

fn bloco<'a>(titulo: &str, borda: Style, titulo_estilo: Style, fundo: Style) -> Block<'a> {
    let mut b = Block::bordered().border_type(BorderType::Rounded).border_style(borda).style(fundo);
    if !titulo.is_empty() {
        b = b.title(Line::from(Span::styled(format!(" {} ", limpo(titulo)), titulo_estilo)));
    }
    b
}

fn linhas_em(f: &mut Frame, area: Rect, linhas: Vec<Line<'static>>) {
    f.render_widget(Paragraph::new(linhas), area);
}

// --------------------------------------------------------------------------- lista de sessões

pub enum Fileira {
    Nova,
    /// A pesquisa, logo abaixo de nova sessão.
    Busca,
    /// O cabeçalho do projeto da entrada ``i`` (a primeira do grupo).
    Grupo(usize),
    Sessao(usize),
    /// No fim do grupo da entrada ``i`` (a primeira dele), a linha que mostra as sessões que o
    /// corte escondeu (``escondidas`` delas, ``interrompida`` se alguma está) ou, com o grupo
    /// inteiro, a que volta a cortar (``escondidas`` 0).
    Mais { i: usize, escondidas: usize, interrompida: bool },
    Vazia,
}

impl Fileira {
    pub fn chave(&self, app: &App) -> String {
        match self {
            Fileira::Nova => "+".into(),
            Fileira::Busca => "?".into(),
            Fileira::Grupo(i) => format!("#{}", app.entradas[*i].projeto),
            Fileira::Sessao(i) => app.entradas[*i].chave.clone(),
            Fileira::Mais { i, .. } => format!("*{}", app.entradas[*i].projeto),
            Fileira::Vazia => "-".into(),
        }
    }

    pub fn escolhivel(&self) -> bool {
        !matches!(self, Fileira::Vazia)
    }
}

/// A forma da lista: a linha de nova sessão, a pesquisa, um cabeçalho por projeto e as sessões
/// (nenhuma nos grupos recolhidos). Cada grupo mostra as sessões em execução, a da tela e as mais
/// recentes até [`SESSOES_POR_GRUPO`] (as abertas no app com processo contam como a da tela), e uma linha no fim para ver as outras; com o grupo inteiro
/// (``grupos_inteiros``), todas, e a linha para voltar a cortar. Com pesquisa, só as sessões que
/// casam, todas, com os grupos abertos, e só os cabeçalhos dos grupos delas.
pub fn fileiras(app: &App) -> Vec<Fileira> {
    let mut v = vec![Fileira::Nova, Fileira::Busca];
    let busca = app.busca.texto.trim();
    // Estar aberta no app sem processo vivo (reaberta ao iniciar, ou aberta só para ler) não
    // segura lugar no grupo, a não ser a da tela: ela é uma sessão parada como as do disco. O
    // processo pode ser o daqui ou o de outro terminal, que está no registro mesmo com um status
    // que a lista não conhece.
    let abertas: Vec<String> = app
        .sessoes
        .iter()
        .filter(|s| s.tem_processo() || s.chave == app.ativa || s.session_id.as_ref().is_some_and(|id| app.registro.contains_key(id)))
        .map(|s| s.session_id.clone().unwrap_or_else(|| s.chave.clone()))
        .collect();
    // Os grupos são trechos seguidos de ``entradas``: cada um começa na entrada com ``grupo``.
    let mut inicios: Vec<usize> = app.entradas.iter().enumerate().filter(|(_, e)| !e.grupo.is_empty()).map(|(i, _)| i).collect();
    if inicios.first() != Some(&0) && !app.entradas.is_empty() {
        inicios.insert(0, 0);
    }
    for (k, &ini) in inicios.iter().enumerate() {
        let fim = inicios.get(k + 1).copied().unwrap_or(app.entradas.len());
        let membros = &app.entradas[ini..fim];
        if !busca.is_empty() {
            let achadas: Vec<usize> = (ini..fim).filter(|&i| casa_busca(&app.entradas[i], busca)).collect();
            if !achadas.is_empty() {
                v.push(Fileira::Grupo(ini));
                v.extend(achadas.into_iter().map(Fileira::Sessao));
            }
            continue;
        }
        v.push(Fileira::Grupo(ini));
        if app.recolhido(&membros[0].projeto) {
            continue;
        }
        let visiveis = visiveis_no_grupo(membros, &abertas, SESSOES_POR_GRUPO);
        let escondidas = visiveis.iter().filter(|x| !**x).count();
        if escondidas == 0 {
            v.extend((ini..fim).map(Fileira::Sessao));
        } else if app.grupos_inteiros.contains(&membros[0].projeto) {
            v.extend((ini..fim).map(Fileira::Sessao));
            v.push(Fileira::Mais { i: ini, escondidas: 0, interrompida: false });
        } else {
            v.extend((ini..fim).filter(|&i| visiveis[i - ini]).map(Fileira::Sessao));
            let interrompida = membros.iter().zip(&visiveis).any(|(e, vis)| !vis && e.estado.as_deref() == Some("interrompida"));
            v.push(Fileira::Mais { i: ini, escondidas, interrompida });
        }
    }
    if v.len() == 2 {
        v.push(Fileira::Vazia);
    }
    v
}

pub fn icone_estado(estado: Option<&str>, quadro: u64) -> &'static str {
    match estado {
        Some("processando") => QUADROS[(quadro as usize) % QUADROS.len()],
        Some("terminou") => "✓",
        Some("esperando") => "!",
        Some("interrompida") => "↯",
        _ => " ",
    }
}

/// A cor do ícone de estado de uma sessão: verde quando terminou, laranja quando espera você,
/// vermelho quando o processo morreu no meio do trabalho e amarelo enquanto roda.
fn cor_estado(estado: Option<&str>, p: &Paleta) -> ratatui::style::Color {
    match estado {
        Some("terminou") => p.sucesso,
        Some("esperando") => p.aviso,
        Some("interrompida") => p.erro,
        _ => p.andamento,
    }
}

fn painel_sessoes(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let foco = matches!(app.foco, Foco::Sessoes | Foco::Busca);
    let (borda, titulo) = if foco { (st(p.acento), st(p.acento)) } else { (st(p.linha), st(p.apagado)) };
    let b = bloco("SESSÕES", borda, titulo.add_modifier(Modifier::BOLD), Style::default().bg(p.superficie));
    let dentro = b.inner(area);
    f.render_widget(b, area);
    if dentro.height < 6 || dentro.width < 6 {
        return;
    }
    let [lista, rodape] = Layout::vertical([Constraint::Min(1), Constraint::Length(5)]).areas(dentro);
    app.area_lista = lista;
    let w = lista.width as usize;
    let ativa = app.chave_ativa_na_lista();
    let linhas_lista = fileiras(app);
    if !linhas_lista.iter().any(|l| l.escolhivel() && l.chave(app) == app.lista_destaque) {
        // A sessão destacada que o corte escondeu (outra sessão a empurrou para baixo, ou a pesquisa
        // acabou) deixa o destaque na linha de ver todas do grupo dela, sem sair do grupo. Senão, a
        // sessão aberta, ou o cabeçalho do grupo dela quando ele está recolhido.
        let ver_todas = app.entradas.iter().find(|e| e.chave == app.lista_destaque).map(|e| format!("*{}", e.projeto));
        let grupo_ativa = ativa.as_ref().and_then(|a| app.entradas.iter().find(|e| e.chave == *a)).map(|e| format!("#{}", e.projeto));
        app.lista_destaque = [ver_todas, ativa.clone(), grupo_ativa]
            .into_iter()
            .flatten()
            .find(|a| linhas_lista.iter().any(|l| l.chave(app) == *a))
            .unwrap_or_else(|| "+".into());
    }

    // Cada fileira vira um bloco de linhas.
    // Cada bloco leva, num cabeçalho de grupo, o projeto do ``+`` (a linha 1 do bloco).
    let mut blocos: Vec<(String, Vec<Line<'static>>, Option<String>)> = vec![];
    for fil in &linhas_lista {
        let mut mais = None;
        let chave = fil.chave(app);
        let destacada = chave == app.lista_destaque;
        let eh_ativa = Some(&chave) == ativa.as_ref() || (matches!(fil, Fileira::Nova) && !app.entradas.iter().any(|e| Some(&e.chave) == ativa.as_ref()));
        let fundo = if destacada && foco {
            Style::default().bg(p.selecao)
        } else if destacada || eh_ativa {
            Style::default().bg(p.superficie2)
        } else {
            Style::default().bg(p.superficie)
        };
        let linha = |spans: Vec<Span<'static>>| {
            let mut v = vec![Span::styled(" ", fundo)];
            v.extend(spans.into_iter().map(|s| Span::styled(s.content, fundo.patch(s.style))));
            let v = cortar_spans(v, w);
            super::texto::preencher(v, w, fundo)
        };
        let mut ls = vec![];
        match fil {
            Fileira::Nova => {
                ls.push(linha(vec![Span::styled("+ nova sessão", st(p.sucesso))]));
            }
            Fileira::Busca => {
                // Com o foco nela, o texto com o cursor, como no prompt; sem texto, a dica.
                let texto = &app.busca;
                let mut v = vec![Span::styled("/ ", st(p.apagado))];
                if app.foco == Foco::Busca {
                    let (antes, depois) = texto.texto.split_at(texto.cursor.min(texto.texto.len()));
                    let mut resto = depois.chars();
                    let sob = resto.next().map(String::from).unwrap_or_else(|| " ".into());
                    v.push(span(antes, st(p.fg)));
                    v.push(Span::styled(sob, Style::default().bg(p.fg).fg(p.fundo)));
                    v.push(span(resto.as_str(), st(p.fg)));
                } else if texto.vazio() {
                    v.push(Span::styled("pesquisar", st(p.apagado).add_modifier(Modifier::ITALIC)));
                } else {
                    v.push(span(&texto.texto, st(p.info)));
                }
                ls.push(linha(v));
            }
            Fileira::Grupo(i) => {
                let e = &app.entradas[*i];
                let recolhido = app.recolhido(&e.projeto) && !app.filtrando();
                let mut v = vec![Span::styled(if recolhido { "› " } else { "⌄ " }, st(p.apagado))];
                // O grupo de um environment do app do Claude leva a marca na cor dele, como no app.
                if !e.environment.is_empty() {
                    v.push(Span::styled("● ", st(rats_claude::tema::cor_environment_de(&app.paleta, app.matizes.as_ref(), &e.cor))));
                }
                v.push(Span::styled(e.grupo.clone(), st(p.fg).add_modifier(Modifier::BOLD)));
                if recolhido {
                    // Recolhido, o grupo ainda mostra quantas sessões tem e se alguma pede atenção.
                    let membros: Vec<&_> = app.entradas.iter().filter(|x| x.projeto == e.projeto).collect();
                    v.push(Span::styled(format!(" · {}", membros.len()), st(p.apagado)));
                    let estado = ["esperando", "processando", "interrompida"]
                        .into_iter()
                        .find(|s| membros.iter().any(|m| m.estado.as_deref() == Some(*s)));
                    if let Some(s) = estado {
                        v.push(Span::raw(" "));
                        v.push(Span::styled(icone_estado(Some(s), app.quadro), st(cor_estado(Some(s), &p)).add_modifier(Modifier::BOLD)));
                    }
                }
                // O ``+`` no fim da linha abre uma sessão nova na pasta do projeto.
                let pasta = app.pasta_do_projeto(&chave);
                if pasta.is_some() && w > 12 {
                    let util = w - 4;
                    let mut v = cortar_spans(v, util);
                    let resto = util.saturating_sub(largura_spans(&v));
                    v.push(Span::raw(" ".repeat(resto)));
                    let estilo_mais = if destacada { st(p.sucesso).add_modifier(Modifier::BOLD) } else { st(p.apagado) };
                    v.push(Span::styled(" + ", estilo_mais));
                    mais = pasta;
                    ls.push(Line::default());
                    ls.push(linha(v));
                } else {
                    ls.push(Line::default());
                    ls.push(linha(v));
                }
            }
            Fileira::Mais { escondidas, interrompida, .. } => {
                // Com o corte, quantas ficaram de fora e a ``↯`` se uma delas foi interrompida (as
                // em execução nunca ficam de fora); com o grupo inteiro, a volta.
                let mut v = vec![];
                if *escondidas > 0 {
                    let palavra = if *escondidas == 1 { "sessão" } else { "sessões" };
                    v.push(Span::styled(format!("… mais {escondidas} {palavra}"), st(p.info)));
                    if *interrompida {
                        v.push(Span::raw(" "));
                        v.push(Span::styled(icone_estado(Some("interrompida"), app.quadro), st(p.erro).add_modifier(Modifier::BOLD)));
                    }
                } else {
                    v.push(Span::styled("‹ mostrar menos", st(p.info)));
                }
                ls.push(linha(v));
                ls.push(Line::from(Span::styled(" ".repeat(w), fundo)));
            }
            Fileira::Vazia => {
                let aviso = if app.filtrando() { " nenhuma sessão encontrada" } else { " nenhuma sessão nesta pasta" };
                ls.push(Line::default());
                ls.push(Line::from(Span::styled(aviso, st(p.apagado))));
            }
            Fileira::Sessao(i) => {
                let e = &app.entradas[*i];
                let icone = icone_estado(e.estado.as_deref(), app.quadro);
                let estilo_icone = match e.estado.as_deref() {
                    Some("esperando") => Style::default().bg(p.aviso).fg(p.fundo).add_modifier(Modifier::BOLD),
                    outro => st(cor_estado(outro, &p)).add_modifier(Modifier::BOLD),
                };
                let titulo_estilo = if eh_ativa {
                    st(p.brilho).add_modifier(Modifier::BOLD)
                } else if e.sem_nome {
                    st(p.apagado).add_modifier(Modifier::ITALIC)
                } else {
                    st(p.fg)
                };
                let util = w.saturating_sub(4).max(4);
                let titulo: Vec<Vec<Span<'static>>> = envolver(&[span(&e.titulo, titulo_estilo)], util).into_iter().take(2).collect();
                let meta: Vec<Vec<Span<'static>>> = envolver(&[span(&e.meta, st(p.apagado))], util).into_iter().take(2).collect();
                for (k, l) in titulo.into_iter().chain(meta).enumerate() {
                    let mut v = if k == 0 { vec![Span::styled(icone, estilo_icone), Span::raw(" ")] } else { vec![Span::raw("  ")] };
                    v.extend(l);
                    ls.push(linha(v));
                }
                ls.push(Line::from(Span::styled(" ".repeat(w), fundo)));
            }
        }
        blocos.push((chave, ls, mais));
    }
    // Rolagem: o destaque fica visível.
    let altura = lista.height as usize;
    let mut inicio = 0;
    let mut posicoes = vec![];
    for (chave, ls, mais) in &blocos {
        posicoes.push((chave.clone(), inicio, ls.len(), mais.clone()));
        inicio += ls.len();
    }
    let total = inicio;
    if !app.lista_fixa {
        if let Some((_, ini, n, _)) = posicoes.iter().find(|(c, ..)| *c == app.lista_destaque) {
            if *ini < app.lista_rolagem {
                app.lista_rolagem = *ini;
            } else if ini + n > app.lista_rolagem + altura {
                app.lista_rolagem = (ini + n).saturating_sub(altura);
            }
        }
    }
    app.lista_rolagem = app.lista_rolagem.min(total.saturating_sub(altura));
    let todas: Vec<Line<'static>> = blocos.into_iter().flat_map(|(_, ls, _)| ls).collect();
    let fim = (app.lista_rolagem + altura).min(todas.len());
    linhas_em(f, lista, todas[app.lista_rolagem.min(fim)..fim].to_vec());
    for (chave, ini, n, mais) in posicoes {
        if chave == "-" {
            continue;
        }
        let topo = ini as i64 - app.lista_rolagem as i64;
        let fim_bloco = topo + n as i64;
        let (a, b) = (topo.max(0), fim_bloco.min(altura as i64));
        if b > a {
            let r = Rect::new(lista.x, lista.y + a as u16, lista.width, (b - a) as u16);
            app.alvos.push((r, Alvo::Fileira(chave)));
        }
        // Os alvos de depois ganham: o ``+`` vence o resto do cabeçalho.
        let y = topo + 1;
        if let Some(pasta) = mais
            && y >= 0 && y < altura as i64 {
                let r = Rect::new(lista.x + lista.width.saturating_sub(3), lista.y + y as u16, 3, 1);
                app.alvos.push((r, Alvo::NovaNoProjeto(pasta)));
            }
    }
    let rodape_linhas = vec![
        Line::from(Span::styled("─".repeat(rodape.width as usize), st(p.linha))),
        Line::from(vec![
            Span::raw(" "),
            Span::styled("✓", st(p.sucesso)),
            Span::styled(" terminou · ", st(p.apagado)),
            Span::styled("!", st(p.aviso)),
            Span::styled(" espera você", st(p.apagado)),
        ]),
        Line::from(vec![Span::raw(" "), Span::styled("↯", st(p.erro)), Span::styled(" interrompida", st(p.apagado))]),
        Line::from(vec![Span::raw(" "), Span::styled("enter abre ou recolhe", st(p.apagado))]),
        Line::from(vec![Span::raw(" "), Span::styled("+ sessão nova no projeto", st(p.apagado))]),
    ];
    linhas_em(f, rodape, rodape_linhas);
}

// --------------------------------------------------------------------------- centro

fn linha_pensando(app: &App) -> Option<String> {
    let s = app.ativa()?;
    let esperando = s.esperando();
    let fundo = s.fundo.len();
    if s.inicio_turno.is_none() && fundo == 0 && !esperando {
        return None;
    }
    if esperando {
        return Some("! esperando você responder o pedido acima".into());
    }
    let roda = QUADROS[(app.quadro as usize) % QUADROS.len()];
    let mut partes: Vec<String> = vec![];
    if let Some(inicio) = s.inicio_turno {
        partes.push(format!("{roda} pensando"));
        partes.push(format!("{}s", inicio.elapsed().as_secs()));
        if s.tokens_turno > 0 {
            partes.push(format!("{} tokens", fmt_mil(s.tokens_turno)));
        }
    }
    if fundo > 0 {
        if partes.is_empty() {
            partes.push(roda.to_string());
        }
        partes.push(format!("{fundo} {} em segundo plano", if fundo == 1 { "tarefa" } else { "tarefas" }));
    }
    let mut t = partes.join(" · ");
    if s.inicio_turno.is_some() {
        t.push_str("   esc interrompe");
    }
    Some(t)
}

fn altura_menu(app: &App) -> u16 {
    if app.menu.aberto() { app.menu.itens.len().min(12) as u16 + 2 } else { 0 }
}

fn altura_seletor(app: &App) -> u16 {
    if !app.seletor.aberto {
        return 0;
    }
    // bordas + topo + branco + opções + branco + esforço + dica
    2 + 1 + 1 + app.seletor.modelos.len().min(12) as u16 + 1 + 1 + 2
}

/// As linhas fixas do seletor de pasta: topo, filtro, branco, a linha do environment novo,
/// branco e dica.
const FIXAS_PASTAS: usize = 6;

/// As linhas de dentro da caixa do environment novo: topo, branco, os três campos, branco e dica.
const LINHAS_ENV: u16 = 7;

fn altura_pastas(app: &App) -> u16 {
    if !app.pastas_visivel() {
        return 0;
    }
    if app.pastas.env.is_some() {
        return 2 + LINHAS_ENV;
    }
    // bordas + topo + filtro + branco + pastas (ou o aviso de nenhuma) + environment novo + branco + dica
    2 + 1 + 1 + 1 + app.pastas.itens.len().clamp(1, rats_claude::pastas::LIMITE) as u16 + 1 + 1 + 1
}

/// O campo de texto de uma linha, com o cursor quando ``focado``.
fn campo_de_texto(e: &super::editor::Editor, focado: bool, p: &Paleta) -> Vec<Span<'static>> {
    if !focado {
        return vec![span(&e.texto, st(p.fg))];
    }
    let (antes, depois) = e.texto.split_at(e.cursor.min(e.texto.len()));
    let mut cursor = depois.chars();
    let sob = cursor.next().map(String::from).unwrap_or_else(|| " ".into());
    vec![span(antes, st(p.fg)), Span::styled(sob, Style::default().bg(p.fg).fg(p.fundo)), span(cursor.as_str(), st(p.fg))]
}

fn desenhar_pastas(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let fundo = Style::default().bg(p.superficie2);
    let b = bloco("", st(p.brilho), Style::default(), fundo);
    let dentro = b.inner(area);
    f.render_widget(b, area);
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    if app.pastas.env.is_some() {
        // A caixa inteira é um alvo, antes dos campos (que valem por cima): o clique nela, fora
        // de um campo, não a fecha nem perde o que foi digitado.
        app.alvos.push((area, Alvo::CaixaEnv));
        return desenhar_novo_environment(f, app, corpo);
    }
    let w = corpo.width as usize;
    let atual = app.ativa().map(|s| s.cwd.clone()).unwrap_or_default();
    let e = &app.pastas;
    let mut linhas = vec![
        Line::from(cortar_spans(vec![chip("PASTA", &p), Span::raw("  "), span("a sessão nova abre em…", st(p.brilho))], w)),
    ];
    let mut filtro = vec![Span::styled("› ", st(p.apagado))];
    filtro.extend(campo_de_texto(&e.filtro, true, &p));
    linhas.push(Line::from(cortar_spans(filtro, w)));
    linhas.push(Line::default());
    if e.itens.is_empty() {
        linhas.push(Line::from(Span::styled("nenhuma pasta com esse nome", st(p.apagado))));
    }
    let largura_nome = e.itens.iter().map(|c| largura(&rats_claude::projetos::nome_projeto(c))).max().unwrap_or(0).min(28);
    let na_env = e.na_linha_env();
    let destacada = |n: usize| if n == e.destaque && (n < e.itens.len() || na_env) { Style::default().bg(p.brilho).fg(p.fundo).add_modifier(Modifier::BOLD) } else { fundo.fg(p.fg) };
    // Num terminal baixo a caixa encolhe: só as pastas que cabem, com a destacada à vista (na
    // linha do environment novo, que fica sempre embaixo, as últimas).
    let cabem = (corpo.height as usize).saturating_sub(FIXAS_PASTAS).max(1);
    let inicio = e.destaque.min(e.itens.len().saturating_sub(1)).saturating_sub(cabem - 1);
    for (n, caminho) in e.itens.iter().enumerate().skip(inicio).take(cabem) {
        let estilo = destacada(n);
        let marca = if *caminho == atual { " · aberta agora" } else { "" };
        let spans = vec![
            Span::styled("▸ ", estilo),
            Span::styled(ajustar(&rats_claude::projetos::nome_projeto(caminho), largura_nome), estilo.add_modifier(Modifier::BOLD)),
            Span::styled("  ", estilo),
            span(&super::pasta_curta(caminho), if n == e.destaque { estilo } else { fundo.fg(p.apagado) }),
            span(marca, if n == e.destaque { estilo } else { fundo.fg(p.apagado) }),
        ];
        empurrar_alvo(&mut app.alvos, corpo, Rect::new(corpo.x, corpo.y + linhas.len() as u16, corpo.width, 1), Alvo::Pasta(n));
        let spans = cortar_spans(spans, w);
        linhas.push(if n == e.destaque { super::texto::preencher(spans, w, estilo) } else { Line::from(spans) });
    }
    let n = e.itens.len();
    let estilo = destacada(n);
    empurrar_alvo(&mut app.alvos, corpo, Rect::new(corpo.x, corpo.y + linhas.len() as u16, corpo.width, 1), Alvo::Pasta(n));
    let spans = cortar_spans(
        vec![
            Span::styled("+ novo environment", estilo),
            span("  dá nome e cor ao grupo de um projeto", if na_env { estilo } else { fundo.fg(p.apagado) }),
        ],
        w,
    );
    linhas.push(if na_env { super::texto::preencher(spans, w, estilo) } else { Line::from(spans) });
    linhas.push(Line::default());
    linhas.push(Line::from(Span::styled(cortar(super::DICA_PASTAS, w), st(p.apagado))));
    linhas_em(f, corpo, linhas);
}

/// Um alvo de clique numa linha da caixa ``corpo``, só se a linha cabe nela: numa janela baixa,
/// a caixa encolhe, e a linha que ficou de fora não pode receber o clique do que está embaixo.
fn empurrar_alvo(alvos: &mut Vec<(Rect, Alvo)>, corpo: Rect, r: Rect, alvo: Alvo) {
    if r.y < corpo.y + corpo.height {
        alvos.push((r, alvo));
    }
}

/// A caixa do environment novo, no lugar do seletor de pasta: o nome, a pasta e a cor.
fn desenhar_novo_environment(f: &mut Frame, app: &mut App, corpo: Rect) {
    use super::environment_novo::CampoEnv;
    let p = app.paleta;
    let w = corpo.width as usize;
    let Some(e) = app.pastas.env.clone() else { return };
    let mut linhas = vec![
        Line::from(cortar_spans(vec![chip("ENVIRONMENT", &p), Span::raw("  "), span("novo, no rtc: nome e cor do grupo do projeto", st(p.brilho))], w)),
        Line::default(),
    ];
    let (nome_cor, cor) = rats_claude::environments::CORES[e.cor];
    for campo in CampoEnv::TODOS {
        let focado = e.campo == campo;
        let rotulo = match campo {
            CampoEnv::Nome => "nome",
            CampoEnv::Pasta => "pasta",
            CampoEnv::Cor => "cor",
        };
        let mut spans = vec![
            Span::styled(format!("{rotulo:<6}"), if focado { st(p.brilho).add_modifier(Modifier::BOLD) } else { st(p.apagado) }),
            Span::styled(if focado { "› " } else { "  " }, st(p.brilho)),
        ];
        match campo {
            CampoEnv::Nome => spans.extend(campo_de_texto(&e.nome, focado, &p)),
            CampoEnv::Pasta => spans.extend(campo_de_texto(&e.pasta, focado, &p)),
            CampoEnv::Cor => {
                let marca = st(rats_claude::tema::cor_environment_de(&app.paleta, app.matizes.as_ref(), nome_cor));
                spans.extend([Span::styled("● ", marca), span(cor, st(p.fg))]);
            }
        }
        empurrar_alvo(&mut app.alvos, corpo, Rect::new(corpo.x, corpo.y + linhas.len() as u16, corpo.width, 1), Alvo::CampoEnv(campo));
        linhas.push(Line::from(cortar_spans(spans, w)));
    }
    linhas.push(Line::default());
    // O botão de criar, para o mouse, à direita da dica.
    let botao = if e.pedido.is_some() { " criando… " } else { " criar " };
    let dica = cortar(super::DICA_ENVIRONMENT, w.saturating_sub(largura(botao) + 2));
    let y = corpo.y + linhas.len() as u16;
    let x = corpo.x + (largura(&dica) + 2) as u16;
    if (largura(&dica) + 2 + largura(botao)) <= w {
        empurrar_alvo(&mut app.alvos, corpo, Rect::new(x, y, largura(botao) as u16, 1), Alvo::CriarEnv);
    }
    linhas.push(Line::from(vec![Span::styled(dica, st(p.apagado)), Span::raw("  "), chip(botao.trim(), &p)]));
    linhas_em(f, corpo, linhas);
}

fn centro(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    // O prompt: até 10 linhas de texto, mais a dica e as bordas.
    let largura_texto = (area.width as usize).saturating_sub(2 + 2 + 2).max(4);
    app.largura_prompt = largura_texto;
    let fileiras_prompt = app.editor.fileiras(largura_texto).len().clamp(1, 10) as u16;
    let pensando = linha_pensando(app);
    // O terminal fica com dois quintos da coluna, e no mínimo 8 linhas, como o painel do VS Code;
    // ele cede o lugar ao prompt, aos menus e aos seletores, e a conversa fica com pelo menos 3.
    let ocupado = fileiras_prompt + 3 + 3 + pensando.is_some() as u16 + altura_menu(app) + altura_seletor(app) + altura_pastas(app);
    let altura_terminal = if app.terminal_visivel().is_some() { (area.height * 2 / 5).max(8).min(area.height.saturating_sub(ocupado)) } else { 0 };
    // A borda leva duas linhas, e a grade precisa de duas (a do prompt do shell é a segunda):
    // com menos de 4, o painel não aparece e não ocupa nada. O painel some só enquanto não cabe,
    // o foco fica onde estava, e as teclas do terminal esperam.
    let altura_terminal = if altura_terminal < 4 { 0 } else { altura_terminal };
    app.terminal_sem_lugar = app.terminal_visivel().is_some() && altura_terminal == 0;
    let [conversa, linha_p, menu, seletor, escolha_pasta, prompt, terminal] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(if pensando.is_some() { 1 } else { 0 }),
        Constraint::Length(altura_menu(app)),
        Constraint::Length(altura_seletor(app)),
        Constraint::Length(altura_pastas(app)),
        Constraint::Length(fileiras_prompt + 3),
        Constraint::Length(altura_terminal),
    ])
    .areas(area);

    // Conversa.
    let foco_cartao = match app.foco {
        Foco::Cartao(n) => Some(n),
        _ => None,
    };
    let (tema, quadro) = (app.tema, app.quadro);
    let chave = app.ativa.clone();
    if app.diff.as_ref().is_some_and(|d| d.chave == chave) {
        painel_diff(f, app, conversa);
    } else if let Some(i) = app.idx(&chave) {
        let titulo = app.sessoes[i].conversa.titulo.clone();
        // Com o foco num cartão da conversa, a borda dela fica rosa; com o foco no prompt, quem
        // fica rosa é o prompt, e a conversa só acende o título.
        let borda = if foco_cartao.is_some() { st(p.acento) } else { st(p.linha) };
        let estilo_titulo = if matches!(app.foco, Foco::Prompt | Foco::Cartao(_)) { st(p.fg) } else { st(p.apagado) };
        let b = bloco(&titulo, borda, estilo_titulo.add_modifier(Modifier::BOLD), Style::default().bg(p.superficie));
        let dentro = b.inner(conversa);
        f.render_widget(b, conversa);
        let corpo = Rect::new(dentro.x + 2, dentro.y, dentro.width.saturating_sub(4), dentro.height);
        app.area_conversa = dentro;
        let (ids, versao_ids) = (&app.ids_sessoes, app.versao_ids);
        let diagramas = &app.diagramas;
        let consultar = |codigo: &str| diagramas.consultar(codigo, &p);
        let img = super::conversa::Imagens { celula: app.celula_px, diagrama: &consultar, versao: diagramas.versao };
        let d = app.sessoes[i].conversa.visiveis(corpo.width as usize, corpo.height as usize, foco_cartao, &p, tema, quadro, ids, versao_ids, &img);
        for (l, a, b2, alvo) in d.alvos {
            let r = Rect::new(corpo.x + a as u16, corpo.y + l as u16, (b2 - a) as u16, 1).intersection(corpo);
            app.alvos.push((r, Alvo::Conversa(alvo)));
        }
        // As imagens no quadro, com o retângulo inteiro (que a rolagem pode ter cortado) e o
        // pedaço que fica dentro da conversa.
        for r in d.imagens {
            let (x, y) = (corpo.x as i32 + r.coluna as i32, corpo.y as i32 + r.linha as i32 - d.rolagem as i32);
            let (x0, y0) = (x.max(corpo.x as i32), y.max(corpo.y as i32));
            let (x1, y1) = ((x + r.colunas as i32).min(corpo.right() as i32), (y + r.linhas as i32).min(corpo.bottom() as i32));
            if x1 > x0 && y1 > y0 {
                let visivel = (x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16);
                app.imagens_do_quadro.push(NaTela { imagem: r.imagem, x, y, colunas: r.colunas as u16, linhas: r.linhas as u16, visivel });
            }
        }
        linhas_em(f, corpo, d.linhas);
        // Indicador de que há mais embaixo.
        let c = &app.sessoes[i].conversa;
        if !c.seguir && c.total > corpo.height as usize {
            let txt = " ↓ mais abaixo · PgDn ";
            let w = largura(txt) as u16;
            if dentro.width > w + 2 {
                let r = Rect::new(dentro.x + dentro.width - w - 1, conversa.y + conversa.height - 1, w, 1);
                f.render_widget(Paragraph::new(Span::styled(txt, st(p.brilho).bg(p.superficie2))), r);
            }
        }
    }

    if let Some(t) = pensando {
        let r = Rect::new(linha_p.x + 2, linha_p.y, linha_p.width.saturating_sub(2), 1);
        // O que roda em amarelo, o que espera você em laranja, e a dica do esc apagada.
        let (texto, dica) = t.split_once("   ").map(|(a, b)| (a.to_string(), format!("   {b}"))).unwrap_or((t.clone(), String::new()));
        let cor = if texto.starts_with('!') { p.aviso } else { p.andamento };
        let spans = vec![Span::styled(texto, st(cor)), Span::styled(dica, st(p.apagado))];
        f.render_widget(Paragraph::new(Line::from(cortar_spans(spans, r.width as usize))), r);
    }
    if menu.height > 0 {
        desenhar_menu(f, app, menu);
    }
    if seletor.height > 0 {
        desenhar_seletor(f, app, seletor);
    }
    if escolha_pasta.height > 0 {
        desenhar_pastas(f, app, escolha_pasta);
    }
    desenhar_prompt(f, app, prompt, largura_texto);
    app.area_terminal = Rect::default();
    app.area_painel_terminal = Rect::default();
    if terminal.height >= 4 {
        painel_terminal(f, app, terminal);
    }
}

/// O terminal da sessão: o shell por inteiro, com a pasta em que ele está no título.
fn painel_terminal(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let ct = rats_claude::tema::cores_terminal_de(&p, app.matizes.as_ref());
    let focado = app.foco == Foco::Terminal;
    let casa = std::env::var("HOME").unwrap_or_default();
    let Some(t) = app.terminais.get_mut(&app.ativa) else { return };
    // Pelos componentes do caminho: ``/home/jpx`` não fica ``~x`` quando a casa é ``/home/jp``.
    let pasta = t.terminal.pasta().map(|d| match std::path::Path::new(&d).strip_prefix(&casa) {
        Ok(resto) if !casa.is_empty() && resto.as_os_str().is_empty() => "~".to_string(),
        Ok(resto) if !casa.is_empty() => format!("~/{}", resto.display()),
        _ => d,
    });
    let titulo = match pasta {
        Some(d) => format!("TERMINAL · {d}"),
        None => "TERMINAL".into(),
    };
    // A borda do painel em foco é a do acento, como nos outros painéis.
    let borda = if focado { st(p.acento) } else { st(p.linha) };
    // O fundo é o do tema (``fundo``), o mesmo que o terminal dá às células sem cor.
    let mut b = bloco(&titulo, borda, st(p.apagado).add_modifier(Modifier::BOLD), Style::default().bg(p.fundo).fg(p.fg));
    let rolagem = t.terminal.rolagem();
    let dica = if rolagem > 0 {
        format!(" ↑ {rolagem} linhas · shift+pgdn desce ")
    } else if focado {
        " ^` esconde · shift+pgup rola ".to_string()
    } else {
        " clique ou ^` para digitar ".to_string()
    };
    b = b.title_bottom(Line::from(Span::styled(dica, st(p.apagado))).right_aligned());
    let dentro = b.inner(area);
    f.render_widget(b, area);
    app.area_painel_terminal = area;
    // Uma coluna de folga de cada lado, como na conversa.
    let grade = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    if grade.width < 2 || grade.height < 1 {
        return;
    }
    t.terminal.redimensionar(grade.height, grade.width);
    app.tamanho_terminal = (grade.height, grade.width);
    // O ``visto`` vem antes do desenho: a saída que chegar durante ele manda outro aviso.
    t.terminal.visto();
    t.terminal.desenhar(f.buffer_mut(), grade, &p, &ct, focado);
    app.area_terminal = grade;
}

fn desenhar_menu(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let b = bloco("", st(p.brilho), Style::default(), Style::default().bg(p.superficie));
    let dentro = b.inner(area);
    f.render_widget(b, area);
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    let w = corpo.width as usize;
    let altura = corpo.height as usize;
    let inicio = app.menu.destaque.saturating_sub(altura.saturating_sub(1));
    let (largura_nome, largura_dica) = if app.menu.modo == ModoMenu::Comandos {
        let cs: Vec<&rats_claude::modelo::Comando> = app.menu.itens.iter().filter_map(|i| if let ItemMenu::Comando(c) = i { Some(c) } else { None }).collect();
        (
            (cs.iter().map(|c| largura(&c.nome)).max().unwrap_or(0) + 1).min(26),
            cs.iter().map(|c| largura(&c.dica)).max().unwrap_or(0).min(18),
        )
    } else {
        (0, 0)
    };
    let mut linhas = vec![];
    for (n, item) in app.menu.itens.iter().enumerate().skip(inicio).take(altura) {
        let fundo = if n == app.menu.destaque { Style::default().bg(p.selecao) } else { Style::default() };
        let spans: Vec<Span<'static>> = match item {
            ItemMenu::Comando(c) => vec![
                Span::styled(ajustar(&format!("/{}", c.nome), largura_nome), st(p.acento).add_modifier(Modifier::BOLD)),
                Span::raw("  "),
                Span::styled(ajustar(&c.dica, largura_dica), st(p.fg)),
                Span::raw("  "),
                span(&c.descricao, st(p.apagado)),
            ],
            ItemMenu::Arquivo(a) if a.pasta() => {
                vec![Span::styled("▸ ", st(p.apagado)), span(&a.caminho, st(p.info).add_modifier(Modifier::BOLD))]
            }
            ItemMenu::Arquivo(a) => vec![Span::styled("+ ", st(p.apagado)), span(&a.caminho, st(p.fg))],
            ItemMenu::Historico(t) => {
                let ls: Vec<&str> = t.lines().collect();
                let mais = if ls.len() > 1 { format!(" (+{} linhas)", ls.len() - 1) } else { String::new() };
                vec![span(ls.first().copied().unwrap_or(""), st(p.fg)), Span::styled(mais, st(p.apagado))]
            }
        };
        let spans: Vec<Span<'static>> = spans.into_iter().map(|s| Span::styled(s.content, fundo.patch(s.style))).collect();
        // O que não cabe termina em reticências, como no Textual.
        let spans = cortar_spans(spans, w);
        let y = corpo.y + linhas.len() as u16;
        app.alvos.push((Rect::new(corpo.x, y, corpo.width, 1), Alvo::Menu(n)));
        linhas.push(super::texto::preencher(spans, w, fundo));
    }
    linhas_em(f, corpo, linhas);
}

fn chip(texto: &str, p: &Paleta) -> Span<'static> {
    Span::styled(format!(" {texto} "), Style::default().bg(p.brilho).fg(p.fundo).add_modifier(Modifier::BOLD))
}

fn desenhar_seletor(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let focado = app.foco == Foco::Seletor;
    let fundo = Style::default().bg(p.superficie2);
    let b = bloco("", st(if focado { p.acento } else { p.brilho }), Style::default(), fundo);
    let dentro = b.inner(area);
    f.render_widget(b, area);
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    let w = corpo.width as usize;
    let s = &app.seletor;
    let mut linhas = vec![
        Line::from(cortar_spans(vec![chip("MODELO", &p), Span::raw("  "), span(&s.titulo, st(p.brilho))], w)),
        Line::default(),
    ];
    let largura_nome = s.modelos.iter().map(|m| largura(&m.nome)).max().unwrap_or(0);
    let visiveis = 12usize;
    let inicio = s.destaque.saturating_sub(visiveis - 1);
    for (n, m) in s.modelos.iter().enumerate().skip(inicio).take(visiveis) {
        let marca = if Some(n) == s.atual { " ✔" } else { "  " };
        let estilo = if n != s.destaque {
            fundo.fg(p.fg)
        } else if focado {
            Style::default().bg(p.brilho).fg(p.fundo).add_modifier(Modifier::BOLD)
        } else {
            Style::default().bg(p.selecao).fg(p.brilho)
        };
        // O ✔ do modelo atual fica verde, menos na linha em destaque, que já tem cor própria.
        let estilo_marca = if n == s.destaque { estilo } else { fundo.fg(p.sucesso) };
        let spans = vec![
            Span::styled(format!("{:>2}. ", n + 1), estilo),
            Span::styled(ajustar(&limpo(&m.nome), largura_nome), estilo.add_modifier(Modifier::BOLD)),
            Span::styled(format!("{marca}  "), estilo_marca),
            Span::styled(limpo(&m.descricao), if n == s.destaque { estilo } else { fundo.fg(p.apagado) }),
        ];
        let y = corpo.y + linhas.len() as u16;
        app.alvos.push((Rect::new(corpo.x, y, corpo.width, 1), Alvo::Seletor(n)));
        let spans = cortar_spans(spans, w);
        linhas.push(if n == s.destaque { super::texto::preencher(spans, w, estilo) } else { Line::from(spans) });
    }
    linhas.push(Line::default());
    let esforco_linha = match s.escolhido() {
        None => Line::default(),
        Some(m) if m.esforcos.is_empty() => Line::from(Span::styled("esforço: este modelo não tem níveis de esforço", st(p.apagado))),
        Some(m) => {
            let efetivo = s.esforco_de(m);
            let mut v = vec![Span::styled("esforço  ", st(p.fg)), Span::styled("◀", st(p.acento))];
            for e in &m.esforcos {
                let nome = nome_esforco(e).unwrap_or(e);
                if Some(e) == efetivo.as_ref() {
                    v.push(Span::styled(format!(" {nome} "), Style::default().bg(p.aviso).fg(p.fundo).add_modifier(Modifier::BOLD)));
                } else {
                    v.push(Span::styled(format!(" {nome} "), st(p.aviso)));
                }
            }
            v.push(Span::styled("▶", st(p.acento)));
            if efetivo.is_none() {
                v.push(Span::styled("  (padrão do Claude Code; ←→ escolhem)", st(p.apagado)));
            }
            Line::from(cortar_spans(v, w))
        }
    };
    linhas.push(esforco_linha);
    let dica = "↑↓ modelo · ←→ esforço · enter usa e guarda para as sessões novas · s só nesta sessão · esc cancela";
    for l in envolver(&[Span::styled(dica, st(p.apagado))], w).into_iter().take(2) {
        linhas.push(Line::from(l));
    }
    linhas_em(f, corpo, linhas);
}

fn desenhar_prompt(f: &mut Frame, app: &mut App, area: Rect, largura_texto: usize) {
    let p = app.paleta;
    let focado = app.foco == Foco::Prompt;
    let so_leitura = app.ativa().map(|s| s.so_leitura).unwrap_or(false);
    // A borda do prompt fica rosa com o foco nele, como a aba ativa no VS Code.
    let b = bloco("", st(if focado { p.acento } else { p.linha }), Style::default(), Style::default().bg(p.superficie));
    let dentro = b.inner(area);
    f.render_widget(b, area);
    app.alvos.push((area, Alvo::Prompt));
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    let altura_texto = corpo.height.saturating_sub(1) as usize;
    let mut linhas: Vec<Line<'static>> = vec![];
    let seta = Span::styled("› ", st(p.acento).add_modifier(Modifier::BOLD));
    let sugestao = app.sugestao_visivel().map(str::to_string);
    app.sugestao_desenhada = None;
    if app.editor.vazio() {
        // A sugestão do Claude Code fica no lugar do texto de sempre, apagada e em itálico, como
        // no app do Claude: é texto que a pessoa ainda não escreveu.
        let (ph, estilo) = match &sugestao {
            Some(t) => (limpo(t), st(p.apagado).add_modifier(Modifier::ITALIC)),
            None if so_leitura => ("só leitura: F6 assume a sessão para mandar mensagens".to_string(), st(p.apagado)),
            None => ("pergunte ou peça algo…".to_string(), st(p.apagado)),
        };
        let mut v = vec![seta];
        if focado {
            v.push(Span::styled(" ", Style::default().bg(p.fg)));
        }
        // O cursor toma uma coluna: sem descontá-la, o "…" do corte cairia fora da caixa.
        let cabe = largura_texto.saturating_sub(focado as usize);
        app.sugestao_desenhada = sugestao.clone().map(|t| (t, largura(&ph) > cabe));
        v.push(Span::styled(cortar(&ph, cabe), estilo));
        linhas.push(Line::from(v));
    } else {
        let fileiras = app.editor.fileiras(largura_texto);
        let (linha_cursor, _) = app.editor.posicao(largura_texto);
        let inicio = linha_cursor.saturating_sub(altura_texto.saturating_sub(1));
        for (k, fil) in fileiras.iter().enumerate().skip(inicio).take(altura_texto) {
            let mut v = vec![if k == 0 { seta.clone() } else { Span::raw("  ") }];
            let trecho = &app.editor.texto[fil.inicio..fil.fim];
            let texto_estilo = st(p.fg);
            let cursor_aqui = focado && k == linha_cursor;
            if cursor_aqui {
                let c = app.editor.cursor.clamp(fil.inicio, fil.fim) - fil.inicio;
                let (antes, depois) = trecho.split_at(c);
                let mut gs = depois.graphemes(true);
                let sob = gs.next().unwrap_or(" ");
                v.push(Span::styled(limpo(antes), texto_estilo));
                v.push(Span::styled(limpo(sob), Style::default().bg(p.fg).fg(p.fundo)));
                v.push(Span::styled(limpo(gs.as_str()), texto_estilo));
            } else {
                v.push(Span::styled(limpo(trecho), texto_estilo));
            }
            linhas.push(Line::from(v));
        }
    }
    while linhas.len() < altura_texto {
        linhas.push(Line::default());
    }
    // As teclas da sugestão só valem com o foco no prompt.
    let dica = match &sugestao {
        Some(t) if focado && (t.starts_with('/') || app.sugestao_desenhada.as_ref().is_some_and(|(_, cortada)| *cortada)) => {
            super::DICA_SUGESTAO_PREENCHE
        }
        Some(_) if focado => super::DICA_SUGESTAO,
        _ => app.dica.as_str(),
    };
    linhas.push(Line::from(Span::styled(cortar(dica, corpo.width as usize), st(p.apagado))));
    linhas_em(f, corpo, linhas);
}

// --------------------------------------------------------------------------- lateral

fn barra(pct: f64, w: usize, cor: ratatui::style::Color, p: &Paleta) -> Line<'static> {
    let cheio = ((pct.clamp(0.0, 100.0) / 100.0) * w as f64).round() as usize;
    Line::from(vec![Span::styled("━".repeat(cheio), st(cor)), Span::styled("━".repeat(w - cheio.min(w)), st(p.trilho))])
}

fn direita(t: &str, w: usize, estilo: Style) -> Line<'static> {
    let t = cortar(t, w);
    Line::from(vec![Span::raw(" ".repeat(w.saturating_sub(largura(&t)))), Span::styled(t, estilo)])
}

fn uso_linhas(app: &App, w: usize) -> (Vec<Line<'static>>, Vec<u64>) {
    let p = app.paleta;
    let Some(s) = app.ativa() else { return (vec![], vec![]) };
    let uso = &s.uso;
    let mut l = vec![Line::from(Span::styled("CONTEXTO", st(p.apagado).add_modifier(Modifier::BOLD)))];
    let pct = uso.contexto_pct.round().clamp(0.0, 100.0) as u64;
    // O número fica numa linha só, como o da semana: em dígitos desenhados ele tomava três linhas
    // e pesava mais que o resto da caixa.
    let pct_txt = format!("{pct}%");
    let medida = if uso.contexto_max > 0 {
        format!("{} de {}", fmt_mil(uso.contexto_tokens), fmt_mil(uso.contexto_max))
    } else {
        fmt_mil(uso.contexto_tokens)
    };
    let destaque = st(super::conversa::cor_do_uso(pct as f64, &p)).add_modifier(Modifier::BOLD);
    let mut v = vec![Span::styled(pct_txt.clone(), destaque)];
    v.extend(direita(&medida, w.saturating_sub(largura(&pct_txt)), st(p.apagado)).spans);
    l.push(Line::from(v));
    l.push(barra(pct as f64, w, super::conversa::cor_do_uso(pct as f64, &p), &p));
    let nota = if uso.autocompactar { "compacta perto do limite" } else { "sem compactação automática" };
    l.push(direita(nota, w, st(p.apagado)));
    l.push(Line::from(Span::styled("─".repeat(w), st(p.linha))));
    let agora = chrono::Local::now();
    for tipo in LIMITES_FIXOS {
        let limite = app.limite_vigente(tipo);
        // O status vem do ``rate_limit_event``; a porcentagem, do que chegou por último entre ele
        // e o ``get_usage``.
        let medida = app.medida_limite(tipo);
        let alerta = limite.map(|x| x.status != "allowed").unwrap_or(false);
        let (pct_txt, pct_val) = match medida.map(|m| m.utilizacao) {
            Some(u) => (format!("{}%", (u * 100.0).round() as i64), u * 100.0),
            None => ("—".to_string(), 0.0),
        };
        // Uma cor só para o número, a barra e a linha de baixo: o status do limite, quando ele
        // avisa ou recusa, senão a porcentagem, com a mesma regra do ``/usage``.
        let cor = if limite.is_some_and(|x| x.status == "rejected") {
            p.erro
        } else if alerta {
            p.aviso
        } else {
            super::conversa::cor_do_uso(pct_val, &p)
        };
        let destaque = if cor == p.brilho { st(cor) } else { st(cor).add_modifier(Modifier::BOLD) };
        let nome = nome_limite(tipo);
        let espaco = w.saturating_sub(largura(&nome) + largura(&pct_txt));
        l.push(Line::from(vec![Span::styled(nome, st(p.fg)), Span::raw(" ".repeat(espaco)), Span::styled(pct_txt, destaque)]));
        l.push(barra(pct_val, w, cor, &p));
        let renova = if limite.is_none() && medida.is_none() {
            if app.sem_janela_aberta(tipo) { "nenhuma janela aberta" } else { "sem dados ainda" }.to_string()
        } else {
            // A renovação vem da mesma fonte da porcentagem, para não juntar duas janelas.
            let renova_em = match medida {
                Some(m) => m.renova_em,
                None => limite.and_then(|x| x.renova_em),
            };
            let mut r = fmt_renova(renova_em, agora);
            if medida.is_none() && limite.is_some_and(|x| x.status == "allowed") {
                r = if r.is_empty() { "dentro do limite".into() } else { format!("dentro do limite · {r}") };
            }
            if limite.is_some_and(|x| x.status == "rejected") {
                r = format!("limite atingido · {r}");
            }
            r
        };
        l.push(Line::from(Span::styled(cortar(&renova, w), if alerta { destaque } else { st(p.apagado) })));
        l.push(Line::default());
    }
    l.push(Line::from(Span::styled("─".repeat(w), st(p.linha))));
    let col = w.saturating_sub(2) / 2;
    let par = |a: &str, b: &str, estilo: Style| {
        Line::from(vec![Span::styled(ajustar(a, col), estilo), Span::raw("  "), Span::styled(ajustar(b, col), estilo)])
    };
    let com_turno = |n: u64| if uso.turnos > 0 { fmt_mil(n) } else { "—".into() };
    l.push(par("entrada", "saída", st(p.apagado)));
    l.push(par(&com_turno(uso.entrada), &com_turno(uso.saida), st(p.fg)));
    l.push(par("cache", "turnos", st(p.apagado)));
    let cache = uso.cache_pct().map(|c| format!("{c}%")).unwrap_or_else(|| "—".into());
    l.push(par(&cache, &uso.turnos.to_string(), st(p.fg)));
    l.push(Line::default());
    l.push(Line::from(Span::styled(cortar("ritmo · tokens/min", w), st(p.apagado))));
    (l, uso.ritmo.clone())
}

/// Rótulo à esquerda, valor à direita, cortado para caber.
fn rotulo_valor(rotulo: &str, valor: &str, w: usize, estilo: Style, p: &Paleta) -> Line<'static> {
    let valor = cortar(&limpo(valor), w.saturating_sub(largura(rotulo) + 1));
    let espaco = w.saturating_sub(largura(rotulo) + largura(&valor));
    Line::from(vec![Span::styled(rotulo.to_string(), st(p.apagado)), Span::raw(" ".repeat(espaco)), Span::styled(valor, estilo)])
}

/// A caixa AMBIENTE: máquina, pasta da sessão, branch, PR e Remote Control.
pub(super) fn ambiente_linhas(app: &App, w: usize) -> Vec<Line<'static>> {
    let p = app.paleta;
    let Some(s) = app.ativa() else { return vec![] };
    let pasta = if s.cwd.is_empty() { &app.cwd } else { &s.cwd };
    let mut l = vec![
        rotulo_valor("máquina", &app.maquina, w, st(p.fg), &p),
        Line::from(Span::styled(cortar(&super::pasta_curta(pasta), w), st(p.fg))),
    ];
    match app.git.get(pasta) {
        None => {
            l.push(rotulo_valor("branch", "…", w, st(p.apagado), &p));
            l.push(rotulo_valor("PR", "…", w, st(p.apagado), &p));
        }
        Some(None) => {
            l.push(rotulo_valor("branch", "sem git", w, st(p.apagado), &p));
            l.push(rotulo_valor("PR", "nenhum", w, st(p.apagado), &p));
        }
        Some(Some(g)) => {
            let (nome, estilo) = match &g.branch {
                Some(b) => (b.clone(), st(p.acento).add_modifier(Modifier::BOLD)),
                None => ("HEAD solto".to_string(), st(p.aviso)),
            };
            l.push(rotulo_valor("branch", &nome, w, estilo, &p));
            // Como as decorações do git no VS Code: limpo em verde, alterado em ciano.
            let mut detalhes = vec![span(if g.worktree { "worktree" } else { "clone" }, st(p.apagado))];
            let (alterados, cor) = match g.alterados {
                0 => ("limpo".to_string(), p.sucesso),
                1 => ("1 alterado".to_string(), p.info),
                n => (format!("{n} alterados"), p.info),
            };
            detalhes.push(span(&format!(" · {alterados}"), st(cor)));
            if let Some((frente, atras)) = g.frente_atras.filter(|(f, a)| f + a > 0) {
                detalhes.push(span(&format!(" · ↑{frente} ↓{atras}"), st(p.apagado)));
            }
            let detalhes = cortar_spans(detalhes, w);
            let mut v = vec![Span::raw(" ".repeat(w.saturating_sub(largura_spans(&detalhes))))];
            v.extend(detalhes);
            l.push(Line::from(v));
            // A linha do PR fica sempre, para dizer se há PR. Sem branch, não há de que perguntar
            // ao ``gh``; sem o ``gh``, o rtc não sabe.
            if g.branch.is_none() {
                l.push(rotulo_valor("PR", "nenhum", w, st(p.apagado), &p));
            } else if app.cfg.gh.is_none() {
                l.push(rotulo_valor("PR", "sem gh", w, st(p.apagado), &p));
            } else {
                l.extend(pr_linhas(app, g.worktree, w));
            }
        }
    }
    let remoto = s.session_id.as_ref().and_then(|id| app.registro.get(id)).map(|r| r.remoto);
    let (texto, estilo) = match remoto {
        Some(true) => ("ligado", st(p.sucesso)),
        Some(false) => ("desligado", st(p.fg)),
        None => ("—", st(p.apagado)),
    };
    l.push(rotulo_valor("Remote Control", texto, w, estilo, &p));
    l
}

/// O PR da branch da sessão aberta: número e estado, o CI, o conflito e, depois do merge num
/// worktree, a tecla que remove o worktree.
fn pr_linhas(app: &App, worktree: bool, w: usize) -> Vec<Line<'static>> {
    use rats_claude::pr::EstadoPr;
    let p = app.paleta;
    let Some(lido) = app.pr_ativo() else { return vec![rotulo_valor("PR", "…", w, st(p.apagado), &p)] };
    let pr = match &lido.res {
        Ok(Some(pr)) => pr,
        Ok(None) => return vec![rotulo_valor("PR", "nenhum", w, st(p.apagado), &p)],
        Err(e) => return vec![rotulo_valor("PR", "gh falhou", w, st(p.erro), &p), Line::from(Span::styled(cortar(&limpo(e), w), st(p.apagado)))],
    };
    // Como a branch, o PR aberto está ativo; o mergeado deu certo.
    let estilo = match pr.estado {
        EstadoPr::Aberto => st(p.acento).add_modifier(Modifier::BOLD),
        EstadoPr::Rascunho => st(p.info),
        EstadoPr::Mergeado => st(p.sucesso),
        EstadoPr::Fechado => st(p.apagado),
    };
    let mut l = vec![rotulo_valor("PR", &format!("#{} {}", pr.numero, pr.estado.texto()), w, estilo, &p)];
    let aberto = matches!(pr.estado, EstadoPr::Aberto | EstadoPr::Rascunho);
    if aberto && !pr.ci.vazio() {
        let estilo = if pr.ci.falhou > 0 {
            st(p.erro).add_modifier(Modifier::BOLD)
        } else if pr.ci.rodando > 0 {
            st(p.andamento)
        } else {
            st(p.sucesso)
        };
        l.push(rotulo_valor("CI", &pr.ci.texto(), w, estilo, &p));
    }
    if aberto && pr.conflito {
        l.push(direita("conflito com a base", w, st(p.aviso).add_modifier(Modifier::BOLD)));
    }
    if pr.estado == EstadoPr::Mergeado && worktree {
        let (texto, estilo) = if app.remocao_armada() {
            ("^g de novo remove", st(p.aviso).add_modifier(Modifier::BOLD))
        } else {
            ("^g remove o worktree", st(p.acento))
        };
        l.push(direita(texto, w, estilo));
    }
    l
}

fn lateral(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let w = area.width.saturating_sub(4) as usize;
    let ambiente = ambiente_linhas(app, w);
    let (uso, ritmo) = uso_linhas(app, w);
    let Some(s) = app.ativa() else { return };

    let tarefas: Vec<Line<'static>> = if s.tarefas.is_empty() {
        vec![Line::from(Span::styled("nenhuma tarefa ainda", st(p.apagado)))]
    } else {
        s.tarefas
            .iter()
            .flat_map(|(status, texto)| {
                let (simbolo, cor, estilo) = match status.as_str() {
                    "completed" => ("✓", p.sucesso, st(p.apagado)),
                    "in_progress" => ("▸", p.andamento, st(p.fg).add_modifier(Modifier::BOLD)),
                    _ => ("○", p.apagado, st(p.fg)),
                };
                let partes = [span(&format!("{simbolo} "), st(cor).add_modifier(Modifier::BOLD)), span(texto, estilo)];
                envolver(&partes, w).into_iter().map(Line::from).collect::<Vec<_>>()
            })
            .collect()
    };
    let mcp: Vec<Line<'static>> = match &s.mcp {
        None => vec![Line::from(Span::styled("aparece na 1ª mensagem", st(p.apagado)))],
        Some(v) if v.is_empty() => vec![Line::from(Span::styled("nenhum servidor", st(p.apagado)))],
        Some(v) => v
            .iter()
            .map(|(nome, status)| {
                let ok = status == "connected";
                let cor = match status.as_str() {
                    "connected" => p.sucesso,
                    "failed" => p.erro,
                    "pending" => p.andamento,
                    "needs-auth" => p.aviso,
                    _ => p.apagado,
                };
                let estado = match status.as_str() {
                    "connected" => "conectado",
                    "failed" => "falhou",
                    "pending" => "conectando",
                    "needs-auth" => "precisa login",
                    "disabled" => "desligado",
                    outro => outro,
                };
                // Os conectores da conta vêm todos como "claude.ai <nome>"; o prefixo não cabe na lateral.
                let nome = nome.strip_prefix("claude.ai ").unwrap_or(nome);
                let ew = largura(estado) + 1;
                let nome = ajustar(&limpo(nome), w.saturating_sub(ew + 2));
                Line::from(vec![
                    Span::styled(if ok { "● " } else { "○ " }, st(cor)),
                    Span::styled(nome, st(if ok { p.fg } else { p.apagado })),
                    Span::raw(" "),
                    Span::styled(estado.to_string(), st(cor)),
                ])
            })
            .collect(),
    };
    let fundo_tarefas = s.fundo.clone();

    let altura_uso = (uso.len() + 2 + 2) as u16;
    let altura_tarefas = (tarefas.len().min(10) + 2) as u16;
    let altura_fundo = if fundo_tarefas.is_empty() { 0 } else { (fundo_tarefas.len().min(4) * 2 + 1 + 2) as u16 };
    let altura_mcp = (mcp.len().min(10) + 2) as u16;
    let mut y = area.y;
    let fim = area.y + area.height;
    let mut caixa = |altura: u16, margem: u16| -> Option<Rect> {
        let topo = y + margem;
        if topo + 3 > fim {
            return None;
        }
        let h = altura.min(fim - topo);
        y = topo + h;
        Some(Rect::new(area.x, topo, area.width, h))
    };
    let superficie = Style::default().bg(p.superficie);
    if let Some(r) = caixa((ambiente.len() + 2) as u16, 0) {
        let b = bloco("AMBIENTE", st(p.linha), st(p.apagado).add_modifier(Modifier::BOLD), superficie);
        let d = b.inner(r);
        f.render_widget(b, r);
        linhas_em(f, Rect::new(d.x + 1, d.y, d.width.saturating_sub(2), d.height), ambiente);
    }
    if let Some(r) = caixa(altura_uso, 1) {
        let b = bloco("USO", st(p.brilho), st(p.brilho).add_modifier(Modifier::BOLD), superficie);
        let d = b.inner(r);
        f.render_widget(b, r);
        let corpo = Rect::new(d.x + 1, d.y, d.width.saturating_sub(2), d.height);
        let n = uso.len() as u16;
        linhas_em(f, corpo, uso);
        if corpo.height > n {
            let r2 = Rect::new(corpo.x, corpo.y + n, corpo.width, (corpo.height - n).min(2));
            let dados: Vec<u64> = ritmo.iter().rev().take(corpo.width as usize).rev().copied().collect();
            f.render_widget(Sparkline::default().data(&dados).style(st(p.acento)), r2);
        }
    }
    if let Some(r) = caixa(altura_tarefas, 1) {
        let b = bloco("TAREFAS", st(p.linha), st(p.apagado).add_modifier(Modifier::BOLD), superficie);
        let d = b.inner(r);
        f.render_widget(b, r);
        linhas_em(f, Rect::new(d.x + 1, d.y, d.width.saturating_sub(2), d.height), tarefas);
    }
    if altura_fundo > 0 {
        if let Some(r) = caixa(altura_fundo, 1) {
            let focado = app.foco == Foco::Fundo;
            let (borda, titulo) = if focado { (st(p.acento), st(p.acento)) } else { (st(p.linha), st(p.apagado)) };
            let b = bloco("EM SEGUNDO PLANO", borda, titulo.add_modifier(Modifier::BOLD), superficie);
            let d = b.inner(r);
            f.render_widget(b, r);
            let corpo = Rect::new(d.x + 1, d.y, d.width.saturating_sub(2), d.height);
            let roda = QUADROS[(app.quadro as usize / 5) % QUADROS.len()];
            let destaque = app.fundo_destaque.min(fundo_tarefas.len() - 1);
            let mut linhas = vec![];
            let visiveis = (corpo.height.saturating_sub(1) / 2) as usize;
            let inicio = destaque.saturating_sub(visiveis.saturating_sub(1));
            for (n, t) in fundo_tarefas.iter().enumerate().skip(inicio).take(visiveis) {
                let fundo = if n == destaque {
                    if focado { Style::default().bg(p.selecao).add_modifier(Modifier::BOLD) } else { Style::default().bg(p.superficie2) }
                } else {
                    superficie
                };
                let mut detalhes = vec![tipo_tarefa(t.tipo.as_deref()), fmt_duracao(t.inicio.elapsed().as_secs_f64())];
                if let Some(u) = &t.ultima_ferramenta {
                    detalhes.push(format!("último: {u}"));
                }
                if t.parando {
                    detalhes.push("parando…".into());
                }
                let desc = if t.descricao.is_empty() { t.id.clone() } else { t.descricao.clone() };
                let cw = corpo.width as usize;
                let y0 = corpo.y + linhas.len() as u16;
                app.alvos.push((Rect::new(corpo.x, y0, corpo.width, 2), Alvo::Fundo(n)));
                linhas.push(super::texto::preencher(
                    cortar_spans(vec![Span::styled(format!("{roda} "), fundo.fg(p.andamento)), span(&desc, fundo.fg(p.fg).add_modifier(Modifier::BOLD))], cw),
                    cw,
                    fundo,
                ));
                linhas.push(super::texto::preencher(vec![Span::styled(cortar(&format!("  {}", detalhes.join(" · ")), cw), fundo.fg(p.apagado))], cw, fundo));
            }
            while linhas.len() < (corpo.height as usize).saturating_sub(1) {
                linhas.push(Line::default());
            }
            linhas.push(Line::from(Span::styled("F4 · enter para · esc volta", st(p.apagado))));
            linhas_em(f, corpo, linhas);
        }
    }
    if let Some(r) = caixa(altura_mcp, 1) {
        let b = bloco("MCP", st(p.linha), st(p.apagado).add_modifier(Modifier::BOLD), superficie);
        let d = b.inner(r);
        f.render_widget(b, r);
        linhas_em(f, Rect::new(d.x + 1, d.y, d.width.saturating_sub(2), d.height), mcp);
    }
}

// --------------------------------------------------------------------------- cabeçalho e rodapé

fn cabecalho(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let Some(s) = app.ativa() else { return };
    // A cor da trava diz o estado dela: verde liberada, amarelo conferindo, laranja com a
    // cobrança extra autorizada e vermelho travada.
    let (trava, chip) = if s.so_leitura {
        ("só leitura".to_string(), None)
    } else if s.autorizado.load(std::sync::atomic::Ordering::SeqCst) {
        // Antes do "sem processo": a autorização da sessão que perdeu a conexão vale até fechar o
        // app, e a próxima mensagem sai por ela. A que soltou o processo parada já a perdeu.
        ("cobrança extra autorizada".to_string(), Some(p.aviso))
    } else if s.adiada || !s.tem_processo() {
        // Sem processo (a adiada, a que soltou o processo parada, a que perdeu a conexão), não há
        // o que conferir até a próxima mensagem abrir um.
        ("confere na 1ª mensagem".to_string(), None)
    } else if s.veredito.pendente {
        ("conferindo…".to_string(), None)
    } else if s.veredito.liberado {
        (s.veredito.motivo.clone(), None)
    } else {
        ("COBRANÇA TRAVADA".to_string(), Some(p.erro))
    };
    let conferivel = !s.so_leitura && !s.adiada && s.tem_processo();
    let cor_trava = if s.veredito.pendente && conferivel {
        p.andamento
    } else if s.veredito.liberado && conferivel {
        p.sucesso
    } else {
        p.apagado
    };
    let trava_spans = match chip {
        Some(cor) => vec![Span::styled(format!(" {trava} "), Style::default().bg(cor).fg(p.fundo).add_modifier(Modifier::BOLD))],
        None => vec![
            Span::styled(" trava: ", Style::default().bg(p.superficie2).fg(p.apagado)),
            Span::styled(format!("{trava} "), Style::default().bg(p.superficie2).fg(cor_trava)),
        ],
    };
    let esquerda = vec![
        Span::raw(" "),
        Span::styled(" rtc ", Style::default().bg(p.brilho).fg(p.fundo).add_modifier(Modifier::BOLD)),
        // A conta das sessões (``super::contas``): os contextos não se misturam, e a janela diz
        // em qual está.
        Span::styled(format!(" {} ", limpo(&app.cfg.conta)), Style::default().bg(p.superficie2).fg(p.acento)),
        Span::raw(" "),
        Span::styled(VERSAO, st(p.apagado)),
        Span::raw("   "),
    ];
    let mut esquerda = esquerda;
    esquerda.extend(trava_spans);
    let esforco = s.esforco.as_deref().and_then(nome_esforco).unwrap_or("padrão");
    let par = |rotulo: &str, valor: String| vec![Span::styled(format!("{rotulo} "), st(p.apagado)), Span::styled(format!("{}   ", limpo(&valor)), st(p.fg))];
    let mut direita = vec![];
    direita.extend(par("modelo", app.nome_modelo(Some(&s.modelo_exibido))));
    direita.extend(par("esforço", esforco.to_string()));
    direita.extend(par("permissões", nome_modo(&s.modo).to_string()));
    let antes_da_pasta = largura_spans(&direita);
    let pasta = if s.cwd.is_empty() { &app.cwd } else { &s.cwd };
    direita.extend(par("pasta", super::pasta_curta(pasta)));
    let largura_pasta = largura_spans(&direita) - antes_da_pasta;
    direita.push(Span::styled(format!("{} ", chrono::Local::now().format("%H:%M")), st(p.apagado)));
    let w = area.width as usize;
    let (le, ld) = (largura_spans(&esquerda), largura_spans(&direita));
    let mut v = esquerda;
    let inicio_direita = if le + ld < w { w - ld } else { le + 2 };
    v.push(Span::raw(" ".repeat(inicio_direita - le)));
    v.extend(direita);
    // Clicar na pasta abre o seletor de pasta.
    let x = inicio_direita + antes_da_pasta;
    if x < w {
        let r = Rect::new(area.x + x as u16, area.y, (largura_pasta.min(w - x)) as u16, 1);
        app.alvos.push((r, Alvo::TrocarPasta));
    }
    f.render_widget(Paragraph::new(Line::from(cortar_spans(v, w))).style(Style::default().bg(p.superficie)), area);
}

fn rodape(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let mut v = vec![];
    for (tecla, desc) in RODAPE {
        v.push(Span::styled(format!(" {tecla} "), Style::default().bg(p.superficie2).fg(p.acento).add_modifier(Modifier::BOLD)));
        v.push(Span::styled(format!(" {desc} "), st(p.fg)));
    }
    // O primeiro atalho é o botão da ajuda: um clique nele (na tecla ou no nome) a abre.
    let botao = largura_spans(&v[..2]).min(area.width as usize) as u16;
    app.alvos.push((Rect::new(area.x, area.y, botao, 1), Alvo::Ajuda));
    // A barra de baixo é a barra de status do VS Code: o fundo mais escuro do tema.
    f.render_widget(Paragraph::new(Line::from(cortar_spans(v, area.width as usize))).style(Style::default().bg(p.escuro)), area);
}

/// As linhas da ajuda numa largura: o título de cada seção e, embaixo, a tecla numa coluna e o
/// que ela faz ao lado, quebrando a descrição dentro da coluna dela.
pub(super) fn ajuda_linhas(p: &Paleta, w: usize) -> Vec<Line<'static>> {
    let coluna = SECOES.iter().flat_map(|s| s.teclas.iter()).map(|(t, _)| largura(t)).max().unwrap_or(0) + 3;
    let resto = w.saturating_sub(coluna).max(10);
    let mut linhas = vec![];
    for (n, secao) in SECOES.iter().enumerate() {
        if n > 0 {
            linhas.push(Line::default());
        }
        linhas.push(Line::from(cortar_spans(vec![Span::styled(secao.titulo.to_uppercase(), st(p.brilho).add_modifier(Modifier::BOLD))], w)));
        for (tecla, desc) in secao.teclas {
            for (i, pedaco) in envolver(&[Span::styled(*desc, st(p.fg))], resto).into_iter().enumerate() {
                let esquerda = if i == 0 {
                    Span::styled(ajustar(&format!(" {tecla}"), coluna), st(p.acento).add_modifier(Modifier::BOLD))
                } else {
                    Span::raw(" ".repeat(coluna))
                };
                let mut v = vec![esquerda];
                v.extend(pedaco);
                linhas.push(Line::from(cortar_spans(v, w)));
            }
        }
    }
    linhas
}

/// O painel de ajuda, no meio da tela e por cima de tudo.
fn desenhar_ajuda(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let largura_painel = area.width.saturating_sub(4).min(84);
    let corpo_w = largura_painel.saturating_sub(4) as usize;
    let linhas = ajuda_linhas(&p, corpo_w);
    // Bordas e a dica de baixo: 4 linhas além do texto.
    let altura = area.height.saturating_sub(2).min(linhas.len() as u16 + 4);
    let r = Rect::new(area.x + (area.width - largura_painel) / 2, area.y + (area.height - altura) / 2, largura_painel, altura);
    app.area_ajuda = r;
    f.render_widget(Clear, r);
    let b = bloco("AJUDA", st(p.brilho), st(p.brilho).add_modifier(Modifier::BOLD), Style::default().bg(p.superficie2));
    let dentro = b.inner(r);
    f.render_widget(b, r);
    let visiveis = dentro.height.saturating_sub(2) as usize;
    let maximo = linhas.len().saturating_sub(visiveis);
    app.ajuda_rolagem = app.ajuda_rolagem.min(maximo);
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), visiveis as u16);
    linhas_em(f, corpo, linhas.into_iter().skip(app.ajuda_rolagem).take(visiveis).collect());
    let mut dica = "esc fecha".to_string();
    if maximo > 0 {
        dica.push_str(&format!(" · ↑↓ PgUp PgDn rolam · {}/{}", app.ajuda_rolagem + visiveis, maximo + visiveis));
    }
    let y = dentro.y + dentro.height.saturating_sub(1);
    linhas_em(f, Rect::new(corpo.x, y, corpo.width, 1), vec![Line::from(Span::styled(cortar(&dica, corpo.width as usize), st(p.apagado)))]);
}

/// O seletor de tema do ``F9`` (``super::seletor_temas``), no meio da tela e por cima de tudo. A
/// tela em volta já está no tema em destaque: a caixa é desenhada com as cores dele também.
fn desenhar_temas(f: &mut Frame, app: &mut App, area: Rect) {
    let p = app.paleta;
    let pasta = app.pasta_temas();
    let casa = std::env::var("HOME").unwrap_or_default();
    let pasta = match pasta.strip_prefix(&casa) {
        Ok(resto) if !casa.is_empty() => format!("~/{}/", resto.display()),
        _ => format!("{}/", pasta.display()),
    };
    let Some(s) = app.seletor_temas.as_mut() else { return };
    let largura_caixa = area.width.saturating_sub(4).min(64);
    let w = largura_caixa.saturating_sub(4) as usize;
    let mut defeitos: Vec<Line<'static>> = s
        .lista
        .defeitos
        .iter()
        .map(|d| {
            let nome = d.arquivo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Line::from(cortar_spans(vec![Span::styled(format!("⚠ {nome}: "), st(p.aviso)), Span::styled(d.motivo.clone(), st(p.apagado))], w))
        })
        .collect();
    // Mais de 4 arquivos com defeito: a última linha diz quantos ficaram de fora.
    if defeitos.len() > 4 {
        let resto = defeitos.len() - 3;
        defeitos.truncate(3);
        defeitos.push(Line::from(Span::styled(cortar(&format!("⚠ e mais {resto} arquivos com defeito"), w), st(p.aviso))));
    }
    // Bordas, a linha em branco antes do pé, a pasta e a dica: 5 linhas além dos temas e dos
    // defeitos, e cada parte com pelo menos uma linha.
    let fixas = 5 + defeitos.len().min(4) as u16 + (!defeitos.is_empty()) as u16;
    let cabem = area.height.saturating_sub(2 + fixas).max(1) as usize;
    let visiveis = s.lista.temas.len().min(cabem);
    s.pagina = visiveis.max(1);
    if s.destaque < s.rolagem {
        s.rolagem = s.destaque;
    } else if s.destaque >= s.rolagem + visiveis {
        s.rolagem = s.destaque + 1 - visiveis;
    }
    let altura = (visiveis as u16 + fixas).min(area.height.saturating_sub(2));
    let r = Rect::new(area.x + (area.width - largura_caixa) / 2, area.y + (area.height.saturating_sub(altura)) / 2, largura_caixa, altura);
    app.area_temas = r;
    f.render_widget(Clear, r);
    let fundo = Style::default().bg(p.superficie2);
    let b = bloco("TEMA", st(p.acento), st(p.brilho).add_modifier(Modifier::BOLD), fundo);
    let dentro = b.inner(r);
    f.render_widget(b, r);
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    let largura_nome = s.lista.temas.iter().map(|t| largura(&t.nome)).max().unwrap_or(0).min(w.saturating_sub(12));
    let mut linhas = vec![];
    let mut alvos = vec![];
    for (n, t) in s.lista.temas.iter().enumerate().skip(s.rolagem).take(visiveis) {
        let em_uso = t.id == app.fosforo;
        let estilo = if n == s.destaque { Style::default().bg(p.brilho).fg(p.fundo).add_modifier(Modifier::BOLD) } else { fundo.fg(p.fg) };
        let marca = if em_uso { "✔ " } else { "  " };
        let origem = if t.arquivo.is_some() { "arquivo" } else { "" };
        let spans = vec![
            Span::styled(marca.to_string(), if n == s.destaque { estilo } else { fundo.fg(p.sucesso) }),
            Span::styled(ajustar(&t.nome, largura_nome), estilo),
            Span::styled(format!("  {origem}"), if n == s.destaque { estilo } else { fundo.fg(p.apagado) }),
        ];
        alvos.push((Rect::new(corpo.x, corpo.y + linhas.len() as u16, corpo.width, 1), Alvo::Tema(n)));
        let spans = cortar_spans(spans, w);
        linhas.push(if n == s.destaque { super::texto::preencher(spans, w, estilo) } else { Line::from(spans) });
    }
    if !defeitos.is_empty() {
        linhas.push(Line::default());
        linhas.extend(defeitos.into_iter().take(4));
    }
    linhas.push(Line::default());
    linhas.push(Line::from(Span::styled(cortar(&format!("os seus temas: {pasta}"), w), st(p.apagado))));
    linhas.push(Line::from(Span::styled(cortar("↑↓ prévia · enter usa e guarda · esc volta ao de antes", w), st(p.apagado))));
    app.alvos.extend(alvos);
    linhas_em(f, corpo, linhas);
}

fn toasts(f: &mut Frame, app: &App, area: Rect) {
    let p = app.paleta;
    let w = (area.width / 2).clamp(20, 56).min(area.width);
    let mut fundo_y = area.y + area.height.saturating_sub(1);
    for t in app.toasts.iter().rev() {
        let texto = envolver(&[span(&t.texto, st(p.fg))], (w as usize).saturating_sub(4));
        let h = texto.len() as u16 + 2;
        if fundo_y < area.y + h {
            break;
        }
        let r = Rect::new(area.x + area.width - w - 1, fundo_y - h, w, h);
        let borda = match t.sev {
            Sev::Info => st(p.info),
            Sev::Aviso => st(p.aviso),
            Sev::Erro => st(p.erro).add_modifier(Modifier::BOLD),
        };
        f.render_widget(Clear, r);
        let b = Block::bordered().border_type(BorderType::Rounded).border_style(borda).style(Style::default().bg(p.superficie2));
        let d = b.inner(r);
        f.render_widget(b, r);
        linhas_em(f, Rect::new(d.x + 1, d.y, d.width.saturating_sub(2), d.height), texto.into_iter().map(Line::from).collect());
        fundo_y -= h;
    }
}

// --------------------------------------------------------------------------- tela

pub fn desenhar(f: &mut Frame, app: &mut App) {
    // Com os alvos de cada desenho, o arrasto de um cabeçalho faz a conta que ficou para depois
    // (e acaba, se o botão já subiu). O que ela muda vai para a tela no mesmo quadro: quem chama
    // dá a tela por desenhada logo depois, e não pediria outro. O limite só protege de um laço.
    for vez in 0..4 {
        if vez > 0 {
            f.render_widget(ratatui::widgets::Clear, f.area());
        }
        app.imagens_do_quadro.clear();
        desenhar_tela(f, app);
        if !app.seguir_arrasto_grupo() {
            break;
        }
    }
    publicar_imagens(f, app);
}

/// Entrega as imagens do quadro a quem desenha os pixels. Cada uma fica só na maior faixa de
/// linhas que continuam reservadas: o que foi desenhado por cima dela (a ajuda, um aviso, o
/// "mais abaixo") fica na frente.
fn publicar_imagens(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let tela = f.buffer_mut();
    let mut finais = Vec::new();
    for mut im in std::mem::take(&mut app.imagens_do_quadro) {
        let (x, y, w, h) = im.visivel;
        let inteiras: Vec<bool> =
            (y..y + h).map(|yy| (x..x + w).all(|xx| tela.cell((xx, yy)).is_some_and(super::imagem::celula_reservada))).collect();
        if let Some((inicio, n)) = faixa_intacta(&inteiras) {
            im.visivel = (x, y + inicio as u16, w, n as u16);
            finais.push(im);
        }
    }
    if let Ok(mut q) = app.quadro_imagens.lock() {
        q.trocar(finais, area.width, area.height);
    }
}

fn desenhar_tela(f: &mut Frame, app: &mut App) {
    app.alvos.clear();
    app.atualizar_entradas();
    // Os alvos que este desenho faz já mostram a lista como ela está.
    if let Some(a) = app.arrasto_grupo.as_mut() {
        a.esperando_desenho = false;
    }
    let p = app.paleta;
    let area = f.area();
    app.area_tela = area;
    f.render_widget(Block::default().style(Style::default().bg(p.fundo).fg(p.fg)), area);
    if area.height < 8 || area.width < 30 {
        f.render_widget(Paragraph::new("rtc: a janela é pequena demais"), area);
        // O seletor de tema não caberia: ele fecha, de volta ao tema de antes, e não fica pegando
        // as teclas sem aparecer.
        app.cancelar_temas();
        // Nada aparece: o terminal que sumiu não recebe teclas nem a roda do mouse.
        app.area_terminal = Rect::default();
        app.area_painel_terminal = Rect::default();
        app.terminal_sem_lugar = app.terminal_visivel().is_some();
        return;
    }
    if app.contas.is_some() {
        desenhar_contas(f, app, area);
        toasts(f, app, Rect::new(area.x, area.y, area.width, area.height.saturating_sub(1)));
        return;
    }
    let [topo, corpo, base] = Layout::vertical([Constraint::Length(1), Constraint::Min(3), Constraint::Length(1)]).areas(area);
    cabecalho(f, app, topo);
    let corpo = Rect::new(corpo.x + 1, corpo.y + 1, corpo.width.saturating_sub(2), corpo.height.saturating_sub(1));
    let (com_sessoes, com_lateral) = (corpo.width >= 84, corpo.width >= 118);
    let restricoes = [
        Constraint::Length(if com_sessoes { LARGURA_SESSOES } else { 0 }),
        Constraint::Min(30),
        Constraint::Length(if com_lateral { LARGURA_LATERAL } else { 0 }),
    ];
    let [esq, meio, dir] = Layout::horizontal(restricoes).areas(corpo);
    if com_sessoes {
        painel_sessoes(f, app, esq);
    } else {
        app.area_lista = Rect::default();
    }
    centro(f, app, meio);
    if com_lateral {
        lateral(f, app, dir);
        app.area_lateral = dir;
    } else {
        app.area_lateral = Rect::default();
    }
    rodape(f, app, base);
    marcar_selecao(f, app);
    toasts(f, app, Rect::new(area.x, area.y, area.width, area.height.saturating_sub(1)));
    if app.seletor_temas.is_some() {
        desenhar_temas(f, app, area);
    }
    if app.ajuda {
        desenhar_ajuda(f, app, area);
    }
}

/// A tela de contas (``super::contas``), no meio da tela: a lista das contas com o login de cada
/// uma, a linha da conta nova e, aberta, a caixa que pede o nome.
fn desenhar_contas(f: &mut Frame, app: &mut App, area: Rect) {
    use super::contas::{CampoConta, DICA_CONTA_NOVA, DICA_CONTAS};
    let p = app.paleta;
    let Some(t) = app.contas.clone() else { return };
    let largura_caixa = area.width.saturating_sub(4).min(72);
    let w = largura_caixa.saturating_sub(4) as usize;
    let mut linhas: Vec<Line<'static>> = vec![
        Line::from(cortar_spans(vec![chip("RTC", &p), Span::raw("  "), span("contas", st(p.brilho).add_modifier(Modifier::BOLD))], w)),
        Line::default(),
    ];
    let explicacao = "Escolha a conta das sessões. Cada conta tem login, conversas, memória e histórico só dela.";
    linhas.extend(envolver(&[span(explicacao, st(p.apagado))], w).into_iter().map(Line::from));
    linhas.push(Line::default());
    // Os alvos são guardados pela linha, e ganham a posição na tela quando a caixa tem lugar.
    let mut alvos: Vec<(usize, Alvo)> = vec![];
    let largura_nome = t.nomes.iter().map(|n| largura(n)).max().unwrap_or(0).max(12);
    for (n, nome) in t.nomes.iter().enumerate() {
        let destaque = n == t.destaque && t.nova.is_none();
        let (status, cor) = match t.status.get(nome) {
            None => ("conferindo o login…".to_string(), p.apagado),
            Some(None) => ("não deu para conferir o login".to_string(), p.apagado),
            Some(Some(s)) if !s.logado => ("sem login".to_string(), p.aviso),
            Some(Some(s)) => {
                let quem = [s.email.clone(), s.plano.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                (if quem.is_empty() { "com login".to_string() } else { quem }, p.fg)
            }
        };
        let fundo = if destaque { Style::default().bg(p.selecao) } else { Style::default() };
        let spans = vec![
            Span::styled(if destaque { " › " } else { "   " }, fundo.fg(p.brilho)),
            Span::styled(ajustar(&limpo(nome), largura_nome), fundo.fg(if destaque { p.brilho } else { p.fg }).add_modifier(Modifier::BOLD)),
            Span::styled("  ", fundo),
            Span::styled(limpo(&status), fundo.fg(cor)),
        ];
        alvos.push((linhas.len(), Alvo::Conta(n)));
        let spans = cortar_spans(spans, w);
        linhas.push(if destaque { super::texto::preencher(spans, w, fundo) } else { Line::from(spans) });
    }
    let destaque_nova = t.destaque == t.nomes.len() || t.nova.is_some();
    let fundo = if destaque_nova && t.nova.is_none() { Style::default().bg(p.selecao) } else { Style::default() };
    let spans = vec![Span::styled(if destaque_nova { " › " } else { "   " }, fundo.fg(p.brilho)), Span::styled("+ conta nova", fundo.fg(p.acento))];
    alvos.push((linhas.len(), Alvo::Conta(t.nomes.len())));
    linhas.push(if t.nova.is_none() && destaque_nova { super::texto::preencher(spans, w, fundo) } else { Line::from(spans) });

    let mut botao_criar = None;
    if let Some(form) = &t.nova {
        linhas.push(Line::default());
        for campo in [CampoConta::Nome, CampoConta::Copiar] {
            let focado = form.campo == campo;
            let rotulo = if campo == CampoConta::Nome { "nome" } else { "copiar" };
            let mut spans = vec![
                Span::raw("   "),
                Span::styled(format!("{rotulo:<7}"), if focado { st(p.brilho).add_modifier(Modifier::BOLD) } else { st(p.apagado) }),
                Span::styled(if focado { "› " } else { "  " }, st(p.brilho)),
            ];
            match campo {
                CampoConta::Nome => spans.extend(campo_de_texto(&form.nome, focado && !form.criando, &p)),
                CampoConta::Copiar => {
                    let marca = if form.copiar { "[x] " } else { "[ ] " };
                    spans.extend([Span::styled(marca, st(if form.copiar { p.sucesso } else { p.fg })), span("skills, comandos, plugins e tema da global", st(p.fg))]);
                }
            }
            alvos.push((linhas.len(), Alvo::CampoConta(campo)));
            linhas.push(Line::from(cortar_spans(spans, w)));
        }
    }
    if let Some(erro) = &t.erro {
        linhas.push(Line::default());
        for mut l in envolver(&[span(erro, st(p.erro))], w.saturating_sub(3)) {
            l.insert(0, Span::raw("   "));
            linhas.push(Line::from(l));
        }
    }
    linhas.push(Line::default());
    let dica = if t.nova.is_some() { DICA_CONTA_NOVA } else { DICA_CONTAS };
    match &t.nova {
        Some(form) => {
            let botao = if form.criando { " criando… " } else { " criar " };
            let dica = cortar(dica, w.saturating_sub(largura(botao) + 2));
            if largura(&dica) + 2 + largura(botao) <= w {
                botao_criar = Some((linhas.len(), (largura(&dica) + 2) as u16, largura(botao) as u16));
            }
            linhas.push(Line::from(vec![Span::styled(dica, st(p.apagado)), Span::raw("  "), chip(botao.trim(), &p)]));
        }
        None => linhas.push(Line::from(Span::styled(cortar(dica, w), st(p.apagado)))),
    }

    let altura = (linhas.len() as u16 + 2).min(area.height);
    let r = Rect::new(area.x + (area.width - largura_caixa) / 2, area.y + area.height.saturating_sub(altura) / 2, largura_caixa, altura);
    let b = bloco("", st(p.brilho), Style::default(), Style::default().bg(p.superficie2));
    let dentro = b.inner(r);
    f.render_widget(b, r);
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height);
    for (linha, alvo) in alvos {
        empurrar_alvo(&mut app.alvos, corpo, Rect::new(corpo.x, corpo.y + linha as u16, corpo.width, 1), alvo);
    }
    if let Some((linha, x, largura_botao)) = botao_criar {
        empurrar_alvo(&mut app.alvos, corpo, Rect::new(corpo.x + x, corpo.y + linha as u16, largura_botao, 1), Alvo::CriarConta);
    }
    linhas_em(f, corpo, linhas);
}

/// O painel de diff no lugar da conversa: o resumo no título, as linhas coloridas como no
/// cartão do Edit (``+`` na cor ``mais``, ``-`` na ``menos``) e a dica das teclas embaixo.
fn painel_diff(f: &mut Frame, app: &mut App, area: Rect) {
    use super::painel_diff::EstadoDiff;
    use rats_claude::diff::Tipo;
    let p = app.paleta;
    let focado = app.foco == Foco::Diff;
    let Some(painel) = app.diff.as_mut() else { return };
    let titulo = match &painel.estado {
        EstadoDiff::Pronto { diff: d, .. } => {
            let commits = match d.commits {
                0 => String::new(),
                1 => " · 1 commit".into(),
                n => format!(" · {n} commits"),
            };
            let arquivos = if d.arquivos.len() == 1 { "1 arquivo".to_string() } else { format!("{} arquivos", d.arquivos.len()) };
            format!("diff desde {} ({}){commits} · {arquivos} · +{} −{}", d.base, d.commit, d.mais(), d.menos())
        }
        _ => "diff".into(),
    };
    let borda = if focado { st(p.acento) } else { st(p.linha) };
    let b = bloco(&titulo, borda, st(p.apagado).add_modifier(Modifier::BOLD), Style::default().bg(p.superficie));
    let dentro = b.inner(area);
    f.render_widget(b, area);
    app.area_conversa = dentro;
    if dentro.height < 2 {
        return;
    }
    let corpo = Rect::new(dentro.x + 1, dentro.y, dentro.width.saturating_sub(2), dentro.height - 1);
    let dica_r = Rect::new(dentro.x + 1, dentro.y + dentro.height - 1, dentro.width.saturating_sub(2), 1);
    painel.altura = corpo.height as usize;
    let w = corpo.width as usize;
    let linhas: Vec<Line<'static>> = match &painel.estado {
        EstadoDiff::Lendo => vec![Line::from(span("lendo o diff…", st(p.apagado)))],
        EstadoDiff::ForaDoGit => vec![Line::from(span("a pasta desta sessão não é um repositório git", st(p.apagado)))],
        EstadoDiff::Erro(e) => vec![Line::from(span(&cortar(&format!("não consegui ler o diff: {e}"), w), st(p.erro)))],
        EstadoDiff::Pronto { linhas, .. } if linhas.is_empty() => {
            vec![Line::from(span("nada mudou desde a base", st(p.apagado)))]
        }
        EstadoDiff::Pronto { linhas, .. } => linhas
            .iter()
            .skip(painel.rolagem)
            .take(corpo.height as usize)
            .map(|(tipo, texto)| {
                let texto = cortar(&limpo(&texto.replace('\t', "    ")), w);
                let estilo = match tipo {
                    Tipo::Arquivo => st(p.brilho).bg(p.superficie2).add_modifier(Modifier::BOLD),
                    Tipo::Trecho => st(p.info),
                    Tipo::Mais => st(p.mais),
                    Tipo::Menos => st(p.menos),
                    Tipo::Contexto => st(p.fg),
                    Tipo::Nota => st(p.apagado).add_modifier(Modifier::ITALIC),
                };
                // O cabeçalho do arquivo ocupa a linha toda, como uma faixa.
                let texto = if *tipo == Tipo::Arquivo { format!("{texto}{}", " ".repeat(w.saturating_sub(largura(&texto)))) } else { texto };
                Line::from(span(&texto, estilo))
            })
            .collect(),
    };
    linhas_em(f, corpo, linhas);
    let total = painel.total();
    let posicao = if total > corpo.height as usize { format!("{}–{} de {total} · ", painel.rolagem + 1, (painel.rolagem + corpo.height as usize).min(total)) } else { String::new() };
    let dica = format!("{posicao}↑↓ pgup pgdn rolam · tab arquivo seguinte · shift+tab anterior · r relê · esc ou ^d fecha");
    f.render_widget(Paragraph::new(Span::styled(cortar(&dica, dica_r.width as usize), st(p.apagado))), dica_r);
}

/// Guarda a tela como está (é dela que sai o texto copiado) e inverte as cores das células
/// selecionadas.
fn marcar_selecao(f: &mut Frame, app: &mut App) {
    // Com a tela redimensionada, o painel da seleção não existe mais como era, e o destaque
    // cairia sobre outro texto: a seleção sai.
    let paineis = [app.area_conversa, app.area_terminal, app.area_lista, app.area_lateral, app.area_tela];
    if app.selecao.is_some_and(|s| !paineis.contains(&s.area)) {
        app.selecao = None;
    }
    let Some(sel) = app.selecao else {
        app.tela_da_selecao = None;
        return;
    };
    let tela = f.buffer_mut();
    app.tela_da_selecao = Some(tela.clone());
    if !sel.arrastou {
        return;
    }
    let a = sel.area.intersection(tela.area);
    for y in a.top()..a.bottom() {
        for x in a.left()..a.right() {
            if sel.contem(x, y)
                && let Some(c) = tela.cell_mut((x, y))
            {
                c.modifier.insert(Modifier::REVERSED);
            }
        }
    }
}
