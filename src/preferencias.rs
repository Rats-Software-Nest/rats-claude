//! O modelo e o esforço que as sessões novas usam, os grupos recolhidos da lista de sessões, a
//! ordem dos grupos, o último projeto usado e as sessões abertas, guardados entre uma abertura e
//! outra do app.
//!
//! Ficam num arquivo próprio do rtc, e não nas configurações do Claude Code: escolher aqui
//! não muda o modelo de quem abre o ``claude`` no terminal.

use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::modelo::ESFORCOS;

/// O arquivo das preferências na pasta ``config`` da conta (``contas::Locais::config``).
pub fn arquivo(config: &Path) -> PathBuf {
    config.join("preferencias.json")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preferencias {
    /// ``None``: o padrão do Claude Code.
    pub modelo: Option<String>,
    pub esforco: Option<String>,
    /// Os projetos (caminhos) com o grupo recolhido na lista de sessões, em ordem.
    pub recolhidos: Vec<String>,
    /// O projeto da última mensagem enviada: onde o app abre quando não recebe pasta.
    pub ultimo_projeto: Option<String>,
    /// Os projetos na ordem em que apareceram na lista de sessões: a ordem dos grupos.
    pub ordem_projetos: Vec<String>,
    /// As sessões abertas, na ordem da lista, que o app reabre na próxima vez que abrir.
    pub sessoes_abertas: Vec<SessaoAberta>,
    /// O id da sessão que estava ativa.
    pub sessao_ativa: Option<String>,
}

/// Uma sessão aberta no app: o id dela no Claude Code e a pasta em que ela roda.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessaoAberta {
    pub id: String,
    pub cwd: String,
}

/// As sessões abertas guardadas: só as com id e pasta absoluta, cada id uma vez só. Um campo
/// estragado vira lista vazia, sem levar junto o resto das preferências.
fn ler_abertas(dados: &Value) -> Vec<SessaoAberta> {
    let Some(lista) = dados.get("sessoes_abertas").and_then(Value::as_array) else { return vec![] };
    let mut vistos = std::collections::HashSet::new();
    lista
        .iter()
        .filter_map(|s| {
            let id = s.get("id").and_then(Value::as_str).filter(|i| !i.is_empty())?;
            let cwd = s.get("cwd").and_then(Value::as_str).filter(|c| c.starts_with('/'))?;
            Some(SessaoAberta { id: id.to_string(), cwd: cwd.to_string() })
        })
        .filter(|s| vistos.insert(s.id.clone()))
        .collect()
}

pub fn ler(caminho: &Path) -> Preferencias {
    let Ok(texto) = fs::read_to_string(caminho) else { return Preferencias::default() };
    let Ok(dados) = serde_json::from_str::<Value>(&texto) else { return Preferencias::default() };
    if !dados.is_object() {
        return Preferencias::default();
    }
    let modelo = dados.get("modelo").and_then(Value::as_str).filter(|m| !m.is_empty()).map(str::to_string);
    let esforco = dados.get("esforco").and_then(Value::as_str).filter(|e| ESFORCOS.contains(e)).map(str::to_string);
    let lista = |campo: &str| -> Vec<String> {
        dados
            .get(campo)
            .and_then(Value::as_array)
            .map(|v| v.iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string).collect())
            .unwrap_or_default()
    };
    let recolhidos = lista("recolhidos");
    let mut ordem_projetos = lista("ordem_projetos");
    let mut vistos = std::collections::HashSet::new();
    ordem_projetos.retain(|p| vistos.insert(p.clone()));
    let ultimo_projeto = dados.get("ultimo_projeto").and_then(Value::as_str).filter(|p| p.starts_with('/')).map(str::to_string);
    let sessoes_abertas = ler_abertas(&dados);
    let sessao_ativa = dados.get("sessao_ativa").and_then(Value::as_str).filter(|i| !i.is_empty()).map(str::to_string);
    Preferencias { modelo, esforco, recolhidos, ultimo_projeto, ordem_projetos, sessoes_abertas, sessao_ativa }
}

