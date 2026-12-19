//! Sessões em disco (``~/.claude/projects/<pasta>/<id>.jsonl``), lidas como o SDK do Claude Code lê.
//!
//! Porte da leitura de sessões do Agent SDK: o resumo de cada sessão sai do começo e do fim do
//! arquivo, sem ler o transcript inteiro; a conversa sai da cadeia de ``parentUuid``.
//!
//! A lista ([`ListaSessoesEmCache`]) lê cada arquivo uma vez e guarda junto com o tamanho e a data
//! dele; nas chamadas seguintes só um ``stat`` por arquivo, e só os que mudaram são lidos de novo.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

use crate::modelo::{InfoSessao, verdadeiro};
use crate::processo::rodar_com_prazo;

pub const LITE_READ_BUF_SIZE: u64 = 65_536;
/// Até onde a leitura leve lê a primeira mensagem quando a cabeça a cortou (cada imagem colada põe
/// uns 85 KB de base64 antes do texto, na mesma linha).
const LIMITE_PRIMEIRA: u64 = 32 << 20;
/// Limite de um nome de pasta: os sistemas de arquivos aceitam 255 bytes; sobra espaço para o hash.
pub const MAX_SANITIZED_LENGTH: usize = 200;

static UUID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$").unwrap());

/// Mensagens automáticas ou do sistema que não contam como a primeira mensagem da pessoa.
static PULAR_PRIMEIRA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:<local-command-stdout>|<session-start-hook>|<tick>|<goal>|",
        r"<task-notification>|<bash-input>|<bash-stdout>|",
        r"\[Request interrupted by user[^\]]*\]|",
        r"\s*<ide_opened_file>[\s\S]*</ide_opened_file>\s*$|",
        r"\s*<ide_selection>[\s\S]*</ide_selection>\s*$)",
    ))
    .unwrap()
});

/// Os avisos do sistema que vêm antes do texto da pessoa, no mesmo bloco (uma sessão aberta por
/// outra chega como ``<system-reminder>…</system-reminder> Background…``).
static AVISOS_NA_FRENTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\s*<system-reminder>[\s\S]*?</system-reminder>)+\s*").unwrap());

static NOME_COMANDO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<command-name>(.*?)</command-name>").unwrap());
static ARGS_COMANDO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<command-args>(.*?)</command-args>").unwrap());

/// O resultado de uma ferramenta que seguiu em segundo plano, com o id da tarefa. Cada grupo é um
/// jeito: (1) o comando que pediu segundo plano, (2) o que estourou o prazo, (3) o que foi movido
/// depois de rodar um tempo, (4) o agente e (5) o workflow. Só a mensagem do próprio CLI, no
/// começo do resultado ou numa linha dele: o mesmo texto no meio de um arquivo lido não conta.
static FOI_PARA_O_FUNDO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\ACommand running in background with ID: (\w+)|",
        r"(?m)^Command did not complete within its \d+s timeout and was moved to the background \(ID: (\w+)\)|",
        r"(?m)^Command was moved to the background \(ID: (\w+)\) after running for|",
        r"\AAsync agent launched successfully\.[\s\S]*?agentId: (\w+)|",
        r"\AWorkflow launched in background\. Task ID: (\w+)",
    ))
    .unwrap()
});

/// Os ids no cabeçalho de um aviso de fim de tarefa (``<task-notification>``): o da chamada que
/// abriu a tarefa e o da tarefa.
static ID_DO_AVISO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(tool-use-id|task-id)>([^<]+)</(?:tool-use-id|task-id)>").unwrap());

/// O que os avisos de fim de tarefa de um texto encerram: (ids das chamadas, ids das tarefas).
///
/// O aviso vale pelo id da chamada que abriu a tarefa. O id da tarefa só vale no aviso sem chamada,
/// como o que o CLI grava ao retomar uma sessão para as tarefas que a anterior deixou rodando
/// (``didn't finish before the previous session ended``), e só com ``<status>``: o evento de um
/// ``Monitor`` não encerra nada. Fora dele, o id da tarefa não serve, porque o agente retomado volta
/// com o mesmo. Os ids saem só do cabeçalho de cada aviso, antes do ``<summary>`` e do
/// ``<result>``: o relatório de um agente pode citar o aviso de outra tarefa.
fn fins_do_aviso(texto: &str) -> (Vec<String>, Vec<String>) {
    let (mut chamadas, mut tarefas) = (vec![], vec![]);
    for aviso in texto.split("<task-notification>").skip(1) {
        let fim = ["<summary>", "<result>", "</task-notification>"].iter().filter_map(|m| aviso.find(m)).min().unwrap_or(aviso.len());
        let cabecalho = &aviso[..fim];
        let (mut deste, mut sem_chamada) = (vec![], vec![]);
        for c in ID_DO_AVISO.captures_iter(cabecalho) {
            match &c[1] {
                "tool-use-id" => deste.push(c[2].to_string()),
                // ``__orphan_summary__:shell`` é uma marca interna do CLI, e não uma tarefa.
                _ if !c[2].starts_with("__orphan") => sem_chamada.push(c[2].to_string()),
                _ => {}
            }
        }
        if !deste.is_empty() {
            chamadas.extend(deste);
        } else if cabecalho.contains("<status>") {
            tarefas.extend(sem_chamada);
        }
    }
    (chamadas, tarefas)
}

/// O texto de um aviso de fim de tarefa de verdade, que chega numa mensagem da pessoa ou, com o
/// Claude ocupado, só na fila (``queue-operation``, ``attachment``). A citação de um aviso na saída
/// de uma ferramenta ou no texto do Claude não conta.
fn aviso_de_fim(e: &Value) -> Option<String> {
    let texto = match tipo_de(e) {
        "queue-operation" => e.get("content").and_then(Value::as_str).map(str::to_string),
        "attachment" => e.get("attachment").and_then(|a| a.get("prompt")).and_then(Value::as_str).map(str::to_string),
        "user" => e.get("message").and_then(|m| m.get("content")).map(texto_do_conteudo),
        _ => None,
    }?;
    texto.trim_start().starts_with("<task-notification>").then_some(texto)
}

/// O resultado do ``TaskStop``/``KillShell``, que vem como JSON (``{"message":"Successfully
/// stopped task: <id> (<comando>)",…}``): a tarefa parou sem gravar o aviso de fim.
static TAREFA_PARADA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\A(?:\{"message":")?Successfully (?:stopped task|killed shell): (\w+)"#).unwrap());

/// Até quantos bytes antes do fim do resultado o aviso de que o comando foi para o fundo começa:
/// ele tem umas 700 letras e vem depois da saída.
const FIM_DO_RESULTADO: usize = 1500;

pub fn validar_uuid(talvez: &str) -> Option<&str> {
    UUID.is_match(talvez).then_some(talvez)
}

// --------------------------------------------------------------------------- pastas

/// Hash de 32 bits em base 36, igual ao que o CLI usa no nome das pastas.
pub fn simple_hash(s: &str) -> String {
    let mut h: i32 = 0;
    for c in s.chars() {
        h = (h << 5).wrapping_sub(h).wrapping_add(c as i32);
    }
    let mut n = (h as i64).unsigned_abs();
    if n == 0 {
        return "0".into();
    }
    const DIGITOS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut saida = Vec::new();
    while n > 0 {
        saida.push(DIGITOS[(n % 36) as usize]);
        n /= 36;
    }
    saida.reverse();
    String::from_utf8(saida).unwrap()
}

/// Troca tudo o que não é letra ou número ASCII por hífen; nomes longos ganham um hash no fim.
pub fn sanitizar_caminho(nome: &str) -> String {
    let limpo: String = nome.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    if limpo.chars().count() <= MAX_SANITIZED_LENGTH {
        return limpo;
    }
    let corte: String = limpo.chars().take(MAX_SANITIZED_LENGTH).collect();
    format!("{corte}-{}", simple_hash(nome))
}

/// As sessões na pasta ``claude`` da conta (``contas::Locais::claude``).
pub fn pasta_projetos(claude: &Path) -> PathBuf {
    claude.join("projects")
}

fn canonico(d: &str) -> String {
    fs::canonicalize(d).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| d.to_string())
}

/// As pastas de projeto de um caminho, a exata primeiro. Nos caminhos longos, o nome termina
/// num hash que muda com o runtime do Claude Code (Bun × Node), e por isso entram também as
/// pastas com o mesmo começo: pode haver mais de uma, e cada uma com parte das sessões. A
/// lista é preguiçosa, e a pasta de projetos só é lida quando a exata não basta.
fn pastas_projeto<'a>(projetos: &'a Path, caminho: &str) -> impl Iterator<Item = PathBuf> + use<'a> {
    let limpo = sanitizar_caminho(caminho);
    let exata = projetos.join(&limpo);
    let prefixo = (limpo.chars().count() > MAX_SANITIZED_LENGTH)
        .then(|| format!("{}-", limpo.chars().take(MAX_SANITIZED_LENGTH).collect::<String>()));
    let fora = exata.clone();
    let parecidas = prefixo.into_iter().flat_map(move |prefixo| {
        let fora = fora.clone();
        fs::read_dir(projetos)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(move |p| *p != fora && p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefixo)))
    });
    std::iter::once(exata).filter(|p| p.is_dir()).chain(parecidas)
}

/// Os transcripts ``nome`` de ``caminho``, nas pastas de ``pastas_projeto``. O nome é o id da
/// sessão, um UUID: o arquivo com ele é o da sessão, em qualquer das pastas.
fn transcripts_do_caminho<'a>(projetos: &'a Path, caminho: &str, nome: &str) -> impl Iterator<Item = PathBuf> + use<'a> {
    let nome = nome.to_string();
    pastas_projeto(projetos, caminho).map(move |pasta| pasta.join(&nome)).filter(|arquivo| arquivo.is_file())
}

/// O transcript da sessão está numa pasta de projeto de ``cwd`` (ou da forma canônica dele, sem
/// links simbólicos), onde o Claude Code o grava e o ``claude --resume`` aberto em ``cwd`` o
/// procura. Só olha se o arquivo está lá, sem ler a conversa e sem rodar o git: serve para
/// decidir, rápido, se uma sessão guardada pode voltar. A leitura da conversa
/// (``transcripts_candidatos``) procura nesses mesmos caminhos e ainda nos worktrees: a sessão
/// que volta é uma que a tela consegue mostrar.
pub fn transcript_existe(pasta_projetos: &Path, session_id: &str, cwd: &str) -> bool {
    let Some(uuid) = validar_uuid(session_id) else { return false };
    let nome = format!("{uuid}.jsonl");
    [cwd.to_string(), canonico(cwd)].iter().any(|c| transcripts_do_caminho(pasta_projetos, c, &nome).next().is_some())
}

/// Os caminhos dos worktrees do repositório git que contém ``cwd``.
fn caminhos_worktree(cwd: &str) -> Vec<String> {
    let Some(saida) = rodar_com_prazo("git", &["-C", cwd, "worktree", "list", "--porcelain"], Duration::from_secs(5)) else {
        return Vec::new();
    };
    if !saida.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&saida.stdout)
        .split('\n')
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(str::to_string)
        .collect()
}

/// Os transcripts ``nome`` de uma sessão de ``directory``, com o caminho do projeto de cada um,
/// na ordem em que o ``claude --resume`` procura: a pasta exata do caminho resolvido, as pastas
/// com o mesmo começo (caminhos longos) e, por último, os worktrees. Quem lê fica com o primeiro
/// que consegue ler, como o ``--resume``: com a sessão em duas pastas, a conversa na tela é a que
/// ele continua, e a leitura não troca de arquivo no meio. Entra também o caminho como veio, que
/// pode passar por um link simbólico, antes dos worktrees. A lista é preguiçosa: achado o
/// arquivo na pasta exata, a pasta de projetos não é lida e o git não roda.
fn transcripts_candidatos<'a>(projetos: &'a Path, directory: &str, nome: &str) -> impl Iterator<Item = (PathBuf, String)> + use<'a> {
    let canon = canonico(directory);
    let link = (directory != canon).then(|| directory.to_string());
    let nome = nome.to_string();
    // O projeto do achado pelo link é o do caminho resolvido, que é o que a lista de projetos conhece.
    let (c1, c2, c3, n2, n3) = (canon.clone(), canon.clone(), canon.clone(), nome.clone(), nome.clone());
    let proprios = transcripts_do_caminho(projetos, &canon, &nome).map(move |a| (a, c1.clone()));
    let pelo_link = link.into_iter().flat_map(move |l| {
        let c2 = c2.clone();
        transcripts_do_caminho(projetos, &l, &n2).map(move |a| (a, c2.clone()))
    });
    let dos_worktrees = std::iter::once(()).flat_map(move |()| {
        let n3 = n3.clone();
        let c3 = c3.clone();
        caminhos_worktree(&c3).into_iter().filter(move |wt| *wt != c3).flat_map(move |wt| {
            transcripts_do_caminho(projetos, &wt, &n3).map(move |a| (a, wt.clone()))
        })
    });
    proprios.chain(pelo_link).chain(dos_worktrees)
}

// --------------------------------------------------------------------------- campos sem parse completo

fn desescapar(cru: &str) -> String {
    if !cru.contains('\\') {
        return cru.to_string();
    }
    match serde_json::from_str::<Value>(&format!("\"{cru}\"")) {
        Ok(Value::String(s)) => s,
        _ => cru.to_string(),
    }
}

/// Procura o fim do texto a partir de ``inicio`` (pulando escapes). Devolve a posição da aspa final.
fn fim_do_texto(bytes: &[u8], inicio: usize) -> Option<usize> {
    let mut i = inicio;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// O primeiro ``"chave":"valor"`` (ou ``"chave": "valor"``) do texto, sem fazer o parse do JSON.
pub fn campo_json(texto: &str, chave: &str) -> Option<String> {
    for padrao in [format!("\"{chave}\":\""), format!("\"{chave}\": \"")] {
        let Some(idx) = texto.find(&padrao) else { continue };
        let inicio = idx + padrao.len();
        if let Some(fim) = fim_do_texto(texto.as_bytes(), inicio) {
            return Some(desescapar(&texto[inicio..fim]));
        }
    }
    None
}

/// Como [`campo_json`], mas a última ocorrência.
pub fn ultimo_campo_json(texto: &str, chave: &str) -> Option<String> {
    let bytes = texto.as_bytes();
    let mut ultimo = None;
    for padrao in [format!("\"{chave}\":\""), format!("\"{chave}\": \"")] {
        let mut desde = 0;
        while desde <= texto.len() {
            let Some(rel) = texto[desde..].find(&padrao) else { break };
            let inicio = desde + rel + padrao.len();
            match fim_do_texto(bytes, inicio) {
                Some(fim) => {
                    ultimo = Some(desescapar(&texto[inicio..fim]));
                    desde = fim + 1;
                }
                None => break,
            }
        }
    }
    ultimo
}

fn nao_vazio(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.is_empty())
}

/// O texto cortado em 200 caracteres, com reticências quando passa disso.
fn ate_200(texto: &str) -> String {
    if texto.chars().count() > 200 {
        let corte: String = texto.chars().take(200).collect();
        return format!("{}\u{2026}", corte.trim_end());
    }
    texto.to_string()
}

/// As linhas de um tipo de entrada (``{"type":"summary"…``), do fim para o começo. Procurar a chave
/// solta casaria com a saída de ferramentas (um card do Jira tem ``summary``, um ``git tag`` tem
/// ``tag``).
fn linhas_do_tipo<'a>(texto: &'a str, tipo: &'a str) -> impl Iterator<Item = &'a str> {
    let (junto, espacado) = (format!("{{\"type\":\"{tipo}\""), format!("{{\"type\": \"{tipo}\""));
    texto.split('\n').rev().filter(move |l| l.starts_with(&junto) || l.starts_with(&espacado))
}

