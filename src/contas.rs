//! As contas do rtc: cada uma é um Claude Code com login, conversas, memória e histórico só
//! dela, para contextos que não podem se misturar (clientes diferentes, por exemplo).
//!
//! A conta ``global`` é o Claude Code da máquina como sempre foi: o ``~/.claude`` e o
//! ``~/.claude.json``, com o ``CLAUDE_CONFIG_DIR`` fora do ambiente. Apontar a variável para o
//! ``~/.claude`` não daria no mesmo: o Claude Code passaria a ler o ``~/.claude/.claude.json``, e
//! não o ``~/.claude.json``. As outras ficam em ``~/.config/rats/claude/contas/<nome>/``, que vai como
//! ``CLAUDE_CONFIG_DIR`` para todo ``claude`` da conta, e o que o rtc guarda de cada uma (as
//! preferências, o histórico do prompt, os environments) fica dentro dela, em ``rtc/``, e o cache
//! em ``~/.cache/rats/claude/contas/<nome>/``. Nada passa de uma conta para outra: só o que é do rtc e
//! não fala do trabalho (a paleta, as opções da linha de comando) vale para todas.
//!
//! A separação é dentro do rtc, e não uma proteção: as contas são do mesmo usuário do Linux, e
//! qualquer programa dele lê as pastas de todas.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

/// O nome da conta do Claude Code da máquina (o ``~/.claude``).
pub const GLOBAL: &str = "global";

/// O tamanho máximo do nome de uma conta, em caracteres.
pub const MAX_NOME: usize = 32;

/// O que a conta nova traz da global quando a pessoa pede: o código que roda (skills, comandos,
/// agentes, plugins, hooks e scripts), os temas e o ``settings.json``. Ficam de fora o login, as
/// conversas, a memória, o histórico, o ``CLAUDE.md`` e o ``settings.local.json``, com as
/// permissões. É cópia, e não link: uma conta que muda um hook não muda o código das outras.
pub const COPIADOS_DA_GLOBAL: [&str; 7] = ["skills", "commands", "agents", "plugins", "themes", "hooks", "scripts"];

/// As variáveis com credencial que o ``claude`` lê do ambiente e que passam por cima do login da
/// pasta dele. Elas valem para a máquina, e não para uma conta: as contas que não são a global as
/// tiram do ambiente de todo ``claude`` delas, para usar só o login próprio.
pub const CREDENCIAIS_DO_AMBIENTE: [&str; 3] = ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

/// As chaves do ``settings.json`` que são do login da global, e que a cópia não traz: o
/// environment do Claude na nuvem (``remote``), o programa que dá a chave de API e o login
/// forçado numa organização ou num método.
const SETTINGS_DA_CONTA: [&str; 4] = ["remote", "apiKeyHelper", "forceLoginOrgUUID", "forceLoginMethod"];

/// As pastas de onde saem as das contas: a pessoal e as do rtc (``locais``).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub casa: PathBuf,
    /// ``~/.config/rats/claude``.
    pub config: PathBuf,
    /// ``~/.local/state/rats/claude``.
    pub estado: PathBuf,
    /// ``~/.cache/rats/claude``, quando há onde guardar cache.
    pub cache: Option<PathBuf>,
}

impl Base {
    pub fn do_sistema() -> Base {
        Base {
            casa: crate::historico::casa(),
            config: crate::locais::pasta_config(),
            estado: crate::locais::pasta_estado(),
            cache: crate::locais::pasta_cache(),
        }
    }

    /// ``~/.config/rats/claude/contas``.
    pub fn raiz(&self) -> PathBuf {
        self.config.join("contas")
    }

    /// O ``~/.claude`` da conta global.
    pub fn claude_global(&self) -> PathBuf {
        self.casa.join(".claude")
    }
}

/// As pastas de uma conta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locais {
    /// A pasta do Claude Code da conta (as sessões em ``projects/``, o registro em ``sessions/``
    /// e o ``history.jsonl``).
    pub claude: PathBuf,
    /// O ``CLAUDE_CONFIG_DIR`` dos ``claude`` da conta. ``None`` na global, que tira a variável
    /// do ambiente, caso ela venha herdada.
    pub variavel: Option<PathBuf>,
    /// Onde ficam as preferências e os environments do rtc.
    pub config: PathBuf,
    /// Onde fica o histórico do prompt do rtc.
    pub estado: PathBuf,
    pub cache: Option<PathBuf>,
    /// Os environments do app do Claude (desktop) dão nome e cor aos grupos. Só na global: o
    /// app do Claude usa o ``~/.claude``.
    pub environments_do_app: bool,
}

pub fn e_global(nome: &str) -> bool {
    nome == GLOBAL
}

