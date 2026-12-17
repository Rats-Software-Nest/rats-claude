//! Os temas que o seletor do ``F9`` oferece e o tema escolhido.
//!
//! Os temas do rtc ficam no código (``crate::tema``), conferidos pelos testes. Os da pessoa ficam
//! na pasta ``~/.config/rats/claude/temas/``, um arquivo JSON por tema, e o seletor relê a pasta toda vez
//! que abre: um tema novo ou editado aparece sem recompilar e sem reabrir o rtc. O nome do
//! arquivo, sem o ``.json``, é o que vai no ``--fosforo``.
//!
//! Um arquivo pode herdar de um tema do rtc e trocar só algumas cores:
//!
//! ```json
//! { "nome": "Papel com erro vinho", "herda": "eink-papel", "cores": { "erro": "#7A3040" } }
//! ```
//!
//! Um arquivo com o nome de um tema do rtc (``orbital.json``, por exemplo) toma o lugar dele, na
//! mesma posição da lista: assim a pessoa ajusta um tema do rtc sem recompilar, herdando dele
//! mesmo (``"herda": "orbital"``) e trocando só o que quer. Com defeito, o arquivo não toma o
//! lugar de nada, e vale o tema do rtc.
//!
//! Sem ``herda``, ele dá todas as cores da ``Paleta``. Os ``matizes`` (as cores das marcas dos
//! environments e do terminal embutido) são opcionais: sem eles, e sem herdar, o terminal fica de
//! uma cor só, como nos fósforos. Um arquivo com defeito (JSON quebrado, cor que não é
//! ``#RRGGBB``, papel desconhecido ou faltando) não derruba nada: o seletor o mostra com o motivo.
//!
//! O tema escolhido fica em ``~/.config/rats/claude/tema.json``, e não nas preferências da conta: a tela
//! de contas já abre com ele, antes de haver conta, e um tema não tem nada de uma conta. Ficar
//! fora das preferências também o protege de um rtc mais velho, que as grava só com os campos que
//! conhece.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ratatui::style::Color;
use serde_json::{Map, Value, json};

use crate::tema::{Matizes, ORDEM_FOSFORO, Paleta, matizes, nome_fosforo, paleta};

/// Um tema que o seletor oferece.
#[derive(Clone, Debug, PartialEq)]
pub struct Tema {
    /// O nome no ``--fosforo``: o do tema do rtc, ou o do arquivo sem o ``.json``.
    pub id: String,
    /// O nome que o seletor mostra.
    pub nome: String,
    pub paleta: Paleta,
    pub matizes: Option<Matizes>,
    /// O arquivo de onde o tema veio; ``None`` nos do rtc.
    pub arquivo: Option<PathBuf>,
}

/// Um arquivo da pasta que não virou tema, e por quê.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defeito {
    pub arquivo: PathBuf,
    pub motivo: String,
}

/// O que o seletor mostra: os temas do rtc, os da pasta e os arquivos com defeito.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lista {
    pub temas: Vec<Tema>,
    pub defeitos: Vec<Defeito>,
}

/// A pasta dos temas da pessoa, dentro do ``~/.config/rats/claude`` (o da conta global, que vale para
/// todas as contas).
pub fn pasta(config: &Path) -> PathBuf {
    config.join("temas")
}

/// O arquivo com o tema escolhido no seletor.
pub fn arquivo_escolhido(config: &Path) -> PathBuf {
    config.join("tema.json")
}

/// Um tema do rtc pelo nome.
pub fn do_rtc(id: &str) -> Option<Tema> {
    let id = ORDEM_FOSFORO.iter().find(|f| **f == id)?;
    Some(Tema { id: id.to_string(), nome: nome_fosforo(id).to_string(), paleta: paleta(id), matizes: matizes(id), arquivo: None })
}

/// Os temas do rtc, na ordem do ``F9``, e depois os da pasta, em ordem de nome. O arquivo com o
/// nome de um tema do rtc fica no lugar dele. Uma pasta que não existe é uma pasta vazia.
pub fn listar(pasta: &Path) -> Lista {
    let mut lista = Lista { temas: ORDEM_FOSFORO.iter().filter_map(|f| do_rtc(f)).collect(), defeitos: vec![] };
    let mut arquivos: Vec<PathBuf> = fs::read_dir(pasta)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "json")).collect())
        .unwrap_or_default();
    arquivos.sort();
    for arquivo in arquivos {
        match ler(&arquivo) {
            Ok(t) => match lista.temas.iter().position(|d| d.id == t.id) {
                Some(i) => lista.temas[i] = t,
                None => lista.temas.push(t),
            },
            Err(motivo) => lista.defeitos.push(Defeito { arquivo, motivo }),
        }
    }
    lista
}

