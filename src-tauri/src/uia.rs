//! Глаза и руки агента: дерево UI Automation активного окна (роль, имя, значение, координаты)
//! и действия по элементам: клик, ввод текста, скролл.
//! Формат таблицы элементов и правило stale_target — идеи Freefall (MIT), см. THIRD_PARTY.md;
//! код самостоятельный: win/uia.rs (IUIAutomation) и mac/uia.rs (AXUIElement).
use std::sync::Mutex;
use std::time::Duration;

#[cfg_attr(windows, path = "win/uia.rs")]
#[cfg_attr(target_os = "macos", path = "mac/uia.rs")]
mod os;
pub use os::focused;

pub const MAX_NODES: usize = 120;

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub id: usize,
    pub role: String,
    pub name: String,
    pub value: String,
    /// "invoke" (нажимается через InvokePattern) | "value" (есть ValuePattern) | ""
    pub action: String,
    /// Экранные пиксели.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub enabled: bool,
    pub focused: bool,
    pub password: bool,
    /// Путь по индексам детей от корня окна — для повторного поиска элемента.
    pub path: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub hwnd: isize,
    pub exe: String,
    pub title: String,
    pub nodes: Vec<Node>,
    pub truncated: bool,
    raw: bool,
}

#[derive(Clone, Debug)]
pub struct ActResult {
    pub message: String,
    pub snapshot: Snapshot,
}

static LAST: Mutex<Option<Snapshot>> = Mutex::new(None);

pub fn last() -> Option<Snapshot> {
    LAST.lock().unwrap().clone()
}

pub fn find(snap: &Snapshot, id: usize) -> Option<&Node> {
    snap.nodes.iter().find(|n| n.id == id)
}

pub fn center(n: &Node) -> (i32, i32) {
    (n.x + n.w / 2, n.y + n.h / 2)
}

pub fn role_of(ct: i32) -> &'static str {
    match ct {
        50000 => "button",
        50001 => "calendar",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "edit",
        50005 => "link",
        50006 => "image",
        50007 => "listitem",
        50008 => "list",
        50009 => "menu",
        50010 => "menubar",
        50011 => "menuitem",
        50012 => "progressbar",
        50013 => "radiobutton",
        50014 => "scrollbar",
        50015 => "slider",
        50016 => "spinner",
        50017 => "statusbar",
        50018 => "tab",
        50019 => "tabitem",
        50020 => "text",
        50021 => "toolbar",
        50022 => "tooltip",
        50023 => "tree",
        50024 => "treeitem",
        50025 => "custom",
        50026 => "group",
        50027 => "thumb",
        50028 => "datagrid",
        50029 => "dataitem",
        50030 => "document",
        50031 => "splitbutton",
        50032 => "window",
        50033 => "pane",
        50034 => "header",
        50035 => "headeritem",
        50036 => "table",
        50037 => "titlebar",
        50038 => "separator",
        50039 => "semanticzoom",
        50040 => "appbar",
        _ => "element",
    }
}

/// Однострочный текст для таблицы: без управляющих символов, сжатые пробелы, обрезка.
pub fn clean(s: &str, max: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() || c == '\u{200b}' || c == '\u{feff}' || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c })
        .collect();
    let one = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > max {
        let mut t: String = one.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    } else {
        one
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
}