/// As pastas da conta ``nome``.
pub fn locais(nome: &str, base: &Base) -> Locais {
    if e_global(nome) {
        return Locais {
            claude: base.claude_global(),
            variavel: None,
            config: base.config.clone(),
            estado: base.estado.clone(),
            cache: base.cache.clone(),
            environments_do_app: true,
        };
    }
    let pasta = base.raiz().join(nome);
    Locais {
        claude: pasta.clone(),
        variavel: Some(pasta.clone()),
        config: pasta.join("rtc"),
        estado: pasta.join("rtc"),
        cache: base.cache.as_ref().map(|c| c.join("contas").join(nome)),
        environments_do_app: false,
    }
}

/// O nome tem a forma de um nome de conta: de 1 a ``MAX_NOME`` letras, números, ``-``, ``_`` ou
/// ``.``, sem começar por ``.`` nem por ``-``. Assim ele é sempre uma pasta só, nunca escondida,
/// e não vira opção de um comando.
fn forma_valida(nome: &str) -> bool {
    let n = nome.chars().count();
    (1..=MAX_NOME).contains(&n)
        && !nome.starts_with(['.', '-'])
        && nome.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// As contas, a global primeiro e as outras em ordem alfabética. Uma pasta em ``contas/`` com
/// nome fora da forma (a temporária de uma criação, por exemplo) não é conta.
pub fn listar(base: &Base) -> Vec<String> {
    let mut outras: Vec<String> = fs::read_dir(base.raiz())
        .into_iter()
        .flatten()
        .flatten()
        // ``fs::metadata`` segue o link: a pasta da conta pode morar em outro disco.
        .filter(|e| fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| forma_valida(n) && !n.eq_ignore_ascii_case(GLOBAL))
        .collect();
    outras.sort_by_key(|n| n.to_lowercase());
    std::iter::once(GLOBAL.to_string()).chain(outras).collect()
}

/// Confere o nome de uma conta nova, com o motivo da recusa. Duas contas não diferem só nas
/// maiúsculas: na lista, elas se confundiriam.
pub fn validar_nome(nome: &str, existentes: &[String]) -> Result<(), String> {
    if nome.is_empty() {
        return Err("Escreva o nome da conta.".into());
    }
    if nome.chars().count() > MAX_NOME {
        return Err(format!("O nome tem mais de {MAX_NOME} caracteres."));
    }
    if !forma_valida(nome) {
        return Err("O nome só leva letras, números, - _ e . (e não começa por . nem por -).".into());
    }
    if existentes.iter().any(|e| e.to_lowercase() == nome.to_lowercase()) {
        return Err(format!("Já existe a conta {nome}."));
    }
    Ok(())
}

/// Cria a conta ``nome``, vazia ou, com ``copiar``, com o que a global tem em
/// ``COPIADOS_DA_GLOBAL`` e o ``settings.json``. Ela nasce numa pasta temporária, que vira a da
/// conta de uma vez só no fim: uma criação que para no meio não deixa conta pela metade, e a
/// temporária que um rtc fechado no meio deixou sai na próxima criação do mesmo nome. As pastas
/// ficam só para a pessoa (0700), porque vão guardar o login.
pub fn criar(base: &Base, nome: &str, copiar: bool) -> Result<PathBuf, String> {
    validar_nome(nome, &listar(base))?;
    let raiz = base.raiz();
    criar_pasta_privada(&raiz).map_err(|e| format!("não consegui criar {}: {e}", raiz.display()))?;
    let destino = raiz.join(nome);
    let prefixo = format!(".criando-{nome}-");
    for e in fs::read_dir(&raiz).into_iter().flatten().flatten() {
        let largada = e.file_name().to_str().and_then(|n| n.strip_prefix(&prefixo)).and_then(|pid| pid.parse::<i32>().ok());
        if largada.is_some_and(|pid| !crate::registro::processo_vivo(pid)) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
    let temporaria = raiz.join(format!("{prefixo}{}", std::process::id()));
    let _ = fs::remove_dir_all(&temporaria);
    let resultado = (|| {
        criar_pasta_privada(&temporaria)?;
        if copiar {
            copiar_da_global(&base.claude_global(), &temporaria, &destino, &base.casa)?;
        }
        renomear_sem_trocar(&temporaria, &destino).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => io::Error::new(e.kind(), format!("já existe a conta {nome}")),
            _ => e,
        })
    })();
    if resultado.is_err() {
        let _ = fs::remove_dir_all(&temporaria);
    }
    resultado.map_err(|e| format!("não consegui criar a conta {nome}: {e}"))?;
    // O cache de uma conta apagada com o mesmo nome (o catálogo de comandos, as imagens) não é da
    // conta nova.
    if let Some(cache) = locais(nome, base).cache {
        let _ = fs::remove_dir_all(cache);
    }
    Ok(destino)
}

