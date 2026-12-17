//! Lógica sem interface: eventos do agente, resumo de ferramentas, sessões e contas de uso.
//!
//! Tudo aqui é testável sem terminal e sem rede.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, Local, TimeZone};

use crate::imagens::{ImagemTela, RefImagem};
use crate::projetos::TEMPORARIAS;
use serde_json::Value;

// --------------------------------------------------------------------------- JSON

/// Verdade "à moda Python" de um valor JSON: nulo, falso, zero, texto/lista/objeto vazios são falsos.
pub fn verdadeiro(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// O texto de um valor JSON como o ``str()`` do Python mostraria (sem aspas nos textos).
pub fn texto_json(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        outro => outro.to_string(),
    }
}

/// O campo como texto, ou ``None`` quando falta ou não é texto.
pub fn campo_str<'a>(v: &'a Value, chave: &str) -> Option<&'a str> {
    v.get(chave).and_then(Value::as_str)
}

fn campo_texto(v: &Value, chave: &str) -> String {
    match v.get(chave) {
        None | Some(Value::Null) => String::new(),
        Some(x) => texto_json(x),
    }
}

fn campo_int(v: &Value, chave: &str) -> i64 {
    match v.get(chave) {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        _ => 0,
    }
}

// --------------------------------------------------------------------------- eventos

