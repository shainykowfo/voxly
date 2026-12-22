//! Ключи провайдеров — только в Windows Credential Manager (Generic credential «Voxly/<provider>»).
//! Никогда не логируются. Groq — «Voxly/groq» (совместимо с 0.2).
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Security::Credentials::*;

pub const PROVIDERS: &[&str] = &["groq", "openrouter", "openai", "anthropic", "gemini", "ollama"];

fn target_of(provider: &str) -> Option<String> {
    let p = provider.trim().to_lowercase();
    if PROVIDERS.contains(&p.as_str()) && p != "ollama" {
        Some(format!("Voxly/{p}"))
    } else {
        None
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn read(provider: &str) -> Option<String> {
    let target = wide(&target_of(provider)?);
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 || p.is_null() {
            return None;
        }
        let c = &*p;
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let s = String::from_utf8_lossy(blob).trim().to_string();
        CredFree(p as *const _);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

pub fn write(provider: &str, key: &str) -> Result<(), String> {
    let target = wide(&target_of(provider).ok_or("Unknown provider")?);
    let user = wide("voxly");
    let blob = key.trim().as_bytes().to_vec();
    unsafe {
        let mut c: CREDENTIALW = std::mem::zeroed();
        c.Type = CRED_TYPE_GENERIC;
        c.TargetName = target.as_ptr() as *mut u16;
        c.UserName = user.as_ptr() as *mut u16;
        c.CredentialBlobSize = blob.len() as u32;
        c.CredentialBlob = blob.as_ptr() as *mut u8;
        c.Persist = CRED_PERSIST_LOCAL_MACHINE;
        c.LastWritten = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        if CredWriteW(&c, 0) == 0 {
            return Err(format!("Credential Manager write failed ({})", windows_sys::Win32::Foundation::GetLastError()));
        }
    }
    Ok(())
}

pub fn delete(provider: &str) {
    let Some(p) = target_of(provider) else { return };
    let target = wide(&p);
    unsafe {
        CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0);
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