/// Põe ``de`` em ``para`` de uma vez só, e recusa (``AlreadyExists``) quando ``para`` existe: de
/// duas janelas criando a mesma conta juntas, só uma passa, e um rtc fechado no meio não deixa
/// uma conta vazia. É o ``renameat2`` com ``RENAME_NOREPLACE``; no sistema de arquivos que não o
/// tem, o nome é reservado com ``create_dir`` antes do ``rename``.
fn renomear_sem_trocar(de: &Path, para: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    let (de_c, para_c) = (c(de)?, c(para)?);
    // SAFETY: os dois caminhos são ``CString`` vivas até o fim da chamada.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, de_c.as_ptr(), libc::AT_FDCWD, para_c.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        return Ok(());
    }
    let erro = io::Error::last_os_error();
    if !matches!(erro.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
        return Err(erro);
    }
    fs::create_dir(para)?;
    fs::rename(de, para).inspect_err(|_| {
        let _ = fs::remove_dir(para);
    })
}

fn criar_pasta_privada(pasta: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if pasta.is_dir() {
        return fs::set_permissions(pasta, fs::Permissions::from_mode(0o700));
    }
    fs::DirBuilder::new().recursive(true).mode(0o700).create(pasta)
}

/// Copia da ``global`` para ``para`` o que a conta nova traz. Os caminhos que apontam para
/// dentro do que veio, no ``settings.json`` (o ``$HOME/.claude/hooks/…`` de um hook) e nos JSON
/// dos plugins (onde cada um está instalado), passam a apontar para a ``final``, a pasta que a
/// conta vai ter: sem isso, a conta nova rodaria os hooks e os plugins da global. O que o
/// ``settings.json`` tem do login da global (``SETTINGS_DA_CONTA`` e as credenciais do ``env``)
/// não vem, nem os ``synced/`` dos plugins, também da conta.
///
/// Um item que é link na global (um ``plugins`` que mora num repositório de dotfiles) vem como
/// a pasta para onde ele aponta: copiado como link, a conta mudaria os arquivos da global, e a
/// reescrita dos caminhos gravaria neles.
fn copiar_da_global(global: &Path, para: &Path, final_: &Path, casa: &Path) -> io::Result<()> {
    let synced = fs::canonicalize(global.join("plugins/synced")).unwrap_or_else(|_| global.join("plugins/synced"));
    // Um link para uma pasta que tem dentro a pasta pessoal ou a própria cópia (``~/.config``,
    // ``~``) copiaria a cópia nela mesma, ou a casa inteira: ele fica como link.
    let limites: Vec<PathBuf> = [para, casa].iter().filter_map(|p| fs::canonicalize(p).ok()).collect();
    // E o link para o que não vem (o próprio ``~/.claude``, o ``CLAUDE.md``, o login, as
    // conversas) ou para outra conta fica de fora: nem cópia, nem link.
    let global_canonica = fs::canonicalize(global).unwrap_or_else(|_| global.to_path_buf());
    let copiadas: Vec<PathBuf> = COPIADOS_DA_GLOBAL.iter().filter_map(|i| fs::canonicalize(global.join(i)).ok()).collect();
    let outras_contas = para.parent().and_then(|p| fs::canonicalize(p).ok());
    let proibido = |alvo: &Path| {
        (alvo.starts_with(&global_canonica) && !copiadas.iter().any(|c| alvo.starts_with(c)))
            || outras_contas.as_ref().is_some_and(|r| alvo.starts_with(r))
    };
    for item in COPIADOS_DA_GLOBAL {
        // O link quebrado não tem o que copiar; o que funciona vem como a pasta para onde aponta.
        let Ok(de) = fs::canonicalize(global.join(item)) else { continue };
        if !de.is_dir() {
            continue;
        }
        let regras = Regras {
            fica_link: &|alvo: &Path| limites.iter().any(|l| l.starts_with(alvo)),
            proibido: &proibido,
            pular: &|p: &Path| p.ends_with("synced") && fs::canonicalize(p).is_ok_and(|c| c == synced),
        };
        copiar_arvore(&de, &para.join(item), &regras)?;
    }
    let trocar = |texto: &str| trocar_caminhos(texto, global, final_, casa);
    let settings = global.join("settings.json");
    // O ``settings.json`` que não se entende não vem: não daria para tirar dele o que é da conta.
    let settings = fs::read_to_string(&settings).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    if let Some(Value::Object(mut obj)) = settings {
        for chave in SETTINGS_DA_CONTA {
            obj.remove(chave);
        }
        if let Some(Value::Object(env)) = obj.get_mut("env") {
            for v in CREDENCIAIS_DO_AMBIENTE {
                env.remove(v);
            }
        }
        let texto = serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default() + "\n";
        fs::write(para.join("settings.json"), trocar(&texto))?;
    }
    if let Ok(entradas) = fs::read_dir(para.join("plugins")) {
        for e in entradas.flatten() {
            let caminho = e.path();
            if caminho.extension().is_some_and(|x| x == "json") && e.file_type().is_ok_and(|t| t.is_file()) {
                let texto = fs::read_to_string(&caminho)?;
                let novo = trocar(&texto);
                if novo != texto {
                    fs::write(&caminho, novo)?;
                }
            }
        }
    }
    Ok(())
}

