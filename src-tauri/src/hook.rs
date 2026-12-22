//! Глобальные хуки клавиатуры и мыши (WH_KEYBOARD_LL, WH_MOUSE_LL): переназначаемые сочетания, Esc/Enter во время записи
//! и в окне команды, запись сочетания из настроек, печатные сниппеты по маркер-клавише, клик пипетки.
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Dictate,
    HandsFree,
    Command,
    Agent,
    PasteLast,
    Clipboard,
    Color,
    Awake,
    Processes,
    Tasks,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HotEvent {
    Down(Action),
    Up(Action),
    /// Пока модификатор-сочетание зажато, нажали другую клавишу (AltGr+Q = @) — это не диктовка.
    OtherKey,
    Esc,
    Enter,
    /// Записанное сочетание (режим записи в настройках). "Esc" — отмена.
    Captured(String),
    /// Печатный сниппет: стереть n символов и вставить текст.
    Snippet(usize, String),
    /// Клик пипетки (x, y) или отмена (None).
    Pick(Option<(i32, i32)>),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Binding {
    /// Модификаторы: конкретные (VK_LCONTROL…) или общие (VK_CONTROL = любой).
    pub mods: Vec<u16>,
    pub trigger: Option<u16>,
}

/// Контроллер выставляет, пока идёт запись (Esc — отмена).
pub static RECORDING: AtomicBool = AtomicBool::new(false);
/// Перехват Esc (запись, окно команды, подтверждение, пипетка).
pub static ESC_GRAB: AtomicBool = AtomicBool::new(false);
/// Перехват Enter (запись без рук с enter_stops, окно команды с ответом, подтверждение).
pub static ENTER_GRAB: AtomicBool = AtomicBool::new(false);
/// Запись сочетания для настроек.
pub static CAPTURE: AtomicBool = AtomicBool::new(false);
/// Пипетка ждёт клик.
pub static PICKING: AtomicBool = AtomicBool::new(false);
/// VK маркер-клавиши сниппетов (0 — выключено).
pub static MARKER: AtomicU16 = AtomicU16::new(0);
pub static ALLOW_INJECTED: AtomicBool = AtomicBool::new(false);
/// Метка наших собственных SendInput (Ctrl+V), чтобы хук их не считал.
pub const OWN_INPUT: usize = 0x564F58;

static TX: OnceLock<Sender<HotEvent>> = OnceLock::new();
static BINDINGS: Mutex<Vec<(Action, Binding)>> = Mutex::new(Vec::new());
static EXPANSIONS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

struct State {
    down: HashSet<u16>,
    engaged: Option<(Action, Binding)>,
    trig: Option<(u16, Action)>,
    swallow_up: HashSet<u16>,
    captured: Vec<u16>,
    word: String,
    word_hwnd: isize,
}
static ST: Mutex<Option<State>> = Mutex::new(None);

fn send(e: HotEvent) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(e);
    }
}

const NAMES: &[(&str, u16)] = &[
    ("LCtrl", VK_LCONTROL),
    ("RCtrl", VK_RCONTROL),
    ("Ctrl", VK_CONTROL),
    ("LAlt", VK_LMENU),
    ("RAlt", VK_RMENU),
    ("Alt", VK_MENU),
    ("LShift", VK_LSHIFT),
    ("RShift", VK_RSHIFT),
    ("Shift", VK_SHIFT),
    ("LWin", VK_LWIN),
    ("RWin", VK_RWIN),
    ("Space", VK_SPACE),
    ("Enter", VK_RETURN),
    ("Tab", VK_TAB),
    ("Esc", VK_ESCAPE),
    ("Backspace", VK_BACK),
    ("Insert", VK_INSERT),
    ("Delete", VK_DELETE),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("Up", VK_UP),
    ("Down", VK_DOWN),
    ("Left", VK_LEFT),
    ("Right", VK_RIGHT),
    ("CapsLock", VK_CAPITAL),
    ("Pause", VK_PAUSE),
    ("ScrollLock", VK_SCROLL),
    ("PrintScreen", VK_SNAPSHOT),
    ("Menu", VK_APPS),
    (";", VK_OEM_1),
    ("=", VK_OEM_PLUS),
    (",", VK_OEM_COMMA),
    ("-", VK_OEM_MINUS),
    (".", VK_OEM_PERIOD),
    ("/", VK_OEM_2),
    ("`", VK_OEM_3),
    ("[", VK_OEM_4),
    ("\\", VK_OEM_5),
    ("]", VK_OEM_6),
    ("'", VK_OEM_7),
];

