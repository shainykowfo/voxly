//! Глаза и руки агента: дерево UI Automation активного окна (роль, имя, значение, координаты)
//! и действия по элементам: клик, ввод текста, скролл.
//! Формат таблицы элементов и правило stale_target — идеи Freefall (MIT), см. THIRD_PARTY.md;
//! код самостоятельный, на windows-rs (IUIAutomation).
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{BSTR, IUnknown};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;

const MAX_NODES: usize = 120;
const MAX_VISITED: usize = 700;
const MAX_DEPTH: usize = 10;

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

fn bstr(r: windows::core::Result<BSTR>) -> String {
    r.map(|b| b.to_string()).unwrap_or_default()
}

fn with_uia<T>(f: impl FnOnce(&IUIAutomation) -> Result<T, String>) -> Result<T, String> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uninit = hr.is_ok();
        let r = (|| {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None::<&IUnknown>, CLSCTX_INPROC_SERVER).map_err(|e| format!("UI Automation unavailable: {e}"))?;
            f(&uia)
        })();
        if uninit {
            CoUninitialize();
        }
        r
    }
}

struct Walk<'a> {
    walker: &'a IUIAutomationTreeWalker,
    win: (i32, i32, i32, i32),
    has_win: bool,
    nodes: Vec<Node>,
    visited: usize,
    truncated: bool,
    stop: bool,
}

fn is_invokable(ct: i32) -> bool {
    matches!(ct, 50000 | 50002 | 50005 | 50007 | 50011 | 50013 | 50019 | 50024 | 50029 | 50031)
}

fn is_value_type(ct: i32) -> bool {
    matches!(ct, 50003 | 50004 | 50015 | 50016)
}

/// Всегда показываем, даже с пустым именем.
fn always_show(ct: i32) -> bool {
    matches!(ct, 50003 | 50004 | 50030)
}

impl Walk<'_> {
    fn run(&mut self, parent: &IUIAutomationElement, path: &mut Vec<usize>, depth: usize) {
        let mut child = match unsafe { self.walker.GetFirstChildElement(parent) } {
            Ok(c) => c,
            Err(_) => return,
        };
        let mut idx = 0usize;
        loop {
            if self.stop {
                return;
            }
            self.visited += 1;
            if self.visited > MAX_VISITED {
                self.truncated = true;
                self.stop = true;
                return;
            }
            path.push(idx);
            let off = unsafe { child.CurrentIsOffscreen() }.map(|b| b.as_bool()).unwrap_or(false);
            let rect: RECT = unsafe { child.CurrentBoundingRectangle() }.unwrap_or(RECT { left: 0, top: 0, right: 0, bottom: 0 });
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let (cx, cy) = (rect.left + w / 2, rect.top + h / 2);
            let in_win = !self.has_win || (w > 0 && h > 0 && cx >= self.win.0 && cx <= self.win.2 && cy >= self.win.1 && cy <= self.win.3);
            let visible = !off && w > 0 && h > 0 && in_win;
            if visible && !off {
                self.inspect(&child, rect, path);
            }
            if !off && depth + 1 < MAX_DEPTH && !self.stop {
                self.run(&child, path, depth + 1);
            }
            path.pop();
            match unsafe { self.walker.GetNextSiblingElement(&child) } {
                Ok(next) => {
                    child = next;
                    idx += 1;
                }
                Err(_) => return,
            }
        }
    }

    fn inspect(&mut self, el: &IUIAutomationElement, rect: RECT, path: &[usize]) {
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let (cx, cy) = (rect.left + w / 2, rect.top + h / 2);
        if self.has_win && !(cx >= self.win.0 && cx <= self.win.2 && cy >= self.win.1 && cy <= self.win.3) {
            return;
        }
        let ct = unsafe { el.CurrentControlType() }.map(|t| t.0).unwrap_or(0);
        let role = role_of(ct);
        let name = clean(&bstr(unsafe { el.CurrentName() }), 120);
        let mut value = String::new();
        let mut action = String::new();
        let mut password = false;

        if is_value_type(ct) {
            if let Ok(vp) = unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) } {
                action = "value".into();
                if ct == 50004 || ct == 50003 {
                    password = unsafe { el.CurrentIsPassword() }.map(|b| b.as_bool()).unwrap_or(false);
                }
                value = if password { "••••".into() } else { clean(&bstr(unsafe { vp.CurrentValue() }), 80) };
            }
        }
        if is_invokable(ct) || (ct == 50025 && !name.is_empty()) {
            if unsafe { el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }.is_ok() {
                action = "invoke".into();
            }
        }

        let include = match ct {
            50020 | 50006 => !name.is_empty(),                    // text, image
            50025 => !name.is_empty() && !action.is_empty(),     // custom
            50032 => !name.is_empty(),                           // window / dialog
            _ if is_invokable(ct) || always_show(ct) => always_show(ct) || !name.is_empty(),
            _ => false,
        };
        if !include {
            return;
        }
        // Telegram и подобные: у каждого сообщения 5–7 «колонок» dataitem с тем же прямоугольником — шум
        if ct == 50029 {
            if let Some(prev) = self.nodes.iter().rev().find(|n| n.role != "dataitem") {
                if (prev.x - rect.left).abs() <= 2 && (prev.y - rect.top).abs() <= 2 && (prev.w - w).abs() <= 2 && (prev.h - h).abs() <= 2 {
                    return;
                }
            }
        }
        if self.nodes.len() >= MAX_NODES {
            self.truncated = true;
            self.stop = true;
            return;
        }
        let enabled = unsafe { el.CurrentIsEnabled() }.map(|b| b.as_bool()).unwrap_or(true);
        let focused = unsafe { el.CurrentHasKeyboardFocus() }.map(|b| b.as_bool()).unwrap_or(false);
        let id = self.nodes.len() + 1;
        self.nodes.push(Node { id, role: role.into(), name, value, action, x: rect.left, y: rect.top, w, h, enabled, focused, password, path: path.to_vec() });
    }
}

