//! Синтетический ввод в macOS: CGEvent. Свои события помечены, чтобы перехватчик их пропускал.
use crate::keys::*;
use crate::mac::*;
use std::time::Duration;

/// Метка наших событий (поле eventSourceUserData).
pub const OWN: i64 = 0x564F58;

/// Код клавиши macOS (положение на клавиатуре) ↔ общий код.
const KEYS: &[(u16, u16)] = &[
    (0, 0x41), (1, 0x53), (2, 0x44), (3, 0x46), (4, 0x48), (5, 0x47), (6, 0x5A), (7, 0x58), (8, 0x43), (9, 0x56), (11, 0x42), (12, 0x51), (13, 0x57), (14, 0x45), (15, 0x52),
    (16, 0x59), (17, 0x54), (31, 0x4F), (32, 0x55), (34, 0x49), (35, 0x50), (37, 0x4C), (38, 0x4A), (40, 0x4B), (45, 0x4E), (46, 0x4D),
    (29, 0x30), (18, 0x31), (19, 0x32), (20, 0x33), (21, 0x34), (23, 0x35), (22, 0x36), (26, 0x37), (28, 0x38), (25, 0x39),
    (24, VK_OEM_PLUS), (27, VK_OEM_MINUS), (30, VK_OEM_6), (33, VK_OEM_4), (39, VK_OEM_7), (41, VK_OEM_1), (42, VK_OEM_5), (43, VK_OEM_COMMA), (44, VK_OEM_2), (47, VK_OEM_PERIOD), (50, VK_OEM_3),
    (36, VK_RETURN), (76, VK_RETURN), (48, VK_TAB), (49, VK_SPACE), (51, VK_BACK), (53, VK_ESCAPE), (117, VK_DELETE), (114, VK_INSERT),
    (115, VK_HOME), (119, VK_END), (116, VK_PRIOR), (121, VK_NEXT), (123, VK_LEFT), (124, VK_RIGHT), (125, VK_DOWN), (126, VK_UP),
    (122, VK_F1), (120, VK_F1 + 1), (99, VK_F1 + 2), (118, VK_F1 + 3), (96, VK_F1 + 4), (97, VK_F1 + 5), (98, VK_F1 + 6), (100, VK_F1 + 7), (101, VK_F1 + 8), (109, VK_F1 + 9),
    (103, VK_F1 + 10), (111, VK_F1 + 11), (105, VK_F1 + 12), (107, VK_F1 + 13), (113, VK_F1 + 14), (106, VK_F1 + 15), (64, VK_F1 + 16), (79, VK_F1 + 17), (80, VK_F1 + 18), (90, VK_F1 + 19),
    (82, VK_NUMPAD0), (83, VK_NUMPAD0 + 1), (84, VK_NUMPAD0 + 2), (85, VK_NUMPAD0 + 3), (86, VK_NUMPAD0 + 4), (87, VK_NUMPAD0 + 5), (88, VK_NUMPAD0 + 6), (89, VK_NUMPAD0 + 7), (91, VK_NUMPAD0 + 8), (92, VK_NUMPAD0 + 9),
    (59, VK_LCONTROL), (62, VK_RCONTROL), (58, VK_LMENU), (61, VK_RMENU), (56, VK_LSHIFT), (60, VK_RSHIFT), (55, VK_LWIN), (54, VK_RWIN), (57, VK_CAPITAL),
];

pub fn vk_of_mac(code: u16) -> Option<u16> {
    KEYS.iter().find(|(m, _)| *m == code).map(|(_, v)| *v)
}

fn mac_of(vk: u16) -> Option<u16> {
    KEYS.iter().find(|(_, v)| *v == vk).map(|(m, _)| *m)
}