/// Troca em ``texto`` os caminhos das pastas copiadas da ``global`` pelos mesmos dentro de
/// ``final_``, na mesma forma: o absoluto (e o canônico, com a pasta pessoal num link) continua
/// absoluto, e o com ``~``, ``$HOME`` ou ``${HOME}`` continua relativo à pasta pessoal. A forma
/// importa nas regras de permissão do Claude Code, onde ``~/x`` é da pasta pessoal e ``/x`` é
/// relativo ao projeto. O que aponta para fora das pastas copiadas (o script da linha de status
/// na raiz do ``~/.claude``) continua na global, onde existe.
fn trocar_caminhos(texto: &str, global: &Path, final_: &Path, casa: &Path) -> String {
    let absoluto = final_.display().to_string();
    let mut pares = vec![(global.display().to_string(), absoluto.clone())];
    if let Some(canonico) = fs::canonicalize(global).ok().filter(|c| c != global) {
        pares.push((canonico.display().to_string(), absoluto.clone()));
    }
    if global == casa.join(".claude") {
        let relativo = final_.strip_prefix(casa).ok().map(|r| r.display().to_string());
        for forma in ["~", "$HOME", "${HOME}"] {
            let novo = relativo.as_ref().map(|r| format!("{forma}/{r}")).unwrap_or_else(|| absoluto.clone());
            pares.push((format!("{forma}/.claude"), novo));
        }
    }
    let mut texto = texto.to_string();
    for (de, para) in &pares {
        for item in COPIADOS_DA_GLOBAL {
            texto = trocar_pasta(&texto, &format!("{de}/{item}"), &format!("{para}/{item}"));
        }
    }
    texto
}

/// Troca ``de`` por ``para`` onde ``de`` é o caminho inteiro: começando o texto ou depois de algo
/// que não faz parte de um caminho (aspas, espaço, ``(``), e terminando o texto ou antes de algo
/// que não continua o nome (``/``, aspas, espaço). O ``~/.claude/hooks.velho`` e o
/// ``/mnt/copia/home/u/.claude/hooks`` ficam como estão.
fn trocar_pasta(texto: &str, de: &str, para: &str) -> String {
    let mut saida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(i) = resto.find(de) {
        let depois = &resto[i + de.len()..];
        let continua = depois.chars().next().is_some_and(|c| c.is_alphanumeric() || "-_.".contains(c));
        let dentro = saida.chars().chain(resto[..i].chars()).last().is_some_and(|c| c.is_alphanumeric() || "/._-~$".contains(c));
        saida.push_str(&resto[..i]);
        saida.push_str(if continua || dentro { de } else { para });
        resto = depois;
    }
    saida.push_str(resto);
    saida
}

/// Copia a árvore ``raiz`` (um caminho canônico, sem links) para ``para``, sem deixar na cópia
/// nenhum link para fora dela: o link para dentro da ``raiz`` (o ``.bin`` de um ``node_modules``)
/// vira um link relativo para o mesmo lugar da cópia, e o que aponta para fora (um hook que mora
/// num repositório de dotfiles, ou no próprio ``~/.claude``) vem como o arquivo ou a pasta para
/// onde ele aponta. Assim a conta nova não muda os arquivos da global. Ficam de fora o link
/// quebrado, o que ``pular`` aponta e o que não é pasta nem arquivo (um socket, por exemplo).
/// O que o ``copiar_arvore`` faz com os links para fora e com o que não copia (veja
/// ``copiar_da_global``).
struct Regras<'a> {
    /// O alvo do link fica como link, sem cópia.
    fica_link: &'a dyn Fn(&Path) -> bool,
    /// O alvo do link fica de fora: nem cópia, nem link.
    proibido: &'a dyn Fn(&Path) -> bool,
    /// O caminho da árvore fica de fora.
    pular: &'a dyn Fn(&Path) -> bool,
}