fn read_inner(uia: &IUIAutomation, hwnd: isize, raw: bool) -> Result<(Vec<Node>, bool, (i32, i32, i32, i32)), String> {
    let root = unsafe { uia.ElementFromHandle(HWND(hwnd as *mut std::ffi::c_void)) }.map_err(|_| "Cannot read the active window with UI Automation".to_string())?;
    let walker = if raw { unsafe { uia.RawViewWalker() } } else { unsafe { uia.ControlViewWalker() } }.map_err(|e| e.to_string())?;
    let wr: RECT = unsafe { root.CurrentBoundingRectangle() }.unwrap_or(RECT { left: 0, top: 0, right: 0, bottom: 0 });
    let has_win = wr.right > wr.left && wr.bottom > wr.top;
    let mut w = Walk { walker: &walker, win: (wr.left, wr.top, wr.right, wr.bottom), has_win, nodes: vec![], visited: 0, truncated: false, stop: false };
    let mut path = vec![];
    w.run(&root, &mut path, 0);
    Ok((w.nodes, w.truncated, (wr.left, wr.top, wr.right, wr.bottom)))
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
    let mut raw = false;
    let (mut nodes, mut truncated, _) = with_uia(|uia| read_inner(uia, hwnd, false))?;
    if nodes.len() < 2 {
        // некоторые приложения (Qt, WinUI, игры) не отдают ControlView — пробуем RawView
        if let Ok((rn, rt, _)) = with_uia(|uia| read_inner(uia, hwnd, true)) {
            if rn.len() > nodes.len() {
                nodes = rn;
                truncated = rt;
                raw = true;
            }
        }
    }
    let snap = Snapshot { hwnd, exe: exe.to_string(), title: title.to_string(), nodes, truncated, raw };
    *LAST.lock().unwrap() = Some(snap.clone());
    Ok(snap)
}

fn nth_child(walker: &IUIAutomationTreeWalker, parent: &IUIAutomationElement, n: usize) -> Option<IUIAutomationElement> {
    let mut el = unsafe { walker.GetFirstChildElement(parent) }.ok()?;
    for _ in 0..n {
        el = unsafe { walker.GetNextSiblingElement(&el) }.ok()?;
    }
    Some(el)
}

fn at_path(walker: &IUIAutomationTreeWalker, root: &IUIAutomationElement, path: &[usize]) -> Option<IUIAutomationElement> {
    let mut cur = root.clone();
    for &i in path {
        cur = nth_child(walker, &cur, i)?;
    }
    Some(cur)
}

