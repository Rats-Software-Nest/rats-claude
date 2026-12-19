//! Os environments, que dão nome e cor aos grupos da lista: os do app do Claude (desktop) e os
//! criados no próprio rtc.
//!
//! No app do Claude, um environment é uma pasta com nome, cor e configurações (modelo, esforço,
//! worktree), e a lateral agrupa as sessões por ele. O app guarda os environments em
//! ``~/.config/Claude/ccd-session-presets.json``, um por conta. O rtc só lê esse arquivo: o
//! formato é interno, e o app aberto grava o arquivo inteiro por cima e apagaria o que o rtc
//! pusesse. Por isso o environment criado no rtc fica num arquivo dele
//! (``~/.config/rats/claude/environments.json``), só com o nome, a cor e a pasta, e não
//! aparece no app do Claude. O arquivo é à parte, e não um campo do ``preferencias.json``: uma
//! janela de um rtc mais velho, ainda aberta, grava as preferências inteiras só com os campos
//! que conhece, e apagaria os environments.
//!
//! Cada sessão do app também guarda o environment de onde saiu (``envScopeId``), mas são centenas
//! de arquivos grandes, e em todas as sessões a pasta já fica dentro do projeto do environment.
//! Por isso o grupo vem pela pasta: um environment dá nome e cor ao grupo do projeto da pasta
//! dele. Assim as sessões abertas no próprio rtc, que não passam pelo app, entram no mesmo grupo.
//!
//! Do environment do app, o rtc também usa as configurações (``Configuracao``): a sessão nova
//! no projeto abre com o modelo e o esforço dele, e toda sessão do projeto ganha as pastas
//! extras dele. Ficam de fora o ``worktree``, porque a regra da pessoa é que toda sessão
//! trabalha num worktree próprio, e o ``fastMode``, porque o modo rápido é da trava de cobrança
//! e nunca liga por um environment (decisões da pessoa em 14/12/2026).
//!
//! O arquivo é interno do app e não tem documentação. Se ele não existe ou muda de formato, a
//! lista fica só com o agrupamento por projeto.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::modelo::ESFORCOS;
use crate::projetos::{self, TEMPORARIAS};

/// O que um environment do app do Claude configura nas sessões do projeto dele. O do rtc não
/// configura nada: as sessões dele seguem as preferências do rtc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Configuracao {
    /// O modelo da sessão nova (``claude-opus-5-5``…); ``default`` é o padrão do Claude Code.
    pub modelo: Option<String>,
    /// O esforço da sessão nova (``high``…).
    pub esforco: Option<String>,
    /// As pastas que o Claude Code acessa além da da sessão (``--add-dir``), só as absolutas.
    pub pastas_extras: Vec<String>,
}

/// Um environment local do app do Claude, ou um criado no rtc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    pub nome: String,
    /// O nome da cor no app (``orange``, ``green``…); vazio quando ele não diz.
    pub cor: String,
    pub cwd: String,
    pub criado_ms: i64,
    /// Criado no rtc (no ``environments.json`` dele), e não no app do Claude: só esse o rtc apaga.
    pub do_rtc: bool,
    pub config: Configuracao,
}

/// O nome e a cor que um environment dá ao grupo de um projeto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rotulo {
    pub nome: String,
    pub cor: String,
    /// A pasta do environment, para apagar o do rtc.
    pub cwd: String,
    pub do_rtc: bool,
    pub config: Configuracao,
}

/// As cores que o environment criado no rtc pode ter: os nomes que o app do Claude usa, que o
/// ``tema::cor_environment`` pinta nos matizes do tema, com o nome que a tela mostra.
pub const CORES: [(&str, &str); 9] = [
    ("orange", "laranja"),
    ("red", "vermelho"),
    ("yellow", "amarelo"),
    ("green", "verde"),
    ("cyan", "ciano"),
    ("blue", "azul"),
    ("purple", "roxo"),
    ("pink", "rosa"),
    ("gray", "cinza"),
];

