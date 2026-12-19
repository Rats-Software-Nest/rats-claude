//! Teclado e mouse: cada tecla vai para quem está com o foco, como no Textual.

use rats_claude::anexos;
use rats_claude::cobranca::PALAVRA_AUTORIZACAO;
use rats_claude::modelo::passo_esforco;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::conversa::{AlvoConversa, Item, SUGESTOES};
use super::desenho::fileiras;
use super::editor::Editor;
use super::painel_terminal::e_tecla_do_terminal;
use super::{Alvo, App, Foco, Sev};
use crate::agente::Decisao;

/// O que as teclas de edição fazem num campo de texto. Verdadeiro quando a tecla foi usada.
pub fn editar(e: &mut Editor, k: &KeyEvent) -> bool {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    match k.code {
        KeyCode::Char('h') if ctrl => e.apagar_antes(),
        KeyCode::Char('w') if ctrl => e.apagar_palavra_antes(),
        KeyCode::Char('u') if ctrl => e.apagar_ate_inicio(),
        KeyCode::Char('k') if ctrl => e.apagar_ate_fim(),
        KeyCode::Char('a') if ctrl => e.ir_inicio_linha(),
        KeyCode::Char('e') if ctrl => e.ir_fim_linha(),
        KeyCode::Char('f') if ctrl => e.apagar_palavra_depois(),
        KeyCode::Char('b') if alt => e.palavra_esquerda(),
        KeyCode::Char('f') if alt => e.palavra_direita(),
        KeyCode::Char('d') if alt => e.apagar_palavra_depois(),
        KeyCode::Char(c) if !ctrl && !alt => e.inserir(c.encode_utf8(&mut [0; 4])),
        KeyCode::Backspace if alt || ctrl => e.apagar_palavra_antes(),
        KeyCode::Backspace => e.apagar_antes(),
        KeyCode::Delete if ctrl => e.apagar_palavra_depois(),
        KeyCode::Delete => e.apagar_depois(),
        KeyCode::Left if ctrl || alt => e.palavra_esquerda(),
        KeyCode::Right if ctrl || alt => e.palavra_direita(),
        KeyCode::Left => e.esquerda(),
        KeyCode::Right => e.direita(),
        KeyCode::Home => e.ir_inicio_linha(),
        KeyCode::End => e.ir_fim_linha(),
        _ => return false,
    }
    true
}

impl App {
    pub fn tecla(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        self.sujo = true;
        if self.contas.is_some() {
            return self.tecla_contas(k);
        }
        // Uma tecla tira o destaque da seleção (o texto já foi copiado quando o mouse soltou).
        self.selecao = None;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        // Só ao apertar: segurar a tecla não abre e fecha o terminal sem parar.
        // A ajuda e o seletor de tema ficam por cima de tudo: enquanto um deles está aberto, as
        // teclas são dele, mesmo com o foco no terminal.
        let por_cima = self.ajuda || self.seletor_temas.is_some();
        if !por_cima && e_tecla_do_terminal(&k) {
            if k.kind == KeyEventKind::Press {
                self.alternar_terminal();
            }
            return;
        }
        // Com o foco no terminal, as teclas são do shell, até o ``^q`` (o ``nano`` e o ``emacs``
        // usam): sair do app derrubaria as sessões por causa de uma tecla do shell.
        if !por_cima && self.foco == Foco::Terminal {
            return self.tecla_terminal(k);
        }
        if ctrl && k.code == KeyCode::Char('q') {
            self.sair = true;
            return;
        }
        // A ajuda fica por cima de tudo: enquanto está aberta, as teclas são dela.
        if self.ajuda {
            return self.tecla_ajuda(k);
        }
        if self.seletor_temas.is_some() {
            return self.tecla_temas(k);
        }
        // Atalhos do app, valem com qualquer foco.
        match k.code {
            KeyCode::F(1) => return self.abrir_ajuda(),
            // ^n abre o seletor de projeto da sessão nova (de novo, fecha).
            KeyCode::Char('n') if ctrl && self.pastas_visivel() => return self.fechar_pastas(),
            KeyCode::Char('n') if ctrl => return self.abrir_pastas(),
            KeyCode::Char('b') if ctrl => return self.focar_lista(),
            KeyCode::Char('l') if ctrl => {
                self.seletor.aberto = false;
                self.pastas.aberto = false;
                self.foco = Foco::Prompt;
                return;
            }
            KeyCode::F(8) => return self.fechar_sessao(),
            KeyCode::F(6) => {
                let chave = self.ativa.clone();
                return self.assumir(&chave);
            }
            KeyCode::F(2) => return self.abrir_seletor(),
            KeyCode::F(7) if self.pastas_visivel() => return self.fechar_pastas(),
            KeyCode::F(7) => return self.abrir_pastas(),
            KeyCode::F(3) => return self.trocar_modo(),
            KeyCode::F(4) => return self.focar_fundo(),
            KeyCode::F(5) => return self.trocar_worktree(),
            KeyCode::F(9) => return self.abrir_temas(),
            KeyCode::Char('d') if ctrl => return self.alternar_diff(),
            KeyCode::Char('g') if ctrl => return self.remover_worktree(),
            KeyCode::PageUp | KeyCode::PageDown if self.diff.is_some() => {
                let passo = self.pagina_diff();
                return self.rolar_diff(if k.code == KeyCode::PageUp { -passo } else { passo });
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                let altura = self.area_conversa.height.max(2) as usize;
                let passo = (altura as i64 - 2).max(1);
                let chave = self.ativa.clone();
                if let Some(i) = self.idx(&chave) {
                    let d = if k.code == KeyCode::PageUp { -passo } else { passo };
                    self.sessoes[i].conversa.rolar(d, altura);
                }
                return;
            }
            _ => {}
        }
        match self.foco {
            Foco::Prompt => self.tecla_prompt(k),
            Foco::Sessoes => self.tecla_sessoes(k),
            Foco::Cartao(n) => self.tecla_cartao(n, k),
            Foco::Fundo => self.tecla_fundo(k),
            Foco::Seletor => self.tecla_seletor(k),
            Foco::Pastas => self.tecla_pastas(k),
            Foco::Busca => self.tecla_busca(k),
            Foco::Diff => self.tecla_diff(k),
            Foco::Terminal => self.tecla_terminal(k),
        }
    }