/// O tema de nome ``id``: o arquivo ``<id>.json`` da pasta, se ele estiver bom, ou o do rtc.
pub fn achar(id: &str, pasta: &Path) -> Option<Tema> {
    let do_arquivo = if nome_valido(id) { ler(&pasta.join(format!("{id}.json"))).ok() } else { None };
    do_arquivo.or_else(|| do_rtc(id))
}

/// Letras, números, ``-`` e ``_``: o nome vira o de um arquivo, e nunca o de uma pasta acima.
fn nome_valido(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// Os papéis da ``Paleta`` pelo nome que eles têm no arquivo, que é o do código.
macro_rules! papeis {
    ($($campo:ident),* $(,)?) => {
        /// Todos os papéis da ``Paleta``: o arquivo sem ``herda`` dá a cor de cada um.
        pub const PAPEIS: &[&str] = &[$(stringify!($campo)),*];

        fn papel<'a>(p: &'a mut Paleta, nome: &str) -> Option<&'a mut Color> {
            match nome {
                $(stringify!($campo) => Some(&mut p.$campo),)*
                _ => None,
            }
        }
    };
}

papeis!(
    fg,
    brilho,
    apagado,
    fundo,
    superficie,
    superficie2,
    linha,
    selecao,
    trilho,
    escuro,
    sucesso,
    erro,
    aviso,
    info,
    acento,
    andamento,
    mais,
    menos,
    negrito,
    italico,
    link,
    citacao,
    marcador,
    sintaxe_chave,
    sintaxe_cadeia,
    sintaxe_numero,
    sintaxe_comentario,
    sintaxe_funcao,
    sintaxe_tipo,
);

macro_rules! nomes_matizes {
    ($($campo:ident),* $(,)?) => {
        /// Os matizes, pelo nome que eles têm no arquivo.
        pub const MATIZES: &[&str] = &[$(stringify!($campo)),*];

        fn matiz<'a>(m: &'a mut Matizes, nome: &str) -> Option<&'a mut Color> {
            match nome {
                $(stringify!($campo) => Some(&mut m.$campo),)*
                _ => None,
            }
        }
    };
}

nomes_matizes!(vermelho, laranja, amarelo, verde, azul, ciano, rosa, roxo, cinza);

/// ``#RRGGBB``, em maiúsculas ou minúsculas.
fn cor(texto: &str) -> Option<Color> {
    let hex = texto.strip_prefix('#').filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// As cores de um objeto do arquivo (``cores`` ou ``matizes``) sobre ``alvo``; volta os nomes que
/// vieram.
fn aplicar<T>(obj: &Map<String, Value>, secao: &str, alvo: &mut T, campo: for<'a> fn(&'a mut T, &str) -> Option<&'a mut Color>) -> Result<Vec<String>, String> {
    let mut vieram = vec![];
    for (nome, valor) in obj {
        let c = valor.as_str().and_then(cor).ok_or_else(|| format!("{secao}.{nome}: a cor tem de ser #RRGGBB"))?;
        *campo(alvo, nome).ok_or_else(|| format!("{secao}: papel desconhecido: {nome}"))? = c;
        vieram.push(nome.clone());
    }
    Ok(vieram)
}

