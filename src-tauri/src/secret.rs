//! Ключ Groq — только в Windows Credential Manager или macOS Keychain (запись «Voxly/groq»). Никогда не логируется.

const TARGET: &str = "Voxly/groq";

#[cfg_attr(windows, path = "win/secret.rs")]
#[cfg_attr(target_os = "macos", path = "mac/secret.rs")]
mod os;

pub fn read() -> Option<String> {
    os::read(TARGET).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn write(key: &str) -> Result<(), String> {
    os::write(TARGET, key.trim())
}

pub fn delete() {
    os::delete(TARGET);
}

/// Ключ Groq и ключи других сервисов, которые хранили версии с агентом (0.3).
pub fn delete_all() {
    delete();
    for p in ["openrouter", "openai", "anthropic", "gemini"] {
        os::delete(&format!("Voxly/{p}"));
    }
}

/// Похоже ли на ключ Groq (без сети).
pub fn looks_valid(k: &str) -> bool {
    let k = k.trim();
    k.len() >= 20 && k.starts_with("gsk_") && !k.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    #[test]
    fn key_format() {
        assert!(super::looks_valid(" gsk_abcdefghijklmnopqrstuvwxyz "));
        for bad in ["", "gsk_short", "sk-or-v1-abcdefghijklmnop", "gsk_abc defghijklmnopqrstuv"] {
            assert!(!super::looks_valid(bad));
        }
    }
}