#[derive(Clone, Debug, PartialEq)]
pub struct FerramentaUsada {
    pub id: String,
    pub nome: String,
    pub rotulo: String,
    pub alvo: String,
    pub diff: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FerramentaResultado {
    pub id: String,
    pub ok: bool,
    pub resumo: String,
    /// As imagens do resultado (o ``Read`` de um PNG, um print de um MCP), que a conversa
    /// mostra embaixo da linha da ferramenta.
    pub imagens: Vec<RefImagem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LimiteUso {
    pub tipo: String,
    pub utilizacao: Option<f64>,
    pub renova_em: Option<i64>,
    pub status: String,
    pub usando_extra: bool,
    pub status_extra: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Evento {
    Iniciado {
        session_id: String,
        modelo: String,
        mcp: Vec<(String, String)>,
        ferramentas: usize,
        origem_chave: Option<String>,
        /// Modo de permissão em que o Claude Code está de fato (``permissionMode`` do init).
        modo: Option<String>,
    },
    TextoVoce(String),
    /// As imagens que foram com a mensagem da pessoa (no transcript, os blocos de imagem antes
    /// do texto). Vêm depois do ``TextoVoce`` da mesma mensagem e vão para ela.
    ImagensVoce(Vec<RefImagem>),
    /// ``substitui`` fecha o texto que foi aparecendo ao vivo, em vez de abrir outra mensagem.
    TextoClaude { texto: String, substitui: bool },
    /// Saída de um comando de barra local (``/usage``, ``/cost``…): texto já formatado em
    /// linhas, que não passa pelo markdown.
    SaidaComando(String),
    /// Pedaço do texto enquanto o Claude escreve. ``novo`` abre um bloco de texto.
    TextoParcial { texto: String, novo: bool },
    /// O resumo do pensamento do Claude, como o ``TextoClaude``.
    Pensamento { texto: String, substitui: bool },
    /// Pedaço do pensamento enquanto chega, como o ``TextoParcial``.
    PensamentoParcial { texto: String, novo: bool },
    FerramentaUsada(FerramentaUsada),
    FerramentaResultado(FerramentaResultado),
    Tarefas(Vec<(String, String)>),
    TokensSaida(u64),
    LimiteUso(LimiteUso),
    /// Tarefa em segundo plano (comando ou agente) que começou ou terminou.
    /// Ao começar, ``descricao`` é o que ela faz; ao terminar, o resumo que o Claude Code manda.
    TarefaFundo {
        id: String,
        ativa: bool,
        descricao: String,
        tipo: Option<String>,
        status: Option<String>,
    },
    /// Uma tarefa em segundo plano avançou: descrição nova e a última ferramenta que usou.
    ProgressoTarefa { id: String, descricao: String, ultima_ferramenta: Option<String> },
    FimTurno { session_id: String, custo: Option<f64>, uso: Value, erro: Option<String> },
    /// O próximo pedido que o Claude Code prevê para a pessoa (``prompt_suggestion``). Chega
    /// logo depois do ``result``, e o prompt vazio a mostra apagada.
    Sugestao(String),
}

/// Uma tarefa rodando agora numa sessão, como o painel mostra.
#[derive(Clone, Debug)]
pub struct TarefaViva {
    pub id: String,
    pub descricao: String,
    pub tipo: Option<String>,
    pub inicio: std::time::Instant,
    pub ultima_ferramenta: Option<String>,
    pub parando: bool,
}

pub const TERMINAIS: [&str; 4] = ["completed", "failed", "stopped", "killed"];

pub fn tipo_tarefa(tipo: Option<&str>) -> String {
    let t = tipo.unwrap_or("").to_lowercase();
    if t.contains("bash") || t.contains("shell") {
        return "comando".into();
    }
    if t.contains("agent") {
        return "agente".into();
    }
    let t = t.replace('_', " ");
    if t.is_empty() { "tarefa".into() } else { t }
}

pub fn fmt_duracao(segundos: f64) -> String {
    let s = segundos.max(0.0) as i64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{} min", s / 60)
    } else {
        format!("{}h{:02}", s / 3600, (s % 3600) / 60)
    }
}

/// O símbolo e a palavra do fim de uma tarefa em segundo plano.
pub fn fim_tarefa(status: Option<&str>) -> (&'static str, &'static str) {
    match status.unwrap_or("") {
        "failed" => ("✗", "falhou"),
        "stopped" | "killed" => ("■", "parada"),
        _ => ("✓", "terminou"),
    }
}

// --------------------------------------------------------------------------- ferramentas

pub const LIMITE_ALVO: usize = 110;

pub fn rotulo_ferramenta(nome: &str) -> String {
    if nome.starts_with("mcp__") {
        return "MCP".into();
    }
    let fixo = match nome {
        "Read" => "LER",
        "Write" => "ESCREVER",
        "Edit" | "MultiEdit" | "NotebookEdit" => "EDITAR",
        "Bash" | "BashOutput" => "BASH",
        "Grep" => "BUSCA",
        "Glob" => "ARQUIVOS",
        "WebFetch" => "WEB",
        "WebSearch" => "PESQUISA",
        "Task" | "Agent" => "AGENTE",
        "TodoWrite" => "TAREFAS",
        "Skill" => "SKILL",
        "AskUserQuestion" => "PERGUNTA",
        _ => return nome.to_uppercase().chars().take(8).collect(),
    };
    fixo.into()
}

/// A primeira linha, cortada em ``limite`` caracteres; " …" quando havia mais linhas.
pub fn curto(texto: &str, limite: usize) -> String {
    let aparado = texto.trim();
    let mut linhas = aparado.lines();
    let Some(linha) = linhas.next() else { return String::new() };
    if linha.chars().count() > limite {
        let mut s: String = linha.chars().take(limite.saturating_sub(1)).collect();
        s.push('…');
        return s;
    }
    if linhas.next().is_some() { format!("{linha} …") } else { linha.to_string() }
}

fn relativo(caminho: &str, cwd: Option<&str>) -> String {
    if let Some(cwd) = cwd {
        let base = format!("{}/", cwd.trim_end_matches('/'));
        if let Some(resto) = caminho.strip_prefix(&base) {
            return resto.to_string();
        }
    }
    caminho.to_string()
}

pub fn alvo_ferramenta(nome: &str, entrada: &Value, cwd: Option<&str>) -> String {
    let e = entrada;
    let alvo = match nome {
        "Read" | "Write" | "Edit" | "MultiEdit" => relativo(&campo_texto(e, "file_path"), cwd),
        "NotebookEdit" => relativo(&campo_texto(e, "notebook_path"), cwd),
        "Bash" => campo_texto(e, "command"),
        "Grep" => {
            let caminho = e.get("path").filter(|v| verdadeiro(v)).map(texto_json).unwrap_or_else(|| ".".into());
            format!("\"{}\" em {}", campo_texto(e, "pattern"), relativo(&caminho, cwd))
        }
        "Glob" => campo_texto(e, "pattern"),
        "WebFetch" => campo_texto(e, "url"),
        "WebSearch" => campo_texto(e, "query"),
        "Task" | "Agent" => e
            .get("description")
            .filter(|v| verdadeiro(v))
            .or_else(|| e.get("prompt").filter(|v| verdadeiro(v)))
            .map(texto_json)
            .unwrap_or_default(),
        "TodoWrite" => {
            let n = e.get("todos").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            format!("{n} tarefas")
        }
        "AskUserQuestion" => e
            .get("questions")
            .and_then(Value::as_array)
            .map(|ps| ps.iter().filter(|p| p.is_object()).map(|p| campo_texto(p, "question")).collect::<Vec<_>>().join(" · "))
            .unwrap_or_default(),
        _ if nome.starts_with("mcp__") => {
            let partes: Vec<&str> = nome.split("__").collect();
            let (servidor, acao) = if partes.len() >= 3 { (partes[1], *partes.last().unwrap()) } else { ("", nome) };
            let primeiro = e
                .as_object()
                .and_then(|o| o.values().find(|v| v.is_string() || v.is_i64() || v.is_u64() || v.is_boolean()).map(texto_json))
                .unwrap_or_default();
            let mut s = format!("{servidor} · {acao}");
            if !primeiro.is_empty() {
                s.push(' ');
                s.push_str(&primeiro);
            }
            s
        }
        _ => e
            .as_object()
            .and_then(|o| o.values().find_map(|v| v.as_str().map(str::to_string)))
            .unwrap_or_default(),
    };
    curto(&alvo, LIMITE_ALVO)
}

/// O código que a ferramenta insere, inteiro, em linhas com o sinal na frente: ``-`` sai,
/// ``+`` entra, ``$`` é um comando de várias linhas e ``…`` separa as trocas de um MultiEdit.
pub fn diff_ferramenta(nome: &str, entrada: &Value) -> Vec<(String, String)> {
    let linhas = |sinal: &str, texto: &str| -> Vec<(String, String)> {
        texto.lines().map(|x| (sinal.to_string(), x.to_string())).collect()
    };
    let troca = |e: &Value| -> Vec<(String, String)> {
        let mut v = linhas("-", &campo_texto(e, "old_string"));
        v.extend(linhas("+", &campo_texto(e, "new_string")));
        v
    };
    match nome {
        "Edit" => troca(entrada),
        "MultiEdit" => {
            let mut v = Vec::new();
            for (i, e) in entrada.get("edits").and_then(Value::as_array).into_iter().flatten().enumerate() {
                if i > 0 {
                    v.push(("…".to_string(), String::new()));
                }
                v.extend(troca(e));
            }
            v
        }
        "Write" => linhas("+", &campo_texto(entrada, "content")),
        "NotebookEdit" => linhas("+", &campo_texto(entrada, "new_source")),
        // O alvo já mostra o comando de uma linha que cabe nele.
        "Bash" => {
            let comando = campo_texto(entrada, "command");
            let comando = comando.trim();
            if comando.contains('\n') || comando.chars().count() > LIMITE_ALVO { linhas("$", comando) } else { Vec::new() }
        }
        _ => Vec::new(),
    }
}

pub fn texto_do_conteudo(conteudo: &Value) -> String {
    match conteudo {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(itens) => itens
            .iter()
            .filter(|i| campo_str(i, "type") == Some("text"))
            .map(|i| campo_texto(i, "text"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub fn resumo_resultado(nome: &str, conteudo: &Value, erro: bool) -> String {
    let texto = texto_do_conteudo(conteudo);
    let texto = texto.trim();
    let linhas: Vec<&str> = texto.lines().filter(|x| !x.trim().is_empty()).collect();
    if erro {
        return match linhas.first() {
            Some(l) => format!("erro: {}", curto(l, 50)),
            None => "erro".into(),
        };
    }
    match nome {
        "Read" => format!("{} linhas", texto.lines().count()),
        "Grep" | "Glob" => {
            if linhas.is_empty() { "nada encontrado".into() } else { format!("{} resultados", linhas.len()) }
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "feito".into(),
        "Bash" => match linhas.last() {
            Some(l) => format!("OK · {}", curto(l, 40)),
            None => "OK".into(),
        },
        _ => "OK".into(),
    }
}

pub fn tarefas_de(entrada: &Value) -> Vec<(String, String)> {
    entrada
        .get("todos")
        .and_then(Value::as_array)
        .map(|ts| {
            ts.iter()
                .filter(|t| t.is_object())
                .map(|t| {
                    let status = t.get("status").filter(|v| !v.is_null()).map(texto_json).unwrap_or_else(|| "pending".into());
                    (status, campo_texto(t, "content"))
                })
                .collect()
        })
        .unwrap_or_default()
}

// --------------------------------------------------------------------------- tradução

/// Converte mensagens do Claude Code (stream-json ao vivo, ou do transcript) em eventos da interface.
#[derive(Debug, Default)]
pub struct Tradutor {
    pub cwd: Option<String>,
    nomes: HashMap<String, String>,
    /// Blocos de texto ou de pensamento que começaram ao vivo e ainda esperam a mensagem
    /// completa. Eles fecham na ordem em que abriram, os dois tipos na mesma fila.
    ao_vivo: usize,
}

fn eh_nulo(v: Option<&Value>) -> bool {
    v.map(Value::is_null).unwrap_or(true)
}

impl Tradutor {
    pub fn new(cwd: Option<&str>) -> Self {
        Self { cwd: cwd.map(str::to_string), ..Default::default() }
    }

    fn usou(&mut self, id: &str, nome: &str, entrada: &Value) -> Vec<Evento> {
        self.nomes.insert(id.to_string(), nome.to_string());
        let mut eventos = vec![Evento::FerramentaUsada(FerramentaUsada {
            id: id.to_string(),
            nome: nome.to_string(),
            rotulo: rotulo_ferramenta(nome),
            alvo: alvo_ferramenta(nome, entrada, self.cwd.as_deref()),
            diff: diff_ferramenta(nome, entrada),
        })];
        if nome == "TodoWrite" {
            eventos.push(Evento::Tarefas(tarefas_de(entrada)));
        }
        eventos
    }

    fn resultado(&self, id: &str, conteudo: &Value, erro: bool) -> Evento {
        let nome = self.nomes.get(id).map(String::as_str).unwrap_or("");
        let imagens: Vec<RefImagem> = match conteudo {
            Value::Array(blocos) => blocos.iter().filter(|b| campo_str(b, "type") == Some("image")).filter_map(ImagemTela::de_bloco).collect(),
            _ => vec![],
        };
        // Um resultado só de imagem não tem linhas: o resumo diz o tamanho dela. Com texto junto,
        // vale o resumo do texto.
        let so_imagens = conteudo.as_array().is_some_and(|b| b.iter().all(|x| campo_str(x, "type") == Some("image")));
        let resumo = match imagens.as_slice() {
            [img] if !erro && so_imagens => format!("imagem {}", img.descricao()),
            [_, ..] if !erro && so_imagens => format!("{} imagens", imagens.len()),
            _ => resumo_resultado(nome, conteudo, erro),
        };
        Evento::FerramentaResultado(FerramentaResultado { id: id.to_string(), ok: !erro, resumo, imagens })
    }

    fn parcial(&mut self, msg: &Value) -> Vec<Evento> {
        if !eh_nulo(msg.get("parent_tool_use_id")) {
            return vec![];
        }
        let e = msg.get("event").unwrap_or(&Value::Null);
        match campo_str(e, "type") {
            Some("content_block_start") => match e.get("content_block").and_then(|b| campo_str(b, "type")) {
                Some("text") => {
                    self.ao_vivo += 1;
                    vec![Evento::TextoParcial { texto: String::new(), novo: true }]
                }
                Some("thinking") => {
                    self.ao_vivo += 1;
                    vec![Evento::PensamentoParcial { texto: String::new(), novo: true }]
                }
                _ => vec![],
            },
            Some("content_block_delta") if self.ao_vivo > 0 => {
                let delta = e.get("delta").unwrap_or(&Value::Null);
                match (campo_str(delta, "type"), campo_str(delta, "text"), campo_str(delta, "thinking")) {
                    (Some("text_delta"), Some(t), _) if !t.is_empty() => vec![Evento::TextoParcial { texto: t.to_string(), novo: false }],
                    (Some("thinking_delta"), _, Some(t)) if !t.is_empty() => {
                        vec![Evento::PensamentoParcial { texto: t.to_string(), novo: false }]
                    }
                    _ => vec![],
                }
            }
            _ => vec![],
        }
    }

    /// Uma linha do stream-json do Claude Code (já sem as mensagens de controle).
    pub fn traduzir(&mut self, msg: &Value) -> Vec<Evento> {
        match campo_str(msg, "type") {
            Some("stream_event") => self.parcial(msg),
            Some("system") => self.sistema(msg),
            Some("assistant") => {
                if !eh_nulo(msg.get("parent_tool_use_id")) {
                    return vec![];
                }
                let corpo = msg.get("message").unwrap_or(&Value::Null);
                // Os comandos locais respondem com uma mensagem sintética, sem passar pelo modelo.
                if self.ao_vivo == 0 && campo_str(corpo, "model") == Some("<synthetic>") {
                    let texto: Vec<String> = corpo
                        .get("content")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|b| campo_str(b, "type") == Some("text"))
                        .map(|b| campo_texto(b, "text"))
                        .collect();
                    let texto = texto.join("\n").trim_matches('\n').trim_end().to_string();
                    return if texto.trim().is_empty() { vec![] } else { vec![Evento::SaidaComando(texto)] };
                }
                let mut eventos = Vec::new();
                for bloco in corpo.get("content").and_then(Value::as_array).into_iter().flatten() {
                    match campo_str(bloco, "type") {
                        Some("text") => {
                            let texto = campo_texto(bloco, "text").trim().to_string();
                            if self.ao_vivo > 0 {
                                // Mesmo vazio: fecha o bloco que apareceu ao vivo (e some com ele).
                                self.ao_vivo -= 1;
                                eventos.push(Evento::TextoClaude { texto, substitui: true });
                            } else if !texto.is_empty() {
                                eventos.push(Evento::TextoClaude { texto, substitui: false });
                            }
                        }
                        Some("thinking") => {
                            let texto = campo_texto(bloco, "thinking").trim().to_string();
                            if self.ao_vivo > 0 {
                                self.ao_vivo -= 1;
                                eventos.push(Evento::Pensamento { texto, substitui: true });
                            } else if !texto.is_empty() {
                                eventos.push(Evento::Pensamento { texto, substitui: false });
                            }
                        }
                        Some("tool_use") => {
                            let id = campo_texto(bloco, "id");
                            let nome = campo_texto(bloco, "name");
                            eventos.extend(self.usou(&id, &nome, bloco.get("input").unwrap_or(&Value::Null)));
                        }
                        _ => {}
                    }
                }
                if let Some(n) = corpo.get("usage").and_then(|u| u.get("output_tokens")).and_then(Value::as_u64)
                    && n > 0 {
                        eventos.push(Evento::TokensSaida(n));
                    }
                eventos
            }
            Some("user") => {
                if !eh_nulo(msg.get("parent_tool_use_id")) {
                    return vec![];
                }
                let conteudo = msg.get("message").and_then(|m| m.get("content"));
                let Some(Value::Array(blocos)) = conteudo else { return vec![] };
                blocos
                    .iter()
                    .filter(|b| campo_str(b, "type") == Some("tool_result"))
                    .map(|b| {
                        let erro = b.get("is_error").map(verdadeiro).unwrap_or(false);
                        self.resultado(&campo_texto(b, "tool_use_id"), b.get("content").unwrap_or(&Value::Null), erro)
                    })
                    .collect()
            }
            Some("rate_limit_event") => {
                let i = msg.get("rate_limit_info").unwrap_or(&Value::Null);
                vec![Evento::LimiteUso(LimiteUso {
                    tipo: campo_texto(i, "rateLimitType"),
                    utilizacao: i.get("utilization").and_then(Value::as_f64),
                    renova_em: i.get("resetsAt").and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))),
                    status: campo_texto(i, "status"),
                    usando_extra: i.get("isUsingOverage").map(verdadeiro).unwrap_or(false)
                        || i.get("overageInUse").map(verdadeiro).unwrap_or(false),
                    status_extra: campo_str(i, "overageStatus").map(str::to_string),
                })]
            }
            Some("result") => {
                self.ao_vivo = 0;
                let erro = if msg.get("is_error").map(verdadeiro).unwrap_or(false) {
                    Some(msg.get("result").filter(|v| verdadeiro(v)).map(texto_json).unwrap_or_else(|| "erro no turno".into()))
                } else {
                    None
                };
                vec![Evento::FimTurno {
                    session_id: campo_texto(msg, "session_id"),
                    custo: msg.get("total_cost_usd").and_then(Value::as_f64),
                    uso: msg.get("usage").cloned().filter(Value::is_object).unwrap_or(Value::Object(Default::default())),
                    erro,
                }]
            }
            Some("prompt_suggestion") => {
                let texto = campo_texto(msg, "suggestion").trim().to_string();
                if texto.is_empty() { vec![] } else { vec![Evento::Sugestao(texto)] }
            }
            _ => vec![],
        }
    }

    fn sistema(&mut self, msg: &Value) -> Vec<Evento> {
        let opcional = |chave: &str| campo_str(msg, chave).map(str::to_string);
        match campo_str(msg, "subtype") {
            Some("task_started") => vec![Evento::TarefaFundo {
                id: campo_texto(msg, "task_id"),
                ativa: true,
                descricao: campo_texto(msg, "description"),
                tipo: opcional("task_type"),
                status: None,
            }],
            Some("task_progress") => vec![Evento::ProgressoTarefa {
                id: campo_texto(msg, "task_id"),
                descricao: campo_texto(msg, "description"),
                ultima_ferramenta: opcional("last_tool_name"),
            }],
            Some("task_notification") => vec![Evento::TarefaFundo {
                id: campo_texto(msg, "task_id"),
                ativa: false,
                descricao: campo_texto(msg, "summary"),
                tipo: None,
                status: opcional("status"),
            }],
            Some("task_updated") => {
                let status = msg.get("patch").and_then(|p| campo_str(p, "status"));
                match status {
                    Some(s) if TERMINAIS.contains(&s) => vec![Evento::TarefaFundo {
                        id: campo_texto(msg, "task_id"),
                        ativa: false,
                        descricao: String::new(),
                        tipo: None,
                        status: Some(s.to_string()),
                    }],
                    _ => vec![],
                }
            }
            Some("init") => {
                let mcp = msg
                    .get("mcp_servers")
                    .and_then(Value::as_array)
                    .map(|ss| ss.iter().map(|s| (campo_texto(s, "name"), campo_texto(s, "status"))).collect())
                    .unwrap_or_default();
                vec![Evento::Iniciado {
                    session_id: campo_texto(msg, "session_id"),
                    modelo: campo_texto(msg, "model"),
                    mcp,
                    ferramentas: msg.get("tools").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
                    origem_chave: msg.get("apiKeySource").filter(|v| !v.is_null()).map(texto_json),
                    modo: campo_str(msg, "permissionMode").filter(|m| !m.is_empty()).map(str::to_string),
                }]
            }
            _ => vec![],
        }
    }

    /// Converte uma mensagem do transcript (``type`` "user" ou "assistant" e o ``message`` cru da API).
    pub fn traduzir_historico(&mut self, tipo: &str, message: &Value) -> Vec<Evento> {
        let mut eventos = Vec::new();
        let conteudo = message.get("content").unwrap_or(&Value::Null);
        match tipo {
            "user" => {
                if let Value::String(s) = conteudo {
                    if !s.trim().is_empty() && !s.trim_start().starts_with('<') {
                        eventos.push(Evento::TextoVoce(s.trim().to_string()));
                    }
                    return eventos;
                }
                let mut imagens = Vec::new();
                for item in conteudo.as_array().into_iter().flatten() {
                    match campo_str(item, "type") {
                        Some("image") => imagens.extend(ImagemTela::de_bloco(item)),
                        Some("tool_result") => {
                            let erro = item.get("is_error").map(verdadeiro).unwrap_or(false);
                            eventos.push(self.resultado(&campo_texto(item, "tool_use_id"), item.get("content").unwrap_or(&Value::Null), erro));
                        }
                        Some("text") => {
                            let texto = campo_texto(item, "text").trim().to_string();
                            if !texto.is_empty() && !texto.starts_with('<') {
                                eventos.push(Evento::TextoVoce(texto));
                            }
                        }
                        _ => {}
                    }
                }
                if !imagens.is_empty() {
                    // Sem texto que apareça, as imagens abrem uma mensagem própria: senão iriam
                    // para a mensagem de antes.
                    if !eventos.iter().any(|e| matches!(e, Evento::TextoVoce(_))) {
                        eventos.push(Evento::TextoVoce(String::new()));
                    }
                    eventos.push(Evento::ImagensVoce(imagens));
                }
            }
            "assistant" => {
                for item in conteudo.as_array().into_iter().flatten() {
                    match campo_str(item, "type") {
                        Some("text") => {
                            let texto = campo_texto(item, "text").trim().to_string();
                            if !texto.is_empty() {
                                eventos.push(Evento::TextoClaude { texto, substitui: false });
                            }
                        }
                        Some("thinking") => {
                            let texto = campo_texto(item, "thinking").trim().to_string();
                            if !texto.is_empty() {
                                eventos.push(Evento::Pensamento { texto, substitui: false });
                            }
                        }
                        Some("tool_use") => {
                            let entrada = item.get("input").cloned().unwrap_or(Value::Object(Default::default()));
                            eventos.extend(self.usou(&campo_texto(item, "id"), &campo_texto(item, "name"), &entrada));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        eventos
    }
}

// --------------------------------------------------------------------------- sessões

/// Quanto tempo sem gravar faz uma sessão fora do registro contar como parada.
pub const PARADA_MS: i64 = 30 * 60 * 1000;

pub const DIAS: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
pub const LIMITE_TITULO: usize = 80;

/// Uma sessão em disco (``~/.claude/projects/*/<id>.jsonl``), como o SDK do Claude Code a resume.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InfoSessao {
    pub session_id: String,
    pub summary: String,
    pub last_modified: i64,
    pub file_size: u64,
    pub custom_title: Option<String>,
    pub first_prompt: Option<String>,
    pub git_branch: Option<String>,
    pub cwd: Option<String>,
    pub tag: Option<String>,
    pub created_at: Option<i64>,
    /// O fim do arquivo mostra um turno em andamento: o processo morreu no meio do trabalho.
    pub interrompida: bool,
}

/// Uma sessão viva no registro do Claude Code (``~/.claude/sessions/<pid>.json``).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessaoRegistrada {
    pub session_id: String,
    pub status: String,
    pub desde_ms: i64,
    pub pid: i32,
    pub nome: String,
    pub cwd: String,
    pub entrypoint: String,
    pub tmux: String,
    /// Remote Control ligado: o registro traz o ``bridgeSessionId`` da ponte com o claude.ai.
    pub remoto: bool,
}

impl SessaoRegistrada {
    /// Status do registro → estado mostrado na lista.
    pub fn estado(&self) -> Option<&'static str> {
        match self.status.as_str() {
            "busy" | "shell" => Some("processando"),
            "waiting" => Some("esperando"),
            "idle" => Some("terminou"),
            _ => None,
        }
    }
}

/// Uma linha da lista de sessões.
#[derive(Clone, Debug, PartialEq)]
pub struct EntradaSessao {
    pub chave: String,
    pub titulo: String,
    pub sem_nome: bool,
    pub meta: String,
    pub atividade_ms: i64,
    pub estado: Option<String>,
    /// O nome do projeto na primeira sessão de cada grupo (vira o cabeçalho); vazio nas outras.
    pub grupo: String,
    /// O caminho do projeto: o repositório principal, mesmo quando a sessão roda num worktree.
    pub projeto: String,
    pub cwd: Option<String>,
    /// Aberta agora em outro processo (outro terminal).
    pub viva_fora: bool,
    /// O environment do app do Claude que dá nome ao grupo; vazio quando o projeto não tem um.
    pub environment: String,
    /// A cor desse environment no app (``orange``, ``green``…).
    pub cor: String,
}

/// O que o app sabe de uma sessão que ele mesmo tem aberta.
#[derive(Clone, Debug, PartialEq)]
pub struct SessaoNoApp {
    pub chave: String,
    pub session_id: Option<String>,
    pub titulo: Option<String>,
    pub estado: Option<String>,
    pub atividade_ms: i64,
    /// O processo do Claude Code está aberto no app. Sem ele (reaberta ao iniciar, aberta só para
    /// ler), a atividade no app é só a de abrir e ler, e a sessão em disco fica com a data do
    /// transcript e a do registro.
    pub processo: bool,
    /// A pasta da sessão; vazia, vale a pasta do app.
    pub cwd: String,
}

/// O nome dado pela pessoa ou gerado pelo Claude; ``None`` se a sessão não tem nome.
pub fn nome_da_sessao(info: &InfoSessao) -> Option<String> {
    if let Some(t) = info.custom_title.as_deref().filter(|t| !t.is_empty()) {
        return Some(curto(t, LIMITE_TITULO));
    }
    if !info.summary.is_empty() && Some(info.summary.as_str()) != info.first_prompt.as_deref() {
        return Some(curto(&info.summary, LIMITE_TITULO));
    }
    None
}

pub fn data_local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(|| Local.timestamp_millis_opt(0).unwrap())
}

pub fn fmt_quando(ms: i64, agora: DateTime<Local>) -> String {
    let quando = data_local(ms);
    let segundos = (agora - quando).num_milliseconds() as f64 / 1000.0;
    if segundos < 60.0 {
        return "agora".into();
    }
    if segundos < 3600.0 {
        return format!("há {} min", (segundos / 60.0) as i64);
    }
    let dias = (agora.date_naive() - quando.date_naive()).num_days();
    if dias <= 0 {
        quando.format("%H:%M").to_string()
    } else if dias == 1 {
        format!("ontem {}", quando.format("%H:%M"))
    } else if dias < 7 {
        format!("{} {}", DIAS[quando.weekday().num_days_from_monday() as usize], quando.format("%H:%M"))
    } else {
        quando.format("%d/%m").to_string()
    }
}

fn nome_pasta(caminho: &str) -> String {
    caminho.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// Junta as sessões em disco, o registro de sessões vivas e as que o app tem abertas.
///
/// As sessões ficam juntas por projeto (``projetos`` diz o projeto de cada pasta; uma pasta
/// fora do mapa é o próprio projeto). Os projetos ficam na ordem de criação: primeiro os de
/// ``ordem``, na ordem dela; depois os que ainda não estão nela, pela sessão mais antiga de cada
/// um. Dentro do projeto, a sessão mais recente vem em cima. O estado vem do app (que sabe das
/// tarefas em segundo plano), senão do registro do Claude Code. Sem processo vivo no registro e
/// sem estado no app (fora dele, só aberta para ler, ou com o turno acabado porque o processo
/// caiu), a sessão cujo arquivo acaba no meio de um turno fica ``interrompida``, desde que esteja
/// parada: gravada antes do boot (``boot_ms``) ou há [`PARADA_MS`]. Uma rodada sem interface
/// (``claude -p``, o Agent SDK) pode não estar no registro, e no meio de uma ferramenta o arquivo
/// dela parece cortado.
#[allow(clippy::too_many_arguments)]
pub fn montar_lista(
    infos: &[InfoSessao],
    agora: DateTime<Local>,
    boot_ms: i64,
    cwd: Option<&str>,
    registro: &HashMap<String, SessaoRegistrada>,
    no_app: &[SessaoNoApp],
    projetos: &HashMap<String, String>,
    ordem: &[String],
) -> Vec<EntradaSessao> {
    let projeto_de = |c: Option<&str>| -> String {
        let c = c.unwrap_or("").trim_end_matches('/');
        projetos.get(c).cloned().unwrap_or_else(|| c.to_string())
    };
    let mut por_id: HashMap<&str, &SessaoNoApp> =
        no_app.iter().filter_map(|s| s.session_id.as_deref().map(|id| (id, s))).collect();
    let mut usados: std::collections::HashSet<String> = Default::default();
    let mut entradas = Vec::new();
    // Quando cada projeto apareceu: a criação da sessão mais antiga dele.
    let mut criacao: HashMap<String, i64> = HashMap::new();
    let mut anotar = |projeto: &str, ms: i64| {
        let m = criacao.entry(projeto.to_string()).or_insert(ms);
        *m = (*m).min(ms);
    };

    for info in infos {
        let reg = registro.get(&info.session_id);
        let app = por_id.remove(info.session_id.as_str());
        if app.is_some() {
            usados.insert(info.session_id.clone());
        }
        let no_app_ms = app.filter(|a| a.processo).map(|a| a.atividade_ms).unwrap_or(0);
        let atividade = info.last_modified.max(reg.map(|r| r.desde_ms).unwrap_or(0)).max(no_app_ms);
        // Sem processo vivo no registro, o arquivo diz se o turno ficou no meio. A sessão aberta no
        // app sem turno em andamento (só aberta para ler, ou com o processo caído) continua
        // interrompida: nada a retomou.
        let parada = info.last_modified < boot_ms || agora.timestamp_millis() - info.last_modified >= PARADA_MS;
        let cortada = || (reg.is_none() && info.interrompida && parada).then(|| "interrompida".to_string());
        // A aberta no app sem estado (sem processo aqui) pode estar viva em outro terminal: aí
        // vale o registro.
        let estado = match (app, reg) {
            (Some(a), _) => match a.estado.as_deref() {
                None => cortada().or_else(|| reg.and_then(|r| r.estado()).map(str::to_string)),
                Some("terminou") => cortada().or_else(|| a.estado.clone()),
                Some(_) => a.estado.clone(),
            },
            (None, Some(r)) => r.estado().map(str::to_string),
            (None, None) => cortada(),
        };
        let nome = nome_da_sessao(info);
        let sem_nome = nome.is_none();
        let titulo = nome.unwrap_or_else(|| {
            let base = info
                .first_prompt
                .clone()
                .filter(|p| !p.is_empty())
                .or_else(|| app.and_then(|a| a.titulo.clone()))
                .unwrap_or_default();
            let t = curto(&base, LIMITE_TITULO);
            if t.is_empty() { "sem nome".into() } else { t }
        });
        let pasta = info.cwd.clone().filter(|c| !c.is_empty()).or_else(|| reg.map(|r| r.cwd.clone()).filter(|c| !c.is_empty()));
        let projeto = projeto_de(pasta.as_deref());
        anotar(&projeto, info.created_at.unwrap_or(atividade));
        let mut partes = vec![fmt_quando(atividade, agora)];
        // O cabeçalho já diz o projeto: a pasta só aparece quando é outra (um worktree, uma subpasta).
        if let Some(p) = pasta.as_deref()
            && p.trim_end_matches('/') != projeto {
                partes.push(nome_pasta(p));
            }
        if reg.is_some() && app.is_none() {
            partes.push("outro terminal".into());
        }
        if let Some(b) = info.git_branch.as_deref()
            && !b.is_empty() && b != "HEAD" {
                partes.push(b.to_string());
            }
        entradas.push(EntradaSessao {
            chave: info.session_id.clone(),
            titulo,
            sem_nome,
            meta: partes.join(" · "),
            atividade_ms: atividade,
            estado,
            grupo: String::new(),
            projeto,
            cwd: pasta,
            viva_fora: reg.is_some() && app.is_none(),
            environment: String::new(),
            cor: String::new(),
        });
    }

    for app in no_app {
        if let Some(id) = &app.session_id
            && usados.contains(id) {
                continue; // já entrou junto com a sessão em disco
            }
        let pasta = Some(app.cwd.as_str()).filter(|c| !c.is_empty()).or(cwd);
        let projeto = projeto_de(pasta);
        anotar(&projeto, app.atividade_ms);
        entradas.push(EntradaSessao {
            chave: app.session_id.clone().unwrap_or_else(|| app.chave.clone()),
            titulo: app.titulo.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| "nova sessão".into()),
            sem_nome: true,
            meta: fmt_quando(app.atividade_ms, agora),
            atividade_ms: app.atividade_ms,
            estado: app.estado.clone(),
            grupo: String::new(),
            projeto,
            cwd: pasta.map(str::to_string),
            viva_fora: false,
            environment: String::new(),
            cor: String::new(),
        });
    }

    let posicao: HashMap<&str, usize> = ordem.iter().enumerate().rev().map(|(i, p)| (p.as_str(), i)).collect();
    // Os projetos de verdade em cima; "sem pasta" e as temporárias no fim, nessa ordem.
    let fim = |p: &str| match p {
        TEMPORARIAS => 2,
        "" => 1,
        _ => 0,
    };
    // Os de ``ordem`` na posição deles; os outros depois, pela criação.
    let lugar = |p: &str| (fim(p), posicao.get(p).copied().unwrap_or(usize::MAX), criacao[p]);
    entradas.sort_by(|a, b| {
        lugar(&a.projeto)
            .cmp(&lugar(&b.projeto))
            .then_with(|| a.projeto.cmp(&b.projeto))
            .then_with(|| b.atividade_ms.cmp(&a.atividade_ms))
    });
    // Dois projetos com o mesmo nome em pastas diferentes: o cabeçalho leva a pasta de cima.
    let mut por_nome: HashMap<String, std::collections::HashSet<&str>> = HashMap::new();
    for e in &entradas {
        por_nome.entry(nome_grupo(&e.projeto)).or_default().insert(e.projeto.as_str());
    }
    let repetidos: std::collections::HashSet<String> =
        por_nome.into_iter().filter(|(_, ps)| ps.len() > 1).map(|(n, _)| n).collect();
    let mut ultimo: Option<String> = None;
    for e in entradas.iter_mut() {
        if ultimo.as_deref() != Some(e.projeto.as_str()) {
            let nome = nome_grupo(&e.projeto);
            e.grupo = if repetidos.contains(&nome) { nome_com_pai(&e.projeto) } else { nome };
            ultimo = Some(e.projeto.clone());
        }
    }
    entradas
}

/// Dá aos grupos dos projetos de ``rotulos`` o nome e a cor do environment do app do Claude.
/// Fica fora de ``montar_lista`` porque não mexe na ordem nem em quem fica com quem: só no nome.
pub fn aplicar_rotulos(entradas: &mut [EntradaSessao], rotulos: &HashMap<String, crate::environments::Rotulo>) {
    for e in entradas.iter_mut() {
        let Some(r) = rotulos.get(&e.projeto) else { continue };
        if !e.grupo.is_empty() {
            e.grupo = r.nome.clone();
        }
        e.environment = r.nome.clone();
        e.cor = r.cor.clone();
    }
}

/// Quantas sessões um grupo mostra antes de pedir "ver todas", quando não tem mais que isso em execução.
pub const SESSOES_POR_GRUPO: usize = 6;

/// A sessão tem um processo vivo: trabalhando, esperando você ou parada com o processo aberto,
/// aqui ou em outro terminal (o registro pode trazer um status que a lista não conhece).
pub fn em_execucao(e: &EntradaSessao) -> bool {
    e.viva_fora || matches!(e.estado.as_deref(), Some("processando" | "esperando" | "terminou"))
}

/// Quais sessões de ``grupo`` (na ordem da lista, a mais ativa em cima) aparecem com o grupo
/// cortado. As em execução e as ``fixas`` (a da tela e as abertas com processo no app) aparecem
/// sempre, e as outras completam o grupo, as mais recentes primeiro, até ele ter ``limite``. Assim
/// um grupo com muitas sessões antigas mostra o que está vivo, e nenhuma sessão viva some por
/// causa do corte. As reabertas ao iniciar, sem processo, não são fixas: o app guarda todas as
/// que a pessoa abriu e não fechou, e elas encheriam o grupo de sessões paradas há dias.
pub fn visiveis_no_grupo(grupo: &[EntradaSessao], fixas: &[String], limite: usize) -> Vec<bool> {
    let fixa = |e: &EntradaSessao| em_execucao(e) || fixas.contains(&e.chave);
    let mut vagas = limite.saturating_sub(grupo.iter().filter(|e| fixa(e)).count());
    grupo
        .iter()
        .map(|e| {
            if fixa(e) {
                return true;
            }
            let cabe = vagas > 0;
            vagas = vagas.saturating_sub(1);
            cabe
        })
        .collect()
}

/// Minúsculas e sem acento, para a pesquisa achar "sessao" em "Sessão".
fn dobrar(texto: &str) -> String {
    texto
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// A sessão ``e`` aparece na pesquisa ``busca``: cada palavra dela está no título, na linha de
/// baixo (hora, pasta, branch), no nome do projeto ou no do environment, ou é um pedaço do código
/// da sessão (o id do Claude Code, que as outras sessões citam). Sem maiúsculas nem acentos.
pub fn casa_busca(e: &EntradaSessao, busca: &str) -> bool {
    let onde = dobrar(&format!("{}\n{}\n{}\n{}", e.titulo, e.meta, nome_grupo(&e.projeto), e.environment));
    // A chave de uma sessão nova, que ainda não tem id, é interna (``s3``) e fica de fora.
    let codigo = crate::sessoes::validar_uuid(&e.chave).map(str::to_lowercase).unwrap_or_default();
    dobrar(busca)
        .split_whitespace()
        .all(|palavra| onde.contains(palavra) || trechos_de_codigo(palavra).any(|t| crate::sessoes::codigo_casa(t, &codigo)))
}

/// Os trechos da palavra (em minúsculas) feitos só de algarismos hexadecimais e hífens, sem os
/// hífens das pontas, que podem ter um pedaço do código de uma sessão (veja [`eh_codigo`]). O id
/// copiado de uma frase, de um markdown ou de um JSON vem grudado em pontuação e rótulos
/// (``(95cef2ff).``, ``claude-95cef2ff``, ``"sessionId":"95cef2ff-…",``); as letras de ``a`` a
/// ``f`` de um rótulo ficam no trecho, e quem tira a diferença é o
/// [`codigo_casa`](crate::sessoes::codigo_casa), que procura um pedaço em comum com o id. Valem
/// todos os trechos, e não só o mais longo: uma linha de JSON sem espaços é uma palavra só, com
/// vários ids do mesmo tamanho (``parentUuid``, ``sessionId``, ``uuid``), e o da sessão pode ser
/// qualquer um.
fn trechos_de_codigo(palavra: &str) -> impl Iterator<Item = &str> {
    palavra.split(|c: char| !matches!(c, '0'..='9' | 'a'..='f' | '-')).map(|t| t.trim_matches('-')).filter(|t| eh_codigo(t))
}

/// O trecho (em minúsculas) pode ter um pedaço do código de uma sessão: só algarismos
/// hexadecimais e hífens, com pelo menos [`MIN_CODIGO`](crate::sessoes::MIN_CODIGO) algarismos
/// (os hífens não contam, como no [`codigo_casa`](crate::sessoes::codigo_casa)). O primeiro
/// bloco de um id pode ser todo de algarismos (``12345678``) ou todo de letras (``abcdefab``): os
/// dois valem.
fn eh_codigo(trecho: &str) -> bool {
    trecho.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f' | '-'))
        && trecho.chars().filter(|&c| c != '-').count() >= crate::sessoes::MIN_CODIGO
}

/// Os trechos das palavras da pesquisa que podem ter um pedaço do código de uma sessão (veja
/// [`eh_codigo`]): o primeiro bloco do id, o id inteiro, o id com um rótulo grudado. Com eles, a
/// lista procura também nas sessões antigas, que não estão entre as recentes.
pub fn codigos_na_busca(busca: &str) -> Vec<String> {
    // Dobrada como no ``casa_busca``, para os dois tirarem os mesmos trechos da palavra (``é95cef2ff``).
    let dobrada = dobrar(busca);
    let mut codigos: Vec<String> = dobrada.split_whitespace().flat_map(trechos_de_codigo).map(str::to_string).collect();
    codigos.sort();
    codigos.dedup();
    codigos
}

/// A ordem dos grupos com ``projeto`` tirado do lugar e posto logo antes de ``alvo`` (``antes``)
/// ou logo depois. Os projetos guardados que não estão na lista agora ficam onde estavam, e por
/// isso o grupo anda só em relação ao vizinho que se vê. Sem os dois na ordem, ou com os dois
/// iguais, ela não muda.
pub fn mover_projeto(ordem: &[String], projeto: &str, alvo: &str, antes: bool) -> Vec<String> {
    if projeto == alvo || !ordem.iter().any(|p| p == projeto) || !ordem.iter().any(|p| p == alvo) {
        return ordem.to_vec();
    }
    let mut v: Vec<String> = ordem.iter().filter(|p| *p != projeto).cloned().collect();
    let i = v.iter().position(|p| p == alvo).unwrap_or(0) + usize::from(!antes);
    v.insert(i, projeto.to_string());
    v
}

/// Os projetos de ``entradas`` (na ordem da lista) que ainda não estão em ``ordem``, para
/// entrarem no fim dela. "sem pasta" e as temporárias ficam de fora: vão sempre no fim da lista.
pub fn projetos_novos<'a>(entradas: impl IntoIterator<Item = &'a EntradaSessao>, ordem: &'a [String]) -> Vec<String> {
    let mut vistos: std::collections::HashSet<&str> = ordem.iter().map(String::as_str).collect();
    entradas
        .into_iter()
        .map(|e| e.projeto.as_str())
        .filter(|p| !p.is_empty() && *p != TEMPORARIAS)
        .filter(|p| vistos.insert(p))
        .map(str::to_string)
        .collect()
}

/// O cabeçalho do grupo de ``projeto``.
pub fn nome_grupo(projeto: &str) -> String {
    if projeto == TEMPORARIAS {
        return "temporárias".into();
    }
    let nome = crate::projetos::nome_projeto(projeto);
    if nome.is_empty() { "sem pasta".into() } else { nome }
}

/// ``/x/a/scratchpad`` → ``a/scratchpad``.
fn nome_com_pai(projeto: &str) -> String {
    let partes: Vec<&str> = projeto.trim_end_matches('/').rsplit('/').take(2).collect();
    match partes.as_slice() {
        [nome, pai] if !pai.is_empty() => format!("{pai}/{nome}"),
        _ => nome_grupo(projeto),
    }
}

// --------------------------------------------------------------------------- uso

pub fn nome_limite(tipo: &str) -> String {
    match tipo {
        "five_hour" => "Sessão · 5h",
        "seven_day" => "Semana",
        "seven_day_opus" => "Semana · Opus",
        "seven_day_sonnet" => "Semana · Sonnet",
        "overage" => "Extra",
        outro => return outro.to_string(),
    }
    .to_string()
}

pub const LIMITES_FIXOS: [&str; 2] = ["five_hour", "seven_day"];
pub const BALDES_RITMO: usize = 24;

/// A capacidade que o Claude Code lista no ``initialize`` quando o ``get_usage`` com
/// ``detached`` não segura as mensagens seguintes. Sem ela, o pedido faria o prompt esperar a
/// leitura do uso no claude.ai, e o painel fica só com o ``rate_limit_event``.
pub const CAPACIDADE_USO_DESTACADO: &str = "get_usage_detached_v1";

/// Se a resposta do ``initialize`` lista a ``capacidade``.
pub fn tem_capacidade(info: Option<&Value>, capacidade: &str) -> bool {
    info.and_then(|i| i.get("capabilities"))
        .and_then(Value::as_array)
        .is_some_and(|c| c.iter().any(|v| v.as_str() == Some(capacidade)))
}

/// Uma janela do plano na resposta do ``get_usage``, no formato do ``rate_limit_event``.
#[derive(Clone, Debug, PartialEq)]
pub struct JanelaPlano {
    pub tipo: String,
    /// Fração de 0 a 1; ``None`` quando a janela veio sem número.
    pub utilizacao: Option<f64>,
    /// Segundos desde 1970.
    pub renova_em: Option<i64>,
    /// ``false`` quando a janela veio ``null``: nenhuma aberta.
    pub aberta: bool,
}

/// O que a resposta do ``get_usage`` diz das janelas do plano.
#[derive(Clone, Debug, PartialEq)]
pub enum UsoPlanoLido {
    /// A conta não tem limites de plano (chave de API, provedor de nuvem).
    SemPlano,
    /// A leitura no claude.ai falhou: os limites vieram ``null``.
    Falhou,
    Janelas(Vec<JanelaPlano>),
}

/// As janelas de 5h e da semana na resposta do ``get_usage``. O ``rate_limit_event`` só traz a
/// porcentagem quando o uso chega perto do limite, e por isso o painel pede o ``get_usage``, que
/// traz o número da tela do ``/usage``. A janela que não veio fica de fora.
pub fn ler_uso_plano(resposta: &Value) -> UsoPlanoLido {
    if resposta.get("rate_limits_available").and_then(Value::as_bool) == Some(false) {
        return UsoPlanoLido::SemPlano;
    }
    let Some(janelas) = resposta.get("rate_limits").and_then(Value::as_object) else { return UsoPlanoLido::Falhou };
    let lidas = LIMITES_FIXOS.iter().filter_map(|tipo| {
        let janela = janelas.get(*tipo)?;
        let tipo = tipo.to_string();
        Some(JanelaPlano {
            tipo,
            utilizacao: janela.get("utilization").and_then(Value::as_f64).map(|p| p / 100.0),
            renova_em: campo_str(janela, "resets_at").and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|d| d.timestamp()),
            aberta: !janela.is_null(),
        })
    });
    UsoPlanoLido::Janelas(lidas.collect())
}

/// Uma porcentagem de limite, com a renovação da janela dela e quando o app soube dela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Medida {
    pub utilizacao: f64,
    pub renova_em: Option<i64>,
    /// Do ``rate_limit_event``, quando ele chegou; do ``get_usage``, quando o pedido saiu (a
    /// resposta pode chegar depois de um evento mais novo).
    pub em_ms: i64,
}

/// A porcentagem que o painel mostra: a medida mais nova, entre a do ``rate_limit_event`` e a do
/// ``get_usage``, de uma janela que ainda não renovou. O status (aviso, limite atingido) não
/// entra aqui: ele vem só do ``rate_limit_event``.
pub fn medida_atual(medidas: impl IntoIterator<Item = Medida>, agora: i64) -> Option<Medida> {
    medidas.into_iter().filter(|m| m.renova_em.is_none_or(|r| r > agora)).max_by_key(|m| m.em_ms)
}

#[derive(Clone, Debug)]
pub struct Uso {
    pub contexto_tokens: u64,
    pub contexto_max: u64,
    pub contexto_pct: f64,
    pub autocompactar: bool,
    pub custo: f64,
    pub turnos: u64,
    pub entrada: u64,
    pub saida: u64,
    pub cache_lido: u64,
    pub cache_criado: u64,
    pub ritmo: Vec<u64>,
    minuto: Option<i64>,
}

impl Default for Uso {
    fn default() -> Self {
        Self {
            contexto_tokens: 0,
            contexto_max: 0,
            contexto_pct: 0.0,
            autocompactar: true,
            custo: 0.0,
            turnos: 0,
            entrada: 0,
            saida: 0,
            cache_lido: 0,
            cache_criado: 0,
            ritmo: vec![0; BALDES_RITMO],
            minuto: None,
        }
    }
}

fn num(v: &Value, chave: &str) -> u64 {
    campo_int(v, chave).max(0) as u64
}

impl Uso {
    pub fn aplicar_fim(&mut self, custo: Option<f64>, uso: &Value) {
        // total_cost_usd é acumulado pelo processo do CLI; max() protege contra regressão.
        if let Some(c) = custo {
            self.custo = self.custo.max(c);
        }
        self.turnos += 1;
        self.entrada += num(uso, "input_tokens");
        self.saida += num(uso, "output_tokens");
        self.cache_lido += num(uso, "cache_read_input_tokens");
        self.cache_criado += num(uso, "cache_creation_input_tokens");
    }

    pub fn aplicar_contexto(&mut self, resp: &Value) {
        self.contexto_tokens = num(resp, "totalTokens");
        let max = num(resp, "maxTokens");
        self.contexto_max = if max > 0 { max } else { num(resp, "rawMaxTokens") };
        self.contexto_pct = resp.get("percentage").and_then(Value::as_f64).unwrap_or(0.0);
        self.autocompactar = resp.get("isAutoCompactEnabled").map(verdadeiro).unwrap_or(true);
    }

    pub fn registrar_tokens(&mut self, n: u64, agora_s: f64) {
        let minuto = (agora_s / 60.0).floor() as i64;
        let base = *self.minuto.get_or_insert(minuto);
        let avanco = minuto - base;
        if avanco > 0 {
            let avanco = (avanco as usize).min(BALDES_RITMO);
            self.ritmo.drain(..avanco);
            self.ritmo.extend(std::iter::repeat_n(0, avanco));
            self.minuto = Some(minuto);
        }
        if let Some(ultimo) = self.ritmo.last_mut() {
            *ultimo += n;
        }
    }

    pub fn cache_pct(&self) -> Option<u64> {
        let total = self.entrada + self.cache_lido + self.cache_criado;
        if total == 0 {
            return None;
        }
        Some((100.0 * self.cache_lido as f64 / total as f64).round_ties_even() as u64)
    }
}

pub fn fmt_mil(n: u64) -> String {
    if n < 1000 {
        n.to_string()
    } else if n < 10_000 {
        format!("{:.1} mil", n as f64 / 1000.0).replace('.', ",")
    } else if n < 1_000_000 {
        format!("{} mil", (n as f64 / 1000.0).round_ties_even() as u64)
    } else {
        format!("{:.1} mi", n as f64 / 1_000_000.0).replace('.', ",")
    }
}

pub fn fmt_renova(ts: Option<i64>, agora: DateTime<Local>) -> String {
    let Some(ts) = ts.filter(|t| *t != 0) else { return String::new() };
    let quando = data_local(ts * 1000);
    if quando.date_naive() == agora.date_naive() {
        format!("renova às {}", quando.format("%H:%M"))
    } else {
        format!("renova {} {}", DIAS[quando.weekday().num_days_from_monday() as usize], quando.format("%H:%M"))
    }
}

// --------------------------------------------------------------------------- comandos de barra

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comando {
    pub nome: String,
    pub descricao: String,
    pub dica: String,
    pub apelidos: Vec<String>,
}

/// Os comandos de barra que a sessão aceita, da resposta do ``initialize``.
pub fn ler_comandos(info: Option<&Value>) -> Vec<Comando> {
    let mut comandos: Vec<Comando> = info
        .and_then(|i| i.get("commands"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("name").map(verdadeiro).unwrap_or(false))
        .map(|c| Comando {
            nome: campo_texto(c, "name"),
            descricao: curto(&campo_texto(c, "description"), 120),
            dica: campo_texto(c, "argumentHint"),
            apelidos: c
                .get("aliases")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(texto_json).collect())
                .unwrap_or_default(),
        })
        .collect();
    comandos.sort_by(|a, b| a.nome.cmp(&b.nome));
    comandos
}

/// Comandos que combinam com o que foi digitado depois da barra.
///
/// Só vale enquanto se digita o nome: com espaço (já nos argumentos) não sugere nada.
/// Primeiro os que começam com o texto (no nome ou num apelido), depois os que o contêm.
pub fn filtrar_comandos(comandos: &[Comando], texto: &str) -> Vec<Comando> {
    let Some(busca) = texto.strip_prefix('/') else { return vec![] };
    if texto.contains(' ') {
        return vec![];
    }
    let busca = busca.to_lowercase();
    let comeca: Vec<&Comando> = comandos
        .iter()
        .filter(|c| c.nome.to_lowercase().starts_with(&busca) || c.apelidos.iter().any(|a| a.to_lowercase().starts_with(&busca)))
        .collect();
    let contem = comandos.iter().filter(|c| !comeca.contains(c) && c.nome.to_lowercase().contains(&busca));
    comeca.iter().copied().chain(contem).cloned().collect()
}

/// O ``/btw``, que o próprio app faz. No Claude Code ele é um comando da tela do terminal, e
/// por isso não vem na lista do ``initialize``: mandado como mensagem, o Claude Code só diz que
/// ele não existe ali, e o texto fica na conversa. O app manda a pergunta pelo canal de
/// controle (``side_question``), como o ``askSideQuestion`` do SDK.
pub const COMANDO_APARTE: &str = "btw";

/// Os comandos da sessão mais os que o app faz, em ordem. Um ``btw`` da sessão (um comando
/// do projeto, ou um Claude Code que passe a listá-lo) sai: o Enter sempre faz o do app, e o
/// menu mostra o que o Enter faz.
pub fn com_comandos_do_app(mut comandos: Vec<Comando>) -> Vec<Comando> {
    comandos.retain(|c| c.nome != COMANDO_APARTE);
    for c in comandos.iter_mut() {
        c.apelidos.retain(|a| a != COMANDO_APARTE);
    }
    comandos.push(Comando {
        nome: COMANDO_APARTE.into(),
        descricao: "Pergunta à parte: o Claude responde sem parar o que está fazendo, e a pergunta não entra na conversa".into(),
        dica: "<pergunta>".into(),
        apelidos: vec![],
    });
    comandos.sort_by(|a, b| a.nome.cmp(&b.nome));
    comandos
}

/// A pergunta de um ``/btw`` (sem os espaços das pontas, e vazia quando não há), ou ``None``
/// quando o texto é outra coisa.
pub fn pergunta_aparte(texto: &str) -> Option<&str> {
    let resto = texto.trim_start().strip_prefix('/')?.strip_prefix(COMANDO_APARTE)?;
    if !resto.is_empty() && !resto.starts_with(char::is_whitespace) {
        return None;
    }
    Some(resto.trim())
}

// --------------------------------------------------------------------------- modelos e esforço

pub const ESFORCOS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// O nível em que o seletor começa quando a sessão usa o esforço padrão do Claude Code.
pub const ESFORCO_PARTIDA: &str = "high";

pub fn nome_esforco(e: &str) -> Option<&'static str> {
    Some(match e {
        "low" => "baixo",
        "medium" => "médio",
        "high" => "alto",
        "xhigh" => "muito alto",
        "max" => "máximo",
        _ => return None,
    })
}

pub fn todos_esforcos() -> Vec<String> {
    ESFORCOS.iter().map(|e| e.to_string()).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModeloDisponivel {
    /// O que vai para o set_model: "opus", "sonnet", "claude-opus-4-8"…
    pub valor: String,
    pub nome: String,
    pub descricao: String,
    /// O id completo, como aparece no início do turno.
    pub resolvido: String,
    /// Vazio: o modelo não aceita nível de esforço.
    pub esforcos: Vec<String>,
}

/// Enquanto a sessão não abre, o seletor mostra só os apelidos que o Claude Code sempre aceita.
pub fn modelos_reserva() -> Vec<ModeloDisponivel> {
    let m = |valor: &str, nome: &str, descricao: &str| ModeloDisponivel {
        valor: valor.into(),
        nome: nome.into(),
        descricao: descricao.into(),
        resolvido: String::new(),
        esforcos: todos_esforcos(),
    };
    vec![
        m("default", "Padrão", "o modelo recomendado da sua conta"),
        m("opus", "Opus", ""),
        m("sonnet", "Sonnet", ""),
        m("haiku", "Haiku", ""),
    ]
}

/// Os modelos que a conta pode usar, na ordem do Claude Code, da resposta do ``initialize``.
pub fn ler_modelos(info: Option<&Value>) -> Vec<ModeloDisponivel> {
    info.and_then(|i| i.get("models"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.get("value").map(verdadeiro).unwrap_or(false))
        .map(|m| {
            let mut esforcos: Vec<String> = m
                .get("supportedEffortLevels")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|e| ESFORCOS.contains(e))
                .map(str::to_string)
                .collect();
            if m.get("supportsEffort").map(verdadeiro).unwrap_or(false) && esforcos.is_empty() {
                esforcos = todos_esforcos();
            }
            let valor = campo_texto(m, "value");
            let nome = m.get("displayName").filter(|v| verdadeiro(v)).map(texto_json).unwrap_or_else(|| valor.clone());
            ModeloDisponivel {
                valor,
                nome,
                descricao: curto(&campo_texto(m, "description"), 80),
                resolvido: campo_texto(m, "resolvedModel"),
                esforcos,
            }
        })
        .collect()
}

/// O modelo pelo apelido ("opus") ou pelo id completo ("claude-opus-5-5"); ``None`` é o padrão.
pub fn achar_modelo<'a>(modelos: &'a [ModeloDisponivel], valor: Option<&str>) -> Option<&'a ModeloDisponivel> {
    let valor = valor.unwrap_or("default");
    modelos
        .iter()
        .find(|m| m.valor == valor)
        .or_else(|| modelos.iter().find(|m| m.resolvido == valor && m.valor != "default"))
}

