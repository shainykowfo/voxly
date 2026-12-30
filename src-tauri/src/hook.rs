//! Глобальные сочетания (сам перехват — win/hook.rs и mac/hook.rs): переназначаемые сочетания, Esc и Enter во время записи,
//! запись сочетания из настроек, печатные сниппеты по маркер-клавише.
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use crate::keys::*;

#[cfg_attr(windows, path = "win/hook.rs")]
#[cfg_attr(target_os = "macos", path = "mac/hook.rs")]
mod os;
pub use os::{mask_menu, start, wait_modifiers_released};


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Dictate,
    HandsFree,
    PasteLast,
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
    /// Уже нажатые клавиши во время записи сочетания (для показа в кнопке).
    Progress(String),
    /// Печатный сниппет: стереть n символов и вставить текст.
    Snippet(usize, String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Binding {
    /// Модификаторы: конкретные (VK_LCONTROL…) или общие (VK_CONTROL = любой).
    pub mods: Vec<u16>,
    pub trigger: Option<u16>,
}

/// Контроллер выставляет, пока идёт запись (Esc — отмена).
pub static RECORDING: AtomicBool = AtomicBool::new(false);
/// Перехват Enter (запись без рук с enter_stops).
pub static ENTER_GRAB: AtomicBool = AtomicBool::new(false);
/// Запись сочетания для настроек.
pub static CAPTURE: AtomicBool = AtomicBool::new(false);
/// Сколько ждём сочетание в настройках, прежде чем запись отменится сама.
const CAPTURE_TIMEOUT_MS: u64 = 15_000;
/// Номер последней записи сочетания: старый таймер её не отменит.
static CAPTURE_GEN: AtomicU64 = AtomicU64::new(0);
/// Сколько раз человек сам печатал или кликал: по нему видно, что курсор остался там, куда вставили текст.
pub static ACTIVITY: AtomicU64 = AtomicU64::new(0);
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

/// Убрать клавиши, отпускание которых мы пропустили (экран блокировки, окно с правами администратора):
/// залипшая клавиша не даёт сработать ни одному сочетанию. Проглоченных клавиш система не видит, их не трогаем.
fn prune(st: &mut State, except: u16, is_down: impl Fn(u16) -> bool) {
    let State { down, swallow_up, .. } = st;
    down.retain(|k| *k == except || swallow_up.contains(k) || is_down(*k));
}

/// Клик перенёс каретку: слово для сниппета и место прошлой вставки больше не годятся.
fn clicked() {
    ACTIVITY.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut g) = ST.lock() {
        if let Some(st) = g.as_mut() {
            st.word.clear();
        }
    }
}

fn send(e: HotEvent) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(e);
    }
}

/// Начать запись сочетания: старые клавиши не должны попасть в новое.
pub fn capture_start() {
    capture_start_ms(CAPTURE_TIMEOUT_MS);
}

fn capture_start_ms(ms: u64) {
    if let Ok(mut g) = ST.lock() {
        if let Some(st) = g.as_mut() {
            st.captured.clear();
        }
    }
    let gen = CAPTURE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    CAPTURE.store(true, Ordering::Relaxed);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let mut guard = ST.lock().unwrap();
        if CAPTURE_GEN.load(Ordering::SeqCst) != gen || !CAPTURE.load(Ordering::Relaxed) {
            return;
        }
        CAPTURE_GEN.fetch_add(1, Ordering::SeqCst);
        CAPTURE.store(false, Ordering::Relaxed);
        if let Some(st) = guard.as_mut() {
            st.captured.clear();
        }
        drop(guard);
        send(HotEvent::Captured("Esc".into()));
    });
}

/// Отменить запись сочетания.
pub fn capture_cancel() {
    CAPTURE_GEN.fetch_add(1, Ordering::SeqCst);
    CAPTURE.store(false, Ordering::Relaxed);
    if let Ok(mut g) = ST.lock() {
        if let Some(st) = g.as_mut() {
            st.captured.clear();
        }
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
    ("<", 226),
    ("NumStar", 106),
    ("NumPlus", 107),
    ("NumMinus", 109),
    ("NumDot", 110),
    ("NumSlash", 111),
    ("MiddleMouse", VK_MBUTTON),
    ("Mouse4", VK_XBUTTON1),
    ("Mouse5", VK_XBUTTON2),
    ("Mute", 173),
    ("VolumeDown", 174),
    ("VolumeUp", 175),
    ("NextTrack", 176),
    ("PreviousTrack", 177),
    ("StopMedia", 178),
    ("PlayPause", 179),
];

/// Клавиши, которыми печатают и двигают курсор: в одиночку они сработали бы при наборе текста.
fn typing_key(vk: u16) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5A | 96..=111 | 186..=192 | 219..=223 | 226 | VK_LEFT..=VK_DOWN)
        || [VK_SPACE, VK_RETURN, VK_TAB, VK_BACK, VK_DELETE, VK_ESCAPE].contains(&vk)
}

