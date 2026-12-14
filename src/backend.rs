use std::{fs, io::Read, path::PathBuf, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread, time::{Duration, Instant}};
#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub type Result<T> = std::result::Result<T, String>;

pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("OpenChatStudio")
}
fn cli() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("opencode.exe")))
        .filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("opencode.exe"))
}
fn workdir() -> Result<PathBuf> {
    let path = data_dir().join("chat-engine");
    fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    // V2 configuration: a dedicated chat agent must not execute tools.
    let config = serde_json::json!({
        "share": "disabled",
        "snapshots": false,
        "default_agent": "studio-chat",
        "permissions": [{"action":"*","resource":"*","effect":"deny"}],
        "agents": {"studio-chat": {
            "description": "Conversation only",
            "mode": "primary",
            "system": "You are a conversational assistant. Reply to the user directly, without using tools.",
            "permissions": [{"action":"*","resource":"*","effect":"deny"}]
        }}
    });
    fs::write(path.join("opencode.json"), config.to_string()).map_err(|e| e.to_string())?;
    Ok(path)
}
fn command() -> Result<Command> {
    let mut cmd = Command::new(cli());
    cmd.current_dir(workdir()?).stdin(Stdio::null());
    cmd.env_remove("OPENCODE_DISABLE_FREE_MODELS").env("NO_COLOR", "1");
    Ok(cmd)
}
pub fn login() -> Result<()> {
    let mut cmd = command()?;
    cmd.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    #[cfg(windows)]
    cmd.creation_flags(0x10);
    cmd.args(["auth", "login", "opencode"]).spawn().map(|_| ()).map_err(|e| e.to_string())
}
pub fn strip_terminal_codes(input: &str) -> String {
    let mut result = String::new();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.next() {
                Some('[') => {
                    for ch in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&ch) { break; }
                    }
                }
                Some(']') => {
                    while let Some(ch) = chars.next() {
                        if ch == '\x07' { break; }
                        if ch == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next(); break;
                        }
                    }
                }
                _ => {}
            }
        } else if !c.is_control() || matches!(c, '\n' | '\t') {
            result.push(c);
        }
    }
    result
}
fn format_failure(detail: &str, status: &str) -> String {
    let clean = strip_terminal_codes(detail);
    let lower = clean.to_ascii_lowercase();
    if lower.contains("free usage limit reached") || lower.contains("free usage limit exceeded") {
        return "Quota gratuit OpenCode atteint. Choisissez un autre modèle gratuit disponible, puis cliquez sur Réessayer, ou attendez le renouvellement du quota. Plusieurs modèles peuvent partager la même limite. Aucun modèle payant ne sera utilisé automatiquement.".into();
    }
    if lower.contains("rate limit") || lower.contains("too many requests") {
        return "OpenCode signale une limite de requêtes. Réessayez plus tard, sans changer automatiquement de fournisseur.".into();
    }
    format!("OpenCode ({status}) : {}", clean.trim())
}
fn run(args: &[&str], cancel: &AtomicBool, timeout: Duration) -> Result<String> {
    let mut cmd = command()?;
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|e| format!("OpenCode indisponible : {e}. Réinstallez Open Chat Studio."))?;
    let mut out = child.stdout.take().ok_or("stdout absent")?;
    let mut err = child.stderr.take().ok_or("stderr absent")?;
    let a = thread::spawn(move || { let mut buf = Vec::new(); let _ = out.read_to_end(&mut buf); buf });
    let b = thread::spawn(move || { let mut buf = Vec::new(); let _ = err.read_to_end(&mut buf); buf });
    let start = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Relaxed) || start.elapsed() > timeout {
            let _ = child.kill(); let _ = child.wait();
            return Err(if cancel.load(Ordering::Relaxed) {"Génération arrêtée.".into()} else {"Délai OpenCode dépassé.".into()});
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => thread::sleep(Duration::from_millis(80)),
            Err(e) => { let _ = child.kill(); let _ = child.wait(); return Err(e.to_string()); }
        }
    };
    let stdout = strip_terminal_codes(&String::from_utf8_lossy(&a.join().unwrap_or_default())).trim().to_owned();
    let stderr = strip_terminal_codes(&String::from_utf8_lossy(&b.join().unwrap_or_default())).trim().to_owned();
    if !status.success() {
        let detail = format!("{stderr}\n{stdout}");
        return Err(format_failure(&detail, &status.to_string()));
    }
    if stdout.is_empty() { return Err(format!("Réponse vide. {stderr}")); }
    Ok(stdout)
}
pub fn is_free(id: &str) -> bool {
    let Some((provider, model)) = id.split_once('/') else { return false; };
    matches!(provider, "opencode" | "opencode-go") &&
        !model.is_empty() &&
        model.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_')) &&
        model.ends_with("-free")
}
fn parse_models(text: &str) -> Vec<String> {
    let mut models: Vec<_> = text.split_whitespace()
        .map(|s| s.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_'))
        .filter(|s| is_free(s)).map(str::to_owned).collect();
    models.sort(); models.dedup(); models
}
pub fn models() -> Result<Vec<String>> {
    let output = run(&["models"], &AtomicBool::new(false), Duration::from_secs(90))?;
    let models = parse_models(&output);
    if models.is_empty() { return Err("Aucun modèle explicitement gratuit trouvé. Connectez-vous à OpenCode si nécessaire, puis actualisez.".into()); }
    Ok(models)
}
pub fn reply(model: &str, transcript: &str, cancel: Arc<AtomicBool>) -> Result<String> {
    if !is_free(model) { return Err("Seuls les modèles OpenCode identifiés par -free sont autorisés.".into()); }
    // Windows limits the length of a process command line; retain recent context.
    let prompt = format!("Continue the following conversation. Answer the last user message directly.\n\n{transcript}");
    if prompt.encode_utf16().count() > 12000 { return Err("Conversation trop longue : ouvrez un nouveau chat ou réduisez le document.".into()); }
    // Explicit model selection; never retry with a paid model.
    let output = run(&["run", "--standalone", "--archived", "--agent", "studio-chat", "--model", model, &prompt], &cancel, Duration::from_secs(300))?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn filters_paid_and_other_providers() {
        assert_eq!(parse_models("opencode/iceman-free\nopencode/paid\nopenrouter/foo-free\nopencode/iceman-free\nopencode-go/test-free"), vec!["opencode-go/test-free", "opencode/iceman-free"]);
    }
    #[test] fn removes_ansi_and_osc() {
        assert_eq!(strip_terminal_codes("\x1b[91mErreur\x1b[0m\n\x1b]0;title\x07OK"), "Erreur\nOK");
        assert_eq!(strip_terminal_codes("Bonjour \u{1f600}\n"), "Bonjour \u{1f600}\n");
    }
    #[test] fn explains_quota() {
        let error = format_failure("\x1b[91mError: Free usage limit reached.\x1b[0m", "1");
        assert!(error.contains("Quota gratuit"));
        assert!(!error.contains('\x1b'));
    }
    #[test] fn rejects_injection() {
        assert!(!is_free("opencode/foo-free --auto"));
        assert!(!is_free("opencode/paid"));
    }
}
