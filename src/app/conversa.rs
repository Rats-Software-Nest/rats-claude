//! A conversa de uma sessão: mensagens, ferramentas, avisos e os cartões que esperam você.

use std::cell::RefCell;
use std::sync::Arc;

use rats_claude::cobranca::{PALAVRA_AUTORIZACAO, Veredito, confere_palavra};
use rats_claude::imagens::{Celula, RefImagem, Regiao};
use rats_claude::mermaid::EstadoDiagrama;
use rats_claude::modelo::{FerramentaResultado, FerramentaUsada, TarefaViva, fim_tarefa, fmt_duracao, tipo_tarefa};
use rats_claude::tema::Paleta;
use rats_claude::uso_texto::{self, PainelUso};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use tokio::sync::oneshot;

use super::editor::Editor;
use super::imagem::{pedaco_reservado, regiao};
use super::markdown::{self, Recursos};
use super::texto::{ajustar, cortar, envolver, envolver_duro_spans, largura, largura_spans, limpo, preencher, span};
use crate::agente::{Decisao, PedidoPermissao, PerguntaClaude, Resposta};

pub const SUGESTOES: [&str; 3] = [
    "explica como este repositório está organizado",
    "acha o teste que está falhando e conserta",
    "revisa as mudanças que ainda não têm commit",
];

/// Onde um clique na conversa cai.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlvoConversa {
    Sugestao(usize),
    /// A linha da pasta nas boas-vindas: abre o seletor de pasta.
    Pasta,
    /// A linha do worktree nas boas-vindas: liga e desliga o worktree da sessão.
    Worktree,
    Opcao { item: usize, opcao: usize },
    Campo { item: usize },
    /// Um link para outra sessão numa resposta: o id dela, inteiro ou só o começo.
    Sessao(String),
    /// Uma imagem: o clique a abre no visualizador do sistema.
    Imagem(RefImagem),
    /// O botão ``copiar`` de um bloco de código: o clique põe o código na área de transferência.
    Copiar(Arc<str>),
}

/// O que a conversa precisa para desenhar imagens: o tamanho da célula em pixels (``None``
/// onde a tela não desenha imagens, como no terminal) e os diagramas do Mermaid.
pub struct Imagens<'a> {
    pub celula: Option<Celula>,
    pub diagrama: &'a dyn Fn(&str) -> EstadoDiagrama,
    /// Muda quando um diagrama fica pronto ou falha: as respostas com ele se desenham de novo.
    pub versao: u64,
}

#[cfg(test)]
fn sem_diagrama(_: &str) -> EstadoDiagrama {
    EstadoDiagrama::SemMmdc
}

#[cfg(test)]
impl Imagens<'_> {
    /// Sem imagens: o terminal.
    pub const SO_TEXTO: Imagens<'static> = Imagens { celula: None, diagrama: &sem_diagrama, versao: 0 };
}

// --------------------------------------------------------------------------- cartões

pub struct CartaoPedido {
    pub pedido: PedidoPermissao,
    resp: Option<oneshot::Sender<Resposta>>,
    pub resposta: Option<String>,
    pub destaque: usize,
}

impl CartaoPedido {
    pub fn new(pedido: PedidoPermissao, resp: oneshot::Sender<Resposta>) -> Self {
        Self { pedido, resp: Some(resp), resposta: None, destaque: 0 }
    }

    pub fn opcoes(&self) -> Vec<(String, Decisao)> {
        let mut o = vec![("S  Sim, só desta vez".to_string(), Decisao::Sim)];
        if let Some(r) = &self.pedido.regra {
            o.push((format!("A  Sim, e não perguntar de novo para {r}"), Decisao::Sempre));
        }
        o.push(("N  Não, e dizer ao Claude o que fazer".to_string(), Decisao::Nao));
        o
    }

    /// Falso quando já estava decidido (ou "sempre" sem regra para guardar).
    pub fn decidir(&mut self, d: Decisao) -> bool {
        if self.resposta.is_some() || (d == Decisao::Sempre && self.pedido.regra.is_none()) {
            return false;
        }
        self.resposta = Some(
            match d {
                Decisao::Sim => "✓ permitido só desta vez",
                Decisao::Sempre => "✓ permitido, e não pergunta de novo",
                Decisao::Nao => "✗ negado: diga ao Claude o que fazer",
            }
            .to_string(),
        );
        if let Some(tx) = self.resp.take() {
            let _ = tx.send(Resposta::Decisao(d));
        }
        true
    }

    fn cancelado(&mut self) -> bool {
        if self.resposta.is_none() && self.resp.as_ref().map(|t| t.is_closed()).unwrap_or(true) {
            self.resposta = Some("✗ o Claude Code desistiu deste pedido".into());
            return true;
        }
        false
    }
}

pub struct CartaoPergunta {
    pub pergunta: PerguntaClaude,
    resp: Option<oneshot::Sender<Resposta>>,
    pub resposta: Option<String>,
    pub indice: usize,
    pub respostas: Vec<(String, String)>,
    pub marcadas: Vec<usize>,
    pub destaque: usize,
    /// "Outra resposta": o campo aberto para escrever.
    pub outra: Option<Editor>,
}

pub enum OpcaoPergunta {
    Opcao(usize),
    Outra,
    Confirmar,
}

impl CartaoPergunta {
    pub fn new(pergunta: PerguntaClaude, resp: oneshot::Sender<Resposta>) -> Self {
        Self { pergunta, resp: Some(resp), resposta: None, indice: 0, respostas: vec![], marcadas: vec![], destaque: 0, outra: None }
    }

    pub fn atual(&self) -> &tipo_pergunta::Pergunta {
        &self.pergunta.perguntas[self.indice.min(self.pergunta.perguntas.len() - 1)]
    }

    pub fn opcoes(&self) -> Vec<OpcaoPergunta> {
        let p = self.atual();
        let mut o: Vec<OpcaoPergunta> = (0..p.opcoes.len()).map(OpcaoPergunta::Opcao).collect();
        o.push(OpcaoPergunta::Outra);
        if p.multipla {
            o.push(OpcaoPergunta::Confirmar);
        }
        o
    }

    /// Enter numa opção.
    pub fn usar(&mut self, i: usize) {
        match self.opcoes().get(i) {
            Some(OpcaoPergunta::Opcao(n)) => self.escolher(*n),
            Some(OpcaoPergunta::Outra) => self.outra = Some(Editor::default()),
            Some(OpcaoPergunta::Confirmar) => {
                if !self.marcadas.is_empty() {
                    let mut m = self.marcadas.clone();
                    m.sort();
                    let valor = m.iter().map(|i| self.atual().opcoes[*i].0.clone()).collect::<Vec<_>>().join(", ");
                    self.responder(valor);
                }
            }
            None => {}
        }
    }

    pub fn escolher(&mut self, i: usize) {
        if self.resposta.is_some() || i >= self.atual().opcoes.len() {
            return;
        }
        if !self.atual().multipla {
            let v = self.atual().opcoes[i].0.clone();
            self.responder(v);
            return;
        }
        if let Some(pos) = self.marcadas.iter().position(|x| *x == i) {
            self.marcadas.remove(pos);
        } else {
            self.marcadas.push(i);
        }
        self.destaque = i;
    }

    pub fn responder(&mut self, valor: String) {
        if self.resposta.is_some() {
            return;
        }
        let texto = self.atual().texto.clone();
        self.respostas.push((texto, valor));
        self.indice += 1;
        self.marcadas.clear();
        self.outra = None;
        self.destaque = 0;
        if self.indice < self.pergunta.perguntas.len() {
            return;
        }
        self.indice = self.pergunta.perguntas.len() - 1;
        self.resposta = Some(format!("✓ {}", self.respostas.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>().join(" · ")));
        if let Some(tx) = self.resp.take() {
            let _ = tx.send(Resposta::Respostas(Some(self.respostas.clone())));
        }
    }

    /// Esc: no campo de texto, volta para as opções; senão, não responde.
    pub fn cancelar(&mut self) {
        if self.resposta.is_some() {
            return;
        }
        if self.outra.is_some() {
            self.outra = None;
            return;
        }
        self.resposta = Some("✗ sem resposta: o Claude segue sem ela".into());
        if let Some(tx) = self.resp.take() {
            let _ = tx.send(Resposta::Respostas(None));
        }
    }

    fn cancelado(&mut self) -> bool {
        if self.resposta.is_none() && self.resp.as_ref().map(|t| t.is_closed()).unwrap_or(true) {
            self.resposta = Some("✗ o Claude Code desistiu desta pergunta".into());
            return true;
        }
        false
    }
}

/// Atalho para o tipo da pergunta, que mora no agente.
mod tipo_pergunta {
    pub use crate::agente::Pergunta;
}

pub struct CartaoCobranca {
    pub veredito: Veredito,
    pub resolvido: bool,
    pub campo: Editor,
}

impl CartaoCobranca {
    /// Enter no campo: verdadeiro quando a palavra confere (a trava abre).
    pub fn submeter(&mut self) -> bool {
        if self.resolvido {
            return false;
        }
        if !confere_palavra(&self.campo.texto) {
            self.campo.limpar();
            return false;
        }
        self.resolvido = true;
        true
    }
}

