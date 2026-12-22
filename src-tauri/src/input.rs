//! Синтетический ввод: сочетания клавиш, печать текста, мышь, медиа-клавиши.
//! dwExtraInfo = 0 → наш хук считает это чужим синтетическим вводом и пропускает.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

fn is_ext(vk: u16) -> bool {
    matches!(
        vk,
        VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_DELETE | VK_RCONTROL | VK_RMENU | VK_LWIN | VK_RWIN | VK_APPS | VK_DIVIDE | VK_NUMLOCK | VK_SNAPSHOT
    )
}

fn kev(vk: u16, up: bool) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
    if is_ext(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    i.Anonymous.ki = KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    i
}

fn uev(unit: u16, up: bool) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT { wVk: 0, wScan: unit, dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 };
    i
}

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

/// «ctrl+shift+t», «alt+f4», «win+d», «enter». Несколько через пробел: «ctrl+a ctrl+c».
pub fn press(spec: &str) -> Result<(), String> {
    for combo in spec.split_whitespace() {
        let keys: Vec<u16> = combo
            .split('+')
            .filter(|s| !s.is_empty())
            .map(|k| vk_of(k).ok_or_else(|| format!("Неизвестная клавиша «{k}»")))
            .collect::<Result<_, _>>()?;
        if keys.is_empty() {
            continue;
        }
        let mut v: Vec<INPUT> = keys.iter().map(|k| kev(*k, false)).collect();
        v.extend(keys.iter().rev().map(|k| kev(*k, true)));
        send(&v);
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    Ok(())
}

/// Печать текста (любой язык) без буфера обмена. Перевод строки = Shift+Enter (в чатах не отправляет).
pub fn type_text(text: &str) {
    // посимвольно с паузой: при пачке VK_PACKET часть приложений (WinUI, новый Блокнот) повторяет последний символ
    for ch in text.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            send(&[kev(VK_SHIFT, false), kev(VK_RETURN, false), kev(VK_RETURN, true), kev(VK_SHIFT, true)]);
            std::thread::sleep(std::time::Duration::from_millis(8));
            continue;
        }
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        let mut v: Vec<INPUT> = vec![];
        for u in units.iter() {
            v.push(uev(*u, false));
        }
        for u in units.iter() {
            v.push(uev(*u, true));
        }
        send(&v);
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
}

/// Переместить курсор: SetCursorPos + абсолютный SendInput (будит hover и hit-test у Chromium/Firefox).
pub fn move_to(x: i32, y: i32) {
    unsafe { SetCursorPos(x, y) };
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(2) as i64;
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(2) as i64;
    let nx = (((x - vx) as i64 * 65535) / (vw - 1)).clamp(0, 65535) as i32;
    let ny = (((y - vy) as i64 * 65535) / (vh - 1)).clamp(0, 65535) as i32;
    let mut i = mev(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0);
    i.Anonymous.mi.dx = nx;
    i.Anonymous.mi.dy = ny;
    send(&[i]);
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn mev(flags: u32, data: i32) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_MOUSE;
    i.Anonymous.mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    i
}

/// Клик в экранных пикселях. button: left|right|middle.
pub fn click(x: i32, y: i32, button: &str, double: bool) {
    unsafe { SetCursorPos(x, y) };
    std::thread::sleep(std::time::Duration::from_millis(40));
    let (d, u) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    send(&[mev(d, 0), mev(u, 0)]);
    if double {
        std::thread::sleep(std::time::Duration::from_millis(60));
        send(&[mev(d, 0), mev(u, 0)]);
    }
}

pub fn scroll(down: bool, notches: i32) {
    let delta: i32 = if down { -120 } else { 120 };
    for k in 0..notches.clamp(1, 30) {
        // пауза перед первым щелчком: курсор уже над нужным окном, Chromium успевает обновить hit-test
        std::thread::sleep(std::time::Duration::from_millis(if k == 0 { 40 } else { 28 }));
        send(&[mev(MOUSEEVENTF_WHEEL, delta)]);
    }
}

/// Горизонтальный скролл (MOUSEEVENTF_HWHEEL): right = положительная дельта.
pub fn hscroll(right: bool, notches: i32) {
    let delta: i32 = if right { 120 } else { -120 };
    for k in 0..notches.clamp(1, 30) {
        std::thread::sleep(std::time::Duration::from_millis(if k == 0 { 40 } else { 28 }));
        send(&[mev(MOUSEEVENTF_HWHEEL, delta)]);
    }
}

/// Перетаскивание мышью: зажать кнопку в (x1,y1), провести шагами до (x2,y2), отпустить.
pub fn drag(x1: i32, y1: i32, x2: i32, y2: i32, button: &str) -> Result<(), String> {
    let (d, u) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        "left" => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        other => return Err(format!("Unknown mouse button «{other}» (use left, right or middle).")),
    };
    move_to(x1, y1);
    std::thread::sleep(std::time::Duration::from_millis(70));
    send(&[mev(d, 0)]);
    std::thread::sleep(std::time::Duration::from_millis(70));
    const STEPS: i32 = 14;
    for k in 1..=STEPS {
        let t = k as f64 / STEPS as f64;
        let x = x1 + ((x2 - x1) as f64 * t).round() as i32;
        let y = y1 + ((y2 - y1) as f64 * t).round() as i32;
        move_to(x, y);
        std::thread::sleep(std::time::Duration::from_millis(14));
    }
    std::thread::sleep(std::time::Duration::from_millis(70));
    send(&[mev(u, 0)]);
    Ok(())
}

pub fn tap(vk: u16, times: u32) {
    for _ in 0..times {
        send(&[kev(vk, false), kev(vk, true)]);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[cfg(test)]
mod live {
    #[test]
    #[ignore]
    fn live_type() {
        let w = crate::sys::find_window("notepad").expect("notepad");
        crate::sys::focus(w.hwnd);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = super::press("ctrl+a delete");
        for s in ["abc def|", "привет мир|", "a,b c|", "тест, это|"] {
            let _ = crate::winutil::paste_text(s);
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}