/// A primeira mensagem digitada no começo do arquivo e, à parte, o primeiro comando, que só vale
/// de reserva. As duas cortadas em 200 caracteres.
fn primeira_mensagem(cabeca: &str) -> (String, String) {
    let mut comando_reserva = String::new();
    for linha in cabeca.split('\n') {
        if !linha.contains("\"type\":\"user\"") && !linha.contains("\"type\": \"user\"") {
            continue;
        }
        if linha.contains("\"tool_result\"")
            || linha.contains("\"isMeta\":true")
            || linha.contains("\"isMeta\": true")
            || linha.contains("\"isCompactSummary\":true")
            || linha.contains("\"isCompactSummary\": true")
        {
            continue;
        }
        let Ok(entrada) = serde_json::from_str::<Value>(linha) else { continue };
        if entrada.get("type").and_then(Value::as_str) != Some("user") {
            continue;
        }
        let Some(mensagem) = entrada.get("message").filter(|m| m.is_object()) else { continue };
        let textos: Vec<&str> = match mensagem.get("content") {
            Some(Value::String(s)) => vec![s.as_str()],
            Some(Value::Array(blocos)) => blocos
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect(),
            _ => vec![],
        };
        for cru in textos {
            let resultado = cru.replace('\n', " ");
            let resultado = AVISOS_NA_FRENTE.replace(&resultado, "");
            let resultado = resultado.trim();
            if resultado.is_empty() {
                continue;
            }
            if let Some(m) = NOME_COMANDO.captures(resultado) {
                // O comando só vale de reserva: ``/model sonnet`` não diz do que é a sessão. Vai com
                // os argumentos, porque só ``/card`` não separaria uma sessão de card da outra.
                if comando_reserva.is_empty() {
                    let args = ARGS_COMANDO.captures(resultado).map(|a| a[1].trim().to_string()).unwrap_or_default();
                    comando_reserva = ate_200(&if args.is_empty() { m[1].to_string() } else { format!("{} {args}", &m[1]) });
                }
                continue;
            }
            if PULAR_PRIMEIRA.is_match(resultado) {
                continue;
            }
            return (ate_200(resultado), String::new());
        }
    }
    (String::new(), comando_reserva)
}

// --------------------------------------------------------------------------- leitura leve

/// O começo e o fim de um arquivo de sessão, com a data e o tamanho dele.
#[derive(Clone, Debug)]
pub struct SessaoLeve {
    pub mtime_ms: i64,
    pub tamanho: u64,
    pub cabeca: String,
    pub cauda: String,
    /// A primeira mensagem digitada quando a cabeça cortou a linha dela no meio: uma imagem
    /// colada vem antes do texto, na mesma linha, e ocupa uns 85 KB.
    pub primeira_alem: Option<String>,
    /// A linha cortada já foi lida até o fim (achando a mensagem ou não), e não precisa ser lida
    /// de novo.
    pub busca_feita: bool,
    /// O primeiro ``cwd`` do arquivo quando a cabeça não tem nenhum: as primeiras linhas
    /// (``session-owner``, ``queue-operation``) não o trazem, e a da primeira mensagem o grava
    /// depois do base64 das imagens coladas.
    pub cwd_alem: Option<String>,
}

/// Abre o arquivo, lê o começo e o fim. ``None`` em qualquer erro ou se o arquivo estiver vazio.
/// Só lê além disso para achar o ``cwd`` que a cabeça não tem: quem precisa da ``primeira_alem``
/// usa [`ler_leve_com`].
pub fn ler_leve(caminho: &Path) -> Option<SessaoLeve> {
    ler_leve_com(caminho, None, None, false)
}

/// Como [`ler_leve`]. Com ``buscar``, lê até o fim a primeira mensagem que a cabeça cortou, a não
/// ser que ``anterior`` já traga o resultado de uma leitura passada (a linha não muda). Do mesmo
/// jeito, ``cwd_anterior`` poupa a procura do ``cwd`` além da cabeça.
pub fn ler_leve_com(caminho: &Path, anterior: Option<Option<String>>, cwd_anterior: Option<String>, buscar: bool) -> Option<SessaoLeve> {
    let mut f = File::open(caminho).ok()?;
    let meta = f.metadata().ok()?;
    let tamanho = meta.len();
    let mtime_ms = meta.mtime() * 1000 + meta.mtime_nsec() / 1_000_000;
    let mut cabeca = Vec::new();
    (&mut f).take(LITE_READ_BUF_SIZE).read_to_end(&mut cabeca).ok()?;
    if cabeca.is_empty() {
        return None;
    }
    // Nos bytes crus: o ``from_utf8_lossy`` troca cada byte inválido por três, e a posição
    // no texto convertido não seria a do arquivo.
    let fim_da_cabeca = cabeca.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let cortado = String::from_utf8_lossy(&cabeca[fim_da_cabeca..]).into_owned();
    let cabeca = String::from_utf8_lossy(&cabeca).into_owned();
    let deslocamento = tamanho.saturating_sub(LITE_READ_BUF_SIZE);
    let cauda = if deslocamento == 0 {
        cabeca.clone()
    } else {
        f.seek(SeekFrom::Start(deslocamento)).ok()?;
        let mut cauda = Vec::new();
        (&mut f).take(LITE_READ_BUF_SIZE).read_to_end(&mut cauda).ok()?;
        String::from_utf8_lossy(&cauda).into_owned()
    };
    let (primeira_alem, busca_feita) = match anterior {
        Some(p) => (p, true),
        None if buscar && precisa_da_linha_cortada(&cabeca, &cauda, &cortado, tamanho) => {
            match ler_linha_cortada(&mut f, fim_da_cabeca as u64) {
                Some(p) => (p, true),
                None => (None, false),
            }
        }
        None => (None, false),
    };
    // O ``cwd`` da cauda não serve de reserva: ele muda com um ``cd`` da sessão, e com a sessão
    // retomada na pasta errada, que é o que esta procura evita.
    let cwd_alem = if tamanho <= LITE_READ_BUF_SIZE || nao_vazio(campo_json(&cabeca, "cwd")).is_some() {
        None
    } else {
        cwd_anterior.or_else(|| primeiro_cwd(&mut f, fim_da_cabeca as u64))
    };
    Some(SessaoLeve { mtime_ms, tamanho, cabeca, cauda, primeira_alem, busca_feita, cwd_alem })
}

/// O primeiro ``cwd`` das linhas que começam em ``inicio``, lidas uma a uma até ``LIMITE_PRIMEIRA``.
/// Ele costuma estar na primeira delas, a da mensagem com a imagem.
fn primeiro_cwd(f: &mut File, inicio: u64) -> Option<String> {
    f.seek(SeekFrom::Start(inicio)).ok()?;
    let mut leitor = BufReader::new(f.take(LIMITE_PRIMEIRA));
    let mut linha = Vec::new();
    loop {
        linha.clear();
        if leitor.read_until(b'\n', &mut linha).ok()? == 0 {
            return None;
        }
        if let Some(cwd) = nao_vazio(campo_json(&String::from_utf8_lossy(&linha), "cwd")) {
            return Some(cwd);
        }
    }
}

/// Se o nome sai da linha que a cabeça cortou (``cortado`` é o pedaço dela na cabeça): a cabeça não
/// tem mensagem nem comando (a linha cortada é a primeira da pessoa; um print colado depois de um
/// ``/card`` não tira o nome dele), a sessão não tem nome dado e a linha cortada é de mensagem da
/// pessoa, e não resultado de ferramenta ou texto do sistema.
fn precisa_da_linha_cortada(cabeca: &str, cauda: &str, cortado: &str, tamanho: u64) -> bool {
    if tamanho <= LITE_READ_BUF_SIZE || eh_lateral(cabeca) || primeira_mensagem(cabeca) != (String::new(), String::new()) {
        return false;
    }
    let automatica = ["\"tool_result\"", "\"isMeta\":true", "\"isMeta\": true", "\"isCompactSummary\":true", "\"isCompactSummary\": true"];
    if automatica.iter().any(|m| cortado.contains(m)) {
        return false;
    }
    let com_nome = |chave: &str| nao_vazio(ultimo_campo_json(cauda, chave)).or_else(|| nao_vazio(ultimo_campo_json(cabeca, chave))).is_some();
    if com_nome("customTitle") || com_nome("aiTitle") {
        return false;
    }
    cortado.contains("\"type\":\"user\"") || cortado.contains("\"type\": \"user\"")
}

/// A mensagem digitada (ou, sem ela, o comando) da linha que começa em ``inicio``, lida até o fim
/// (até ``LIMITE_PRIMEIRA``). ``None`` quando a linha ainda está sendo escrita; ``Some(None)``
/// quando ela não tem nenhum dos dois ou passa do limite.
fn ler_linha_cortada(f: &mut File, inicio: u64) -> Option<Option<String>> {
    f.seek(SeekFrom::Start(inicio)).ok()?;
    let mut linha = Vec::new();
    BufReader::new(f.take(LIMITE_PRIMEIRA)).read_until(b'\n', &mut linha).ok()?;
    if !linha.ends_with(b"\n") {
        return (linha.len() as u64 >= LIMITE_PRIMEIRA).then_some(None);
    }
    let (digitada, comando) = primeira_mensagem(&String::from_utf8_lossy(&linha));
    Some(nao_vazio(Some(digitada)).or_else(|| nao_vazio(Some(comando))))
}

/// Arquivo de sub-agente, que a lista não mostra.
fn eh_lateral(cabeca: &str) -> bool {
    let primeira_linha = cabeca.split('\n').next().unwrap_or("");
    primeira_linha.contains("\"isSidechain\":true") || primeira_linha.contains("\"isSidechain\": true")
}