pub struct CartaoAssumir {
    pub onde: Option<String>,
    pub resolvido: bool,
}

/// Onde está a resposta de um ``/btw``.
#[derive(Clone, Debug, PartialEq)]
pub enum RespostaAparte {
    Esperando,
    Pronta(String),
    Falhou(String),
}

// --------------------------------------------------------------------------- itens

pub struct LinhaFerramenta {
    pub ev: FerramentaUsada,
    pub resultado: Option<FerramentaResultado>,
}

pub enum Item {
    /// Lugar de um item que saiu (os índices dos outros não mudam).
    Nada,
    /// ``worktree``: a linha que diz se a sessão vai para um worktree na primeira mensagem;
    /// ``None`` fora do clone de um repositório.
    BoasVindas { worktree: Option<String> },
    /// ``imagens``: as que foram com a mensagem, que aparecem embaixo do texto.
    Voce { texto: String, anexos: String, imagens: Vec<RefImagem> },
    /// ``pensamento`` é o resumo do pensamento do Claude, que aparece apagado.
    Claude { texto: String, ao_vivo: bool, pensamento: bool },
    /// Saída de um comando local. ``painel`` é o ``/usage`` já lido, quando o texto é ele.
    Comando { texto: String, painel: Option<PainelUso> },
    Ferramentas(Vec<LinhaFerramenta>),
    Aviso(String),
    FimTarefa { cabeca: String, descricao: String, resumo: String, falhou: bool },
    Pedido(CartaoPedido),
    Pergunta(CartaoPergunta),
    Cobranca(CartaoCobranca),
    Assumir(CartaoAssumir),
    /// Um ``/btw``: a pergunta à parte e a resposta. Ele só existe na tela: o Claude Code não
    /// o guarda na sessão, e reabrir a sessão do disco não o traz de volta.
    Aparte { id: u64, pergunta: String, resposta: RespostaAparte },
}

impl Item {
    /// Um cartão que espera resposta (o de só-leitura não conta).
    pub fn esperando(&self) -> bool {
        match self {
            Item::Pedido(c) => c.resposta.is_none(),
            Item::Pergunta(c) => c.resposta.is_none(),
            Item::Cobranca(c) => !c.resolvido,
            _ => false,
        }
    }

    pub fn focavel(&self) -> bool {
        self.esperando() || matches!(self, Item::Assumir(c) if !c.resolvido)
    }
}

/// Tudo de que o desenho de um item depende: quando algo muda, ele se desenha de novo.
#[derive(Clone, Copy, PartialEq)]
struct ChaveCache {
    largura: usize,
    versao: u64,
    focado: bool,
    tema: u64,
    versao_ids: u64,
    celula: Option<Celula>,
    max_linhas: usize,
    versao_diagramas: u64,
}

type Cache = Option<(ChaveCache, Desenhado)>;

#[derive(Clone, Default)]
pub struct Desenhado {
    pub linhas: Vec<Line<'static>>,
    /// (linha, coluna inicial, coluna final, alvo)
    pub alvos: Vec<(usize, usize, usize, AlvoConversa)>,
    /// As imagens, nas mesmas linhas e colunas das ``linhas``. No que ``visiveis`` devolve, a
    /// linha conta da conversa inteira: a de cima da janela é a ``rolagem``.
    pub imagens: Vec<Regiao>,
    pub rolagem: usize,
}

pub struct ItemConversa {
    pub item: Item,
    versao: u64,
    cache: RefCell<Cache>,
}

impl ItemConversa {
    fn new(item: Item) -> Self {
        Self { item, versao: 0, cache: RefCell::new(None) }
    }

    pub fn mudou(&mut self) {
        self.versao += 1;
    }
}

pub struct Conversa {
    pub pasta: String,
    pub titulo: String,
    pub itens: Vec<ItemConversa>,
    cartao: Option<usize>,
    ao_vivo: std::collections::VecDeque<usize>,
    pub rolagem: usize,
    /// Segue o fim enquanto o Claude escreve; quem subiu para reler não é puxado para baixo.
    pub seguir: bool,
    pub total: usize,
}

impl Conversa {
    pub fn new(pasta: &str) -> Self {
        Self {
            pasta: pasta.to_string(),
            titulo: "nova sessão".into(),
            itens: vec![ItemConversa::new(Item::BoasVindas { worktree: None })],
            cartao: None,
            ao_vivo: Default::default(),
            rolagem: 0,
            seguir: true,
            total: 0,
        }
    }

    fn empurrar(&mut self, item: Item) -> usize {
        self.itens.push(ItemConversa::new(item));
        self.itens.len() - 1
    }

    fn sem_boas_vindas(&mut self) {
        for i in self.itens.iter_mut() {
            if matches!(i.item, Item::BoasVindas { .. }) {
                i.item = Item::Nada;
                i.mudou();
            }
        }
    }

    pub fn tem_boas_vindas(&self) -> bool {
        self.itens.iter().any(|i| matches!(i.item, Item::BoasVindas { .. }))
    }

    /// Troca a linha do worktree nas boas-vindas, se elas ainda estão na tela.
    pub fn definir_worktree(&mut self, linha: Option<String>) {
        for i in self.itens.iter_mut() {
            if let Item::BoasVindas { worktree } = &mut i.item
                && *worktree != linha
            {
                *worktree = linha.clone();
                i.mudou();
            }
        }
    }

    pub fn adicionar_voce(&mut self, texto: &str, anexos: &str, imagens: Vec<RefImagem>) {
        self.sem_boas_vindas();
        self.cartao = None;
        self.empurrar(Item::Voce { texto: texto.to_string(), anexos: anexos.to_string(), imagens });
        self.seguir = true;
    }

    /// As imagens de uma mensagem do histórico, que chegam depois do texto dela: vão para a
    /// última mensagem sua, ou, se ela não teve texto, para uma nova.
    pub fn anexar_imagens_voce(&mut self, novas: Vec<RefImagem>) {
        let ultima = self.itens.iter().rposition(|i| !matches!(i.item, Item::Nada));
        if let Some(i) = ultima
            && let Item::Voce { imagens, .. } = &mut self.itens[i].item
        {
            imagens.extend(novas);
            self.itens[i].mudou();
            return;
        }
        self.adicionar_voce("", "", novas);
    }

    /// Abre uma resposta (ou um pensamento) ao vivo, que vai recebendo os pedaços em
    /// ``escrever_claude``.
    pub fn comecar_claude(&mut self, pensamento: bool) {
        self.sem_boas_vindas();
        self.cartao = None;
        let i = self.empurrar(Item::Claude { texto: String::new(), ao_vivo: true, pensamento });
        self.ao_vivo.push_back(i);
    }

    pub fn escrever_claude(&mut self, trecho: &str) {
        if self.ao_vivo.is_empty() {
            self.comecar_claude(false);
        }
        let i = *self.ao_vivo.back().unwrap();
        if let Item::Claude { texto, .. } = &mut self.itens[i].item {
            texto.push_str(trecho);
        }
        self.itens[i].mudou();
    }

    pub fn adicionar_claude(&mut self, texto: &str, substitui: bool, pensamento: bool) {
        if substitui {
            if let Some(i) = self.ao_vivo.pop_front() {
                let item = &mut self.itens[i];
                if texto.is_empty() {
                    item.item = Item::Nada;
                } else {
                    item.item = Item::Claude { texto: texto.to_string(), ao_vivo: false, pensamento };
                }
                item.mudou();
                return;
            }
        }
        if texto.is_empty() {
            return;
        }
        self.sem_boas_vindas();
        self.cartao = None;
        self.empurrar(Item::Claude { texto: texto.to_string(), ao_vivo: false, pensamento });
        self.seguir = true;
    }

    /// Fim do turno (ou interrupção): o que chegou ao vivo fica como está.
    pub fn encerrar_ao_vivo(&mut self) {
        for i in std::mem::take(&mut self.ao_vivo) {
            let item = &mut self.itens[i];
            if let Item::Claude { texto, ao_vivo, .. } = &mut item.item {
                if texto.trim().is_empty() {
                    item.item = Item::Nada;
                } else {
                    *ao_vivo = false;
                }
                item.mudou();
            }
        }
    }

    /// As ferramentas usadas em sequência ficam juntas num cartão.
    pub fn adicionar_ferramenta(&mut self, ev: FerramentaUsada) {
        self.sem_boas_vindas();
        let i = match self.cartao {
            Some(i) => i,
            None => {
                let i = self.empurrar(Item::Ferramentas(vec![]));
                self.cartao = Some(i);
                i
            }
        };
        if let Item::Ferramentas(linhas) = &mut self.itens[i].item {
            linhas.push(LinhaFerramenta { ev, resultado: None });
        }
        self.itens[i].mudou();
        self.seguir = true;
    }

    pub fn resolver_ferramenta(&mut self, ev: FerramentaResultado) {
        for item in self.itens.iter_mut().rev() {
            if let Item::Ferramentas(linhas) = &mut item.item {
                if let Some(l) = linhas.iter_mut().find(|l| l.ev.id == ev.id) {
                    l.resultado = Some(ev);
                    item.mudou();
                    return;
                }
            }
        }
    }

