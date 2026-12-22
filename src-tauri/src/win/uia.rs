//! UI Automation в Windows: чтение дерева и действия по элементам.
use super::{clean, role_of, tab_title, Node, Snapshot, UiTab, MAX_NODES};
use std::time::Duration;
use windows::core::{BSTR, IUnknown};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;

const MAX_VISITED: usize = 700;
const MAX_DEPTH: usize = 10;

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

/// (элементы, обрезано, RawView)
pub fn read(hwnd: isize, _exe: &str) -> Result<(Vec<Node>, bool, bool), String> {
    let (nodes, truncated, _) = with_uia(|uia| read_inner(uia, hwnd, false))?;
    if nodes.len() < 2 {
        // некоторые приложения (Qt, WinUI, игры) не отдают ControlView — пробуем RawView
        if let Ok((rn, rt, _)) = with_uia(|uia| read_inner(uia, hwnd, true)) {
            if rn.len() > nodes.len() {
                return Ok((rn, rt, true));
            }
        }
    }
    Ok((nodes, truncated, false))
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

/// Клик по элементу: InvokePattern, иначе мышь по центру.
pub fn click(snap: &Snapshot, node: &Node, button: &str, double: bool) -> Result<&'static str, String> {
    let mut how = "";
    with_uia(|uia| {
        let el = verify(uia, snap, node)?;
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
    Ok(how)
}

/// true — текст записан через ValuePattern; false — элемент в фокусе, текст надо вставить.
pub fn set_text(snap: &Snapshot, node: &Node, text: &str, clear: bool) -> Result<bool, String> {
    with_uia(|uia| {
        let el = verify(uia, snap, node)?;
        if let Ok(vp) = unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) } {
            let old = bstr(unsafe { vp.CurrentValue() });
            let next = if clear { text.to_string() } else { format!("{old}{text}") };
            if unsafe { vp.SetValue(&BSTR::from(next.as_str())) }.is_ok() {
                return Ok(true);
            }
        }
        unsafe { el.SetFocus() }.map_err(|_| format!("Cannot focus element #{}", node.id))?;
        Ok(false)
    })
}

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

/// Процент прокрутки под точкой.
pub fn scroll_pos(x: i32, y: i32, horizontal: bool) -> Option<f64> {
    with_uia(|uia| Ok(scrollable_at(uia, x, y, horizontal).map(|p| scroll_percent(&p, horizontal)))).unwrap_or(None)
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

pub fn tabs(hwnd: isize) -> Result<Vec<UiTab>, String> {
    with_uia(|uia| Ok(tab_elements(uia, hwnd)?.iter().map(ui_tab).collect()))
}

pub fn close_tab(hwnd: isize, raw: &str) -> Result<bool, String> {
    with_uia(|uia| {
            let els = tab_elements(uia, hwnd)?;
            let Some(el) = els.iter().find(|e| bstr(unsafe { e.CurrentName() }) == raw) else { return Ok(false) };
            let bcond = unsafe { uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ButtonControlTypeId.0)) }.map_err(|e| e.to_string())?;
            if let Ok(btn) = unsafe { el.FindFirst(TreeScope_Descendants, &bcond) } {
                if let Ok(inv) = unsafe { btn.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) } {
                    return Ok(unsafe { inv.Invoke() }.is_ok());
                }
            }
            Ok(false)
        })
}