/// O environment que a pessoa quer criar no rtc, com a ``pasta`` como ela digitou (``~/…``
/// vale): o nome sem espaços nas pontas, e a pasta inteira, sem atalho e sem ``/`` no fim, se
/// ela existe. O caminho fica como foi escrito, sem resolver os links: fora de um repositório,
/// o projeto é a própria pasta, e o grupo da lista vem da pasta das sessões, que também não os
/// resolve.
pub fn novo(nome: &str, cor: &str, pasta: &str, casa: &str, agora_ms: i64) -> Result<Environment, String> {
    let nome = nome.trim();
    if nome.is_empty() {
        return Err("o environment precisa de um nome".into());
    }
    let pasta = pasta.trim();
    if pasta.is_empty() {
        return Err("o environment precisa de uma pasta".into());
    }
    let cheio = crate::pastas::expandir(pasta, casa);
    if !cheio.starts_with('/') {
        return Err(format!("a pasta {pasta} não é um caminho inteiro (/… ou ~/…)"));
    }
    let cwd = normalizar(&cheio);
    let caminho = Path::new(&cwd);
    if !caminho.exists() {
        return Err(format!("a pasta {pasta} não existe"));
    }
    if !caminho.is_dir() {
        return Err(format!("{pasta} não é uma pasta"));
    }
    Ok(Environment { nome: nome.to_string(), cor: cor.to_string(), cwd, criado_ms: agora_ms, do_rtc: true, ..Default::default() })
}

/// O arquivo onde o app do Claude guarda os environments.
pub fn arquivo() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("Claude/ccd-session-presets.json"))
}

/// O caminho absoluto ``caminho`` sem ``.``, sem ``..`` e sem ``/`` repetida ou no fim, só pelo
/// texto: os links ficam como estão (veja ``novo``). Sem isso, ``~/../../tmp/x`` passaria pela
/// conferência das temporárias, que olha o começo do caminho, e ``/x/proj/.`` não casaria com a
/// pasta das sessões de ``/x/proj``.
fn normalizar(caminho: &str) -> String {
    use std::path::Component;
    let mut partes: Vec<&str> = vec![];
    for c in Path::new(caminho).components() {
        match c {
            Component::Normal(p) => partes.push(p.to_str().unwrap_or_default()),
            Component::ParentDir => {
                partes.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    format!("/{}", partes.join("/"))
}

/// O arquivo dos environments criados no rtc, na pasta ``config`` da conta
/// (``contas::Locais::config``).
pub fn arquivo_do_rtc(config: &Path) -> PathBuf {
    config.join("environments.json")
}

/// Os environments criados no rtc, do arquivo ``caminho``: só os com nome e pasta absoluta, cada
/// pasta uma vez só (a primeira). Nenhum quando o arquivo não existe ou não se entende.
pub fn ler_do_rtc(caminho: &Path) -> Vec<Environment> {
    let Ok(texto) = std::fs::read_to_string(caminho) else { return vec![] };
    let Ok(dados) = serde_json::from_str::<Value>(&texto) else { return vec![] };
    let Some(lista) = dados.get("environments").and_then(Value::as_array) else { return vec![] };
    let mut vistas = std::collections::HashSet::new();
    lista.iter().filter_map(do_rtc).filter(|e| vistas.insert(e.cwd.clone())).collect()
}

/// Um environment do arquivo do rtc, se este rtc o entende (nome e pasta absoluta).
fn do_rtc(e: &Value) -> Option<Environment> {
    let nome = e.get("nome").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty())?;
    let cwd = e.get("cwd").and_then(Value::as_str).filter(|c| c.starts_with('/'))?;
    let cor = e.get("cor").and_then(Value::as_str).unwrap_or("");
    let criado_ms = e.get("criado_ms").and_then(Value::as_i64).unwrap_or(i64::MAX);
    Some(Environment { nome: nome.to_string(), cor: cor.to_string(), cwd: cwd.to_string(), criado_ms, do_rtc: true, ..Default::default() })
}

/// Relê os environments do rtc, troca o que ``mudar`` troca e grava, com o arquivo travado do
/// começo ao fim, como as preferências (``preferencias::mudar``): duas janelas do rtc não
/// desfazem o environment uma da outra. Cada environment que fica guarda os campos que este rtc
/// não conhece (os de um rtc mais novo), as entradas que ele não entende ficam como estão, e um
/// arquivo que não se entende (editado à mão, com um erro) não é gravado por cima: a mudança
/// falha, e os environments dele ficam. Só sai a entrada repetida de uma pasta (a que não vale):
/// guardada, ela voltaria no lugar da primeira quando esta fosse apagada.
pub fn mudar_do_rtc(caminho: &Path, mudar: impl FnOnce(&mut Vec<Environment>)) -> std::io::Result<()> {
    crate::preferencias::travado(caminho, || {
        // O arquivo inteiro, para as chaves de cima que este rtc não conhece ficarem.
        let mut raiz = match std::fs::read_to_string(caminho) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
            Err(e) => return Err(e),
            Ok(texto) => match serde_json::from_str::<Value>(&texto).ok().filter(|d| d.get("environments").is_some_and(Value::is_array)) {
                Some(Value::Object(m)) => m,
                _ => {
                    let nome = caminho.display();
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("o {nome} não se entende; conserte ou apague o arquivo")));
                }
            },
        };
        let originais: Vec<Value> = raiz.get("environments").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut envs = ler_do_rtc(caminho);
        let antes = envs.clone();
        mudar(&mut envs);
        // Sem mudança (uma recusa, por exemplo), o arquivo fica como está.
        if envs == antes {
            return Ok(());
        }
        let estranhas = originais.iter().filter(|o| do_rtc(o).is_none()).cloned();
        let lista: Vec<Value> = envs
            .iter()
            .map(|e| {
                // Só entre as entradas que este rtc entende: uma estranha da mesma pasta fica à
                // parte, como está, e não empresta os campos dela.
                let original = originais.iter().find(|o| do_rtc(o).is_some() && o.get("cwd").and_then(Value::as_str) == Some(e.cwd.as_str()));
                let mut obj = original.and_then(Value::as_object).cloned().unwrap_or_default();
                for (chave, valor) in [("nome", json!(e.nome)), ("cor", json!(e.cor)), ("cwd", json!(e.cwd)), ("criado_ms", json!(e.criado_ms))] {
                    obj.insert(chave.to_string(), valor);
                }
                Value::Object(obj)
            })
            .chain(estranhas)
            .collect();
        raiz.insert("environments".into(), Value::Array(lista));
        crate::preferencias::gravar_de_uma_vez(caminho, &Value::Object(raiz))
    })
}

