//! Дерево интерфейса в macOS: AXUIElement. Роли приводим к тем же именам, что и в Windows.
use super::{center, clean, is_tab_browser, tab_title, Node, Snapshot, UiTab, MAX_NODES};
use crate::mac::*;
use core_foundation::array::CFArray;
use core_foundation::string::CFString;
use std::time::{Duration, Instant};

const MAX_VISITED: usize = 2500;
const MAX_DEPTH: usize = 45;
/// Дерево большой страницы читаем не дольше этого: агент ждёт.
const MAX_TIME: Duration = Duration::from_secs(4);

const ATTRS: [&str; 11] = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXPlaceholderValue", "AXEnabled", "AXFocused", "AXPosition", "AXSize", "AXChildren"];

struct Info {
    role: &'static str,
    name: String,
    value: String,
    enabled: bool,
    focused: bool,
    password: bool,
    rect: Rect,
    kids: Vec<El>,
}

fn role_name(role: &str, sub: &str) -> &'static str {
    match (role, sub) {
        (_, "AXTabButton") => "tabitem",
        ("AXWindow" | "AXSheet" | "AXDialog", _) => "window",
        ("AXButton" | "AXMenuButton" | "AXDisclosureTriangle" | "AXColorWell", _) => "button",
        ("AXCheckBox" | "AXSwitch", _) => "checkbox",
        ("AXRadioButton", _) => "radiobutton",
        ("AXPopUpButton" | "AXComboBox", _) => "combobox",
        ("AXTextField" | "AXTextArea" | "AXSearchField", _) => "edit",
        ("AXLink", _) => "link",
        ("AXImage", _) => "image",
        ("AXStaticText" | "AXHeading", _) => "text",
        ("AXSlider", _) => "slider",
        ("AXIncrementor", _) => "spinner",
        ("AXMenuItem" | "AXMenuBarItem", _) => "menuitem",
        ("AXRow", _) => "listitem",
        ("AXCell", _) => "dataitem",
        ("AXWebArea", _) => "document",
        _ => "group",
    }
}

fn read_info(e: &El, attrs: &CFArray<CFString>) -> Option<Info> {
    let mut v = e.get_many(attrs);
    if v.len() != ATTRS.len() {
        return None;
    }
    let mut take = |i: usize| std::mem::replace(&mut v[i], Val::None);
    let text = |v: Val| match v {
        Val::Str(s) => s,
        Val::Num(n) => n.to_string(),
        Val::Bool(b) => (b as u8).to_string(),
        _ => String::new(),
    };
    let sub = text(take(1));
    let role = role_name(&text(take(0)), &sub);
    let (title, desc, value, hint) = (text(take(2)), text(take(3)), text(take(4)), text(take(5)));
    let enabled = !matches!(take(6), Val::Bool(false));
    let focused = matches!(take(7), Val::Bool(true));
    let (Val::Point(at), Val::Size(size)) = (take(8), take(9)) else { return None };
    let kids = match take(10) {
        Val::List(l) => l,
        _ => vec![],
    };
    let password = sub == "AXSecureTextField";
    let name = [title, desc, if role == "text" { value.clone() } else { String::new() }, hint].into_iter().find(|s| !s.trim().is_empty()).unwrap_or_default();
    let value = match role {
        "edit" | "combobox" | "slider" | "spinner" if password => "••••".into(),
        "edit" | "combobox" | "slider" | "spinner" => clean(&value, 80),
        "checkbox" | "radiobutton" => value,
        _ => String::new(),
    };
    Some(Info { role, name: clean(&name, 120), value, enabled, focused, password, rect: Rect { at, size }, kids })
}

struct Walk {
    attrs: CFArray<CFString>,
    win: Rect,
    nodes: Vec<Node>,
    visited: usize,
    started: Instant,
    truncated: bool,
}

