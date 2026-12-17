//! Markdown das respostas do Claude em linhas de terminal. As cores seguem os ``markup.*`` do
//! tema: títulos no ``brilho``, e negrito, itálico, links, citações e marcadores nos papéis da
//! paleta (``rats_claude::tema``).
//!
//! Os links para outras sessões (``[nome](sessao:id)``, e os ids soltos que batem com uma sessão,
//! em ``rats_claude::link_sessao``) saem com a linha e as colunas onde caíram, para a conversa
//! os tornar clicáveis. Cada pedaço de texto leva o índice do link dele pela quebra de linha e
//! pelas células da tabela, porque um link pode quebrar em duas linhas.
//!
//! Onde a tela desenha imagens (``Recursos::celula``), as imagens de arquivos locais
//! (``![](caminho)``) e os blocos ``mermaid`` já desenhados reservam um retângulo de linhas
//! (``super::imagem``) e saem na lista ``imagens``; no terminal, a imagem fica como texto e o
//! diagrama, como código.
//!
//! Cada bloco de código já fechado ganha um botão ``copiar`` no canto direito da primeira linha
//! (numa linha própria em cima, quando a primeira não deixa espaço), que sai na lista
//! ``botoes_copiar`` com o código inteiro, sem as quebras que a largura da tela fez.

use std::sync::Arc;

use rats_claude::imagens::{Celula, ImagemTela, RefImagem, Regiao};
use rats_claude::link_sessao::{self, ids_no_texto};
use rats_claude::mermaid::{DICA_INSTALAR, EstadoDiagrama};
use rats_claude::realce::{self, Papel};
use rats_claude::tema::Paleta;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::imagem::{pedaco_reservado, regiao};
use super::texto::{cortar, envolver_com_origem, envolver_duro, envolver_duro_spans, largura, largura_spans, limpo, preencher};

/// Um pedaço de texto e, quando ele faz parte de um link para uma sessão, o índice do link.
type Marcado = (Span<'static>, Option<usize>);

fn largura_marcados(m: &[Marcado]) -> usize {
    m.iter().map(|(s, _)| largura(&s.content)).sum()
}

fn sem_link(spans: Vec<Span<'static>>) -> Vec<Marcado> {
    spans.into_iter().map(|s| (s, None)).collect()
}

/// Quebra por palavras sem perder o link de cada pedaço.
fn envolver_marcados(m: &[Marcado], max: usize) -> Vec<Vec<Marcado>> {
    let spans: Vec<Span<'static>> = m.iter().map(|(s, _)| s.clone()).collect();
    envolver_com_origem(&spans, max).into_iter().map(|l| l.into_iter().map(|(s, n)| (s, m[n].1)).collect()).collect()
}

/// Corta uma linha em ``max`` colunas, terminando com "…" quando não cabe.
fn cortar_marcados(m: Vec<Marcado>, max: usize) -> Vec<Marcado> {
    let mut saida = Vec::new();
    let mut w = 0;
    for (s, link) in m {
        let sw = largura(&s.content);
        if w + sw <= max {
            w += sw;
            saida.push((s, link));
            continue;
        }
        let resto = max - w;
        if resto > 0 {
            saida.push((Span::styled(cortar(&s.content, resto), s.style), link));
        }
        break;
    }
    saida
}

/// Onde caiu um link para uma sessão: linha e colunas ``[x0, x1)`` do desenho, e o id (inteiro
/// ou só o começo, em minúsculas).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSessao {
    pub linha: usize,
    pub x0: usize,
    pub x1: usize,
    pub id: String,
}

/// O botão ``copiar`` de um bloco de código: linha e colunas ``[x0, x1)`` do desenho, e o
/// código. O ``Arc`` deixa barato copiar o alvo a cada desenho da tela.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotaoCopiar {
    pub linha: usize,
    pub x0: usize,
    pub x1: usize,
    pub codigo: Arc<str>,
}

/// O texto do botão de copiar dos blocos de código.
pub const ROTULO_COPIAR: &str = " copiar ";

pub struct Markdown {
    pub linhas: Vec<Line<'static>>,
    pub links: Vec<LinkSessao>,
    /// As imagens, com a linha e a coluna onde caíram.
    pub imagens: Vec<Regiao>,
    /// O botão ``copiar`` de cada bloco de código fechado.
    pub botoes_copiar: Vec<BotaoCopiar>,
}

/// O que o markdown precisa saber de fora para desenhar imagens e diagramas.
pub struct Recursos<'a> {
    /// O tamanho da célula em pixels, onde a tela desenha imagens; ``None`` no terminal.
    pub celula: Option<Celula>,
    /// A altura máxima de uma imagem, em linhas.
    pub max_linhas: usize,
    /// A pasta da sessão: os caminhos relativos das imagens partem dela.
    pub pasta: &'a str,
    /// O texto já chegou inteiro. Enquanto ele chega, um bloco ``mermaid`` pode estar pela
    /// metade, e fica como código.
    pub completo: bool,
    /// Onde está o diagrama de um código ``mermaid`` (e, se ainda não foi pedido, pede).
    pub diagrama: &'a dyn Fn(&str) -> EstadoDiagrama,
}

#[cfg(test)]
fn sem_diagrama(_: &str) -> EstadoDiagrama {
    EstadoDiagrama::SemMmdc
}

#[cfg(test)]
impl Recursos<'_> {
    /// Sem imagens: o terminal e os testes que só olham o texto.
    pub const SO_TEXTO: Recursos<'static> = Recursos { celula: None, max_linhas: 0, pasta: "", completo: true, diagrama: &sem_diagrama };
}

/// O caminho com o ``~`` do começo trocado pela pasta pessoal; ``None`` quando ele não é
/// absoluto.
fn absoluto(caminho: &str, casa: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    match caminho.strip_prefix('~') {
        Some(resto) if resto.is_empty() || resto.starts_with('/') => Some(casa?.join(resto.trim_start_matches('/'))),
        _ => caminho.starts_with('/').then(|| std::path::PathBuf::from(caminho)),
    }
}

/// O arquivo de imagem local de um ``![](destino)``: caminho absoluto, ``~/``, ``file://`` ou
/// relativo à pasta da sessão. Endereços da rede ficam de fora. A pasta da conversa vem
/// encurtada (``~/Projects/x``), e o ``~`` dela também é trocado.
fn imagem_local(destino: &str, pasta: &str) -> Option<RefImagem> {
    let d = destino.trim();
    if d.is_empty() || (d.contains("://") && !d.starts_with("file://")) {
        return None;
    }
    let d = d.strip_prefix("file://").unwrap_or(d);
    let casa = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let caminho = match absoluto(d, casa.as_deref()) {
        Some(c) => c,
        None => absoluto(pasta, casa.as_deref())?.join(d),
    };
    ImagemTela::de_arquivo(&caminho, 1)
}