/// Сверить элемент с последним снимком: тот же путь, роль, имя и место на экране.
fn verify(uia: &IUIAutomation, snap: &Snapshot, node: &Node) -> Result<IUIAutomationElement, String> {
    let stale = || "stale_target: the screen changed. Call read_ui and use the new id.".to_string();
    let root = unsafe { uia.ElementFromHandle(HWND(snap.hwnd as *mut std::ffi::c_void)) }.map_err(|_| "stale_target: window is gone. Call read_ui again.".to_string())?;
    let walker = if snap.raw { unsafe { uia.RawViewWalker() } } else { unsafe { uia.ControlViewWalker() } }.map_err(|_| stale())?;
    let el = at_path(&walker, &root, &node.path).ok_or_else(stale)?;
    let ct = unsafe { el.CurrentControlType() }.map(|t| t.0).unwrap_or(0);
    if role_of(ct) != node.role {
        return Err(stale());
    }
    let name = clean(&bstr(unsafe { el.CurrentName() }), 120);
    if name != node.name {
        return Err(stale());
    }
    let r = unsafe { el.CurrentBoundingRectangle() }.map_err(|_| stale())?;
    let moved = (r.left - node.x).abs() > 12 || (r.top - node.y).abs() > 12 || ((r.right - r.left) - node.w).abs() > 12 || ((r.bottom - r.top) - node.h).abs() > 12;
    if moved {
        return Err(stale());
    }
    Ok(el)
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
    let mut how = "";
    with_uia(|uia| {
        let el = verify(uia, &snap, &node)?;
        if button == "left" && !double {
            if let Ok(p) = unsafe { el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) } {
                if unsafe { p.Invoke() }.is_ok() {
                    how = "Invoked";
                    return Ok(());
                }
            }
        }
        let r = unsafe { el.CurrentBoundingRectangle() }.map_err(|_| "stale_target: call read_ui again.".to_string())?;
        crate::input::click(r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) / 2, button, double);
        how = "Clicked";
        Ok(())
    })?;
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
        with_uia(|uia| {
            let el = verify(uia, &snap, &node)?;
            if let Ok(vp) = unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) } {
                let old = bstr(unsafe { vp.CurrentValue() });
                let next = if clear { text.to_string() } else { format!("{old}{text}") };
                if unsafe { vp.SetValue(&BSTR::from(next.as_str())) }.is_ok() {
                    used_value = true;
                    return Ok(());
                }
            }
            unsafe { el.SetFocus() }.map_err(|_| format!("Cannot focus element #{id}"))?;
            Ok(())
        })?;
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
/// Найти ближайший прокручиваемый элемент (сам или предок) в нужной оси.
fn scrollable_at(uia: &IUIAutomation, x: i32, y: i32, horizontal: bool) -> Option<IUIAutomationScrollPattern> {
    let mut el = unsafe { uia.ElementFromPoint(windows::Win32::Foundation::POINT { x, y }) }.ok()?;
    let walker = unsafe { uia.ControlViewWalker() }.ok()?;
    for _ in 0..25 {
        if let Ok(p) = unsafe { el.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId) } {
            let ok = if horizontal { unsafe { p.CurrentHorizontallyScrollable() } } else { unsafe { p.CurrentVerticallyScrollable() } };
            if ok.map(|b| b.as_bool()).unwrap_or(false) {
                return Some(p);
            }
        }
        el = unsafe { walker.GetParentElement(&el) }.ok()?;
    }
    None
}

fn scroll_percent(p: &IUIAutomationScrollPattern, horizontal: bool) -> f64 {
    if horizontal { unsafe { p.CurrentHorizontalScrollPercent() }.unwrap_or(-1.0) } else { unsafe { p.CurrentVerticalScrollPercent() }.unwrap_or(-1.0) }
}

/// Прокрутка через ScrollPattern без мыши: (процент до, процент после) или None, если прокручивать нечего.
pub fn uia_scroll(x: i32, y: i32, horizontal: bool, forward: bool, notches: i32) -> Option<(f64, f64)> {
    with_uia(|uia| {
        let Some(p) = scrollable_at(uia, x, y, horizontal) else { return Ok(None) };
        let before = scroll_percent(&p, horizontal);
        let amt = if forward { ScrollAmount_SmallIncrement } else { ScrollAmount_SmallDecrement };
        for _ in 0..(notches * 3) {
            let r = if horizontal { unsafe { p.Scroll(amt, ScrollAmount_NoAmount) } } else { unsafe { p.Scroll(ScrollAmount_NoAmount, amt) } };
            if r.is_err() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(60));
        Ok(Some((before, scroll_percent(&p, horizontal))))
    })
    .unwrap_or(None)
}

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
        let mut r = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let ok = old_hwnd != 0 && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(old_hwnd as windows_sys::Win32::Foundation::HWND, &mut r) } != 0;
        if ok && r.right - r.left > 160 && r.bottom - r.top > 160 {
            // чуть выше геометрического центра: там контент, а не нижняя панель/статус
            (r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) * 42 / 100)
        } else {
            crate::input::cursor_pos()
        }
    });
    let word = match (horizontal, forward) { (false, true) => "down", (false, false) => "up", (true, true) => "right", (true, false) => "left" };

    // 1) UI Automation
    let via_uia = uia_scroll(x, y, horizontal, forward, notches);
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
    let check = with_uia(|uia| Ok(scrollable_at(uia, x, y, horizontal).map(|p| scroll_percent(&p, horizontal)))).unwrap_or(None);
    let tail = match (via_uia, check) {
        (Some((b, _)), Some(a)) if b >= 0.0 && a >= 0.0 => {
            if (a - b).abs() > 0.01 { format!(" Position {b:.0}% → {a:.0}%.") } else { " Position did not change: try another point (element_id of the list/document), drag the scrollbar, or press_keys pagedown.".to_string() }
        }
        _ => " Compare the fresh table with the previous one to confirm the content moved.".to_string(),
    };
    finish(format!("Scrolled {word} {notches} notch(es) with the mouse wheel at {x},{y}.{tail}"), old_hwnd)
}