/// Cria no arquivo do rtc (``arquivo_rtc``) o environment ``env``, que ``novo`` conferiu, e
/// devolve o projeto da pasta dele. Recusa, com o motivo, a pasta temporária e o projeto que já
/// tem environment: do app do Claude (``arquivo_app``) ou do rtc, de qualquer janela, em
/// qualquer pasta do projeto (um worktree, por exemplo). O mais antigo é que daria nome ao grupo,
/// e o novo não apareceria. Roda o git (``projetos::projeto_de``), e por isso fora do laço da
/// tela. Os do rtc são conferidos com o arquivo travado, para outra janela não criar um no mesmo
/// projeto entre a conferência e a gravação; mas o projeto de cada um é resolvido antes da
/// trava, porque as outras janelas só esperam por ela um instante (``ESPERA_TRAVA``). Com ela
/// presa, o git só roda para a pasta que outra janela gravou depois dessa leitura.
pub fn criar_do_rtc(env: &Environment, arquivo_rtc: &Path, arquivo_app: Option<&Path>, raizes: &[PathBuf]) -> Result<String, String> {
    let projeto_de = |c: &str| projetos::projeto_de(c, raizes);
    let projeto = projeto_de(&env.cwd);
    if projeto == TEMPORARIAS {
        return Err("Uma pasta temporária não ganha environment: as sessões dela ficam no grupo das temporárias.".into());
    }
    // A raiz (``/``) não é de projeto nenhum: o grupo das sessões dela é o "sem pasta".
    if projeto.is_empty() {
        return Err(format!("A pasta {} não é de nenhum projeto: escolha a pasta de um projeto.", env.cwd));
    }
    let ja_tem = |e: &Environment| format!("O projeto {} já tem o environment {}.", projetos::nome_projeto(&projeto), e.nome);
    if let Some(e) = arquivo_app.map(ler).unwrap_or_default().iter().find(|e| projeto_de(&e.cwd) == projeto) {
        return Err(ja_tem(e));
    }
    let resolvidos: HashMap<String, String> = ler_do_rtc(arquivo_rtc).into_iter().map(|e| (projeto_de(&e.cwd), e.cwd)).map(|(projeto, cwd)| (cwd, projeto)).collect();
    let do_projeto = |e: &Environment| resolvidos.get(&e.cwd).cloned().unwrap_or_else(|| projeto_de(&e.cwd)) == projeto;
    let mut recusa = None;
    mudar_do_rtc(arquivo_rtc, |v| match v.iter().find(|e| e.cwd == env.cwd || do_projeto(e)) {
        Some(e) => recusa = Some(ja_tem(e)),
        None => v.push(env.clone()),
    })
    .map_err(|e| format!("não consegui guardar o environment: {e}"))?;
    recusa.map_or(Ok(projeto), Err)
}