/// A cor que a paleta dá a um papel do realce de sintaxe. Fica aqui para o comando do Bash, no
/// cartão das ferramentas, sair nas mesmas cores dos blocos de código.
pub fn cor_do_papel(p: &Paleta, papel: Papel) -> Color {
    match papel {
        Papel::Texto => p.fg,
        Papel::PalavraChave => p.sintaxe_chave,
        Papel::Cadeia => p.sintaxe_cadeia,
        Papel::Numero => p.sintaxe_numero,
        Papel::Comentario => p.sintaxe_comentario,
        Papel::Funcao => p.sintaxe_funcao,
        Papel::Tipo => p.sintaxe_tipo,
    }
}

struct Tabela {
    alinhamentos: Vec<Alignment>,
    linhas: Vec<Vec<Vec<Marcado>>>,
    cabecalho: usize,
    celula: Vec<Marcado>,
    linha: Vec<Vec<Marcado>>,
}

struct Desenho<'p> {
    p: &'p Paleta,
    rec: &'p Recursos<'p>,
    imagens: Vec<Regiao>,
    /// Dentro de um ``![texto](arquivo)`` que vai sair como imagem: o texto não aparece.
    imagem_aberta: Option<RefImagem>,
    /// A linguagem do bloco de código aberto (``rust``, ``mermaid``…).
    linguagem: String,
    /// O bloco de código que está sendo fechado ainda está chegando: fica sem realce.
    sem_realce: bool,
    /// Uma imagem acabou de sair numa faixa própria: o espaço que vinha depois dela no texto
    /// não abre a linha seguinte.
    apos_imagem: bool,
    largura: usize,
    saida: Vec<Line<'static>>,
    inline: Vec<Marcado>,
    estilos: Vec<Style>,
    listas: Vec<Option<u64>>,
    recuos: Vec<usize>,
    marcador: Option<String>,
    citacao: usize,
    codigo: Option<String>,
    tabela: Option<Tabela>,
    link: Option<String>,
    /// O índice em ``ids_links`` do link ``sessao:`` aberto agora.
    link_sessao: Option<usize>,
    /// O id de cada link para sessão, na ordem em que apareceram.
    ids_links: Vec<String>,
    links: Vec<LinkSessao>,
    botoes_copiar: Vec<BotaoCopiar>,
    /// As sessões conhecidas, em ordem: os ids soltos no texto que batem com uma delas viram link.
    ids: &'p [String],
    /// Dentro de um título: o negrito e o itálico não trocam a cor dele.
    titulo: bool,
}

impl<'p> Desenho<'p> {
    fn estilo(&self) -> Style {
        self.estilos.iter().fold(Style::default().fg(self.p.fg), |a, b| a.patch(*b))
    }

    /// Põe uma linha na saída e anota as colunas dos links dela. Os pedaços seguidos do mesmo
    /// link viram um alvo só.
    fn linha(&mut self, pedacos: Vec<Marcado>) {
        let n = self.saida.len();
        let mut x = 0;
        let mut spans = Vec::with_capacity(pedacos.len());
        for (s, link) in pedacos {
            let w = largura(&s.content);
            if let Some(k) = link.filter(|_| w > 0) {
                match self.links.last_mut() {
                    Some(l) if l.linha == n && l.x1 == x && l.id == self.ids_links[k] => l.x1 += w,
                    _ => self.links.push(LinkSessao { linha: n, x0: x, x1: x + w, id: self.ids_links[k].clone() }),
                }
            }
            x += w;
            spans.push(s);
        }
        self.saida.push(Line::from(spans));
    }

    fn empurrar(&mut self, m: Marcado) {
        match &mut self.tabela {
            Some(tab) => tab.celula.push(m),
            None => self.inline.push(m),
        }
    }

    /// Texto fora de um link: os ids soltos que batem com uma sessão viram link para ela.
    fn com_ids_soltos(&mut self, t: String, estilo: Style) {
        let achados = ids_no_texto(&t, self.ids);
        let mut desde = 0;
        let estilo_link = estilo.fg(self.p.link).add_modifier(Modifier::UNDERLINED);
        for (faixa, id) in achados {
            if faixa.start > desde {
                self.empurrar((Span::styled(t[desde..faixa.start].to_string(), estilo), None));
            }
            self.ids_links.push(id);
            let k = self.ids_links.len() - 1;
            self.empurrar((Span::styled(t[faixa.clone()].to_string(), estilo_link), Some(k)));
            desde = faixa.end;
        }
        if desde < t.len() || desde == 0 {
            self.empurrar((Span::styled(t[desde..].to_string(), estilo), None));
        }
    }

    fn separar(&mut self) {
        if !self.listas.is_empty() {
            return;
        }
        if self.saida.last().map(|l| largura_spans(&l.spans) > 0 || !l.spans.is_empty()).unwrap_or(false) {
            self.saida.push(Line::default());
        }
    }

    fn prefixos(&mut self) -> (Vec<Span<'static>>, Vec<Span<'static>>) {
        let mut primeiro = Vec::new();
        let mut resto = Vec::new();
        if self.citacao > 0 {
            let barra = Span::styled("▌ ".repeat(self.citacao), Style::default().fg(self.p.marcador));
            primeiro.push(barra.clone());
            resto.push(barra);
        }
        if !self.recuos.is_empty() {
            let todos: usize = self.recuos.iter().sum();
            let antes: usize = self.recuos[..self.recuos.len() - 1].iter().sum();
            match self.marcador.take() {
                Some(m) => {
                    primeiro.push(Span::raw(" ".repeat(antes)));
                    primeiro.push(Span::styled(m, Style::default().fg(self.p.marcador)));
                }
                None => primeiro.push(Span::raw(" ".repeat(todos))),
            }
            resto.push(Span::raw(" ".repeat(todos)));
        }
        (primeiro, resto)
    }

    fn despejar(&mut self) {
        if self.inline.is_empty() {
            return;
        }
        let pedacos = std::mem::take(&mut self.inline);
        let (primeiro, resto) = self.prefixos();
        let espaco = self.largura.saturating_sub(largura_spans(&resto)).max(4);
        for (i, linha) in envolver_marcados(&pedacos, espaco).into_iter().enumerate() {
            let mut l = sem_link(if i == 0 { primeiro.clone() } else { resto.clone() });
            l.extend(linha);
            self.linha(l);
        }
    }