fn ms_iso(ts: &str) -> Option<i64> {
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(ts) {
        return Some(d.timestamp_millis());
    }
    let ingenua = chrono::NaiveDateTime::parse_from_str(ts, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    use chrono::TimeZone;
    chrono::Local.from_local_datetime(&ingenua).single().map(|d| d.timestamp_millis())
}

/// Os campos da sessão a partir da leitura leve. ``None`` para sessões de sub-agente
/// ou só de metadados, sem nada que sirva de resumo.
pub fn interpretar(session_id: &str, leve: &SessaoLeve, caminho_projeto: Option<&str>) -> Option<InfoSessao> {
    interpretar_com_fim(session_id, leve, caminho_projeto).map(|(info, _)| info)
}

/// O [`interpretar`], e se a cauda mostrou alguma mensagem da conversa (o segundo valor de
/// [`analisar_fim`]), para quem relê o arquivo não analisar a cauda de novo.
fn interpretar_com_fim(session_id: &str, leve: &SessaoLeve, caminho_projeto: Option<&str>) -> Option<(InfoSessao, bool)> {
    let (cabeca, cauda) = (leve.cabeca.as_str(), leve.cauda.as_str());
    if eh_lateral(cabeca) {
        return None;
    }
    // O título dado pela pessoa vence o gerado pelo Claude.
    let custom_title = nao_vazio(ultimo_campo_json(cauda, "customTitle"))
        .or_else(|| nao_vazio(ultimo_campo_json(cabeca, "customTitle")))
        .or_else(|| nao_vazio(ultimo_campo_json(cauda, "aiTitle")))
        .or_else(|| nao_vazio(ultimo_campo_json(cabeca, "aiTitle")));
    // Sem nome, a sessão fica com a primeira mensagem, que não muda, mesmo quando ela só coube
    // lendo além da cabeça (uma imagem colada antes do texto). Depois vêm as reservas: o comando
    // que abriu a sessão, o primeiro ``last-prompt`` da cabeça, o último da cauda (que muda a cada
    // mensagem) e o ``summary`` dos transcripts antigos (que pode ser de outra conversa, a do
    // ``leafUuid`` dele). Todas entram como ``first_prompt``, para a lista não as tratar como
    // nome dado.
    let pedido = |l: &str| ultimo_campo_json(l, "lastPrompt").map(|t| ate_200(t.replace('\n', " ").trim())).filter(|t| !t.is_empty());
    let resumo = |l: &str| nao_vazio(ultimo_campo_json(l, "summary"));
    let (digitada, comando) = primeira_mensagem(cabeca);
    let first_prompt = nao_vazio(Some(digitada))
        .or_else(|| leve.primeira_alem.clone())
        .or_else(|| nao_vazio(Some(comando)))
        .or_else(|| linhas_do_tipo(cabeca, "last-prompt").filter_map(pedido).last())
        .or_else(|| linhas_do_tipo(cauda, "last-prompt").find_map(pedido))
        .or_else(|| linhas_do_tipo(cauda, "summary").chain(linhas_do_tipo(cabeca, "summary")).find_map(resumo));
    let summary = custom_title.clone().or_else(|| first_prompt.clone())?;
    let git_branch = nao_vazio(ultimo_campo_json(cauda, "gitBranch")).or_else(|| nao_vazio(campo_json(cabeca, "gitBranch")));
    let cwd = nao_vazio(campo_json(cabeca, "cwd"))
        .or_else(|| leve.cwd_alem.clone())
        .or_else(|| caminho_projeto.filter(|c| !c.is_empty()).map(str::to_string));
    let tag = linhas_do_tipo(cauda, "tag")
        .next()
        .and_then(|l| nao_vazio(ultimo_campo_json(l, "tag")));
    let created_at = campo_json(cabeca, "timestamp").and_then(|ts| ms_iso(&ts));
    let (interrompida, viu) = analisar_fim(cauda);
    let info = InfoSessao {
        session_id: session_id.to_string(),
        summary,
        last_modified: leve.mtime_ms,
        file_size: leve.tamanho,
        custom_title,
        first_prompt,
        git_branch,
        cwd,
        tag,
        created_at,
        interrompida,
    };
    Some((info, viu))
}

/// O texto de um conteúdo de mensagem ou de resultado de ferramenta: uma string ou uma lista de
/// blocos, dos quais só os de texto contam.
fn texto_do_conteudo(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(blocos) => blocos.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Diz se o fim do arquivo de uma sessão mostra trabalho em andamento, o que, numa sessão sem
/// processo vivo, quer dizer que ele morreu no meio (a máquina desligou, o processo foi morto).
///
/// O turno está aberto quando a última mensagem da conversa é uma chamada de ferramenta, um
/// resultado de ferramenta, uma mensagem da pessoa ainda sem resposta ou o prompt de um comando
/// ``/`` de skill. O ``esc`` grava ``[Request interrupted by user]`` e fecha o turno; os comandos
/// locais (``/model``, o ``!`` do shell), as mensagens meta e o resumo da compactação não mexem
/// nele. Também conta como em andamento uma tarefa em segundo plano (um gate, um agente) que
/// começou no último turno e não avisou que acabou nem foi parada, mesmo com o turno fechado. As
/// de turnos anteriores (um servidor que ficou de pé) não contam.
///
/// Só olha o texto que recebe: o que começou antes dele fica de fora.
pub fn turno_cortado(cauda: &str) -> bool {
    analisar_fim(cauda).0
}

/// O que [`turno_cortado`] responde, e se o texto mostrou alguma mensagem da conversa. Sem
/// nenhuma (um ``prompt_snapshot`` enorme logo depois do pedido ocupa a cauda toda), a resposta
/// não vale, e quem lê o arquivo relê um pedaço maior.
fn analisar_fim(cauda: &str) -> (bool, bool) {
    let mut aberto = false;
    // Viu alguma mensagem da conversa, ou o pedaço cortado de uma.
    let mut viu = false;
    // As tarefas em segundo plano sem aviso de fim: (id da tarefa, id da chamada que a abriu).
    let mut no_fundo: Vec<(String, String)> = vec![];
    // As chamadas cujas tarefas já tiveram aviso de fim.
    let mut avisados: HashSet<String> = HashSet::new();
    // As ferramentas chamadas na cauda, pelo id da chamada: o nome e se pediram segundo plano.
    let mut ferramentas: HashMap<String, (String, bool)> = HashMap::new();
    // A última mensagem foi um comando ``/``: o prompt meta que vem logo depois é o da skill.
    let mut comando = false;
    let linhas: Vec<&str> = cauda.split('\n').collect();
    for (i, linha) in linhas.iter().enumerate() {
        if linha.contains("<task-notification>")
            && let Some(aviso) = serde_json::from_str::<Value>(linha).ok().as_ref().and_then(aviso_de_fim) {
                let (chamadas, tarefas) = fins_do_aviso(&aviso);
                avisados.extend(chamadas);
                // O id da tarefa só tira a que já está pendente: guardado, ele tiraria o agente
                // retomado depois, que volta com o mesmo id.
                no_fundo.retain(|(tarefa, chamada)| !avisados.contains(chamada) && !tarefas.contains(tarefa));
            }
        // A primeira linha pode vir cortada no começo (a cauda começa no meio dela), e a última,
        // sem a quebra de linha, foi gravada pela metade.
        let (primeira, ultima) = (i == 0, i + 1 == linhas.len());
        let conversa = linha.contains("\"type\":\"user\"") || linha.contains("\"type\":\"assistant\"");
        if !conversa && !primeira && !ultima {
            continue;
        }
        let Ok(e) = serde_json::from_str::<Value>(linha) else {
            if linha.trim().is_empty() {
                continue;
            }
            if ultima {
                // O processo morreu enquanto gravava. Só o pedaço de uma mensagem da conversa diz
                // algo do turno: a da pessoa traz o tipo antes da mensagem, a do Claude traz a
                // mensagem logo no começo. Os metadados (``cost-state``, ``system``, ``attachment``)
                // não dizem nada.
                let conversa = linha.contains("\"type\":\"user\"") || linha.contains("\"type\":\"assistant\"") || linha.contains("\"message\":{");
                let metadados = !conversa;
                if !metadados {
                    aberto = true;
                    viu = true;
                }
            } else if primeira {
                // A última mensagem passa do tamanho da cauda: o tipo dela ficou no pedaço cortado,
                // e só as marcas do fim da linha dizem o que ela é. Um resultado de ferramenta
                // grande abre o turno; a saída grande do ``!`` ou de um comando local, não.
                // O ``sourceToolAssistantUUID`` vem no fim da linha do resultado, depois das duas
                // cópias da saída: é a marca que sobra quando ela é muito grande.
                let marcas = ["\"tool_use_id\"", "\"toolUseResult\"", "\"sourceToolAssistantUUID\"", "\"stop_reason\":\"tool_use\""];
                if marcas.iter().any(|m| linha.contains(m)) {
                    aberto = true;
                    viu = true;
                } else if linha.contains("\"stop_reason\":\"end_turn\"") {
                    aberto = false;
                    viu = true;
                }
            }
            comando = false;
            continue;
        };
        let tipo = tipo_de(&e);
        if (tipo != "user" && tipo != "assistant") || marcado(&e, "isSidechain") {
            continue;
        }
        let conteudo = e.get("message").and_then(|m| m.get("content")).unwrap_or(&Value::Null);
        if tipo == "assistant" {
            if let Value::Array(blocos) = conteudo {
                for b in blocos.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")) {
                    if let (Some(id), Some(nome)) = (b.get("id").and_then(Value::as_str), b.get("name").and_then(Value::as_str)) {
                        let fundo = b.get("input").and_then(|i| i.get("run_in_background")).is_some_and(verdadeiro);
                        ferramentas.insert(id.to_string(), (nome.to_string(), fundo));
                    }
                }
            }
            // Os blocos da mesma resposta trazem todos o motivo de parada dela. Ficam abertos o
            // ``tool_use``, que espera o resultado, o ``pause_turn``, e o nulo da resposta cortada no
            // meio do stream; qualquer outro motivo fecha. As mensagens que o próprio CLI escreve
            // (``<synthetic>``, um erro da API) também fecham.
            let parada = e.get("message").and_then(|m| m.get("stop_reason")).and_then(Value::as_str);
            let sintetica = e.get("message").and_then(|m| m.get("model")).and_then(Value::as_str) == Some("<synthetic>");
            aberto = !sintetica && matches!(parada, None | Some("tool_use" | "pause_turn"));
            viu = true;
            comando = false;
            continue;
        }
        viu = true;
        let texto = texto_do_conteudo(conteudo);
        // O que só vai para o arquivo, e o modelo nunca vê nem responde.
        if marcado(&e, "queueTranscriptOnly") || marcado(&e, "isVisibleInTranscriptOnly") {
            comando = false;
            continue;
        }
        if marcado(&e, "isMeta") {
            // O prompt de uma skill vem logo depois do comando, e o relatório de um agente chega
            // como meta de outra sessão (``peer``): os dois abrem um turno. O aviso que o CLI
            // grava antes de cada comando local também é meta e não abre.
            let de_agente = e.get("turnOrigin").and_then(Value::as_str) == Some("peer")
                || e.get("origin").and_then(|o| o.get("kind")).and_then(Value::as_str) == Some("peer");
            let skill = comando && !texto.trim_start().starts_with("<local-command-caveat>");
            if de_agente || skill {
                aberto = true;
            }
            // A skill é um pedido novo; o relatório do agente não, e as tarefas do turno seguem.
            if skill {
                no_fundo.clear();
            }
            comando = false;
            continue;
        }
        comando = false;
        if marcado(&e, "isCompactSummary") {
            continue;
        }
        let resultados: Vec<&Value> = match conteudo {
            Value::Array(blocos) => blocos.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")).collect(),
            _ => vec![],
        };
        if !resultados.is_empty() {
            for r in resultados {
                let chamada = r.get("tool_use_id").and_then(Value::as_str).unwrap_or("");
                let saida = texto_do_conteudo(r.get("content").unwrap_or(&Value::Null));
                if let Some(c) = TAREFA_PARADA.captures(&saida) {
                    no_fundo.retain(|(tarefa, _)| tarefa != &c[1]);
                }
                // O comando que o CLI mata quando o turno acaba não segue depois dele.
                let morre_no_fim = saida.contains("terminated when you give your final response");
                // O aviso do CLI vem no fim do resultado, depois da saída do comando: o mesmo texto
                // numa saída antiga (um ``cat`` de log) fica longe do fim.
                let no_fim = |c: &regex::Captures| c.get(2).is_none() && c.get(3).is_none() || c.get(0).unwrap().start() + FIM_DO_RESULTADO >= saida.len();
                let aviso = FOI_PARA_O_FUNDO.captures_iter(&saida).last().filter(no_fim);
                // Cada aviso só vale vindo da ferramenta que o dá: o ``Bash`` que pediu segundo plano,
                // o ``Bash`` que estourou o prazo, o ``Agent``. A mesma frase na saída de um ``grep``
                // não conta. A chamada fora da cauda passa.
                let chamou = ferramentas.get(chamada).map(|(n, f)| (n.as_str(), *f));
                let da_ferramenta = |c: &regex::Captures| match chamou {
                    None => true,
                    Some((nome, fundo)) if c.get(1).is_some() => nome == "Bash" && fundo,
                    Some((nome, _)) if c.get(2).is_some() || c.get(3).is_some() => nome == "Bash",
                    Some((nome, _)) if c.get(4).is_some() => nome == "Agent" || nome == "Task",
                    Some((nome, _)) => nome == "Workflow",
                };
                if let Some(c) = aviso.filter(|c| da_ferramenta(c) && !morre_no_fim && !chamada.is_empty()) {
                    let tarefa = c.iter().skip(1).flatten().next().map(|m| m.as_str().to_string()).unwrap_or_default();
                    // O aviso de fim pode chegar ao arquivo antes do resultado que abriu a tarefa.
                    if !avisados.contains(chamada) {
                        no_fundo.push((tarefa, chamada.to_string()));
                    }
                }
            }
            aberto = true;
            continue;
        }
        let t = texto.trim_start();
        if t.starts_with("[Request interrupted by user") {
            aberto = false;
        } else if t.starts_with("<command-") {
            comando = true;
        } else if t.starts_with("<local-command") || t.starts_with("<bash-") {
            // A saída de um comando local: a resposta vem do próprio CLI, sem turno do Claude.
        } else if t.starts_with("<task-notification>") {
            // O aviso de fim de tarefa abre um turno, mas não é um pedido novo.
            aberto = true;
        } else if !t.is_empty() || matches!(conteudo, Value::Array(b) if !b.is_empty()) {
            // Um pedido novo, com texto ou só com imagem: as tarefas que sobraram dos turnos
            // anteriores deixam de contar.
            aberto = true;
            no_fundo.clear();
        }
    }
    (aberto || !no_fundo.is_empty(), viu)
}

/// Quanto a releitura pega do fim do arquivo quando a cauda não mostrou nenhuma mensagem.
const RELEITURA: u64 = 1 << 20;

/// O fim do arquivo, até ``bytes``.
fn ler_fim(caminho: &Path, bytes: u64) -> Option<String> {
    let mut f = File::open(caminho).ok()?;
    let tamanho = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(tamanho.saturating_sub(bytes))).ok()?;
    let mut fim = Vec::new();
    f.read_to_end(&mut fim).ok()?;
    Some(String::from_utf8_lossy(&fim).into_owned())
}

/// O [`interpretar`] de um arquivo, que relê um pedaço maior do fim quando a cauda da leitura leve
/// não mostra nenhuma mensagem da conversa para dizer se a sessão foi interrompida.
fn interpretar_arquivo(caminho: &Path, session_id: &str, leve: &SessaoLeve, caminho_projeto: Option<&str>) -> Option<InfoSessao> {
    let (mut info, viu) = interpretar_com_fim(session_id, leve, caminho_projeto)?;
    if leve.tamanho > LITE_READ_BUF_SIZE
        && !viu
        && let Some(maior) = ler_fim(caminho, RELEITURA) {
            info.interrompida = turno_cortado(&maior);
        }
    Some(info)
}

// --------------------------------------------------------------------------- lista em cache

type Assinatura = (i128, u64); // (mtime em ns, tamanho)

/// Devolve o mesmo que o ``list_sessions`` do SDK, sem reler o que não mudou.
pub struct ListaSessoesEmCache {
    pasta: PathBuf,
    cache: HashMap<PathBuf, (Assinatura, Option<InfoSessao>)>,
    /// A ``primeira_alem`` de cada arquivo que precisou lê-la, com o tamanho dele na hora: a linha
    /// não muda, e só é relida se o arquivo encolher (foi trocado por outro).
    primeiras: HashMap<PathBuf, (u64, Option<String>)>,
    /// O ``cwd_alem`` de cada arquivo que precisou dele, guardado do mesmo jeito: o primeiro
    /// ``cwd`` não muda.
    cwds: HashMap<PathBuf, (u64, String)>,
    /// Quantos arquivos já foram abertos de verdade (para os testes).
    pub leituras: usize,
}

impl ListaSessoesEmCache {
    pub fn new(pasta_projetos: PathBuf) -> Self {
        Self { pasta: pasta_projetos, cache: HashMap::new(), primeiras: HashMap::new(), cwds: HashMap::new(), leituras: 0 }
    }

    pub fn listar(&mut self, limite: usize) -> Vec<InfoSessao> {
        let Ok(entradas) = fs::read_dir(&self.pasta) else {
            self.cache.clear();
            self.primeiras.clear();
            self.cwds.clear();
            return Vec::new();
        };
        let pastas: Vec<PathBuf> = entradas.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        let mut vistos: HashMap<PathBuf, (Assinatura, Option<InfoSessao>)> = HashMap::new();
        let mut por_id: HashMap<String, InfoSessao> = HashMap::new();
        let mut ordem: Vec<String> = Vec::new();
        for pasta in pastas {
            let Ok(arquivos) = fs::read_dir(&pasta) else { continue };
            for arquivo in arquivos.flatten() {
                let nome = arquivo.file_name().to_string_lossy().into_owned();
                let Some(talvez) = nome.strip_suffix(".jsonl") else { continue };
                let Some(session_id) = validar_uuid(talvez) else { continue };
                let caminho = arquivo.path();
                let Ok(st) = fs::metadata(&caminho) else { continue };
                let assinatura = (st.mtime() as i128 * 1_000_000_000 + st.mtime_nsec() as i128, st.len());
                let info = match self.cache.get(&caminho) {
                    Some((a, info)) if *a == assinatura => info.clone(),
                    _ => {
                        self.leituras += 1;
                        let anterior = self.primeiras.get(&caminho).filter(|(t, _)| st.len() >= *t).map(|(_, p)| p.clone());
                        let cwd_anterior = self.cwds.get(&caminho).filter(|(t, _)| st.len() >= *t).map(|(_, c)| c.clone());
                        let leve = ler_leve_com(&caminho, anterior, cwd_anterior, true);
                        match leve.as_ref().filter(|l| l.busca_feita) {
                            Some(l) => self.primeiras.insert(caminho.clone(), (l.tamanho, l.primeira_alem.clone())),
                            None => self.primeiras.remove(&caminho),
                        };
                        match leve.as_ref().and_then(|l| l.cwd_alem.clone().map(|c| (l.tamanho, c))) {
                            Some(c) => self.cwds.insert(caminho.clone(), c),
                            None => self.cwds.remove(&caminho),
                        };
                        leve.and_then(|leve| interpretar_arquivo(&caminho, session_id, &leve, None))
                    }
                };
                vistos.insert(caminho, (assinatura, info.clone()));
                let Some(info) = info else { continue };
                // Mesma sessão em duas pastas: fica a mais recente, como no SDK.
                match por_id.get(&info.session_id) {
                    None => {
                        ordem.push(info.session_id.clone());
                        por_id.insert(info.session_id.clone(), info);
                    }
                    Some(atual) if info.last_modified > atual.last_modified => {
                        por_id.insert(info.session_id.clone(), info);
                    }
                    _ => {}
                }
            }
        }
        // O que sumiu do disco sai do cache.
        self.primeiras.retain(|c, _| vistos.contains_key(c));
        self.cwds.retain(|c, _| vistos.contains_key(c));
        self.cache = vistos;
        let mut sessoes: Vec<InfoSessao> = ordem.into_iter().filter_map(|id| por_id.remove(&id)).collect();
        sessoes.sort_by_key(|s| std::cmp::Reverse(s.last_modified));
        if limite > 0 {
            sessoes.truncate(limite);
        }
        sessoes
    }

    /// As sessões já lidas pelo último [`listar`](Self::listar) cujo id casa com algum dos
    /// ``codigos`` (trechos da pesquisa, em minúsculas; veja [`codigo_casa`]), da mais recente
    /// para a mais antiga. Vale para todas as sessões do disco, e não só as do limite da lista, e
    /// não relê arquivo nenhum.
    pub fn com_codigo(&self, codigos: &[String]) -> Vec<InfoSessao> {
        if codigos.is_empty() {
            return Vec::new();
        }
        self.lidas_que(|id| codigos.iter().any(|c| codigo_casa(c, id)))
    }

    /// As sessões já lidas pelo último [`listar`](Self::listar) com um dos ``ids``, inteiro (sem
    /// ligar para maiúsculas): as abertas no app, que ficam na lista mesmo fora das recentes.
    pub fn com_ids(&self, ids: &[String]) -> Vec<InfoSessao> {
        let ids: HashSet<String> = ids.iter().map(|i| i.to_ascii_lowercase()).collect();
        if ids.is_empty() {
            return Vec::new();
        }
        self.lidas_que(|id| ids.contains(id))
    }

    /// As sessões já lidas cujo id (em minúsculas) passa em ``casa``, da mais recente para a mais
    /// antiga, sem repetição.
    fn lidas_que(&self, casa: impl Fn(&str) -> bool) -> Vec<InfoSessao> {
        let mut por_id: HashMap<&str, &InfoSessao> = HashMap::new();
        for info in self.cache.values().filter_map(|(_, i)| i.as_ref()) {
            // O nome do arquivo pode vir em maiúsculas; os códigos e os ids vêm em minúsculas.
            if !casa(&info.session_id.to_ascii_lowercase()) {
                continue;
            }
            // Mesma sessão em duas pastas: fica a mais recente, como no ``listar``.
            let atual = por_id.entry(&info.session_id).or_insert(info);
            if info.last_modified > atual.last_modified {
                *atual = info;
            }
        }
        let mut sessoes: Vec<InfoSessao> = por_id.into_values().cloned().collect();
        sessoes.sort_by_key(|s| std::cmp::Reverse(s.last_modified));
        sessoes
    }