/// Os environments locais de ``caminho``; nenhum quando o arquivo não existe ou não se entende.
pub fn ler(caminho: &Path) -> Vec<Environment> {
    std::fs::read_to_string(caminho).map(|t| interpretar(&t)).unwrap_or_default()
}

/// Os environments locais do texto do arquivo, de todas as contas, do mais antigo ao mais novo.
/// Os de SSH e de nuvem ficam de fora: as sessões deles não estão nesta máquina.
pub fn interpretar(texto: &str) -> Vec<Environment> {
    let Ok(raiz) = serde_json::from_str::<Value>(texto) else {
        return Vec::new();
    };
    let texto_de = |v: &Value, chave: &str| v.get(chave).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let mut v: Vec<Environment> = raiz
        .get("byAccount")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|contas| contas.values())
        .flat_map(|conta| {
            // O que o app usa quando o environment não diz: os padrões da conta.
            let padrao = conta.pointer("/builtIns/local/settings").cloned().unwrap_or(Value::Null);
            conta.get("presets").and_then(Value::as_array).into_iter().flatten().map(move |p| (p, padrao.clone()))
        })
        .filter_map(|(p, padrao)| {
            let alvo = p.get("target")?;
            if alvo.get("kind").and_then(Value::as_str) != Some("local") {
                return None;
            }
            let cwd = texto_de(alvo, "cwd").trim_end_matches('/').to_string();
            let nome = texto_de(p, "name");
            if nome.is_empty() || !cwd.starts_with('/') {
                return None;
            }
            let criado_ms = p.get("createdAt").and_then(Value::as_i64).unwrap_or(i64::MAX);
            let config = configuracao(alvo, p.get("settings").unwrap_or(&Value::Null), &padrao);
            Some(Environment { nome, cor: texto_de(p, "color"), cwd, criado_ms, do_rtc: false, config })
        })
        .collect();
    v.sort_by_key(|e| e.criado_ms);
    v
}

/// A configuração de um environment do app: cada campo de ``settings`` e, sem ele, o de
/// ``padrao`` (os ``builtIns`` da conta), como o app faz com o environment sem configurações.
/// O ``worktree`` e o ``fastMode`` não entram (veja o começo do módulo). O arquivo não tem
/// documentação, e o que vai para o ``claude`` passa pelo mesmo filtro das preferências: o
/// esforço só entre os que o rtc conhece, e o modelo ``default`` é o padrão (nenhum).
fn configuracao(alvo: &Value, settings: &Value, padrao: &Value) -> Configuracao {
    let campo = |chave: &str, vale: &dyn Fn(&str) -> bool| {
        let texto = |v: &Value| v.get(chave).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty() && vale(t)).map(str::to_string);
        texto(settings).or_else(|| texto(padrao))
    };
    // O ``default`` fica: é uma escolha, a do modelo padrão do Claude Code (o app não manda
    // ``--model``), e não falta de valor. Um valor começando com ``-`` viraria uma opção do
    // ``claude``.
    let modelo = campo("modelId", &|m| !m.starts_with('-'));
    let esforco = campo("effort", &|e| ESFORCOS.contains(&e));
    let mut pastas_extras: Vec<String> = vec![];
    for p in alvo.get("additionalFolders").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        let p = p.trim().trim_end_matches('/');
        // Um valor começando com ``-`` viraria uma opção do ``claude``: só os absolutos entram.
        if p.starts_with('/') && !pastas_extras.iter().any(|x| x == p) {
            pastas_extras.push(p.to_string());
        }
    }
    Configuracao { modelo, esforco, pastas_extras }
}