    fn texto(&mut self, t: &str) {
        let t = if self.apos_imagem {
            let resto = t.trim_start();
            if resto.is_empty() {
                return;
            }
            self.apos_imagem = false;
            resto
        } else {
            t
        };
        let estilo = self.estilo();
        if self.link.is_some() {
            let link = self.link_sessao;
            self.empurrar((Span::styled(limpo(t), estilo), link));
        } else {
            self.com_ids_soltos(limpo(t), estilo);
        }
    }

    fn marcador_de_item(&mut self) -> String {
        let nivel = self.listas.len().saturating_sub(1);
        match self.listas.last_mut() {
            Some(Some(n)) => {
                let m = format!("{n}. ");
                *n += 1;
                m
            }
            _ => format!("{} ", ["•", "◦", "▪"][nivel % 3]),
        }
    }

    /// O bloco de código num fundo próprio, com o realce da ``linguagem`` quando ela é conhecida;
    /// sem ela, o código fica numa cor só, como antes do realce.
    fn bloco_de_codigo(&mut self, codigo: String, linguagem: &str) {
        let (_, resto) = self.prefixos();
        let p = self.p;
        let fundo = Style::default().bg(p.fundo);
        let util = self.largura.saturating_sub(largura_spans(&resto) + 2).max(4);
        let codigo = codigo.strip_suffix('\n').unwrap_or(&codigo).to_string();
        // O bloco que ainda está chegando fica sem realce: a cada pedaço novo ele seria lido de
        // novo pelas gramáticas inteiro, e um bloco longo travaria a tela.
        let realcado = if self.sem_realce { None } else { realce::realcar(&codigo, linguagem) };
        let mut linhas: Vec<Vec<Span<'static>>> = match realcado {
            Some(linhas) => linhas.iter().map(|l| l.iter().map(|(papel, t)| Span::styled(limpo(t), fundo.fg(cor_do_papel(p, *papel)))).collect()).collect(),
            None => codigo.split('\n').map(|l| vec![Span::styled(limpo(l), fundo.fg(p.brilho))]).collect(),
        };
        // As gramáticas não contam a linha vazia do fim (nem a de um bloco vazio).
        linhas.resize_with(linhas.len().max(codigo.split('\n').count()), Vec::new);
        let mut saida: Vec<Vec<Span<'static>>> = Vec::new();
        for linha in linhas {
            for pedaco in envolver_duro_spans(&linha, util) {
                let mut l = resto.clone();
                l.push(Span::styled(" ", fundo));
                l.extend(pedaco);
                saida.push(l);
            }
        }
        // O bloco que ainda está chegando não tem o botão: copiaria só um pedaço do código. O
        // vazio (a cerca acabou de abrir) também não, porque não teria o que copiar.
        if !self.sem_realce && !codigo.trim().is_empty() {
            self.botao_copiar(&mut saida, &resto, codigo);
        }
        for l in saida {
            let total = self.largura;
            self.saida.push(preencher(l, total, fundo));
        }
    }

    /// Põe o botão ``copiar`` no canto direito da primeira linha do bloco (``linhas``, ainda sem o
    /// fundo até o fim). Quando o código dessa linha chega perto do canto, o botão vai numa linha
    /// do bloco só para ele, em cima, e não cobre o código.
    fn botao_copiar(&mut self, linhas: &mut Vec<Vec<Span<'static>>>, resto: &[Span<'static>], codigo: String) {
        let fundo = Style::default().bg(self.p.fundo);
        // O botão fica a uma coluna do canto, e a pelo menos duas do código.
        let x1 = self.largura.saturating_sub(1);
        let Some(x0) = x1.checked_sub(largura(ROTULO_COPIAR)).filter(|x0| *x0 > largura_spans(resto)) else { return };
        if linhas.first().is_none_or(|l| largura_spans(l) + 2 > x0) {
            let mut l = resto.to_vec();
            l.push(Span::styled(" ", fundo));
            linhas.insert(0, l);
        }
        let l = &mut linhas[0];
        l.push(Span::styled(" ".repeat(x0 - largura_spans(l)), fundo));
        l.push(Span::styled(ROTULO_COPIAR, Style::default().fg(self.p.acento).bg(self.p.superficie2)));
        self.botoes_copiar.push(BotaoCopiar { linha: self.saida.len(), x0, x1, codigo: codigo.into() });
    }

    /// Reserva as linhas de uma imagem, no recuo da lista ou da citação em que ela está.
    fn bloco_imagem(&mut self, imagem: &RefImagem) {
        let Some(celula) = self.rec.celula else { return };
        let (_, resto) = self.prefixos();
        let x = largura_spans(&resto);
        let r = regiao(imagem, celula, self.saida.len(), x, self.largura.saturating_sub(x).max(1), self.rec.max_linhas.max(1));
        for _ in 0..r.linhas {
            let mut l = resto.clone();
            l.push(pedaco_reservado(r.colunas, Style::default()));
            self.saida.push(Line::from(l));
        }
        self.imagens.push(r);
    }

    /// Uma linha apagada embaixo de um bloco, com o que aconteceu com ele.
    fn nota(&mut self, t: &str) {
        let (_, resto) = self.prefixos();
        let w = self.largura.saturating_sub(largura_spans(&resto)).max(4);
        let estilo = Style::default().fg(self.p.apagado).add_modifier(Modifier::ITALIC);
        for pedaco in envolver_duro(&limpo(t), w) {
            let mut l = resto.clone();
            l.push(Span::styled(pedaco, estilo));
            self.saida.push(Line::from(l));
        }
    }

    /// O fim de um bloco de código. O ``mermaid``, onde a tela desenha imagens e com o texto
    /// inteiro, vira o diagrama; até ele ficar pronto, ou se não sair, fica o código e uma nota.
    fn fechar_codigo(&mut self, codigo: String) {
        let linguagem = std::mem::take(&mut self.linguagem);
        if linguagem != "mermaid" || self.rec.celula.is_none() || !self.rec.completo {
            self.bloco_de_codigo(codigo, &linguagem);
            return;
        }
        match (self.rec.diagrama)(&codigo) {
            EstadoDiagrama::Pronto(img) => self.bloco_imagem(&img),
            EstadoDiagrama::Desenhando => {
                self.bloco_de_codigo(codigo, &linguagem);
                self.nota("desenhando o diagrama…");
            }
            EstadoDiagrama::Falhou(motivo) => {
                self.bloco_de_codigo(codigo, &linguagem);
                self.nota(&format!("o diagrama não saiu: {motivo}"));
            }
            EstadoDiagrama::SemMmdc => {
                self.bloco_de_codigo(codigo, &linguagem);
                self.nota(DICA_INSTALAR);
            }
        }
    }

    fn desenhar_tabela(&mut self, tab: Tabela) {
        let colunas = tab.linhas.iter().map(Vec::len).max().unwrap_or(0);
        if colunas == 0 {
            return;
        }
        let (_, resto) = self.prefixos();
        let util = self.largura.saturating_sub(largura_spans(&resto));
        let mut larguras = vec![1usize; colunas];
        for linha in &tab.linhas {
            for (i, c) in linha.iter().enumerate() {
                larguras[i] = larguras[i].max(largura_marcados(c));
            }
        }
        let separadores = 3 * (colunas - 1);
        let disponivel = util.saturating_sub(separadores).max(colunas * 3);
        while larguras.iter().sum::<usize>() > disponivel {
            let (i, maior) = larguras.iter().enumerate().max_by_key(|(_, w)| **w).map(|(i, w)| (i, *w)).unwrap();
            if maior <= 3 {
                break;
            }
            larguras[i] = maior - 1;
        }
        let borda = Style::default().fg(self.p.linha);
        for (n, linha) in tab.linhas.iter().enumerate() {
            let cabeca = n < tab.cabecalho;
            let celulas: Vec<Vec<Vec<Marcado>>> = (0..colunas)
                .map(|i| {
                    let mut pedacos = linha.get(i).cloned().unwrap_or_default();
                    if cabeca {
                        for (s, _) in pedacos.iter_mut() {
                            s.style = s.style.add_modifier(Modifier::BOLD).fg(self.p.brilho);
                        }
                    }
                    envolver_marcados(&pedacos, larguras[i])
                })
                .collect();
            let altura = celulas.iter().map(Vec::len).max().unwrap_or(1);
            for k in 0..altura {
                let mut l = sem_link(resto.clone());
                for (i, cel) in celulas.iter().enumerate() {
                    if i > 0 {
                        l.push((Span::styled(" │ ", borda), None));
                    }
                    let conteudo = cortar_marcados(cel.get(k).cloned().unwrap_or_default(), larguras[i]);
                    let w = largura_marcados(&conteudo);
                    let falta = larguras[i].saturating_sub(w);
                    let (antes, depois) = match tab.alinhamentos.get(i) {
                        Some(Alignment::Right) => (falta, 0),
                        Some(Alignment::Center) => (falta / 2, falta - falta / 2),
                        _ => (0, falta),
                    };
                    l.push((Span::raw(" ".repeat(antes)), None));
                    l.extend(conteudo);
                    l.push((Span::raw(" ".repeat(depois)), None));
                }
                self.linha(l);
            }
            if cabeca && n + 1 == tab.cabecalho {
                let mut l = resto.clone();
                let partes: Vec<String> = larguras.iter().map(|w| "─".repeat(*w)).collect();
                l.push(Span::styled(partes.join("─┼─"), borda));
                self.saida.push(Line::from(l));
            }
        }
    }

    fn evento(&mut self, ev: Event<'_>) {
        let p = *self.p;
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    self.despejar();
                    self.separar();
                }
                Tag::Heading { level, .. } => {
                    self.despejar();
                    self.separar();
                    let estilo = match level {
                        HeadingLevel::H1 => Style::default().fg(p.brilho).add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                        HeadingLevel::H2 => Style::default().fg(p.brilho).add_modifier(Modifier::BOLD),
                        HeadingLevel::H3 => Style::default().fg(p.brilho).add_modifier(Modifier::BOLD),
                        _ => Style::default().fg(p.fg).add_modifier(Modifier::BOLD),
                    };
                    self.estilos.push(estilo);
                    self.titulo = true;
                }
                Tag::BlockQuote(_) => {
                    self.despejar();
                    self.separar();
                    self.citacao += 1;
                    self.estilos.push(Style::default().fg(p.citacao).add_modifier(Modifier::ITALIC));
                }
                Tag::CodeBlock(tipo) => {
                    self.despejar();
                    self.separar();
                    self.linguagem = match tipo {
                        CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or("").trim().to_lowercase(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    self.codigo = Some(String::new());
                }
                Tag::List(inicio) => {
                    self.despejar();
                    if self.listas.is_empty() {
                        self.separar();
                    }
                    self.listas.push(inicio);
                }
                Tag::Item => {
                    self.despejar();
                    let m = self.marcador_de_item();
                    self.recuos.push(largura(&m));
                    self.marcador = Some(m);
                }
                // Num link ou num título, o negrito e o itálico ficam com a cor de fora.
                Tag::Emphasis | Tag::Strong => {
                    let (cor, modo) = if matches!(tag, Tag::Emphasis) { (p.italico, Modifier::ITALIC) } else { (p.negrito, Modifier::BOLD) };
                    let estilo = Style::default().add_modifier(modo);
                    self.estilos.push(if self.link.is_some() || self.titulo { estilo } else { estilo.fg(cor) });
                }
                Tag::Strikethrough => self.estilos.push(Style::default().add_modifier(Modifier::CROSSED_OUT)),
                Tag::Link { dest_url, .. } => {
                    self.link = Some(dest_url.to_string());
                    self.link_sessao = link_sessao::destino(&dest_url).map(|id| {
                        self.ids_links.push(id);
                        self.ids_links.len() - 1
                    });
                    self.estilos.push(Style::default().fg(p.link).add_modifier(Modifier::UNDERLINED));
                }
                Tag::Image { dest_url, .. } => {
                    // Numa tabela, a imagem não cabe: fica o texto.
                    let local = if self.rec.celula.is_some() && self.tabela.is_none() { imagem_local(&dest_url, self.rec.pasta) } else { None };
                    match local {
                        Some(img) => self.imagem_aberta = Some(img),
                        None => {
                            self.texto("[imagem: ");
                            self.estilos.push(Style::default().fg(p.apagado));
                        }
                    }
                }
                Tag::Table(alinhamentos) => {
                    self.despejar();
                    self.separar();
                    self.tabela = Some(Tabela { alinhamentos, linhas: vec![], cabecalho: 0, celula: vec![], linha: vec![] });
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some(t) = &mut self.tabela {
                        t.linha.clear();
                    }
                }
                Tag::TableCell => {
                    if let Some(t) = &mut self.tabela {
                        t.celula.clear();
                    }
                }
                _ => {}
            },
            Event::End(fim) => match fim {
                TagEnd::Paragraph => self.despejar(),
                TagEnd::Heading(_) => {
                    self.despejar();
                    self.estilos.pop();
                    self.titulo = false;
                }
                TagEnd::BlockQuote(_) => {
                    self.despejar();
                    self.citacao = self.citacao.saturating_sub(1);
                    self.estilos.pop();
                }
                TagEnd::CodeBlock => {
                    if let Some(c) = self.codigo.take() {
                        self.fechar_codigo(c);
                    }
                }
                TagEnd::List(_) => {
                    self.despejar();
                    self.listas.pop();
                }
                TagEnd::Item => {
                    self.despejar();
                    if self.marcador.take().is_some() {
                        // Item vazio: ainda mostra o marcador.
                        let m = self.marcador_vazio();
                        self.saida.push(m);
                    }
                    self.recuos.pop();
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                    self.estilos.pop();
                }
                TagEnd::Link => {
                    self.estilos.pop();
                    self.link = None;
                    self.link_sessao = None;
                }
                TagEnd::Image => match self.imagem_aberta.take() {
                    // A imagem vai numa faixa própria: o texto de antes fecha a linha dele.
                    Some(img) => {
                        self.despejar();
                        self.bloco_imagem(&img);
                        self.apos_imagem = true;
                    }
                    None => {
                        self.estilos.pop();
                        self.texto("]");
                    }
                },
                TagEnd::TableCell => {
                    if let Some(t) = &mut self.tabela {
                        let c = std::mem::take(&mut t.celula);
                        t.linha.push(c);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = &mut self.tabela {
                        let l = std::mem::take(&mut t.linha);
                        t.linhas.push(l);
                        t.cabecalho = t.linhas.len();
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = &mut self.tabela {
                        let l = std::mem::take(&mut t.linha);
                        t.linhas.push(l);
                    }
                }
                TagEnd::Table => {
                    if let Some(t) = self.tabela.take() {
                        self.desenhar_tabela(t);
                    }
                }
                _ => {}
            },
            Event::Text(_) | Event::Code(_) if self.imagem_aberta.is_some() => {}
            Event::Text(t) => match &mut self.codigo {
                Some(c) => c.push_str(&t),
                None => self.texto(&t),
            },
            Event::Code(t) => {
                let estilo = Style::default().fg(p.brilho).bg(p.superficie2);
                if self.link.is_some() {
                    // Num link para sessão, o código também sai como link (é ele que se clica).
                    let link = self.link_sessao;
                    let estilo = if link.is_some() { estilo.fg(p.link).add_modifier(Modifier::UNDERLINED) } else { estilo };
                    self.empurrar((Span::styled(limpo(&t), estilo), link));
                } else {
                    self.com_ids_soltos(limpo(&t), estilo);
                }
            }
            Event::Html(t) | Event::InlineHtml(t) => {
                let estilo = Style::default().fg(p.apagado);
                match &mut self.codigo {
                    Some(c) => c.push_str(&t),
                    None => self.empurrar((Span::styled(limpo(t.trim_end_matches('\n')), estilo), None)),
                }
            }
            Event::SoftBreak => self.texto(" "),
            Event::HardBreak => self.texto("\n"),
            Event::Rule => {
                self.despejar();
                self.separar();
                let (_, resto) = self.prefixos();
                let w = self.largura.saturating_sub(largura_spans(&resto));
                let mut l = resto;
                l.push(Span::styled("─".repeat(w), Style::default().fg(p.apagado)));
                self.saida.push(Line::from(l));
            }
            Event::TaskListMarker(feito) => self.texto(if feito { "[x] " } else { "[ ] " }),
            Event::FootnoteReference(r) => self.texto(&format!("[{r}]")),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.texto(&t),
        }
    }

    fn marcador_vazio(&mut self) -> Line<'static> {
        let antes: usize = self.recuos[..self.recuos.len().saturating_sub(1)].iter().sum();
        Line::from(vec![Span::raw(" ".repeat(antes)), Span::styled("•", Style::default().fg(self.p.marcador))])
    }
}