    /// Os ids de todas as sessões que o último ``listar`` achou, sem o limite dele, em ordem e
    /// sem repetição (o mesmo id pode estar em duas pastas).
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.cache.values().filter_map(|(_, info)| info.as_ref().map(|i| i.session_id.clone())).collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

/// Quantos algarismos hexadecimais seguidos (sem contar os hífens) um trecho da pesquisa precisa
/// ter em comum com o id de uma sessão para casar com ela: os do primeiro bloco do id
/// (``95cef2ff``). Com menos, um número curto (``729``) ou uma palavra (``de``) casaria com o id de
/// sessões que não têm nada a ver. Os hífens não contam porque ficam sempre no mesmo lugar do id,
/// e um pedaço com eles (``e-4c55-9``) teria poucos algarismos para tirar a diferença.
pub const MIN_CODIGO: usize = 8;

/// O ``trecho`` da pesquisa (em minúsculas) casa com o ``id`` (em minúsculas). Com um id inteiro
/// dentro do trecho, só casa esse id: um id colado acha a sessão dele, e não outra que tenha um
/// pedaço em comum com ele. Sem, os dois precisam ter um pedaço em comum de [`MIN_CODIGO`]
/// algarismos ou mais, sem os hífens. Assim casa um pedaço de qualquer lugar do id
/// (``ef2ff-9540``), e também o id com um rótulo grudado que sobrou no trecho (``cafe-95cef2ff``,
/// ``fade95cef2ff``), sem regra para adivinhar onde o rótulo acaba.
pub fn codigo_casa(trecho: &str, id: &str) -> bool {
    // O trecho e o id são ASCII (hexadecimal e hífen), e as janelas cortam em qualquer byte.
    if !trecho.is_ascii() {
        return false;
    }
    const TAM_UUID: usize = 36;
    let inteiros: Vec<&str> =
        (0..=trecho.len().saturating_sub(TAM_UUID)).filter_map(|i| trecho.get(i..i + TAM_UUID).and_then(validar_uuid)).collect();
    if !inteiros.is_empty() {
        return inteiros.contains(&id);
    }
    let sem_hifen = |s: &str| s.replace('-', "");
    let (trecho, id) = (sem_hifen(trecho), sem_hifen(id));
    trecho.len() >= MIN_CODIGO && (0..=trecho.len() - MIN_CODIGO).any(|i| id.contains(&trecho[i..i + MIN_CODIGO]))
}

/// Os dados de uma sessão pelo id. Com ``directory``, procura na pasta de projeto dela e nos
/// worktrees; sem, em todas as pastas de projeto.
pub fn info_sessao(pasta_projetos: &Path, session_id: &str, directory: Option<&str>) -> Option<InfoSessao> {
    let uuid = validar_uuid(session_id)?;
    let nome = format!("{uuid}.jsonl");
    if let Some(dir) = directory.filter(|d| !d.is_empty()) {
        for (arquivo, caminho) in transcripts_candidatos(pasta_projetos, dir, &nome) {
            if let Some(leve) = ler_leve(&arquivo) {
                return interpretar_arquivo(&arquivo, uuid, &leve, Some(&caminho));
            }
        }
        return None;
    }
    // A mesma sessão em duas pastas: fica a mais recente, como na lista (``listar``).
    let mut achada: Option<InfoSessao> = None;
    for e in fs::read_dir(pasta_projetos).ok()?.flatten() {
        if !e.path().is_dir() {
            continue;
        }
        let arquivo = e.path().join(&nome);
        let Some(info) = ler_leve(&arquivo).and_then(|leve| interpretar_arquivo(&arquivo, uuid, &leve, None)) else { continue };
        if achada.as_ref().is_none_or(|a| info.last_modified > a.last_modified) {
            achada = Some(info);
        }
    }
    achada
}

// --------------------------------------------------------------------------- conversa

/// Uma mensagem da conversa, como o ``get_session_messages`` do SDK devolve.
#[derive(Clone, Debug, PartialEq)]
pub struct MensagemSessao {
    /// "user" ou "assistant".
    pub tipo: String,
    pub uuid: String,
    pub session_id: String,
    pub message: Value,
}

/// Abre o transcript; o vazio, e uma pasta com o nome dele, contam como ausentes.
fn abrir_transcript(caminho: &Path) -> Option<File> {
    let f = File::open(caminho).ok()?;
    let meta = f.metadata().ok()?;
    (meta.is_file() && meta.len() > 0).then_some(f)
}

fn abrir_arquivo_sessao(projetos: &Path, session_id: &str, directory: Option<&str>) -> Option<File> {
    let nome = format!("{session_id}.jsonl");
    if let Some(dir) = directory.filter(|d| !d.is_empty()) {
        return transcripts_candidatos(projetos, dir, &nome).find_map(|(arquivo, _)| abrir_transcript(&arquivo));
    }
    fs::read_dir(projetos).ok()?.flatten().find_map(|e| abrir_transcript(&e.path().join(&nome)))
}

const TIPOS_TRANSCRIPT: [&str; 5] = ["user", "assistant", "progress", "system", "attachment"];

/// O campo que o [`esqueleto`] põe na linha de um comando local.
const COMANDO_LOCAL: &str = "comandoLocal";

/// Os campos de uma entrada que a montagem da cadeia lê, além do ``message`` reduzido de
/// [`esqueleto`].
const CAMPOS_CADEIA: [&str; 10] =
    ["type", "uuid", "parentUuid", "isSidechain", "teamName", "isMeta", "agentId", "timestamp", "sourceToolAssistantUUID", "sessionId"];

/// A entrada só com o que a montagem da cadeia lê: os campos de [`CAMPOS_CADEIA`], o ``id`` da
/// mensagem e, de cada bloco do conteúdo, o tipo e os ids das chamadas. O texto, a saída das
/// ferramentas e as imagens em base64 ficam no disco, e só as mensagens que vão para a tela são
/// lidas inteiras, de novo. Com o arquivo inteiro em ``Value``, um transcript de dezenas de MB
/// ocupava centenas de MB de uma vez, e o malloc guardava essa memória depois.
fn esqueleto(e: Value) -> Value {
    let Value::Object(mut campos) = e else { return e };
    let mensagem = campos.remove("message");
    campos.retain(|k, _| CAMPOS_CADEIA.contains(&k.as_str()));
    // A linha de um comando local (``<command-name>``, ``<command-message>``,
    // ``<local-command-stdout>``) não tem o ``isMeta`` do aviso que vem antes dela, mas não é
    // conversa: veja ``conversa_para_retomar``. O texto vem como string ou no primeiro bloco.
    let conteudo = mensagem.as_ref().and_then(|m| m.get("content"));
    let texto = match conteudo {
        Some(Value::String(t)) => t.as_str(),
        Some(Value::Array(blocos)) => blocos.first().and_then(|b| b.get("text")).and_then(Value::as_str).unwrap_or(""),
        _ => "",
    };
    if ["<command-name>", "<command-message>", "<local-command-"].iter().any(|p| texto.starts_with(p)) {
        campos.insert(COMANDO_LOCAL.into(), Value::Bool(true));
    }
    if let Some(Value::Object(m)) = mensagem {
        let mut leve = serde_json::Map::new();
        if let Some(id) = m.get("id") {
            leve.insert("id".into(), id.clone());
        }
        if let Some(Value::Array(blocos)) = m.get("content") {
            let blocos = blocos
                .iter()
                .map(|b| {
                    let pedacos = ["type", "id", "tool_use_id"].into_iter().filter_map(|k| Some((k.to_string(), b.get(k)?.clone())));
                    Value::Object(pedacos.collect())
                })
                .collect();
            leve.insert("content".into(), Value::Array(blocos));
        }
        campos.insert("message".into(), Value::Object(leve));
    }
    Value::Object(campos)
}

/// Uma linha do transcript que entra na cadeia: o [`esqueleto`] dela e onde ela está no arquivo
/// (o começo e o tamanho, em bytes), para ser lida inteira depois.
struct Entradas {
    esqueletos: Vec<Value>,
    posicoes: Vec<(u64, usize)>,
}

/// Lê o transcript linha a linha, sem o arquivo inteiro na memória. ``None`` quando a leitura
/// falha no meio: a cadeia de um pedaço do arquivo pode ser outra, e a leitura seguinte tenta de
/// novo.
fn ler_entradas<R: BufRead>(leitor: &mut R) -> Option<Entradas> {
    let mut saida = Entradas { esqueletos: vec![], posicoes: vec![] };
    let mut linha = Vec::new();
    let mut inicio = 0u64;
    loop {
        linha.clear();
        let n = match leitor.read_until(b'\n', &mut linha) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => return None,
        };
        let posicao = (inicio, n);
        inicio += n as u64;
        let Some(e) = entrada_da_linha(&linha) else { continue };
        if e.get("type").and_then(Value::as_str).is_some_and(|t| TIPOS_TRANSCRIPT.contains(&t)) && e.get("uuid").is_some_and(Value::is_string) {
            saida.esqueletos.push(esqueleto(e));
            saida.posicoes.push(posicao);
        }
    }
    Some(saida)
}

fn entrada_da_linha(linha: &[u8]) -> Option<Value> {
    let texto = String::from_utf8_lossy(linha);
    let texto = texto.trim();
    if texto.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(texto).ok().filter(Value::is_object)
}

fn uuid_de(e: &Value) -> &str {
    e.get("uuid").and_then(Value::as_str).unwrap_or("")
}

fn pai_de(e: &Value) -> Option<&str> {
    e.get("parentUuid").and_then(Value::as_str).filter(|p| !p.is_empty())
}

fn tipo_de(e: &Value) -> &str {
    e.get("type").and_then(Value::as_str).unwrap_or("")
}

fn marcado(e: &Value, chave: &str) -> bool {
    e.get(chave).is_some_and(verdadeiro)
}

fn id_mensagem_assistente(e: &Value) -> Option<&str> {
    if tipo_de(e) != "assistant" {
        return None;
    }
    e.get("message")?.get("id")?.as_str().filter(|s| !s.is_empty())
}

fn ids_de_blocos<'a>(e: &'a Value, tipo: &str, campo: &str) -> Vec<&'a str> {
    let Some(Value::Array(blocos)) = e.get("message").and_then(|m| m.get("content")) else { return vec![] };
    blocos
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some(tipo))
        .filter_map(|b| b.get(campo).and_then(Value::as_str))
        .collect()
}

fn eh_resultado_de_ferramenta(e: &Value) -> bool {
    if tipo_de(e) != "user" || pai_de(e).is_none() {
        return false;
    }
    let Some(Value::Array(blocos)) = e.get("message").and_then(|m| m.get("content")) else { return false };
    blocos.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
}

fn mesmo_autor(a: &Value, b: &Value) -> bool {
    marcado(a, "isSidechain") == marcado(b, "isSidechain") && a.get("agentId") == b.get("agentId")
}

fn chave_hora(e: &Value) -> &str {
    e.get("timestamp").and_then(Value::as_str).unwrap_or("")
}

/// O índice das entradas pelo uuid, na ordem do arquivo (como um ``dict`` do Python:
/// a última entrada com o mesmo uuid vence, mas fica na posição da primeira).
struct Indice<'a> {
    entradas: &'a [Value],
    por_uuid: HashMap<&'a str, usize>,
    ordem: Vec<&'a str>,
}

impl<'a> Indice<'a> {
    fn new(entradas: &'a [Value]) -> Self {
        let mut por_uuid = HashMap::new();
        let mut ordem = Vec::new();
        for (i, e) in entradas.iter().enumerate() {
            if por_uuid.insert(uuid_de(e), i).is_none() {
                ordem.push(uuid_de(e));
            }
        }
        Self { entradas, por_uuid, ordem }
    }

    fn get(&self, uuid: &str) -> Option<usize> {
        self.por_uuid.get(uuid).copied()
    }

    fn e(&self, i: usize) -> &'a Value {
        &self.entradas[i]
    }
}

/// A cadeia da conversa: acha a folha e anda pelos ``parentUuid`` até a raiz.
///
/// Em ordem cronológica. As chamadas e resultados de ferramentas que o caminho pulou porque o
/// turno rodou ferramentas em paralelo voltam pelo [`recuperar_paralelas`]. O
/// ``logicalParentUuid`` (das compactações) não é seguido, como no VS Code.
fn montar_cadeia(entradas: &[Value]) -> Vec<usize> {
    if entradas.is_empty() {
        return vec![];
    }
    let idx = Indice::new(entradas);
    let posicao: HashMap<&str, usize> = entradas.iter().enumerate().map(|(i, e)| (uuid_de(e), i)).collect();
    let pais: HashSet<&str> = entradas.iter().filter_map(pai_de).collect();

    let mut folhas: Vec<usize> = Vec::new();
    for (i, e) in entradas.iter().enumerate() {
        if pais.contains(uuid_de(e)) {
            continue;
        }
        let mut atual = Some(i);
        let mut vistos: HashSet<&str> = HashSet::new();
        while let Some(c) = atual {
            let ce = idx.e(c);
            if !vistos.insert(uuid_de(ce)) {
                break;
            }
            if matches!(tipo_de(ce), "user" | "assistant") {
                folhas.push(c);
                break;
            }
            atual = pai_de(ce).and_then(|p| idx.get(p));
        }
    }
    if folhas.is_empty() {
        return vec![];
    }
    let principais: Vec<usize> = folhas
        .iter()
        .copied()
        .filter(|&f| {
            let e = idx.e(f);
            !marcado(e, "isSidechain") && !marcado(e, "teamName") && !marcado(e, "isMeta")
        })
        .collect();
    let melhor = |candidatas: &[usize]| -> usize {
        let mut melhor = candidatas[0];
        let mut melhor_pos = posicao.get(uuid_de(idx.e(melhor))).map(|&p| p as i64).unwrap_or(-1);
        for &c in &candidatas[1..] {
            let p = posicao.get(uuid_de(idx.e(c))).map(|&p| p as i64).unwrap_or(-1);
            if p > melhor_pos {
                melhor = c;
                melhor_pos = p;
            }
        }
        melhor
    };
    let folha = if principais.is_empty() { melhor(&folhas) } else { melhor(&principais) };

    let mut cadeia = Vec::new();
    let mut vistos: HashSet<String> = HashSet::new();
    let mut atual = Some(folha);
    while let Some(c) = atual {
        let ce = idx.e(c);
        if !vistos.insert(uuid_de(ce).to_string()) {
            break;
        }
        cadeia.push(c);
        atual = pai_de(ce).and_then(|p| idx.get(p));
    }
    cadeia.reverse();
    recuperar_paralelas(&idx, cadeia, &mut vistos)
}