pub fn nome_modelo(modelos: &[ModeloDisponivel], valor: Option<&str>) -> String {
    match achar_modelo(modelos, valor) {
        Some(m) => m.nome.clone(),
        None => valor.unwrap_or("padrão").to_string(),
    }
}

fn indice_esforco(e: &str) -> Option<usize> {
    ESFORCOS.iter().position(|x| *x == e)
}

/// O nível mais próximo que o modelo aceita (o Claude Code rebaixa o que o modelo não tem).
pub fn ajustar_esforco(esforcos: &[String], esforco: Option<&str>) -> Option<String> {
    match esforco {
        None => return None,
        _ if esforcos.is_empty() => return None,
        Some(e) if esforcos.iter().any(|x| x == e) => return Some(e.to_string()),
        _ => {}
    }
    let e = esforco.unwrap();
    let alvo = indice_esforco(e).or_else(|| indice_esforco(ESFORCO_PARTIDA)).unwrap() as i64;
    esforcos
        .iter()
        .min_by_key(|x| {
            let i = indice_esforco(x).unwrap_or(0) as i64;
            ((i - alvo).abs(), i)
        })
        .cloned()
}

/// ← e →: o nível vizinho dentro do que o modelo aceita, sem dar a volta.
pub fn passo_esforco(esforcos: &[String], atual: Option<&str>, passo: i64) -> Option<String> {
    if esforcos.is_empty() {
        return atual.map(str::to_string);
    }
    let base = match atual {
        Some(a) if esforcos.iter().any(|x| x == a) => a.to_string(),
        _ => ajustar_esforco(esforcos, Some(atual.unwrap_or(ESFORCO_PARTIDA))).unwrap(),
    };
    let i = esforcos.iter().position(|x| *x == base).unwrap_or(0) as i64 + passo;
    Some(esforcos[i.clamp(0, esforcos.len() as i64 - 1) as usize].clone())
}