/// O markdown em linhas de até ``largura`` colunas, com os links para sessões. ``ids`` são as
/// sessões conhecidas, em ordem.
#[cfg(test)]
pub fn desenhar(texto: &str, largura: usize, p: &Paleta, ids: &[String]) -> Markdown {
    desenhar_com(texto, largura, p, ids, &Recursos::SO_TEXTO)
}

/// O mesmo que ``desenhar``, com as imagens e os diagramas que ``rec`` permite.
pub fn desenhar_com(texto: &str, largura: usize, p: &Paleta, ids: &[String], rec: &Recursos) -> Markdown {
    let mut d = Desenho {
        p,
        rec,
        imagens: Vec::new(),
        imagem_aberta: None,
        linguagem: String::new(),
        apos_imagem: false,
        sem_realce: false,
        largura: largura.max(8),
        saida: Vec::new(),
        inline: Vec::new(),
        estilos: Vec::new(),
        listas: Vec::new(),
        recuos: Vec::new(),
        marcador: None,
        citacao: 0,
        codigo: None,
        tabela: None,
        link: None,
        link_sessao: None,
        ids_links: Vec::new(),
        links: Vec::new(),
        botoes_copiar: Vec::new(),
        ids,
        titulo: false,
    };
    let opcoes = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    // Os pedaços de texto seguidos (uma entidade, um escape) chegam juntos: um id colado numa
    // letra que veio de um deles continua colado.
    let eventos: Vec<Event> = TextMergeStream::new(Parser::new_ext(texto, opcoes)).collect();
    // Enquanto o Claude escreve, um bloco de código no fim sem a cerca de fechar ainda está
    // chegando (o parser o fecha sozinho no fim do texto).
    let ultima = texto.trim_end().lines().last().unwrap_or("").trim_start();
    let aberto_no_fim = !rec.completo && !(ultima.starts_with("```") || ultima.starts_with("~~~"));
    // Numa lista ou numa citação, o bloco que chega ainda é seguido pelo fim do item ou da
    // citação: ele é o último bloco quando nada além de fins vem depois dele.
    let ultimo_conteudo = eventos.iter().rposition(|e| !matches!(e, Event::End(_)));
    for (i, ev) in eventos.into_iter().enumerate() {
        d.sem_realce = aberto_no_fim && ultimo_conteudo.is_none_or(|u| i > u) && matches!(ev, Event::End(TagEnd::CodeBlock));
        d.evento(ev);
    }
    if let Some(c) = d.codigo.take() {
        let linguagem = std::mem::take(&mut d.linguagem);
        d.sem_realce = true;
        d.bloco_de_codigo(c, &linguagem); // bloco ainda aberto enquanto o Claude escreve
    }
    d.despejar();
    // As linhas em branco do fim saem, menos as de uma imagem.
    let fim_imagens = d.imagens.iter().map(|r| r.linha + r.linhas).max().unwrap_or(0);
    while d.saida.len() > fim_imagens && d.saida.last().map(|l| l.spans.iter().all(|s| s.content.trim().is_empty())).unwrap_or(false) {
        d.saida.pop();
    }
    let total = d.saida.len();
    d.links.retain(|l| l.linha < total);
    Markdown { linhas: d.saida, links: d.links, imagens: d.imagens, botoes_copiar: d.botoes_copiar }
}

