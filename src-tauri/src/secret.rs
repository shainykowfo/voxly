//! Ключи провайдеров — только в Windows Credential Manager или macOS Keychain (запись «Voxly/<provider>»).
//! Никогда не логируются. Groq — «Voxly/groq» (совместимо с 0.2).

pub const PROVIDERS: &[&str] = &["groq", "openrouter", "openai", "anthropic", "gemini", "ollama"];

fn target_of(provider: &str) -> Option<String> {
    let p = provider.trim().to_lowercase();
    if PROVIDERS.contains(&p.as_str()) && p != "ollama" {
        Some(format!("Voxly/{p}"))
    } else {
        None
    }
}

#[cfg_attr(windows, path = "win/secret.rs")]
#[cfg_attr(target_os = "macos", path = "mac/secret.rs")]
mod os;

pub fn read(provider: &str) -> Option<String> {
    os::read(&target_of(provider)?).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn write(provider: &str, key: &str) -> Result<(), String> {
    os::write(&target_of(provider).ok_or("Unknown provider")?, key.trim())
}

pub fn delete(provider: &str) {
    if let Some(t) = target_of(provider) {
        os::delete(&t);
    }
}

/// Похоже ли на ключ провайдера (без сети): префикс и отсутствие пробелов.
pub fn looks_valid(provider: &str, k: &str) -> bool {
    let k = k.trim();
    if k.len() < 16 || k.contains(char::is_whitespace) {
        return false;
    }
    match provider.trim().to_lowercase().as_str() {
        "groq" => k.starts_with("gsk_"),
        "openrouter" => k.starts_with("sk-or-"),
        "openai" => k.starts_with("sk-") && !k.starts_with("sk-or-") && !k.starts_with("sk-ant-"),
        "anthropic" => k.starts_with("sk-ant-"),
        "gemini" => k.starts_with("AIza"),
        "ollama" => true,
        _ => false,
    }
}

/// Подсказка, какой префикс ждём (для сообщения об ошибке).
pub fn prefix_hint(provider: &str) -> &'static str {
    match provider.trim().to_lowercase().as_str() {
        "groq" => "gsk_…",
        "openrouter" => "sk-or-…",
        "openai" => "sk-…",
        "anthropic" => "sk-ant-…",
        "gemini" => "AIza…",
        _ => "…",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn targets() {
        assert_eq!(target_of("groq").as_deref(), Some("Voxly/groq"));
        assert_eq!(target_of("OpenRouter").as_deref(), Some("Voxly/openrouter"));
        assert_eq!(target_of("ollama"), None);
        assert_eq!(target_of("../x"), None);
        assert!(looks_valid("groq", "gsk_abcdefghijklmnopqrstuvwxyz"));
        assert!(looks_valid("openrouter", "sk-or-v1-abcdefghijklmnop"));
        assert!(!looks_valid("openrouter", "sk-abcdefghijklmnopqrst"));
        assert!(looks_valid("openai", "sk-proj-abcdefghijklmnop"));
        assert!(!looks_valid("openai", "sk-or-v1-abcdefghijklmnop"));
        assert!(looks_valid("anthropic", "sk-ant-api03-abcdefghijklmnop"));
        assert!(looks_valid("gemini", "AIzaSyabcdefghijklmnopqrstuvwxyz"));
        assert!(!looks_valid("gemini", "gsk_abcdefghijklmnopqrstuvwxyz"));
        assert!(!looks_valid("groq", "gsk_short"));
    }
}