/// O rótulo do grupo de cada projeto: ``projeto_de`` diz o projeto da pasta de cada environment.
/// Quando dois environments caem no mesmo projeto, vale o mais antigo, venha ele do app do Claude
/// ou do rtc, para o nome do grupo não trocar sozinho. A configuração é a do mais antigo do app:
/// o do rtc não tem uma, e não esconde a do app. Um environment numa pasta temporária não muda o
/// grupo das temporárias.
pub fn rotulos(envs: &[Environment], mut projeto_de: impl FnMut(&str) -> String) -> HashMap<String, Rotulo> {
    let mut envs: Vec<&Environment> = envs.iter().collect();
    // Estável: no mesmo instante, fica a ordem de quem chamou (os do app do Claude primeiro).
    envs.sort_by_key(|e| e.criado_ms);
    let mut m: HashMap<String, Rotulo> = HashMap::new();
    // Os grupos de nome do rtc que já pegaram a configuração do mais antigo do app (pela pasta
    // do do rtc, que é a do rótulo).
    let mut configurado = std::collections::HashSet::new();
    for e in envs {
        let projeto = projeto_de(&e.cwd);
        if projeto.is_empty() || projeto == TEMPORARIAS {
            continue;
        }
        let r = m.entry(projeto).or_insert_with(|| Rotulo { nome: e.nome.clone(), cor: e.cor.clone(), cwd: e.cwd.clone(), do_rtc: e.do_rtc, config: e.config.clone() });
        if !e.do_rtc && r.do_rtc && !configurado.contains(&r.cwd) {
            r.config = e.config.clone();
            configurado.insert(r.cwd.clone());
        }
    }
    m
}

#[cfg(test)]
mod testes {
    use super::*;