#[cfg(test)]
mod testes {
    use super::*;
    use rats_claude::tema::paleta;

    fn texto(linhas: &[Line<'static>]) -> Vec<String> {
        linhas.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect::<String>().trim_end().to_string()).collect()
    }

    /// A primeira linha de um bloco de código numa ``largura``, com o botão de copiar no canto.
    fn com_botao(linha: &str, largura: usize) -> String {
        format!("{linha:<0$} copiar", largura - 9)
    }

    #[test]
    fn paragrafos_listas_e_codigo() {
        let p = paleta("ambar");
        let md = "# Título\n\nUm parágrafo **forte**.\n\n- um\n- dois\n  1. a\n\n```rust\nfn main() {}\n```";
        let t = texto(&desenhar(md, 40, &p, &[]).linhas);
        assert_eq!(t, vec!["Título", "", "Um parágrafo forte.", "", "• um", "• dois", "  1. a", "", &com_botao(" fn main() {}", 40)]);
    }

    #[test]
    fn tabela() {
        let p = paleta("ambar");
        let t = texto(&desenhar("| a | b |\n|---|--:|\n| x | 10 |", 40, &p, &[]).linhas);
        assert_eq!(t, vec!["a │  b", "──┼───", "x │ 10"]);
    }

    #[test]
    fn quebra_na_largura() {
        let p = paleta("ambar");
        let t = texto(&desenhar("uma frase comprida demais", 10, &p, &[]).linhas);
        assert!(t.iter().all(|l| largura(l) <= 10));
        assert_eq!(t.len(), 3);
    }