pub fn is_modifier(vk: u16) -> bool {
    matches!(vk, VK_LCONTROL | VK_RCONTROL | VK_CONTROL | VK_LMENU | VK_RMENU | VK_MENU | VK_LSHIFT | VK_RSHIFT | VK_SHIFT | VK_LWIN | VK_RWIN)
}

pub fn vk_name(vk: u16) -> String {
    if let Some((n, _)) = NAMES.iter().find(|(_, v)| *v == vk) {
        return n.to_string();
    }
    if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) {
        return (vk as u8 as char).to_string();
    }
    if (VK_F1..=VK_F24).contains(&vk) {
        return format!("F{}", vk - VK_F1 + 1);
    }
    if (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk) {
        return format!("Num{}", vk - VK_NUMPAD0);
    }
    format!("VK{vk}")
}

fn vk_from_name(n: &str) -> Option<u16> {
    let t = n.trim();
    if let Some((_, v)) = NAMES.iter().find(|(k, _)| k.eq_ignore_ascii_case(t)) {
        return Some(*v);
    }
    let up = t.to_uppercase();
    if up.len() == 1 {
        let c = up.as_bytes()[0];
        if c.is_ascii_alphanumeric() {
            return Some(c as u16);
        }
    }
    if let Some(f) = up.strip_prefix('F').and_then(|x| x.parse::<u16>().ok()) {
        if (1..=24).contains(&f) {
            return Some(VK_F1 + f - 1);
        }
    }
    if let Some(d) = up.strip_prefix("NUM").and_then(|x| x.parse::<u16>().ok()) {
        if d <= 9 {
            return Some(VK_NUMPAD0 + d);
        }
    }
    up.strip_prefix("VK").and_then(|x| x.parse().ok())
}

/// «LCtrl+LAlt», «RAlt+Space», «F8» → Binding. Пусто или ошибка — None.
pub fn parse(s: &str) -> Option<Binding> {
    let mut b = Binding::default();
    for part in s.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let vk = vk_from_name(part)?;
        if is_modifier(vk) {
            b.mods.push(vk);
        } else if b.trigger.is_none() {
            b.trigger = Some(vk);
        } else {
            return None;
        }
    }
    if b.mods.is_empty() && b.trigger.is_none() {
        None
    } else {
        Some(b)
    }
}

/// Сочетание в каноническом виде (модификаторы по порядку, затем клавиша).
pub fn combo_name(keys: &[u16]) -> String {
    const ORDER: &[u16] = &[VK_LCONTROL, VK_RCONTROL, VK_CONTROL, VK_LMENU, VK_RMENU, VK_MENU, VK_LSHIFT, VK_RSHIFT, VK_SHIFT, VK_LWIN, VK_RWIN];
    let mut out: Vec<String> = ORDER.iter().filter(|m| keys.contains(m)).map(|m| vk_name(*m)).collect();
    if let Some(t) = keys.iter().find(|k| !is_modifier(**k)) {
        out.push(vk_name(*t));
    }
    out.join("+")
}

/// Глобальное сочетание не должно срабатывать при обычном наборе текста:
/// одиночная буква/цифра/пробел/Enter без модификатора запрещены (0.3: «R» и «K» открывали окна).
/// Можно: один или несколько модификаторов (RAlt, LCtrl+LWin), модификатор + клавиша, F1–F24, Pause, ScrollLock.
pub fn safe_combo(s: &str) -> bool {
    let Some(b) = parse(s) else { return false };
    match b.trigger {
        None => true,
        Some(_) if !b.mods.is_empty() => true,
        Some(vk) => (VK_F1..=VK_F24).contains(&vk) || vk == VK_PAUSE || vk == VK_SCROLL,
    }
}

pub fn set_bindings(list: Vec<(Action, String)>) {
    let v: Vec<(Action, Binding)> = list.into_iter().filter(|(_, s)| safe_combo(s)).filter_map(|(a, s)| parse(&s).map(|b| (a, b))).collect();
    *BINDINGS.lock().unwrap() = v;
}