fn copiar_arvore(raiz: &Path, para: &Path, regras: &Regras) -> io::Result<()> {
    let mut visitadas = std::collections::HashSet::from([raiz.to_path_buf()]);
    copiar_no(raiz, raiz, para, &mut visitadas, regras)
}

/// Um nó do ``copiar_arvore``. As ``visitadas`` são as pastas de fora em que um link do caminho
/// até ``de`` entrou: um link que volta para uma delas (um ciclo) não entra de novo.
fn copiar_no(raiz: &Path, de: &Path, para: &Path, visitadas: &mut std::collections::HashSet<PathBuf>, regras: &Regras) -> io::Result<()> {
    if (regras.pular)(de) {
        return Ok(());
    }
    let tipo = fs::symlink_metadata(de)?.file_type();
    if tipo.is_symlink() {
        let Ok(alvo) = fs::canonicalize(de) else { return Ok(()) };
        let pai = de.parent().and_then(|p| p.strip_prefix(raiz).ok());
        if let (Some(pai), Ok(dentro)) = (pai, alvo.strip_prefix(raiz)) {
            let mut relativo: PathBuf = pai.components().map(|_| "..").collect();
            relativo.push(dentro);
            if relativo.as_os_str().is_empty() {
                relativo.push(".");
            }
            return std::os::unix::fs::symlink(relativo, para);
        }
        if (regras.proibido)(&alvo) {
            return Ok(());
        }
        if alvo.is_dir() {
            if (regras.fica_link)(&alvo) {
                return std::os::unix::fs::symlink(&alvo, para);
            }
            if !visitadas.insert(alvo.clone()) {
                return Ok(());
            }
            let copia = copiar_no(raiz, &alvo, para, visitadas, regras);
            // Só as pastas do caminho até aqui contam: outro link para a mesma pasta, ao lado
            // deste, é cópia de novo, e não ciclo.
            visitadas.remove(&alvo);
            return copia;
        }
        if alvo.is_file() {
            fs::copy(&alvo, para)?;
        }
        return Ok(());
    }
    if tipo.is_dir() {
        fs::create_dir_all(para)?;
        for e in fs::read_dir(de)? {
            let e = e?;
            copiar_no(raiz, &e.path(), &para.join(e.file_name()), visitadas, regras)?;
        }
    } else if tipo.is_file() {
        fs::copy(de, para)?;
    }
    Ok(())
}

/// O login de uma conta, como o ``claude auth status --json`` diz.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub logado: bool,
    pub email: Option<String>,
    /// O plano da assinatura (``max``, ``pro``…), quando o login é pelo claude.ai.
    pub plano: Option<String>,
}

/// Lê a saída do ``claude auth status --json``. ``None`` quando ela não se entende.
pub fn ler_status(saida: &str) -> Option<Status> {
    let v: Value = serde_json::from_str(saida.trim()).ok()?;
    let logado = v.get("loggedIn")?.as_bool()?;
    let texto = |campo: &str| v.get(campo).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    Some(Status { logado, email: texto("email"), plano: texto("subscriptionType") })
}

/// Quanto o ``claude auth status`` pode demorar.
const PRAZO_STATUS: Duration = Duration::from_secs(15);

