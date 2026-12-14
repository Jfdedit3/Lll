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
    fn catalog_id(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some("openrouter"), Self::OpenAI => Some("openai"),
            Self::Xai => Some("xai"), Self::Gemini => Some("google"),
            Self::DeepSeek => Some("deepseek"), Self::Groq => Some("groq"),
            Self::Mistral => Some("mistral"), _ => None,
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
#[derive(Default)]
pub struct ModelCatalog {
    pub ids: Vec<String>,
    pub unverified: Vec<String>,
    pub note: String,
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}
fn text_model(id: &str, m: &Value) -> bool {
    // Prefer actual modality metadata; use conservative name checks only if absent.
    if let Some(outputs) = m.get("output_modalities").or_else(||m.pointer("/modalities/output")).and_then(Value::as_array) {
        return outputs.iter().any(|v| v.as_str()==Some("text"));
    }
    if let Some(kind) = m.get("type").and_then(Value::as_str) {
        if matches!(kind,"embedding"|"image"|"image-generation"|"video"|"video-generation"|"audio"|"speech"|"transcription"|"moderation"|"rerank"|"realtime") {return false;}
    }
    let id = id.to_ascii_lowercase();
    !["embedding","moderation","whisper","tts-","dall-e","gpt-image","grok-imagine","realtime","rerank","transcribe","sora"].iter().any(|x| id.contains(x))
}
fn parse_models(data: &Value) -> backend::Result<Vec<String>> {
    let arr = data.get("data").or_else(||data.get("models")).and_then(Value::as_array).or_else(||data.as_array()).ok_or("Catalogue API invalide.")?;
    let mut ids = Vec::new();
    for m in arr {
        let Some(id) = m.get("id").and_then(Value::as_str) else {continue;};
        if !valid_id(id) || !text_model(id,m) {continue;}
        ids.push(id.to_owned());
        if let Some(aliases)=m.get("aliases").and_then(Value::as_array) {
            for alias in aliases.iter().filter_map(Value::as_str).filter(|s|valid_id(s)) {
                ids.push(alias.to_owned());
            }
        }
    }
    ids.sort(); ids.dedup();
    if ids.is_empty() { return Err("Aucun modèle textuel détecté dans le catalogue API.".into()); }
    Ok(ids)
}
fn parse_public_catalog(data: &Value, provider: &str) -> backend::Result<Vec<String>> {
    let models = data.get(provider).and_then(|v|v.get("models")).and_then(Value::as_object).ok_or("Fournisseur absent du catalogue public.")?;
    let mut ids: Vec<String> = models.iter().filter_map(|(id,m)| {
        let id=m.get("id").and_then(Value::as_str).unwrap_or(id);
        if valid_id(id)&&text_model(id,m) {Some(id.to_owned())} else {None}
    }).collect();
    ids.sort(); ids.dedup();
    Ok(ids)
}
async fn fetch_catalog(http: &reqwest::Client, url: &str, key: Option<&str>) -> backend::Result<Value> {
    let mut req=http.get(url).timeout(Duration::from_secs(25));
    if let Some(key)=key {req=req.bearer_auth(key);}
    let r=req.send().await.map_err(|_|"Impossible de joindre le catalogue API (réseau ou délai dépassé).")?;
    response(r).await
}
pub fn models(provider: Provider, custom: &str) -> backend::Result<ModelCatalog> {
    if provider == Provider::OpenCode {
        return Ok(ModelCatalog{ids:backend::models()?,..Default::default()});
    }
    let base = provider.base(custom)?;
    let key = provider.key(custom)?;
    runtime()?.block_on(async {
        let http=client()?;
        let ordinary=async {
            parse_models(&fetch_catalog(&http,&format!("{base}/models"),Some(&key)).await?)
        };
        let detailed=async {
            if provider==Provider::Xai {
                parse_models(&fetch_catalog(&http,&format!("{base}/language-models"),Some(&key)).await?)
            } else {Ok(Vec::new())}
        };
        // Public metadata only; no provider credentials are sent to Models.dev.
        let public=async {
            if let Some(id)=provider.catalog_id() {
                parse_public_catalog(&fetch_catalog(&http,"https://models.dev/api.json",None).await?,id)
            } else {Ok(Vec::new())}
        };
        let (ordinary,detailed,public)=tokio::join!(ordinary,detailed,public);
        let mut verified=Vec::new();
        let mut warnings=Vec::new();
        match ordinary {Ok(ids)=>verified.extend(ids),Err(e)=>warnings.push(format!("API /models : {e}"))}
        match detailed {Ok(ids)=>verified.extend(ids),Err(e)=>warnings.push(format!("API language-models : {e}"))}
        verified.sort();verified.dedup();
        let mut unverified=match public {Ok(ids)=>ids,Err(e)=>{warnings.push(format!("Catalogue public : {e}"));Vec::new()}};
        unverified.retain(|id|verified.binary_search(id).is_err());
        let mut ids=verified.clone();
        ids.extend(unverified.iter().cloned());ids.sort();ids.dedup();
        if ids.is_empty() {return Err(format!("Aucun modèle chargé. {} Vous pouvez saisir un ID manuellement.",warnings.join(" | ")));}
        let mut note=format!("{} identifiants API · {} entrées du catalogue public non vérifiées. Les alias peuvent désigner le même modèle.",verified.len(),unverified.len());
        if !warnings.is_empty(){note.push_str(" ");note.push_str(&warnings.join(" | "));}
        Ok(ModelCatalog{ids,unverified,note})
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
    #[test] fn includes_xai_aliases_and_detailed_models() {
        let data=json!({"models":[{"id":"grok-version","aliases":["grok","grok-latest"],"output_modalities":["text"]},{"id":"image","output_modalities":["image"]}]});
        assert_eq!(parse_models(&data).unwrap(),vec!["grok","grok-latest","grok-version"]);
    }
    #[test] fn public_catalog_parsing() {
        let data=json!({"xai":{"models":{"grok-a":{"id":"grok-a","modalities":{"output":["text"]}},"grok-b":{"id":"grok-b","modalities":{"output":["image"]}}}}});
        assert_eq!(parse_public_catalog(&data,"xai").unwrap(),vec!["grok-a"]);
    }
    #[test] fn filters_catalog() {
        assert_eq!(parse_models(&json!({"data":[{"id":"gpt-chat"},{"id":"embedding-v1"},{"id":"gpt-chat"},{"id":"gpt-image-1"}]})).unwrap(), vec!["gpt-chat"]);
    }
}