    const ARQUIVO: &str = r#"{
      "byAccount": {
        "conta-a": {
          "presets": [
            {"id": "2", "name": "RTC sonnet", "color": "green", "createdAt": 20,
             "target": {"kind": "local", "cwd": "/home/x/Projects/rtc"}, "settings": {}},
            {"id": "1", "name": "RTC", "color": "orange", "createdAt": 10,
             "target": {"kind": "local", "cwd": "/home/x/Projects/rtc/"}, "settings": {"modelId": "m"}},
            {"id": "3", "name": "Devbox", "color": "red", "createdAt": 5, "target": {"kind": "ssh", "host": "devbox"}},
            {"id": "4", "name": "", "color": "red", "createdAt": 6, "target": {"kind": "local", "cwd": "/a"}},
            {"id": "5", "name": "Sem pasta", "createdAt": 7, "target": {"kind": "local"}}
          ],
          "builtIns": {"local": {"settings": {}}}
        },
        "conta-b": {"presets": [{"name": "Server", "target": {"kind": "local", "cwd": "/srv/app"}}]}
      }
    }"#;

    #[test]
    fn le_so_os_locais_com_nome_e_pasta() {
        let v = interpretar(ARQUIVO);
        let nomes: Vec<&str> = v.iter().map(|e| e.nome.as_str()).collect();
        assert_eq!(nomes, ["RTC", "RTC sonnet", "Server"]);
        let config = Configuracao { modelo: Some("m".into()), ..Default::default() };
        assert_eq!(v[0], Environment { nome: "RTC".into(), cor: "orange".into(), cwd: "/home/x/Projects/rtc".into(), criado_ms: 10, do_rtc: false, config });
        assert_eq!(v[2].cor, "");
    }

    #[test]
    fn configuracao_vem_do_environment_e_o_que_falta_dos_padroes_da_conta() {
        let arquivo = r#"{"byAccount": {
          "conta-a": {
            "presets": [
              {"name": "Completo", "createdAt": 1, "target": {"kind": "local", "cwd": "/a",
               "additionalFolders": ["/a-front/", "rel", "-x", "/a-front", " /b "]},
               "settings": {"modelId": "claude-haiku-5-5", "effort": "medium", "fastMode": true, "worktree": true}},
              {"name": "Meio", "createdAt": 2, "target": {"kind": "local", "cwd": "/m"}, "settings": {"modelId": "sonnet", "effort": ""}},
              {"name": "Estranho", "createdAt": 5, "target": {"kind": "local", "cwd": "/e"}, "settings": {"modelId": "default", "effort": "AUTO"}},
              {"name": "Opcao", "createdAt": 6, "target": {"kind": "local", "cwd": "/o"}, "settings": {"modelId": "--fast", "effort": "max"}},
              {"name": "Sem settings", "createdAt": 3, "target": {"kind": "local", "cwd": "/s"}}
            ],
            "builtIns": {"local": {"settings": {"modelId": "claude-opus-5-5", "effort": "high", "fastMode": true}}}
          },
          "conta-b": {"presets": [{"name": "Sem padrao", "createdAt": 4, "target": {"kind": "local", "cwd": "/n"}}]}
        }}"#;
        let v = interpretar(arquivo);
        let config = |modelo: Option<&str>, esforco: Option<&str>, extras: &[&str]| Configuracao {
            modelo: modelo.map(str::to_string),
            esforco: esforco.map(str::to_string),
            pastas_extras: extras.iter().map(|p| p.to_string()).collect(),
        };
        // O ``fastMode`` e o ``worktree`` não entram; as pastas extras são só as absolutas, uma vez.
        assert_eq!(v[0].config, config(Some("claude-haiku-5-5"), Some("medium"), &["/a-front", "/b"]));
        // O campo que falta (ou vem vazio) sai dos padrões da conta dele.
        assert_eq!(v[1].config, config(Some("sonnet"), Some("high"), &[]));
        assert_eq!(v[2].config, config(Some("claude-opus-5-5"), Some("high"), &[]));
        assert_eq!(v[3].config, Configuracao::default());
        // O esforço que o rtc não conhece dá lugar ao padrão da conta, como nas preferências; o
        // modelo ``default`` é o padrão do Claude Code, e não o da conta.
        assert_eq!(v[4].config, config(Some("default"), Some("high"), &[]));
        assert_eq!(v[5].config, config(Some("claude-opus-5-5"), Some("max"), &[]));
        // O rótulo leva a configuração do environment que dá nome ao grupo.
        let mut m = rotulos(&v, |c| c.to_string());
        assert_eq!(m["/a"].config, v[0].config);
        // Um do rtc mais antigo dá o nome, mas a configuração continua a do mais antigo do app.
        let do_rtc = Environment { nome: "Do rtc".into(), cwd: "/a".into(), criado_ms: 0, do_rtc: true, ..Default::default() };
        let mais_novo = Environment { nome: "Outro".into(), cwd: "/a".into(), criado_ms: 99, ..v[1].clone() };
        let todos: Vec<Environment> = v.iter().cloned().chain([do_rtc, mais_novo]).collect();
        m = rotulos(&todos, |c| c.to_string());
        assert_eq!((m["/a"].nome.as_str(), m["/a"].do_rtc, &m["/a"].config), ("Do rtc", true, &v[0].config));
    }

    #[test]
    fn o_mais_antigo_da_nome_ao_projeto() {
        let v = interpretar(ARQUIVO);
        // O worktree ``rtc-12`` é do ``rtc``; o ``/srv/app`` fica temporário.
        let m = rotulos(&v, |c| if c == "/srv/app" { TEMPORARIAS.to_string() } else { c.trim_end_matches("-12").to_string() });
        assert_eq!(m.len(), 1);
        assert_eq!(m["/home/x/Projects/rtc"], Rotulo { nome: "RTC".into(), cor: "orange".into(), cwd: "/home/x/Projects/rtc".into(), do_rtc: false, config: v[0].config.clone() });
    }

    #[test]
    fn os_do_rtc_entram_e_o_mais_antigo_ganha() {
        let mut v = interpretar(ARQUIVO);
        let rtc = |nome: &str, cwd: &str, criado_ms| Environment { nome: nome.into(), cor: "green".into(), cwd: cwd.into(), criado_ms, do_rtc: true, ..Default::default() };
        // Depois dos do app, e fora de ordem: o ``rotulos`` ordena tudo junto.
        v.push(rtc("Novo", "/home/x/Projects/lr", 30));
        v.push(rtc("Antigo", "/home/x/Projects/rtc", 1));
        let m = rotulos(&v, |c| c.to_string());
        assert_eq!(m["/home/x/Projects/lr"], Rotulo { nome: "Novo".into(), cor: "green".into(), cwd: "/home/x/Projects/lr".into(), do_rtc: true, ..Default::default() });
        assert_eq!(m["/home/x/Projects/rtc"].nome, "Antigo");
        assert!(m["/home/x/Projects/rtc"].do_rtc);
    }

    #[test]
    fn os_do_rtc_gravam_e_toleram_arquivo_estragado_e_pasta_repetida() {
        let d = tempfile::tempdir().unwrap();
        let arq = d.path().join("beck").join("environments.json");
        assert!(ler_do_rtc(&arq).is_empty());
        let rtc = Environment { nome: "RTC".into(), cor: "orange".into(), cwd: "/x/rtc".into(), criado_ms: 3, do_rtc: true, ..Default::default() };
        mudar_do_rtc(&arq, |v| v.push(rtc.clone())).unwrap();
        mudar_do_rtc(&arq, |v| v.push(Environment { nome: "LR".into(), cwd: "/x/lr".into(), ..rtc.clone() })).unwrap();
        assert_eq!(ler_do_rtc(&arq).iter().map(|e| e.nome.as_str()).collect::<Vec<_>>(), ["RTC", "LR"]);
        assert_eq!(std::fs::read_dir(arq.parent().unwrap()).unwrap().count(), 2, "só o arquivo e a trava");
        mudar_do_rtc(&arq, |v| v.retain(|e| e.cwd != "/x/rtc")).unwrap();
        assert_eq!(ler_do_rtc(&arq).iter().map(|e| e.nome.as_str()).collect::<Vec<_>>(), ["LR"]);
        // Saem os sem nome e os sem pasta absoluta; a pasta repetida fica com o primeiro.
        std::fs::write(
            &arq,
            r#"{"environments": [{"nome": " RTC ", "cor": "orange", "cwd": "/x/rtc", "criado_ms": 3}, {"nome": "", "cwd": "/x/a"}, {"nome": "Sem pasta"}, {"nome": "Rel", "cwd": "rel"}, 7, {"nome": "Outro", "cwd": "/x/rtc"}, {"nome": "LR", "cwd": "/x/lr"}]}"#,
        )
        .unwrap();
        let lr = Environment { nome: "LR".into(), cor: "".into(), cwd: "/x/lr".into(), criado_ms: i64::MAX, do_rtc: true, ..Default::default() };
        assert_eq!(ler_do_rtc(&arq), vec![rtc.clone(), lr]);
        for estragado in ["", "não é json", "[1]", r#"{"environments": {"nome": "RTC"}}"#] {
            std::fs::write(&arq, estragado).unwrap();
            assert!(ler_do_rtc(&arq).is_empty(), "{estragado}");
            // O arquivo que não se entende não é gravado por cima.
            assert_eq!(mudar_do_rtc(&arq, |v| v.clear()).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
            assert_eq!(std::fs::read_to_string(&arq).unwrap(), estragado);
        }
        // Os campos que este rtc não conhece ficam no environment que fica, e as entradas que ele
        // não entende ficam como estão; a pasta repetida sai.
        std::fs::write(
            &arq,
            r#"{"environments": [{"nome": "RTC", "cwd": "/x/rtc", "modelo": "opus"}, {"nome": "LR", "cwd": "/x/lr"}, {"rotulo": "outro formato", "pasta": "/y"}, {"nome": "Repetido", "cwd": "/x/rtc"}]}"#,
        )
        .unwrap();
        mudar_do_rtc(&arq, |v| v.retain(|e| e.nome == "RTC")).unwrap();
        let dados: Value = serde_json::from_str(&std::fs::read_to_string(&arq).unwrap()).unwrap();
        let lista = dados["environments"].as_array().unwrap();
        assert_eq!(lista.len(), 2, "{lista:?}");
        assert_eq!(lista[0]["modelo"], "opus");
        assert_eq!(lista[1]["rotulo"], "outro formato");
        // As chaves de cima que este rtc não conhece também ficam; sem mudança, nada é gravado.
        std::fs::write(&arq, r#"{"versao": 2, "environments": [{"nome": "RTC", "cwd": "/x/rtc"}]}"#).unwrap();
        mudar_do_rtc(&arq, |v| v.push(Environment { nome: "LR".into(), cwd: "/x/lr".into(), ..rtc.clone() })).unwrap();
        let dados: Value = serde_json::from_str(&std::fs::read_to_string(&arq).unwrap()).unwrap();
        assert_eq!((dados["versao"].clone(), dados["environments"].as_array().unwrap().len()), (json!(2), 2));
        let texto = r#"{"environments": [ {"nome": "RTC", "cwd": "/x/rtc"} ]}"#;
        std::fs::write(&arq, texto).unwrap();
        mudar_do_rtc(&arq, |_| {}).unwrap();
        assert_eq!(std::fs::read_to_string(&arq).unwrap(), texto);
    }

    #[test]
    fn criar_do_rtc_recusa_projeto_que_ja_tem_environment() {
        let d = tempfile::tempdir().unwrap();
        let raiz = d.path().to_string_lossy().into_owned();
        for p in ["rtc", "rtc-12", "lr", "srv", "tmp/x"] {
            std::fs::create_dir_all(d.path().join(p)).unwrap();
        }
        let (rtc_arq, app_arq) = (d.path().join("environments.json"), d.path().join("presets.json"));
        let env = |nome: &str, pasta: &str| novo(nome, "green", &format!("{raiz}/{pasta}"), "", 5).unwrap();
        let raizes = vec![d.path().join("tmp")];
        // O primeiro do projeto entra.
        assert_eq!(criar_do_rtc(&env("RTC", "rtc"), &rtc_arq, Some(&app_arq), &raizes), Ok(format!("{raiz}/rtc")));
        // O worktree (pelo nome, fora do git) é do mesmo projeto: recusa, por outra janela que
        // ainda não viu o primeiro.
        assert_eq!(criar_do_rtc(&env("WT", "rtc-12"), &rtc_arq, Some(&app_arq), &raizes), Err("O projeto rtc já tem o environment RTC.".into()));
        // O do app do Claude também conta.
        let presets = json!({"byAccount": {"c": {"presets": [{"name": "Do App", "createdAt": 1, "target": {"kind": "local", "cwd": format!("{raiz}/srv")}}]}}});
        std::fs::write(&app_arq, presets.to_string()).unwrap();
        assert_eq!(criar_do_rtc(&env("Srv", "srv"), &rtc_arq, Some(&app_arq), &raizes), Err("O projeto srv já tem o environment Do App.".into()));
        // A pasta temporária e a raiz não ganham.
        assert!(criar_do_rtc(&env("T", "tmp/x"), &rtc_arq, Some(&app_arq), &raizes).unwrap_err().contains("temporária"));
        let raiz_env = novo("R", "green", "/", "", 5).unwrap();
        assert_eq!(criar_do_rtc(&raiz_env, &rtc_arq, Some(&app_arq), &raizes), Err("A pasta / não é de nenhum projeto: escolha a pasta de um projeto.".into()));
        assert_eq!(criar_do_rtc(&env("LR", "lr"), &rtc_arq, None, &raizes), Ok(format!("{raiz}/lr")));
        assert_eq!(ler_do_rtc(&rtc_arq).iter().map(|e| e.nome.as_str()).collect::<Vec<_>>(), ["RTC", "LR"]);
    }

    #[test]
    fn novo_confere_nome_e_pasta() {
        let d = tempfile::tempdir().unwrap();
        let casa = d.path().to_string_lossy().into_owned();
        std::fs::create_dir(d.path().join("proj")).unwrap();
        let pasta = format!("{casa}/proj");
        let e = novo("  Proj  ", "blue", "~/proj/", &casa, 7).unwrap();
        assert_eq!(e, Environment { nome: "Proj".into(), cor: "blue".into(), cwd: pasta.clone(), criado_ms: 7, do_rtc: true, ..Default::default() });
        assert_eq!(novo("P", "blue", &format!("{pasta}//"), &casa, 7).unwrap().cwd, pasta);
        assert_eq!(novo("P", "blue", "/", &casa, 7).unwrap().cwd, "/");
        // O ``.`` e o ``..`` saem pelo texto.
        assert_eq!(novo("P", "blue", &format!("{pasta}/./"), &casa, 7).unwrap().cwd, pasta);
        assert_eq!(novo("P", "blue", "~/proj/../proj", &casa, 7).unwrap().cwd, pasta);
        assert_eq!(normalizar("/a/../../b//c/."), "/b/c");
        // O link fica como foi escrito: fora do git, o grupo da lista é a pasta das sessões.
        std::os::unix::fs::symlink(d.path().join("proj"), d.path().join("atalho")).unwrap();
        assert_eq!(novo("P", "blue", "~/atalho", &casa, 7).unwrap().cwd, format!("{casa}/atalho"));
        assert_eq!(novo(" ", "blue", "~/proj", &casa, 7).unwrap_err(), "o environment precisa de um nome");
        assert_eq!(novo("P", "blue", " ", &casa, 7).unwrap_err(), "o environment precisa de uma pasta");
        assert_eq!(novo("P", "blue", "~/nada", &casa, 7).unwrap_err(), "a pasta ~/nada não existe");
        assert_eq!(novo("P", "blue", "proj", &casa, 7).unwrap_err(), "a pasta proj não é um caminho inteiro (/… ou ~/…)");
        std::fs::write(d.path().join("arquivo"), "").unwrap();
        assert_eq!(novo("P", "blue", "~/arquivo", &casa, 7).unwrap_err(), "~/arquivo não é uma pasta");
    }

    #[test]
    fn arquivo_estranho_nao_tem_environment() {
        assert!(interpretar("").is_empty());
        assert!(interpretar("[1, 2]").is_empty());
        assert!(interpretar(r#"{"byAccount": {"a": {"presets": {"x": 1}}}}"#).is_empty());
        assert!(ler(Path::new("/nao/existe/ccd-session-presets.json")).is_empty());
    }
}