/// Таблица для модели: по строке на элемент.
pub fn format(s: &Snapshot) -> String {
    let mut out = format!(
        "Active window: {} — {} · {} elements{}\n",
        quote(&s.title),
        s.exe,
        s.nodes.len(),
        if s.truncated { " (truncated; narrow the view or scroll)" } else { "" }
    );
    if s.nodes.is_empty() {
        out.push_str("(no accessible elements — use screenshot or keyboard)\n");
    }
    for n in &s.nodes {
        let (cx, cy) = center(n);
        let mut line = format!("#{} {}", n.id, n.role);
        if !n.name.is_empty() {
            line.push(' ');
            line.push_str(&quote(&n.name));
        }
        if !n.value.is_empty() && n.value != n.name {
            line.push_str(&format!(" = {}", quote(&n.value)));
        }
        if n.password {
            line.push_str(" (password)");
        }
        if !n.enabled {
            line.push_str(" (disabled)");
        }
        if n.focused {
            line.push_str(" (focused)");
        }
        line.push_str(&format!(" @{},{} {}x{}", cx, cy, n.w, n.h));
        if n.action == "invoke" {
            line.push_str(" [invoke]");
        } else if n.action == "value" {
            line.push_str(" [value]");
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Прочитать дерево активного окна; сохраняется как последний снимок для действий по element_id.
pub fn read_active() -> Result<Snapshot, String> {
    let fg = crate::winutil::foreground();
    if fg.hwnd == 0 {
        return Err("No active window".into());
    }
    if fg.exe.eq_ignore_ascii_case("voxly.exe") {
        // агент не трогает собственные окна Voxly (поле задачи, кнопки-подсказки)
        return Err("Voxly's own window is in front — it is not the target. Open or switch to the app the task needs (open_app, list_windows, window).".into());
    }
    read_window(fg.hwnd, &fg.exe, &fg.title)
}

pub fn read_window(hwnd: isize, exe: &str, title: &str) -> Result<Snapshot, String> {
    let (nodes, truncated, raw) = os::read(hwnd, exe)?;
    let snap = Snapshot { hwnd, exe: exe.to_string(), title: title.to_string(), nodes, truncated, raw };
    *LAST.lock().unwrap() = Some(snap.clone());
    Ok(snap)
}

fn snapshot_for(id: usize) -> Result<(Snapshot, Node), String> {
    let snap = LAST.lock().unwrap().clone().ok_or("No UI snapshot yet. Call read_ui first.")?;
    let fg = crate::winutil::foreground();
    if fg.hwnd != snap.hwnd {
        return Err("The active window changed. Call read_ui again.".into());
    }
    let node = find(&snap, id).cloned().ok_or_else(|| format!("No element #{id}. Call read_ui again."))?;
    Ok((snap, node))
}

fn finish(action_msg: String, old_hwnd: isize) -> Result<ActResult, String> {
    std::thread::sleep(Duration::from_millis(280));
    let fg = crate::winutil::foreground();
    let snap = match read_window(fg.hwnd, &fg.exe, &fg.title) {
        Ok(s) => s,
        Err(_) => read_active()?,
    };
    let message = if snap.hwnd != old_hwnd { format!("{action_msg} Active window changed to \"{}\" — {}.", snap.title, snap.exe) } else { action_msg };
    Ok(ActResult { message, snapshot: snap })
}

/// Клик по элементу из последнего снимка: InvokePattern, иначе мышь по центру.
pub fn click_id(id: usize, button: &str, double: bool) -> Result<ActResult, String> {
    let (snap, node) = snapshot_for(id)?;
    if !node.enabled {
        return Err(format!("Element #{id} ({}) is disabled.", node.role));
    }
    let how = os::click(&snap, &node, button, double)?;
    let what = if node.name.is_empty() { format!("#{id} {}", node.role) } else { format!("#{id} {} \"{}\"", node.role, node.name) };
    finish(format!("{how} {what}."), snap.hwnd)
}

pub fn click_at(x: i32, y: i32, button: &str, double: bool) -> Result<ActResult, String> {
    let fg = crate::winutil::foreground();
    crate::input::click(x, y, button, double);
    finish(format!("Clicked at {x},{y}."), fg.hwnd)
}

/// Ввод текста: в элемент по id (ValuePattern, иначе фокус + вставка) или в текущее поле фокуса.
pub fn type_into(id: Option<usize>, text: &str, clear: bool) -> Result<ActResult, String> {
    let old_hwnd = crate::winutil::foreground().hwnd;
    let mut used_value = false;
    if let Some(id) = id {
        let (snap, node) = snapshot_for(id)?;
        if node.password {
            return Err("Refusing to type into a password field.".into());
        }
        if !node.enabled {
            return Err(format!("Element #{id} is disabled."));
        }
        used_value = os::set_text(&snap, &node, text, clear)?;
    }
    if !used_value {
        std::thread::sleep(Duration::from_millis(80));
        crate::hook::wait_modifiers_released(800);
        if clear {
            crate::input::press("ctrl+a")?;
            std::thread::sleep(Duration::from_millis(60));
            crate::input::press("delete")?;
            std::thread::sleep(Duration::from_millis(60));
        }
        if !text.is_empty() {
            let pasted = crate::winutil::paste(text, false).unwrap_or(false);
            if !pasted {
                crate::input::type_text(text);
            }
        }
    }
    let n = text.chars().count();
    let target = id.map(|i| format!("element #{i}")).unwrap_or_else(|| "the focused field".into());
    finish(format!("Typed {n} chars into {target}{}{}.", if clear { " (cleared first)" } else { "" }, if used_value { " via value pattern" } else { "" }), old_hwnd)
}

/// Скролл колесом мыши. at — точка под курсором; без неё скроллим в центре активного окна,
/// а не там, где случайно остался курсор.
/// Скролл: сначала UIA ScrollPattern (без мыши, с проверкой процента), иначе колесо мыши в точке.
/// Колесо — тот же путь, что у Freefall: ввод в окно под точкой; курсор возвращается на место.
pub fn scroll_ui(direction: &str, amount: i32, at: Option<(i32, i32)>) -> Result<ActResult, String> {
    let d = direction.trim().to_lowercase();
    let (horizontal, forward) = match d.as_str() {
        "down" | "page_down" | "pagedown" => (false, true),
        "up" | "page_up" | "pageup" => (false, false),
        "right" => (true, true),
        "left" => (true, false),
        _ => return Err("direction must be down, up, left or right".into()),
    };
    let notches = amount.clamp(1, 15);
    let fg = crate::winutil::foreground();
    let old_hwnd = fg.hwnd;
    let (x, y) = at.unwrap_or_else(|| {
        match crate::screen::window_rect(old_hwnd) {
            // чуть выше геометрического центра: там контент, а не нижняя панель/статус
            Some(f) if old_hwnd != 0 && f.width > 160 && f.height > 160 => (f.left + f.width / 2, f.top + f.height * 42 / 100),
            _ => crate::input::cursor_pos(),
        }
    });
    let word = match (horizontal, forward) { (false, true) => "down", (false, false) => "up", (true, true) => "right", (true, false) => "left" };

    // 1) UI Automation
    let via_uia = os::uia_scroll(x, y, horizontal, forward, notches);
    if let Some((b, a)) = via_uia {
        if b >= 0.0 && a >= 0.0 && (a - b).abs() > 0.01 {
            return finish(format!("Scrolled {word} at {x},{y} (UI Automation): position {b:.0}% → {a:.0}%."), old_hwnd);
        }
        let edge = if forward { b >= 99.9 } else { b <= 0.1 && b >= 0.0 };
        if edge {
            return finish(format!("Already at the {} edge ({b:.0}%), nothing to scroll {word}.", if forward { "end" } else { "start" }), old_hwnd);
        }
    }

    // 2) колесо мыши в точке, курсор вернуть
    let saved = crate::input::cursor_pos();
    crate::input::move_to(x, y);
    std::thread::sleep(Duration::from_millis(90));
    if horizontal {
        crate::input::hscroll(forward, notches);
    } else {
        crate::input::scroll(forward, notches);
    }
    std::thread::sleep(Duration::from_millis(60));
    crate::input::move_to(saved.0, saved.1);
    let check = os::scroll_pos(x, y, horizontal);
    let tail = match (via_uia, check) {
        (Some((b, _)), Some(a)) if b >= 0.0 && a >= 0.0 => {
            if (a - b).abs() > 0.01 { format!(" Position {b:.0}% → {a:.0}%.") } else { " Position did not change: try another point (element_id of the list/document), drag the scrollbar, or press_keys pagedown.".to_string() }
        }
        _ => " Compare the fresh table with the previous one to confirm the content moved.".to_string(),
    };
    finish(format!("Scrolled {word} {notches} notch(es) with the mouse wheel at {x},{y}.{tail}"), old_hwnd)
}

/// Enter в адресной строке или в поле поиска ничего не отправляет — без карточки.
pub fn enter_is_harmless(role: &str, name: &str) -> bool {
    let n = name.to_lowercase();
    matches!(role, "edit" | "combobox")
        && ["address", "адрес", "adresse", "search", "поиск", "найти", "suche", "url"].iter().any(|w| n.contains(w))
        && !["message", "сообщ", "nachricht", "reply", "ответ", "comment", "коммент", "post"].iter().any(|w| n.contains(w))
}

// ---------------- вкладки браузера без DevTools-порта ----------------

/// Вкладка из полосы вкладок Chromium-браузера (Brave, Chrome, Edge) через UI Automation.
#[derive(Clone, Debug)]
pub struct UiTab {
    pub title: String,
    pub raw: String,
    pub selected: bool,
}

pub fn is_tab_browser(exe: &str) -> bool {
    let e = exe.to_lowercase();
    ["brave.exe", "chrome.exe", "msedge.exe", "vivaldi.exe", "opera.exe", "chromium.exe", "safari.exe"].contains(&e.as_str())
}

/// «YouTube - Memory usage - 166 MB» → «YouTube».
pub fn tab_title(raw: &str) -> String {
    let mut t = raw.trim().to_string();
    for cut in [" - Memory usage", " - Использование памяти", " - Speicherverbrauch"] {
        if let Some(i) = t.find(cut) {
            t.truncate(i);
        }
    }
    t.trim().to_string()
}

/// Окно браузера: активное, если это браузер, иначе первое найденное.
pub fn browser_window() -> Option<crate::sys::Win> {
    let fg = crate::winutil::foreground();
    if is_tab_browser(&fg.exe) {
        return Some(crate::sys::Win { hwnd: fg.hwnd, title: fg.title.clone(), exe: fg.exe.clone(), minimized: false });
    }
    crate::sys::windows().into_iter().find(|w| is_tab_browser(&w.exe))
}

/// Вкладки браузера по UI Automation: (имя exe, hwnd, вкладки).
pub fn browser_tabs_uia() -> Result<(String, isize, Vec<UiTab>), String> {
    let w = browser_window().ok_or("No Brave, Chrome or Edge window is open.")?;
    let tabs = os::tabs(w.hwnd)?;
    Ok((w.exe, w.hwnd, tabs))
}

/// Закрыть вкладки по точным именам (raw), кнопкой «Close» на самой вкладке. Возвращает число закрытых.
pub fn close_tabs_uia(hwnd: isize, raws: &[String]) -> Result<usize, String> {
    let mut closed = 0;
    for raw in raws {
        let done = os::close_tab(hwnd, raw)?;
        if done {
            closed += 1;
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn live_browser_tabs() {
        let (exe, hwnd, tabs) = browser_tabs_uia().unwrap();
        println!("{exe} {hwnd}: {:?}", tabs.iter().map(|t| (&t.title, t.selected)).collect::<Vec<_>>());
        assert!(!tabs.is_empty());
    }

    #[test]
    #[ignore]
    fn live_read_title() {
        let t = std::env::var("VOXLY_TEST_TITLE").unwrap();
        let w = crate::sys::find_window(&t).expect("window");
        let snap = read_window(w.hwnd, &w.exe, &w.title).unwrap();
        println!("{}", format(&snap));
    }

    #[test]
    #[ignore]
    fn live_uia_scroll() {
        // окно, заданное VOXLY_TEST_HWND, прокручивается без мыши и фокуса
        let h: isize = std::env::var("VOXLY_TEST_HWND").unwrap().parse().unwrap();
        let r = crate::screen::window_rect(h).unwrap();
        let (x, y) = (r.left + r.width / 2, r.top + r.height / 2);
        let down = os::uia_scroll(x, y, false, true, 5).expect("scrollable");
        println!("down {down:?}");
        assert!(down.1 > down.0);
        let up = os::uia_scroll(x, y, false, false, 5).expect("scrollable");
        println!("up {up:?}");
        assert!(up.1 < up.0);
    }

    #[test]
    fn table_format_and_clean() {
        assert_eq!(clean("  Hello\n\tworld  ", 50), "Hello world");
        assert_eq!(clean("abcdefghij", 5), "abcd…");
        assert_eq!(role_of(50000), "button");
        assert_eq!(role_of(50004), "edit");
        let snap = Snapshot {
            hwnd: 1,
            exe: "brave.exe".into(),
            title: "TradingView — MNQ".into(),
            truncated: false,
            raw: false,
            nodes: vec![
                Node { id: 1, role: "button".into(), name: "Send".into(), action: "invoke".into(), x: 100, y: 40, w: 60, h: 20, enabled: true, focused: false, password: false, path: vec![0], ..Default::default() },
                Node { id: 2, role: "edit".into(), name: "Message".into(), value: "hi".into(), action: "value".into(), x: 0, y: 0, w: 200, h: 30, enabled: true, focused: true, password: false, path: vec![1], ..Default::default() },
            ],
        };
        let t = format(&snap);
        assert!(t.contains("Active window: \"TradingView — MNQ\" — brave.exe"));
        assert!(t.contains("#1 button \"Send\" @130,50 60x20 [invoke]"));
        assert!(t.contains("#2 edit \"Message\" = \"hi\" (focused) @100,15 200x30 [value]"));
    }

    /// Live (только чтение, без ввода): cargo test --release --lib uia::tests::live_read -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_read() {
        let snap = read_active().expect("read active window");
        let text = format(&snap);
        println!("{}", text.chars().take(1500).collect::<String>());
        assert!(!snap.exe.is_empty() || !snap.title.is_empty());
        assert!(!snap.nodes.is_empty(), "no UI Automation elements in the active window");
    }
}