    /// No Dracula, cada elemento do markdown tem a cor do ``markup.*`` dele no tema do VS Code.
    #[test]
    fn cores_do_dracula() {
        let p = paleta("dracula");
        let linhas = desenhar("# T\n\nUm **forte**, um *leve* e um [link](u).\n\n- item\n\n> citação", 60, &p, &[]).linhas;
        let cor = |t: &str| linhas.iter().flat_map(|l| l.spans.iter()).find(|s| s.content.contains(t)).and_then(|s| s.style.fg);
        assert_eq!(cor("T"), Some(p.brilho));
        assert_eq!(cor("forte"), Some(p.negrito));
        assert_eq!(cor("leve"), Some(p.italico));
        assert_eq!(cor("link"), Some(p.link));
        assert_eq!(cor("•"), Some(p.marcador));
        assert_eq!(cor("citação"), Some(p.citacao));
        assert_eq!(cor("▌"), Some(p.marcador));
        // Dentro de link e de título, o negrito e o itálico ficam com a cor de fora.
        let linhas = desenhar("## Passo **um**\n\n[*docs*](u)", 60, &p, &[]).linhas;
        let cor = |t: &str| linhas.iter().flat_map(|l| l.spans.iter()).find(|s| s.content.contains(t)).and_then(|s| s.style.fg);
        assert_eq!(cor("um"), Some(p.brilho));
        assert_eq!(cor("docs"), Some(p.link));
    }

    fn link(linha: usize, x0: usize, x1: usize, id: &str) -> LinkSessao {
        LinkSessao { linha, x0, x1, id: id.into() }
    }

    /// O link ``sessao:`` sai com as colunas do texto dele, também quando quebra de linha e numa
    /// tabela. Os outros links não viram alvo.
    #[test]
    fn links_para_sessoes() {
        let p = paleta("dracula");
        let m = desenhar("Veja [LAUDIA-134](sessao:843D07B1) e [docs](https://x.y).", 60, &p, &[]);
        assert_eq!(texto(&m.linhas), vec!["Veja LAUDIA-134 e docs."]);
        assert_eq!(m.links, vec![link(0, 5, 15, "843d07b1")]);
        // Quebrado em duas linhas, o link vira dois alvos.
        let m = desenhar("ab [uma sessão longa](sessao:abc)", 12, &p, &[]);
        assert_eq!(texto(&m.linhas), vec!["ab uma", "sessão longa"]);
        assert_eq!(m.links, vec![link(0, 3, 6, "abc"), link(1, 0, 12, "abc")]);
        // Na tabela, a coluna conta a célula de antes e o separador.
        let md = "| n | Sessão |\n|---|---|\n| 1 | [LAUDIA-93](sessao:d04b27e9) (gates) |";
        let m = desenhar(md, 60, &p, &[]);
        assert_eq!(texto(&m.linhas)[2], "1 │ LAUDIA-93 (gates)");
        assert_eq!(m.links, vec![link(2, 4, 13, "d04b27e9")]);
        // Código dentro do link também é o link.
        let m = desenhar("[`LAUDIA-1`](sessao:abc)", 60, &p, &[]);
        assert_eq!(m.links, vec![link(0, 0, 8, "abc")]);
        assert!(m.linhas[0].spans[0].style.add_modifier.contains(Modifier::UNDERLINED));
    }

    /// Um id solto vira link só quando bate com uma sessão conhecida, no texto e no código.
    #[test]
    fn ids_soltos_de_sessoes_conhecidas() {
        let p = paleta("dracula");
        let ids = vec!["843d07b1-1111-2222-3333-444444444444".to_string()];
        let m = desenhar("Pelos IDs (`843d07b1` e `2c49ca56`) ou 843d07b1.", 60, &p, &ids);
        assert_eq!(texto(&m.linhas), vec!["Pelos IDs (843d07b1 e 2c49ca56) ou 843d07b1."]);
        assert_eq!(m.links, vec![link(0, 11, 19, &ids[0]), link(0, 35, 43, &ids[0])]);
        let sublinhado = m.linhas[0].spans.iter().filter(|s| s.style.add_modifier.contains(Modifier::UNDERLINED)).count();
        assert_eq!(sublinhado, 2);
        // Num bloco de código, não.
        assert!(desenhar("```\n843d07b1\n```", 60, &p, &ids).links.is_empty());
        assert!(desenhar("843d07b1", 60, &p, &[]).links.is_empty());
        // Colado numa letra que veio de uma entidade ou de um escape, também não.
        assert!(desenhar("&#120;843d07b1 e x\\_843d07b1", 60, &p, &ids).links.is_empty());
    }

