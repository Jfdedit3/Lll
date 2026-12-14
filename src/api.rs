use crate::{backend, Message};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{sync::atomic::{AtomicBool, Ordering}, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    #[default] OpenCode, OpenRouter, OpenAI, Xai, Gemini, DeepSeek, Groq, Mistral, Custom,
}
impl Provider {
    pub const ALL: [Self; 9] = [Self::OpenCode, Self::OpenRouter, Self::OpenAI, Self::Xai, Self::Gemini, Self::DeepSeek, Self::Groq, Self::Mistral, Self::Custom];
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode (gratuit)", Self::OpenRouter => "OpenRouter", Self::OpenAI => "OpenAI",
            Self::Xai => "xAI (Grok)", Self::Gemini => "Google Gemini", Self::DeepSeek => "DeepSeek",
            Self::Groq => "Groq", Self::Mistral => "Mistral AI", Self::Custom => "API personnalisée",
        }
    }
    pub fn base(self, custom: &str) -> backend::Result<String> {
        let raw = match self {
            Self::OpenCode => return Err("OpenCode utilise son CLI officiel.".into()),
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::OpenAI => "https://api.openai.com/v1",
            Self::Xai => "https://api.x.ai/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::Groq => "https://api.groq.com/openai/v1",
            Self::Mistral => "https://api.mistral.ai/v1",
            Self::Custom => custom.trim(),
        };
        let url = reqwest::Url::parse(raw).map_err(|_| "URL API invalide.")?;
        if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
            return Err("Utilisez une URL HTTPS sans identifiants, paramètres ni fragment.".into());
        }
        Ok(url.as_str().trim_end_matches('/').to_owned())
    }
    fn entry(self, custom: &str) -> backend::Result<keyring::Entry> {
        let base = self.base(custom)?;
        keyring::Entry::new("OpenChatStudio", &format!("{self:?}:{base}")).map_err(|_| "Gestionnaire d’identifiants Windows indisponible.".into())
    }
    pub fn save_key(self, custom: &str, key: &str) -> backend::Result<()> {
        let key = key.trim();
        if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("Clé API vide ou invalide.".into());
        }
        self.entry(custom)?.set_password(key).map_err(|_| "Impossible d'enregistrer la clé dans Windows.".into())
    }
    pub fn delete_key(self, custom: &str) -> backend::Result<()> {
        match self.entry(custom)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Impossible de supprimer la clé Windows.".into()),
        }
    }
    fn key(self, custom: &str) -> backend::Result<String> {
        self.entry(custom)?.get_password().map_err(|_| format!("Connectez {} dans Fournisseurs avec votre clé API.", self.name()))
    }
    pub fn connected(self, custom: &str) -> bool { self.key(custom).is_ok() }
}
fn client() -> backend::Result<reqwest::Client> {
    reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::none()).build().map_err(|_| "Impossible d'initialiser HTTPS.".into())
}
fn runtime() -> backend::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| "Impossible d'initialiser le moteur réseau.".into())
}
async fn response(r: reqwest::Response) -> backend::Result<Value> {
    let status = r.status();
    if !status.is_success() {
        let msg = match status.as_u16() {
            401 => "Clé API refusée ou expirée.", 402 => "Crédit insuffisant ou paiement requis.",
            403 => "Accès refusé pour ce modèle ou ce compte.", 404 => "Modèle ou endpoint introuvable.",
            429 => "Quota ou limite de requêtes atteint.", 400 => "Requête refusée : vérifiez la compatibilité du modèle avec le chat.",
            503 => "Fournisseur temporairement indisponible.", _ => "Requête API échouée.",
        };
        return Err(format!("{msg} (HTTP {status})"));
    }
    r.json().await.map_err(|_| "Réponse JSON invalide du fournisseur.".into())
}
fn parse_models(data: &Value) -> backend::Result<Vec<String>> {
    let arr = data.get("data").and_then(Value::as_array).ok_or("Catalogue API invalide.")?;
    let mut ids: Vec<String> = arr.iter().filter_map(|m| m.get("id").and_then(Value::as_str))
        .filter(|id| !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control))
        .filter(|id| {
            let id = id.to_ascii_lowercase();
            !["embedding", "moderation", "whisper", "tts-", "dall-e", "gpt-image", "realtime", "rerank", "transcribe", "sora"].iter().any(|x| id.contains(x))
        }).map(str::to_owned).collect();
    ids.sort(); ids.dedup();
    if ids.is_empty() { return Err("Aucun modèle de chat détecté. Vous pouvez saisir un ID manuellement.".into()); }
    Ok(ids)
}
pub fn models(provider: Provider, custom: &str) -> backend::Result<Vec<String>> {
    if provider == Provider::OpenCode { return backend::models(); }
    let base = provider.base(custom)?;
    let key = provider.key(custom)?;
    runtime()?.block_on(async {
        let r = client()?.get(format!("{base}/models")).bearer_auth(key).timeout(Duration::from_secs(45)).send().await
            .map_err(|_| "Impossible de joindre le catalogue API (réseau ou délai dépassé).")?;
        parse_models(&response(r).await?)
    })
}
pub fn reply(provider: Provider, custom: &str, model: &str, messages: &[Message], cancel: &AtomicBool) -> backend::Result<String> {
    let base = provider.base(custom)?;
    let key = provider.key(custom)?;
    let body = json!({
        "model": model,
        "messages": messages.iter().map(|m| json!({"role": if m.user {"user"} else {"assistant"}, "content": m.text})).collect::<Vec<_>>(),
        "stream": false
    });
    runtime()?.block_on(async {
        let http = client()?;
        let request = async {
            let r = http.post(format!("{base}/chat/completions")).bearer_auth(key).json(&body).send().await
                .map_err(|_| "Impossible de joindre le fournisseur (réseau ou délai dépassé).")?;
            let data = response(r).await?;
            data.pointer("/choices/0/message/content").and_then(Value::as_str).filter(|s| !s.trim().is_empty())
                .map(str::to_owned).ok_or_else(|| "Le modèle n'a pas renvoyé de réponse textuelle compatible.".into())
        };
        tokio::select! {
            result = request => result,
            _ = async { while !cancel.load(Ordering::Relaxed) { tokio::time::sleep(Duration::from_millis(100)).await; } } => {
                Err("Génération arrêtée côté application. Le fournisseur peut néanmoins facturer une requête déjà envoyée.".into())
            }
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn official_urls() {
        assert_eq!(Provider::OpenAI.base("").unwrap(), "https://api.openai.com/v1");
        assert_eq!(Provider::Xai.base("").unwrap(), "https://api.x.ai/v1");
        assert!(Provider::OpenCode.base("").is_err());
    }
    #[test] fn validates_custom_url() {
        assert!(Provider::Custom.base("http://example.org/v1").is_err());
        assert!(Provider::Custom.base("https://foo:secret@example.org/v1").is_err());
        assert!(Provider::Custom.base("https://example.org/v1?key=x").is_err());
        assert_eq!(Provider::Custom.base("https://example.org/v1/").unwrap(), "https://example.org/v1");
    }
    #[test] fn filters_catalog() {
        assert_eq!(parse_models(&json!({"data":[{"id":"gpt-chat"},{"id":"embedding-v1"},{"id":"gpt-chat"},{"id":"gpt-image-1"}]})).unwrap(), vec!["gpt-chat"]);
    }
}