    /// Linha no chat quando uma tarefa em segundo plano termina, falha ou é parada.
    pub fn adicionar_fim_tarefa(&mut self, tarefa: &TarefaViva, status: Option<&str>, resumo: &str, duracao: f64) -> usize {
        self.sem_boas_vindas();
        self.cartao = None;
        let (simbolo, rotulo) = fim_tarefa(status);
        let cabeca = format!(
            "{simbolo} {} em segundo plano {rotulo}: {} · {}",
            tipo_tarefa(tarefa.tipo.as_deref()),
            tarefa.descricao,
            fmt_duracao(duracao)
        );
        let i = self.empurrar(Item::FimTarefa { cabeca, descricao: tarefa.descricao.clone(), resumo: String::new(), falhou: status == Some("failed") });
        self.definir_resumo(i, resumo);
        i
    }

    /// O resumo pode chegar depois (o fim e o resumo vêm em mensagens separadas).
    pub fn definir_resumo(&mut self, i: usize, resumo: &str) {
        let item = &mut self.itens[i];
        if let Item::FimTarefa { descricao, resumo: atual, .. } = &mut item.item {
            let r = resumo.trim();
            // Parada, o "resumo" costuma repetir a descrição.
            if !r.is_empty() && r != descricao.trim() {
                *atual = r.to_string();
            }
            item.mudou();
        }
    }

    pub fn adicionar_comando(&mut self, texto: &str) {
        self.sem_boas_vindas();
        self.cartao = None;
        let painel = uso_texto::ler(texto, chrono::Local::now());
        self.empurrar(Item::Comando { texto: texto.to_string(), painel });
        self.seguir = true;
    }

    pub fn adicionar_aviso(&mut self, texto: &str) {
        self.cartao = None;
        self.empurrar(Item::Aviso(texto.to_string()));
        self.seguir = true;
    }

    pub fn adicionar_cartao(&mut self, item: Item) -> usize {
        self.sem_boas_vindas();
        self.cartao = None;
        self.seguir = true;
        self.empurrar(item)
    }

    pub fn adicionar_aparte(&mut self, id: u64, pergunta: &str) -> usize {
        self.adicionar_cartao(Item::Aparte { id, pergunta: pergunta.to_string(), resposta: RespostaAparte::Esperando })
    }

    /// A resposta do ``/btw`` ``id`` chegou (ou não veio). Falso quando ele já não está na conversa.
    pub fn responder_aparte(&mut self, id: u64, nova: RespostaAparte) -> bool {
        for item in self.itens.iter_mut() {
            if let Item::Aparte { id: este, resposta, .. } = &mut item.item
                && *este == id
            {
                *resposta = nova;
                item.mudou();
                return true;
            }
        }
        false
    }

    /// Um ``/btw`` espera a resposta do Claude Code.
    pub fn aparte_em_andamento(&self) -> bool {
        self.itens.iter().any(|i| matches!(i.item, Item::Aparte { resposta: RespostaAparte::Esperando, .. }))
    }

    pub fn pendente(&self) -> Option<usize> {
        self.itens.iter().position(|i| i.item.esperando())
    }

    pub fn esperando(&self) -> bool {
        self.pendente().is_some()
    }

    /// Cartões cujo pedido o Claude Code abandonou (a sessão caiu, ou ele cancelou).
    pub fn fechar_cancelados(&mut self) -> bool {
        let mut algum = false;
        for i in self.itens.iter_mut() {
            let mudou = match &mut i.item {
                Item::Pedido(c) => c.cancelado(),
                Item::Pergunta(c) => c.cancelado(),
                _ => false,
            };
            if mudou {
                i.mudou();
                algum = true;
            }
        }
        algum
    }

    /// O primeiro texto de uma resposta (para o aviso de quem não está olhando).
    pub fn motivo_da_espera(&self) -> String {
        use rats_claude::avisos::resumir;
        match self.pendente().map(|i| &self.itens[i].item) {
            Some(Item::Pergunta(c)) => format!("o Claude pergunta: {}", resumir(&c.atual().texto, 120)),
            Some(Item::Pedido(c)) => format!("pede permissão: {} {}", c.pedido.rotulo, resumir(&c.pedido.alvo, 80)),
            Some(Item::Cobranca(c)) => format!("cobrança travada: {}", resumir(&c.veredito.motivo, 120)),
            _ => "espera você".into(),
        }
    }

    // ------------------------------------------------------------------ desenho

    /// Desenha a conversa toda (com cache por item) e devolve o que cabe na altura,
    /// mais os alvos de clique em coordenadas da janela visível. ``ids`` são as sessões
    /// conhecidas, em ordem (os ids delas no texto viram link), e ``versao_ids`` muda quando
    /// elas mudam.
    #[allow(clippy::too_many_arguments)]
    pub fn visiveis(
        &mut self,
        largura: usize,
        altura: usize,
        foco: Option<usize>,
        p: &Paleta,
        tema: u64,
        quadro: u64,
        ids: &[String],
        versao_ids: u64,
        img: &Imagens,
    ) -> Desenhado {
        let _ = quadro;
        let mut todas: Vec<Line<'static>> = Vec::new();
        let mut alvos = Vec::new();
        let mut imagens = Vec::new();
        // Uma imagem alta ocupa no máximo três quartos da conversa, para caber inteira na tela.
        // Sem imagens (no terminal), a altura não muda o desenho, e mudar a janela de altura não
        // desenha tudo de novo.
        let max_linhas = if img.celula.is_some() { (altura * 3 / 4).max(4) } else { 0 };
        for (n, item) in self.itens.iter().enumerate() {
            let focado = foco == Some(n);
            let chave = ChaveCache {
                largura,
                versao: item.versao,
                focado,
                tema,
                versao_ids,
                celula: img.celula,
                max_linhas,
                versao_diagramas: img.versao,
            };
            let mut cache = item.cache.borrow_mut();
            if !matches!(&*cache, Some((c, _)) if *c == chave) {
                let ctx = Contexto { largura, focado, p, pasta: &self.pasta, ids, img, max_linhas };
                *cache = Some((chave, desenhar_item(&item.item, n, &ctx)));
            }
            let d = &cache.as_ref().unwrap().1;
            let base = todas.len();
            alvos.extend(d.alvos.iter().map(|(l, a, b, alvo)| (base + l, *a, *b, alvo.clone())));
            imagens.extend(d.imagens.iter().map(|r| Regiao { linha: base + r.linha, ..r.clone() }));
            todas.extend(d.linhas.iter().cloned());
        }
        self.total = todas.len();
        let maximo = self.total.saturating_sub(altura);
        if self.seguir || self.rolagem > maximo {
            self.rolagem = maximo;
        }
        let fim = (self.rolagem + altura).min(self.total);
        Desenhado {
            linhas: todas[self.rolagem..fim].to_vec(),
            alvos: alvos.into_iter().filter(|(l, ..)| *l >= self.rolagem && *l < fim).map(|(l, a, b, x)| (l - self.rolagem, a, b, x)).collect(),
            imagens: imagens.into_iter().filter(|r| r.linha < fim && r.linha + r.linhas > self.rolagem).collect(),
            rolagem: self.rolagem,
        }
    }

    pub fn rolar(&mut self, linhas: i64, altura: usize) {
        let maximo = self.total.saturating_sub(altura) as i64;
        let nova = (self.rolagem as i64 + linhas).clamp(0, maximo);
        self.rolagem = nova as usize;
        self.seguir = nova >= maximo;
    }
}

// --------------------------------------------------------------------------- desenho dos itens

fn caixa(conteudo: Vec<Vec<Span<'static>>>, largura: usize, borda: Style, fundo: Style, recuo: usize) -> Vec<Line<'static>> {
    let interno = largura.saturating_sub(2);
    let mut saida = vec![Line::from(Span::styled(format!("╭{}╮", "─".repeat(interno)), borda.patch(fundo)))];
    for linha in conteudo {
        let mut l = vec![Span::styled("│", borda.patch(fundo)), Span::styled(" ".repeat(recuo), fundo)];
        let w = largura_spans(&linha);
        l.extend(linha);
        let falta = interno.saturating_sub(recuo + w);
        l.push(Span::styled(" ".repeat(falta), fundo));
        l.push(Span::styled("│", borda.patch(fundo)));
        saida.push(Line::from(l));
    }
    saida.push(Line::from(Span::styled(format!("╰{}╯", "─".repeat(interno)), borda.patch(fundo))));
    saida
}

fn com_fundo(linhas: Vec<Vec<Span<'static>>>, fundo: Style) -> Vec<Vec<Span<'static>>> {
    linhas.into_iter().map(|l| l.into_iter().map(|s| Span::styled(s.content, fundo.patch(s.style))).collect()).collect()
}

fn texto_quebrado(t: &str, estilo: Style, largura: usize) -> Vec<Vec<Span<'static>>> {
    envolver(&[span(t, estilo)], largura)
}

/// Texto que já vem em linhas (saída de comando): cada linha fica como está, e a que não
/// cabe quebra com o mesmo recuo do começo dela.
fn pre_formatado(texto: &str, estilo: Style, largura: usize) -> Vec<Line<'static>> {
    let mut saida = Vec::new();
    for linha in texto.lines() {
        let linha = limpo(linha.trim_end());
        let recuo = linha.len() - linha.trim_start().len();
        let recuo = recuo.min(largura / 2);
        for (i, pedaco) in envolver(&[span(linha.trim_start(), estilo)], largura.saturating_sub(recuo)).into_iter().enumerate() {
            let mut v = vec![Span::raw(" ".repeat(recuo))];
            if i == 0 && pedaco.is_empty() {
                v.clear();
            }
            v.extend(pedaco);
            saida.push(Line::from(v));
        }
    }
    saida
}