pub fn set_expansions(snips: &[crate::settings::Snippet]) {
    *EXPANSIONS.lock().unwrap() = snips
        .iter()
        .filter(|s| !s.trigger.trim().is_empty() && !s.trigger.trim().contains(char::is_whitespace) && s.trigger.trim().chars().count() > 1)
        .map(|s| (s.trigger.trim().to_lowercase(), s.text.clone()))
        .collect();
}

pub fn marker_vk(name: &str) -> u16 {
    match name {
        "" => 0,
        "space" => VK_SPACE,
        "enter" => VK_RETURN,
        "rshift" => VK_RSHIFT,
        _ => VK_TAB,
    }
}

fn held(down: &HashSet<u16>, m: u16) -> bool {
    match m {
        VK_CONTROL => down.contains(&VK_LCONTROL) || down.contains(&VK_RCONTROL),
        VK_MENU => down.contains(&VK_LMENU) || down.contains(&VK_RMENU),
        VK_SHIFT => down.contains(&VK_LSHIFT) || down.contains(&VK_RSHIFT),
        _ => down.contains(&m),
    }
}

fn mods_ok(b: &Binding, down: &HashSet<u16>) -> bool {
    b.mods.iter().all(|m| held(down, *m))
}

/// Для сочетаний с клавишей: лишние Ctrl/Alt/Win/Shift не допускаются.
fn mods_exact(b: &Binding, down: &HashSet<u16>) -> bool {
    if !mods_ok(b, down) {
        return false;
    }
    let groups: [(&[u16], u16); 4] = [(&[VK_LCONTROL, VK_RCONTROL], VK_CONTROL), (&[VK_LMENU, VK_RMENU], VK_MENU), (&[VK_LSHIFT, VK_RSHIFT], VK_SHIFT), (&[VK_LWIN, VK_RWIN], 0)];
    for (keys, generic) in groups {
        for k in keys {
            if down.contains(k) && !b.mods.contains(k) && !(generic != 0 && b.mods.contains(&generic)) {
                return false;
            }
        }
    }
    true
}

/// Пустое нажатие несуществующей клавиши, чтобы отпускание Win/Alt не открыло «Пуск» или меню окна.
pub fn mask_menu() {
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        for (i, flags) in [0u32, KEYEVENTF_KEYUP].iter().enumerate() {
            inputs[i].r#type = INPUT_KEYBOARD;
            inputs[i].Anonymous.ki = KEYBDINPUT { wVk: 0xE8, wScan: 0, dwFlags: *flags, time: 0, dwExtraInfo: OWN_INPUT };
        }
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

/// Символ клавиши в раскладке активного окна (для печатных сниппетов).
unsafe fn key_char(vk: u32, scan: u32, shift: bool) -> Option<char> {
    let fg = GetForegroundWindow();
    let tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
    let layout = GetKeyboardLayout(tid);
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT as usize] = 0x80;
    }
    let mut buf = [0u16; 4];
    // флаг 0x4: не трогать состояние «мёртвых» клавиш
    let n = ToUnicodeEx(vk, scan, state.as_ptr(), buf.as_mut_ptr(), 4, 0x4, layout);
    if n == 1 {
        char::from_u32(buf[0] as u32)
    } else {
        None
    }
}