    /// O bloco com linguagem conhecida pinta cada pedaço com a cor do papel dele na paleta; sem
    /// linguagem, o código fica no ``brilho``, como antes. A quebra de linha leva as cores junto.
    #[test]
    fn realce_de_sintaxe_nas_cores_da_paleta() {
        let p = paleta("dracula");
        let linhas = desenhar("```rust\n// oi\nfn soma() -> u32 { 42 }\n```", 60, &p, &[]).linhas;
        let cor = |t: &str| linhas.iter().flat_map(|l| l.spans.iter()).find(|s| s.content == t).and_then(|s| s.style.fg);
        assert_eq!(cor("// oi"), Some(p.sintaxe_comentario));
        assert_eq!(cor("fn"), Some(p.sintaxe_tipo));
        assert_eq!(cor("soma"), Some(p.sintaxe_funcao));
        assert_eq!(cor("42"), Some(p.sintaxe_numero));
        let sem = desenhar("```\nfn soma()\n```", 60, &p, &[]).linhas;
        assert!(sem[0].spans.iter().filter(|s| !s.content.trim().is_empty() && s.content != ROTULO_COPIAR).all(|s| s.style.fg == Some(p.brilho)));
        let estreito = desenhar("```python\nx = \"um texto comprido\"\n```", 12, &p, &[]).linhas;
        assert_eq!(texto(&estreito), vec![&com_botao("", 12), " x = \"um te", " xto compri", " do\""]);
        assert!(estreito[2].spans.iter().any(|s| s.content == "xto compri" && s.style.fg == Some(p.sintaxe_cadeia)));
    }

    fn png(dir: &std::path::Path, nome: &str, w: u32, h: u32) -> std::path::PathBuf {
        let c = dir.join(nome);
        image::RgbaImage::new(w, h).save(&c).unwrap();
        c
    }

    /// Com células de 10×20 px, uma imagem local de 100×40 px reserva 10 colunas e 2 linhas
    /// marcadas, no recuo da lista. Sem célula (o terminal), ela fica como texto.
    #[test]
    fn imagem_local_reserva_linhas() {
        let p = paleta("dracula");
        let dir = tempfile::tempdir().unwrap();
        png(dir.path(), "a.png", 100, 40);
        let pasta = dir.path().to_str().unwrap();
        let rec = Recursos { celula: Some((10, 20)), max_linhas: 30, pasta, completo: true, diagrama: &sem_diagrama };
        let m = desenhar_com("antes ![um gráfico](a.png) depois\n\n- ![x](a.png)", 60, &p, &[], &rec);
        assert_eq!(texto(&m.linhas), vec!["antes", "", "", "depois", "", "", ""]);
        assert_eq!(m.imagens.len(), 2);
        assert_eq!((m.imagens[0].linha, m.imagens[0].coluna, m.imagens[0].colunas, m.imagens[0].linhas), (1, 0, 10, 2));
        // Na lista, a imagem fica no recuo do item, e as linhas dela não saem do fim.
        assert_eq!((m.imagens[1].linha, m.imagens[1].coluna), (5, 2));
        let reservada = &m.linhas[1].spans[0];
        assert!(reservada.style.add_modifier.contains(super::super::imagem::MARCA));
        assert_eq!(largura(&reservada.content), 10);

        let terminal = desenhar_com("![um gráfico](a.png)", 60, &p, &[], &Recursos { celula: None, ..rec });
        assert_eq!(texto(&terminal.linhas), vec!["[imagem: um gráfico]"]);
        assert!(terminal.imagens.is_empty());
        // Endereço da rede e arquivo que não existe ficam como texto.
        let rec = Recursos { celula: Some((10, 20)), max_linhas: 30, pasta, completo: true, diagrama: &sem_diagrama };
        assert_eq!(texto(&desenhar_com("![a](https://x.y/a.png) ![b](nao.png)", 60, &p, &[], &rec).linhas), vec!["[imagem: a] [imagem: b]"]);
    }

    /// O bloco que ainda está chegando fica numa cor só, e ganha o realce quando a cerca fecha ou
    /// o texto acaba. A linha vazia do fim do bloco continua lá.
    #[test]
    fn bloco_chegando_sem_realce_e_linha_vazia_do_fim() {
        let p = paleta("dracula");
        let rec = |completo| Recursos { completo, ..Recursos::SO_TEXTO };
        let cores = |md: &str, completo| -> Vec<_> {
            desenhar_com(md, 60, &p, &[], &rec(completo)).linhas[0].spans.iter().filter(|s| s.content.starts_with("fn")).map(|s| s.style.fg).collect()
        };
        assert_eq!(cores("```rust\nfn x() {}", false), vec![Some(p.brilho)]);
        assert_eq!(cores("```rust\nfn x() {}\n```", false), vec![Some(p.sintaxe_tipo)]);
        assert_eq!(cores("```rust\nfn x() {}", true), vec![Some(p.sintaxe_tipo)]);
        // Um bloco já fechado antes do que está chegando continua realçado.
        let m = desenhar_com("```rust\nfn a() {}\n```\n\n```rust\nfn b", 60, &p, &[], &rec(false));
        let fn_cor: Vec<_> = m.linhas.iter().flat_map(|l| l.spans.iter()).filter(|s| s.content.starts_with("fn")).map(|s| s.style.fg).collect();
        assert_eq!(fn_cor, vec![Some(p.sintaxe_tipo), Some(p.brilho)]);
        assert_eq!(texto(&desenhar("```rust\nx\n\n```\n\nfim", 60, &p, &[]).linhas), vec![&com_botao(" x", 60), "", "", "fim"]);
        assert_eq!(desenhar("```rust\n```\n\nfim", 60, &p, &[]).linhas.len(), 3);
    }