fn barra_uso(pct: u32, w: usize, p: &Paleta) -> Vec<Span<'static>> {
    let cheio = ((pct.min(100) as f64 / 100.0) * w as f64).round() as usize;
    let cheio = if pct > 0 { cheio.max(1) } else { 0 }.min(w);
    let cor = cor_do_uso(pct as f64, p);
    vec![Span::styled("━".repeat(cheio), Style::default().fg(cor)), Span::styled("━".repeat(w - cheio), Style::default().fg(p.trilho))]
}

/// A cor de um uso em porcentagem: o ``brilho`` até 80%, o aviso até 95%, e o erro dali para
/// cima. É a mesma regra nas barras da lateral e do ``/usage``.
pub fn cor_do_uso(pct: f64, p: &Paleta) -> Color {
    if pct >= 95.0 {
        p.erro
    } else if pct >= 80.0 {
        p.aviso
    } else {
        p.brilho
    }
}

/// A cor de uma resposta de cartão: verde no ``✓``, vermelho no ``✗``.
fn cor_resposta(r: &str, p: &Paleta) -> Color {
    if r.starts_with('✓') {
        p.sucesso
    } else if r.starts_with('✗') {
        p.erro
    } else {
        p.apagado
    }
}

/// Uma linha com ``esq`` encostado à esquerda e ``dir`` à direita, em ``w`` colunas.
fn nas_pontas(esq: &str, estilo_esq: Style, dir: &str, estilo_dir: Style, w: usize) -> Line<'static> {
    let dir = cortar(dir, w);
    let esq = cortar(esq, w.saturating_sub(largura(&dir) + 1));
    let meio = w.saturating_sub(largura(&esq) + largura(&dir));
    Line::from(vec![span(&esq, estilo_esq), Span::raw(" ".repeat(meio)), span(&dir, estilo_dir)])
}

/// O ``/usage`` como painel: limites do plano com barra, e o consumo por período.
fn desenhar_painel_uso(painel: &PainelUso, total: usize, p: &Paleta) -> Vec<Line<'static>> {
    let s = |c| Style::default().fg(c);
    let forte = s(p.brilho).add_modifier(Modifier::BOLD);
    let w = total.min(72);
    let mut l: Vec<Line<'static>> = Vec::new();
    for c in &painel.cabecalho {
        l.extend(texto_quebrado(c, s(p.apagado), w).into_iter().map(Line::from));
    }
    l.push(Line::default());
    l.push(Line::from(Span::styled("LIMITES DO PLANO", s(p.apagado).add_modifier(Modifier::BOLD))));
    for (i, lim) in painel.limites.iter().enumerate() {
        if i > 0 {
            l.push(Line::default());
        }
        let destaque = if lim.pct >= 80 { s(cor_do_uso(lim.pct as f64, p)).add_modifier(Modifier::BOLD) } else { s(p.brilho) };
        l.push(nas_pontas(&lim.nome, s(p.fg), &format!("{}%", lim.pct), destaque, w));
        l.push(Line::from(barra_uso(lim.pct, w, p)));
        if let Some(r) = &lim.renova {
            l.push(Line::from(span(&cortar(r, w), s(p.apagado))));
        }
    }
    if painel.titulo_consumo.is_some() || !painel.periodos.is_empty() {
        l.push(Line::default());
        l.push(Line::from(Span::styled("─".repeat(w), s(p.linha))));
        let titulo = painel.titulo_consumo.as_deref().unwrap_or("Consumo").to_uppercase();
        l.push(Line::from(Span::styled(titulo, s(p.apagado).add_modifier(Modifier::BOLD))));
        if let Some(n) = &painel.nota {
            l.extend(texto_quebrado(n, s(p.apagado), w).into_iter().map(Line::from));
        }
    }
    // Coluna das dicas: "95% ━━━━━━━━  texto", com o texto quebrando alinhado.
    const MINI: usize = 8;
    let recuo = 4 + 1 + MINI + 2;
    for per in &painel.periodos {
        l.push(Line::default());
        l.push(nas_pontas(&per.titulo, forte, &per.resumo, s(p.apagado), w));
        for dica in &per.dicas {
            let mut partes = vec![span(&dica.texto, s(p.fg))];
            if let Some(d) = &dica.detalhe {
                partes.push(span(&format!(" · {d}"), s(p.apagado)));
            }
            let linhas = envolver(&partes, w.saturating_sub(recuo).max(10));
            for (i, pedaco) in linhas.into_iter().enumerate() {
                let mut v = if i == 0 {
                    let mut v = vec![span(&format!("{:>4} ", format!("{}%", dica.pct)), s(cor_do_uso(dica.pct as f64, p)))];
                    v.extend(barra_uso(dica.pct, MINI, p));
                    v.push(Span::raw("  "));
                    v
                } else {
                    vec![Span::raw(" ".repeat(recuo))]
                };
                v.extend(pedaco);
                l.push(Line::from(v));
            }
        }
        for (rotulo, valor) in &per.destaques {
            let cabeca = format!("{rotulo}: ");
            let rw = largura(&cabeca);
            let linhas = envolver(&[span(valor, s(p.fg))], w.saturating_sub(rw + 2).max(10));
            for (i, pedaco) in linhas.into_iter().enumerate() {
                let mut v = vec![Span::raw("  ")];
                v.push(if i == 0 { span(&cabeca, s(p.apagado)) } else { Span::raw(" ".repeat(rw)) });
                v.extend(pedaco);
                l.push(Line::from(v));
            }
        }
    }
    if !painel.resto.is_empty() {
        l.push(Line::default());
        l.extend(pre_formatado(&painel.resto.join("\n"), s(p.fg), w));
    }
    l
}

/// Os links para sessões de um markdown viram alvos, ``x`` colunas para a direita e a partir da
/// linha ``base``.
fn alvos_de_links(d: &mut Desenhado, links: Vec<markdown::LinkSessao>, base: usize, x: usize) {
    d.alvos.extend(links.into_iter().map(|l| (base + l.linha, x + l.x0, x + l.x1, AlvoConversa::Sessao(l.id))));
}

/// Os botões ``copiar`` dos blocos de código de um markdown viram alvos, como os links.
fn alvos_de_botoes(d: &mut Desenhado, botoes: Vec<markdown::BotaoCopiar>, base: usize, x: usize) {
    d.alvos.extend(botoes.into_iter().map(|b| (base + b.linha, x + b.x0, x + b.x1, AlvoConversa::Copiar(b.codigo))));
}

/// Põe as imagens de um desenho (do markdown, de uma caixa) no item, a partir da linha ``base``
/// e da coluna ``x``, com o clique que abre cada uma.
fn com_imagens(d: &mut Desenhado, imagens: Vec<Regiao>, base: usize, x: usize) {
    for r in imagens {
        let r = Regiao { linha: base + r.linha, coluna: x + r.coluna, ..r };
        for k in 0..r.linhas {
            d.alvos.push((r.linha + k, r.coluna, r.coluna + r.colunas, AlvoConversa::Imagem(r.imagem.clone())));
        }
        d.imagens.push(r);
    }
}

/// O que o desenho de um item usa além dele.
struct Contexto<'a> {
    largura: usize,
    focado: bool,
    p: &'a Paleta,
    pasta: &'a str,
    ids: &'a [String],
    img: &'a Imagens<'a>,
    max_linhas: usize,
}

impl Contexto<'_> {
    fn recursos(&self, completo: bool) -> Recursos<'_> {
        Recursos { celula: self.img.celula, max_linhas: self.max_linhas, pasta: self.pasta, completo, diagrama: self.img.diagrama }
    }
}

/// As linhas de conteúdo (sem a borda) com as imagens, uma embaixo da outra, depois de
/// ``recuo`` colunas, e as regiões delas contadas a partir da primeira linha devolvida. No
/// terminal, cada imagem vira uma linha com o tamanho dela.
fn linhas_de_imagens(imagens: &[RefImagem], recuo: usize, largura: usize, fundo: Style, ctx: &Contexto) -> (Vec<Vec<Span<'static>>>, Vec<Regiao>) {
    let (mut linhas, mut regioes) = (Vec::new(), Vec::new());
    for img in imagens {
        let Some(celula) = ctx.img.celula else {
            linhas.push(vec![Span::raw(" ".repeat(recuo)), span(&format!("▣ imagem {}", img.descricao()), fundo.fg(ctx.p.apagado))]);
            continue;
        };
        if !regioes.is_empty() {
            linhas.push(vec![]);
        }
        let r = regiao(img, celula, linhas.len(), recuo, largura.saturating_sub(recuo).max(1), ctx.max_linhas);
        for _ in 0..r.linhas {
            linhas.push(vec![Span::raw(" ".repeat(recuo)), pedaco_reservado(r.colunas, fundo)]);
        }
        regioes.push(r);
    }
    (linhas, regioes)
}

