//! O realce de sintaxe dos blocos de código das respostas e do comando do Bash.
//!
//! O ``syntect`` lê o código com as gramáticas do Sublime Text e dá a cada pedaço os escopos
//! dele (``comment.line``, ``string.quoted``, ``entity.name.function``…). Aqui os escopos viram
//! um papel, e não uma cor: a tela pinta cada papel com a cor que a paleta dá a ele
//! (``Paleta::sintaxe_*``), e assim o realce troca junto com o tema, como o resto da tela.
//!
//! No comando do Bash, a gramática do shell lê o corpo de um heredoc como um texto só. Quando a
//! linha que abre o heredoc diz a linguagem do corpo, pelo arquivo para onde ele vai
//! (``cat > x.sql <<'EOF'``) ou pelo programa que o lê (``psql <<EOF``), o corpo é realçado
//! nessa linguagem.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

/// Acima disso, o bloco fica sem realce: ler as gramáticas num bloco enorme travaria a tela.
const LINHAS_MAXIMAS: usize = 2000;

/// Quantos blocos já realçados ficam guardados. A resposta se desenha de novo a cada pedaço que
/// chega, e os blocos que já fecharam não mudam: guardados, não passam pelas gramáticas de novo.
const GUARDADOS: usize = 256;

static SINTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

type Realcado = Arc<Vec<Vec<(Papel, String)>>>;

static GUARDA: LazyLock<Mutex<HashMap<u64, Option<Realcado>>>> = LazyLock::new(Mutex::default);

/// O papel de um pedaço de código.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Papel {
    Texto,
    PalavraChave,
    Cadeia,
    /// Números e constantes da linguagem (``true``, ``None``).
    Numero,
    Comentario,
    Funcao,
    Tipo,
}

/// O papel do escopo mais de dentro que tem um.
fn papel(pilha: &ScopeStack) -> Papel {
    for escopo in pilha.as_slice().iter().rev() {
        let nome = escopo.build_string();
        let comeca = |prefixos: &[&str]| prefixos.iter().any(|p| nome == *p || nome.starts_with(&format!("{p}.")));
        let achado = if comeca(&["comment", "punctuation.definition.comment"]) {
            Papel::Comentario
        } else if comeca(&["string", "punctuation.definition.string"]) {
            Papel::Cadeia
        } else if comeca(&["constant.numeric", "constant.language", "constant.character"]) {
            Papel::Numero
        } else if comeca(&["entity.name.function", "support.function", "variable.function"]) {
            Papel::Funcao
        } else if comeca(&["entity.name.type", "entity.name.class", "entity.name.struct", "entity.name.enum", "entity.name.trait", "support.type", "support.class", "entity.other.inherited-class", "storage.type"]) {
            // As gramáticas do Sublime põem no ``storage.type`` tanto os tipos (``u32``) quanto as
            // palavras que declaram (``fn``, ``let``, ``def``), e os temas (o Dracula, por exemplo)
            // os pintam como tipo.
            Papel::Tipo
        } else if comeca(&["keyword", "storage"]) {
            Papel::PalavraChave
        } else {
            continue;
        };
        return achado;
    }
    Papel::Texto
}

/// A gramática pelo nome da linguagem do bloco (``rust``, ``py``, ``bash``…).
fn gramatica(linguagem: &str) -> Option<&'static SyntaxReference> {
    let l = linguagem.trim().to_lowercase();
    // O TypeScript não vem nas gramáticas padrão; o JavaScript dá conta do grosso dele.
    let l = match l.as_str() {
        "ts" | "typescript" | "tsx" | "jsx" | "mjs" | "cjs" => "js",
        "shell" | "zsh" | "console" => "bash",
        "golang" => "go",
        "yml" => "yaml",
        _ => l.as_str(),
    };
    if l.is_empty() {
        return None;
    }
    SINTAXES.find_syntax_by_token(l)
}

/// O código em linhas de pedaços com o papel de cada um, sem as quebras de linha. ``None``
/// quando a linguagem não é conhecida (ou o bloco é grande demais): o bloco fica numa cor só.
pub fn realcar(codigo: &str, linguagem: &str) -> Option<Realcado> {
    let mut h = DefaultHasher::new();
    (codigo, linguagem).hash(&mut h);
    let chave = h.finish();
    if let Some(r) = GUARDA.lock().ok().and_then(|g| g.get(&chave).cloned()) {
        return r;
    }
    let r = ler(codigo, linguagem).map(Arc::new);
    if let Ok(mut g) = GUARDA.lock() {
        if g.len() >= GUARDADOS {
            g.clear();
        }
        g.insert(chave, r.clone());
    }
    r
}