/// Lê um arquivo de tema. O erro é o motivo, numa frase curta, para o seletor mostrar.
pub fn ler(arquivo: &Path) -> Result<Tema, String> {
    let id = arquivo.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if !nome_valido(&id) {
        return Err("o nome do arquivo só pode ter letras, números, - e _".into());
    }
    let texto = fs::read_to_string(arquivo).map_err(|e| format!("não consegui ler: {e}"))?;
    let dados: Value = serde_json::from_str(&texto).map_err(|e| format!("JSON inválido: {e}"))?;
    let obj = dados.as_object().ok_or("o arquivo tem de ser um objeto JSON")?;
    if let Some(k) = obj.keys().find(|k| !["nome", "herda", "cores", "matizes"].contains(&k.as_str())) {
        return Err(format!("campo desconhecido: {k}"));
    }
    let nome = match obj.get("nome") {
        // O que toma o lugar de um tema do rtc fica com o nome dele.
        None => do_rtc(&id).map(|t| t.nome).unwrap_or_else(|| id.clone()),
        Some(v) => v.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("nome: tem de ser um texto")?.to_string(),
    };
    let base = match obj.get("herda") {
        None => None,
        Some(v) => {
            let h = v.as_str().ok_or("herda: tem de ser o nome de um tema do rtc")?;
            Some(do_rtc(h).ok_or_else(|| format!("herda: {h} não é um tema do rtc"))?)
        }
    };
    let secao = |nome: &str| -> Result<Map<String, Value>, String> {
        match obj.get(nome) {
            None => Ok(Map::new()),
            Some(Value::Object(m)) => Ok(m.clone()),
            Some(_) => Err(format!("{nome}: tem de ser um objeto")),
        }
    };
    let (cores, cores_matizes) = (secao("cores")?, secao("matizes")?);

    let mut p = base.as_ref().map(|b| b.paleta).unwrap_or_else(|| paleta("rats-original"));
    let vieram = aplicar(&cores, "cores", &mut p, papel)?;
    // A ``selecao`` veio depois dos outros papéis: sem ela, a linha em foco acompanha a ``linha``
    // do arquivo, como antes, a não ser que o tema herdado já tenha uma seleção própria (a do
    // ``orbital`` ou a do ``eink-dracula``, de linhas claras para o texto por cima).
    let veio = |n: &str| vieram.iter().any(|v| v == n);
    let selecao_propria = base.as_ref().is_some_and(|b| b.paleta.selecao != b.paleta.linha);
    if !veio("selecao") && (base.is_none() || veio("linha") && !selecao_propria) {
        p.selecao = p.linha;
    }
    if base.is_none() {
        let faltam: Vec<&str> = PAPEIS.iter().copied().filter(|n| *n != "selecao" && !vieram.iter().any(|v| v == n)).collect();
        if !faltam.is_empty() {
            return Err(format!("sem herda, faltam cores: {}", faltam.join(", ")));
        }
    }
    let mut m = base.as_ref().and_then(|b| b.matizes);
    if !cores_matizes.is_empty() {
        let herdados = m.is_some();
        let mut novos = m.unwrap_or(crate::tema::matizes("rats-original").expect("o rats Original tem matizes"));
        let vieram = aplicar(&cores_matizes, "matizes", &mut novos, matiz)?;
        if !herdados {
            let faltam: Vec<&str> = MATIZES.iter().copied().filter(|n| !vieram.iter().any(|v| v == n)).collect();
            if !faltam.is_empty() {
                return Err(format!("sem matizes herdados, faltam matizes: {}", faltam.join(", ")));
            }
        }
        m = Some(novos);
    }
    if p.fg == p.fundo {
        return Err("o texto (fg) e o fundo têm a mesma cor".into());
    }
    Ok(Tema { id, nome, paleta: p, matizes: m, arquivo: Some(arquivo.to_path_buf()) })
}