// --------------------------------------------------------------------------- testes

#[cfg(test)]
mod testes {
    use super::*;
    use chrono::NaiveDate;
    use serde_json::json;

    fn em(ano: i32, mes: u32, dia: u32, h: u32, m: u32) -> DateTime<Local> {
        Local.from_local_datetime(&NaiveDate::from_ymd_opt(ano, mes, dia).unwrap().and_hms_opt(h, m, 0).unwrap()).unwrap()
    }

    #[test]
    fn rotulos() {
        assert_eq!(rotulo_ferramenta("Read"), "LER");
        assert_eq!(rotulo_ferramenta("mcp__github__x"), "MCP");
        assert_eq!(rotulo_ferramenta("SomethingLong"), "SOMETHIN");
    }

    #[test]
    fn alvos() {
        let cwd = Some("/proj");
        assert_eq!(alvo_ferramenta("Read", &json!({"file_path": "/proj/src/a.py"}), cwd), "src/a.py");
        assert_eq!(alvo_ferramenta("Read", &json!({"file_path": "/outro/a.py"}), cwd), "/outro/a.py");
        assert_eq!(alvo_ferramenta("Grep", &json!({"pattern": "foo"}), cwd), "\"foo\" em .");
        assert_eq!(alvo_ferramenta("Bash", &json!({"command": "ls\npwd"}), cwd), "ls …");
        assert_eq!(alvo_ferramenta("TodoWrite", &json!({"todos": [1, 2]}), cwd), "2 tarefas");
        assert_eq!(alvo_ferramenta("mcp__gh__search", &json!({"q": "x"}), cwd), "gh · search x");
        let longo = "a".repeat(200);
        assert_eq!(alvo_ferramenta("Bash", &json!({"command": longo}), cwd).chars().count(), LIMITE_ALVO);
    }