/// A pasta em que o app abre quando não recebe uma: a ``atual``, a não ser que ela seja a pasta
/// pessoal (onde o terminal começa, e onde o atalho do menu abre). Aí, o ``ultimo`` projeto
/// usado, se ele ainda existe.
pub fn pasta_sem_argumento(atual: &str, casa: &str, ultimo: Option<String>) -> String {
    let na_casa = !casa.is_empty() && Path::new(atual) == Path::new(casa);
    match ultimo {
        Some(p) if na_casa && Path::new(&p).is_dir() => p,
        _ => atual.to_string(),
    }
}

/// Quanto ``mudar`` espera pela trava: muito mais do que outra janela leva para ler e gravar o
/// arquivo (perto de um milissegundo), e pouco para a tela que chama (ela roda no laço da tela)
/// não parecer travada.
const ESPERA_TRAVA: std::time::Duration = std::time::Duration::from_millis(300);

/// Relê o arquivo, troca o que ``mudar`` troca e grava, com o arquivo travado do começo ao fim.
/// Cada janela do rtc grava as preferências inteiras, e sem a trava a gravação de uma, entre a
/// leitura e a troca da outra, se perderia: a segunda gravaria por cima a cópia que leu antes.
/// A trava fica num arquivo ao lado (``.lock``), porque o das preferências é trocado a cada
/// gravação; e ela é do ``flock``, que o sistema solta sozinho quando o processo morre. Uma
/// janela parada com a trava (num depurador, por exemplo) não prende as outras: depois de
/// ``ESPERA_TRAVA``, a gravação desiste com erro e quem chama avisa. Essa mudança fica só na
/// memória: o ``guardar_abertas`` grava de novo na próxima mudança ou na saída, e as outras
/// escolhas (modelo, grupos, último projeto) só chegam ao arquivo na próxima vez que mudarem.
pub fn mudar(caminho: &Path, mudar: impl FnOnce(&mut Preferencias)) -> std::io::Result<()> {
    travado(caminho, || {
        let mut prefs = ler(caminho);
        mudar(&mut prefs);
        gravar(caminho, &prefs)
    })
}

/// Roda ``fazer`` com ``caminho`` travado, como o ``mudar`` explica: a trava fica no ``.lock`` ao
/// lado, e desiste com erro depois de ``ESPERA_TRAVA``. Os environments do rtc, que ficam num
/// arquivo à parte, usam a mesma trava, no ``.lock`` deles.
pub(crate) fn travado<T>(caminho: &Path, fazer: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    if let Some(pai) = caminho.parent() {
        fs::create_dir_all(pai)?;
    }
    let lock = caminho.with_extension("lock");
    // O ``flock`` não precisa de escrita: um ``.lock`` de outro dono, só para leitura, ainda serve.
    // Os outros erros (pasta sem escrita, disco cheio) passam como são.
    let trava = match fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && lock.is_file() => fs::File::open(&lock)?,
        Err(e) => return Err(e),
    };
    let prazo = std::time::Instant::now() + ESPERA_TRAVA;
    while unsafe { libc::flock(trava.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let erro = std::io::Error::last_os_error();
        if erro.kind() != std::io::ErrorKind::WouldBlock && erro.kind() != std::io::ErrorKind::Interrupted {
            return Err(erro);
        }
        if std::time::Instant::now() >= prazo {
            let nome = caminho.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, format!("outra janela do rtc está com o {nome} travado")));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // A trava sai quando ``trava`` é fechado, no fim da função.
    fazer()
}

/// Grava por cima, de uma vez (arquivo temporário e troca), para não deixar o arquivo pela metade.
pub fn gravar(caminho: &Path, prefs: &Preferencias) -> std::io::Result<()> {
    let abertas: Vec<Value> = prefs.sessoes_abertas.iter().map(|s| json!({"id": s.id, "cwd": s.cwd})).collect();
    let dados = json!({
        "modelo": prefs.modelo,
        "esforco": prefs.esforco,
        "recolhidos": prefs.recolhidos,
        "ultimo_projeto": prefs.ultimo_projeto,
        "ordem_projetos": prefs.ordem_projetos,
        "sessoes_abertas": abertas,
        "sessao_ativa": prefs.sessao_ativa,
    });
    gravar_de_uma_vez(caminho, &dados)
}