/// O tema escolhido no seletor, se algum foi guardado.
pub fn ler_escolhido(arquivo: &Path) -> Option<String> {
    let dados: Value = serde_json::from_str(&fs::read_to_string(arquivo).ok()?).ok()?;
    dados.get("tema").and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Guarda o tema escolhido. O arquivo é trocado de uma vez (um temporário renomeado), para um
/// rtc que abre no meio da gravação não ler um arquivo pela metade.
pub fn gravar_escolhido(arquivo: &Path, id: &str) -> io::Result<()> {
    if let Some(pasta) = arquivo.parent() {
        fs::create_dir_all(pasta)?;
    }
    let temporario = arquivo.with_extension(format!("json.{}", std::process::id()));
    let gravado = fs::write(&temporario, format!("{}\n", json!({ "tema": id }))).and_then(|()| fs::rename(&temporario, arquivo));
    if gravado.is_err() {
        let _ = fs::remove_file(&temporario);
    }
    gravado
}

#[cfg(test)]
mod testes {
    use super::*;

    fn escrever(pasta: &Path, nome: &str, texto: &str) {
        fs::create_dir_all(pasta).unwrap();
        fs::write(pasta.join(nome), texto).unwrap();
    }

    #[test]
    fn os_do_rtc_vem_primeiro_e_os_da_pasta_em_ordem() {
        let dir = tempfile::tempdir().unwrap();
        let pasta = pasta(dir.path());
        assert_eq!(listar(&pasta).temas.len(), ORDEM_FOSFORO.len());
        escrever(&pasta, "zeta.json", r##"{"herda": "eink-papel"}"##);
        escrever(&pasta, "alfa.json", r##"{"nome": "Alfa", "herda": "dracula", "cores": {"erro": "#AA0000"}}"##);
        escrever(&pasta, "leia-me.txt", "não é tema");
        let l = listar(&pasta);
        assert_eq!(l.temas[0].id, "rats-original");
        let ids: Vec<&str> = l.temas[ORDEM_FOSFORO.len()..].iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["alfa", "zeta"]);
        assert!(l.defeitos.is_empty());
        let alfa = &l.temas[ORDEM_FOSFORO.len()];
        assert_eq!((alfa.nome.as_str(), alfa.paleta.erro), ("Alfa", Color::Rgb(0xAA, 0, 0)));
        assert_eq!(alfa.paleta.fundo, paleta("dracula").fundo);
        assert_eq!(alfa.matizes, matizes("dracula"));
        assert_eq!(l.temas[ORDEM_FOSFORO.len() + 1].nome, "zeta");
        assert_eq!(achar("alfa", &pasta).unwrap().paleta.erro, Color::Rgb(0xAA, 0, 0));
        // Com ``herda``, a ``linha`` sem ``selecao`` leva a linha em foco junto, como antes; no
        // orbital, que tem seleção própria, ela fica.
        escrever(&pasta, "linha.json", r##"{"herda": "dracula", "cores": {"linha": "#AA5500"}}"##);
        assert_eq!(achar("linha", &pasta).unwrap().paleta.selecao, Color::Rgb(0xAA, 0x55, 0));
        escrever(&pasta, "linha.json", r##"{"herda": "orbital", "cores": {"linha": "#AA5500"}}"##);
        assert_eq!(achar("linha", &pasta).unwrap().paleta.selecao, paleta("orbital").selecao);
        assert_eq!(achar("eink-papel", &pasta).unwrap().nome, "E-ink papel");
        assert_eq!(achar("nao-existe", &pasta), None);
        assert_eq!(achar("../fora", &pasta), None);
    }

    /// Sem ``herda``, todas as cores; os matizes são opcionais, mas vêm todos ou nenhum.
    #[test]
    fn sem_herda_pede_todas_as_cores() {
        let dir = tempfile::tempdir().unwrap();
        let cores: Map<String, Value> = PAPEIS.iter().enumerate().map(|(i, n)| (n.to_string(), json!(format!("#{:06X}", i + 1)))).collect();
        let arquivo = dir.path().join("proprio.json");
        fs::write(&arquivo, json!({ "cores": cores }).to_string()).unwrap();
        let t = ler(&arquivo).unwrap();
        assert_eq!((t.paleta.fg, t.paleta.sintaxe_tipo, t.matizes), (Color::Rgb(0, 0, 1), Color::Rgb(0, 0, 29), None));

        let mut sem_selecao = cores.clone();
        sem_selecao.remove("selecao");
        fs::write(&arquivo, json!({ "cores": sem_selecao }).to_string()).unwrap();
        let t = ler(&arquivo).unwrap();
        assert_eq!(t.paleta.selecao, t.paleta.linha);

        let mut poucas = cores.clone();
        poucas.remove("linha");
        fs::write(&arquivo, json!({ "cores": poucas }).to_string()).unwrap();
        assert_eq!(ler(&arquivo).unwrap_err(), "sem herda, faltam cores: linha");

        fs::write(&arquivo, json!({ "cores": cores, "matizes": { "vermelho": "#FF0000" } }).to_string()).unwrap();
        assert!(ler(&arquivo).unwrap_err().starts_with("sem matizes herdados, faltam matizes: laranja"));
    }

    #[test]
    fn arquivo_com_defeito_diz_o_motivo() {
        let dir = tempfile::tempdir().unwrap();
        let pasta = pasta(dir.path());
        let casos = [
            ("quebrado.json", "{", "JSON inválido"),
            ("lista.json", "[]", "o arquivo tem de ser um objeto JSON"),
            ("campo.json", r#"{"herda": "dracula", "core": {}}"#, "campo desconhecido: core"),
            ("herda.json", r#"{"herda": "solarized"}"#, "herda: solarized não é um tema do rtc"),
            ("cor.json", r#"{"herda": "dracula", "cores": {"erro": "vermelho"}}"#, "cores.erro: a cor tem de ser #RRGGBB"),
            ("papel.json", r##"{"herda": "dracula", "cores": {"perigo": "#FF0000"}}"##, "cores: papel desconhecido: perigo"),
            ("igual.json", r##"{"herda": "dracula", "cores": {"fg": "#282A36"}}"##, "o texto (fg) e o fundo têm a mesma cor"),
            ("com espaço.json", r#"{"herda": "gruvbox"}"#, "o nome do arquivo só pode ter letras, números, - e _"),
        ];
        for (nome, texto, _) in casos {
            escrever(&pasta, nome, texto);
        }
        let l = listar(&pasta);
        assert_eq!(l.temas.len(), ORDEM_FOSFORO.len());
        for (nome, _, motivo) in casos {
            let d = l.defeitos.iter().find(|d| d.arquivo.ends_with(nome)).unwrap();
            assert!(d.motivo.starts_with(motivo), "{nome}: {}", d.motivo);
        }
    }

    /// O arquivo com o nome de um tema do rtc toma o lugar dele, na mesma posição; com defeito,
    /// vale o do rtc.
    #[test]
    fn arquivo_toma_o_lugar_do_tema_do_rtc() {
        let dir = tempfile::tempdir().unwrap();
        let pasta = pasta(dir.path());
        escrever(&pasta, "orbital.json", r##"{"herda": "orbital", "cores": {"linha": "#9A9E9F"}}"##);
        let l = listar(&pasta);
        assert_eq!(l.temas.len(), ORDEM_FOSFORO.len());
        let i = ORDEM_FOSFORO.iter().position(|f| *f == "orbital").unwrap();
        let t = &l.temas[i];
        assert_eq!((t.id.as_str(), t.nome.as_str(), t.paleta.linha), ("orbital", "Orbital", Color::Rgb(0x9A, 0x9E, 0x9F)));
        assert_eq!(t.paleta.fundo, paleta("orbital").fundo);
        assert!(t.arquivo.is_some());
        assert_eq!(achar("orbital", &pasta).unwrap().paleta.linha, Color::Rgb(0x9A, 0x9E, 0x9F));
        // Um tema do rtc pode virar outro inteiro, com nome próprio.
        escrever(&pasta, "dracula.json", r#"{"nome": "Meu Dracula", "herda": "gruvbox"}"#);
        let d = achar("dracula", &pasta).unwrap();
        assert_eq!((d.nome.as_str(), d.paleta), ("Meu Dracula", paleta("gruvbox")));
        assert_eq!(listar(&pasta).temas[1].nome, "Meu Dracula");
        // Com defeito, vale o do rtc, e o defeito aparece.
        escrever(&pasta, "orbital.json", "{");
        let l = listar(&pasta);
        assert_eq!((l.temas[i].arquivo.as_ref(), l.temas[i].paleta), (None, paleta("orbital")));
        assert!(l.defeitos.iter().any(|d| d.arquivo.ends_with("orbital.json")));
        assert_eq!(achar("orbital", &pasta).unwrap().arquivo, None);
    }

    #[test]
    fn guarda_e_le_o_escolhido() {
        let dir = tempfile::tempdir().unwrap();
        let arquivo = arquivo_escolhido(&dir.path().join("config"));
        assert_eq!(ler_escolhido(&arquivo), None);
        gravar_escolhido(&arquivo, "eink-gruvbox").unwrap();
        assert_eq!(ler_escolhido(&arquivo).as_deref(), Some("eink-gruvbox"));
        gravar_escolhido(&arquivo, "meu").unwrap();
        assert_eq!(ler_escolhido(&arquivo).as_deref(), Some("meu"));
        assert_eq!(fs::read_dir(arquivo.parent().unwrap()).unwrap().count(), 1);
        // A gravação que falha (aqui, o lugar do arquivo é uma pasta) não deixa o temporário.
        fs::remove_file(&arquivo).unwrap();
        fs::create_dir(&arquivo).unwrap();
        assert!(gravar_escolhido(&arquivo, "outro").is_err());
        assert_eq!(fs::read_dir(arquivo.parent().unwrap()).unwrap().count(), 1);
    }
}