    #[test]
    fn codigo_inteiro() {
        let antes = (0..8).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
        let d = diff_ferramenta("Edit", &json!({"old_string": antes, "new_string": "a\nb\nc\nd\ne"}));
        assert_eq!(d.len(), 13);
        assert_eq!(d[7], ("-".to_string(), "7".to_string()));
        assert_eq!(d[12], ("+".to_string(), "e".to_string()));
        let w = diff_ferramenta("Write", &json!({"content": (0..300).map(|i| i.to_string()).collect::<Vec<_>>().join("\n")}));
        assert_eq!(w.len(), 300);
        assert!(w.iter().all(|(s, _)| s == "+"));
        assert!(diff_ferramenta("Write", &json!({})).is_empty());
        let m = diff_ferramenta("MultiEdit", &json!({"edits": [{"old_string": "a", "new_string": "b"}, {"old_string": "c", "new_string": "d"}]}));
        let sinais: Vec<&str> = m.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(sinais, ["-", "+", "…", "-", "+"]);
        assert_eq!(diff_ferramenta("NotebookEdit", &json!({"new_source": "x = 1\ny = 2"})).len(), 2);
        assert!(diff_ferramenta("Bash", &json!({"command": "ls -la"})).is_empty());
        assert_eq!(diff_ferramenta("Bash", &json!({"command": "cat <<EOF\noi\nEOF\n"})).len(), 3);
        assert_eq!(diff_ferramenta("Bash", &json!({"command": "x".repeat(200)})).len(), 1);
        assert!(diff_ferramenta("Read", &json!({"file_path": "a"})).is_empty());
    }

    #[test]
    fn resumos() {
        assert_eq!(resumo_resultado("Read", &json!("a\nb\nc"), false), "3 linhas");
        assert_eq!(resumo_resultado("Grep", &json!(""), false), "nada encontrado");
        assert_eq!(resumo_resultado("Bash", &json!([{"type": "text", "text": "x\nfim"}]), false), "OK · fim");
        assert_eq!(resumo_resultado("Bash", &json!("deu ruim"), true), "erro: deu ruim");
    }