fn desenhar_item(item: &Item, n: usize, ctx: &Contexto) -> Desenhado {
    let (largura, focado, p, pasta, ids) = (ctx.largura, ctx.focado, ctx.p, ctx.pasta, ctx.ids);
    let s = |c| Style::default().fg(c);
    let mut d = Desenhado::default();
    match item {
        Item::Nada => {}
        Item::BoasVindas { worktree } => {
            d.linhas.extend(std::iter::repeat_n(Line::default(), 4));
            let centro = |t: &str, st: Style| {
                let t = cortar(t, largura);
                let esq = largura.saturating_sub(super::texto::largura(&t)) / 2;
                Line::from(vec![Span::raw(" ".repeat(esq)), span(&t, st)])
            };
            d.linhas.push(centro("b e c k - c l a u d e", s(p.brilho).add_modifier(Modifier::BOLD)));
            d.linhas.push(Line::default());
            d.linhas.push(centro(&format!("terminal de agente · {pasta}"), s(p.apagado)));
            // A pasta troca antes da primeira mensagem: ^n, ou clique nesta linha.
            let troca = "^n ou clique aqui escolhe outro projeto";
            let lt = super::texto::largura(troca).min(largura);
            let x0 = largura.saturating_sub(lt) / 2;
            d.alvos.push((d.linhas.len(), x0, x0 + lt, AlvoConversa::Pasta));
            d.linhas.push(centro(troca, s(p.linha)));
            // Se a sessão vai para um worktree na primeira mensagem: F5, ou clique nesta linha, troca.
            if let Some(linha) = worktree {
                let lt = super::texto::largura(linha).min(largura);
                let x0 = largura.saturating_sub(lt) / 2;
                d.alvos.push((d.linhas.len(), x0, x0 + lt, AlvoConversa::Worktree));
                d.linhas.push(centro(linha, s(p.linha)));
            }
            d.linhas.push(Line::default());
            // Três cartões de sugestão lado a lado.
            let w = ((largura.saturating_sub(6)) / 3).clamp(10, 32);
            let total = 3 * w + 4;
            let esq = largura.saturating_sub(total) / 2;
            let borda = Style::default().fg(p.linha).bg(p.superficie2);
            let fundo = Style::default().bg(p.superficie2);
            let caixas: Vec<Vec<Line<'static>>> = SUGESTOES
                .iter()
                .map(|t| {
                    let mut linhas: Vec<Vec<Span<'static>>> = envolver(&[span(t, s(p.fg).bg(p.superficie2))], w - 4).into_iter().take(3).collect();
                    while linhas.len() < 3 {
                        linhas.push(vec![]);
                    }
                    let centradas = linhas
                        .into_iter()
                        .map(|l| {
                            let lw = largura_spans(&l);
                            let mut v = vec![Span::styled(" ".repeat((w - 4).saturating_sub(lw) / 2), fundo)];
                            v.extend(l);
                            v
                        })
                        .collect();
                    caixa(centradas, w, borda, fundo, 1)
                })
                .collect();
            let base = d.linhas.len();
            for k in 0..5 {
                let mut l = vec![Span::raw(" ".repeat(esq))];
                for (i, c) in caixas.iter().enumerate() {
                    if i > 0 {
                        l.push(Span::raw("  "));
                    }
                    l.extend(c[k].spans.iter().cloned());
                }
                d.linhas.push(Line::from(l));
            }
            for i in 0..3 {
                let x0 = esq + i * (w + 2);
                for k in 0..5 {
                    d.alvos.push((base + k, x0, x0 + w, AlvoConversa::Sugestao(i)));
                }
            }
        }
        Item::Voce { texto, anexos, imagens } => {
            d.linhas.push(Line::default());
            let recuo = 12.min(largura / 4);
            let w = largura.saturating_sub(recuo);
            let fundo = Style::default().bg(p.superficie2);
            let rotulo = if anexos.is_empty() { "você".to_string() } else { format!("você · {anexos}") };
            let mut linhas = vec![vec![span(&rotulo, s(p.acento))]];
            if !texto.is_empty() {
                linhas.extend(texto_quebrado(texto, s(p.fg), w.saturating_sub(2)));
            }
            if !imagens.is_empty() {
                linhas.push(vec![]);
                let (l, regioes) = linhas_de_imagens(imagens, 0, w.saturating_sub(2), fundo, ctx);
                com_imagens(&mut d, regioes, 1 + linhas.len(), recuo + 1);
                linhas.extend(l);
            }
            for l in com_fundo(linhas, fundo) {
                let mut v = vec![Span::raw(" ".repeat(recuo)), Span::styled(" ", fundo)];
                v.extend(l);
                d.linhas.push(preencher(v, largura, fundo));
            }
        }
        Item::Claude { texto, pensamento: true, ao_vivo } => {
            if texto.trim().is_empty() {
                return d;
            }
            d.linhas.push(Line::default());
            let rotulo = if *ao_vivo { s(p.brilho).add_modifier(Modifier::BOLD) } else { s(p.apagado) };
            d.linhas.push(Line::from(Span::styled("pensamento", rotulo)));
            let apagado = s(p.apagado).add_modifier(Modifier::ITALIC);
            let m = markdown::desenhar_com(texto, largura.saturating_sub(2), p, ids, &ctx.recursos(false));
            let base = d.linhas.len();
            alvos_de_links(&mut d, m.links, base, 2);
            alvos_de_botoes(&mut d, m.botoes_copiar, base, 2);
            com_imagens(&mut d, m.imagens, base, 2);
            for linha in m.linhas {
                let mut v = vec![Span::styled("│ ", s(p.linha))];
                // O botão ``copiar`` continua com cara de botão no pensamento apagado.
                v.extend(linha.spans.into_iter().map(|x| {
                    let estilo = if x.content == markdown::ROTULO_COPIAR { x.style } else { x.style.patch(apagado) };
                    Span::styled(x.content, estilo)
                }));
                d.linhas.push(Line::from(v));
            }
        }
        Item::Claude { texto, ao_vivo, .. } => {
            d.linhas.push(Line::default());
            let rotulo = if *ao_vivo { s(p.brilho).add_modifier(Modifier::BOLD) } else { s(p.apagado) };
            d.linhas.push(Line::from(Span::styled("claude", rotulo)));
            let m = markdown::desenhar_com(texto, largura, p, ids, &ctx.recursos(!*ao_vivo));
            let base = d.linhas.len();
            alvos_de_links(&mut d, m.links, base, 0);
            alvos_de_botoes(&mut d, m.botoes_copiar, base, 0);
            com_imagens(&mut d, m.imagens, base, 0);
            d.linhas.extend(m.linhas);
        }
        Item::Comando { texto, painel } => {
            d.linhas.push(Line::default());
            d.linhas.push(Line::from(Span::styled("claude", s(p.apagado))));
            match painel {
                Some(painel) => d.linhas.extend(desenhar_painel_uso(painel, largura, p)),
                None => d.linhas.extend(pre_formatado(texto, s(p.fg), largura)),
            }
        }
        Item::Ferramentas(linhas) => {
            d.linhas.push(Line::default());
            let interno = largura.saturating_sub(4);
            let mut conteudo = Vec::new();
            for l in linhas {
                let chip = Span::styled(ajustar(&centrar(&l.ev.rotulo, 10), 10), s(p.info).bg(p.superficie2));
                // O símbolo leva a cor do resultado; o resumo de um acerto fica apagado.
                let (simbolo, res, cor_simbolo, estilo) = match &l.resultado {
                    None => ("…", String::new(), p.andamento, s(p.apagado)),
                    Some(r) if r.ok => ("✓", r.resumo.clone(), p.sucesso, s(p.apagado)),
                    Some(r) => ("✗", r.resumo.clone(), p.erro, s(p.erro).add_modifier(Modifier::BOLD)),
                };
                let res = cortar(&limpo(&res), interno.saturating_sub(16).max(2));
                let largura_res = super::texto::largura(simbolo) + if res.is_empty() { 0 } else { 1 + super::texto::largura(&res) };
                let alvo_w = interno.saturating_sub(10 + 1 + 1 + largura_res);
                let alvo = ajustar(&limpo(&l.ev.alvo), alvo_w);
                let mut v = vec![chip, Span::raw(" "), Span::styled(alvo, s(p.fg)), Span::raw(" "), Span::styled(simbolo, s(cor_simbolo).add_modifier(Modifier::BOLD))];
                if !res.is_empty() {
                    v.push(Span::styled(format!(" {res}"), estilo));
                }
                conteudo.push(v);
                // As imagens do resultado (o ``Read`` de um PNG) ficam embaixo da linha, no recuo
                // do diff. A caixa tem a linha em branco de antes e a borda de cima.
                if let Some(r) = l.resultado.as_ref().filter(|r| !r.imagens.is_empty() && ctx.img.celula.is_some()) {
                    let (linhas, regioes) = linhas_de_imagens(&r.imagens, 11, interno.saturating_sub(1), Style::default(), ctx);
                    com_imagens(&mut d, regioes, 2 + conteudo.len(), 2);
                    conteudo.extend(linhas);
                }
                if !l.ev.diff.is_empty() {
                    let fundo = Style::default().bg(p.fundo);
                    let w = interno.saturating_sub(11 + 2);
                    let mut linhas = linhas_do_comando(&l.ev.diff, p);
                    for (sinal, t) in l.ev.diff.iter().filter(|(sinal, _)| sinal != "$") {
                        let estilo = match sinal.as_str() {
                            "+" => s(p.mais),
                            "-" => s(p.menos),
                            _ => s(p.apagado),
                        };
                        linhas.push(vec![Span::styled(limpo(&format!("{sinal} {t}")), estilo.bg(p.fundo))]);
                    }
                    for linha in linhas {
                        for pedacos in envolver_duro_spans(&linha, w.max(4)) {
                            let mut v = vec![Span::raw(" ".repeat(11)), Span::styled(" ", fundo)];
                            v.extend(pedacos);
                            let vw = largura_spans(&v);
                            v.push(Span::styled(" ".repeat((11 + 2 + w).saturating_sub(vw)), fundo));
                            conteudo.push(v);
                        }
                    }
                }
            }
            d.linhas.extend(caixa(conteudo, largura, s(p.linha), Style::default(), 1));
        }
        Item::Aviso(t) => {
            d.linhas.push(Line::default());
            // Os avisos do app levam a cor de aviso do tema do VS Code (``editorWarning``), o ciano.
            let conteudo = texto_quebrado(t, s(p.fg), largura.saturating_sub(4));
            d.linhas.extend(caixa(conteudo, largura, s(p.info), Style::default(), 1));
        }
        Item::FimTarefa { cabeca, resumo, falhou, .. } => {
            d.linhas.push(Line::default());
            let estilo = if *falhou { s(p.erro).add_modifier(Modifier::BOLD) } else { s(p.apagado) };
            let texto = if resumo.is_empty() { cabeca.clone() } else { format!("{cabeca}\n  {resumo}") };
            for l in texto_quebrado(&texto, estilo, largura.saturating_sub(2)) {
                let mut v = vec![Span::raw(" ")];
                v.extend(l);
                d.linhas.push(Line::from(v));
            }
        }
        Item::Pedido(c) => {
            let resolvido = c.resposta.is_some();
            let mut k = Cartao::new(p, largura, resolvido, focado, p.aviso);
            k.topo("PERMISSÃO", &c.pedido.titulo);
            k.branco();
            k.alvo(&format!("{}  {}", c.pedido.rotulo, c.pedido.alvo));
            match &c.resposta {
                Some(r) => {
                    k.branco();
                    k.texto(r, s(cor_resposta(r, p)));
                }
                None => {
                    if !c.pedido.descricao.is_empty() {
                        k.branco();
                        k.texto(&c.pedido.descricao, s(p.apagado));
                    }
                    k.branco();
                    let opcoes: Vec<String> = c.opcoes().into_iter().map(|(t, _)| t).collect();
                    k.opcoes(&opcoes, c.destaque, n);
                    k.texto("setas escolhem · enter confirma · ou aperte S, A ou N", s(p.apagado));
                }
            }
            d = k.fechar(d);
        }
        Item::Pergunta(c) => {
            let p_atual = c.atual();
            let resolvido = c.resposta.is_some();
            let mut k = Cartao::new(p, largura, resolvido, focado, p.info);
            let total = c.pergunta.perguntas.len();
            let mut cabecalho = if p_atual.cabecalho.is_empty() { "o Claude quer saber".to_string() } else { p_atual.cabecalho.clone() };
            if total > 1 {
                cabecalho.push_str(&format!(" · {} de {total}", c.indice + 1));
            }
            k.topo("PERGUNTA", &cabecalho);
            k.branco();
            k.texto(&p_atual.texto, s(p.fg));
            match &c.resposta {
                Some(r) => {
                    k.branco();
                    k.texto(r, s(cor_resposta(r, p)));
                }
                None => {
                    k.branco();
                    let mut opcoes: Vec<String> = p_atual
                        .opcoes
                        .iter()
                        .enumerate()
                        .map(|(i, (rotulo, desc))| {
                            let num = if i < 9 { (i + 1).to_string() } else { " ".into() };
                            let marca = if p_atual.multipla { if c.marcadas.contains(&i) { "[x] " } else { "[ ] " } } else { "" };
                            if desc.is_empty() { format!("{num}  {marca}{rotulo}") } else { format!("{num}  {marca}{rotulo}  {desc}") }
                        })
                        .collect();
                    opcoes.push("…  Outra resposta (escrever)".into());
                    if p_atual.multipla {
                        opcoes.push("✓  Confirmar".into());
                    }
                    k.opcoes(&opcoes, c.destaque, n);
                    if let Some(campo) = &c.outra {
                        k.campo(campo, "escreva a sua resposta e aperte enter", n);
                    }
                    let dica = if p_atual.multipla {
                        "enter marca ou desmarca · Confirmar segue · esc não responde"
                    } else {
                        "setas escolhem · enter confirma · ou aperte o número · esc não responde"
                    };
                    k.texto(dica, s(p.apagado));
                }
            }
            d = k.fechar(d);
        }
        Item::Cobranca(c) => {
            let mut k = Cartao::new(p, largura, c.resolvido, focado, p.erro);
            k.topo("COBRANÇA TRAVADA", &c.veredito.motivo);
            if c.resolvido {
                k.branco();
                k.texto("✓ cobrança fora da assinatura autorizada nesta sessão até fechar o app, ou até ela soltar o processo por ficar parada", s(p.aviso));
            } else {
                if !c.veredito.detalhe.is_empty() {
                    k.branco();
                    k.texto(&c.veredito.detalhe, s(p.apagado));
                }
                k.branco();
                k.texto(
                    &format!(
                        "O rtc só usa a sua assinatura do Claude e não mandou nada ao modelo por esse caminho. \
                         Para aceitar cobrança fora da assinatura nesta sessão, até fechar o app ou ela soltar o processo por ficar parada, \
                         digite {PALAVRA_AUTORIZACAO} e aperte enter."
                    ),
                    s(p.apagado),
                );
                k.branco();
                k.campo(&c.campo, PALAVRA_AUTORIZACAO, n);
            }
            d = k.fechar(d);
        }
        Item::Assumir(c) => {
            let mut k = Cartao::new(p, largura, c.resolvido, focado, p.brilho);
            let lugar = match &c.onde {
                Some(o) => format!("no tmux, janela {o}"),
                None => "em outro terminal".into(),
            };
            k.topo("SÓ LEITURA", &format!("esta sessão está aberta {lugar}"));
            if c.resolvido {
                k.branco();
                k.texto("✓ sessão assumida aqui", s(p.sucesso));
            } else {
                k.branco();
                k.texto(
                    "A conversa abaixo se atualiza sozinha. Para mandar mensagens daqui, assuma a sessão: \
                     o outro terminal continua aberto e os dois passam a escrever no mesmo histórico.",
                    s(p.apagado),
                );
                k.branco();
                k.opcoes(&["Assumir a sessão aqui".to_string()], 0, n);
                k.texto("enter assume · ou F6 a qualquer momento · ou só continue lendo", s(p.apagado));
            }
            d = k.fechar(d);
        }
        Item::Aparte { pergunta, resposta, .. } => {
            d.linhas.push(Line::default());
            // A caixa separa o aparte da conversa: ele não entra no histórico da sessão.
            let interno = largura.saturating_sub(4);
            let mut conteudo = vec![vec![span("btw · pergunta à parte", s(p.acento))]];
            conteudo.extend(texto_quebrado(pergunta, s(p.fg), interno));
            conteudo.push(vec![]);
            match resposta {
                RespostaAparte::Esperando => {
                    conteudo.extend(texto_quebrado("… o Claude está pensando; a resposta pode levar alguns minutos", s(p.andamento), interno));
                }
                RespostaAparte::Falhou(erro) => conteudo.extend(texto_quebrado(&format!("✗ {erro}"), s(p.erro), interno)),
                RespostaAparte::Pronta(texto) => {
                    let m = markdown::desenhar_com(texto, interno, p, ids, &ctx.recursos(true));
                    // A borda de cima e a coluna da borda com o recuo.
                    let base = d.linhas.len() + 1 + conteudo.len();
                    alvos_de_links(&mut d, m.links, base, 2);
                    alvos_de_botoes(&mut d, m.botoes_copiar, base, 2);
                    com_imagens(&mut d, m.imagens, base, 2);
                    conteudo.extend(m.linhas.into_iter().map(|l| l.spans));
                }
            }
            d.linhas.extend(caixa(conteudo, largura, s(p.linha), Style::default(), 1));
        }
    }
    d
}

