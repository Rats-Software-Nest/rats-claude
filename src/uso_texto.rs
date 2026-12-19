//! Leitura do texto que o ``/usage`` do Claude Code devolve, para o painel do app.
//!
//! O CLI manda o ``/usage`` como texto corrido (uma mensagem ``<synthetic>``), sem
//! campos estruturados. Este módulo reconhece as partes conhecidas (limites do plano,
//! períodos, dicas e destaques) e devolve ``None`` quando não acha nenhum limite: aí o
//! app mostra o texto como veio, com as quebras de linha preservadas.

use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Local, NaiveDate};
use regex::Regex;

use crate::modelo::DIAS;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PainelUso {
    /// Linhas de abertura (a forma de cobrança, por exemplo).
    pub cabecalho: Vec<String>,
    pub limites: Vec<LimitePlano>,
    /// Título da parte de consumo ("O que mais pesa no uso").
    pub titulo_consumo: Option<String>,
    /// Ressalva sobre como o consumo foi medido.
    pub nota: Option<String>,
    pub periodos: Vec<Periodo>,
    /// Linhas que o painel não reconheceu: aparecem no fim, como vieram.
    pub resto: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitePlano {
    pub nome: String,
    pub pct: u32,
    pub renova: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Periodo {
    pub titulo: String,
    pub resumo: String,
    pub dicas: Vec<Dica>,
    pub destaques: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dica {
    pub pct: u32,
    pub texto: String,
    pub detalhe: Option<String>,
}

static LIMITE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(Current [^:]+): (\d+)% used(?: · resets (.+))?$").unwrap());
static PERIODO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Last (\S+) · ([\d,.]+) requests? · ([\d,.]+) sessions?$").unwrap());
static DICA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+(\d+)%\s+(.+)$").unwrap());
static DESTAQUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+(Top [^:]+): (.+)$").unwrap());
static RENOVA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Z][a-z]{2}) (\d{1,2})(?:, (\d{1,2})(?::(\d{2}))?(am|pm))?(?: \([^)]*\))?$").unwrap()
});