unsafe extern "system" fn kbd_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let injected = kb.flags & LLKHF_INJECTED != 0;
        let ours = kb.dwExtraInfo == OWN_INPUT;
        // фальшивый LCtrl от AltGr (scan 0x21D) не считаем
        let altgr_ctrl = kb.vkCode as u16 == VK_LCONTROL && kb.scanCode & 0x200 != 0;
        if !ours && !altgr_ctrl && (!injected || ALLOW_INJECTED.load(Ordering::Relaxed)) {
            if handle(kb.vkCode as u16, kb.scanCode, wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// true — проглотить клавишу.
fn handle(vk: u16, scan: u32, down: bool) -> bool {
    let mut guard = ST.lock().unwrap();
    let st = guard.get_or_insert_with(|| State { down: HashSet::new(), engaged: None, trig: None, swallow_up: HashSet::new(), captured: vec![], word: String::new(), word_hwnd: 0 });
    let was_down = st.down.contains(&vk);
    if down {
        st.down.insert(vk);
    } else {
        st.down.remove(&vk);
    }

    // ---- запись сочетания для настроек ----
    if CAPTURE.load(Ordering::Relaxed) {
        if down {
            if !st.captured.contains(&vk) {
                st.captured.push(vk);
            }
        } else if st.down.is_empty() || st.down.iter().all(|k| !st.captured.contains(k)) {
            let name = if st.captured == [VK_ESCAPE] { "Esc".to_string() } else { combo_name(&st.captured) };
            st.captured.clear();
            CAPTURE.store(false, Ordering::Relaxed);
            send(HotEvent::Captured(name));
            if matches!(vk, VK_LWIN | VK_RWIN | VK_LMENU | VK_RMENU) {
                mask_menu();
            }
        }
        return true;
    }

    if !down {
        if st.swallow_up.remove(&vk) {
            if let Some((t, a)) = st.trig {
                if t == vk {
                    st.trig = None;
                    send(HotEvent::Up(a));
                }
            }
            return true;
        }
        if let Some((a, b)) = st.engaged.clone() {
            if b.trigger.is_none() && !mods_ok(&b, &st.down) {
                st.engaged = None;
                if b.mods.iter().any(|m| matches!(*m, VK_LWIN | VK_RWIN | VK_LMENU | VK_RMENU | VK_MENU)) {
                    mask_menu();
                }
                send(HotEvent::Up(a));
            }
        } else if matches!(vk, VK_LWIN | VK_RWIN) && RECORDING.load(Ordering::Relaxed) {
            mask_menu();
        }
        return false;
    }

    // ---- нажатие ----
    if was_down {
        // автоповтор: сочетание уже сработало — глушим повтор его клавиши
        if st.trig.map(|(t, _)| t == vk).unwrap_or(false) || st.swallow_up.contains(&vk) {
            return true;
        }
        if is_modifier(vk) {
            return false;
        }
    }
    let binds = BINDINGS.lock().unwrap().clone();

    if is_modifier(vk) {
        if st.engaged.is_none() && st.trig.is_none() {
            // модификатор-сочетания: выбираем самое длинное из выполненных
            let best = binds.iter().filter(|(_, b)| b.trigger.is_none() && mods_ok(b, &st.down)).max_by_key(|(_, b)| b.mods.len()).cloned();
            if let Some((a, b)) = best {
                st.engaged = Some((a, b));
                st.word.clear();
                send(HotEvent::Down(a));
            }
        }
        return false;
    }

    // обычная клавиша: сочетание с клавишей?
    if let Some((a, _)) = binds.iter().find(|(_, b)| b.trigger == Some(vk) && mods_exact(b, &st.down) && b.mods.iter().all(|m| held(&st.down, *m))) {
        // при зажатом модификатор-сочетании допускаем его модификаторы (RAlt+Space)
        st.trig = Some((vk, *a));
        st.swallow_up.insert(vk);
        send(HotEvent::Down(*a));
        return true;
    }
    if let Some((a, b)) = st.engaged.clone() {
        // RAlt + Space при уже зажатом RAlt: ищем сочетание «модификаторы сочетания + эта клавиша»
        if let Some((a2, _)) = binds.iter().find(|(_, x)| x.trigger == Some(vk) && x.mods.iter().all(|m| held(&st.down, *m)) && b.mods.iter().all(|m| x.mods.contains(m) || held(&st.down, *m))) {
            st.trig = Some((vk, *a2));
            st.swallow_up.insert(vk);
            send(HotEvent::Down(*a2));
            return true;
        }
        let _ = a;
        if vk != VK_ESCAPE && vk != VK_RETURN {
            send(HotEvent::OtherKey);
        }
    }
    if vk == VK_ESCAPE && ESC_GRAB.load(Ordering::Relaxed) {
        send(HotEvent::Esc);
        st.swallow_up.insert(vk);
        return true;
    }
    if vk == VK_RETURN && ENTER_GRAB.load(Ordering::Relaxed) && !held(&st.down, VK_SHIFT) && !held(&st.down, VK_CONTROL) {
        send(HotEvent::Enter);
        st.swallow_up.insert(vk);
        return true;
    }

    // ---- печатные сниппеты: слово перед маркер-клавишей ----
    let marker = MARKER.load(Ordering::Relaxed);
    if marker != 0 && st.engaged.is_none() && !RECORDING.load(Ordering::Relaxed) {
        let fg = unsafe { GetForegroundWindow() } as isize;
        if fg != st.word_hwnd {
            st.word.clear();
            st.word_hwnd = fg;
        }
        let ctrlish = held(&st.down, VK_CONTROL) || held(&st.down, VK_MENU) || st.down.contains(&VK_LWIN) || st.down.contains(&VK_RWIN);
        if vk == marker && !st.word.is_empty() && !ctrlish {
            let w = st.word.to_lowercase();
            let hit = EXPANSIONS.lock().unwrap().iter().find(|(t, _)| *t == w).map(|(_, x)| x.clone());
            let n = st.word.chars().count();
            st.word.clear();
            if let Some(text) = hit {
                st.swallow_up.insert(vk);
                send(HotEvent::Snippet(n, text));
                return true;
            }
        } else if vk == VK_BACK {
            st.word.pop();
        } else if ctrlish {
            st.word.clear();
        } else {
            match unsafe { key_char(vk as u32, scan, held(&st.down, VK_SHIFT)) } {
                Some(c) if c.is_alphanumeric() || "_-;:/.@#!".contains(c) => {
                    st.word.push(c);
                    if st.word.chars().count() > 40 {
                        st.word.clear();
                    }
                }
                _ => st.word.clear(),
            }
        }
    }
    false
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = &*(lparam as *const MSLLHOOKSTRUCT);
        let msg = wparam as u32;
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            if let Ok(mut g) = ST.lock() {
                if let Some(st) = g.as_mut() {
                    st.word.clear(); // клик перенёс каретку — слово для сниппета сбрасываем
                }
            }
        }
        if PICKING.load(Ordering::Relaxed) && m.flags & LLMHF_INJECTED == 0 {
            match msg {
                WM_LBUTTONDOWN => {
                    PICKING.store(false, Ordering::Relaxed);
                    SWALLOW_LUP.store(true, Ordering::Relaxed);
                    send(HotEvent::Pick(Some((m.pt.x, m.pt.y))));
                    return 1;
                }
                WM_RBUTTONDOWN => {
                    PICKING.store(false, Ordering::Relaxed);
                    SWALLOW_RUP.store(true, Ordering::Relaxed);
                    send(HotEvent::Pick(None));
                    return 1;
                }
                _ => {}
            }
        }
        if msg == WM_LBUTTONUP && SWALLOW_LUP.swap(false, Ordering::Relaxed) {
            return 1;
        }
        if msg == WM_RBUTTONUP && SWALLOW_RUP.swap(false, Ordering::Relaxed) {
            return 1;
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}
static SWALLOW_LUP: AtomicBool = AtomicBool::new(false);
static SWALLOW_RUP: AtomicBool = AtomicBool::new(false);

pub fn start(tx: Sender<HotEvent>) {
    let _ = TX.set(tx);
    ALLOW_INJECTED.store(std::env::var_os("VOXLY_ALLOW_INJECTED").is_some(), Ordering::Relaxed);
    std::thread::Builder::new()
        .name("hooks".into())
        .spawn(|| unsafe {
            let hmod = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            let mut kh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), hmod, 0);
            let mut mh = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
            if kh.is_null() {
                crate::log::log("hook: SetWindowsHookExW FAILED");
                return;
            }
            crate::log::log("hook: installed");
            // Windows молча снимает low-level hook, если система подвисла (сон, крышка, нагрузка).
            // Раз в минуту, пока не пишем, ставим его заново.
            SetTimer(std::ptr::null_mut(), 0, 60_000, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_TIMER && msg.hwnd.is_null() {
                    let busy = RECORDING.load(Ordering::Relaxed) || CAPTURE.load(Ordering::Relaxed) || PICKING.load(Ordering::Relaxed) || ST.lock().map(|g| g.as_ref().map(|s| !s.down.is_empty()).unwrap_or(false)).unwrap_or(false);
                    if !busy {
                        let fresh = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kbd_proc), hmod, 0);
                        if !fresh.is_null() {
                            UnhookWindowsHookEx(kh);
                            kh = fresh;
                        }
                        let fresh_m = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hmod, 0);
                        if !fresh_m.is_null() {
                            if !mh.is_null() {
                                UnhookWindowsHookEx(mh);
                            }
                            mh = fresh_m;
                        }
                        // зависшие «нажатые» клавиши (пропущенное отпускание) — сверяем с реальным состоянием
                        if let Ok(mut g) = ST.lock() {
                            if let Some(st) = g.as_mut() {
                                st.down.retain(|k| (GetAsyncKeyState(*k as i32) as u16) & 0x8000 != 0);
                            }
                        }
                    }
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWindowsHookEx(kh);
            if !mh.is_null() {
                UnhookWindowsHookEx(mh);
            }
        })
        .expect("hook thread");
}