fn centrar(t: &str, w: usize) -> String {
    let tw = largura(t);
    if tw >= w {
        return t.to_string();
    }
    format!("{}{t}", " ".repeat((w - tw) / 2))
}

/// Monta o conteúdo de um cartão do chat (pedido, pergunta, cobrança, só leitura).
struct Cartao<'p> {
    p: &'p Paleta,
    largura: usize,
    interno: usize,
    resolvido: bool,
    focado: bool,
    /// A cor do tipo do cartão (o chip, a borda e a opção em foco): aviso na permissão, info na
    /// pergunta, erro na cobrança.
    cor: Color,
    linhas: Vec<Vec<Span<'static>>>,
    alvos: Vec<(usize, AlvoConversa)>,
}

impl<'p> Cartao<'p> {
    fn new(p: &'p Paleta, largura: usize, resolvido: bool, focado: bool, cor: Color) -> Self {
        Self { p, largura, interno: largura.saturating_sub(4).max(8), resolvido, focado, cor, linhas: vec![], alvos: vec![] }
    }

    fn fundo(&self) -> Style {
        Style::default().bg(if self.resolvido { self.p.superficie } else { self.p.superficie2 })
    }

    fn topo(&mut self, chip: &str, titulo: &str) {
        let estilo_chip = if self.resolvido {
            Style::default().bg(self.p.selecao).fg(self.p.fg)
        } else {
            Style::default().bg(self.cor).fg(self.p.fundo).add_modifier(Modifier::BOLD)
        };
        let chip = format!(" {chip} ");
        let cw = largura(&chip) + 2;
        let resto = self.interno.saturating_sub(cw).max(4);
        for (i, l) in envolver(&[span(titulo, Style::default().fg(self.p.brilho))], resto).into_iter().enumerate() {
            let mut v = if i == 0 {
                vec![Span::styled(chip.clone(), estilo_chip), Span::raw("  ")]
            } else {
                vec![Span::raw(" ".repeat(cw))]
            };
            v.extend(l);
            self.linhas.push(v);
        }
    }