/// Devolve as chamadas e resultados de ferramentas que um turno paralelo deixou fora da cadeia.
///
/// O CLI grava uma entrada de assistente por bloco, então N chamadas em paralelo viram N entradas
/// com o mesmo ``message.id``, e cada resultado aponta para a chamada dele: o transcript se
/// bifurca, e o caminho pelos pais só segue o ramo que o próximo turno continuou. Para cada
/// resposta na cadeia, junta as entradas e resultados que ficaram de fora e os coloca logo depois
/// da última entrada da resposta. Igual ao ``getSessionMessages`` do SDK em TypeScript.
fn recuperar_paralelas(idx: &Indice<'_>, cadeia: Vec<usize>, vistos: &mut HashSet<String>) -> Vec<usize> {
    let assistentes: Vec<usize> = cadeia.iter().copied().filter(|&i| tipo_de(idx.e(i)) == "assistant").collect();
    if assistentes.is_empty() {
        return cadeia;
    }
    let mut ancora: HashMap<&str, usize> = HashMap::new();
    for &a in &assistentes {
        if let Some(mid) = id_mensagem_assistente(idx.e(a)) {
            ancora.insert(mid, a);
        }
    }
    if ancora.is_empty() {
        return cadeia;
    }

    // Agrupa as entradas por resposta e anota quem fez cada chamada. Um id de chamada que
    // aparece em duas respostas é ambíguo (None) e nunca serve para colocar um resultado.
    let mut irmas: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut dono: HashMap<&str, Option<usize>> = HashMap::new();
    let mut resultados: Vec<usize> = Vec::new();
    for u in &idx.ordem {
        let i = idx.get(u).unwrap();
        let e = idx.e(i);
        if let Some(mid) = id_mensagem_assistente(e) {
            irmas.entry(mid).or_default().push(i);
            for chamada in ids_de_blocos(e, "tool_use", "id") {
                match dono.get(chamada) {
                    None => {
                        dono.insert(chamada, Some(i));
                    }
                    Some(anterior) => {
                        let mesma = anterior.is_some_and(|o| id_mensagem_assistente(idx.e(o)) == Some(mid));
                        dono.insert(chamada, if mesma { Some(i) } else { None });
                    }
                }
            }
        } else if eh_resultado_de_ferramenta(e) {
            resultados.push(i);
        }
    }

    // Cada resultado fica sob as entradas a que pode pertencer: o pai, o
    // sourceToolAssistantUUID e o dono de cada chamada que ele responde (os dois últimos só
    // quando escritos pelo mesmo agente).
    let mut por_assistente: HashMap<&str, Vec<usize>> = HashMap::new();
    for &r in &resultados {
        let re = idx.e(r);
        por_assistente.entry(pai_de(re).unwrap()).or_default().push(r);
        if let Some(fonte) = re.get("sourceToolAssistantUUID").and_then(Value::as_str)
            && let Some(f) = idx.get(fonte)
            && mesmo_autor(re, idx.e(f))
        {
            por_assistente.entry(fonte).or_default().push(r);
        }
        for chamada in ids_de_blocos(re, "tool_result", "tool_use_id") {
            if let Some(Some(o)) = dono.get(chamada)
                && mesmo_autor(re, idx.e(*o))
            {
                por_assistente.entry(uuid_de(idx.e(*o))).or_default().push(r);
            }
        }
    }

    let mut respondidas_na_cadeia: Option<HashSet<&str>> = None;
    let posicao_arquivo: HashMap<&str, usize> = idx.ordem.iter().enumerate().map(|(i, u)| (*u, i)).collect();
    let mut processadas: HashSet<&str> = HashSet::new();
    let mut inserir: HashMap<&str, Vec<usize>> = HashMap::new();
    for &a in &assistentes {
        let Some(mid) = id_mensagem_assistente(idx.e(a)) else { continue };
        if !processadas.insert(mid) {
            continue;
        }
        let grupo: Vec<usize> = irmas.get(mid).cloned().unwrap_or_else(|| vec![a]);
        let membros: HashSet<&str> = grupo.iter().map(|&m| uuid_de(idx.e(m))).collect();
        let mut irmas_orfas: Vec<usize> = grupo.iter().copied().filter(|&m| !vistos.contains(uuid_de(idx.e(m)))).collect();
        let mut resultados_orfaos: Vec<usize> = Vec::new();
        // Resultados sob esta resposta cujo pai não é dela: só voltam se respondem uma chamada aberta.
        let mut soltos: Vec<usize> = Vec::new();
        let mut coletados: HashSet<&str> = HashSet::new();
        for &m in &grupo {
            for &r in por_assistente.get(uuid_de(idx.e(m))).map(Vec::as_slice).unwrap_or(&[]) {
                let ru = uuid_de(idx.e(r));
                if vistos.contains(ru) || !coletados.insert(ru) {
                    continue;
                }
                if pai_de(idx.e(r)).is_some_and(|p| membros.contains(p)) {
                    resultados_orfaos.push(r);
                } else {
                    soltos.push(r);
                }
            }
        }

        if !soltos.is_empty() {
            let na_cadeia = respondidas_na_cadeia
                .get_or_insert_with(|| cadeia.iter().flat_map(|&c| ids_de_blocos(idx.e(c), "tool_result", "tool_use_id")).collect());
            let mut respondidas: HashSet<&str> = na_cadeia.clone();
            for &r in &resultados_orfaos {
                respondidas.extend(ids_de_blocos(idx.e(r), "tool_result", "tool_use_id"));
            }
            soltos.sort_by_key(|&s| posicao_arquivo[uuid_de(idx.e(s))]);
            for s in soltos {
                let chamadas = ids_de_blocos(idx.e(s), "tool_result", "tool_use_id");
                let responde_aberta = chamadas.iter().any(|c| {
                    !respondidas.contains(c)
                        && matches!(dono.get(c), Some(Some(o)) if membros.contains(uuid_de(idx.e(*o))))
                });
                if !responde_aberta {
                    continue;
                }
                respondidas.extend(chamadas);
                resultados_orfaos.push(s);
            }
        }

        if irmas_orfas.is_empty() && resultados_orfaos.is_empty() {
            continue;
        }
        // A hora mantém a ordem dos blocos e das conclusões; a ordenação é estável.
        irmas_orfas.sort_by(|&x, &y| chave_hora(idx.e(x)).cmp(chave_hora(idx.e(y))));
        resultados_orfaos.sort_by(|&x, &y| chave_hora(idx.e(x)).cmp(chave_hora(idx.e(y))));
        let recuperadas: Vec<usize> = irmas_orfas.into_iter().chain(resultados_orfaos).collect();
        for &r in &recuperadas {
            vistos.insert(uuid_de(idx.e(r)).to_string());
        }
        inserir.insert(uuid_de(idx.e(ancora[mid])), recuperadas);
    }

    if inserir.is_empty() {
        return cadeia;
    }
    let mut saida = Vec::new();
    for c in cadeia {
        saida.push(c);
        if let Some(extra) = inserir.get(uuid_de(idx.e(c))) {
            saida.extend(extra);
        }
    }
    saida
}

fn visivel(e: &Value) -> bool {
    matches!(tipo_de(e), "user" | "assistant") && !marcado(e, "isMeta") && !marcado(e, "isSidechain") && !marcado(e, "teamName")
}

/// A conversa de uma sessão, em ordem cronológica, a partir da mensagem ``offset``.
pub fn mensagens_sessao(pasta_projetos: &Path, session_id: &str, directory: Option<&str>, offset: usize) -> Vec<MensagemSessao> {
    if validar_uuid(session_id).is_none() {
        return vec![];
    }
    let Some(arquivo) = abrir_arquivo_sessao(pasta_projetos, session_id, directory) else { return vec![] };
    mensagens_de(BufReader::new(arquivo), offset)
}

/// Quantas mensagens a conversa de uma sessão tem agora: o ``offset`` com que
/// [`mensagens_sessao`] traz só as que vierem depois. Só monta a cadeia, sem ler nenhuma mensagem
/// inteira. ``None`` quando o transcript não existe ou não deu para ler.
pub fn contar_mensagens_sessao(pasta_projetos: &Path, session_id: &str, directory: Option<&str>) -> Option<usize> {
    let esqueletos = esqueletos_visiveis(pasta_projetos, session_id, directory)?;
    Some(esqueletos.len())
}

/// A conversa da sessão tem alguma mensagem que não é de um comando local: só então o
/// ``--resume`` acha o que retomar. Depois de um ``/clear``, o transcript novo pode ter só a
/// linha do comando e a saída dele.
pub fn conversa_para_retomar(pasta_projetos: &Path, session_id: &str, directory: Option<&str>) -> bool {
    esqueletos_visiveis(pasta_projetos, session_id, directory).is_some_and(|es| es.iter().any(|e| !marcado(e, COMANDO_LOCAL)))
}

fn esqueletos_visiveis(pasta_projetos: &Path, session_id: &str, directory: Option<&str>) -> Option<Vec<Value>> {
    validar_uuid(session_id)?;
    let arquivo = abrir_arquivo_sessao(pasta_projetos, session_id, directory)?;
    let mut entradas = ler_entradas(&mut BufReader::new(arquivo))?;
    let visiveis: Vec<usize> = montar_cadeia(&entradas.esqueletos).into_iter().filter(|&i| visivel(&entradas.esqueletos[i])).collect();
    Some(visiveis.into_iter().map(|i| std::mem::take(&mut entradas.esqueletos[i])).collect())
}

/// O mesmo que [`mensagens_sessao`], a partir do texto do transcript.
pub fn mensagens_do_conteudo(conteudo: &str, offset: usize) -> Vec<MensagemSessao> {
    mensagens_de(std::io::Cursor::new(conteudo.as_bytes()), offset)
}