fn ler(codigo: &str, linguagem: &str) -> Option<Vec<Vec<(Papel, String)>>> {
    let sintaxe = gramatica(linguagem)?;
    if codigo.lines().count() > LINHAS_MAXIMAS {
        return None;
    }
    let mut estado = ParseState::new(sintaxe);
    let mut pilha = ScopeStack::new();
    let mut saida = Vec::new();
    for linha in LinesWithEndings::from(codigo) {
        let operacoes = estado.parse_line(linha, &SINTAXES).ok()?;
        let mut pedacos: Vec<(Papel, String)> = Vec::new();
        for (faixa, op) in ScopeRangeIterator::new(&operacoes, linha) {
            pilha.apply(op).ok()?;
            let t = linha[faixa].trim_end_matches(['\n', '\r']);
            if t.is_empty() {
                continue;
            }
            let p = papel(&pilha);
            match pedacos.last_mut() {
                Some((ultimo, texto)) if *ultimo == p => texto.push_str(t),
                _ => pedacos.push((p, t.to_string())),
            }
        }
        saida.push(pedacos);
    }
    Some(saida)
}

/// O ``<<FIM``, ``<<-FIM``, ``<<'FIM'`` ou ``<<"FIM"`` que abre um heredoc (e não o ``<<<``).
static HEREDOC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:^|[^<])<<-?\s*['"]?([A-Za-z_][A-Za-z0-9_.-]*)"#).unwrap());

/// Programas que leem o heredoc numa linguagem conhecida, com o nome da linguagem para o
/// ``syntect``.
const LEITORES: &[(&str, &str)] = &[
    ("psql", "sql"),
    ("sqlite3", "sql"),
    ("mysql", "sql"),
    ("duckdb", "sql"),
    ("python", "py"),
    ("python3", "py"),
    ("node", "js"),
    ("deno", "js"),
    ("bun", "js"),
    ("ruby", "rb"),
    ("sh", "bash"),
    ("bash", "bash"),
    ("zsh", "bash"),
    ("dash", "bash"),
];

/// A linguagem do corpo de um heredoc, pela linha que o abre: a extensão do arquivo para onde
/// ele vai (``> x.sql``, ``tee x.sql``) ou o programa que o lê (``psql``, ``python3 -``).
fn linguagem_do_heredoc(linha: &str) -> Option<String> {
    let palavras: Vec<&str> = linha.split_whitespace().collect();
    let extensao = |caminho: &str| {
        let nome = caminho.trim_matches(['"', '\'', ';']).rsplit('/').next().unwrap_or("");
        nome.rsplit_once('.').filter(|(base, ext)| !base.is_empty() && !ext.is_empty()).map(|(_, ext)| ext.to_lowercase())
    };
    for (k, p) in palavras.iter().enumerate() {
        let destino = match p.strip_prefix(">>").or_else(|| p.strip_prefix('>')) {
            Some("") => palavras.get(k + 1).copied(),
            Some(resto) => Some(resto),
            None if k > 0 && (palavras[k - 1] == "tee" || (palavras[k - 1] == "-a" && k > 1 && palavras[k - 2] == "tee")) => Some(*p),
            None => None,
        };
        if let Some(ext) = destino.and_then(extensao) {
            return Some(ext);
        }
    }
    palavras.iter().find_map(|p| {
        let nome = p.trim_start_matches(['(', '|', ';', '&']).rsplit('/').next().unwrap_or("");
        LEITORES.iter().find(|(n, _)| *n == nome).map(|(_, l)| l.to_string())
    })
}

/// O comando do Bash realçado como shell, com o corpo de cada heredoc na linguagem dele quando
/// a linha que o abre diz qual é. ``None`` quando nem o shell dá para realçar.
pub fn realcar_comando(comando: &str) -> Option<Vec<Vec<(Papel, String)>>> {
    let mut linhas = realcar(comando, "bash")?.as_ref().clone();
    let texto: Vec<&str> = comando.split('\n').collect();
    let mut i = 0;
    while i < texto.len() {
        let Some(fim) = HEREDOC.captures(texto[i]).map(|c| c[1].to_string()) else {
            i += 1;
            continue;
        };
        let inicio = i + 1;
        let ate = (inicio..texto.len()).find(|&k| texto[k].trim() == fim).unwrap_or(texto.len());
        let corpo = linguagem_do_heredoc(texto[i]).filter(|_| ate > inicio).and_then(|l| realcar(&texto[inicio..ate].join("\n"), &l));
        if let Some(corpo) = corpo {
            for (k, linha) in corpo.iter().enumerate() {
                if let Some(destino) = linhas.get_mut(inicio + k) {
                    *destino = linha.clone();
                }
            }
        }
        i = ate + 1;
    }
    Some(linhas)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn papeis(codigo: &str, linguagem: &str) -> Vec<(Papel, String)> {
        realcar(codigo, linguagem).unwrap().iter().flatten().filter(|(_, t)| !t.trim().is_empty()).cloned().collect()
    }

    fn papel_de(pedacos: &[(Papel, String)], trecho: &str) -> Papel {
        pedacos.iter().find(|(_, t)| t == trecho).map(|(p, _)| *p).unwrap_or_else(|| panic!("{trecho} não está em {pedacos:?}"))
    }

    #[test]
    fn rust() {
        let p = papeis("// soma\nfn soma(a: u32) -> u32 {\n    let s = \"x\";\n    a + 42\n}\n", "rust");
        assert_eq!(papel_de(&p, "// soma"), Papel::Comentario);
        assert_eq!(papel_de(&p, "fn"), Papel::Tipo);
        assert_eq!(papel_de(&p, "soma"), Papel::Funcao);
        assert_eq!(papel_de(&p, "u32"), Papel::Tipo);
        assert_eq!(papel_de(&p, "\"x\""), Papel::Cadeia);
        assert_eq!(papel_de(&p, "42"), Papel::Numero);
        assert_eq!(papel_de(&p, "+"), Papel::PalavraChave);
    }

    #[test]
    fn python_e_nomes_da_linguagem() {
        let p = papeis("def f():\n    return None  # nada\n", "py");
        assert_eq!(papel_de(&p, "def"), Papel::Tipo);
        assert_eq!(papel_de(&p, "return"), Papel::PalavraChave);
        assert_eq!(papel_de(&p, "f"), Papel::Funcao);
        assert_eq!(papel_de(&p, "None"), Papel::Numero);
        assert_eq!(papel_de(&p, "# nada"), Papel::Comentario);
        assert!(realcar("x", "typescript").is_some());
        assert!(realcar("x", "zsh").is_some());
        assert!(realcar("x", "").is_none());
        assert!(realcar("x", "nao-existe").is_none());
    }

    /// O caso que motivou o realce do Bash: um heredoc que grava SQL num arquivo ``.sql``.
    #[test]
    fn heredoc_na_linguagem_do_arquivo() {
        let comando = "cd /m && cat > 000020_x.up.sql <<'EOF'\n-- semente\ninsert into t values ('x');\nEOF\nls";
        let linhas = realcar_comando(comando).unwrap();
        assert_eq!(papel_de(&linhas[0], "cd"), Papel::Funcao);
        assert_eq!(papel_de(&linhas[1], "-- semente"), Papel::Comentario);
        assert_eq!(papel_de(&linhas[2], "'x'"), Papel::Cadeia);
        assert_eq!(papel_de(&linhas[2], "insert into"), Papel::PalavraChave);
        assert_eq!(papel_de(&linhas[3], "EOF"), Papel::PalavraChave);
        assert_eq!(papel_de(&linhas[4], "ls"), Papel::Funcao);
        let juntas: Vec<String> = linhas.iter().map(|l| l.iter().map(|(_, t)| t.as_str()).collect()).collect();
        assert_eq!(juntas.join("\n"), comando);
    }

    /// Sem linguagem, o corpo fica como a gramática do shell o lê: um texto só.
    #[test]
    fn heredoc_sem_linguagem_e_leitores() {
        let linhas = realcar_comando("git commit -m \"$(cat <<'EOF'\nCorrige # isto\nEOF\n)\" && git push").unwrap();
        assert_eq!(linhas[1], vec![(Papel::Cadeia, "Corrige # isto".to_string())]);
        assert_eq!(papel_de(&linhas[3], "git"), Papel::Funcao);
        let linhas = realcar_comando("psql -c x <<SQL\nselect 1; -- um\nSQL").unwrap();
        assert_eq!(papel_de(&linhas[1], "-- um"), Papel::Comentario);
        assert_eq!(linguagem_do_heredoc("python3 - <<'PY'").as_deref(), Some("py"));
        assert_eq!(linguagem_do_heredoc("tee -a /x/a.toml <<EOF").as_deref(), Some("toml"));
        assert_eq!(linguagem_do_heredoc("cat >>notas.md <<EOF").as_deref(), Some("md"));
        assert_eq!(linguagem_do_heredoc("cat <<EOF"), None);
        assert!(HEREDOC.captures("cat <<< palavra").is_none());
    }

    /// Cada linha do código vira uma linha de pedaços, e o texto dos pedaços é o do código.
    #[test]
    fn linhas_sem_perder_texto() {
        let codigo = "a = 1\n\nb = \"dois\"\n";
        let linhas = realcar(codigo, "python").unwrap();
        assert_eq!(linhas.len(), 3);
        let juntas: Vec<String> = linhas.iter().map(|l| l.iter().map(|(_, t)| t.as_str()).collect()).collect();
        assert_eq!(juntas, vec!["a = 1", "", "b = \"dois\""]);
    }
}
