use windows::core::{Interface, Result};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationTextPattern, IUIAutomationTextRange, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_TextPatternId,
};

pub fn before(max: usize) -> Option<String> {
    let read = || -> Result<Option<String>> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let el = uia.GetFocusedElement()?;
            if el.CurrentIsPassword()?.as_bool() {
                return Ok(None);
            }
            let p: IUIAutomationTextPattern = el.GetCurrentPatternAs(UIA_TextPatternId)?;
            let sel = p.GetSelection()?;
            if sel.Length()? == 0 {
                return Ok(None);
            }
            // выделенное вставка заменит, поэтому смотрим на текст до него
            let at = sel.GetElement(0)?;
            let r = at.Clone()?;
            r.MoveEndpointByRange(TextPatternRangeEndpoint_End, &at, TextPatternRangeEndpoint_Start)?;
            r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -(max as i32))?;
            Ok(Some(r.GetText(max as i32 * 2)?.to_string()))
        }
    };
    read().ok().flatten()
}

/// Место вставки в поле. Диапазон UI Automation сам следует за правкой текста внутри него,
/// поэтому человек может менять слова, а якоря по краям остаются на месте.
pub struct Spot {
    _pattern: IUIAutomationTextPattern,
    range: IUIAutomationTextRange,
    prefix: String,
    suffix: String,
}

fn uia() -> Result<IUIAutomation> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        // чужая программа может не ответить: не ждём дольше секунды
        if let Ok(u2) = uia.cast::<IUIAutomation2>() {
            let _ = u2.SetTransactionTimeout(1000);
        }
        Ok(uia)
    }
}

impl Spot {
    pub fn new(inserted: &str, anchor: usize) -> Option<Spot> {
        let read = || -> Result<Option<Spot>> {
            let uia = uia()?;
            let el = unsafe { uia.GetFocusedElement()? };
            if unsafe { el.CurrentIsPassword()? }.as_bool() {
                return Ok(None);
            }
            let p: IUIAutomationTextPattern = unsafe { el.GetCurrentPatternAs(UIA_TextPatternId)? };
            let sel = unsafe { p.GetSelection()? };
            if unsafe { sel.Length()? } == 0 {
                return Ok(None);
            }
            let at = unsafe { sel.GetElement(0)? };
            let r = unsafe { at.Clone()? };
            // курсор после вставки стоит в конце вставленного текста: берём окно [курсор − якорь − вставленное, курсор + якорь]
            unsafe { r.MoveEndpointByRange(TextPatternRangeEndpoint_End, &at, TextPatternRangeEndpoint_Start)? };
            let back = anchor.saturating_add(inserted.encode_utf16().count()).min(i32::MAX as usize) as i32;
            let fwd = anchor.min(i32::MAX as usize) as i32;
            unsafe { r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -back)? };
            unsafe { r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, fwd)? };
            let window = unsafe { r.GetText(-1)?.to_string() };
            let Some((prefix, _region, suffix)) = split(&window, inserted, anchor) else { return Ok(None) };
            Ok(Some(Spot { _pattern: p, range: r, prefix, suffix }))
        };
        read().ok().flatten()
    }

    pub fn read(&self) -> Option<(String, String, String)> {
        let window = plain(&unsafe { self.range.GetText(-1) }.ok()?.to_string());
        // слева от места вставки текст не меняется: если якорь пропал, поле переписали
        let rest = window.strip_prefix(&self.prefix)?.to_string();
        let middle = if self.suffix.is_empty() {
            rest
        } else if let Some(r) = rest.strip_suffix(&self.suffix) {
            r.to_string()
        } else {
            let i = rest.find(&self.suffix)?;
            rest[..i].to_string()
        };
        Some((self.prefix.clone(), middle, self.suffix.clone()))
    }
}

fn plain(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn tail(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    c[c.len().saturating_sub(n)..].iter().collect()
}

/// Разделить прочитанное окно на «до», «вставленное» и «после».
fn split(window: &str, inserted: &str, anchor: usize) -> Option<(String, String, String)> {
    let w = plain(window);
    if w.trim().is_empty() {
        return None;
    }
    let ins = plain(inserted);
    let find = |needle: &str| -> Option<(String, String, String)> {
        if needle.is_empty() {
            return None;
        }
        let i = w.find(needle)?;
        let (a, b) = w.split_at(i);
        let (m, c) = b.split_at(needle.len());
        Some((tail(a, anchor), m.to_string(), head(c, anchor)))
    };
    if let Some(x) = find(&ins) {
        return Some(x);
    }
    // провайдер мог добавить пробел или знак в конце вставленного
    let t = ins.trim();
    if t != ins {
        if let Some(x) = find(t) {
            return Some(x);
        }
    }
    // вставленное не нашли: делим окно по якорям
    let chars: Vec<char> = w.chars().collect();
    if chars.len() <= anchor * 2 {
        return None;
    }
    let prefix: String = chars[..anchor].iter().collect();
    let suffix: String = chars[chars.len() - anchor..].iter().collect();
    let region: String = chars[anchor..chars.len() - anchor].iter().collect();
    Some((prefix, region, suffix))
}