/// Назначена ли кнопка мыши (перехватываем только назначенные).
#[cfg(windows)]
pub fn bound(vk: u16) -> bool {
    BINDINGS.lock().unwrap().iter().any(|(_, b)| b.trigger == Some(vk))
}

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

/// Сочетание для людей: «RAlt» → «Right Alt» (в macOS — «Right Option»).
pub fn label(combo: &str) -> String {
    let (alt, win) = if cfg!(target_os = "macos") { ("Option", "Command") } else { ("Alt", "Win") };
    let part = |p: &str| match p {
        "RAlt" => format!("Right {alt}"),
        "LAlt" => format!("Left {alt}"),
        "LWin" | "RWin" => win.to_string(),
        "RCtrl" => "Right Ctrl".into(),
        "LCtrl" => "Left Ctrl".into(),
        _ => p.to_string(),
    };
    combo.split('+').map(part).collect::<Vec<_>>().join(" + ")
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
/// буква/цифра/пробел/Enter/стрелки сами по себе или с Shift запрещены (0.3: «R» и «K» открывали окна).
/// Можно всё остальное: модификаторы (RAlt, LCtrl+LWin), модификатор + клавиша, F1–F24, Insert, Home, CapsLock, кнопки мыши.
pub fn safe_combo(s: &str) -> bool {
    let Some(b) = parse(s) else { return false };
    match b.trigger {
        None => true,
        Some(vk) => !typing_key(vk) || b.mods.iter().any(|m| !matches!(*m, VK_LSHIFT | VK_RSHIFT | VK_SHIFT)),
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

/// true — проглотить клавишу.
fn handle(vk: u16, scan: u32, down: bool) -> bool {
    let mut guard = ST.lock().unwrap();
    let st = guard.get_or_insert_with(|| State { down: HashSet::new(), engaged: None, trig: None, swallow_up: HashSet::new(), captured: vec![], word: String::new(), word_hwnd: 0 });
    let was_down = st.down.contains(&vk);
    if down {
        prune(st, vk, os::is_down);
        st.down.insert(vk);
    } else {
        st.down.remove(&vk);
    }

    // ---- запись сочетания для настроек ----
    if CAPTURE.load(Ordering::Relaxed) {
        if down {
            if !st.captured.contains(&vk) {
                st.captured.push(vk);
                send(HotEvent::Progress(combo_name(&st.captured)));
            }
        } else if st.down.is_empty() || st.down.iter().all(|k| !st.captured.contains(k)) {
            let name = if st.captured == [VK_ESCAPE] { "Esc".to_string() } else { combo_name(&st.captured) };
            st.captured.clear();
            CAPTURE_GEN.fetch_add(1, Ordering::SeqCst);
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
        if st.trig.is_none() {
            // модификатор-сочетания: выбираем самое длинное из выполненных.
            // Уже сработало короткое (RAlt), дожали до длинного (RAlt+RCtrl) — переключаемся на длинное.
            let best = binds.iter().filter(|(_, b)| b.trigger.is_none() && mods_ok(b, &st.down)).max_by_key(|(_, b)| b.mods.len()).cloned();
            let longer = match (&st.engaged, &best) {
                (None, Some(_)) => true,
                (Some((ca, cb)), Some((na, nb))) => na != ca && nb.mods.len() > cb.mods.len(),
                _ => false,
            };
            if let (true, Some((a, b))) = (longer, best) {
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
    if vk == VK_ESCAPE && RECORDING.load(Ordering::Relaxed) {
        send(HotEvent::Esc);
        st.swallow_up.insert(vk);
        return true;
    }
    if vk == VK_RETURN && ENTER_GRAB.load(Ordering::Relaxed) && !held(&st.down, VK_SHIFT) && !held(&st.down, VK_CONTROL) {
        send(HotEvent::Enter);
        st.swallow_up.insert(vk);
        return true;
    }

    ACTIVITY.fetch_add(1, Ordering::Relaxed);

    // ---- печатные сниппеты: слово перед маркер-клавишей ----
    let marker = MARKER.load(Ordering::Relaxed);
    if marker != 0 && st.engaged.is_none() && !RECORDING.load(Ordering::Relaxed) {
        let fg = os::typing_window();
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
            match os::key_char(vk as u32, scan, held(&st.down, VK_SHIFT)) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};

    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static TEST_RX: Mutex<Option<Receiver<HotEvent>>> = Mutex::new(None);

    fn setup() -> std::sync::MutexGuard<'static, ()> {
        let g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rx = TEST_RX.lock().unwrap();
        if rx.is_none() {
            let (tx, r) = channel();
            let _ = TX.set(tx);
            *rx = Some(r);
        }
        while rx.as_ref().unwrap().try_recv().is_ok() {}
        drop(rx);
        CAPTURE_GEN.fetch_add(1, Ordering::SeqCst);
        CAPTURE.store(false, Ordering::Relaxed);
        *ST.lock().unwrap() = None;
        BINDINGS.lock().unwrap().clear();
        os::TEST_UP.store(false, Ordering::Relaxed);
        g
    }

    fn events() -> Vec<HotEvent> {
        TEST_RX.lock().unwrap().as_ref().unwrap().try_iter().collect()
    }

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
        let _g = setup();
        assert!(safe_combo("RAlt") && safe_combo("LCtrl+LWin") && safe_combo("RAlt+Space") && safe_combo("F8") && safe_combo("Ctrl+Shift+V"));
        assert!(!safe_combo("R") && !safe_combo("K") && !safe_combo("Space") && !safe_combo("Enter") && !safe_combo("1") && !safe_combo(""));
        // не печатающие клавиши и кнопки мыши можно назначить одним нажатием
        for k in ["Insert", "Home", "PageDown", "CapsLock", "PrintScreen", "Menu", "Mouse4", "MiddleMouse", "PlayPause", "VK200"] {
            assert!(safe_combo(k), "{k}");
        }
        for k in ["Up", "Delete", "`", "<", "Num5", "NumPlus", "Shift+K", "LShift+RShift+A", "Esc"] {
            assert!(!safe_combo(k), "{k}");
        }
        set_bindings(vec![(Action::Dictate, "RAlt".into()), (Action::HandsFree, "RAlt+Space".into()), (Action::PasteLast, "Ctrl+Shift+V".into())]);
        // RAlt: down/up
        handle(VK_RMENU, 0, true);
        handle(VK_RMENU, 0, false);
        assert_eq!(events(), vec![HotEvent::Down(Action::Dictate), HotEvent::Up(Action::Dictate)]);
        // RAlt + Space → hands-free, Space проглочен
        handle(VK_RMENU, 0, true);
        assert!(handle(VK_SPACE, 0x39, true));
        assert!(handle(VK_SPACE, 0x39, false));
        handle(VK_RMENU, 0, false);
        assert_eq!(events(), vec![HotEvent::Down(Action::Dictate), HotEvent::Down(Action::HandsFree), HotEvent::Up(Action::HandsFree), HotEvent::Up(Action::Dictate)]);
        // RAlt + Q (AltGr-символ) → OtherKey, не глотаем
        handle(VK_RMENU, 0, true);
        assert!(!handle(0x51, 0x10, true));
        handle(0x51, 0x10, false);
        handle(VK_RMENU, 0, false);
        assert_eq!(events(), vec![HotEvent::Down(Action::Dictate), HotEvent::OtherKey, HotEvent::Up(Action::Dictate)]);
        // Ctrl+Shift+V — проглочено, лишний Alt — нет
        handle(VK_LCONTROL, 0, true);
        handle(VK_LSHIFT, 0, true);
        assert!(handle(0x56, 0x2F, true));
        assert!(handle(0x56, 0x2F, false));
        handle(VK_LSHIFT, 0, false);
        handle(VK_LCONTROL, 0, false);
        assert_eq!(events(), vec![HotEvent::Down(Action::PasteLast), HotEvent::Up(Action::PasteLast)]);
        // модификатор-сочетание длиннее уже сработавшего
        set_bindings(vec![(Action::Dictate, "RAlt".into()), (Action::HandsFree, "RAlt+RCtrl".into())]);
        handle(VK_RMENU, 0, true);
        handle(VK_RCONTROL, 0, true);
        handle(VK_RCONTROL, 0, false);
        handle(VK_RMENU, 0, false);
        assert_eq!(events(), vec![HotEvent::Down(Action::Dictate), HotEvent::Down(Action::HandsFree), HotEvent::Up(Action::HandsFree)]);
        // отпускание Win пропало (Win+L) — следующее нажатие снова работает
        os::TEST_UP.store(true, Ordering::Relaxed);
        handle(VK_LWIN, 0, true);
        handle(VK_RMENU, 0, true);
        assert!(!ST.lock().unwrap().as_ref().unwrap().down.contains(&VK_LWIN));
        handle(VK_RMENU, 0, false);
        os::TEST_UP.store(false, Ordering::Relaxed);
        assert_eq!(events(), vec![HotEvent::Down(Action::Dictate), HotEvent::Up(Action::Dictate)]);
        // набор текста считается, клавиши Voxly — нет
        let n = ACTIVITY.load(Ordering::Relaxed);
        handle(0x51, 0x10, true);
        handle(0x51, 0x10, false);
        assert_eq!(ACTIVITY.load(Ordering::Relaxed), n + 1);
        // запись сочетания
        capture_start();
        handle(VK_LCONTROL, 0, true);
        handle(VK_F9, 0, true);
        handle(VK_F9, 0, false);
        handle(VK_LCONTROL, 0, false);
        assert_eq!(events(), vec![HotEvent::Progress("LCtrl".into()), HotEvent::Progress("LCtrl+F9".into()), HotEvent::Captured("LCtrl+F9".into())]);
    }

    #[test]
    fn capture_cancel_clears_old_keys() {
        let _g = setup();
        set_bindings(vec![(Action::Dictate, "RAlt".into())]);
        capture_start();
        handle(VK_LCONTROL, 0, true);
        assert_eq!(ST.lock().unwrap().as_ref().unwrap().captured, vec![VK_LCONTROL]);
        capture_cancel();
        assert!(!CAPTURE.load(Ordering::Relaxed));
        assert!(ST.lock().unwrap().as_ref().unwrap().captured.is_empty());
        handle(VK_LCONTROL, 0, false);
        let _ = events();
        capture_start();
        handle(VK_F8, 0, true);
        handle(VK_F8, 0, false);
        let evs = events();
        assert!(evs.iter().any(|e| matches!(e, HotEvent::Captured(n) if n == "F8")), "{evs:?}");
        assert!(evs.iter().all(|e| !format!("{e:?}").contains("LCtrl")), "{evs:?}");
    }

    #[test]
    fn capture_times_out_by_itself() {
        let _g = setup();
        capture_start_ms(40);
        assert!(CAPTURE.load(Ordering::Relaxed));
        handle(VK_LCONTROL, 0, true);
        // медленная машина сборки может проснуться позже: ждём до 5 с, а не ровно 140 мс
        for _ in 0..250 {
            if !CAPTURE.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!CAPTURE.load(Ordering::Relaxed));
        assert!(ST.lock().unwrap().as_ref().unwrap().captured.is_empty());
        let evs = events();
        assert!(evs.iter().any(|e| matches!(e, HotEvent::Captured(n) if n == "Esc")), "{evs:?}");
        handle(VK_LCONTROL, 0, false);
        // обычная запись не отменяется старым таймером
        let _ = events();
        capture_start_ms(1000);
        handle(VK_F9, 0, true);
        handle(VK_F9, 0, false);
        std::thread::sleep(std::time::Duration::from_millis(1300));
        let caps: Vec<String> = events().into_iter().filter_map(|e| if let HotEvent::Captured(n) = e { Some(n) } else { None }).collect();
        assert_eq!(caps, vec!["F9".to_string()]);
    }

    #[test]
    fn altgr_with_modifier_only_binding() {
        let _g = setup();
        set_bindings(vec![(Action::Dictate, "RAlt".into())]);
        handle(VK_RMENU, 0, true);
        assert!(!handle(0x51, 0x10, true));
        handle(0x51, 0x10, false);
        handle(VK_RMENU, 0, false);
        assert_eq!(events(), vec![HotEvent::Down(Action::Dictate), HotEvent::OtherKey, HotEvent::Up(Action::Dictate)]);
    }
}
