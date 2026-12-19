//! Trava de cobrança: o rtc só fala com o Claude pela assinatura.
//!
//! Qualquer caminho que gere cobrança fora da assinatura bloqueia a sessão até o
//! usuário autorizar, por escrito, na própria tela. A autorização vale só para a
//! sessão, até fechar o app ou até a sessão soltar o processo por ficar parada, e nunca
//! é gravada em disco.
//!
//! Camadas:
//!
//! 1. **Conta da sessão** ([`avaliar_conta`]): logo depois de conectar, antes de
//!    qualquer mensagem ao modelo, o CLI informa a conta na resposta do ``initialize``.
//!    Já reflete variáveis de ambiente, ``settings.json`` e ``apiKeyHelper``.
//!    Só libera assinatura do Claude direto na Anthropic, sem chave de API e sem
//!    modo rápido (que é cobrado como uso extra).
//! 2. **Início do turno** ([`avaliar_inicio`]): o ``init`` de cada turno traz a
//!    origem da credencial; se aparecer uma chave, o turno é interrompido.
//! 3. **Limites do plano** ([`avaliar_limite`]): se o plano estourar e a conta
//!    começar a usar o uso extra pago, o turno é interrompido na hora.
//!
//! O que nenhuma trava de app garante: a requisição que cruza o limite já pode ter
//! sido cobrada como uso extra. A garantia total é deixar o uso extra desligado
//! nas configurações da conta em claude.ai.

use serde_json::Value;

use crate::modelo::{texto_json, verdadeiro};

pub const PALAVRA_AUTORIZACAO: &str = "AUTORIZO";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Veredito {
    pub liberado: bool,
    pub motivo: String,
    pub detalhe: String,
    pub plano: Option<String>,
    /// Ainda não deu para conferir (a conexão está abrindo).
    pub pendente: bool,
}

impl Veredito {
    pub fn novo(liberado: bool, motivo: impl Into<String>, detalhe: impl Into<String>) -> Self {
        Self { liberado, motivo: motivo.into(), detalhe: detalhe.into(), plano: None, pendente: false }
    }

    pub fn pendente() -> Self {
        Self { pendente: true, ..Self::novo(false, "conferindo a forma de cobrança…", "") }
    }

    fn com_plano(mut self, plano: &str) -> Self {
        self.plano = Some(plano.to_string());
        self
    }
}

fn origem(origem: Option<&Value>) -> String {
    let texto = origem.filter(|v| verdadeiro(v)).map(texto_json);
    match texto.as_deref() {
        Some("ANTHROPIC_API_KEY") => "da variável ANTHROPIC_API_KEY".into(),
        Some("apiKeyHelper") => "de um apiKeyHelper nas configurações".into(),
        Some("/login managed key") => "de uma chave de API do Console".into(),
        Some(outra) => format!("de {outra}"),
        None => "de uma chave de API".into(),
    }
}

fn chave_em_uso(origem: Option<&Value>) -> bool {
    match origem {
        Some(v) if verdadeiro(v) => texto_json(v).to_lowercase() != "none",
        _ => false,
    }
}

/// Decide, pela resposta do ``initialize``, se a sessão usa só a assinatura.
///
/// Na dúvida, bloqueia: qualquer campo faltando ou estranho trava.
pub fn avaliar_conta(info: Option<&Value>) -> Veredito {
    let vazio = Value::Null;
    let info = info.unwrap_or(&vazio);
    let conta = match info.get("account") {
        Some(c @ Value::Object(o)) if !o.is_empty() => c,
        _ => return Veredito::novo(false, "não consegui confirmar a forma de cobrança", "O Claude Code não informou a conta."),
    };

    let mut fonte = conta.get("apiKeySource");
    let conflito = info.get("auth_conflict");
    let ha_conflito = conflito.map(verdadeiro).unwrap_or(false);
    if chave_em_uso(fonte) || ha_conflito {
        if !chave_em_uso(fonte)
            && let Some(c @ Value::Object(_)) = conflito {
                fonte = c.get("api_key_source");
            }
        return Veredito::novo(
            false,
            "chave de API ativa: cada token seria cobrado à parte",
            format!("A credencial vem {}. Tire a chave do ambiente ou das configurações para usar só a assinatura.", origem(fonte)),
        );
    }

    let provedor = conta.get("apiProvider").and_then(Value::as_str);
    if provedor != Some("firstParty") {
        let nome = conta.get("apiProvider").filter(|v| verdadeiro(v)).map(texto_json).unwrap_or_else(|| "desconhecido".into());
        return Veredito::novo(
            false,
            format!("provedor {nome}: a cobrança iria para a nuvem"),
            "Bedrock, Vertex, Foundry e gateways cobram por uso, fora da assinatura.",
        );
    }

    let plano = match conta.get("subscriptionType").filter(|v| verdadeiro(v)) {
        Some(p) => texto_json(p),
        None => {
            return Veredito::novo(false, "a sessão não está usando uma assinatura do Claude", "Faça login com `claude auth login`.");
        }
    };

    match info.get("fast_mode_state") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "off" => {}
        Some(_) => {
            return Veredito::novo(false, "modo rápido ligado: ele é cobrado como uso extra", "Desligue o modo rápido para usar só a assinatura.")
                .com_plano(&plano);
        }
    }

    Veredito::novo(true, format!("só assinatura · {plano}"), "").com_plano(&plano)
}