    fn branco(&mut self) {
        self.linhas.push(vec![]);
    }

    fn texto(&mut self, t: &str, estilo: Style) {
        self.linhas.extend(envolver(&[span(t, estilo)], self.interno));
    }

    fn alvo(&mut self, t: &str) {
        let fundo = Style::default().bg(self.p.fundo);
        for l in envolver(&[span(t, Style::default().fg(self.p.brilho).bg(self.p.fundo))], self.interno.saturating_sub(2)) {
            let mut v = vec![Span::styled(" ", fundo)];
            v.extend(l);
            let w = largura_spans(&v);
            v.push(Span::styled(" ".repeat(self.interno.saturating_sub(w)), fundo));
            self.linhas.push(v);
        }
    }

    fn opcoes(&mut self, opcoes: &[String], destaque: usize, item: usize) {
        for (i, o) in opcoes.iter().enumerate() {
            let estilo = if i != destaque || self.resolvido {
                Style::default().fg(self.p.fg)
            } else if self.focado {
                Style::default().bg(self.cor).fg(self.p.fundo).add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(self.p.selecao).fg(self.p.fg)
            };
            for (k, l) in envolver(&[span(o, estilo)], self.interno).into_iter().enumerate() {
                let mut v = if k == 0 { vec![] } else { vec![Span::styled("   ", estilo)] };
                v.extend(l);
                let w = largura_spans(&v);
                if estilo.bg.is_some() {
                    v.push(Span::styled(" ".repeat(self.interno.saturating_sub(w)), estilo));
                }
                self.alvos.push((self.linhas.len(), AlvoConversa::Opcao { item, opcao: i }));
                self.linhas.push(v);
            }
        }
    }

    fn campo(&mut self, campo: &Editor, dica: &str, item: usize) {
        let base = Style::default().bg(self.p.fundo);
        let w = self.interno;
        let mut v = vec![Span::styled("› ", base.fg(self.p.acento))];
        if campo.texto.is_empty() {
            if self.focado {
                v.push(Span::styled(" ", base.bg(self.p.fg)));
            }
            v.push(Span::styled(cortar(dica, w.saturating_sub(4)), base.fg(self.p.apagado)));
        } else {
            let (antes, depois) = campo.texto.split_at(campo.cursor);
            let mostrar = |t: &str| limpo(&t.replace('\n', " "));
            v.push(Span::styled(mostrar(antes), base.fg(self.p.fg)));
            if self.focado {
                let mut gs = unicode_segmentation::UnicodeSegmentation::graphemes(depois, true);
                let sob = gs.next().unwrap_or(" ").to_string();
                v.push(Span::styled(mostrar(&sob), base.bg(self.p.fg).fg(self.p.fundo)));
                v.push(Span::styled(mostrar(gs.as_str()), base.fg(self.p.fg)));
            } else {
                v.push(Span::styled(mostrar(depois), base.fg(self.p.fg)));
            }
        }
        let v = super::texto::cortar_spans(v, w);
        let vw = largura_spans(&v);
        let mut v = v;
        v.push(Span::styled(" ".repeat(w.saturating_sub(vw)), base));
        self.alvos.push((self.linhas.len(), AlvoConversa::Campo { item }));
        self.linhas.push(v);
    }

    fn fechar(self, mut d: Desenhado) -> Desenhado {
        d.linhas.push(Line::default());
        let borda = Style::default().fg(if self.resolvido { self.p.linha } else { self.cor });
        let base = d.linhas.len() + 1; // a borda de cima
        for (l, alvo) in &self.alvos {
            d.alvos.push((base + l, 2, self.largura.saturating_sub(2), alvo.clone()));
        }
        let fundo = self.fundo();
        let conteudo = com_fundo(self.linhas, fundo);
        d.linhas.extend(caixa(conteudo, self.largura, borda, fundo, 1));
        d
    }
}