/// Роль и имя элемента с фокусом клавиатуры (для решения, опасен ли Enter).
pub fn focused() -> Option<(String, String)> {
    with_uia(|uia| {
        let el = unsafe { uia.GetFocusedElement() }.map_err(|e| e.to_string())?;
        let ct = unsafe { el.CurrentControlType() }.map(|t| t.0).unwrap_or(0);
        Ok((role_of(ct).to_string(), bstr(unsafe { el.CurrentName() })))
    })
    .ok()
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

fn is_tab_browser(exe: &str) -> bool {
    let e = exe.to_lowercase();
    ["brave.exe", "chrome.exe", "msedge.exe", "vivaldi.exe", "opera.exe", "chromium.exe"].contains(&e.as_str())
}

/// «YouTube - Memory usage - 166 MB» → «YouTube».
fn tab_title(raw: &str) -> String {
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

fn tab_elements(uia: &IUIAutomation, hwnd: isize) -> Result<Vec<IUIAutomationElement>, String> {
    let root = unsafe { uia.ElementFromHandle(HWND(hwnd as *mut std::ffi::c_void)) }.map_err(|_| "Cannot read the browser window".to_string())?;
    let cond = unsafe { uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_TabItemControlTypeId.0)) }.map_err(|e| e.to_string())?;
    let arr = unsafe { root.FindAll(TreeScope_Descendants, &cond) }.map_err(|e| e.to_string())?;
    let n = unsafe { arr.Length() }.unwrap_or(0);
    let mut out = vec![];
    for i in 0..n {
        if let Ok(el) = unsafe { arr.GetElement(i) } {
            out.push(el);
        }
    }
    Ok(out)
}

fn ui_tab(el: &IUIAutomationElement) -> UiTab {
    let raw = bstr(unsafe { el.CurrentName() });
    let selected = unsafe { el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) }
        .ok()
        .and_then(|p| unsafe { p.CurrentIsSelected() }.ok())
        .map(|b| b.as_bool())
        .unwrap_or(false);
    UiTab { title: tab_title(&raw), raw, selected }
}

/// Вкладки браузера по UI Automation: (имя exe, hwnd, вкладки).
pub fn browser_tabs_uia() -> Result<(String, isize, Vec<UiTab>), String> {
    let w = browser_window().ok_or("No Brave, Chrome or Edge window is open.")?;
    let tabs = with_uia(|uia| Ok(tab_elements(uia, w.hwnd)?.iter().map(ui_tab).collect::<Vec<_>>()))?;
    Ok((w.exe, w.hwnd, tabs))
}

/// Закрыть вкладки по точным именам (raw), кнопкой «Close» на самой вкладке. Возвращает число закрытых.
pub fn close_tabs_uia(hwnd: isize, raws: &[String]) -> Result<usize, String> {
    let mut closed = 0;
    for raw in raws {
        let done = with_uia(|uia| {
            let els = tab_elements(uia, hwnd)?;
            let Some(el) = els.iter().find(|e| bstr(unsafe { e.CurrentName() }) == *raw) else { return Ok(false) };
            let bcond = unsafe { uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ButtonControlTypeId.0)) }.map_err(|e| e.to_string())?;
            if let Ok(btn) = unsafe { el.FindFirst(TreeScope_Descendants, &bcond) } {
                if let Ok(inv) = unsafe { btn.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) } {
                    return Ok(unsafe { inv.Invoke() }.is_ok());
                }
            }
            Ok(false)
        })?;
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
        let mut r = windows_sys::Win32::Foundation::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(h as _, &mut r) };
        let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let down = uia_scroll(x, y, false, true, 5).expect("scrollable");
        println!("down {down:?}");
        assert!(down.1 > down.0);
        let up = uia_scroll(x, y, false, false, 5).expect("scrollable");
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