/// Confere a origem da credencial que chega no ``init`` de cada turno.
pub fn avaliar_inicio(origem_chave: Option<&str>) -> Option<Veredito> {
    let valor = origem_chave.map(|s| Value::String(s.to_string()));
    if chave_em_uso(valor.as_ref()) {
        return Some(Veredito::novo(
            false,
            "chave de API apareceu no meio da sessão",
            format!("A credencial passou a vir {}.", origem(valor.as_ref())),
        ));
    }
    None
}

/// Bloqueia quando o plano estoura e o uso extra pago entra ou está para entrar.
pub fn avaliar_limite(status: &str, usando_extra: bool, status_extra: Option<&str>, tipo: Option<&str>) -> Option<Veredito> {
    const DETALHE: &str = "O turno foi interrompido. Espere o limite renovar ou autorize o uso extra.";
    if usando_extra {
        return Some(Veredito::novo(false, "o plano estourou e o uso extra pago começou", DETALHE));
    }
    if status == "rejected" && matches!(status_extra, Some("allowed") | Some("allowed_warning")) {
        let tipo = tipo.filter(|t| !t.is_empty()).unwrap_or("janela");
        return Some(Veredito::novo(false, format!("limite do plano atingido ({tipo}): o próximo passo seria uso extra pago"), DETALHE));
    }
    None
}

pub fn confere_palavra(texto: &str) -> bool {
    texto.trim().to_uppercase() == PALAVRA_AUTORIZACAO
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;

    fn conta(extra: Value) -> Value {
        let mut c = json!({"apiProvider": "firstParty", "subscriptionType": "max", "apiKeySource": "none"});
        for (k, v) in extra.as_object().unwrap() {
            c[k] = v.clone();
        }
        json!({"account": c})
    }

    #[test]
    fn assinatura_libera() {
        let v = avaliar_conta(Some(&conta(json!({}))));
        assert!(v.liberado);
        assert_eq!(v.motivo, "só assinatura · max");
        assert_eq!(v.plano.as_deref(), Some("max"));
    }

    #[test]
    fn sem_conta_trava() {
        assert!(!avaliar_conta(None).liberado);
        assert!(!avaliar_conta(Some(&json!({"account": {}}))).liberado);
    }

    #[test]
    fn chave_trava() {
        let v = avaliar_conta(Some(&conta(json!({"apiKeySource": "ANTHROPIC_API_KEY"}))));
        assert!(!v.liberado);
        assert!(v.detalhe.contains("da variável ANTHROPIC_API_KEY"));
    }

    #[test]
    fn conflito_trava_com_origem_do_conflito() {
        let mut info = conta(json!({}));
        info["auth_conflict"] = json!({"api_key_source": "apiKeyHelper"});
        let v = avaliar_conta(Some(&info));
        assert!(!v.liberado);
        assert!(v.detalhe.contains("apiKeyHelper"));
    }

    #[test]
    fn provedor_plano_e_rapido() {
        let v = avaliar_conta(Some(&conta(json!({"apiProvider": "bedrock"}))));
        assert_eq!(v.motivo, "provedor bedrock: a cobrança iria para a nuvem");
        let v = avaliar_conta(Some(&conta(json!({"apiProvider": null}))));
        assert!(v.motivo.contains("desconhecido"));
        assert!(!avaliar_conta(Some(&conta(json!({"subscriptionType": null})))).liberado);
        let mut info = conta(json!({}));
        info["fast_mode_state"] = json!("on");
        let v = avaliar_conta(Some(&info));
        assert!(!v.liberado);
        assert_eq!(v.plano.as_deref(), Some("max"));
        info["fast_mode_state"] = json!("off");
        assert!(avaliar_conta(Some(&info)).liberado);
    }

    #[test]
    fn inicio_e_limite() {
        assert!(avaliar_inicio(None).is_none());
        assert!(avaliar_inicio(Some("none")).is_none());
        assert!(avaliar_inicio(Some("ANTHROPIC_API_KEY")).is_some());
        assert!(avaliar_limite("allowed", true, None, None).is_some());
        assert!(avaliar_limite("rejected", false, Some("allowed"), Some("five_hour")).unwrap().motivo.contains("five_hour"));
        assert!(avaliar_limite("rejected", false, Some("rejected"), None).is_none());
        assert!(avaliar_limite("allowed", false, Some("allowed"), None).is_none());
    }

    #[test]
    fn palavra() {
        assert!(confere_palavra(" autorizo "));
        assert!(!confere_palavra("sim"));
    }
}