/// O comando de várias linhas do Bash (as linhas ``$`` do diff da ferramenta), realçado como
/// shell e nas cores dos blocos de código. O ``$`` fica só na primeira linha: nas outras, ele
/// faria o corpo de um heredoc parecer comando.
fn linhas_do_comando(diff: &[(String, String)], p: &Paleta) -> Vec<Vec<Span<'static>>> {
    let comando: Vec<&str> = diff.iter().filter(|(sinal, _)| sinal == "$").map(|(_, t)| t.as_str()).collect();
    if comando.is_empty() {
        return Vec::new();
    }
    let fundo = Style::default().bg(p.fundo);
    let realcado = rats_claude::realce::realcar_comando(&comando.join("\n"));
    comando
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let mut v = vec![Span::styled(if k == 0 { "$ " } else { "  " }, fundo.fg(p.apagado))];
            match realcado.as_ref().and_then(|r| r.get(k)) {
                Some(pedacos) => v.extend(pedacos.iter().map(|(papel, t)| Span::styled(limpo(t), fundo.fg(markdown::cor_do_papel(p, *papel))))),
                None => v.push(Span::styled(limpo(t), fundo.fg(p.fg))),
            }
            v
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;
    use rats_claude::tema::paleta;

    /// Um item sozinho, desenhado na pasta ``~/p``, sem foco e sem sessões conhecidas.
    fn um_item(item: &Item, n: usize, largura: usize, p: &Paleta, img: &Imagens) -> Desenhado {
        let max_linhas = 30;
        desenhar_item(item, n, &Contexto { largura, focado: false, p, pasta: "~/p", ids: &[], img, max_linhas })
    }

    fn texto(d: &Desenhado) -> Vec<String> {
        d.linhas.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect::<String>().trim_end().to_string()).collect()
    }

    #[test]
    fn ao_vivo_e_substituicao() {
        let mut c = Conversa::new("~/p");
        c.comecar_claude(false);
        c.escrever_claude("Oi");
        c.escrever_claude(" lá");
        assert!(c.itens.iter().any(|i| matches!(&i.item, Item::Claude { texto, ao_vivo: true, .. } if texto == "Oi lá")));
        c.adicionar_claude("Oi lá!", true, false);
        assert!(c.itens.iter().any(|i| matches!(&i.item, Item::Claude { texto, ao_vivo: false, .. } if texto == "Oi lá!")));
        assert!(!c.tem_boas_vindas());
        c.comecar_claude(false);
        c.encerrar_ao_vivo();
        assert!(matches!(c.itens.last().unwrap().item, Item::Nada));
    }

    #[test]
    fn pensamento_ao_vivo_e_depois_a_resposta() {
        let p = paleta("ambar");
        let mut c = Conversa::new("~/p");
        c.comecar_claude(true);
        c.escrever_claude("Vendo o **arquivo**.");
        c.comecar_claude(false);
        c.escrever_claude("Pronto");
        let i = c.itens.len() - 2;
        assert!(matches!(&c.itens[i].item, Item::Claude { pensamento: true, ao_vivo: true, texto } if texto == "Vendo o **arquivo**."));
        c.adicionar_claude("Vendo o **arquivo**.", true, true);
        c.adicionar_claude("Pronto.", true, false);
        assert!(matches!(&c.itens[i].item, Item::Claude { pensamento: true, ao_vivo: false, .. }));
        assert!(matches!(&c.itens[i + 1].item, Item::Claude { pensamento: false, texto, .. } if texto == "Pronto."));
        let d = um_item(&c.itens[i].item, i, 60, &p, &Imagens::SO_TEXTO);
        assert_eq!(texto(&d)[1..], ["pensamento".to_string(), "│ Vendo o arquivo.".to_string()]);
        assert!(d.linhas[2].spans.iter().skip(1).all(|x| x.style.add_modifier.contains(Modifier::ITALIC)));
    }

    #[test]
    fn pensamento_vazio_nao_aparece() {
        let p = paleta("ambar");
        let mut c = Conversa::new("~/p");
        c.comecar_claude(true);
        let i = c.itens.len() - 1;
        assert!(um_item(&c.itens[i].item, i, 60, &p, &Imagens::SO_TEXTO).linhas.is_empty());
        c.adicionar_claude("", true, true);
        assert!(matches!(c.itens[i].item, Item::Nada));
    }

    #[test]
    fn ferramentas_agrupadas_e_resolvidas() {
        let mut c = Conversa::new("~/p");
        let ev = |id: &str| FerramentaUsada { id: id.into(), nome: "Read".into(), rotulo: "LER".into(), alvo: "a.rs".into(), diff: vec![] };
        c.adicionar_ferramenta(ev("1"));
        c.adicionar_ferramenta(ev("2"));
        assert_eq!(c.itens.iter().filter(|i| matches!(i.item, Item::Ferramentas(_))).count(), 1);
        c.resolver_ferramenta(FerramentaResultado { id: "2".into(), ok: true, resumo: "3 linhas".into(), imagens: vec![] });
        let p = paleta("ambar");
        let d = c.visiveis(60, 100, None, &p, 0, 0, &[], 0, &Imagens::SO_TEXTO);
        let t = texto(&d);
        assert!(t.iter().any(|l| l.contains("LER") && l.contains("a.rs") && l.contains("✓ 3 linhas")));
        assert!(t.iter().any(|l| l.contains("…")));
    }

    /// O comando de várias linhas do Bash sai realçado, com o ``$`` só na primeira linha, e o
    /// corpo do heredoc que vai para um ``.sql`` ganha o realce do SQL.
    #[test]
    fn comando_do_bash_realcado() {
        let p = paleta("dracula");
        let comando = "cat > a.sql <<'EOF'\n-- semente\ninsert into t values ('x');\nEOF";
        let diff = rats_claude::modelo::diff_ferramenta("Bash", &serde_json::json!({ "command": comando }));
        let linhas = linhas_do_comando(&diff, &p);
        let texto: Vec<String> = linhas.iter().map(|l| l.iter().map(|s| s.content.to_string()).collect()).collect();
        assert_eq!(texto, ["$ cat > a.sql <<'EOF'", "  -- semente", "  insert into t values ('x');", "  EOF"]);
        let cor = |trecho: &str| linhas.iter().flatten().find(|s| s.content == trecho).and_then(|s| s.style.fg).unwrap_or_else(|| panic!("{trecho}"));
        assert_eq!(cor("cat"), p.sintaxe_funcao);
        assert_eq!(cor("-- semente"), p.sintaxe_comentario);
        assert_eq!(cor("'x'"), p.sintaxe_cadeia);
        assert_eq!(cor("EOF"), p.sintaxe_chave);
        assert!(linhas_do_comando(&[("+".into(), "a".into())], &p).is_empty());
    }

    #[test]
    fn pergunta_multipla() {
        let (tx, mut rx) = oneshot::channel();
        let pergunta = PerguntaClaude {
            perguntas: vec![crate::agente::Pergunta {
                texto: "Quais?".into(),
                cabecalho: String::new(),
                opcoes: vec![("A".into(), String::new()), ("B".into(), String::new())],
                multipla: true,
            }],
        };
        let mut c = CartaoPergunta::new(pergunta, tx);
        c.escolher(1);
        c.escolher(0);
        c.usar(3); // Confirmar
        assert_eq!(c.resposta.as_deref(), Some("✓ A, B"));
        assert_eq!(rx.try_recv().unwrap(), Resposta::Respostas(Some(vec![("Quais?".into(), "A, B".into())])));
    }

    #[test]
    fn pedido_sem_regra_nao_aceita_sempre() {
        let (tx, _rx) = oneshot::channel();
        let pedido = PedidoPermissao { ferramenta: "Bash".into(), rotulo: "BASH".into(), alvo: "ls".into(), titulo: "t".into(), descricao: String::new(), regra: None };
        let mut c = CartaoPedido::new(pedido, tx);
        assert_eq!(c.opcoes().len(), 2);
        assert!(!c.decidir(Decisao::Sempre));
        assert!(c.decidir(Decisao::Nao));
        assert!(!c.decidir(Decisao::Sim));
    }

    fn linhas_texto(linhas: &[Line<'static>]) -> Vec<String> {
        linhas.iter().map(|l| l.spans.iter().map(|s| s.content.to_string()).collect::<String>().trim_end().to_string()).collect()
    }

    #[test]
    fn aparte_espera_e_depois_mostra_a_resposta() {
        let p = rats_claude::tema::paleta("ambar");
        let mut c = Conversa::new("/p");
        let n = c.adicionar_aparte(7, "quanto custa?");
        let linhas = |c: &Conversa| texto(&um_item(&c.itens[n].item, n, 40, &p, &Imagens::SO_TEXTO));
        let l = linhas(&c);
        assert_eq!(l[2], "│ btw · pergunta à parte               │");
        assert_eq!(l[3], "│ quanto custa?                        │");
        assert!(l[5].starts_with("│ … o Claude está pensando"), "{l:?}");
        assert!(!c.responder_aparte(8, RespostaAparte::Pronta("outra".into())));
        assert!(c.responder_aparte(7, RespostaAparte::Pronta("**nada**".into())));
        assert_eq!(linhas(&c)[5], "│ nada                                 │");
        // O botão de copiar de um bloco de código na resposta abre o código, como numa resposta.
        c.responder_aparte(7, RespostaAparte::Pronta("```\nls -la\n```".into()));
        let d = um_item(&c.itens[n].item, n, 40, &p, &Imagens::SO_TEXTO);
        assert!(d.alvos.iter().any(|(_, _, _, a)| matches!(a, AlvoConversa::Copiar(codigo) if codigo.trim_end() == "ls -la")), "{:?}", d.alvos);
        c.responder_aparte(7, RespostaAparte::Falhou("caiu".into()));
        assert_eq!(linhas(&c)[5], "│ ✗ caiu                               │");
        // Não espera você: o foco não vai para ele.
        assert_eq!(c.pendente(), None);
    }

    #[test]
    fn saida_de_comando_mantem_as_linhas() {
        let p = rats_claude::tema::paleta("ambar");
        let l = linhas_texto(&pre_formatado("Total: 1\nDuração: 3s\n\n  recuada e comprida demais", Style::default(), 16));
        assert_eq!(l, vec!["Total: 1", "Duração: 3s", "", "  recuada e", "  comprida", "  demais"]);
        let mut c = Conversa::new("/p");
        c.adicionar_comando("Total cost: $0.00\nTotal duration: 3s");
        let d = c.visiveis(40, 100, None, &p, 0, 0, &[], 0, &Imagens::SO_TEXTO);
        let texto = linhas_texto(&d.linhas);
        assert!(texto.contains(&"Total cost: $0.00".to_string()));
        assert!(texto.contains(&"Total duration: 3s".to_string()));
    }

    #[test]
    fn usage_vira_painel() {
        let p = rats_claude::tema::paleta("ambar");
        let mut c = Conversa::new("/p");
        c.adicionar_comando(
            "Current week (all models): 28% used · resets Dec 4, 10:59pm (America/Sao_Paulo)\n\nLast 24h · 3595 requests · 39 sessions\n  95%  Start fresh when you switch tasks · run /clear\n  Top skills: /card 1%",
        );
        assert!(matches!(&c.itens.last().unwrap().item, Item::Comando { painel: Some(_), .. }));
        let texto = linhas_texto(&c.visiveis(60, 200, None, &p, 0, 0, &[], 0, &Imagens::SO_TEXTO).linhas).join("\n");
        assert!(texto.contains("LIMITES DO PLANO"));
        assert!(texto.contains("Semana atual (todos os modelos)"));
        assert!(texto.contains("28%"));
        assert!(texto.contains("Últimas 24h"));
        assert!(texto.contains("3.595 requisições · 39 sessões"));
        assert!(texto.contains(" 95% ━"));
        assert!(texto.contains("Skills: /card 1%"));
    }

    #[test]
    fn cobranca_so_com_a_palavra() {
        let mut c = CartaoCobranca { veredito: Veredito::novo(false, "x", ""), resolvido: false, campo: Editor::com("sim") };
        assert!(!c.submeter());
        assert!(c.campo.vazio());
        c.campo.definir("autorizo");
        assert!(c.submeter());
    }
}