impl Walk {
    fn run(&mut self, kids: &[El], path: &mut Vec<usize>, depth: usize) {
        for (i, k) in kids.iter().enumerate() {
            if self.truncated {
                return;
            }
            self.visited += 1;
            if self.visited > MAX_VISITED || self.nodes.len() >= MAX_NODES || self.started.elapsed() > MAX_TIME {
                self.truncated = true;
                return;
            }
            let Some(info) = read_info(k, &self.attrs) else { continue };
            let r = info.rect;
            let (cx, cy) = (r.at.x + r.size.w / 2.0, r.at.y + r.size.h / 2.0);
            let w = self.win;
            // за пределами окна: у прокрученных страниц там сотни элементов
            let seen = r.at.x < w.at.x + w.size.w && r.at.x + r.size.w > w.at.x && r.at.y < w.at.y + w.size.h && r.at.y + r.size.h > w.at.y;
            if !seen && r.size.w > 0.0 && r.size.h > 0.0 {
                continue;
            }
            path.push(i);
            let inside = cx >= w.at.x && cx <= w.at.x + w.size.w && cy >= w.at.y && cy <= w.at.y + w.size.h;
            let shown = match info.role {
                "edit" | "combobox" => true,
                "group" => false,
                "dataitem" | "listitem" | "document" => !info.name.is_empty(),
                _ => !info.name.is_empty(),
            };
            if shown && inside && r.size.w > 0.0 && r.size.h > 0.0 {
                let action = match info.role {
                    "button" | "checkbox" | "radiobutton" | "link" | "menuitem" | "tabitem" => "invoke",
                    "edit" | "slider" | "spinner" => "value",
                    _ => "",
                };
                self.nodes.push(Node {
                    id: self.nodes.len() + 1,
                    role: info.role.into(),
                    name: info.name,
                    value: info.value,
                    action: action.into(),
                    x: r.at.x as i32,
                    y: r.at.y as i32,
                    w: r.size.w as i32,
                    h: r.size.h as i32,
                    enabled: info.enabled,
                    focused: info.focused,
                    password: info.password,
                    path: path.clone(),
                });
            }
            // внутри кнопок и ссылок — те же подписи второй раз
            if depth < MAX_DEPTH && !matches!(info.role, "button" | "link" | "text" | "image" | "checkbox") {
                self.run(&info.kids, path, depth + 1);
            }
            path.pop();
        }
    }
}

fn need_access() -> Result<(), String> {
    if trusted(false) {
        Ok(())
    } else {
        Err("Voxly has no Accessibility permission: System Settings → Privacy & Security → Accessibility.".into())
    }
}

/// (элементы, обрезано, RawView — только Windows)
pub fn read(id: isize, exe: &str) -> Result<(Vec<Node>, bool, bool), String> {
    need_access()?;
    let info = window_info(id).ok_or("Cannot read the active window")?;
    let app = El::app(info.pid);
    // Chromium и Electron строят дерево только по просьбе
    let woke = app.set_flag("AXManualAccessibility", true) | (is_tab_browser(exe) && !app.flag("AXEnhancedUserInterface") && app.set_flag("AXEnhancedUserInterface", true));
    let win = ax_window(id).or_else(|| app.child("AXFocusedWindow")).ok_or("Cannot read the active window")?;
    let scan = || {
        let mut w = Walk { attrs: names(&ATTRS), win: win.rect().unwrap_or(info.rect), nodes: vec![], visited: 0, started: Instant::now(), truncated: false };
        w.run(&win.list("AXChildren"), &mut vec![], 0);
        w
    };
    let mut w = scan();
    if woke && w.nodes.len() < 12 {
        std::thread::sleep(Duration::from_millis(500));
        w = scan();
    }
    Ok((w.nodes, w.truncated, false))
}

/// Тот же элемент, что и в снимке: путь, роль, имя и место на экране.
fn verify(snap: &Snapshot, node: &Node) -> Result<El, String> {
    let stale = || "stale_target: the screen changed. Call read_ui and use the new id.".to_string();
    let mut cur = ax_window(snap.hwnd).ok_or("stale_target: window is gone. Call read_ui again.")?;
    for &i in &node.path {
        cur = cur.list("AXChildren").into_iter().nth(i).ok_or_else(stale)?;
    }
    let info = read_info(&cur, &names(&ATTRS)).ok_or_else(stale)?;
    let r = info.rect;
    let near = |a: f64, b: i32| (a - b as f64).abs() <= 12.0;
    if info.role != node.role || info.name != node.name || !(near(r.at.x, node.x) && near(r.at.y, node.y) && near(r.size.w, node.w) && near(r.size.h, node.h)) {
        return Err(stale());
    }
    Ok(cur)
}

