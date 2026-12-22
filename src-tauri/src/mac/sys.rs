//! Окна и питание в macOS.
use super::Win;
use crate::mac::*;
use std::process::{Child, Command};
use std::sync::Mutex;

/// Обычные окна всех программ; номер окна — CGWindowID.
pub fn windows() -> Vec<Win> {
    let mut order: Vec<i32> = vec![];
    let screen = on_screen();
    for w in screen.iter().filter(|w| w.layer == 0) {
        if !order.contains(&w.pid) {
            order.push(w.pid);
        }
    }
    let mut out = vec![];
    for (pid, exe) in crate::winutil::apps(&order) {
        if pid == std::process::id() as i32 {
            continue;
        }
        for w in El::app(pid).list("AXWindows") {
            let title = w.str("AXTitle");
            let id = w.window_id().or_else(|| screen.iter().find(|s| s.pid == pid && s.layer == 0).map(|s| s.id));
            if let (Some(id), false) = (id, title.is_empty()) {
                out.push(Win { hwnd: id as isize, title, exe: exe.clone(), minimized: w.flag("AXMinimized") });
            }
        }
    }
    out
}

/// Вывести окно на передний план вместе с программой.
pub fn focus(id: isize) -> bool {
    let Some(info) = window_info(id) else { return false };
    if let Some(w) = ax_window(id) {
        if w.flag("AXMinimized") {
            w.set_flag("AXMinimized", false);
        }
        w.set_flag("AXMain", true);
        w.act("AXRaise");
    }
    El::app(info.pid).set_flag("AXFrontmost", true);
    std::thread::sleep(std::time::Duration::from_millis(120));
    crate::winutil::front_pid() == Some(info.pid)
}

pub fn window_action(id: isize, action: &str) -> Result<(), String> {
    if matches!(action, "focus" | "activate" | "switch") {
        focus(id);
        return Ok(());
    }
    let w = ax_window(id).ok_or("Window not found")?;
    let m = crate::screen::monitor_rect(id);
    let place = |left: i32, width: i32| {
        focus(id);
        // верх займёт строка меню: система сама сдвинет окно под неё
        w.set_rect(Rect { at: Point { x: left as f64, y: m.top as f64 }, size: Size { w: width as f64, h: m.height as f64 } });
    };
    match action {
        "minimize" => {
            w.set_flag("AXMinimized", true);
        }
        "restore" => {
            focus(id);
        }
        "maximize" => place(m.left, m.width),
        "snap_left" => place(m.left, m.width / 2),
        "snap_right" => place(m.left + m.width / 2, m.width / 2),
        "close" => {
            if !w.child("AXCloseButton").map(|b| b.act("AXPress")).unwrap_or(false) {
                return Err("This window has no close button".into());
            }
        }
        _ => return Err(format!("Unknown window action: {action}")),
    }
    Ok(())
}

/// Не давать системе уснуть: caffeinate живёт, пока жив Voxly (-w).
pub fn keep_awake(on: bool) {
    static P: Mutex<Option<Child>> = Mutex::new(None);
    let mut p = P.lock().unwrap();
    if let Some(mut c) = p.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if on {
        *p = Command::new("/usr/bin/caffeinate").args(["-di", "-w", &std::process::id().to_string()]).spawn().ok();
    }
}
