use crate::mac::El;

pub fn before(max: usize) -> Option<String> {
    let info = crate::mac::window_info(crate::winutil::foreground().hwnd)?;
    let el = El::app(info.pid).child("AXFocusedUIElement")?;
    if el.str("AXSubrole") == "AXSecureTextField" {
        return None;
    }
    let at = el.selection()?;
    let text: Vec<u16> = el.str("AXValue").encode_utf16().take(at).collect();
    if text.len() < at {
        return None;
    }
    Some(String::from_utf16_lossy(&text[at.saturating_sub(max)..]))
}

fn focused(pid: i32) -> Option<El> {
    let el = El::app(pid).child("AXFocusedUIElement")?;
    if el.str("AXSubrole") == "AXSecureTextField" {
        return None;
    }
    Some(el)
}

/// Место вставки: якоря по краям (до и после вставленного) и программа, в поле которой смотрим.
pub struct Spot {
    pid: i32,
    prefix: String,
    suffix: String,
}

impl Spot {
    pub fn new(inserted: &str, anchor: usize) -> Option<Spot> {
        let info = crate::mac::window_info(crate::winutil::foreground().hwnd)?;
        let el = focused(info.pid)?;
        let value = el.str("AXValue");
        let caret = el.selection()?;
        // selection() возвращает место в знаках UTF-16 — переводим в знаки строки
        let units: Vec<u16> = value.encode_utf16().collect();
        if caret > units.len() {
            return None;
        }
        let chars: Vec<char> = value.chars().collect();
        let caret_char = String::from_utf16_lossy(&units[..caret]).chars().count().min(chars.len());
        let start = caret_char.saturating_sub(inserted.chars().count());
        if !inserted.is_empty() {
            let region: String = chars[start..caret_char].iter().collect();
            if region.trim_end() != inserted.trim_end() {
                return None;
            }
        }
        let prefix: String = chars[start.saturating_sub(anchor)..start].iter().collect();
        let suffix: String = chars[caret_char..(caret_char + anchor).min(chars.len())].iter().collect();
        Some(Spot { pid: info.pid, prefix, suffix })
    }

    pub fn read(&self) -> Option<(String, String, String)> {
        let el = focused(self.pid)?;
        let value = el.str("AXValue");
        let i = value.find(&self.prefix)?;
        let after = &value[i + self.prefix.len()..];
        let middle = if self.suffix.is_empty() {
            after.to_string()
        } else if let Some(r) = after.strip_suffix(&self.suffix) {
            r.to_string()
        } else {
            let j = after.find(&self.suffix)?;
            after[..j].to_string()
        };
        Some((self.prefix.clone(), middle, self.suffix.clone()))
    }
}