/// Pergunta ao ``executavel`` (o ``claude``) o login da conta de ``locais``. Ele só lê o que
/// está no disco, sem abrir sessão nem mandar mensagem. ``None`` quando ele não roda, demora
/// demais ou responde o que não se entende.
pub fn pedir_status(executavel: &str, locais: &Locais) -> Option<Status> {
    let variavel = locais.variavel.as_deref().map(Path::as_os_str);
    let mut ambiente = vec![("CLAUDE_CONFIG_DIR", variavel), ("CLAUDECODE", None)];
    if variavel.is_some() {
        ambiente.extend(CREDENCIAIS_DO_AMBIENTE.map(|v| (v, None)));
    }
    let saida = crate::processo::rodar_com_prazo_e_ambiente(executavel, &["auth", "status", "--json"], &ambiente, PRAZO_STATUS)?;
    ler_status(&String::from_utf8_lossy(&saida.stdout))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn base(raiz: &Path) -> Base {
        Base {
            casa: raiz.join("casa"),
            config: raiz.join("casa/.config/rats/claude"),
            estado: raiz.join("casa/.local/state/rats/claude"),
            cache: Some(raiz.join("casa/.cache/rats/claude")),
        }
    }

    fn escrever(caminho: &Path, texto: &str) {
        fs::create_dir_all(caminho.parent().unwrap()).unwrap();
        fs::write(caminho, texto).unwrap();
    }

    #[test]
    fn a_global_usa_as_pastas_de_sempre_sem_a_variavel() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let l = locais(GLOBAL, &b);
        assert_eq!(l.claude, b.casa.join(".claude"));
        assert_eq!(l.variavel, None);
        assert_eq!((l.config, l.estado, l.cache), (b.config.clone(), b.estado.clone(), b.cache.clone()));
        assert!(l.environments_do_app);
    }

    #[test]
    fn as_outras_guardam_tudo_na_pasta_delas() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let l = locais("cliente-a", &b);
        let pasta = b.config.join("contas/cliente-a");
        assert_eq!(l.claude, pasta);
        assert_eq!(l.variavel, Some(pasta.clone()));
        assert_eq!(l.config, pasta.join("rtc"));
        assert_eq!(l.estado, pasta.join("rtc"));
        assert_eq!(l.cache, Some(b.cache.unwrap().join("contas/cliente-a")));
        assert!(!l.environments_do_app);
    }

    #[test]
    fn lista_a_global_primeiro_e_so_pastas_com_nome_de_conta() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        assert_eq!(listar(&b), vec![GLOBAL]);
        for n in ["zeta", "Alfa", ".criando-beta-12", "Global", "-x"] {
            fs::create_dir_all(b.raiz().join(n)).unwrap();
        }
        escrever(&b.raiz().join("arquivo"), "");
        assert_eq!(listar(&b), vec![GLOBAL, "Alfa", "zeta"]);
    }

    #[test]
    fn valida_o_nome() {
        let existentes = vec![GLOBAL.to_string(), "cliente".to_string()];
        assert!(validar_nome("cliente-b", &existentes).is_ok());
        assert!(validar_nome("ação_2.0", &existentes).is_ok());
        for ruim in ["", "com espaço", "a/b", ".escondida", "-opcao", "GLOBAL", "Cliente", &"x".repeat(MAX_NOME + 1)] {
            assert!(validar_nome(ruim, &existentes).is_err(), "{ruim:?} passou");
        }
    }

    #[test]
    fn cria_a_conta_vazia_e_so_para_a_pessoa() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        escrever(&b.claude_global().join("skills/card/SKILL.md"), "skill");
        let pasta = criar(&b, "cliente", false).unwrap();
        assert_eq!(pasta, b.raiz().join("cliente"));
        assert_eq!(fs::read_dir(&pasta).unwrap().count(), 0);
        assert_eq!(fs::metadata(&pasta).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(b.raiz()).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(listar(&b), vec![GLOBAL, "cliente"]);
        // Não sobra a pasta temporária, e a mesma conta não nasce duas vezes.
        assert_eq!(fs::read_dir(b.raiz()).unwrap().count(), 1);
        assert!(criar(&b, "Cliente", false).is_err());
    }

    #[test]
    fn a_copia_traz_o_codigo_e_deixa_o_que_e_da_conta() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let g = b.claude_global();
        escrever(&g.join("skills/card/SKILL.md"), "skill");
        escrever(&g.join("commands/c.md"), "comando");
        escrever(&g.join("hooks/aviso.sh"), "echo");
        escrever(&g.join("themes/t.json"), "{}");
        std::os::unix::fs::symlink("card", g.join("skills/atalho")).unwrap();
        escrever(&g.join("plugins/synced/conta.json"), "segredo");
        let instalado = format!("{{\"installPath\":\"{}/plugins/cache/p/1.0\"}}", g.display());
        escrever(&g.join("plugins/installed_plugins.json"), &instalado);
        escrever(
            &g.join("settings.json"),
            r#"{"theme":"t","copia":"sh /mnt/bkp/home/u/.claude/hooks/x.sh","apiKeyHelper":"pass chave","env":{"CLAUDE_CODE_OAUTH_TOKEN":"tok","MEU":"1"},"statusLine":{"command":"bash ~/.claude/status.sh"},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"sh \"$HOME/.claude/hooks/aviso.sh\""},{"type":"command","command":"cd ~/.claude/hooks && ./aviso.sh; ls ~/.claude/hooks.velho"}]}]},"permissions":{"deny":["Edit(~/.claude/hooks/**)"]},"remote":{"defaultEnvironmentId":"env_1"}}"#,
        );
        for sensivel in [".credentials.json", ".claude.json", "CLAUDE.md", "settings.local.json", "history.jsonl", "projects/p/s.jsonl"] {
            escrever(&g.join(sensivel), "sensível");
        }

        let pasta = criar(&b, "cliente", true).unwrap();
        assert_eq!(fs::read_to_string(pasta.join("skills/card/SKILL.md")).unwrap(), "skill");
        assert_eq!(fs::read_link(pasta.join("skills/atalho")).unwrap(), Path::new("card"));
        assert!(pasta.join("commands/c.md").is_file() && pasta.join("hooks/aviso.sh").is_file() && pasta.join("themes/t.json").is_file());
        assert!(!pasta.join("plugins/synced").exists());
        assert_eq!(
            fs::read_to_string(pasta.join("plugins/installed_plugins.json")).unwrap(),
            format!("{{\"installPath\":\"{}/plugins/cache/p/1.0\"}}", pasta.display())
        );
        let settings: Value = serde_json::from_str(&fs::read_to_string(pasta.join("settings.json")).unwrap()).unwrap();
        assert_eq!(settings["theme"], "t");
        assert!(settings.get("remote").is_none() && settings.get("apiKeyHelper").is_none());
        assert_eq!(settings["env"], serde_json::json!({"MEU": "1"}));
        // A forma de cada caminho fica: o do ``$HOME`` e o do ``~`` continuam da pasta pessoal.
        assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["command"], "sh \"$HOME/.config/rats/claude/contas/cliente/hooks/aviso.sh\"");
        assert_eq!(settings["hooks"]["Stop"][0]["hooks"][1]["command"], "cd ~/.config/rats/claude/contas/cliente/hooks && ./aviso.sh; ls ~/.claude/hooks.velho");
        assert_eq!(settings["permissions"]["deny"][0], "Edit(~/.config/rats/claude/contas/cliente/hooks/**)");
        assert_eq!(settings["copia"], "sh /mnt/bkp/home/u/.claude/hooks/x.sh");
        // O script da raiz não veio: o caminho continua o da global, onde ele existe.
        assert_eq!(settings["statusLine"]["command"], "bash ~/.claude/status.sh");
        for sensivel in [".credentials.json", ".claude.json", "CLAUDE.md", "settings.local.json", "history.jsonl", "projects"] {
            assert!(!pasta.join(sensivel).exists(), "{sensivel} veio");
        }
        // A global fica como estava.
        assert!(fs::read_to_string(g.join("settings.json")).unwrap().contains("$HOME/.claude/hooks"));
    }

    #[test]
    fn o_item_que_e_link_na_global_vem_como_pasta_e_a_global_fica_como_estava() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let g = b.claude_global();
        let dotfiles = tmp.path().join("dotfiles/plugins");
        let instalado = format!("{{\"installPath\":\"{}/plugins/cache/p\"}}", g.display());
        escrever(&dotfiles.join("installed_plugins.json"), &instalado);
        escrever(&dotfiles.join("synced/conta.json"), "segredo");
        fs::create_dir_all(&g).unwrap();
        std::os::unix::fs::symlink(&dotfiles, g.join("plugins")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("sumiu"), g.join("hooks")).unwrap();

        let pasta = criar(&b, "cliente", true).unwrap();
        assert!(!fs::symlink_metadata(pasta.join("plugins")).unwrap().file_type().is_symlink());
        assert_eq!(
            fs::read_to_string(pasta.join("plugins/installed_plugins.json")).unwrap(),
            format!("{{\"installPath\":\"{}/plugins/cache/p\"}}", pasta.display())
        );
        assert!(!pasta.join("plugins/synced").exists() && !pasta.join("hooks").exists());
        assert_eq!(fs::read_to_string(dotfiles.join("installed_plugins.json")).unwrap(), instalado);
    }

    #[test]
    fn os_links_de_dentro_das_pastas_nao_apontam_para_a_global() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let g = b.claude_global();
        let fora = tmp.path().join("dotfiles");
        escrever(&fora.join("aviso.sh"), "echo fora");
        escrever(&fora.join("skill-de-fora/SKILL.md"), "de fora");
        // Um ciclo: a pasta de fora aponta para ela mesma.
        std::os::unix::fs::symlink(&fora, fora.join("skill-de-fora/volta")).unwrap();
        escrever(&g.join("hooks/proprio.sh"), "echo dentro");
        std::os::unix::fs::symlink(fora.join("aviso.sh"), g.join("hooks/aviso.sh")).unwrap();
        std::os::unix::fs::symlink(g.join("hooks/proprio.sh"), g.join("hooks/atalho.sh")).unwrap();
        std::os::unix::fs::symlink(g.join("CLAUDE.md"), g.join("hooks/quebrado.md")).unwrap();
        fs::create_dir_all(g.join("skills")).unwrap();
        std::os::unix::fs::symlink(fora.join("skill-de-fora"), g.join("skills/de-fora")).unwrap();
        std::os::unix::fs::symlink(fora.join("skill-de-fora"), g.join("skills/de-fora-2")).unwrap();
        std::os::unix::fs::symlink(&b.casa, g.join("skills/casa")).unwrap();
        // Links para o que não vem da global: o próprio ``~/.claude`` e o login dele.
        escrever(&g.join(".credentials.json"), "login da global");
        std::os::unix::fs::symlink(&g, g.join("skills/tudo")).unwrap();
        std::os::unix::fs::symlink(g.join(".credentials.json"), g.join("hooks/login.json")).unwrap();
        fs::create_dir_all(&b.config).unwrap();
        std::os::unix::fs::symlink(b.config.parent().unwrap(), g.join("skills/config")).unwrap();

        let pasta = criar(&b, "cliente", true).unwrap();
        let link = |p: &str| fs::symlink_metadata(pasta.join(p)).unwrap().file_type().is_symlink();
        // O de fora vem como arquivo; o de dentro vira link relativo para a cópia.
        assert!(!link("hooks/aviso.sh"));
        assert_eq!(fs::read_to_string(pasta.join("hooks/aviso.sh")).unwrap(), "echo fora");
        assert!(link("hooks/atalho.sh"));
        assert_eq!(fs::read_link(pasta.join("hooks/atalho.sh")).unwrap(), Path::new("proprio.sh"));
        assert!(!pasta.join("hooks/quebrado.md").exists());
        assert!(!link("skills/de-fora"));
        // O link para uma pasta que tem a casa ou a própria cópia dentro fica como link.
        assert!(link("skills/casa") && link("skills/config"));
        assert!(fs::symlink_metadata(pasta.join("skills/tudo")).is_err() && fs::symlink_metadata(pasta.join("hooks/login.json")).is_err());
        assert_eq!(fs::read_to_string(pasta.join("skills/de-fora/SKILL.md")).unwrap(), "de fora");
        // O segundo link para a mesma pasta de fora também vem.
        assert_eq!(fs::read_to_string(pasta.join("skills/de-fora-2/SKILL.md")).unwrap(), "de fora");
    }

    #[test]
    fn a_criacao_tira_a_temporaria_largada_e_lista_a_conta_que_e_link() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        // Uma criação que parou no meio, de um processo que já saiu (o pid não existe).
        escrever(&b.raiz().join(".criando-cliente-999999999/plugins/x.json"), "{}");
        escrever(&b.cache.clone().unwrap().join("contas/cliente/catalogo.json"), "da conta apagada");
        criar(&b, "cliente", false).unwrap();
        assert_eq!(fs::read_dir(b.raiz()).unwrap().count(), 1);
        assert!(!b.cache.clone().unwrap().join("contas/cliente").exists());
        let longe = tmp.path().join("outro-disco/fornecedor");
        fs::create_dir_all(&longe).unwrap();
        std::os::unix::fs::symlink(&longe, b.raiz().join("fornecedor")).unwrap();
        assert_eq!(listar(&b), vec![GLOBAL, "cliente", "fornecedor"]);
    }

    #[test]
    fn a_copia_sem_nada_na_global_cria_a_conta_vazia() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let pasta = criar(&b, "cliente", true).unwrap();
        assert_eq!(fs::read_dir(&pasta).unwrap().count(), 0);
    }

    #[test]
    fn le_o_status_do_login() {
        let logado = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"a@b.c","subscriptionType":"max"}"#;
        assert_eq!(ler_status(logado), Some(Status { logado: true, email: Some("a@b.c".into()), plano: Some("max".into()) }));
        assert_eq!(ler_status(r#"{"loggedIn":false}"#), Some(Status::default()));
        assert_eq!(ler_status("não é json"), None);
        assert_eq!(ler_status("{}"), None);
    }

    #[test]
    fn pede_o_status_com_a_pasta_da_conta() {
        let tmp = tempfile::tempdir().unwrap();
        let b = base(tmp.path());
        let cli = tmp.path().join("claude");
        escrever(&cli, "#!/bin/sh\nprintf '{\"loggedIn\":true,\"email\":\"%s|%s\",\"subscriptionType\":\"%s\"}' \"$*\" \"${CLAUDE_CONFIG_DIR-sem}\" \"${CLAUDE_CODE_OAUTH_TOKEN-sem}\"\n");
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
        let cli = cli.to_string_lossy().into_owned();
        let global = pedir_status(&cli, &locais(GLOBAL, &b)).unwrap();
        assert_eq!(global.email.as_deref(), Some("auth status --json|sem"));
        let outra = pedir_status(&cli, &locais("cliente", &b)).unwrap();
        assert_eq!(outra.email, Some(format!("auth status --json|{}", b.raiz().join("cliente").display())));
        // A credencial do ambiente não chega às contas que não são a global.
        assert_eq!(outra.plano.as_deref(), Some("sem"));
        assert_eq!(pedir_status("/nao/existe", &locais(GLOBAL, &b)), None);
    }
}