/// Ждём, пока пользователь отпустит модификаторы (иначе наш Ctrl+V превратится в Win+V и т.п.).
pub fn wait_modifiers_released(max_ms: u64) {
    let t0 = std::time::Instant::now();
    loop {
        let held = unsafe {
            [VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL].iter().any(|v| (GetAsyncKeyState(*v as i32) as u16) & 0x8000 != 0)
        };
        if !held || t0.elapsed().as_millis() as u64 > max_ms {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_names() {
        let b = parse("LCtrl+LAlt").unwrap();
        assert_eq!(b.mods, vec![VK_LCONTROL, VK_LMENU]);
        assert_eq!(b.trigger, None);
        let h = parse("RAlt+Space").unwrap();
        assert_eq!(h.trigger, Some(VK_SPACE));
        assert_eq!(parse("F8").unwrap().trigger, Some(VK_F8));
        assert!(parse("").is_none());
        assert!(parse("A+B").is_none());
        assert_eq!(combo_name(&[VK_SPACE, VK_RMENU]), "RAlt+Space");
        assert_eq!(combo_name(&[VK_LMENU, VK_LCONTROL]), "LCtrl+LAlt");
    }

    #[test]
    fn state_machine() {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = TX.set(tx);
        assert!(safe_combo("RAlt") && safe_combo("LCtrl+LWin") && safe_combo("RAlt+Space") && safe_combo("F8") && safe_combo("Ctrl+Shift+V"));
        assert!(!safe_combo("R") && !safe_combo("K") && !safe_combo("Space") && !safe_combo("Enter") && !safe_combo("1") && !safe_combo(""));
        set_bindings(vec![(Action::Dictate, "RAlt".into()), (Action::HandsFree, "RAlt+Space".into()), (Action::Command, "LCtrl+LAlt".into()), (Action::Clipboard, "Ctrl+Shift+V".into())]);
        let ev = || rx.try_iter().collect::<Vec<_>>();
        // RAlt: down/up
        handle(VK_RMENU, 0, true);
        handle(VK_RMENU, 0, false);
        assert_eq!(ev(), vec![HotEvent::Down(Action::Dictate), HotEvent::Up(Action::Dictate)]);
        // RAlt + Space → hands-free, Space проглочен
        handle(VK_RMENU, 0, true);
        assert!(handle(VK_SPACE, 0x39, true));
        assert!(handle(VK_SPACE, 0x39, false));
        handle(VK_RMENU, 0, false);
        assert_eq!(ev(), vec![HotEvent::Down(Action::Dictate), HotEvent::Down(Action::HandsFree), HotEvent::Up(Action::HandsFree), HotEvent::Up(Action::Dictate)]);
        // RAlt + Q (AltGr-символ) → OtherKey, не глотаем
        handle(VK_RMENU, 0, true);
        assert!(!handle(0x51, 0x10, true));
        handle(0x51, 0x10, false);
        handle(VK_RMENU, 0, false);
        assert_eq!(ev(), vec![HotEvent::Down(Action::Dictate), HotEvent::OtherKey, HotEvent::Up(Action::Dictate)]);
        // LCtrl, затем LAlt → Command
        handle(VK_LCONTROL, 0, true);
        handle(VK_LMENU, 0, true);
        handle(VK_LMENU, 0, false);
        handle(VK_LCONTROL, 0, false);
        assert_eq!(ev(), vec![HotEvent::Down(Action::Command), HotEvent::Up(Action::Command)]);
        // Ctrl+Shift+V — проглочено, лишний Alt — нет
        handle(VK_LCONTROL, 0, true);
        handle(VK_LSHIFT, 0, true);
        assert!(handle(0x56, 0x2F, true));
        assert!(handle(0x56, 0x2F, false));
        handle(VK_LSHIFT, 0, false);
        handle(VK_LCONTROL, 0, false);
        assert_eq!(ev(), vec![HotEvent::Down(Action::Clipboard), HotEvent::Up(Action::Clipboard)]);
        // запись сочетания
        CAPTURE.store(true, Ordering::Relaxed);
        handle(VK_LCONTROL, 0, true);
        handle(VK_F9, 0, true);
        handle(VK_F9, 0, false);
        handle(VK_LCONTROL, 0, false);
        assert_eq!(ev(), vec![HotEvent::Captured("LCtrl+F9".into())]);
    }
}
