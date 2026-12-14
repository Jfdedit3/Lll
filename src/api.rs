use crate::{backend, Message};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{sync::atomic::{AtomicBool, Ordering}, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    #[default] OpenCode, OpenRouter, OpenAI, Xai, Gemini, DeepSeek, Groq, Mistral, Ollama, Custom,
}
impl Provider {
    pub const ALL: [Self; 10] = [Self::OpenCode, Self::OpenRouter, Self::OpenAI, Self::Xai, Self::Gemini, Self::DeepSeek, Self::Groq, Self::Mistral, Self::Ollama, Self::Custom];
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode (gratuit)", Self::OpenRouter => "OpenRouter", Self::OpenAI => "OpenAI",
            Self::Xai => "xAI (Grok)", Self::Gemini => "Google Gemini", Self::DeepSeek => "DeepSeek",
            Self::Groq => "Groq", Self::Mistral => "Mistral AI", Self::Ollama => "Ollama (local)", Self::Custom => "API personnalisée",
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
            Self::Ollama => "http://127.0.0.1:11434",
            Self::Custom => custom.trim(),
        };
        let mut url = reqwest::Url::parse(raw).map_err(|_| "URL API invalide.")?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if (url.scheme() != "https" && !(url.scheme()=="http" && local && matches!(self,Self::Custom|Self::Ollama))) || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
            return Err("HTTPS obligatoire pour les API distantes. HTTP autorisé uniquement sur localhost, 127.0.0.1 ou [::1], sans identifiants ni paramètres.".into());
        }
        if url.scheme()=="http" && url.host_str()==Some("localhost") {
            url.set_host(Some("127.0.0.1")).map_err(|_|"Adresse locale invalide.")?;
        }
        if self==Self::Custom && local && url.scheme()=="http" && url.port_or_known_default()==Some(11434) && url.path()=="/" {
            url.set_path("/v1");
        }
        Ok(url.as_str().trim_end_matches('/').to_owned())
    }
    pub fn local_without_key(self, custom:&str)->bool {
        self==Self::Ollama || (self==Self::Custom && self.base(custom).is_ok_and(|base|base.starts_with("http://")))
    }
    fn auth(self,custom:&str)->backend::Result<Option<String>>{
        if self.local_without_key(custom){Ok(None)}else{self.key(custom).map(Some)}
    }
    fn entry(self, custom: &str) -> backend::Result<keyring::Entry> {
        let base = self.base(custom)?;
        keyring::Entry::new("OpenChatStudio", &format!("{self:?}:{base}")).map_err(|_| "Gestionnaire d’identifiants Windows indisponible.".into())
    }
    pub fn save_key(self, custom: &str, key: &str) -> backend::Result<()> {
        if self.local_without_key(custom){return Err("Aucune clé nécessaire pour cette connexion locale HTTP.".into());}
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
    pub fn connected(self, custom: &str) -> bool { self.base(custom).is_ok() && self.auth(custom).is_ok() }
}
fn client(local:bool) -> backend::Result<reqwest::Client> {
    let builder=reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::none());
    let builder=if local {builder.no_proxy()}else{builder};
    builder.build().map_err(|_| "Impossible d'initialiser la connexion API.".into())
}
fn runtime() -> backend::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| "Impossible d'initialiser le moteur réseau.".into())
}
fn diagnostic(data: &Value, key: Option<&str>) -> Option<String> {
    let msg = data.pointer("/error/message").and_then(Value::as_str)
        .or_else(|| data.get("error").and_then(Value::as_str))
        .or_else(|| data.get("message").and_then(Value::as_str))?;
    let mut clean = backend::strip_terminal_codes(msg);
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        clean = clean.replace(key, "[clé masquée]");
    }
    let clean: String = clean.chars().filter(|c| !c.is_control() || *c == '\n').take(600).collect();
    if clean.trim().is_empty() {None} else {Some(clean)}
}
async fn response(r: reqwest::Response, key: Option<&str>) -> backend::Result<Value> {
    let status = r.status();
    if !status.is_success() {
        let msg = match status.as_u16() {
            401 => "Clé API refusée ou expirée.", 402 => "Crédit insuffisant ou paiement requis.",
            403 => "Accès refusé pour ce modèle ou ce compte.", 404 => "Modèle ou endpoint introuvable.",
            429 => "Quota ou limite de requêtes atteint.", 400 => "Requête refusée : vérifiez la compatibilité du modèle avec le chat.",
            503 => "Fournisseur temporairement indisponible.", _ => "Requête API échouée.",
        };
        // Only a bounded, structured diagnostic is shown locally, not the full HTTP body.
        // Auth errors and custom endpoints use the generic message.
        let detail = if status.as_u16() == 400 && key.is_some() {
            let mut r = r;
            let mut bytes = Vec::new();
            while let Ok(Some(chunk)) = r.chunk().await {
                if bytes.len().saturating_add(chunk.len()) > 32768 {break;}
                bytes.extend_from_slice(&chunk);
            }
            serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| diagnostic(&v,key))
        } else {None};
        return Err(match detail {
            Some(d)=>format!("{msg} (HTTP {status})\nDétail API : {d}"),
            None=>format!("{msg} (HTTP {status})"),
        });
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
    response(r, None).await
}
fn parse_ollama_models(data:&Value)->backend::Result<Vec<String>>{
    let arr=data.get("models").and_then(Value::as_array).ok_or("Catalogue Ollama invalide.")?;
    let mut ids:Vec<String>=arr.iter().filter_map(|m|m.get("name").and_then(Value::as_str).or_else(||m.get("model").and_then(Value::as_str)))
        .filter(|id|valid_id(id)&&text_model(id,&Value::Null)).map(str::to_owned).collect();
    ids.sort();ids.dedup();Ok(ids)
}
pub fn models(provider: Provider, custom: &str) -> backend::Result<ModelCatalog> {
    if provider == Provider::OpenCode {
        return Ok(ModelCatalog{ids:backend::models()?,..Default::default()});
    }
    let base = provider.base(custom)?;
    let key = provider.auth(custom)?;
    runtime()?.block_on(async {
        let http=client(provider.local_without_key(custom))?;
        if provider==Provider::Ollama {
            let data=fetch_catalog(&http,&format!("{base}/api/tags"),None).await.map_err(|e|format!("Ollama local indisponible : {e} Vérifiez que Ollama est lancé (ollama list)."))?;
            let ids=parse_ollama_models(&data)?;
            let note=if ids.is_empty(){"Aucun modèle détecté. Installez un modèle avec ollama pull, puis actualisez.".into()}else{format!("{} modèles détectés par le serveur Ollama local.",ids.len())};
            return Ok(ModelCatalog{ids,unverified:vec![],note});
        }
        let ordinary=async {
            parse_models(&fetch_catalog(&http,&format!("{base}/models"),key.as_deref()).await?)
        };
        let detailed=async {
            if provider==Provider::Xai {
                parse_models(&fetch_catalog(&http,&format!("{base}/language-models"),key.as_deref()).await?)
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
fn uses_responses(provider: Provider, model: &str) -> bool {
    provider == Provider::Xai && model.to_ascii_lowercase().contains("multi-agent")
}
fn request_body(provider: Provider, model: &str, messages: &[Message]) -> (&'static str, Value) {
    let input = messages.iter().map(|m| json!({"role": if m.user {"user"} else {"assistant"}, "content": m.text})).collect::<Vec<_>>();
    if provider==Provider::Ollama {
        ("api/chat",json!({"model":model,"messages":input,"stream":false}))
    } else if uses_responses(provider,model) {
        ("responses",json!({"model":model,"input":input,"stream":false,"store":false,"reasoning":{"effort":"low"}}))
    } else {
        ("chat/completions",json!({"model":model,"messages":input,"stream":false}))
    }
}
fn extract_reply(data: &Value, responses: bool) -> backend::Result<String> {
    if !responses {
        return data.pointer("/choices/0/message/content").and_then(Value::as_str).filter(|s| !s.trim().is_empty())
            .map(str::to_owned).ok_or_else(||"Le modèle n'a pas renvoyé de réponse textuelle compatible.".into());
    }
    if data.get("status").and_then(Value::as_str).is_some_and(|s|s!="completed") {
        return Err("La Responses API a retourné une réponse incomplète ou échouée. Réessayez sans appliquer de code partiel.".into());
    }
    let mut parts = Vec::new();
    if let Some(items)=data.get("output").and_then(Value::as_array) {
        for item in items {
            if item.get("type").and_then(Value::as_str)!=Some("message"){continue;}
            if item.get("role").and_then(Value::as_str)!=Some("assistant"){continue;}
            if let Some(content)=item.get("content").and_then(Value::as_array) {
                for part in content {
                    if part.get("type").and_then(Value::as_str)==Some("output_text") {
                        if let Some(text)=part.get("text").and_then(Value::as_str) {parts.push(text);}
                    }
                }
            }
        }
    }
    let output=parts.join("\n");
    if !output.trim().is_empty(){return Ok(output);}
    data.get("output_text").and_then(Value::as_str).filter(|s|!s.trim().is_empty()).map(str::to_owned)
        .ok_or_else(||"Responses API : aucun texte final de l'assistant.".into())
}
fn extract_ollama(data:&Value)->backend::Result<String>{
    if data.get("done").and_then(Value::as_bool)!=Some(true)||data.get("done_reason").and_then(Value::as_str)==Some("length"){
        return Err("Réponse Ollama incomplète. Aucun code partiel ne sera appliqué.".into());
    }
    data.pointer("/message/content").and_then(Value::as_str).filter(|s|!s.trim().is_empty()).map(str::to_owned)
        .ok_or_else(||"Ollama n'a pas renvoyé de texte final. Vérifiez le modèle sélectionné.".into())
}
pub fn reply(provider: Provider, custom: &str, model: &str, messages: &[Message], cancel: &AtomicBool) -> backend::Result<String> {
    let base = provider.base(custom)?;
    let key = provider.auth(custom)?;
    let (endpoint,body)=request_body(provider,model,messages);
    let local=provider.local_without_key(custom);
    runtime()?.block_on(async {
        let http = client(local)?;
        let request = async {
            let mut req=http.post(format!("{base}/{endpoint}")).json(&body)
                .timeout(Duration::from_secs(if local{600}else if endpoint=="responses"{300}else{180}));
            if let Some(key)=&key{req=req.bearer_auth(key);}
            let r=req.send().await.map_err(|_|format!("Impossible de joindre le fournisseur via /{endpoint} (réseau ou délai dépassé)."))?;
            let data = response(r,if provider==Provider::Custom{None}else{key.as_deref()}).await
                .map_err(|e|format!("/{endpoint} — {e}"))?;
            if provider==Provider::Ollama{extract_ollama(&data)}else{extract_reply(&data,endpoint=="responses")}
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
    #[test] fn routes_multi_agent_to_responses() {
        let messages=[Message{user:true,text:"test".into()}];
        let (endpoint,body)=request_body(Provider::Xai,"grok-4.20-multi-agent-latest",&messages);
        assert_eq!(endpoint,"responses");
        assert_eq!(body["input"][0]["content"],"test");
        assert_eq!(body["store"],false);
        assert!(body.get("messages").is_none());
        assert_eq!(request_body(Provider::Xai,"grok-4",&messages).0,"chat/completions");
        assert_eq!(request_body(Provider::OpenRouter,"x-ai/grok-4.20-multi-agent",&messages).0,"chat/completions");
    }
    #[test] fn parses_final_response_only() {
        let data=json!({"status":"completed","output":[{"type":"reasoning","content":[{"type":"output_text","text":"hidden"}]},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Bonjour"}]}]});
        assert_eq!(extract_reply(&data,true).unwrap(),"Bonjour");
        assert!(extract_reply(&json!({"status":"incomplete","output_text":"partial"}),true).is_err());
    }
    #[test] fn diagnostic_redacts_key() {
        assert_eq!(diagnostic(&json!({"error":{"message":"bad key test-secret"}}),Some("test-secret")).unwrap(),"bad key [clé masquée]");
    }
    #[test] fn ollama_urls_and_auth() {
        assert_eq!(Provider::Ollama.base("").unwrap(),"http://127.0.0.1:11434");
        assert_eq!(Provider::Custom.base("http://localhost:11434").unwrap(),"http://127.0.0.1:11434/v1");
        assert_eq!(Provider::Custom.base("http://[::1]:11434/v1").unwrap(),"http://[::1]:11434/v1");
        assert!(Provider::Custom.base("http://192.168.1.1:11434/v1").is_err());
        assert!(Provider::Custom.base("http://localhost.evil.test:11434").is_err());
        assert!(Provider::Ollama.auth("").unwrap().is_none());
        assert!(Provider::Custom.auth("http://localhost:11434").unwrap().is_none());
    }
    #[test] fn ollama_models_and_reply(){
        assert_eq!(parse_ollama_models(&json!({"models":[{"name":"qwen:7b"},{"model":"gemma:latest"}]})).unwrap(),vec!["gemma:latest","qwen:7b"]);
        assert!(parse_ollama_models(&json!({"models":[]})).unwrap().is_empty());
        assert_eq!(request_body(Provider::Ollama,"qwen:7b",&[]).0,"api/chat");
        assert_eq!(extract_ollama(&json!({"done":true,"message":{"content":"Salut"}})).unwrap(),"Salut");
        assert!(extract_ollama(&json!({"done":false,"message":{"content":"partial"}})).is_err());
    }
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
