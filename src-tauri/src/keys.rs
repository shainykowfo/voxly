//! Коды клавиш (значения Windows Virtual-Key) — общий язык сочетаний для обеих систем. На macOS их переводит mac/input.rs.
pub const VK_BACK: u16 = 8;
pub const VK_TAB: u16 = 9;
pub const VK_RETURN: u16 = 13;
pub const VK_SHIFT: u16 = 16;
pub const VK_CONTROL: u16 = 17;
pub const VK_MENU: u16 = 18;
pub const VK_PAUSE: u16 = 19;
pub const VK_CAPITAL: u16 = 20;
pub const VK_ESCAPE: u16 = 27;
pub const VK_SPACE: u16 = 32;
pub const VK_PRIOR: u16 = 33;
pub const VK_NEXT: u16 = 34;
pub const VK_END: u16 = 35;
pub const VK_HOME: u16 = 36;
pub const VK_LEFT: u16 = 37;
pub const VK_UP: u16 = 38;
pub const VK_RIGHT: u16 = 39;
pub const VK_DOWN: u16 = 40;
pub const VK_SNAPSHOT: u16 = 44;
pub const VK_INSERT: u16 = 45;
pub const VK_DELETE: u16 = 46;
pub const VK_LWIN: u16 = 91;
pub const VK_RWIN: u16 = 92;
pub const VK_APPS: u16 = 93;
pub const VK_NUMPAD0: u16 = 96;
pub const VK_NUMPAD9: u16 = 105;
pub const VK_F1: u16 = 112;
pub const VK_F8: u16 = 119;
pub const VK_F9: u16 = 120;
pub const VK_F24: u16 = 135;
pub const VK_SCROLL: u16 = 145;
pub const VK_LSHIFT: u16 = 160;
pub const VK_RSHIFT: u16 = 161;
pub const VK_LCONTROL: u16 = 162;
pub const VK_RCONTROL: u16 = 163;
pub const VK_LMENU: u16 = 164;
pub const VK_RMENU: u16 = 165;
pub const VK_VOLUME_MUTE: u16 = 173;
pub const VK_VOLUME_DOWN: u16 = 174;
pub const VK_VOLUME_UP: u16 = 175;
pub const VK_MEDIA_NEXT_TRACK: u16 = 176;
pub const VK_MEDIA_PREV_TRACK: u16 = 177;
pub const VK_MEDIA_STOP: u16 = 178;
pub const VK_MEDIA_PLAY_PAUSE: u16 = 179;
pub const VK_OEM_1: u16 = 186;
pub const VK_OEM_PLUS: u16 = 187;
pub const VK_OEM_COMMA: u16 = 188;
pub const VK_OEM_MINUS: u16 = 189;
pub const VK_OEM_PERIOD: u16 = 190;
pub const VK_OEM_2: u16 = 191;
pub const VK_OEM_3: u16 = 192;
pub const VK_OEM_4: u16 = 219;
pub const VK_OEM_5: u16 = 220;
pub const VK_OEM_6: u16 = 221;
pub const VK_OEM_7: u16 = 222;

/// Имя клавиши от модели → код.
pub fn vk_of(name: &str) -> Option<u16> {
    let n = name.trim().to_lowercase();
    let n = n.as_str();
    Some(match n {
        "ctrl" | "control" | "strg" => VK_CONTROL,
        "shift" => VK_SHIFT,
        "alt" | "option" => VK_MENU,
        "win" | "windows" | "cmd" | "meta" | "super" => VK_LWIN,
        "enter" | "return" => VK_RETURN,
        "esc" | "escape" => VK_ESCAPE,
        "tab" => VK_TAB,
        "space" | "spacebar" => VK_SPACE,
        "backspace" | "back" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "insert" | "ins" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "pgup" => VK_PRIOR,
        "pagedown" | "pgdn" => VK_NEXT,
        "up" | "arrowup" => VK_UP,
        "down" | "arrowdown" => VK_DOWN,
        "left" | "arrowleft" => VK_LEFT,
        "right" | "arrowright" => VK_RIGHT,
        "printscreen" | "prtsc" => VK_SNAPSHOT,
        "menu" | "apps" => VK_APPS,
        "capslock" => VK_CAPITAL,
        "volumeup" | "volume_up" => VK_VOLUME_UP,
        "volumedown" | "volume_down" => VK_VOLUME_DOWN,
        "mute" | "volumemute" | "volume_mute" => VK_VOLUME_MUTE,
        "playpause" | "play_pause" | "mediaplaypause" => VK_MEDIA_PLAY_PAUSE,
        "nexttrack" | "next" | "medianext" => VK_MEDIA_NEXT_TRACK,
        "prevtrack" | "previous" | "prev" | "mediaprev" => VK_MEDIA_PREV_TRACK,
        "stop" | "mediastop" => VK_MEDIA_STOP,
        "plus" | "=" => VK_OEM_PLUS,
        "minus" | "-" => VK_OEM_MINUS,
        "comma" | "," => VK_OEM_COMMA,
        "period" | "." => VK_OEM_PERIOD,
        _ => {
            if n.len() == 1 {
                let c = n.chars().next().unwrap();
                if c.is_ascii_alphanumeric() {
                    return Some(c.to_ascii_uppercase() as u16);
                }
                return None;
            }
            if let Some(num) = n.strip_prefix('f').and_then(|x| x.parse::<u16>().ok()) {
                if (1..=24).contains(&num) {
                    return Some(VK_F1 + num - 1);
                }
            }
            return None;
        }
    })
}