    #[test]
    fn traduz_texto_ao_vivo() {
        let mut t = Tradutor::new(None);
        let ini = t.traduzir(&json!({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "text"}}}));
        assert_eq!(ini, vec![Evento::TextoParcial { texto: String::new(), novo: true }]);
        let d = t.traduzir(&json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Oi"}}}));
        assert_eq!(d, vec![Evento::TextoParcial { texto: "Oi".into(), novo: false }]);
        let fim = t.traduzir(&json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Oi!"}], "usage": {"output_tokens": 5}}}));
        assert_eq!(fim, vec![Evento::TextoClaude { texto: "Oi!".into(), substitui: true }, Evento::TokensSaida(5)]);
        // Sub-agente: ignorado.
        assert!(t.traduzir(&json!({"type": "assistant", "parent_tool_use_id": "x", "message": {"content": []}})).is_empty());
    }

    #[test]
    fn traduz_ferramentas_e_resultado() {
        let mut t = Tradutor::new(Some("/p"));
        let ev = t.traduzir(&json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t1", "name": "TodoWrite", "input": {"todos": [{"status": "in_progress", "content": "x"}]}}
        ]}}));
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[1], Evento::Tarefas(vec![("in_progress".into(), "x".into())]));
        let r = t.traduzir(&json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}}));
        assert_eq!(r, vec![Evento::FerramentaResultado(FerramentaResultado { id: "t1".into(), ok: true, resumo: "OK".into(), imagens: vec![] })]);
    }

    #[test]
    fn traduz_saida_de_comando_local() {
        let mut t = Tradutor::new(None);
        let msg = json!({"type": "assistant", "message": {"model": "<synthetic>", "content": [
            {"type": "text", "text": "\nLinha 1\n  recuada\n\n"}
        ], "usage": {"output_tokens": 0}}});
        assert_eq!(t.traduzir(&msg), vec![Evento::SaidaComando("Linha 1\n  recuada".into())]);
        let vazia = json!({"type": "assistant", "message": {"model": "<synthetic>", "content": [{"type": "text", "text": " "}]}});
        assert!(t.traduzir(&vazia).is_empty());
    }

    #[test]
    fn uso_do_plano_e_medida_atual() {
        const R: i64 = 1796436000;
        let janela = |tipo: &str, u: Option<f64>, r: Option<i64>| JanelaPlano { tipo: tipo.into(), utilizacao: u, renova_em: r, aberta: true };
        let fechada = |tipo: &str| JanelaPlano { aberta: false, ..janela(tipo, None, None) };
        let resposta = json!({"rate_limits_available": true, "rate_limits": {"five_hour": null,
            "seven_day": {"utilization": 51, "resets_at": "2026-12-05T02:00:00.341251+00:00"}, "seven_day_opus": {"utilization": 9, "resets_at": null}}});
        use UsoPlanoLido::*;
        assert_eq!(ler_uso_plano(&resposta), Janelas(vec![fechada("five_hour"), janela("seven_day", Some(0.51), Some(R))]));
        // Janela que não veio fica de fora; a que veio aberta e sem número vem sem porcentagem.
        assert_eq!(ler_uso_plano(&json!({"rate_limits": {"seven_day": null}})), Janelas(vec![fechada("seven_day")]));
        assert_eq!(ler_uso_plano(&json!({"rate_limits": {"five_hour": {"utilization": null, "resets_at": "2026-12-05T02:00:00Z"}}})),
            Janelas(vec![janela("five_hour", None, Some(R))]));
        // Conta sem limites de plano não é o mesmo que a leitura no claude.ai ter falhado.
        assert_eq!(ler_uso_plano(&json!({"rate_limits_available": false, "rate_limits": null})), SemPlano);
        assert_eq!(ler_uso_plano(&json!({"rate_limits_available": true, "rate_limits": null})), Falhou);
        assert_eq!(ler_uso_plano(&json!({})), Falhou);

        let agora = R - 86400;
        let m = |u: f64, r: Option<i64>, em_ms: i64| Medida { utilizacao: u, renova_em: r, em_ms };
        // Vale a mais nova, seja do evento, seja do ``get_usage``, mesmo quando é menor.
        assert_eq!(medida_atual([m(0.9, Some(R), 10), m(0.85, Some(R), 20)], agora), Some(m(0.85, Some(R), 20)));
        assert_eq!(medida_atual([m(0.85, Some(R), 10), m(0.92, Some(R), 20)], agora), Some(m(0.92, Some(R), 20)));
        // A de uma janela que já renovou não vale mais.
        assert_eq!(medida_atual([m(0.4, Some(agora - 1), 30), m(0.1, Some(R), 20)], agora), Some(m(0.1, Some(R), 20)));
        assert_eq!(medida_atual([m(0.4, Some(agora - 1), 30)], agora), None);
        assert_eq!(medida_atual([m(0.4, None, 30)], agora), Some(m(0.4, None, 30)));
        assert_eq!(medida_atual([], agora), None);

        assert!(tem_capacidade(Some(&json!({"capabilities": ["x", CAPACIDADE_USO_DESTACADO]})), CAPACIDADE_USO_DESTACADO));
        assert!(!tem_capacidade(Some(&json!({"capabilities": ["x"]})), CAPACIDADE_USO_DESTACADO));
        assert!(!tem_capacidade(Some(&json!({})), CAPACIDADE_USO_DESTACADO));
        assert!(!tem_capacidade(None, CAPACIDADE_USO_DESTACADO));
    }

    #[test]
    fn traduz_sistema_limite_e_fim() {
        let mut t = Tradutor::new(None);
        let ini = t.traduzir(&json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m",
            "mcp_servers": [{"name": "gh", "status": "connected"}], "tools": [1, 2, 3], "apiKeySource": "none", "permissionMode": "auto"}));
        assert_eq!(ini, vec![Evento::Iniciado { session_id: "s".into(), modelo: "m".into(), mcp: vec![("gh".into(), "connected".into())], ferramentas: 3, origem_chave: Some("none".into()), modo: Some("auto".into()) }]);
        let lim = t.traduzir(&json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "rateLimitType": "five_hour", "utilization": 0.5, "resetsAt": 100, "isUsingOverage": true}}));
        let Evento::LimiteUso(l) = &lim[0] else { panic!() };
        assert!(l.usando_extra);
        assert_eq!(l.renova_em, Some(100));
        let fim = t.traduzir(&json!({"type": "result", "session_id": "s", "is_error": true, "total_cost_usd": 0.1, "usage": {"input_tokens": 3}}));
        let Evento::FimTurno { erro, .. } = &fim[0] else { panic!() };
        assert_eq!(erro.as_deref(), Some("erro no turno"));
        let upd = t.traduzir(&json!({"type": "system", "subtype": "task_updated", "task_id": "k", "patch": {"status": "killed"}}));
        assert!(matches!(&upd[0], Evento::TarefaFundo { ativa: false, status: Some(s), .. } if s == "killed"));
        assert!(t.traduzir(&json!({"type": "system", "subtype": "task_updated", "task_id": "k", "patch": {"status": "running"}})).is_empty());
        let sug = t.traduzir(&json!({"type": "prompt_suggestion", "suggestion": " roda os testes \n", "uuid": "u", "session_id": "s"}));
        assert_eq!(sug, vec![Evento::Sugestao("roda os testes".into())]);
        assert!(t.traduzir(&json!({"type": "prompt_suggestion", "suggestion": "  "})).is_empty());
    }

    #[test]
    fn traduz_historico() {
        let mut t = Tradutor::new(None);
        assert_eq!(t.traduzir_historico("user", &json!({"content": "  oi "})), vec![Evento::TextoVoce("oi".into())]);
        assert!(t.traduzir_historico("user", &json!({"content": "<command-name>x</command-name>"})).is_empty());
        let a = t.traduzir_historico("assistant", &json!({"content": [{"type": "text", "text": "olá"}, {"type": "tool_use", "id": "1", "name": "Read", "input": {"file_path": "a"}}]}));
        assert_eq!(a.len(), 2);
        let r = t.traduzir_historico("user", &json!({"content": [{"type": "tool_result", "tool_use_id": "1", "content": "a\nb"}]}));
        assert_eq!(r, vec![Evento::FerramentaResultado(FerramentaResultado { id: "1".into(), ok: true, resumo: "2 linhas".into(), imagens: vec![] })]);
    }

    /// Um PNG de ``largura``×``altura`` num bloco de imagem da API, em base64.
    fn bloco_png(largura: u32, altura: u32) -> Value {
        use base64::Engine;
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(largura, altura).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let dados = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": dados}})
    }

    /// O ``Read`` de um PNG volta com um bloco de imagem: ele vai no resultado, e o resumo diz o
    /// tamanho. A mensagem da pessoa com imagem coladas dá o texto e depois as imagens.
    #[test]
    fn imagens_do_resultado_e_da_mensagem() {
        let mut t = Tradutor::new(None);
        t.traduzir(&json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "r", "name": "Read", "input": {"file_path": "a.png"}}]}}));
        let r = t.traduzir(&json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "r", "content": [bloco_png(30, 20)]}]}}));
        let [Evento::FerramentaResultado(res)] = r.as_slice() else { panic!("{r:?}") };
        assert_eq!((res.resumo.as_str(), res.imagens.len(), res.imagens[0].largura), ("imagem 30×20", 1, 30));
        let dois = t.traduzir_historico("user", &json!({"content": [{"type": "tool_result", "tool_use_id": "r", "content": [bloco_png(1, 1), bloco_png(2, 2)]}]}));
        assert!(matches!(&dois[0], Evento::FerramentaResultado(r) if r.resumo == "2 imagens"));

        let h = t.traduzir_historico("user", &json!({"content": [bloco_png(4, 3), {"type": "text", "text": "[Imagem #1] olha"}]}));
        assert_eq!(h.len(), 2);
        assert_eq!(h[0], Evento::TextoVoce("[Imagem #1] olha".into()));
        assert!(matches!(&h[1], Evento::ImagensVoce(v) if v.len() == 1 && v[0].altura == 3));
        // Só a imagem: uma mensagem vazia antes, para ela não ir para a anterior.
        let so = t.traduzir_historico("user", &json!({"content": [bloco_png(4, 3)]}));
        assert_eq!(so[0], Evento::TextoVoce(String::new()));
        assert!(matches!(&so[1], Evento::ImagensVoce(_)));
        // Texto junto com a imagem no resultado: vale o resumo do texto.
        let misto = t.traduzir(&json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "r",
            "content": [{"type": "text", "text": "salvo em /tmp/x.png"}, bloco_png(2, 2)]}]}}));
        assert!(matches!(&misto[0], Evento::FerramentaResultado(r) if r.resumo == "1 linhas" && r.imagens.len() == 1), "{misto:?}");
    }

    #[test]
    fn quando() {
        let agora = em(2026, 12, 3, 15, 0); // quinta
        let ms = |d: DateTime<Local>| d.timestamp_millis();
        assert_eq!(fmt_quando(ms(em(2026, 12, 3, 15, 0)), agora), "agora");
        assert_eq!(fmt_quando(ms(em(2026, 12, 3, 14, 59)), agora), "há 1 min");
        assert_eq!(fmt_quando(ms(em(2026, 12, 3, 14, 30)), agora), "há 30 min");
        assert_eq!(fmt_quando(ms(em(2026, 12, 3, 9, 5)), agora), "09:05");
        assert_eq!(fmt_quando(ms(em(2026, 12, 2, 9, 5)), agora), "ontem 09:05");
        assert_eq!(fmt_quando(ms(em(2026, 11, 30, 9, 5)), agora), "seg 09:05");
        assert_eq!(fmt_quando(ms(em(2026, 11, 1, 9, 5)), agora), "01/11");
    }

    #[test]
    fn lista_junta_disco_registro_e_app() {
        let agora = em(2026, 12, 3, 15, 0);
        let ms = |d: DateTime<Local>| d.timestamp_millis();
        let infos = vec![
            InfoSessao { session_id: "a".into(), summary: "resumo".into(), first_prompt: Some("primeira".into()), last_modified: ms(em(2026, 12, 1, 10, 0)), cwd: Some("/outra/pasta".into()), git_branch: Some("main".into()), ..Default::default() },
            InfoSessao { session_id: "b".into(), summary: "pergunta".into(), first_prompt: Some("pergunta".into()), last_modified: ms(em(2026, 12, 3, 10, 0)), cwd: Some("/p".into()), ..Default::default() },
        ];
        let mut registro = HashMap::new();
        registro.insert("a".to_string(), SessaoRegistrada { session_id: "a".into(), status: "busy".into(), desde_ms: ms(em(2026, 12, 3, 14, 0)), ..Default::default() });
        let no_app = vec![SessaoNoApp { chave: "s1".into(), session_id: None, titulo: Some("nova".into()), estado: Some("processando".into()), atividade_ms: ms(em(2026, 12, 3, 14, 59)), processo: true, cwd: String::new() }];
        let lista = montar_lista(&infos, agora, 0, Some("/p"), &registro, &no_app, &HashMap::new(), &[]);
        // /p foi criado antes (a sessão b): o grupo dele vem antes do de /outra/pasta.
        assert_eq!(lista.iter().map(|e| e.chave.as_str()).collect::<Vec<_>>(), vec!["s1", "b", "a"]);
        assert_eq!(lista.iter().map(|e| e.grupo.as_str()).collect::<Vec<_>>(), vec!["p", "", "pasta"]);
        assert_eq!(lista[0].projeto, "/p");
        assert_eq!(lista[2].titulo, "resumo");
        assert_eq!(lista[2].estado.as_deref(), Some("processando"));
        assert!(lista[2].viva_fora);
        assert_eq!(lista[2].meta, "14:00 · outro terminal · main");
        assert!(lista[1].sem_nome);
        assert_eq!(lista[1].titulo, "pergunta");
    }

    #[test]
    fn lista_marca_interrompida_so_sem_processo_vivo() {
        let agora = em(2026, 12, 3, 15, 0);
        let info = |id: &str| InfoSessao { session_id: id.into(), summary: id.into(), cwd: Some("/p".into()), interrompida: true, ..Default::default() };
        let infos = vec![
            info("morta"),
            info("viva-fora"),
            info("lida"),
            info("retomada"),
            info("lida-viva"),
            InfoSessao { interrompida: false, ..info("terminada") },
            InfoSessao { interrompida: false, ..info("lida-parada-fora") },
        ];
        let mut registro = HashMap::new();
        for (id, status) in [("viva-fora", "busy"), ("lida-viva", "outro"), ("lida-parada-fora", "idle")] {
            registro.insert(id.to_string(), SessaoRegistrada { session_id: id.into(), status: status.into(), ..Default::default() });
        }
        let no_app = |id: &str, estado: Option<&str>| SessaoNoApp {
            chave: id.into(),
            session_id: Some(id.into()),
            titulo: None,
            estado: estado.map(str::to_string),
            atividade_ms: 0,
            processo: estado.is_some(),
            cwd: "/p".into(),
        };
        let no_app = vec![
            no_app("lida", None),
            no_app("retomada", Some("processando")),
            no_app("lida-viva", None),
            no_app("caiu", Some("terminou")),
            no_app("lida-parada-fora", None),
        ];
        let infos = [infos, vec![info("caiu")]].concat();
        let lista = montar_lista(&infos, agora, 0, None, &registro, &no_app, &HashMap::new(), &[]);
        let estado = |id: &str| lista.iter().find(|e| e.chave == id).unwrap().estado.clone();
        // O estado de um processo vivo, no app ou em outro terminal, vence o arquivo.
        assert_eq!(estado("morta").as_deref(), Some("interrompida"));
        assert_eq!(estado("viva-fora").as_deref(), Some("processando"));
        assert_eq!(estado("retomada").as_deref(), Some("processando"));
        // Só aberta no app, sem turno, ela continua interrompida; viva em outro processo, não.
        assert_eq!(estado("lida").as_deref(), Some("interrompida"));
        assert_eq!(estado("lida-viva"), None);
        assert_eq!(estado("terminada"), None);
        // Aberta só para ler aqui e com o processo parado em outro terminal: vale o registro.
        assert_eq!(estado("lida-parada-fora").as_deref(), Some("terminou"));
        // O processo do app caiu no meio do turno: o arquivo cortado vence o ``terminou``.
        assert_eq!(estado("caiu").as_deref(), Some("interrompida"));

        // Gravada há pouco, pode ser uma rodada sem interface viva, mesmo aberta para ler no app
        // (que a abre sem estado): a marca espera a sessão ficar parada.
        let recente = InfoSessao { last_modified: agora.timestamp_millis() - 60_000, ..info("lida") };
        let caiu = InfoSessao { last_modified: agora.timestamp_millis() - 60_000, ..info("caiu") };
        let lista = montar_lista(&[recente, caiu], agora, 0, None, &HashMap::new(), &no_app, &HashMap::new(), &[]);
        let estado = |id: &str| lista.iter().find(|e| e.chave == id).unwrap().estado.clone();
        assert_eq!(estado("lida"), None);
        assert_eq!(estado("caiu").as_deref(), Some("terminou"));
    }

    #[test]
    fn aberta_sem_processo_fica_com_a_data_do_transcript() {
        let agora = em(2026, 12, 3, 15, 0);
        let antiga = em(2026, 11, 30, 10, 0).timestamp_millis();
        let info = InfoSessao { session_id: "s".into(), summary: "s".into(), cwd: Some("/p".into()), last_modified: antiga, ..Default::default() };
        let app = |processo| SessaoNoApp {
            chave: "s".into(),
            session_id: Some("s".into()),
            titulo: None,
            estado: None,
            atividade_ms: agora.timestamp_millis(),
            processo,
            cwd: "/p".into(),
        };
        let atividade = |processo| montar_lista(std::slice::from_ref(&info), agora, 0, None, &HashMap::new(), &[app(processo)], &HashMap::new(), &[])[0].atividade_ms;
        // Abrir e ler não é atividade; o turno no processo daqui é.
        assert_eq!(atividade(false), antiga);
        assert_eq!(atividade(true), agora.timestamp_millis());
    }

    #[test]
    fn lista_so_marca_fora_do_app_a_sessao_parada() {
        let agora = em(2026, 12, 3, 15, 0);
        let ms = |h: u32, m: u32| em(2026, 12, 3, h, m).timestamp_millis();
        let info = |id: &str, gravada: i64| InfoSessao { session_id: id.into(), summary: id.into(), cwd: Some("/p".into()), last_modified: gravada, interrompida: true, ..Default::default() };
        // A máquina ligou às 14:00.
        let infos = vec![info("antes-do-boot", ms(13, 58)), info("agora-ha-pouco", ms(14, 50)), info("ha-uma-hora", ms(14, 0))];
        let lista = montar_lista(&infos, agora, ms(14, 0), None, &HashMap::new(), &[], &HashMap::new(), &[]);
        let estado = |id: &str| lista.iter().find(|e| e.chave == id).unwrap().estado.clone();
        // Gravada antes do boot, o processo morreu com a máquina; gravada há pouco, pode ser uma
        // rodada sem interface, fora do registro, no meio de uma ferramenta.
        assert_eq!(estado("antes-do-boot").as_deref(), Some("interrompida"));
        assert_eq!(estado("agora-ha-pouco"), None);
        assert_eq!(estado("ha-uma-hora").as_deref(), Some("interrompida"));
    }

    #[test]
    fn lista_agrupa_worktrees_no_projeto() {
        let agora = em(2026, 12, 3, 15, 0);
        let ms = |h: u32| em(2026, 12, 3, h, 0).timestamp_millis();
        let info = |id: &str, h: u32, cwd: &str| InfoSessao {
            session_id: id.into(),
            summary: id.into(),
            last_modified: ms(h),
            cwd: Some(cwd.into()),
            ..Default::default()
        };
        let infos = vec![
            info("srv-velha", 9, "/x/laudia-server"),
            info("app", 12, "/x/laudia-app"),
            info("srv-729", 14, "/x/laudia-server-729"),
            info("sem", 8, ""),
        ];
        let projetos: HashMap<String, String> = [("/x/laudia-server-729", "/x/laudia-server"), ("/x/laudia-server", "/x/laudia-server")]
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let lista = montar_lista(&infos, agora, 0, Some("/x/rtc"), &HashMap::new(), &[], &projetos, &[]);
        assert_eq!(lista.iter().map(|e| e.chave.as_str()).collect::<Vec<_>>(), vec!["srv-729", "srv-velha", "app", "sem"]);
        assert_eq!(lista.iter().map(|e| e.grupo.as_str()).collect::<Vec<_>>(), vec!["laudia-server", "", "laudia-app", "sem pasta"]);
        assert_eq!(lista[0].meta, "14:00 · laudia-server-729");
        assert_eq!(lista[1].meta, "09:00");
        assert_eq!(lista[3].cwd, None);
    }

    #[test]
    fn environment_da_nome_e_cor_ao_grupo_do_projeto() {
        use crate::environments::Rotulo;
        let agora = em(2026, 12, 3, 15, 0);
        let ms = |h: u32| em(2026, 12, 3, h, 0).timestamp_millis();
        let info = |id: &str, h: u32, cwd: &str| InfoSessao {
            session_id: id.into(),
            summary: id.into(),
            last_modified: ms(h),
            cwd: Some(cwd.into()),
            ..Default::default()
        };
        let infos = vec![info("rtc-wt", 14, "/x/rtc-12"), info("rtc", 9, "/x/rtc"), info("app", 12, "/x/laudia-app")];
        let projetos: HashMap<String, String> =
            [("/x/rtc-12", "/x/rtc"), ("/x/rtc", "/x/rtc")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let mut lista = montar_lista(&infos, agora, 0, None, &HashMap::new(), &[], &projetos, &[]);
        let antes: Vec<String> = lista.iter().map(|e| e.chave.clone()).collect();
        let rotulos = HashMap::from([("/x/rtc".to_string(), Rotulo { nome: "RTC".into(), cor: "orange".into(), ..Default::default() })]);
        aplicar_rotulos(&mut lista, &rotulos);
        // A ordem e os grupos não mudam: só o nome e a cor do grupo do rtc.
        assert_eq!(lista.iter().map(|e| e.chave.clone()).collect::<Vec<_>>(), antes);
        assert_eq!(antes, ["rtc-wt", "rtc", "app"]);
        assert_eq!(lista.iter().map(|e| e.grupo.as_str()).collect::<Vec<_>>(), vec!["RTC", "", "laudia-app"]);
        assert_eq!(lista.iter().map(|e| e.cor.as_str()).collect::<Vec<_>>(), vec!["orange", "orange", ""]);
        assert_eq!(lista[1].environment, "RTC");
        assert_eq!(lista[2].environment, "");
        assert!(casa_busca(&lista[1], "rtc"));
    }

    #[test]
    fn lista_poe_temporarias_no_fim_e_diferencia_nomes_repetidos() {
        let agora = em(2026, 12, 3, 15, 0);
        let ms = |h: u32| em(2026, 12, 3, h, 0).timestamp_millis();
        let info = |id: &str, h: u32, cwd: &str| InfoSessao {
            session_id: id.into(),
            summary: id.into(),
            last_modified: ms(h),
            cwd: Some(cwd.into()),
            ..Default::default()
        };
        let infos = vec![
            info("tmp-nova", 14, "/tmp/fila-teste"),
            info("sem", 13, ""),
            info("rtc", 9, "/x/rtc"),
            info("um", 11, "/a/scratchpad"),
            info("dois", 10, "/b/scratchpad"),
        ];
        let projetos: HashMap<String, String> =
            [("/tmp/fila-teste", TEMPORARIAS)].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let lista = montar_lista(&infos, agora, 0, None, &HashMap::new(), &[], &projetos, &[]);
        assert_eq!(lista.iter().map(|e| e.chave.as_str()).collect::<Vec<_>>(), vec!["rtc", "dois", "um", "sem", "tmp-nova"]);
        assert_eq!(
            lista.iter().map(|e| e.grupo.as_str()).collect::<Vec<_>>(),
            vec!["rtc", "b/scratchpad", "a/scratchpad", "sem pasta", "temporárias"]
        );
        // Dentro das temporárias, a linha de baixo diz qual pasta era.
        assert_eq!(lista[4].meta, "14:00 · fila-teste");
        // "sem pasta" e as temporárias não entram na ordem guardada.
        assert_eq!(projetos_novos(&lista, &[]), vec!["/x/rtc".to_string(), "/b/scratchpad".into(), "/a/scratchpad".into()]);
    }

    #[test]
    fn busca_por_palavras_sem_acento_no_titulo_meta_e_projeto() {
        let e = EntradaSessao {
            chave: "a".into(),
            titulo: "Organizar Sessões por projeto".into(),
            sem_nome: false,
            meta: "ontem 18:22 · develop".into(),
            atividade_ms: 0,
            estado: None,
            grupo: String::new(),
            projeto: "/x/laudia-server".into(),
            cwd: None,
            viva_fora: false,
            environment: "Servidor".into(),
            cor: "green".into(),
        };
        assert!(casa_busca(&e, ""));
        assert!(casa_busca(&e, "servidor organizar"));
        assert!(casa_busca(&e, "sessoes"));
        assert!(casa_busca(&e, "  SESSÕES  organizar "));
        assert!(casa_busca(&e, "develop laudia"));
        assert!(!casa_busca(&e, "sessoes main"));
    }

    #[test]
    fn grupo_cortado_mostra_as_em_execucao_e_completa_com_as_recentes() {
        // Da mais ativa para a menos ativa, como na lista.
        let grupo = |estados: &[Option<&str>]| -> Vec<EntradaSessao> {
            estados
                .iter()
                .enumerate()
                .map(|(i, s)| EntradaSessao {
                    chave: format!("s{i}"),
                    titulo: String::new(),
                    sem_nome: false,
                    meta: String::new(),
                    atividade_ms: 100 - i as i64,
                    estado: s.map(str::to_string),
                    grupo: String::new(),
                    projeto: "/x/p".into(),
                    cwd: None,
                    viva_fora: false,
                    environment: String::new(),
                    cor: String::new(),
                })
                .collect()
        };
        let (vivo, parado, cortado) = (Some("terminou"), None, Some("interrompida"));
        let nenhuma: &[String] = &[];
        // Sem nenhuma em execução, as 6 mais recentes.
        let g = grupo(&[parado; 9]);
        assert_eq!(visiveis_no_grupo(&g, nenhuma, 6), [true, true, true, true, true, true, false, false, false]);
        // Duas em execução no meio: elas ficam, e as mais recentes das outras completam as 6.
        let g = grupo(&[parado, cortado, parado, parado, Some("processando"), parado, parado, Some("esperando"), parado]);
        assert_eq!(visiveis_no_grupo(&g, nenhuma, 6), [true, true, true, true, true, false, false, true, false]);
        // Mais de 6 em execução: todas ficam, e nenhuma parada entra.
        let g = grupo(&[parado, vivo, vivo, vivo, vivo, vivo, vivo, vivo, parado]);
        assert_eq!(visiveis_no_grupo(&g, nenhuma, 6), [false, true, true, true, true, true, true, true, false]);
        // As sessões abertas no app ficam, mesmo antigas e paradas.
        let g = grupo(&[parado; 9]);
        let abertas = ["s7".to_string(), "s8".to_string()];
        assert_eq!(visiveis_no_grupo(&g, &abertas, 6), [true, true, true, true, false, false, false, true, true]);
        // A viva em outro terminal fica, mesmo com um status que a lista não conhece.
        let mut g = grupo(&[parado; 9]);
        g[8].viva_fora = true;
        assert_eq!(visiveis_no_grupo(&g, nenhuma, 6), [true, true, true, true, true, false, false, false, true]);
        // Grupo pequeno: todas.
        assert_eq!(visiveis_no_grupo(&grupo(&[parado; 3]), nenhuma, 6), [true; 3]);
    }

    #[test]
    fn busca_pelo_codigo_da_sessao() {
        let mut e = EntradaSessao {
            chave: "95cef2ff-9540-4c55-9faf-512841dbcffe".into(),
            titulo: "Implementa os temas".into(),
            sem_nome: false,
            meta: "ontem 15:51 · temas".into(),
            atividade_ms: 0,
            estado: None,
            grupo: String::new(),
            projeto: "/x/rtc".into(),
            cwd: None,
            viva_fora: false,
            environment: String::new(),
            cor: String::new(),
        };
        assert!(casa_busca(&e, "95cef2ff"));
        assert!(casa_busca(&e, "95CEF2FF-9540-4C55-9FAF-512841DBCFFE"));
        assert!(casa_busca(&e, "512841dbcffe temas"));
        // Copiado de uma frase ou de um markdown, com a pontuação grudada.
        assert!(casa_busca(&e, "`95cef2ff-9540-4c55-9faf-512841dbcffe`."));
        assert!(casa_busca(&e, "(95cef2ff),"));
        assert!(casa_busca(&e, "id:95cef2ff"));
        assert!(casa_busca(&e, "agent-95cef2ff"));
        assert!(casa_busca(&e, "sessao-95cef2ff"));
        // As letras de a a f de um rótulo grudado ficam no trecho, que casa pelo pedaço em comum
        // com o id, com hífen ou sem.
        assert!(casa_busca(&e, "claude-95cef2ff"));
        assert!(casa_busca(&e, "base-95cef2ff"));
        assert!(casa_busca(&e, "cafe-95cef2ff"));
        assert!(casa_busca(&e, "fade95cef2ff"));
        assert!(casa_busca(&e, "é95cef2ff"));
        assert!(casa_busca(&e, "95cef2ff-feature"));
        assert!(casa_busca(&e, "95cef2ff-9540-4c55-9faf-512841dbcffe-de"));
        assert!(casa_busca(&e, r#""sessionId":"95cef2ff-9540-4c55-9faf-512841dbcffe","#));
        // Uma linha de JSON sem espaços tem vários ids numa palavra só, e o da sessão não é o último.
        let json = r#"{"parentUuid":"aaaaaaaa-1111-2222-3333-444444444444","sessionId":"95cef2ff-9540-4c55-9faf-512841dbcffe","uuid":"bbbbbbbb-1111-2222-3333-444444444444"}"#;
        assert!(casa_busca(&e, json));
        assert_eq!(codigos_na_busca(json).len(), 3);
        // Um pedaço do meio do id, atravessando os hífens.
        assert!(casa_busca(&e, "ef2ff-9540"));
        assert!(casa_busca(&e, "faf-512841"));
        // Sem 8 caracteres seguidos em comum com o id, não casa.
        assert!(!casa_busca(&e, "95cef2f0-0000"));
        // Um pedaço curto do id não casa: "9540" ou "de" achariam sessões ao acaso.
        assert!(!casa_busca(&e, "9540"));
        assert!(!casa_busca(&e, "cffe"));
        // O id inteiro de outra sessão não casa, mesmo com um pedaço em comum (``e-4c55-9faf``).
        assert!(!casa_busca(&e, "00000000-111e-4c55-9faf-000000000000"));
        // A chave interna de uma sessão nova não é código.
        e.chave = "s3".into();
        assert!(!casa_busca(&e, "s3"));

        assert_eq!(codigos_na_busca("95CEF2FF temas"), vec!["95cef2ff".to_string()]);
        assert_eq!(codigos_na_busca(" 95cef2ff-9540-4c55-9faf-512841dbcffe "), vec!["95cef2ff-9540-4c55-9faf-512841dbcffe".to_string()]);
        // O primeiro bloco pode ser só de algarismos ou só de letras.
        assert_eq!(codigos_na_busca("12345678 abcdefab"), vec!["12345678".to_string(), "abcdefab".into()]);
        assert_eq!(codigos_na_busca("\"(95CEF2FF).\""), vec!["95cef2ff".to_string()]);
        assert_eq!(codigos_na_busca("id:95cef2ff"), vec!["95cef2ff".to_string()]);
        // O rótulo grudado fica no trecho; quem acha o pedaço em comum é o ``codigo_casa``.
        assert_eq!(codigos_na_busca("claude-95cef2ff 95cef2ff-feature"), vec!["95cef2ff-fea".to_string(), "de-95cef2ff".into()]);
        // O acento grudado vira letra nos dois lados: o trecho é o mesmo do ``casa_busca``.
        assert_eq!(codigos_na_busca("é95cef2ff"), vec!["e95cef2ff".to_string()]);
        // Curta demais, com letra fora do hexadecimal ou só hífens: não é código.
        assert!(codigos_na_busca("cafe 95cef2f temas --------").is_empty());
        // Os hífens não contam nos 8: ``e-4c55-9`` tem só 6 algarismos.
        assert!(codigos_na_busca("e-4c55-9").is_empty());
    }

    #[test]
    fn lista_poe_projetos_na_ordem_de_criacao_e_sessoes_pela_atividade() {
        let agora = em(2026, 12, 3, 15, 0);
        let ms = |h: u32| em(2026, 12, 3, h, 0).timestamp_millis();
        let info = |id: &str, criada: u32, mexida: u32, cwd: &str| InfoSessao {
            session_id: id.into(),
            summary: id.into(),
            created_at: Some(ms(criada)),
            last_modified: ms(mexida),
            cwd: Some(cwd.into()),
            ..Default::default()
        };
        let infos = vec![
            info("lr-nova", 13, 14, "/x/lr"),
            info("rtc-velha", 8, 9, "/x/rtc"),
            info("rtc-nova", 10, 12, "/x/rtc"),
            info("lr-velha", 7, 11, "/x/lr"),
            info("srv", 6, 10, "/x/laudia-server"),
        ];
        let chaves = |l: &[EntradaSessao]| l.iter().map(|e| e.chave.clone()).collect::<Vec<_>>();
        // Sem ordem guardada, pela sessão mais antiga de cada projeto; dentro, pela atividade.
        let lista = montar_lista(&infos, agora, 0, None, &HashMap::new(), &[], &HashMap::new(), &[]);
        assert_eq!(chaves(&lista), vec!["srv", "lr-nova", "lr-velha", "rtc-nova", "rtc-velha"]);
        // A ordem guardada vale, mesmo que a sessão mais antiga saia da lista; quem não está nela vem depois.
        let ordem = vec!["/x/rtc".to_string(), "/x/sumiu".into(), "/x/lr".into()];
        let lista = montar_lista(&infos, agora, 0, None, &HashMap::new(), &[], &HashMap::new(), &ordem);
        assert_eq!(chaves(&lista), vec!["rtc-nova", "rtc-velha", "lr-nova", "lr-velha", "srv"]);
        assert_eq!(projetos_novos(&lista, &ordem), vec!["/x/laudia-server".to_string()]);
        // Uma sessão nova num projeto de baixo não o leva para cima.
        let no_app = vec![SessaoNoApp { chave: "s1".into(), session_id: None, titulo: None, estado: None, atividade_ms: ms(15), processo: true, cwd: "/x/lr".into() }];
        let lista = montar_lista(&infos, agora, 0, None, &HashMap::new(), &no_app, &HashMap::new(), &ordem);
        assert_eq!(chaves(&lista), vec!["rtc-nova", "rtc-velha", "s1", "lr-nova", "lr-velha", "srv"]);
    }

    #[test]
    fn mover_projeto_anda_em_relacao_ao_vizinho() {
        let ordem: Vec<String> = ["/a", "/sumiu", "/b", "/c"].map(String::from).to_vec();
        let nomes = |v: Vec<String>| v.join(" ");
        assert_eq!(nomes(mover_projeto(&ordem, "/c", "/b", true)), "/a /sumiu /c /b");
        assert_eq!(nomes(mover_projeto(&ordem, "/a", "/b", false)), "/sumiu /b /a /c");
        assert_eq!(nomes(mover_projeto(&ordem, "/b", "/a", true)), "/b /a /sumiu /c");
        assert_eq!(nomes(mover_projeto(&ordem, "/a", "/c", false)), "/sumiu /b /c /a");
        // Sem os dois na ordem, ou com os dois iguais, nada muda.
        for (p, a) in [("/a", "/a"), ("/x", "/a"), ("/a", "/x")] {
            assert_eq!(mover_projeto(&ordem, p, a, true), ordem);
        }
    }

    #[test]
    fn uso_e_ritmo() {
        let mut u = Uso::default();
        u.aplicar_fim(Some(0.5), &json!({"input_tokens": 10, "cache_read_input_tokens": 30}));
        u.aplicar_fim(Some(0.2), &json!({}));
        assert_eq!(u.custo, 0.5);
        assert_eq!(u.turnos, 2);
        assert_eq!(u.cache_pct(), Some(75));
        u.registrar_tokens(5, 60.0);
        u.registrar_tokens(7, 125.0);
        assert_eq!(u.ritmo[BALDES_RITMO - 1], 7);
        assert_eq!(u.ritmo[BALDES_RITMO - 2], 5);
        u.registrar_tokens(1, 60.0 * 1000.0);
        assert_eq!(u.ritmo.iter().sum::<u64>(), 1);
        u.aplicar_contexto(&json!({"totalTokens": 500, "rawMaxTokens": 1000, "percentage": 50.0}));
        assert_eq!((u.contexto_max, u.contexto_pct), (1000, 50.0));
    }

    #[test]
    fn numeros() {
        assert_eq!(fmt_mil(999), "999");
        assert_eq!(fmt_mil(1500), "1,5 mil");
        assert_eq!(fmt_mil(25_400), "25 mil");
        assert_eq!(fmt_mil(2_500_000), "2,5 mi");
        assert_eq!(fmt_duracao(59.0), "59s");
        assert_eq!(fmt_duracao(3700.0), "1h01");
        assert_eq!(tipo_tarefa(Some("local_bash")), "comando");
        assert_eq!(tipo_tarefa(None), "tarefa");
    }

    #[test]
    fn comandos() {
        let info = json!({"commands": [
            {"name": "compact", "description": "compacta", "argumentHint": "<instr>"},
            {"name": "clear", "aliases": ["reset"]},
            {"name": "recompact"}
        ]});
        let cs = ler_comandos(Some(&info));
        assert_eq!(cs[0].nome, "clear");
        let nomes = |t: &str| filtrar_comandos(&cs, t).into_iter().map(|c| c.nome).collect::<Vec<_>>();
        assert_eq!(nomes("/comp"), vec!["compact", "recompact"]);
        assert_eq!(nomes("/res"), vec!["clear"]);
        assert!(nomes("/compact x").is_empty());
        assert!(nomes("oi").is_empty());
        // O ``/btw`` do app entra na lista uma vez só, na ordem.
        let todos = com_comandos_do_app(cs);
        assert_eq!(todos.iter().map(|c| c.nome.as_str()).collect::<Vec<_>>(), ["btw", "clear", "compact", "recompact"]);
        assert_eq!(com_comandos_do_app(todos.clone()), todos);
        let do_projeto = Comando { nome: "btw".into(), descricao: "outro".into(), dica: String::new(), apelidos: vec![] };
        assert_eq!(com_comandos_do_app(vec![do_projeto]), com_comandos_do_app(vec![]));
        let com_apelido = Comando { nome: "aparte".into(), descricao: String::new(), dica: String::new(), apelidos: vec!["btw".into(), "ap".into()] };
        assert_eq!(com_comandos_do_app(vec![com_apelido])[0].apelidos, ["ap"]);
    }

    #[test]
    fn pergunta_do_btw() {
        assert_eq!(pergunta_aparte("/btw quanto é 2+2? "), Some("quanto é 2+2?"));
        assert_eq!(pergunta_aparte("/btw\nem duas\nlinhas"), Some("em duas\nlinhas"));
        assert_eq!(pergunta_aparte("/btw"), Some(""));
        assert_eq!(pergunta_aparte("/btw   "), Some(""));
        assert_eq!(pergunta_aparte("/btwx oi"), None);
        assert_eq!(pergunta_aparte("btw oi"), None);
        assert_eq!(pergunta_aparte("/compact"), None);
    }

    #[test]
    fn modelos_e_esforco() {
        let info = json!({"models": [
            {"value": "default", "displayName": "Padrão", "supportsEffort": true},
            {"value": "haiku", "resolvedModel": "claude-haiku-5-5"},
            {"value": "opus", "supportedEffortLevels": ["low", "high", "max", "bogus"]}
        ]});
        let ms = ler_modelos(Some(&info));
        assert_eq!(ms[0].esforcos.len(), 5);
        assert!(ms[1].esforcos.is_empty());
        assert_eq!(ms[2].esforcos, vec!["low", "high", "max"]);
        assert_eq!(achar_modelo(&ms, Some("claude-haiku-5-5")).unwrap().valor, "haiku");
        assert_eq!(achar_modelo(&ms, None).unwrap().valor, "default");
        assert_eq!(nome_modelo(&ms, Some("xyz")), "xyz");
        let e = &ms[2].esforcos;
        assert_eq!(ajustar_esforco(e, Some("medium")).as_deref(), Some("low"));
        assert_eq!(ajustar_esforco(e, Some("xhigh")).as_deref(), Some("high"));
        assert_eq!(ajustar_esforco(&[], Some("low")), None);
        assert_eq!(passo_esforco(e, None, 1).as_deref(), Some("max"));
        assert_eq!(passo_esforco(e, Some("max"), 1).as_deref(), Some("max"));
        assert_eq!(passo_esforco(e, Some("low"), -1).as_deref(), Some("low"));
    }
}