    /// O bloco de código fechado tem o botão ``copiar`` no canto da primeira linha, com o código
    /// inteiro (sem as quebras da largura); quando essa linha não deixa espaço, o botão vai numa
    /// linha só dele, em cima. Numa lista, o botão fica no mesmo canto. O bloco que ainda está
    /// chegando não tem botão.
    #[test]
    fn botao_copiar_nos_blocos_de_codigo() {
        let p = paleta("dracula");
        let m = desenhar("antes\n\n```sh\necho oi\nls\n```", 30, &p, &[]);
        assert_eq!(texto(&m.linhas), vec!["antes".to_string(), "".into(), com_botao(" echo oi", 30), " ls".into()]);
        assert_eq!(m.botoes_copiar, vec![BotaoCopiar { linha: 2, x0: 21, x1: 29, codigo: "echo oi\nls".into() }]);
        let botao = m.linhas[2].spans.iter().find(|s| s.content == ROTULO_COPIAR).unwrap();
        assert_eq!((botao.style.fg, botao.style.bg), (Some(p.acento), Some(p.superficie2)));
        // A primeira linha chega a duas colunas do botão: ele sobe para uma linha própria.
        let longa = "x".repeat(18);
        let m = desenhar(&format!("```\n{longa}y\nz\n```"), 30, &p, &[]);
        assert_eq!(texto(&m.linhas), vec![com_botao("", 30), format!(" {longa}y"), " z".into()]);
        assert_eq!((m.botoes_copiar[0].linha, &*m.botoes_copiar[0].codigo), (0, &*format!("{longa}y\nz")));
        let m = desenhar(&format!("```\n{longa}\n```"), 30, &p, &[]);
        assert_eq!(texto(&m.linhas), vec![com_botao(&format!(" {longa}"), 30)]);
        // O código quebrado pela largura sai inteiro no botão.
        let m = desenhar(&format!("```\n{}\n```", "a".repeat(50)), 30, &p, &[]);
        assert_eq!(&*m.botoes_copiar[0].codigo, "a".repeat(50));
        // Num item de lista, o botão fica no canto da linha inteira.
        let m = desenhar("- item\n\n  ```\n  ok\n  ```", 30, &p, &[]);
        assert_eq!(m.botoes_copiar.len(), 1);
        assert_eq!(texto(&m.linhas)[m.botoes_copiar[0].linha], com_botao("   ok", 30));
        // Chegando, sem botão; com a cerca fechada, com botão.
        let rec = Recursos { completo: false, ..Recursos::SO_TEXTO };
        assert!(desenhar_com("```sh\necho o", 30, &p, &[], &rec).botoes_copiar.is_empty());
        // Numa lista ou numa citação, o bloco que chega é seguido pelo fim do item: continua sem.
        assert!(desenhar_com("- passo\n\n  ```sh\n  cargo bu", 30, &p, &[], &rec).botoes_copiar.is_empty());
        assert!(desenhar_com("> ```sh\n> cargo bu", 30, &p, &[], &rec).botoes_copiar.is_empty());
        assert_eq!(desenhar_com("- passo\n\n  ```sh\n  ls\n  ```\n- outro", 30, &p, &[], &rec).botoes_copiar.len(), 1);
        // A cerca que acabou de abrir parece uma que fecha: o bloco vazio não tem botão.
        assert!(desenhar_com("veja:\n\n```sh", 30, &p, &[], &rec).botoes_copiar.is_empty());
        assert_eq!(desenhar_com("```sh\necho oi\n```\n\nmais", 30, &p, &[], &rec).botoes_copiar.len(), 1);
    }

    /// O ``~`` do começo vale a pasta pessoal, no destino e na pasta (que a conversa encurta).
    #[test]
    fn caminho_com_til() {
        let casa = std::path::Path::new("/home/u");
        assert_eq!(absoluto("~/Projects/x", Some(casa)), Some(casa.join("Projects/x")));
        assert_eq!(absoluto("~", Some(casa)), Some(casa.to_path_buf()));
        assert_eq!(absoluto("/tmp/a.png", Some(casa)), Some("/tmp/a.png".into()));
        assert_eq!(absoluto("a.png", Some(casa)), None);
        assert_eq!(absoluto("~outro/a", Some(casa)), None);
        assert_eq!(absoluto("~/a", None), None);
    }

    /// O bloco ``mermaid`` pronto vira a imagem; desenhando, falho ou sem ``mmdc``, fica o
    /// código com uma nota. Com o texto chegando ou no terminal, o diagrama nem é pedido.
    #[test]
    fn diagrama_do_mermaid() {
        let p = paleta("dracula");
        let dir = tempfile::tempdir().unwrap();
        let img = ImagemTela::de_arquivo(&png(dir.path(), "d.png", 200, 80), 2).unwrap();
        let pedidos = std::cell::RefCell::new(Vec::new());
        let estado = std::cell::RefCell::new(EstadoDiagrama::Pronto(img));
        let diagrama = |c: &str| {
            pedidos.borrow_mut().push(c.to_string());
            estado.borrow().clone()
        };
        let md = "```mermaid\ngraph TD\nA-->B\n```";
        let rec = Recursos { celula: Some((10, 20)), max_linhas: 30, pasta: "", completo: true, diagrama: &diagrama };
        let m = desenhar_com(md, 60, &p, &[], &rec);
        assert_eq!(pedidos.borrow().as_slice(), ["graph TD\nA-->B\n"]);
        // 200×80 na densidade 2: 100×40 px, 10 colunas e 2 linhas.
        assert_eq!((m.imagens[0].colunas, m.imagens[0].linhas, m.linhas.len()), (10, 2, 2));

        *estado.borrow_mut() = EstadoDiagrama::Desenhando;
        assert_eq!(texto(&desenhar_com(md, 60, &p, &[], &rec).linhas), vec![&com_botao(" graph TD", 60), " A-->B", "desenhando o diagrama…"]);
        *estado.borrow_mut() = EstadoDiagrama::Falhou("Error: Parse error".into());
        assert_eq!(texto(&desenhar_com(md, 60, &p, &[], &rec).linhas)[2], "o diagrama não saiu: Error: Parse error");
        *estado.borrow_mut() = EstadoDiagrama::SemMmdc;
        assert_eq!(texto(&desenhar_com(md, 120, &p, &[], &rec).linhas)[2], DICA_INSTALAR);

        pedidos.borrow_mut().clear();
        let codigo = vec![com_botao(" graph TD", 60), " A-->B".to_string()];
        assert_eq!(texto(&desenhar_com(md, 60, &p, &[], &Recursos { completo: false, ..rec }).linhas), codigo);
        assert_eq!(texto(&desenhar_com(md, 60, &p, &[], &Recursos { celula: None, ..rec }).linhas), codigo);
        assert!(pedidos.borrow().is_empty());
    }
}