    pub fn abrir_ajuda(&mut self) {
        self.ajuda = true;
        self.ajuda_rolagem = 0;
    }

    /// Na ajuda, as setas e o ``PgUp``/``PgDn`` rolam; ``esc``, ``?``, ``F1``, ``q`` e Enter fecham.
    fn tecla_ajuda(&mut self, k: KeyEvent) {
        let pagina = self.area_ajuda.height.saturating_sub(4).max(1) as usize;
        let r = self.ajuda_rolagem;
        match k.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::F(1) | KeyCode::Char('?') | KeyCode::Char('q') => self.ajuda = false,
            KeyCode::Up => self.ajuda_rolagem = r.saturating_sub(1),
            KeyCode::Down => self.ajuda_rolagem = r + 1,
            KeyCode::PageUp => self.ajuda_rolagem = r.saturating_sub(pagina),
            KeyCode::PageDown | KeyCode::Char(' ') => self.ajuda_rolagem = r + pagina,
            KeyCode::Home => self.ajuda_rolagem = 0,
            // O desenho limita a rolagem ao fim do texto.
            KeyCode::End => self.ajuda_rolagem = usize::MAX / 2,
            _ => {}
        }
    }

    /// ``^b``, e o Tab no prompt: o foco vai para a lista, com o destaque na sessão aberta.
    fn focar_lista(&mut self) {
        self.seletor.aberto = false;
        self.pastas.aberto = false;
        self.foco = Foco::Sessoes;
        if let Some(c) = self.chave_ativa_na_lista() {
            self.lista_destaque = c;
        }
    }

    /// O Tab é do prompt, e não vai para a lista: com texto escrito (quem aperta Tab no meio do
    /// texto segue digitando, e na lista as letras são atalhos, como ``n``, ``e`` e ``E``), com a
    /// sugestão à vista, que ele pega, e na busca do ``^r``, de que ele não sai.
    fn tab_fica_no_prompt(&self) -> bool {
        !self.editor.vazio() || self.menu.aberto() || self.busca_original.is_some() || self.sugestao_vista().is_some()
    }

    fn so_leitura(&self) -> bool {
        self.ativa().map(|s| s.so_leitura).unwrap_or(true)
    }

    fn tecla_prompt(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Esc => {
                if self.cancelar_busca_historico() {
                    return;
                }
                if self.menu.aberto() {
                    self.menu.fechar();
                    self.atualizar_dica();
                } else {
                    self.interromper();
                }
                return;
            }
            // Como no Claude Code: ``?`` com o prompt vazio mostra os atalhos, em vez de escrever.
            // Com uma sugestão à vista, o ``?`` é o começo de outra mensagem.
            KeyCode::Char('?') if !ctrl && !alt && self.editor.vazio() && !self.menu.aberto() && self.busca_original.is_none() && self.sugestao_visivel().is_none() => {
                return self.abrir_ajuda();
            }
            // O Tab vai e volta entre o prompt e a lista. O prompt desligado (a sessão só para
            // ler) também sai pelo Tab. Ctrl+Tab e Alt+Tab, que a janela também entrega, não saem,
            // e a repetição do Tab segurado também não: o foco não fica indo e voltando.
            KeyCode::Tab if !ctrl && !alt && (self.so_leitura() || !self.tab_fica_no_prompt()) => {
                if k.kind == KeyEventKind::Press {
                    self.focar_lista();
                }
                return;
            }
            _ if self.so_leitura() => return, // prompt desligado
            // Ctrl+J chega como LF; Shift+Enter só nos terminais que o mandam diferente do Enter.
            KeyCode::Char('j') if ctrl => self.editor.inserir("\n"),
            KeyCode::Enter if shift || alt => self.editor.inserir("\n"),
            KeyCode::Enter => {
                if self.menu.aberto() {
                    return self.enviado();
                }
                // Como no Claude Code: com o prompt vazio, o Enter manda a sugestão, pelo mesmo
                // caminho (e pela mesma trava) de uma mensagem escrita.
                if let Some((sugestao, cortada)) = self.sugestao_vista() {
                    self.editor.definir(&sugestao);
                    // Uma sugestão que é um comando (``/model``, ``/btw``…) só vai para o prompt:
                    // o Enter não roda o que a pessoa não escreveu. A que saiu cortada na tela
                    // também: o Enter não manda o que a pessoa não leu inteiro.
                    if sugestao.starts_with('/') || cortada {
                        return self.apos_editar();
                    }
                    return self.enviado();
                }
                // Como no Claude Code: "\" logo antes do cursor vira quebra de linha.
                let c = self.editor.cursor;
                if c > 0 && self.editor.texto.as_bytes()[c - 1] == b'\\' {
                    self.editor.trocar(c - 1, c, "\n");
                } else {
                    return self.enviado();
                }
            }
            KeyCode::Tab | KeyCode::BackTab => {
                if self.menu.aberto() {
                    self.completar_menu();
                } else if k.code == KeyCode::Tab && let Some((sugestao, _)) = self.sugestao_vista() {
                    // A sugestão vai para o prompt, para a pessoa mudar antes de mandar. O
                    // Shift+Tab fica de fora: no Claude Code, ele troca o modo de permissão.
                    self.editor.definir(&sugestao);
                    self.apos_editar();
                }
                return;
            }
            // Como num shell com sugestão automática: a seta para a direita, que no prompt vazio
            // não teria para onde andar, também põe a sugestão no prompt.
            KeyCode::Right if !ctrl && !alt && !shift && let Some((sugestao, _)) = self.sugestao_vista() => {
                self.editor.definir(&sugestao);
            }
            KeyCode::Char('r') if ctrl => return self.buscar_historico(),
            // Shift+Insert cola, como no terminal (no modo janela, ninguém cola por nós).
            KeyCode::Char('v') if ctrl => return self.colar_no_prompt(),
            KeyCode::Insert if shift => return self.colar_no_prompt(),
            KeyCode::Up if !shift => {
                if self.menu.aberto() {
                    self.menu.mover(-1);
                    return;
                }
                if self.editor.linha_do_cursor().0 == 0 && self.historico_anterior() {
                    return;
                }
                self.editor.mover_vertical(self.largura_prompt, -1);
                return;
            }
            KeyCode::Down if !shift => {
                if self.menu.aberto() {
                    self.menu.mover(1);
                    return;
                }
                let (linha, total) = self.editor.linha_do_cursor();
                if linha + 1 == total && self.historico_seguinte() {
                    return;
                }
                self.editor.mover_vertical(self.largura_prompt, 1);
                return;
            }
            _ => {
                if !editar(&mut self.editor, &k) {
                    return;
                }
            }
        }
        self.apos_editar();
    }

    fn tecla_sessoes(&mut self, k: KeyEvent) {
        let ctrl_alt = k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        // Na linha da pesquisa, o ``?`` é texto da pesquisa (veja abaixo); nas outras, abre a ajuda.
        if k.code == KeyCode::Char('?') && !ctrl_alt && self.lista_destaque != "?" {
            return self.abrir_ajuda();
        }
        let linhas = fileiras(self);
        let escolhiveis: Vec<String> = linhas.iter().filter(|f| f.escolhivel()).map(|f| f.chave(self)).collect();
        if escolhiveis.is_empty() {
            return;
        }
        let atual = escolhiveis.iter().position(|c| *c == self.lista_destaque).unwrap_or(0);
        // ctrl+v na linha da pesquisa cola nela, como o texto digitado ali.
        if escolhiveis[atual] == "?" && k.code == KeyCode::Char('v') && k.modifiers.contains(KeyModifiers::CONTROL) {
            self.focar_busca();
            return self.colar_na_busca();
        }
        // / pesquisa de qualquer linha; na linha da pesquisa, o que se digita já vai para ela.
        if let KeyCode::Char(c) = k.code
            && !ctrl_alt
            && (c == '/' || escolhiveis[atual] == "?")
        {
            self.focar_busca();
            if c != '/' {
                editar(&mut self.busca, &k);
                self.pesquisa_mudou();
            }
            return;
        }
        let novo = match k.code {
            // alt+↑ e alt+↓ levam o grupo da linha para cima e para baixo; o destaque vai junto.
            KeyCode::Up | KeyCode::Down if k.modifiers.contains(KeyModifiers::ALT) => {
                let chave = escolhiveis[atual].clone();
                return self.mover_grupo_da_linha(&chave, if k.code == KeyCode::Up { -1 } else { 1 });
            }
            KeyCode::Up => atual.saturating_sub(1),
            KeyCode::Down => (atual + 1).min(escolhiveis.len() - 1),
            KeyCode::Home => 0,
            KeyCode::End => escolhiveis.len() - 1,
            // ← recolhe o grupo da linha (e leva o destaque ao cabeçalho); → abre.
            KeyCode::Left | KeyCode::Right => {
                let recolher = k.code == KeyCode::Left;
                if let Some(p) = self.projeto_da_linha(&escolhiveis[atual]) {
                    self.recolher_grupo(&p, Some(recolher));
                    if recolher {
                        self.lista_destaque = format!("#{p}");
                    }
                }
                return;
            }
            KeyCode::Enter => {
                let c = escolhiveis[atual].clone();
                self.escolher_fileira(&c);
                return;
            }
            // + (ou n) abre uma sessão nova no projeto da linha; na linha de nova sessão, escolhe o projeto.
            KeyCode::Char('+') | KeyCode::Char('n') => {
                let c = escolhiveis[atual].clone();
                if c == "+" {
                    return self.abrir_pastas();
                }
                match self.pasta_do_projeto(&c) {
                    Some(p) => {
                        self.nova_sessao_em(p);
                    }
                    None => self.notificar("Este grupo não tem uma pasta de projeto: F7 escolhe a pasta.", Sev::Aviso),
                }
                return;
            }
            // e cria um environment para o projeto da linha; E apaga o do rtc (duas vezes).
            KeyCode::Char('e') if !ctrl_alt => {
                match self.pasta_do_projeto(&escolhiveis[atual]) {
                    Some(p) => self.abrir_novo_environment(Some(p)),
                    None => self.notificar("Este grupo não tem uma pasta de projeto: a última linha do ^n cria o environment em outra pasta.", Sev::Aviso),
                }
                return;
            }
            KeyCode::Char('E') if !ctrl_alt => {
                let c = escolhiveis[atual].clone();
                return self.apagar_environment(&c);
            }
            KeyCode::Esc => return self.interromper(),
            KeyCode::Tab => {
                if k.kind == KeyEventKind::Press {
                    self.foco = Foco::Prompt;
                }
                return;
            }
            _ => return,
        };
        self.lista_destaque = escolhiveis[novo].clone();
    }

    /// A pesquisa da lista: o texto filtra a lista enquanto se digita. Enter abre a primeira
    /// sessão encontrada, ↓ desce para a lista, Esc apaga o texto (sem texto, volta à lista).
    fn tecla_busca(&mut self, k: KeyEvent) {
        let esperar = matches!(k.code, KeyCode::Enter | KeyCode::Down) && self.esperar_a_lista();
        match k.code {
            // A lista com o código ainda não chegou: abrir agora seria abrir a sessão errada, ou
            // nenhuma. O Enter não fica guardado para depois, quando a pessoa já pode estar em
            // outra coisa; a procura é rápida, e basta apertar de novo.
            // ↓ também: ele levaria às linhas da lista velha, e o Enter da lista abriria uma delas.
            KeyCode::Enter | KeyCode::Down if esperar => {
                let tecla = if k.code == KeyCode::Enter { "Enter" } else { "↓" };
                let espera = if self.colando > 0 { "Lendo a área de transferência" } else { "Procurando o código nas sessões do disco" };
                self.notificar(format!("{espera}; aperte {tecla} de novo."), Sev::Info)
            }
            KeyCode::Enter => self.abrir_primeira_da_busca(),
            KeyCode::Down => {
                self.foco = Foco::Sessoes;
                // Como no Enter: a lista pode ter chegado depois do último desenho.
                self.atualizar_entradas();
                let linhas = fileiras(self);
                let depois = linhas.iter().filter(|f| f.escolhivel()).map(|f| f.chave(self)).skip_while(|c| c != "?").nth(1);
                if let Some(c) = depois {
                    self.lista_destaque = c;
                }
            }
            KeyCode::Up => {
                self.foco = Foco::Sessoes;
                self.lista_destaque = "+".into();
            }
            KeyCode::Esc if self.busca.vazio() => self.foco = Foco::Sessoes,
            KeyCode::Esc => {
                self.busca.limpar();
                self.limpezas_busca += 1;
            }
            KeyCode::Tab if k.kind == KeyEventKind::Press => self.foco = Foco::Prompt,
            KeyCode::Tab => {}
            // Na janela não há colar do terminal: o código de uma sessão vem pelo ctrl+v.
            KeyCode::Char('v') if k.modifiers.contains(KeyModifiers::CONTROL) => self.colar_na_busca(),
            _ => {
                editar(&mut self.busca, &k);
                // ctrl+u, ctrl+w ou ctrl+k que deixam a pesquisa vazia desistem do ctrl+v que ainda
                // está lendo, como o Esc. O Backspace não: quem apaga uma letra digitada por engano
                // ainda quer o que colou.
                let limpar = k.modifiers.contains(KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char('u' | 'w' | 'k'));
                if limpar && self.busca.vazio() {
                    self.limpezas_busca += 1;
                }
            }
        }
        self.pesquisa_mudou();
        self.lista_fixa = false;
    }

    /// Enter e ↓ na pesquisa esperam a lista nova: um ctrl+v ainda está lendo o texto, ou a
    /// pesquisa tem um código com que a lista não foi montada e que o id de nenhuma sessão da
    /// lista tem. Quando o código é de uma sessão que já está na lista (uma recente), a procura no
    /// disco não traria outra, e Enter abre o que está na tela sem esperar.
    fn esperar_a_lista(&mut self) -> bool {
        use rats_claude::sessoes::{codigo_casa, validar_uuid};
        if !self.lista_atrasada() {
            return false;
        }
        if self.colando > 0 {
            return true;
        }
        let pendentes = self.codigos_pendentes();
        // A lista pode ter chegado depois do último desenho, que é quem monta as linhas.
        self.atualizar_entradas();
        // Só o id conta: uma sessão que cita o código no nome ("retoma a 95cef2ff") também casa
        // com a pesquisa, e o Enter a abriria no lugar da sessão antiga que tem o id.
        let ids: Vec<String> = self.entradas.iter().filter_map(|e| validar_uuid(&e.chave).map(str::to_lowercase)).collect();
        !pendentes.iter().all(|c| ids.iter().any(|id| codigo_casa(c, id)))
    }

    /// Enter na pesquisa: abre a primeira sessão encontrada.
    pub(super) fn abrir_primeira_da_busca(&mut self) {
        if !self.filtrando() {
            return;
        }
        // A lista com o código pode ter chegado depois do último desenho, que é quem monta as linhas.
        self.atualizar_entradas();
        let primeira = fileiras(self).iter().find(|f| matches!(f, super::desenho::Fileira::Sessao(_))).map(|f| f.chave(self));
        if let Some(c) = primeira {
            self.foco = Foco::Sessoes;
            self.lista_destaque = c.clone();
            self.escolher_fileira(&c);
        }
    }

    fn tecla_cartao(&mut self, n: usize, k: KeyEvent) {
        let chave = self.ativa.clone();
        let Some(i) = self.idx(&chave) else { return };
        let Some(item) = self.sessoes[i].conversa.itens.get_mut(n) else { return };
        item.mudou();
        let mut resolvido = false;
        // O "Sim, e não perguntar de novo" pode levar uma troca de modo (um ``setMode``).
        let mut sempre = false;
        let mut autorizar = false;
        let mut assumir = false;
        let mut palavra_errada = false;
        match &mut item.item {
            Item::Pedido(c) => {
                let opcoes = c.opcoes();
                match k.code {
                    KeyCode::Up => c.destaque = c.destaque.saturating_sub(1),
                    KeyCode::Down => c.destaque = (c.destaque + 1).min(opcoes.len() - 1),
                    KeyCode::Enter => {
                        let d = opcoes[c.destaque.min(opcoes.len() - 1)].1;
                        resolvido = c.decidir(d);
                        sempre = resolvido && d == Decisao::Sempre;
                    }
                    KeyCode::Char(ch) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                        let d = match ch.to_ascii_lowercase() {
                            's' => Some(Decisao::Sim),
                            'a' => Some(Decisao::Sempre),
                            'n' => Some(Decisao::Nao),
                            _ => None,
                        };
                        if let Some(d) = d {
                            resolvido = c.decidir(d);
                            sempre = resolvido && d == Decisao::Sempre;
                        }
                    }
                    KeyCode::Esc => {
                        self.interromper();
                        return;
                    }
                    KeyCode::Tab => self.foco = Foco::Prompt,
                    _ => {}
                }
            }
            Item::Pergunta(c) => {
                if let Some(campo) = &mut c.outra {
                    match k.code {
                        KeyCode::Enter => {
                            let t = campo.texto.trim().to_string();
                            if !t.is_empty() {
                                c.responder(t);
                            }
                        }
                        KeyCode::Esc => c.cancelar(),
                        _ => {
                            editar(campo, &k);
                        }
                    }
                } else {
                    let total = c.opcoes().len();
                    match k.code {
                        KeyCode::Up => c.destaque = c.destaque.saturating_sub(1),
                        KeyCode::Down => c.destaque = (c.destaque + 1).min(total - 1),
                        KeyCode::Enter => {
                            let d = c.destaque;
                            c.usar(d);
                        }
                        KeyCode::Char(ch @ '1'..='9') => c.escolher(ch as usize - '1' as usize),
                        KeyCode::Esc => c.cancelar(),
                        KeyCode::Tab => self.foco = Foco::Prompt,
                        _ => {}
                    }
                }
                resolvido = c.resposta.is_some();
            }
            Item::Cobranca(c) => match k.code {
                KeyCode::Enter => {
                    if c.submeter() {
                        autorizar = true;
                    } else if !c.resolvido {
                        palavra_errada = true;
                    }
                }
                KeyCode::Esc => {
                    self.interromper();
                    return;
                }
                KeyCode::Tab => self.foco = Foco::Prompt,
                _ => {
                    editar(&mut c.campo, &k);
                }
            },
            Item::Assumir(c) => match k.code {
                KeyCode::Enter if !c.resolvido => assumir = true,
                KeyCode::Tab | KeyCode::Esc => self.foco = Foco::Sessoes,
                _ => {}
            },
            _ => {}
        }
        if sempre {
            self.sessoes[i].modo_incerto = true;
        }
        if palavra_errada {
            self.notificar(format!("Para autorizar, digite exatamente {PALAVRA_AUTORIZACAO}."), Sev::Aviso);
        }
        if autorizar {
            self.autorizar(&chave);
        } else if assumir {
            self.assumir(&chave);
        } else if resolvido {
            self.cartao_resolvido(&chave);
        }
    }

    fn tecla_fundo(&mut self, k: KeyEvent) {
        let total = self.ativa().map(|s| s.fundo.len()).unwrap_or(0);
        if total == 0 {
            self.foco = Foco::Prompt;
            return;
        }
        match k.code {
            KeyCode::Up => self.fundo_destaque = self.fundo_destaque.saturating_sub(1),
            KeyCode::Down => self.fundo_destaque = (self.fundo_destaque + 1).min(total - 1),
            KeyCode::Enter => {
                let i = self.fundo_destaque.min(total - 1);
                self.parar_tarefa(i);
            }
            KeyCode::Esc | KeyCode::Tab => self.foco = Foco::Prompt,
            _ => {}
        }
    }

    fn tecla_seletor(&mut self, k: KeyEvent) {
        let total = self.seletor.modelos.len();
        match k.code {
            KeyCode::Up => self.seletor.destaque = self.seletor.destaque.saturating_sub(1),
            KeyCode::Down => self.seletor.destaque = (self.seletor.destaque + 1).min(total.saturating_sub(1)),
            KeyCode::Left | KeyCode::Right => {
                let passo = if k.code == KeyCode::Left { -1 } else { 1 };
                if let Some(m) = self.seletor.escolhido().cloned() {
                    if !m.esforcos.is_empty() {
                        let atual = self.seletor.esforco_de(&m);
                        self.seletor.esforco = passo_esforco(&m.esforcos, atual.as_deref(), passo);
                    }
                }
            }
            KeyCode::Enter => self.confirmar_seletor(true),
            KeyCode::Char('s') | KeyCode::Char('S') => self.confirmar_seletor(false),
            KeyCode::Esc => self.fechar_seletor(),
            KeyCode::Tab => self.fechar_seletor(),
            _ => {}
        }
    }

    fn tecla_pastas(&mut self, k: KeyEvent) {
        if self.pastas.env.is_some() {
            return self.tecla_novo_environment(k);
        }
        // A última linha, depois das pastas, é a do environment novo.
        let total = self.pastas.itens.len();
        match k.code {
            KeyCode::Up => self.pastas.destaque = self.pastas.destaque.saturating_sub(1),
            KeyCode::Down => self.pastas.destaque = (self.pastas.destaque + 1).min(total),
            KeyCode::Enter => self.confirmar_pasta(),
            KeyCode::Tab => self.completar_pasta(),
            KeyCode::Esc | KeyCode::BackTab => self.fechar_pastas(),
            _ => {
                if editar(&mut self.pastas.filtro, &k) {
                    self.filtrar_pastas();
                }
            }
        }
    }

    /// Texto colado (bracketed paste). Arquivo de imagem arrastado vira anexo.
    pub fn colar(&mut self, texto: String) {
        self.sujo = true;
        if self.contas.is_some() {
            return self.colar_contas(&texto);
        }
        // Com a ajuda ou o seletor de tema abertos, nada vai para o campo escondido atrás deles.
        if self.ajuda || self.seletor_temas.is_some() {
            return;
        }
        match self.foco {
            Foco::Prompt if !self.so_leitura() => {
                if let Some(caminho) = anexos::caminho_de_imagem(&texto) {
                    self.anexar_arquivo_de_imagem(caminho);
                    return;
                }
                self.editor.inserir(&texto);
                self.apos_editar();
            }
            Foco::Pastas if self.pastas.env.is_some() => self.colar_no_environment(&texto),
            Foco::Pastas => {
                self.pastas.filtro.inserir(texto.trim());
                self.filtrar_pastas();
            }
            // Na linha da pesquisa, o texto colado vai para ela, como o digitado ali.
            Foco::Busca | Foco::Sessoes if self.foco == Foco::Busca || self.lista_destaque == "?" => {
                self.focar_busca();
                self.busca.inserir(&super::uma_linha(&texto));
                self.pesquisa_mudou();
            }
            Foco::Terminal if !self.terminal_sem_lugar => {
                if let Some(t) = self.terminal_visivel() {
                    t.terminal.colar(&texto);
                }
            }
            Foco::Cartao(n) => {
                let chave = self.ativa.clone();
                let Some(i) = self.idx(&chave) else { return };
                if let Some(item) = self.sessoes[i].conversa.itens.get_mut(n) {
                    match &mut item.item {
                        Item::Cobranca(c) => c.campo.inserir(&texto),
                        Item::Pergunta(c) => {
                            if let Some(campo) = &mut c.outra {
                                campo.inserir(&texto);
                            }
                        }
                        _ => {}
                    }
                    item.mudou();
                }
            }
            _ => {}
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        if self.contas.is_some() {
            return self.mouse_contas(m);
        }
        let (x, y) = (m.column, m.row);
        let dentro = |r: ratatui::layout::Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        // O soltar de um arrasto de cabeçalho acaba com ele mesmo com a ajuda aberta por cima.
        if self.ajuda && m.kind == MouseEventKind::Up(MouseButton::Left) {
            self.largar_arrasto_grupo();
        }
        // Com o seletor de tema aberto, a roda anda pela lista (com a prévia), um clique num tema
        // fica com ele, e um clique fora volta ao tema de antes.
        if let Some(s) = self.seletor_temas.as_ref() {
            let i = s.destaque;
            // O soltar de um arrasto de cabeçalho começado antes do ``F9`` acaba com ele.
            if m.kind == MouseEventKind::Up(MouseButton::Left) {
                self.largar_arrasto_grupo();
            }
            let alvo = self.alvos.iter().rev().find(|(r, _)| dentro(*r)).map(|(_, a)| a.clone());
            match m.kind {
                MouseEventKind::ScrollUp => self.destacar_tema(i.saturating_sub(1)),
                MouseEventKind::ScrollDown => self.destacar_tema(i + 1),
                MouseEventKind::Down(MouseButton::Left) => match alvo {
                    Some(Alvo::Tema(n)) => {
                        self.destacar_tema(n);
                        self.confirmar_tema();
                    }
                    _ if !dentro(self.area_temas) => self.cancelar_temas(),
                    _ => {}
                },
                _ => return,
            }
            self.sujo = true;
            return;
        }
        // Com a ajuda aberta, a roda rola a ajuda e um clique fora dela a fecha.
        if self.ajuda {
            match m.kind {
                MouseEventKind::ScrollUp => self.ajuda_rolagem = self.ajuda_rolagem.saturating_sub(3),
                MouseEventKind::ScrollDown => self.ajuda_rolagem += 3,
                MouseEventKind::Down(MouseButton::Left) if !dentro(self.area_ajuda) => self.ajuda = false,
                _ => return,
            }
            self.sujo = true;
            return;
        }
        match m.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                // O texto anda por baixo do destaque, que é de posições da tela: ele sai.
                self.selecao = None;
                let passo = if m.kind == MouseEventKind::ScrollUp { -3 } else { 3 };
                if dentro(self.area_terminal) {
                    // Para o terminal, rolar para cima é voltar no histórico.
                    self.rolar_terminal(-passo as i32);
                } else if dentro(self.area_conversa) && self.diff.is_some() {
                    self.rolar_diff(passo);
                } else if dentro(self.area_conversa) {
                    let altura = self.area_conversa.height as usize;
                    let chave = self.ativa.clone();
                    if let Some(i) = self.idx(&chave) {
                        self.sessoes[i].conversa.rolar(passo, altura);
                    }
                } else if dentro(self.area_lista) {
                    self.lista_rolagem = (self.lista_rolagem as i64 + passo).max(0) as usize;
                    self.lista_fixa = true;
                    // No meio do arrasto de um cabeçalho, a lista rolada fica parada depois de
                    // soltar, e os alvos de agora não valem mais.
                    if let Some(a) = self.arrasto_grupo.as_mut() {
                        a.lista_fixa_antes = true;
                        a.esperando_desenho = true;
                    }
                }
                self.sujo = true;
            }
            MouseEventKind::Drag(MouseButton::Left) if self.arrasto_grupo.is_some() => self.arrastar_grupo(x, y),
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(s) = self.selecao.as_mut() {
                    s.estender(x, y);
                    self.sujo = true;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.soltar_grupo(x, y);
                if let Some(s) = self.selecao.as_mut() {
                    s.estender(x, y);
                }
                let arrastou = self.selecao.is_some_and(|s| s.arrastou);
                self.copiar_selecao();
                // O link de sessão abre só no clique parado: arrastar a partir dele copia o id.
                if let Some(id) = self.link_no_clique.take().filter(|_| !arrastou) {
                    self.abrir_link_sessao(&id);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.sujo = true;
                let mut alvo = self.alvos.iter().rev().find(|(r, _)| dentro(*r)).map(|(_, a)| a.clone());
                // Um link de sessão espera o botão subir: se o ponteiro não andou, abre a sessão;
                // se andou, foi uma seleção (de um id, para copiar).
                self.link_no_clique = match alvo.take_if(|a| matches!(a, Alvo::Conversa(AlvoConversa::Sessao(_)))) {
                    Some(Alvo::Conversa(AlvoConversa::Sessao(id))) => Some(id),
                    _ => None,
                };
                // Um clique fora do terminal tira o foco dele antes de agir: o que o clique abrir
                // (uma sessão, um seletor) não fica com o foco preso no terminal.
                let saiu_do_terminal = self.foco == Foco::Terminal && !dentro(self.area_painel_terminal);
                let escolheu_o_prompt = matches!(alvo, Some(Alvo::Prompt) | Some(Alvo::Menu(_)));
                if saiu_do_terminal {
                    self.foco = Foco::Prompt;
                }
                // Fora de um alvo, o clique começa uma seleção no painel onde caiu. Sobre um alvo
                // ele age, como sempre: arrastar a partir de um botão não seleciona.
                self.selecao = None;
                if alvo.is_none() {
                    let paineis = [self.area_conversa, self.area_terminal, self.area_lista, self.area_lateral, self.area_tela];
                    if let Some(painel) = paineis.into_iter().find(|r| dentro(*r)) {
                        self.selecao = Some(super::selecao::Selecao::nova(painel, x, y));
                    }
                }
                if self.seletor.aberto && !matches!(alvo, Some(Alvo::Seletor(_))) {
                    self.fechar_seletor();
                }
                if self.pastas.aberto && !matches!(alvo, Some(Alvo::Pasta(_) | Alvo::CampoEnv(_) | Alvo::CriarEnv | Alvo::CaixaEnv)) {
                    self.fechar_pastas();
                }
                // Um arrasto cujo soltar não chegou (a ajuda abriu no meio dele) guarda a ordem aqui.
                self.largar_arrasto_grupo();
                match alvo {
                    // O cabeçalho espera o botão subir: arrastado, ele muda o grupo de lugar.
                    Some(Alvo::Fileira(chave)) if chave.starts_with('#') => {
                        self.lista_destaque = chave.clone();
                        self.foco = Foco::Sessoes;
                        let lista_fixa_antes = self.lista_fixa;
                        self.arrasto_grupo =
                            Some(super::ArrastoGrupo { chave, moveu: false, lista_fixa_antes, esperando_desenho: false, ponteiro: None, soltou: None });
                    }
                    Some(Alvo::Fileira(chave)) => {
                        self.lista_destaque = chave.clone();
                        self.foco = Foco::Sessoes;
                        self.escolher_fileira(&chave);
                    }
                    Some(Alvo::Conversa(AlvoConversa::Pasta)) | Some(Alvo::TrocarPasta) => self.abrir_pastas(),
                    Some(Alvo::Ajuda) => self.abrir_ajuda(),
                    Some(Alvo::Conversa(AlvoConversa::Worktree)) => self.trocar_worktree(),
                    Some(Alvo::NovaNoProjeto(projeto)) => {
                        self.nova_sessao_em(projeto);
                    }
                    // A linha do environment novo abre a caixa mesmo sem pasta na lista.
                    Some(Alvo::Pasta(i)) if i == self.pastas.itens.len() => self.abrir_novo_environment(None),
                    Some(Alvo::Pasta(i)) => {
                        self.pastas.destaque = i;
                        self.confirmar_pasta();
                    }
                    Some(Alvo::CampoEnv(campo)) => self.clicar_campo_env(campo),
                    Some(Alvo::CriarEnv) => self.criar_environment(),
                    Some(Alvo::CaixaEnv) => {}
                    Some(Alvo::Conversa(AlvoConversa::Sugestao(i))) => {
                        let chave = self.ativa.clone();
                        self.enviar(&chave, SUGESTOES[i]);
                    }
                    Some(Alvo::Conversa(AlvoConversa::Opcao { item, opcao })) => {
                        self.foco = Foco::Cartao(item);
                        let chave = self.ativa.clone();
                        let Some(i) = self.idx(&chave) else { return };
                        if let Some(it) = self.sessoes[i].conversa.itens.get_mut(item) {
                            match &mut it.item {
                                Item::Pedido(c) => c.destaque = opcao,
                                Item::Pergunta(c) => c.destaque = opcao,
                                _ => {}
                            }
                            it.mudou();
                        }
                        self.tecla(KeyEvent::from(KeyCode::Enter));
                    }
                    Some(Alvo::Conversa(AlvoConversa::Campo { item })) => self.foco = Foco::Cartao(item),
                    Some(Alvo::Conversa(AlvoConversa::Sessao(_))) => {}
                    Some(Alvo::Conversa(AlvoConversa::Imagem(img))) => self.abrir_imagem(&img),
                    Some(Alvo::Conversa(AlvoConversa::Copiar(codigo))) => self.copiar_texto(codigo.to_string()),
                    Some(Alvo::Prompt) => self.foco = Foco::Prompt,
                    Some(Alvo::Fundo(i)) => {
                        self.foco = Foco::Fundo;
                        self.fundo_destaque = i;
                    }
                    Some(Alvo::Seletor(i)) => {
                        self.seletor.destaque = i;
                        self.confirmar_seletor(true);
                    }
                    Some(Alvo::Menu(i)) => {
                        if let Some(item) = self.menu.itens.get(i).cloned() {
                            self.menu.destaque = i;
                            self.usar_item(item);
                            self.foco = Foco::Prompt;
                        }
                    }
                    // Um clique no painel de diff leva o foco para ele (as setas rolam).
                    None if self.diff.is_some() && dentro(self.area_conversa) => self.foco = Foco::Diff,
                    // Um clique no terminal leva o foco para ele; fora dele, o foco sai.
                    None if dentro(self.area_painel_terminal) => self.focar_terminal(),
                    // Os da tela de contas, que o ``mouse_contas`` trata antes, e os do seletor de
                    // tema, que o começo desta função trata enquanto ele está aberto.
                    Some(Alvo::Conta(_) | Alvo::CampoConta(_) | Alvo::CriarConta | Alvo::Tema(_)) | None => {}
                }
                // Saindo do terminal por um clique que não escolhe o foco (o vazio, o worktree,
                // uma sugestão), o foco vai ao cartão que espera, como o aviso disse. Um clique no
                // prompt ou no menu dele escolhe o prompt.
                if saiu_do_terminal && self.foco == Foco::Prompt && !escolheu_o_prompt {
                    self.focar_pendente_ou_prompt();
                }
            }
            _ => {}
        }
    }

    /// O ponteiro andou com um cabeçalho de grupo preso. Sobre outro grupo que a lista mostra,
    /// o preso passa por ele quando o ponteiro cruza o meio do bloco dele (o cabeçalho e as
    /// sessões). Pelo meio, e não pela borda, o grupo não vai e volta com um tremor do ponteiro
    /// quando os dois têm alturas diferentes: depois da troca, o ponteiro fica do lado certo do
    /// meio novo. Quando a lista muda, os alvos são os de antes até a tela ser desenhada de
    /// novo, e ele espera.
    fn arrastar_grupo(&mut self, x: u16, y: u16) {
        let Some(a) = self.arrasto_grupo.as_mut() else { return };
        if a.esperando_desenho {
            // A conta fica para depois do desenho, que é pedido aqui.
            a.ponteiro = Some((x, y));
            self.sujo = true;
            return;
        }
        let a = a.clone();
        let dentro = |r: ratatui::layout::Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        // Só as linhas da lista contam: o ``+`` do cabeçalho, por cima dela, não esconde o grupo.
        let sob = self.alvos.iter().rev().find_map(|(r, alvo)| match alvo {
            Alvo::Fileira(c) if dentro(*r) => self.projeto_da_linha(c),
            _ => None,
        });
        let projeto = a.chave[1..].to_string();
        let grupos = self.grupos_moviveis();
        let lugar = |p: &str| grupos.iter().position(|g| g == p);
        let Some(alvo) = sob else { return };
        let (Some(de), Some(para)) = (lugar(&projeto), lugar(&alvo)) else { return };
        if de == para {
            return;
        }
        // As linhas do grupo de ``alvo`` que a tela mostra, de ``topo`` até antes de ``fim``.
        let (topo, fim) = self
            .alvos
            .iter()
            .filter_map(|(r, al)| match al {
                Alvo::Fileira(c) if self.projeto_da_linha(c).as_deref() == Some(alvo.as_str()) => Some((r.y, r.y + r.height)),
                _ => None,
            })
            .fold((u16::MAX, 0), |(t, f), (a, b)| (t.min(a), f.max(b)));
        let altura = fim.saturating_sub(topo);
        // Descendo, a metade de baixo; subindo, a de cima. Numa altura ímpar, a linha do meio
        // conta para os dois lados, e um grupo de uma linha só troca com o ponteiro sobre ela.
        let passa = if de < para { y >= topo + altura / 2 } else { y < topo + altura.div_ceil(2) };
        if passa && self.mover_grupo(&projeto, &alvo, de > para)
            && let Some(a) = self.arrasto_grupo.as_mut()
        {
            a.moveu = true;
            a.esperando_desenho = true;
            // Num arrasto rápido, este ponto pode já passar do grupo seguinte: a conta se repete
            // nele depois do desenho, mesmo que o ponteiro pare aqui.
            a.ponteiro = Some((x, y));
            // Até o botão subir, a lista fica parada, como na rolagem pelo mouse: seguir o
            // cabeçalho arrastado mudaria as linhas sob o ponteiro sem ele andar.
            self.lista_fixa = true;
        }
    }

    /// O botão subiu com um cabeçalho de grupo preso. Se o grupo foi para outro lugar, a ordem
    /// fica guardada. Se não foi e o botão subiu sobre o próprio grupo, foi um clique; solto em
    /// outro lugar, não faz nada. Durante a espera por um desenho, o soltar fica para depois
    /// dele, quando os alvos mostram a lista como ela está.
    pub fn soltar_grupo(&mut self, x: u16, y: u16) {
        let Some(a) = self.arrasto_grupo.as_mut() else { return };
        if a.esperando_desenho || a.ponteiro.is_some() {
            a.soltou = Some((x, y));
            self.sujo = true;
            return;
        }
        let Some(a) = self.arrasto_grupo.take() else { return };
        self.acabar_arrasto_grupo(&a);
        let dentro = |r: ratatui::layout::Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        // O alvo de cima, como no botão que desce: o ``+`` do cabeçalho não é o grupo, e uma
        // sessão dele é (o ponteiro escorregou uma linha).
        let sob = self.alvos.iter().rev().find(|(r, _)| dentro(*r)).and_then(|(_, alvo)| match alvo {
            Alvo::Fileira(c) => self.projeto_da_linha(c),
            _ => None,
        });
        if !a.moveu && sob.as_deref() == Some(&a.chave[1..]) {
            self.escolher_fileira(&a.chave);
        }
    }

    /// Depois de cada desenho: a conta do arrasto que ficou pendente, e o soltar que chegou
    /// durante a espera. Diz se fez alguma coisa, e então a tela precisa ser desenhada de novo.
    pub fn seguir_arrasto_grupo(&mut self) -> bool {
        let mut fez = false;
        if let Some((x, y)) = self.arrasto_grupo.as_mut().and_then(|a| a.ponteiro.take()) {
            self.arrastar_grupo(x, y);
            fez = true;
        }
        // Sem troca nova, o soltar que esperava acaba agora; com ela, depois do próximo desenho.
        if let Some(a) = self.arrasto_grupo.as_mut()
            && !a.esperando_desenho
            && a.ponteiro.is_none()
            && let Some((x, y)) = a.soltou.take()
        {
            self.soltar_grupo(x, y);
            fez = true;
        }
        fez
    }
}