pub fn click(snap: &Snapshot, node: &Node, button: &str, double: bool) -> Result<&'static str, String> {
    let el = verify(snap, node)?;
    if button == "left" && !double && node.action == "invoke" && el.can("AXPress") && el.act("AXPress") {
        return Ok("Invoked");
    }
    let (x, y) = center(node);
    crate::input::click(x, y, button, double);
    Ok("Clicked")
}

/// Поле в фокус; текст вставит вызывающий: запись в AXValue многие программы не замечают.
pub fn set_text(snap: &Snapshot, node: &Node, _text: &str, _clear: bool) -> Result<bool, String> {
    let el = verify(snap, node)?;
    el.set_flag("AXFocused", true);
    std::thread::sleep(Duration::from_millis(60));
    if !el.flag("AXFocused") {
        let (x, y) = center(node);
        crate::input::click(x, y, "left", false);
        std::thread::sleep(Duration::from_millis(80));
    }
    Ok(false)
}

/// В macOS прокручиваем колесом: у AX нет прокрутки по шагам.
pub fn uia_scroll(_x: i32, _y: i32, _horizontal: bool, _forward: bool, _notches: i32) -> Option<(f64, f64)> {
    None
}

pub fn scroll_pos(_x: i32, _y: i32, _horizontal: bool) -> Option<f64> {
    None
}

/// Роль и имя элемента с фокусом клавиатуры (для решения, опасен ли Enter).
pub fn focused() -> Option<(String, String)> {
    let app = crate::winutil::front_pid().map(El::app);
    let e = app.and_then(|a| a.child("AXFocusedUIElement")).or_else(|| El::system().child("AXFocusedUIElement"))?;
    let i = read_info(&e, &names(&ATTRS))?;
    Some((i.role.to_string(), i.name))
}

/// Вкладки окна браузера: кнопки внутри AXTabGroup. В саму страницу не заходим.
fn tab_elements(id: isize) -> Result<Vec<El>, String> {
    need_access()?;
    fn walk(e: &El, in_group: bool, depth: usize, left: &mut usize, out: &mut Vec<El>) {
        if depth > 14 || *left == 0 {
            return;
        }
        *left -= 1;
        let role = e.str("AXRole");
        if role == "AXWebArea" {
            return;
        }
        if in_group && (role == "AXRadioButton" || e.str("AXSubrole") == "AXTabButton") {
            out.push(e.clone());
            return;
        }
        for k in e.list("AXChildren") {
            walk(&k, in_group || role == "AXTabGroup", depth + 1, left, out);
        }
    }
    let win = ax_window(id).ok_or("Cannot read the browser window")?;
    let mut out = vec![];
    walk(&win, false, 0, &mut 600, &mut out);
    Ok(out)
}

fn raw_name(e: &El) -> String {
    let t = e.str("AXTitle");
    if t.is_empty() { e.str("AXDescription") } else { t }
}

pub fn tabs(id: isize) -> Result<Vec<UiTab>, String> {
    let on = |e: &El| matches!(e.get("AXValue"), Val::Num(n) if n > 0.0) || e.flag("AXValue") || e.flag("AXSelected");
    Ok(tab_elements(id)?.iter().map(|e| { let raw = raw_name(e); UiTab { title: tab_title(&raw), selected: on(e), raw } }).collect())
}

pub fn close_tab(id: isize, raw: &str) -> Result<bool, String> {
    let els = tab_elements(id)?;
    let Some(t) = els.iter().find(|e| raw_name(e) == raw) else { return Ok(false) };
    Ok(t.list("AXChildren").iter().find(|b| b.str("AXRole") == "AXButton").map(|b| b.act("AXPress")).unwrap_or(false))
}