/// Grava ``dados`` em ``caminho`` por cima, de uma vez (arquivo temporário e troca).
pub(crate) fn gravar_de_uma_vez(caminho: &Path, dados: &Value) -> std::io::Result<()> {
    if let Some(pai) = caminho.parent() {
        fs::create_dir_all(pai)?;
    }
    // Um temporário por processo: duas janelas do rtc gravando juntas não trocam o arquivo uma
    // da outra.
    let temporario = caminho.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporario, format!("{dados}\n"))?;
    fs::rename(&temporario, caminho).inspect_err(|_| {
        let _ = fs::remove_file(&temporario);
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn mudar_ao_mesmo_tempo_nao_perde_gravacao() {
        let tmp = tempfile::tempdir().unwrap();
        let caminho = tmp.path().join("preferencias.json");
        // Cada fio é uma janela: ele abre a trava por conta própria, como outro processo faria.
        let fios: Vec<_> = (0..16)
            .map(|n| {
                let caminho = caminho.clone();
                std::thread::spawn(move || {
                    for k in 0..5 {
                        // Com 16 fios disputando a trava, um deles pode passar do prazo: tenta de
                        // novo, como o app faz na mudança seguinte. O que não pode é se perder.
                        let mut tentativa = 1;
                        loop {
                            match mudar(&caminho, |p| p.recolhidos.push(format!("g{n}-{k}"))) {
                                Err(e) if e.kind() == std::io::ErrorKind::TimedOut && tentativa < 20 => tentativa += 1,
                                r => break r.unwrap(),
                            }
                        }
                    }
                })
            })
            .collect();
        for f in fios {
            f.join().unwrap();
        }
        assert_eq!(ler(&caminho).recolhidos.len(), 16 * 5);
    }

    #[test]
    fn mudar_desiste_da_trava_presa_e_vale_com_lock_so_de_leitura() {
        let tmp = tempfile::tempdir().unwrap();
        let caminho = tmp.path().join("preferencias.json");
        let lock = caminho.with_extension("lock");
        fs::write(&lock, "").unwrap();
        // Outra janela parada com a trava: a gravação desiste no prazo, sem gravar.
        let presa = fs::File::open(&lock).unwrap();
        assert_eq!(unsafe { libc::flock(presa.as_raw_fd(), libc::LOCK_EX) }, 0);
        let erro = mudar(&caminho, |p| p.modelo = Some("opus".into())).unwrap_err();
        assert_eq!(erro.kind(), std::io::ErrorKind::TimedOut);
        assert!(!caminho.exists());
        drop(presa);
        // Um ``.lock`` só para leitura ainda trava.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).unwrap();
        mudar(&caminho, |p| p.modelo = Some("opus".into())).unwrap();
        assert_eq!(ler(&caminho).modelo.as_deref(), Some("opus"));
    }

    #[test]
    fn gravam_e_leem() {
        let tmp = tempfile::tempdir().unwrap();
        let arq = tmp.path().join("beck").join("preferencias.json");
        assert_eq!(ler(&arq), Preferencias::default());
        let p = Preferencias {
            modelo: Some("opus".into()),
            esforco: Some("xhigh".into()),
            recolhidos: vec!["/x/laudia-app".into()],
            ultimo_projeto: Some("/x/rtc".into()),
            ordem_projetos: vec!["/x/rtc".into(), "/x/lr".into()],
            sessoes_abertas: vec![SessaoAberta { id: "a1".into(), cwd: "/x/rtc".into() }, SessaoAberta { id: "b2".into(), cwd: "/x/lr".into() }],
            sessao_ativa: Some("b2".into()),
        };
        gravar(&arq, &p).unwrap();
        assert_eq!(ler(&arq), p);
        assert_eq!(fs::read_dir(arq.parent().unwrap()).unwrap().count(), 1, "sobrou um temporário");
        fs::write(&arq, r#"{"modelo": "", "esforco": "turbo", "recolhidos": ["", 3], "ultimo_projeto": "relativa"}"#).unwrap();
        assert_eq!(ler(&arq), Preferencias::default());
        fs::write(&arq, r#"{"ordem_projetos": ["/x/rtc", "", "/x/lr", "/x/rtc"]}"#).unwrap();
        assert_eq!(ler(&arq).ordem_projetos, vec!["/x/rtc".to_string(), "/x/lr".into()]);
        fs::write(&arq, "não é json").unwrap();
        assert_eq!(ler(&arq), Preferencias::default());
        gravar(&arq, &Preferencias::default()).unwrap();
        assert_eq!(fs::read_to_string(&arq).unwrap().trim(), r#"{"esforco":null,"modelo":null,"ordem_projetos":[],"recolhidos":[],"sessao_ativa":null,"sessoes_abertas":[],"ultimo_projeto":null}"#);
    }

    #[test]
    fn sessoes_abertas_toleram_campo_ausente_estragado_e_repetido() {
        let tmp = tempfile::tempdir().unwrap();
        let arq = tmp.path().join("preferencias.json");
        // Um arquivo de antes do campo: as outras preferências continuam valendo.
        fs::write(&arq, r#"{"modelo": "opus"}"#).unwrap();
        let p = ler(&arq);
        assert_eq!(p.modelo.as_deref(), Some("opus"));
        assert!(p.sessoes_abertas.is_empty() && p.sessao_ativa.is_none());
        // O campo estragado vira lista vazia, sem levar o modelo junto.
        fs::write(&arq, r#"{"modelo": "opus", "sessoes_abertas": "a1", "sessao_ativa": 3}"#).unwrap();
        let p = ler(&arq);
        assert_eq!(p.modelo.as_deref(), Some("opus"));
        assert!(p.sessoes_abertas.is_empty() && p.sessao_ativa.is_none());
        // Os itens estragados saem, e o id repetido fica só na primeira posição.
        fs::write(
            &arq,
            r#"{"sessoes_abertas": [{"id": "a1", "cwd": "/x/rtc"}, {"id": "", "cwd": "/x"}, {"id": "b2"}, {"id": "c3", "cwd": "relativa"}, 7, {"id": "a1", "cwd": "/x/outra"}, {"id": "d4", "cwd": "/x/lr"}], "sessao_ativa": "d4"}"#,
        )
        .unwrap();
        let p = ler(&arq);
        assert_eq!(p.sessoes_abertas, vec![SessaoAberta { id: "a1".into(), cwd: "/x/rtc".into() }, SessaoAberta { id: "d4".into(), cwd: "/x/lr".into() }]);
        assert_eq!(p.sessao_ativa.as_deref(), Some("d4"));
        // Gravar e ler de novo dá o mesmo.
        gravar(&arq, &p).unwrap();
        assert_eq!(ler(&arq), p);
    }

    #[test]
    fn sem_argumento_abre_na_atual_ou_no_ultimo_projeto() {
        let tmp = tempfile::tempdir().unwrap();
        let casa = tmp.path().to_string_lossy().into_owned();
        let projeto = tmp.path().join("rtc");
        fs::create_dir_all(&projeto).unwrap();
        let projeto = projeto.to_string_lossy().into_owned();
        // Num projeto, a pasta atual vale, como no ``claude``.
        assert_eq!(pasta_sem_argumento("/x/laudia-server", &casa, Some(projeto.clone())), "/x/laudia-server");
        // Na pasta pessoal (o atalho do menu), o último projeto, mesmo com ``/`` no fim da HOME.
        assert_eq!(pasta_sem_argumento(&casa, &format!("{casa}/"), Some(projeto.clone())), projeto);
        // Sem último projeto, ou com ele apagado, fica a pessoal.
        assert_eq!(pasta_sem_argumento(&casa, &casa, None), casa);
        assert_eq!(pasta_sem_argumento(&casa, &casa, Some(format!("{casa}/sumiu"))), casa);
        assert_eq!(pasta_sem_argumento("/x", "", Some(projeto)), "/x");
    }
}