/// Отправить событие со своей меткой и освободить его.
fn post(make: impl FnOnce(SourceRef) -> EventRef) {
    unsafe {
        let src = CGEventSourceCreate(-1);
        let ev = make(src);
        if !ev.is_null() {
            CGEventSetIntegerValueField(ev, FIELD_USER, OWN);
            CGEventPost(0, ev);
            CFRelease(ev);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

fn key(code: u16, down: bool, flags: u64) {
    post(|s| unsafe {
        let ev = CGEventCreateKeyboardEvent(s, code, down);
        if !ev.is_null() {
            CGEventSetFlags(ev, (CGEventGetFlags(ev) & !(SHIFT | CONTROL | OPTION | COMMAND)) | flags);
        }
        ev
    });
}

fn stroke(code: u16, flags: u64) {
    key(code, true, flags);
    std::thread::sleep(Duration::from_millis(8));
    key(code, false, flags);
}

/// Cmd + буква.
pub fn command(letter: u8) {
    if let Some(c) = mac_of(letter as u16) {
        stroke(c, COMMAND);
    }
}

/// Громкость и плеер: системные клавиши, у них нет кодов клавиатуры.
fn media(vk: u16) -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSPoint;
    let k: isize = match vk {
        VK_VOLUME_UP => 0,
        VK_VOLUME_DOWN => 1,
        VK_VOLUME_MUTE => 7,
        VK_MEDIA_PLAY_PAUSE | VK_MEDIA_STOP => 16,
        VK_MEDIA_NEXT_TRACK => 17,
        VK_MEDIA_PREV_TRACK => 18,
        _ => return false,
    };
    objc2::rc::autoreleasepool(|_| {
        for state in [0xAisize, 0xB] {
            unsafe {
                let ev: *mut AnyObject = msg_send![class!(NSEvent), otherEventWithType: 14usize, location: NSPoint::new(0.0, 0.0), modifierFlags: (state as usize) << 8, timestamp: 0.0f64, windowNumber: 0isize, context: std::ptr::null::<AnyObject>(), subtype: 8i16, data1: (k << 16) | (state << 8), data2: -1isize];
                if ev.is_null() {
                    return;
                }
                let cg: *mut CGEventOpaque = msg_send![ev, CGEvent];
                CGEventPost(0, cg as EventRef);
            }
        }
    });
    true
}

/// Тип CGEvent для msg_send: Objective-C проверяет подпись метода.
#[repr(C)]
struct CGEventOpaque {
    _p: [u8; 0],
}
unsafe impl objc2::encode::RefEncode for CGEventOpaque {
    const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
}

/// «ctrl+shift+t», «cmd+c», «enter». Модель и готовые команды пишут сочетания Windows, поэтому
/// ctrl здесь значит Command (кроме Ctrl+Tab), а «control» — настоящий Control.
pub fn press(spec: &str) -> Result<(), String> {
    for combo in spec.split_whitespace() {
        let combo = combo.to_lowercase();
        let combo = match combo.as_str() {
            "alt+left" => "cmd+[",
            "alt+right" => "cmd+]",
            "alt+f4" => "cmd+q",
            "f5" => "cmd+r",
            c => c,
        };
        let parts: Vec<&str> = combo.split('+').filter(|s| !s.is_empty()).collect();
        let tab = parts.last() == Some(&"tab");
        let mut flags = 0u64;
        let mut main = None;
        for p in &parts {
            match *p {
                "ctrl" | "strg" if !tab => flags |= COMMAND,
                "ctrl" | "strg" | "control" => flags |= CONTROL,
                "cmd" | "command" | "win" | "windows" | "meta" | "super" => flags |= COMMAND,
                "alt" | "option" | "opt" => flags |= OPTION,
                "shift" => flags |= SHIFT,
                "[" => main = Some(VK_OEM_4),
                "]" => main = Some(VK_OEM_6),
                k => main = Some(vk_of(k).ok_or_else(|| format!("Unknown key «{k}»"))?),
            }
        }
        let Some(vk) = main else { continue };
        if !media(vk) {
            stroke(mac_of(vk).ok_or_else(|| format!("No such key on a Mac: «{combo}»"))?, flags);
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Ok(())
}

/// Печать текста (любой язык) без буфера обмена. Перевод строки = Shift+Enter (в чатах не отправляет).
pub fn type_text(text: &str) {
    for ch in text.chars().filter(|c| *c != '\r') {
        if ch == '\n' {
            stroke(36, SHIFT);
        } else {
            let mut buf = [0u16; 2];
            let units = ch.encode_utf16(&mut buf);
            for down in [true, false] {
                post(|s| unsafe {
                    let ev = CGEventCreateKeyboardEvent(s, 0, down);
                    if !ev.is_null() {
                        CGEventSetFlags(ev, 0);
                        CGEventKeyboardSetUnicodeString(ev, units.len(), units.as_ptr());
                    }
                    ev
                });
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn mouse(kind: u32, x: i32, y: i32, button: u32, clicks: i64) {
    post(|s| unsafe {
        let ev = CGEventCreateMouseEvent(s, kind, Point { x: x as f64, y: y as f64 }, button);
        if !ev.is_null() {
            CGEventSetIntegerValueField(ev, FIELD_CLICKS, clicks);
        }
        ev
    });
}

pub fn move_to(x: i32, y: i32) {
    mouse(5, x, y, 0, 0);
}

pub fn cursor_pos() -> (i32, i32) {
    unsafe {
        let ev = CGEventCreate(std::ptr::null_mut());
        if ev.is_null() {
            return (0, 0);
        }
        let p = CGEventGetLocation(ev);
        CFRelease(ev);
        (p.x as i32, p.y as i32)
    }
}

/// (кнопка, нажать, отпустить, вести)
fn button_of(name: &str) -> Option<(u32, u32, u32, u32)> {
    Some(match name {
        "left" => (0, 1, 2, 6),
        "right" => (1, 3, 4, 7),
        "middle" => (2, 25, 26, 27),
        _ => return None,
    })
}

/// Клик в точках экрана. button: left|right|middle.
pub fn click(x: i32, y: i32, button: &str, double: bool) {
    let (b, down, up, _) = button_of(button).unwrap_or((0, 1, 2, 6));
    move_to(x, y);
    std::thread::sleep(Duration::from_millis(40));
    for n in 1..=if double { 2 } else { 1 } {
        mouse(down, x, y, b, n);
        std::thread::sleep(Duration::from_millis(20));
        mouse(up, x, y, b, n);
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn wheel(vertical: i32, horizontal: i32, notches: i32) {
    for k in 0..notches.clamp(1, 30) {
        std::thread::sleep(Duration::from_millis(if k == 0 { 40 } else { 28 }));
        post(|s| unsafe { CGEventCreateScrollWheelEvent2(s, 1, 2, vertical * 3, horizontal * 3, 0) });
    }
}

pub fn scroll(down: bool, notches: i32) {
    wheel(if down { -1 } else { 1 }, 0, notches);
}

pub fn hscroll(right: bool, notches: i32) {
    wheel(0, if right { -1 } else { 1 }, notches);
}

/// Перетаскивание мышью: зажать кнопку в (x1,y1), провести шагами до (x2,y2), отпустить.
pub fn drag(x1: i32, y1: i32, x2: i32, y2: i32, button: &str) -> Result<(), String> {
    let (b, down, up, moved) = button_of(button).ok_or_else(|| format!("Unknown mouse button «{button}» (use left, right or middle)."))?;
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    move_to(x1, y1);
    pause(70);
    mouse(down, x1, y1, b, 1);
    pause(70);
    const STEPS: i32 = 14;
    for k in 1..=STEPS {
        let t = k as f64 / STEPS as f64;
        mouse(moved, x1 + ((x2 - x1) as f64 * t).round() as i32, y1 + ((y2 - y1) as f64 * t).round() as i32, b, 1);
        pause(14);
    }
    pause(70);
    mouse(up, x2, y2, b, 1);
    Ok(())
}

pub fn tap(vk: u16, times: u32) {
    let Some(code) = mac_of(vk) else { return };
    for _ in 0..times {
        stroke(code, 0);
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_table() {
        assert_eq!(vk_of_mac(61), Some(VK_RMENU));
        assert_eq!(mac_of(b'V' as u16), Some(9));
        assert_eq!(mac_of(VK_RETURN), Some(36));
        let mut codes: Vec<u16> = KEYS.iter().map(|k| k.0).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), KEYS.len());
    }
}