/// Monta a cadeia pelos esqueletos e lê inteiras só as mensagens visíveis depois de ``offset``.
/// A segunda leitura usa o mesmo arquivo aberto: o Claude Code só acrescenta linhas ao
/// transcript, e o que foi lido na primeira continua no mesmo lugar.
fn mensagens_de<R: BufRead + Seek>(mut leitor: R, offset: usize) -> Vec<MensagemSessao> {
    let Some(entradas) = ler_entradas(&mut leitor) else { return vec![] };
    let mut linha = Vec::new();
    montar_cadeia(&entradas.esqueletos)
        .into_iter()
        .filter(|&i| visivel(&entradas.esqueletos[i]))
        .skip(offset)
        // A leitura para na linha que não dá para ler de novo (o arquivo foi reescrito no meio):
        // ela e as seguintes não contam no ``offset``, e a leitura seguinte tenta de novo.
        .map_while(|i| {
            let e = &entradas.esqueletos[i];
            let (inicio, tamanho) = entradas.posicoes[i];
            linha.resize(tamanho, 0);
            let lida = leitor.seek(SeekFrom::Start(inicio)).is_ok() && leitor.read_exact(&mut linha).is_ok();
            let mut cheia = lida.then(|| entrada_da_linha(&linha)).flatten().filter(|c| c.get("uuid") == e.get("uuid"))?;
            Some(MensagemSessao {
                tipo: tipo_de(e).to_string(),
                uuid: uuid_de(e).to_string(),
                session_id: e.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string(),
                message: cheia.get_mut("message").map(Value::take).unwrap_or(Value::Null),
            })
        })
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn transcript_existe_na_pasta_da_sessao_ou_na_forma_canonica() {
        let tmp = tempfile::tempdir().unwrap();
        let projetos = tmp.path().join("projetos");
        let real = tmp.path().join("real");
        fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let id = "aaaaaaaa-0000-0000-0000-00000000000a";
        let real = canonico(&real.to_string_lossy());
        let dir = projetos.join(sanitizar_caminho(&real));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{id}.jsonl")), "{}\n").unwrap();
        assert!(transcript_existe(&projetos, id, &real));
        assert!(transcript_existe(&projetos, id, &link.to_string_lossy()));
        // Em outra pasta, ou com um id que não é UUID, não.
        assert!(!transcript_existe(&projetos, id, &tmp.path().to_string_lossy()));
        assert!(!transcript_existe(&projetos, "../x", &real));
        // Gravado na pasta com o nome do link, ele existe e a conversa também é lida.
        let outro = "bbbbbbbb-0000-0000-0000-00000000000b";
        let pelo_link = projetos.join(sanitizar_caminho(&link.to_string_lossy()));
        fs::create_dir_all(&pelo_link).unwrap();
        fs::write(pelo_link.join(format!("{outro}.jsonl")), "{}\n").unwrap();
        assert!(transcript_existe(&projetos, outro, &link.to_string_lossy()));
        assert!(ler_arquivo_sessao(&projetos, outro, Some(&link.to_string_lossy())).is_some());
    }

    #[test]
    fn transcript_existe_em_qualquer_pasta_de_hash_do_caminho_longo() {
        let tmp = tempfile::tempdir().unwrap();
        let projetos = tmp.path().join("projetos");
        let cwd = format!("/nao/existe/{}", "x".repeat(MAX_SANITIZED_LENGTH));
        let prefixo: String = sanitizar_caminho(&cwd).chars().take(MAX_SANITIZED_LENGTH).collect();
        // Várias pastas do mesmo caminho com outro hash, e o transcript numa só delas.
        for hash in ["a1", "b2", "c3", "d4"] {
            fs::create_dir_all(projetos.join(format!("{prefixo}-{hash}"))).unwrap();
        }
        let id = "aaaaaaaa-0000-0000-0000-00000000000a";
        let linha = json!({"type": "user", "message": {"content": "oi"}, "cwd": cwd, "sessionId": id, "uuid": "u1", "timestamp": "2026-12-04T10:00:00.000Z"});
        let resposta = json!({"type": "assistant", "message": {"content": "resposta"}, "cwd": cwd, "sessionId": id, "uuid": "u2", "parentUuid": "u1", "timestamp": "2026-12-04T10:00:01.000Z"});
        fs::write(projetos.join(format!("{prefixo}-c3")).join(format!("{id}.jsonl")), format!("{linha}\n{resposta}\n")).unwrap();
        assert!(transcript_existe(&projetos, id, &cwd));
        assert!(!transcript_existe(&projetos, "bbbbbbbb-0000-0000-0000-00000000000b", &cwd));
        // A leitura da conversa acha o transcript onde o ``transcript_existe`` achou.
        assert!(ler_arquivo_sessao(&projetos, id, Some(&cwd)).is_some_and(|t| t.contains("resposta")));
        assert!(info_sessao(&projetos, id, Some(&cwd)).is_some());
        // Com outra cópia na pasta exata, mesmo mais velha, a leitura fica com ela, que é a que o
        // ``claude --resume`` continua.
        let exata = projetos.join(sanitizar_caminho(&cwd));
        fs::create_dir_all(&exata).unwrap();
        let na_exata = exata.join(format!("{id}.jsonl"));
        fs::write(&na_exata, format!("{linha}\n")).unwrap();
        mudar_data(&na_exata, 1_000_000);
        mudar_data(&projetos.join(format!("{prefixo}-c3")).join(format!("{id}.jsonl")), 2_000_000);
        assert!(ler_arquivo_sessao(&projetos, id, Some(&cwd)).is_some_and(|t| t.contains("oi") && !t.contains("resposta")));
    }
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn ler_arquivo_sessao(projetos: &Path, session_id: &str, directory: Option<&str>) -> Option<String> {
        let mut texto = String::new();
        abrir_arquivo_sessao(projetos, session_id, directory)?.read_to_string(&mut texto).ok()?;
        Some(texto)
    }

    #[test]
    fn so_comandos_locais_nao_sao_conversa_para_retomar() {
        let tmp = tempfile::tempdir().unwrap();
        let projetos = tmp.path().join("projetos");
        let cwd = "/p/x";
        let dir = projetos.join(sanitizar_caminho(cwd));
        fs::create_dir_all(&dir).unwrap();
        let id = "aaaaaaaa-0000-0000-0000-00000000000a";
        let comando = [
            json!({"type": "user", "uuid": "1", "isMeta": true, "sessionId": id, "message": {"content": "<local-command-caveat>x</local-command-caveat>"}}),
            json!({"type": "user", "uuid": "2", "parentUuid": "1", "sessionId": id, "message": {"content": "<command-name>/clear</command-name>"}}),
            json!({"type": "user", "uuid": "3", "parentUuid": "2", "sessionId": id, "message": {"content": "<local-command-stdout></local-command-stdout>"}}),
        ];
        let texto = |es: &[Value]| es.iter().map(Value::to_string).collect::<Vec<_>>().join("\n") + "\n";
        fs::write(dir.join(format!("{id}.jsonl")), texto(&comando)).unwrap();
        // As duas linhas sem ``isMeta`` contam como mensagens, mas não como conversa.
        assert_eq!(contar_mensagens_sessao(&projetos, id, Some(cwd)), Some(2));
        assert!(!conversa_para_retomar(&projetos, id, Some(cwd)));
        // A mesma coisa com o comando em lista, começando pelo ``<command-message>``.
        let em_lista = [json!({"type": "user", "uuid": "1", "sessionId": id, "message": {"content": [{"type": "text", "text": "<command-message>clear</command-message>"}]}})];
        fs::write(dir.join(format!("{id}.jsonl")), texto(&em_lista)).unwrap();
        assert!(!conversa_para_retomar(&projetos, id, Some(cwd)));
        fs::write(dir.join(format!("{id}.jsonl")), texto(&comando)).unwrap();
        let pergunta = json!({"type": "user", "uuid": "4", "parentUuid": "3", "sessionId": id, "message": {"content": "oi"}});
        fs::write(dir.join(format!("{id}.jsonl")), texto(&[comando.to_vec(), vec![pergunta]].concat())).unwrap();
        assert!(conversa_para_retomar(&projetos, id, Some(cwd)));
        assert!(!conversa_para_retomar(&projetos, "bbbbbbbb-0000-0000-0000-00000000000b", Some(cwd)));
    }

    #[test]
    fn mensagens_trazem_o_conteudo_inteiro_lido_de_novo_do_arquivo() {
        let id = "aaaaaaaa-0000-0000-0000-00000000000a";
        let grande = "x".repeat(100_000);
        let u = json!({"type": "user", "uuid": "1", "sessionId": id, "message": {"role": "user", "content": "oi"}});
        let a = json!({
            "type": "assistant", "uuid": "2", "parentUuid": "1", "sessionId": id,
            "message": {"id": "m1", "role": "assistant", "content": [{"type": "text", "text": grande}]},
            "toolUseResult": {"stdout": grande},
        });
        // O esqueleto, que fica na memória durante a montagem da cadeia, não leva o conteúdo.
        assert!(esqueleto(a.clone()).to_string().len() < 300);
        let c = format!("{u}\nlixo\n\n{a}\n");
        let m = mensagens_do_conteudo(&c, 0);
        assert_eq!(uuids(&m), vec!["1", "2"]);
        assert_eq!(m[0].message["content"], "oi");
        assert_eq!(m[1].message["content"][0]["text"].as_str().unwrap().len(), 100_000);
        assert_eq!(m[1].session_id, id);
        assert_eq!(uuids(&mensagens_do_conteudo(&c, 1)), vec!["2"]);
    }

    fn uid(n: u32) -> String {
        format!("{n:08}-1111-4111-8111-111111111111")
    }

    fn mudar_data(arquivo: &Path, segundos: u64) {
        let quando = UNIX_EPOCH + Duration::from_secs(segundos);
        File::options().write(true).open(arquivo).unwrap().set_modified(quando).unwrap();
    }

    fn escrever(pasta: &Path, n: u32, texto: &str, mtime: u64) {
        fs::create_dir_all(pasta).unwrap();
        let arquivo = pasta.join(format!("{}.jsonl", uid(n)));
        let linha = json!({
            "type": "user", "message": {"role": "user", "content": texto}, "uuid": format!("u{n}"),
            "sessionId": uid(n), "timestamp": "2026-11-26T10:00:00.000Z", "cwd": "/tmp/x",
        });
        fs::write(&arquivo, format!("{linha}\n")).unwrap();
        mudar_data(&arquivo, mtime);
    }

    fn projetos() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let raiz = tmp.path().join("projects");
        escrever(&raiz.join("-tmp-a"), 1, "primeira", 1_000);
        escrever(&raiz.join("-tmp-a"), 2, "segunda", 3_000);
        escrever(&raiz.join("-tmp-b"), 3, "terceira", 2_000);
        // A mesma sessão em duas pastas: fica a mais recente.
        escrever(&raiz.join("-tmp-b"), 1, "primeira, mais nova", 4_000);
        fs::write(raiz.join("-tmp-b").join("nao-e-sessao.jsonl"), "{}\n").unwrap();
        fs::write(raiz.join("-tmp-b").join(format!("{}.txt", uid(9))), "{}\n").unwrap();
        fs::create_dir(raiz.join("-tmp-c")).unwrap();
        fs::write(raiz.join("-tmp-c").join(format!("{}.jsonl", uid(8))), "").unwrap();
        (tmp, raiz)
    }

    fn resumos(v: &[InfoSessao]) -> Vec<&str> {
        v.iter().map(|s| s.summary.as_str()).collect()
    }

    #[test]
    fn lista_igual_ao_sdk() {
        let (_tmp, raiz) = projetos();
        let mut lista = ListaSessoesEmCache::new(raiz);
        let todas = lista.listar(60);
        assert_eq!(resumos(&todas), vec!["primeira, mais nova", "segunda", "terceira"]);
        assert_eq!(todas[0].last_modified, 4_000_000);
        assert_eq!(todas[0].cwd.as_deref(), Some("/tmp/x"));
        assert_eq!(todas[0].first_prompt.as_deref(), Some("primeira, mais nova"));
        assert_eq!(todas[0].created_at, Some(chrono::DateTime::parse_from_rfc3339("2026-11-26T10:00:00Z").unwrap().timestamp_millis()));
        assert_eq!(lista.listar(2).len(), 2);
        assert_eq!(lista.listar(0).len(), 3);
        // Os ids vêm todos, sem o limite, em ordem e sem a repetição da sessão em duas pastas.
        lista.listar(1);
        assert_eq!(lista.ids(), vec![uid(1), uid(2), uid(3)]);
        // Pelo id, sem a pasta, também fica a cópia mais recente.
        assert_eq!(info_sessao(&lista.pasta, &uid(1), None).unwrap().summary, "primeira, mais nova");
    }

    #[test]
    fn so_rele_o_que_mudou_e_esquece_o_que_sumiu() {
        let (_tmp, raiz) = projetos();
        let mut lista = ListaSessoesEmCache::new(raiz.clone());
        assert_eq!(lista.listar(60).len(), 3);
        assert_eq!(lista.leituras, 5); // os quatro transcripts e o vazio
        lista.leituras = 0;
        assert_eq!(lista.listar(60).len(), 3);
        assert_eq!(lista.leituras, 0); // nada mudou: só stat
        escrever(&raiz.join("-tmp-a"), 2, "segunda, editada", 5_000);
        fs::remove_file(raiz.join("-tmp-b").join(format!("{}.jsonl", uid(3)))).unwrap();
        let resultado = lista.listar(60);
        assert_eq!(lista.leituras, 1);
        assert_eq!(resumos(&resultado), vec!["segunda, editada", "primeira, mais nova"]);
    }

    #[test]
    fn acha_pelo_codigo_fora_do_limite() {
        let (_tmp, raiz) = projetos();
        let mut lista = ListaSessoesEmCache::new(raiz);
        // Só a mais recente entra na lista; o código acha as outras, sem reler o disco.
        assert_eq!(lista.listar(1).len(), 1);
        lista.leituras = 0;
        // Os ids destes testes só mudam no primeiro bloco: o código é ele.
        let codigo = |n: u32| uid(n)[..8].to_lowercase();
        assert_eq!(resumos(&lista.com_codigo(&[codigo(3)])), vec!["terceira"]);
        // A mesma sessão em duas pastas vem uma vez só, a mais recente.
        assert_eq!(resumos(&lista.com_codigo(&[codigo(1), codigo(2)])), vec!["primeira, mais nova", "segunda"]);
        assert!(lista.com_codigo(&[]).is_empty());
        assert!(lista.com_codigo(&["ffffff-ffff".into()]).is_empty());
        // Um rótulo grudado no código não atrapalha: casa o pedaço em comum com o id.
        assert_eq!(resumos(&lista.com_codigo(&[format!("cafe-{}", codigo(3))])), vec!["terceira"]);
        // As abertas vêm pelo id inteiro, e não pelo pedaço em comum (os ids daqui têm o resto igual).
        assert_eq!(resumos(&lista.com_ids(&[uid(3).to_uppercase()])), vec!["terceira"]);
        assert!(lista.com_ids(&[]).is_empty());
        assert_eq!(lista.leituras, 0);
    }

    #[test]
    fn codigo_casa_pelo_pedaco_em_comum() {
        let id = "95cef2ff-9540-4c55-9faf-512841dbcffe";
        assert!(codigo_casa("95cef2ff", id));
        assert!(codigo_casa("de-95cef2ff", id));
        assert!(codigo_casa("ef2ff-9540", id));
        assert!(!codigo_casa("95cef2f0-0000", id));
        // Curto demais para casar, mesmo estando no id.
        assert!(!codigo_casa("9540", id));
        assert!(!codigo_casa("", id));
        // Os hífens não contam: ``e-4c55-9`` está no id, mas tem só 6 algarismos.
        assert!(!codigo_casa("e-4c55-9", id));
        assert!(codigo_casa("e-4c55-9faf", id));
        // Outra sessão com o mesmo ``e-4c55-9`` (os hífens e o ``4`` ficam sempre no mesmo lugar).
        let outra = "00000000-111e-4c55-9000-000000000000";
        assert!(!codigo_casa("e-4c55-9faf", outra));
        // Com o id inteiro no trecho, só ele casa, com ou sem rótulo grudado.
        assert!(codigo_casa(id, id));
        assert!(codigo_casa(&format!("cafe-{id}-de"), id));
        assert!(!codigo_casa(id, outra));
        assert!(!codigo_casa(&format!("cafe-{id}"), outra));
        // Um id inteiro que não é o da sessão não casa, mesmo com 8 algarismos em comum.
        assert!(!codigo_casa("95cef2ff-0000-4000-8000-000000000000", id));
    }

    #[test]
    fn sem_pasta_de_projetos_devolve_vazio() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(ListaSessoesEmCache::new(tmp.path().join("nao-existe")).listar(60).is_empty());
    }

    #[test]
    fn hash_e_nome_de_pasta() {
        assert_eq!(simple_hash(""), "0");
        // Mesmo resultado do _simple_hash do SDK.
        assert_eq!(simple_hash("abc"), "22ci");
        assert_eq!(simple_hash(&format!("/{}", "a".repeat(250))), "feo44x");
        assert_eq!(simple_hash(&"ção/x🎉".repeat(40)), "xyl7g8");
        assert_eq!(sanitizar_caminho("/home/x/Projects/rtc"), "-home-x-Projects-rtc");
        let longo = format!("/{}", "a".repeat(250));
        let s = sanitizar_caminho(&longo);
        assert!(s.starts_with(&format!("-{}", "a".repeat(199))));
        assert_eq!(s, format!("-{}-{}", "a".repeat(199), simple_hash(&longo)));
    }

    #[test]
    fn campos_sem_parse() {
        let t = r#"{"a":"x","customTitle":"um \"dois\""} {"customTitle": "tres"}"#;
        assert_eq!(campo_json(t, "customTitle").as_deref(), Some("um \"dois\""));
        assert_eq!(ultimo_campo_json(t, "customTitle").as_deref(), Some("tres"));
        assert_eq!(ultimo_campo_json(r#"{"k":"sem fim"#, "k"), None);
        assert_eq!(campo_json("{}", "k"), None);
    }

    fn leve(linhas: &[Value]) -> SessaoLeve {
        let texto: String = linhas.iter().map(|l| format!("{l}\n")).collect();
        SessaoLeve { mtime_ms: 1, tamanho: texto.len() as u64, cabeca: texto.clone(), cauda: texto, primeira_alem: None, busca_feita: false, cwd_alem: None }
    }

    #[test]
    fn interpretar_titulos_e_primeira_mensagem() {
        let l = leve(&[
            json!({"type": "user", "message": {"content": "<command-name>/clear</command-name>"}, "uuid": "1"}),
            json!({"type": "user", "isMeta": true, "message": {"content": "meta"}, "uuid": "2"}),
            json!({"type": "user", "message": {"content": "[Request interrupted by user]"}, "uuid": "3"}),
            json!({"type": "user", "message": {"content": [{"type": "text", "text": "olá\nmundo"}]}, "uuid": "4", "gitBranch": "main"}),
            json!({"type": "ai-title", "aiTitle": "Título da IA"}),
        ]);
        // A linha de tag do CLI começa com "type" (o json! deste teste ordenaria as chaves).
        let mut l = l;
        l.cauda.push_str("{\"type\":\"tag\",\"tag\":\"importante\"}\n");
        let info = interpretar("s", &l, Some("/proj")).unwrap();
        assert_eq!(info.first_prompt.as_deref(), Some("olá mundo"));
        assert_eq!(info.custom_title.as_deref(), Some("Título da IA"));
        assert_eq!(info.summary, "Título da IA");
        assert_eq!(info.git_branch.as_deref(), Some("main"));
        assert_eq!(info.cwd.as_deref(), Some("/proj"));
        assert_eq!(info.tag.as_deref(), Some("importante"));

        let so_comando = leve(&[json!({"type": "user", "message": {"content": "<command-name>/clear</command-name>"}})]);
        assert_eq!(interpretar("s", &so_comando, None).unwrap().summary, "/clear");
        let lateral = leve(&[json!({"type": "user", "isSidechain": true, "message": {"content": "x"}})]);
        assert!(interpretar("s", &lateral, None).is_none());
        let vazia = leve(&[json!({"type": "permission-mode"})]);
        assert!(interpretar("s", &vazia, None).is_none());
        // Sem nome, vale a primeira mensagem, e não a última, que muda a cada envio.
        let mut conversa = leve(&[
            json!({"type": "user", "message": {"content": "primeira"}}),
            json!({"type": "user", "message": {"content": "segunda"}}),
        ]);
        // Com ``type`` na frente, como o CLI grava (o ``json!`` ordenaria as chaves).
        let pedido = "{\"type\":\"last-prompt\",\"lastPrompt\":\"segunda\"}\n";
        conversa.cabeca.push_str(pedido);
        conversa.cauda.push_str(pedido);
        let info = interpretar("s", &conversa, None).unwrap();
        assert_eq!(info.summary, "primeira");
        assert_eq!(crate::modelo::nome_da_sessao(&info), None);
        let mut so_ultima = leve(&[json!({"type": "permission-mode"})]);
        so_ultima.cauda.push_str("{\"type\":\"last-prompt\",\"lastPrompt\":\"segunda\"}\n");
        let info = interpretar("s", &so_ultima, None).unwrap();
        assert_eq!(info.summary, "segunda");
        assert_eq!(crate::modelo::nome_da_sessao(&info), None);
        // Um ``summary`` dentro da saída de uma ferramenta não vira nome.
        let ferramenta = leve(&[
            json!({"type": "user", "message": {"content": "primeira"}}),
            json!({"type": "user", "toolUseResult": {"fields": {"summary": "card do Jira"}}, "message": {"content": [{"type": "tool_result"}]}}),
        ]);
        assert_eq!(interpretar("s", &ferramenta, None).unwrap().summary, "primeira");
        // Os avisos do sistema na frente do texto saem, e o resto vale.
        let aberta_por_outra = leve(&[json!({"type": "user", "message": {"content": "<system-reminder>worktree</system-reminder>\n\nBackground: faz X"}})]);
        assert_eq!(interpretar("s", &aberta_por_outra, None).unwrap().summary, "Background: faz X");
        // O ``summary`` antigo só vale sem a primeira mensagem.
        let mut resumida = leve(&[json!({"type": "user", "message": {"content": "primeira"}})]);
        resumida.cauda.push_str("{\"type\":\"summary\",\"summary\":\"resumo antigo\"}\n");
        assert_eq!(interpretar("s", &resumida, None).unwrap().summary, "primeira");
        let mut so_resumo = leve(&[json!({"type": "permission-mode"})]);
        so_resumo.cauda.push_str("{\"type\":\"summary\",\"summary\":\"resumo antigo\"}\n");
        assert_eq!(interpretar("s", &so_resumo, None).unwrap().summary, "resumo antigo");
        let card = leve(&[json!({"type": "user", "message": {"content": "<command-name>/card</command-name>\n<command-args>LAUDIA-748</command-args>"}})]);
        assert_eq!(interpretar("s", &card, None).unwrap().summary, "/card LAUDIA-748");
        let longo = format!("<command-name>/loop</command-name> <command-args>{}</command-args>", "x".repeat(300));
        let so_longo = leve(&[json!({"type": "user", "message": {"content": longo}})]);
        assert_eq!(interpretar("s", &so_longo, None).unwrap().summary.chars().count(), 201);
        // Um comando como ``/model sonnet`` não vence a mensagem digitada depois.
        let modelo_e_depois = leve(&[
            json!({"type": "user", "message": {"content": "<command-name>/model</command-name> <command-args>sonnet</command-args>"}}),
            json!({"type": "user", "message": {"content": "corrige o login"}}),
        ]);
        assert_eq!(interpretar("s", &modelo_e_depois, None).unwrap().summary, "corrige o login");
        let longa = leve(&[json!({"type": "user", "message": {"content": "x".repeat(300)}})]);
        assert_eq!(interpretar("s", &longa, None).unwrap().summary.chars().count(), 201);
    }

    /// A cauda com as linhas dadas, como o CLI grava: um objeto JSON por linha.
    fn cauda(linhas: &[Value]) -> String {
        linhas.iter().map(|l| format!("{l}\n")).collect()
    }

    fn pessoa(texto: &str) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": texto}})
    }

    fn claude(parada: &str, blocos: Value) -> Value {
        json!({"type": "assistant", "message": {"role": "assistant", "stop_reason": parada, "content": blocos}})
    }

    fn resultado(id: &str, texto: &str) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": texto}]}})
    }

    #[test]
    fn turno_cortado_pelo_fim_do_arquivo() {
        let pergunta = pessoa("roda os testes");
        let chamada = claude("tool_use", json!([{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"run_in_background": true}}]));
        let resposta = claude("end_turn", json!([{"type": "text", "text": "Passou."}]));
        let feito = resultado("t1", "ok");
        let caso = |linhas: &[&Value]| turno_cortado(&cauda(&linhas.iter().map(|v| (*v).clone()).collect::<Vec<_>>()));

        // No meio: a pergunta sem resposta, a chamada sem resultado, o resultado sem a continuação.
        assert!(caso(&[&pergunta]));
        assert!(caso(&[&pergunta, &chamada]));
        assert!(caso(&[&pergunta, &chamada, &feito]));
        // Terminado: a resposta final, o esc, e os registros que não são da conversa depois dela.
        assert!(!caso(&[&pergunta, &chamada, &feito, &resposta]));
        assert!(!caso(&[&pergunta, &chamada, &pessoa("[Request interrupted by user for tool use]")]));
        let titulo = json!({"type": "ai-title", "aiTitle": "Testes"});
        assert!(!caso(&[&pergunta, &resposta, &titulo]));
        // Comandos locais, mensagens meta e subagentes não abrem turno.
        let comando = pessoa("<command-name>/model</command-name>");
        let meta = json!({"type": "user", "isMeta": true, "message": {"content": "lembrete"}});
        let lateral = json!({"type": "user", "isSidechain": true, "message": {"content": "tarefa do agente"}});
        assert!(!caso(&[&resposta, &comando, &pessoa("<local-command-stdout>ok</local-command-stdout>"), &meta, &lateral]));
        // Nada da conversa: nada a marcar.
        assert!(!turno_cortado(""));
        assert!(!caso(&[&titulo]));
    }

    #[test]
    fn turno_cortado_com_tarefa_em_segundo_plano() {
        let chamada = claude("tool_use", json!([{"type": "tool_use", "id": "g1", "name": "Bash", "input": {"run_in_background": true}}]));
        let no_fundo = resultado("g1", "Command running in background with ID: b1. Output is being written to: /tmp/b1.output.");
        let espera = claude("end_turn", json!([{"type": "text", "text": "Espero o gate terminar."}]));
        let aviso = |status: &str| {
            json!({"type": "user", "origin": {"kind": "task-notification"}, "message": {"role": "user", "content":
                format!("<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>g1</tool-use-id>\n<status>{status}</status>\n</task-notification>")}})
        };
        let fim = claude("end_turn", json!([{"type": "text", "text": "O gate passou."}]));
        // O turno fechou, mas o gate ficou rodando: a sessão estava trabalhando.
        assert!(turno_cortado(&cauda(&[chamada.clone(), no_fundo.clone(), espera.clone()])));
        // O aviso de fim chegou e o Claude respondeu: terminou.
        assert!(!turno_cortado(&cauda(&[chamada.clone(), no_fundo.clone(), espera.clone(), aviso("completed"), fim])));
        // O comando que estourou o prazo e o agente assíncrono também vão para o fundo.
        let estourou = resultado("g1", "saída\nCommand did not complete within its 120s timeout and was moved to the background (ID: b1).");
        assert!(turno_cortado(&cauda(&[chamada.clone(), estourou, espera.clone()])));
        let agente = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "g1",
            "content": [{"type": "text", "text": "Async agent launched successfully.\nagentId: a1"}]}]}});
        let chama_agente = claude("tool_use", json!([{"type": "tool_use", "id": "g1", "name": "Agent", "input": {}}]));
        assert!(turno_cortado(&cauda(&[chama_agente, agente.clone(), espera.clone()])));
        // A mesma frase na saída de um ``Bash`` que não pediu segundo plano (um ``grep``) não conta.
        let grep = claude("tool_use", json!([{"type": "tool_use", "id": "g1", "name": "Bash", "input": {"command": "grep -rh Command"}}]));
        assert!(!turno_cortado(&cauda(&[grep.clone(), no_fundo.clone(), espera.clone()])));
        assert!(!turno_cortado(&cauda(&[grep, agente, espera.clone()])));
        // O relatório de um agente não é um pedido novo: o gate do turno segue contando.
        let relatorio = json!({"type": "user", "isMeta": true, "turnOrigin": "peer", "message": {"content": "relatório"}});
        let resposta = claude("end_turn", json!([{"type": "text", "text": "Li o relatório."}]));
        assert!(turno_cortado(&cauda(&[chamada.clone(), no_fundo, espera, relatorio, resposta])));
    }

    #[test]
    fn turno_cortado_com_linha_cortada() {
        // Como o CLI grava: na linha da pessoa, o ``type`` vem antes da mensagem, e a cauda cortada
        // no começo perde ele; sobra o fim, com o ``toolUseResult``.
        let resposta = claude("end_turn", json!([{"type": "text", "text": "Pronto."}]));
        let pedaco = "saída grande\"}]},\"uuid\":\"u1\",\"toolUseResult\":{\"stdout\":\"saída grande\"}}";
        // A mensagem que vem depois do pedaço decide.
        assert!(!turno_cortado(&format!("{pedaco}\n{resposta}\n")));
        // O pedaço é a única mensagem: um resultado grande, sem a continuação.
        assert!(turno_cortado(&format!("{pedaco}\n")));
        // A saída grande do ``!``, cortada, não abre turno.
        assert!(!turno_cortado("log enorme</bash-stdout>\"},\"uuid\":\"u2\"}\n"));
        // O resultado enorme cujo pedaço só guarda o ``sourceToolAssistantUUID`` do fim.
        assert!(turno_cortado("ase64 da imagem\"}}],\"sourceToolAssistantUUID\":\"a9\",\"userType\":\"external\"}\n"));
        // Os metadados gravados pela metade depois do fim do turno não abrem, comecem eles pelo
        // tipo ou, como o ``system`` e o ``attachment``, pelo ``parentUuid``.
        assert!(!turno_cortado(&format!("{resposta}\n{{\"type\":\"cost-state\",\"total")));
        assert!(!turno_cortado(&format!("{resposta}\n{{\"parentUuid\":\"u4\",\"isSidechain\":false,\"type\":\"system\",\"subtype\":\"stop_hook")));
        // A resposta cortada no meio do stream fica com o motivo de parada nulo: o turno segue
        // aberto. A mensagem que o próprio CLI escreve fecha.
        assert!(turno_cortado(&cauda(&[pessoa("oi"), json!({"type": "assistant", "message": {"stop_reason": null, "content": [{"type": "thinking"}]}})])));
        let sintetica = json!({"type": "assistant", "message": {"model": "<synthetic>", "stop_reason": null, "content": [{"type": "text", "text": "API Error"}]}});
        assert!(!turno_cortado(&cauda(&[pessoa("oi"), sintetica])));
        // A última linha, sem a quebra no fim, foi gravada pela metade quando o processo morreu.
        assert!(turno_cortado(&format!("{resposta}\n{{\"parentUuid\":\"u3\",\"message\":{{\"content\":[")));
        let info = interpretar("s", &leve(&[pessoa("oi")]), None).unwrap();
        assert!(info.interrompida);
    }

    #[test]
    fn interrompida_rele_o_fim_quando_a_cauda_nao_tem_conversa() {
        // O pedido e, logo depois, um ``prompt_snapshot`` maior que a cauda: ela só vê o pedaço
        // do snapshot e os metadados, e a releitura acha o pedido sem resposta.
        let tmp = tempfile::tempdir().unwrap();
        let arquivo = tmp.path().join("s.jsonl");
        let resposta = claude("end_turn", json!([{"type": "text", "text": "Pronto."}]));
        let snapshot = json!({"parentUuid": "u1", "isSidechain": false, "attachment": {"type": "prompt_snapshot", "systemPrompt": ["x".repeat(100_000)]}, "type": "attachment"});
        let custo = json!({"type": "cost-state", "total": 1});
        fs::write(&arquivo, cauda(&[pessoa("primeira"), resposta.clone(), pessoa("roda o gate"), snapshot.clone(), custo.clone()])).unwrap();
        let leve = ler_leve(&arquivo).unwrap();
        assert!(!turno_cortado(&leve.cauda));
        assert!(interpretar_arquivo(&arquivo, "s", &leve, None).unwrap().interrompida);
        // Com a resposta depois do snapshot, a cauda basta e diz que terminou.
        fs::write(&arquivo, cauda(&[pessoa("primeira"), resposta.clone(), pessoa("roda o gate"), snapshot, resposta, custo])).unwrap();
        let leve = ler_leve(&arquivo).unwrap();
        assert!(!interpretar_arquivo(&arquivo, "s", &leve, None).unwrap().interrompida);
    }

    #[test]
    fn turno_cortado_com_agentes_e_imagens() {
        let resposta = claude("end_turn", json!([{"type": "text", "text": "Pronto."}]));
        // O relatório do agente chega como meta de outra sessão e abre um turno.
        let relatorio = json!({"type": "user", "isMeta": true, "turnOrigin": "peer", "origin": {"kind": "peer"}, "message": {"content": "Another Claude session sent a message"}});
        assert!(turno_cortado(&cauda(&[resposta.clone(), relatorio.clone()])));
        // O aviso de fim que só vai para o arquivo não abre: o modelo não o vê nem responde.
        let so_arquivo = json!({"type": "user", "queueTranscriptOnly": true, "origin": {"kind": "task-notification"},
            "message": {"content": "<task-notification>\n<task-id>a1</task-id>\n<tool-use-id>g1</tool-use-id>\n</task-notification>"}});
        assert!(!turno_cortado(&cauda(&[relatorio, resposta.clone(), so_arquivo])));
        // A imagem colada sem texto é um pedido.
        let imagem = json!({"type": "user", "message": {"content": [{"type": "image", "source": {"type": "base64", "data": "AAAA"}}]}});
        assert!(turno_cortado(&cauda(&[resposta, imagem])));
    }

    #[test]
    fn turno_cortado_com_comandos_e_compactacao() {
        let resposta = claude("end_turn", json!([{"type": "text", "text": "Pronto."}]));
        let comando = |nome: &str| pessoa(&format!("<command-message>{nome}</command-message>\n<command-name>/{nome}</command-name>"));
        let meta = |texto: &str| json!({"type": "user", "isMeta": true, "message": {"content": texto}});
        // O comando de skill abre o turno pelo prompt dele, que vem como meta.
        assert!(turno_cortado(&cauda(&[resposta.clone(), comando("card"), meta("Card: LAUDIA-1\n\nImplemente o card.")])));
        // O comando local sem saída, seguido do aviso meta do próximo comando local, não abre.
        let aviso = meta("<local-command-caveat>Caveat: the messages below were generated by the user</local-command-caveat>");
        let saida_model = pessoa("<local-command-stdout>ok</local-command-stdout>");
        assert!(!turno_cortado(&cauda(&[resposta.clone(), comando("usage"), aviso, comando("model"), saida_model])));
        // O comando local não abre: o meta depois da saída dele é só um lembrete.
        let saida = pessoa("<local-command-stdout>Modelo trocado</local-command-stdout>");
        assert!(!turno_cortado(&cauda(&[resposta.clone(), comando("model"), saida, meta("lembrete")])));
        // O resumo da compactação manual não abre turno.
        let resumo = json!({"type": "user", "isCompactSummary": true, "message": {"content": "This session is being continued from a previous conversation."}});
        assert!(!turno_cortado(&cauda(&[resposta.clone(), resumo.clone()])));
        // Compactada no meio do turno, o turno continua aberto.
        assert!(turno_cortado(&cauda(&[pessoa("roda o gate"), resumo])));
    }

    #[test]
    fn turno_cortado_tarefa_parada_ou_texto_parecido() {
        let chamada = |id: &str, nome: &str| claude("tool_use", json!([{"type": "tool_use", "id": id, "name": nome, "input": {"run_in_background": nome == "Bash"}}]));
        let espera = claude("end_turn", json!([{"type": "text", "text": "Pronto."}]));
        let no_fundo = resultado("g1", "Command running in background with ID: b1. Output is being written to: /tmp/b1.output.");
        // O ``TaskStop`` para a tarefa sem aviso de fim: ela não conta mais.
        let parada = resultado("p1", r#"{"message":"Successfully stopped task: b1 (cargo test)","task_id":"b1","task_type":"local_bash"}"#);
        assert!(!turno_cortado(&cauda(&[chamada("g1", "Bash"), no_fundo.clone(), chamada("p1", "TaskStop"), parada, espera.clone()])));
        // Sem o ``TaskStop``, a tarefa de pé no fim do último turno conta.
        assert!(turno_cortado(&cauda(&[chamada("g1", "Bash"), no_fundo, espera.clone()])));
        // O mesmo texto no meio de um arquivo lido, ou na saída de outra ferramenta, não é tarefa.
        let lido = resultado("r1", "45\tRegex::new(r\"running in background with ID|moved to the background \\(ID\")\n46\tlet t = \"Command running in background with ID: b1\";");
        assert!(!turno_cortado(&cauda(&[chamada("r1", "Bash"), lido, espera.clone()])));
        // O aviso antigo no meio da saída de um ``cat``, longe do fim, também não.
        let log = format!("Command did not complete within its 600s timeout and was moved to the background (ID: b9).\n{}", "linha de log\n".repeat(200));
        assert!(!turno_cortado(&cauda(&[chamada("r3", "Bash"), resultado("r3", &log), espera.clone()])));
        let arquivo = resultado("r2", "Command running in background with ID: b9.");
        assert!(!turno_cortado(&cauda(&[chamada("r2", "Read"), arquivo, espera.clone()])));
    }

    #[test]
    fn turno_cortado_so_conta_tarefas_do_ultimo_turno() {
        let chamada = |id: &str| claude("tool_use", json!([{"type": "tool_use", "id": id, "name": "Bash", "input": {"run_in_background": true}}]));
        let espera = claude("end_turn", json!([{"type": "text", "text": "Espero o gate."}]));
        let no_fundo = |id: &str, tarefa: &str| resultado(id, &format!("Command running in background with ID: {tarefa}. Output is being written to: /tmp/x."));
        // O servidor que ficou de pé num turno anterior não conta depois de um pedido novo.
        let servidor = [pessoa("sobe o servidor"), chamada("s1"), no_fundo("s1", "b1"), espera.clone()];
        let depois = [pessoa("e o README?"), claude("end_turn", json!([{"type": "text", "text": "Pronto."}]))];
        assert!(turno_cortado(&cauda(&servidor)));
        assert!(!turno_cortado(&cauda(&[servidor.as_slice(), depois.as_slice()].concat())));
        // O aviso de fim que só chegou à fila, com o Claude ocupado, também tira a tarefa.
        let fila = json!({"type": "queue-operation", "operation": "enqueue",
            "content": "<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>s1</tool-use-id>\n<status>completed</status>\n</task-notification>"});
        assert!(!turno_cortado(&cauda(&[servidor.as_slice(), &[fila]].concat())));
        // O aviso de fim que chega ao arquivo antes do resultado que abriu a tarefa.
        let antes = json!({"type": "queue-operation", "operation": "enqueue",
            "content": "<task-notification>\n<task-id>b3</task-id>\n<tool-use-id>s3</tool-use-id>\n</task-notification>"});
        assert!(!turno_cortado(&cauda(&[pessoa("roda"), chamada("s3"), antes, no_fundo("s3", "b3"), espera.clone()])));
        // O comando movido depois de rodar um tempo e o workflow também vão para o fundo.
        let movido = resultado("s4", "saída\nCommand was moved to the background (ID: b4) after running for 180s. Output is being written to: /tmp/b4.output.");
        assert!(turno_cortado(&cauda(&[pessoa("roda"), chamada("s4"), movido, espera.clone()])));
        let workflow = claude("tool_use", json!([{"type": "tool_use", "id": "w1", "name": "Workflow", "input": {}}]));
        let lancado = resultado("w1", "Workflow launched in background. Task ID: w9. You will be notified.");
        assert!(turno_cortado(&cauda(&[pessoa("revisa"), workflow, lancado, espera.clone()])));
        // O agente retomado volta com o mesmo id de tarefa: o aviso de fim da rodada anterior,
        // que traz outra chamada, não tira a nova.
        let agente = |id: &str| claude("tool_use", json!([{"type": "tool_use", "id": id, "name": "Agent", "input": {}}]));
        let lancado = |id: &str| resultado(id, "Async agent launched successfully.\nagentId: a7 (internal ID)");
        let fim_a7 = pessoa("<task-notification>\n<task-id>a7</task-id>\n<tool-use-id>c1</tool-use-id>\n</task-notification>");
        let fim_antes = claude("end_turn", json!([{"type": "text", "text": "O agente voltou."}]));
        assert!(turno_cortado(&cauda(&[agente("c1"), lancado("c1"), fim_a7, fim_antes, pessoa("retoma o agente"), agente("c2"), lancado("c2"), espera.clone()])));
        // Um aviso citado na saída de uma ferramenta não encerra a tarefa.
        let citacao = resultado("s6", "<task-notification>\n<task-id>b5</task-id>\n<tool-use-id>s5</tool-use-id>\n</task-notification>");
        let grep = claude("tool_use", json!([{"type": "tool_use", "id": "s6", "name": "Bash", "input": {}}]));
        assert!(turno_cortado(&cauda(&[pessoa("roda"), chamada("s5"), no_fundo("s5", "b5"), grep, citacao, espera.clone()])));
        // Nem citado no relatório de outro agente, que vem depois do cabeçalho do aviso dele.
        let relata = |citado: &str| {
            pessoa(&format!("<task-notification>\n<task-id>a8</task-id>\n<tool-use-id>c8</tool-use-id>\n<status>completed</status>\n\
                <summary>Agent \"revisa\" completed</summary>\n<result>O gate grava <tool-use-id>{citado}</tool-use-id>.</result>\n</task-notification>"))
        };
        let revisa = [agente("c8"), lancado("c8")];
        let gate = [pessoa("roda"), chamada("s5"), no_fundo("s5", "b5")];
        assert!(turno_cortado(&cauda(&[gate.as_slice(), &revisa, &[relata("s5"), espera.clone()]].concat())));
        // Dois avisos no mesmo texto valem cada um pelo próprio cabeçalho.
        let dois = pessoa("<task-notification>\n<task-id>a8</task-id>\n<tool-use-id>c8</tool-use-id>\n<status>completed</status>\n</task-notification>\n\
            <task-notification>\n<task-id>b5</task-id>\n<tool-use-id>s5</tool-use-id>\n<status>completed</status>\n</task-notification>");
        assert!(!turno_cortado(&cauda(&[gate.as_slice(), &revisa, &[dois, espera.clone()]].concat())));
        // Um motivo de parada que não deixa o turno aberto fecha.
        let estourou = claude("model_context_window_exceeded", json!([{"type": "text", "text": "…"}]));
        assert!(!turno_cortado(&cauda(&[pessoa("oi"), estourou])));
        // O comando que o CLI mata no fim do turno não fica pendente.
        let morre = resultado("s2", "saída\nCommand did not complete within its 120s timeout and was moved to the background (ID: b2). It is terminated when you give your final response and no notification can follow that.");
        assert!(!turno_cortado(&cauda(&[pessoa("roda"), chamada("s2"), morre, espera])));
    }

    #[test]
    fn turno_cortado_depois_de_retomar_com_tarefas_orfas() {
        // A sessão caiu com um gate e um agente rodando. Ao retomá-la, o CLI grava (na fila e
        // como mensagem só do arquivo) o aviso das tarefas que a anterior deixou rodando, sem o id
        // da chamada, e o Claude responde. Copiado de um transcript de verdade.
        let chamada = |id: &str, nome: &str| claude("tool_use", json!([{"type": "tool_use", "id": id, "name": nome, "input": {"run_in_background": nome == "Bash"}}]));
        let espera = claude("end_turn", json!([{"type": "text", "text": "Espero o gate e o agente."}]));
        let caiu = [
            pessoa("roda o gate e revisa"),
            chamada("s1", "Bash"),
            resultado("s1", "Command running in background with ID: bpplbh8gp. Output is being written to: /tmp/x."),
            chamada("s2", "Agent"),
            resultado("s2", "Async agent launched successfully.\nagentId: af7df4cf1c9b8756a (internal ID)"),
            espera,
        ];
        assert!(turno_cortado(&cauda(&caiu)));
        let orfas = "<task-notification>\n<task-id>bpplbh8gp</task-id>\n<task-id>af7df4cf1c9b8756a</task-id>\n<task-id>__orphan_summary__:shell</task-id>\n\
            <status>stopped</status>\n<summary>2 background tasks didn't finish before the previous session ended. Task ids: bpplbh8gp, af7df4cf1c9b8756a.</summary>\n\
            <note>No completion record was found for them in the previous session.</note>\n</task-notification>";
        let fila = json!({"type": "queue-operation", "operation": "enqueue", "content": orfas});
        let so_arquivo = json!({"type": "user", "queueTranscriptOnly": true, "origin": {"kind": "task-notification"}, "message": {"role": "user", "content": orfas}});
        let resposta = claude("end_turn", json!([{"type": "text", "text": "As tarefas pararam."}]));
        assert!(!turno_cortado(&cauda(&[caiu.as_slice(), &[fila.clone(), so_arquivo.clone(), resposta.clone()]].concat())));
        // O aviso que só fala de uma das tarefas deixa a outra pendente.
        let so_gate = orfas.replace("<task-id>af7df4cf1c9b8756a</task-id>\n", "");
        let fila_gate = json!({"type": "queue-operation", "operation": "enqueue", "content": so_gate});
        assert!(turno_cortado(&cauda(&[caiu.as_slice(), &[fila_gate, resposta.clone()]].concat())));
        // O evento de um ``Monitor`` traz o id da tarefa sem ``<status>`` e não encerra nada.
        let evento = json!({"type": "queue-operation", "operation": "enqueue",
            "content": "<task-notification>\n<task-id>bpplbh8gp</task-id>\n<summary>Monitor event: linha nova</summary>\n</task-notification>"});
        let sem_agente = &caiu[..3];
        assert!(turno_cortado(&cauda(&[sem_agente, &[claude("end_turn", json!([])), evento]].concat())));
    }

    fn e(uuid: &str, pai: Option<&str>, tipo: &str, conteudo: Value) -> Value {
        json!({"type": tipo, "uuid": uuid, "parentUuid": pai, "sessionId": "s", "message": {"content": conteudo}})
    }

    fn uuids(m: &[MensagemSessao]) -> Vec<&str> {
        m.iter().map(|x| x.uuid.as_str()).collect()
    }

    fn jsonl(v: &[Value]) -> String {
        v.iter().map(|l| format!("{l}\n")).collect()
    }

    /// Uma linha de mensagem da pessoa com ``type`` na frente, como o CLI grava (o ``json!``
    /// ordenaria as chaves e poria o ``type`` depois do base64 da imagem).
    fn linha_da_pessoa(conteudo: Value) -> String {
        format!("{{\"type\":\"user\",\"message\":{}}}", json!({"role": "user", "content": conteudo}))
    }

    #[test]
    fn imagem_colada_fica_com_a_primeira_mensagem() {
        // A imagem vem antes do texto na mesma linha, e empurra o texto para fora da cabeça.
        let tmp = tempfile::tempdir().unwrap();
        let arquivo = tmp.path().join("s.jsonl");
        let imagem = linha_da_pessoa(json!([
            {"type": "image", "source": {"data": "A".repeat(90_000)}},
            {"type": "text", "text": "[Imagem #1] primeira"},
        ]));
        let mut texto = format!("{imagem}\n");
        // O CLI grava o primeiro ``last-prompt`` tarde, às vezes já com a segunda mensagem.
        texto.push_str(&format!("{}\n", json!({"type": "user", "message": {"content": "segunda"}})));
        texto.push_str("{\"type\":\"last-prompt\",\"lastPrompt\":\"segunda\"}\n");
        for i in 0..2_000 {
            texto.push_str(&format!("{}\n", json!({"type": "assistant", "message": {"content": format!("resposta {i}")}})));
        }
        texto.push_str("{\"type\":\"last-prompt\",\"lastPrompt\":\"terceira\"}\n");
        fs::write(&arquivo, texto).unwrap();
        assert_eq!(ler_leve(&arquivo).unwrap().primeira_alem, None, "sem pedir, não lê além da cabeça");
        let leve = ler_leve_com(&arquivo, None, None, true).unwrap();
        assert_eq!(leve.primeira_alem.as_deref(), Some("[Imagem #1] primeira"));
        let info = interpretar("s", &leve, None).unwrap();
        assert_eq!(info.summary, "[Imagem #1] primeira");
        assert_eq!(crate::modelo::nome_da_sessao(&info), None);
        // A lista guarda a primeira mensagem e não relê o arquivo do começo depois.
        let pasta = tmp.path().join("projetos");
        let id = uid(1);
        fs::create_dir_all(pasta.join("p")).unwrap();
        fs::rename(&arquivo, pasta.join("p").join(format!("{id}.jsonl"))).unwrap();
        let mut lista = ListaSessoesEmCache::new(pasta.clone());
        assert_eq!(lista.listar(0)[0].summary, "[Imagem #1] primeira");
        assert_eq!(lista.primeiras.len(), 1);
    }

    #[test]
    fn cwd_depois_da_imagem_colada() {
        // Como o CLI grava: as primeiras linhas não têm ``cwd``, e a da primeira mensagem o põe
        // depois do base64. A cauda está noutra pasta (uma retomada errada ou um ``cd``), e não
        // pode servir de pasta da sessão.
        let tmp = tempfile::tempdir().unwrap();
        let pasta = tmp.path().join("projetos");
        fs::create_dir_all(pasta.join("p")).unwrap();
        let id = uid(1);
        let arquivo = pasta.join("p").join(format!("{id}.jsonl"));
        let mut texto = String::from("{\"type\":\"session-owner\",\"sessionId\":\"s\"}\n{\"type\":\"queue-operation\",\"operation\":\"enqueue\"}\n");
        let conteudo = json!([{"type": "image", "source": {"data": "A".repeat(100_000)}}, {"type": "text", "text": "analise"}]);
        texto.push_str(&format!("{{\"type\":\"user\",\"message\":{},\"cwd\":\"/proj/certo\"}}\n", json!({"role": "user", "content": conteudo})));
        for i in 0..2_000 {
            texto.push_str(&format!("{}\n", json!({"type": "assistant", "message": {"content": format!("resposta {i}")}, "cwd": "/home/pessoa"})));
        }
        texto.push_str("{\"type\":\"ai-title\",\"aiTitle\":\"Analise do bug\"}\n");
        fs::write(&arquivo, &texto).unwrap();
        assert_eq!(ler_leve(&arquivo).unwrap().cwd_alem.as_deref(), Some("/proj/certo"));
        assert_eq!(info_sessao(&pasta, &id, None).unwrap().cwd.as_deref(), Some("/proj/certo"));
        let mut lista = ListaSessoesEmCache::new(pasta.clone());
        assert_eq!(lista.listar(0)[0].cwd.as_deref(), Some("/proj/certo"));
        assert_eq!(lista.cwds.len(), 1);
        // Com o arquivo crescendo, a lista usa o ``cwd`` guardado em vez de procurá-lo de novo.
        lista.cwds.get_mut(&arquivo).unwrap().1 = "/do/cache".into();
        texto.push_str("{\"type\":\"last-prompt\",\"lastPrompt\":\"analise\"}\n");
        fs::write(&arquivo, &texto).unwrap();
        assert_eq!(lista.listar(0)[0].cwd.as_deref(), Some("/do/cache"));
        // A primeira mensagem ainda sendo gravada, sem ``cwd`` nenhum: fica sem pasta e sem cache.
        let cortada = texto.find("\"cwd\"").unwrap();
        fs::write(&arquivo, &texto[..cortada]).unwrap();
        assert_eq!(ler_leve(&arquivo).unwrap().cwd_alem, None);
        lista.listar(0);
        assert!(lista.cwds.is_empty());
        // Com ``cwd`` na cabeça, a procura não acontece.
        fs::write(&arquivo, format!("{}\n{texto}", json!({"type": "user", "message": {"content": "oi"}, "cwd": "/cabeca"}))).unwrap();
        let leve = ler_leve(&arquivo).unwrap();
        assert_eq!((leve.cwd_alem.as_deref(), interpretar("s", &leve, None).unwrap().cwd.as_deref()), (None, Some("/cabeca")));
    }

    #[test]
    fn comando_na_cabeca_fica_mesmo_com_print_depois() {
        let tmp = tempfile::tempdir().unwrap();
        let arquivo = tmp.path().join("s.jsonl");
        let comando = json!({"type": "user", "message": {"content": "<command-name>/model</command-name> <command-args>sonnet</command-args>"}});
        let imagem = linha_da_pessoa(json!([
            {"type": "image", "source": {"data": "A".repeat(90_000)}},
            {"type": "text", "text": "corrige o login"},
        ]));
        fs::write(&arquivo, format!("{comando}\n{imagem}\n")).unwrap();
        // A linha cortada não é a primeira da pessoa: o comando que abriu a sessão continua.
        let info = interpretar("s", &ler_leve_com(&arquivo, None, None, true).unwrap(), None).unwrap();
        assert_eq!(info.summary, "/model sonnet");
    }

    #[test]
    fn so_a_linha_cortada_e_lida_alem_da_cabeca() {
        let tmp = tempfile::tempdir().unwrap();
        let arquivo = tmp.path().join("s.jsonl");
        // Aviso do sistema antes do texto, na mesma linha da imagem: fica de fora.
        let imagem = linha_da_pessoa(json!([
            {"type": "image", "source": {"data": "A".repeat(90_000)}},
            {"type": "text", "text": "<system-reminder>sem pasta</system-reminder>"},
            {"type": "text", "text": "pedido real"},
        ]));
        fs::write(&arquivo, format!("{imagem}\n")).unwrap();
        assert_eq!(interpretar("s", &ler_leve_com(&arquivo, None, None, true).unwrap(), None).unwrap().summary, "pedido real");
        // Um comando com imagem na linha cortada também serve de nome.
        let card_com_imagem = linha_da_pessoa(json!([
            {"type": "image", "source": {"data": "A".repeat(90_000)}},
            {"type": "text", "text": "<command-name>/card</command-name> <command-args>LAUDIA-2</command-args>"},
        ]));
        fs::write(&arquivo, format!("{card_com_imagem}\n")).unwrap();
        assert_eq!(interpretar("s", &ler_leve_com(&arquivo, None, None, true).unwrap(), None).unwrap().summary, "/card LAUDIA-2");
        // A cabeça só tem o comando, e a resposta digitada bem depois não toma o lugar dele.
        let comando = json!({"type": "user", "message": {"content": "<command-name>/card</command-name> <command-args>LAUDIA-1</command-args>"}});
        let mut texto = format!("{comando}\n");
        for i in 0..2_000 {
            texto.push_str(&format!("{}\n", json!({"type": "assistant", "message": {"content": format!("resposta {i}")}})));
        }
        texto.push_str(&format!("{}\n", json!({"type": "user", "message": {"content": "sim"}})));
        fs::write(&arquivo, texto).unwrap();
        let leve = ler_leve_com(&arquivo, None, None, true).unwrap();
        assert!(!leve.busca_feita);
        assert_eq!(interpretar("s", &leve, None).unwrap().summary, "/card LAUDIA-1");
    }

    #[test]
    fn cadeia_segue_o_ultimo_ramo() {
        let c = jsonl(&[
            e("1", None, "user", json!("oi")),
            e("2", Some("1"), "assistant", json!([{"type": "text", "text": "a"}])),
            e("3", Some("1"), "assistant", json!([{"type": "text", "text": "b (refeito)"}])),
            json!({"type": "system", "uuid": "4", "parentUuid": "3"}),
            e("5", Some("4"), "user", json!("de novo")),
            json!({"type": "summary", "summary": "x"}),
            e("6", Some("5"), "user", json!("meta")),
        ]);
        let c = c + "linha quebrada\n";
        let m = mensagens_do_conteudo(&c, 0);
        assert_eq!(uuids(&m), vec!["1", "3", "5", "6"]);
        assert_eq!(uuids(&mensagens_do_conteudo(&c, 2)), vec!["5", "6"]);
        assert_eq!(m[0].message["content"], "oi");
    }

    #[test]
    fn recupera_ferramentas_em_paralelo() {
        let uso = |id: &str| json!([{"type": "tool_use", "id": id, "name": "Read", "input": {}}]);
        let res = |id: &str| json!([{"type": "tool_result", "tool_use_id": id, "content": "ok"}]);
        let mut a1 = e("a1", Some("u"), "assistant", uso("t1"));
        a1["message"]["id"] = json!("m1");
        a1["timestamp"] = json!("2026-01-01T00:00:01Z");
        let mut a2 = e("a2", Some("a1"), "assistant", uso("t2"));
        a2["message"]["id"] = json!("m1");
        a2["timestamp"] = json!("2026-01-01T00:00:02Z");
        let mut r1 = e("r1", Some("a1"), "user", res("t1"));
        r1["timestamp"] = json!("2026-01-01T00:00:03Z");
        let mut r2 = e("r2", Some("a2"), "user", res("t2"));
        r2["timestamp"] = json!("2026-01-01T00:00:04Z");
        let mut fim = e("f", Some("r1"), "assistant", json!([{"type": "text", "text": "pronto"}]));
        fim["message"]["id"] = json!("m2");
        let c = jsonl(&[e("u", None, "user", json!("lê dois")), a1, a2, r1, r2, fim]);
        // O caminho pelos pais é u → a1 → r1 → f; a2 e r2 voltam logo depois da a1.
        assert_eq!(uuids(&mensagens_do_conteudo(&c, 0)), vec!["u", "a1", "a2", "r2", "r1", "f"]);
    }

    #[test]
    fn mensagens_e_info_pelo_disco() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("projects");
        let obra = tmp.path().join("obra");
        fs::create_dir(&obra).unwrap();
        let canon = fs::canonicalize(&obra).unwrap().to_string_lossy().into_owned();
        let pasta = proj.join(sanitizar_caminho(&canon));
        fs::create_dir_all(&pasta).unwrap();
        let id = uid(5);
        fs::write(pasta.join(format!("{id}.jsonl")), jsonl(&[e("1", None, "user", json!("oi")), e("2", Some("1"), "assistant", json!([]))])).unwrap();
        let dir = obra.to_str().unwrap();
        assert_eq!(uuids(&mensagens_sessao(&proj, &id, Some(dir), 0)), vec!["1", "2"]);
        assert_eq!(uuids(&mensagens_sessao(&proj, &id, None, 1)), vec!["2"]);
        assert!(mensagens_sessao(&proj, "nao-e-uuid", None, 0).is_empty());
        let info = info_sessao(&proj, &id, Some(dir)).unwrap();
        assert_eq!((info.summary.as_str(), info.cwd.as_deref()), ("oi", Some(canon.as_str())));
        assert_eq!(info_sessao(&proj, &id, None).unwrap().cwd, None);
        assert!(info_sessao(&proj, &uid(6), None).is_none());
        let _ = SystemTime::now();
    }
}