const MESES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Lê o texto do ``/usage``. ``None`` quando não é (ou o formato mudou a ponto de não
/// sobrar nenhum limite reconhecível).
pub fn ler(texto: &str, agora: DateTime<Local>) -> Option<PainelUso> {
    let mut painel = PainelUso::default();
    let mut antes_dos_limites = true;
    for linha in texto.lines() {
        let linha = linha.trim_end();
        if linha.trim().is_empty() {
            continue;
        }
        if let Some(c) = LIMITE.captures(linha) {
            antes_dos_limites = false;
            painel.limites.push(LimitePlano {
                nome: nome_limite(&c[1]),
                pct: c[2].parse().unwrap_or(0),
                renova: c.get(3).map(|r| renova(r.as_str(), agora)),
            });
        } else if let Some(c) = PERIODO.captures(linha) {
            antes_dos_limites = false;
            painel.periodos.push(Periodo {
                titulo: titulo_periodo(&c[1]),
                resumo: format!("{} requisições · {} sessões", milhar(&c[2]), milhar(&c[3])),
                ..Default::default()
            });
        } else if let (Some(c), Some(p)) = (DICA.captures(linha), painel.periodos.last_mut()) {
            let (texto, detalhe) = match c[2].split_once(" · ") {
                Some((t, d)) => (t.to_string(), Some(d.to_string())),
                None => (c[2].to_string(), None),
            };
            p.dicas.push(Dica { pct: c[1].parse().unwrap_or(0), texto, detalhe });
        } else if let (Some(c), Some(p)) = (DESTAQUE.captures(linha), painel.periodos.last_mut()) {
            p.destaques.push((nome_destaque(&c[1]), c[2].to_string()));
        } else if linha.starts_with("What's contributing") {
            antes_dos_limites = false;
            painel.titulo_consumo = Some("O que mais pesa no uso".into());
        } else if linha.starts_with("Approximate") {
            painel.nota = Some(traduzir_nota(linha));
        } else if antes_dos_limites {
            painel.cabecalho.push(traduzir_cabecalho(linha));
        } else {
            painel.resto.push(linha.to_string());
        }
    }
    (!painel.limites.is_empty()).then_some(painel)
}

fn nome_limite(nome: &str) -> String {
    let nome = nome.replacen("Current session", "Sessão atual", 1).replacen("Current week", "Semana atual", 1);
    nome.replace("(all models)", "(todos os modelos)")
}

fn titulo_periodo(janela: &str) -> String {
    match janela {
        "24h" => "Últimas 24h".into(),
        "7d" => "Últimos 7 dias".into(),
        "30d" => "Últimos 30 dias".into(),
        outro => format!("Últimos {outro}"),
    }
}

fn nome_destaque(nome: &str) -> String {
    match nome {
        "Top skills" => "Skills".into(),
        "Top subagents" => "Subagentes".into(),
        "Top MCP servers" => "Servidores MCP".into(),
        outro => outro.trim_start_matches("Top ").to_string(),
    }
}

fn traduzir_cabecalho(linha: &str) -> String {
    match linha {
        "You are currently using your subscription to power your Claude Code usage" => "Usando a sua assinatura do Claude.".into(),
        outra => outra.to_string(),
    }
}

fn traduzir_nota(linha: &str) -> String {
    linha
        .split(" · ")
        .map(|parte| match parte {
            "Approximate" => "aproximado",
            "sessions on this machine only" => "só as sessões desta máquina",
            "shares overlap" => "as fatias se sobrepõem",
            outra => outra,
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "17745" → "17.745" (e "17,745" do inglês também).
fn milhar(n: &str) -> String {
    let digitos: String = n.chars().filter(char::is_ascii_digit).collect();
    let mut saida = String::new();
    for (i, c) in digitos.chars().enumerate() {
        if i > 0 && (digitos.len() - i).is_multiple_of(3) {
            saida.push('.');
        }
        saida.push(c);
    }
    saida
}

/// "Dec 4, 10:59pm (America/Sao_Paulo)" → "renova qui 4/12 às 22:59". O CLI escreve a
/// hora no fuso local, então o fuso entre parênteses sai. Se o formato for outro, fica o
/// texto original.
fn renova(texto: &str, agora: DateTime<Local>) -> String {
    let original = || format!("renova {texto}");
    let Some(c) = RENOVA.captures(texto) else { return original() };
    let Some(mes) = MESES.iter().position(|m| *m == &c[1]).map(|m| m as u32 + 1) else { return original() };
    let dia: u32 = c[2].parse().unwrap_or(0);
    // Sem ano no texto: é a próxima vez que essa data chega.
    let ano = if mes + 1 < agora.month() { agora.year() + 1 } else { agora.year() };
    let Some(data) = NaiveDate::from_ymd_opt(ano, mes, dia) else { return original() };
    let dia_semana = DIAS[data.weekday().num_days_from_monday() as usize];
    let mut saida = format!("renova {dia_semana} {dia}/{mes}");
    if let Some(h) = c.get(3) {
        let mut hora: u32 = h.as_str().parse().unwrap_or(0) % 12;
        if &c[5] == "pm" {
            hora += 12;
        }
        let minuto: u32 = c.get(4).map(|m| m.as_str().parse().unwrap_or(0)).unwrap_or(0);
        if data == agora.date_naive() {
            return format!("renova hoje às {hora:02}:{minuto:02}");
        }
        saida.push_str(&format!(" às {hora:02}:{minuto:02}"));
    }
    saida
}

#[cfg(test)]
mod testes {
    use super::*;
    use chrono::TimeZone;

    const USAGE: &str = "You are currently using your subscription to power your Claude Code usage

Current week (all models): 28% used · resets Dec 4, 10:59pm (America/Sao_Paulo)
Current week (Fable): 0% used · resets Dec 4, 11pm (America/Sao_Paulo)

What's contributing to your usage?
Approximate · sessions on this machine only · shares overlap

Last 24h · 3595 requests · 39 sessions
  95%  Start fresh when you switch tasks · run /clear
  37%  Check which model \"general-purpose\" subagents use
  Top skills: /card 1%, /subtask-guia 1%
  Top MCP servers: ccd_turn 6%, Claude Browser 1%

Last 7d · 17745 requests · 103 sessions
  97%  Start fresh when you switch tasks · run /clear
  Top subagents: general-purpose 40%
";

    fn agora() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()
    }

    #[test]
    fn le_o_usage() {
        let p = ler(USAGE, agora()).unwrap();
        assert_eq!(p.cabecalho, vec!["Usando a sua assinatura do Claude."]);
        assert_eq!(
            p.limites,
            vec![
                LimitePlano { nome: "Semana atual (todos os modelos)".into(), pct: 28, renova: Some("renova sex 4/12 às 22:59".into()) },
                LimitePlano { nome: "Semana atual (Fable)".into(), pct: 0, renova: Some("renova sex 4/12 às 23:00".into()) },
            ]
        );
        assert_eq!(p.titulo_consumo.as_deref(), Some("O que mais pesa no uso"));
        assert_eq!(p.nota.as_deref(), Some("aproximado · só as sessões desta máquina · as fatias se sobrepõem"));
        assert_eq!(p.periodos.len(), 2);
        let dia = &p.periodos[0];
        assert_eq!(dia.titulo, "Últimas 24h");
        assert_eq!(dia.resumo, "3.595 requisições · 39 sessões");
        assert_eq!(dia.dicas[0], Dica { pct: 95, texto: "Start fresh when you switch tasks".into(), detalhe: Some("run /clear".into()) });
        assert_eq!(dia.dicas[1].detalhe, None);
        assert_eq!(dia.destaques[0], ("Skills".into(), "/card 1%, /subtask-guia 1%".into()));
        assert_eq!(dia.destaques[1].0, "Servidores MCP");
        assert_eq!(p.periodos[1].titulo, "Últimos 7 dias");
        assert_eq!(p.periodos[1].resumo, "17.745 requisições · 103 sessões");
        assert!(p.resto.is_empty());
    }

    #[test]
    fn outro_texto_nao_vira_painel() {
        assert_eq!(ler("Total cost: $0.00\nTotal duration: 3s", agora()), None);
        assert_eq!(ler("", agora()), None);
    }

    #[test]
    fn linhas_desconhecidas_sobram() {
        let p = ler("Current session: 5% used\nAlgo novo aqui", agora()).unwrap();
        assert_eq!(p.limites[0], LimitePlano { nome: "Sessão atual".into(), pct: 5, renova: None });
        assert_eq!(p.resto, vec!["Algo novo aqui"]);
    }

    #[test]
    fn datas_de_renovacao() {
        assert_eq!(renova("Dec 1, 3pm (America/Sao_Paulo)", agora()), "renova hoje às 15:00");
        assert_eq!(renova("Jan 2", agora()), "renova sáb 2/1");
        assert_eq!(renova("amanhã cedo", agora()), "renova amanhã cedo");
        assert_eq!(milhar("1234567"), "1.234.567");
        assert_eq!(milhar("17,745"), "17.745");
    }
}
