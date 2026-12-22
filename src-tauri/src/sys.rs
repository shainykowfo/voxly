//! Система: окна (список, фокус, свернуть/развернуть/закрыть), процессы, keep awake, блокировка.
use serde::Serialize;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Serialize)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub exe: String,
    pub minimized: bool,
}

pub fn exe_of(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(h);
        if !ok {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize]).rsplit('\\').next().unwrap_or("").to_string()
    }
}

fn title_of(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
    let v = &mut *(lp as *mut Vec<Win>);
    if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
        return 1;
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TOOLWINDOW != 0 {
        return 1;
    }
    let mut cloaked: u32 = 0;
    DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 {
        return 1;
    }
    let title = title_of(hwnd);
    if title.is_empty() || title == "Program Manager" {
        return 1;
    }
    let exe = exe_of(hwnd);
    if exe.eq_ignore_ascii_case("voxly.exe") {
        return 1;
    }
    v.push(Win { hwnd: hwnd as isize, title, exe, minimized: IsIconic(hwnd) != 0 });
    1
}

/// Окна верхнего уровня в порядке Z (сверху — активное).
pub fn windows() -> Vec<Win> {
    let mut v: Vec<Win> = vec![];
    unsafe { EnumWindows(Some(enum_cb), &mut v as *mut _ as LPARAM) };
    v
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace(".exe", "")
}

/// Найти окно по части заголовка или имени программы.
pub fn find_window(q: &str) -> Option<Win> {
    let q = norm(q.trim());
    if q.is_empty() {
        return None;
    }
    let all = windows();
    all.iter()
        .find(|w| norm(&w.exe) == q)
        .or_else(|| all.iter().find(|w| norm(&w.exe).contains(&q) || q.contains(&norm(&w.exe)) && !w.exe.is_empty()))
        .or_else(|| all.iter().find(|w| w.title.to_lowercase().contains(&q)))
        .or_else(|| {
            // по словам: «окно телеграма» → telegram
            let words: Vec<&str> = q.split_whitespace().filter(|w| w.len() >= 3).collect();
            all.iter().find(|w| {
                let hay = format!("{} {}", w.title.to_lowercase(), norm(&w.exe));
                words.iter().any(|x| hay.contains(&x.chars().take(5).collect::<String>()))
            })
        })
        .cloned()
}

pub fn foreground_hwnd() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// Надёжно вывести окно на передний план (обход ограничения SetForegroundWindow).
pub fn focus(hwnd: isize) -> bool {
    unsafe {
        let h = hwnd as HWND;
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let cur = GetCurrentThreadId();
        let fg_tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
        let attached = fg_tid != 0 && fg_tid != cur && AttachThreadInput(cur, fg_tid, 1) != 0;
        // «пустое» нажатие Alt снимает блокировку смены фокуса
        let mut i: [INPUT; 2] = std::mem::zeroed();
        for (k, f) in [0u32, KEYEVENTF_KEYUP].iter().enumerate() {
            i[k].r#type = INPUT_KEYBOARD;
            i[k].Anonymous.ki = KEYBDINPUT { wVk: 0xE8, wScan: 0, dwFlags: *f, time: 0, dwExtraInfo: 0 };
        }
        SendInput(2, i.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        BringWindowToTop(h);
        let ok = SetForegroundWindow(h) != 0;
        if attached {
            AttachThreadInput(cur, fg_tid, 0);
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
        ok || GetForegroundWindow() == h
    }
}

pub fn window_action(hwnd: isize, action: &str) -> Result<(), String> {
    let h = hwnd as HWND;
    unsafe {
        match action {
            "focus" | "activate" | "switch" => {
                focus(hwnd);
            }
            "minimize" => {
                ShowWindow(h, SW_MINIMIZE);
            }
            "maximize" => {
                ShowWindow(h, SW_MAXIMIZE);
                focus(hwnd);
            }
            "restore" => {
                ShowWindow(h, SW_RESTORE);
                focus(hwnd);
            }
            "close" => {
                PostMessageW(h, WM_CLOSE, 0, 0);
            }
            "snap_left" | "snap_right" => {
                focus(hwnd);
                crate::input::press(if action == "snap_left" { "win+left" } else { "win+right" })?;
            }
            _ => return Err(format!("Неизвестное действие с окном: {action}")),
        }
    }
    Ok(())
}

// ---------------- процессы ----------------

#[derive(Debug, Clone, Serialize)]
pub struct Proc {
    pub name: String,
    pub count: usize,
    pub cpu: f32,
    pub mem_mb: u64,
}

pub fn processes(sort_cpu: bool, top: usize) -> Vec<Proc> {
    use sysinfo::{ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::All, true);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(std::time::Duration::from_millis(250)));
    s.refresh_processes(ProcessesToUpdate::All, true);
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    let mut map: std::collections::HashMap<String, Proc> = std::collections::HashMap::new();
    for p in s.processes().values() {
        let name = p.name().to_string_lossy().to_string();
        if name.is_empty() || name == "System Idle Process" {
            continue;
        }
        let e = map.entry(name.to_lowercase()).or_insert(Proc { name: name.clone(), count: 0, cpu: 0.0, mem_mb: 0 });
        e.count += 1;
        e.cpu += p.cpu_usage() / cpus;
        e.mem_mb += p.memory() / 1_048_576;
    }
    let mut v: Vec<Proc> = map.into_values().collect();
    if sort_cpu {
        v.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
    } else {
        v.sort_by(|a, b| b.mem_mb.cmp(&a.mem_mb));
    }
    v.truncate(top);
    v
}

/// Завершить все процессы с этим именем; restart — запустить заново.
pub fn end_process(name: &str, restart: bool) -> Result<String, String> {
    use sysinfo::{ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::All, true);
    let n = name.trim().to_lowercase();
    let n = n.trim_end_matches(".exe");
    let mut exe = None;
    let mut killed = 0;
    for p in s.processes().values() {
        let pn = p.name().to_string_lossy().to_lowercase();
        if pn.trim_end_matches(".exe") == n {
            if exe.is_none() {
                exe = p.exe().map(|x| x.to_path_buf());
            }
            if p.kill() {
                killed += 1;
            }
        }
    }
    if killed == 0 {
        return Err(format!("Процесс «{name}» не найден"));
    }
    if restart {
        if let Some(e) = exe {
            std::thread::sleep(std::time::Duration::from_millis(800));
            std::process::Command::new(e).spawn().map_err(|e| e.to_string())?;
            return Ok(format!("Перезапустил {name}"));
        }
    }
    Ok(format!("Завершил {name} ({killed})"))
}

// ---------------- keep awake ----------------

#[derive(Debug, Clone, Serialize, Default)]
pub struct Awake {
    pub mode: String,  // off | hour | until18 | workdays | forever
    pub until: i64,    // ms, 0 = без срока
}

pub static AWAKE: Mutex<Awake> = Mutex::new(Awake { mode: String::new(), until: 0 });

fn awake_active(a: &Awake) -> bool {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now();
    match a.mode.as_str() {
        "hour" | "until18" => now.timestamp_millis() < a.until,
        "forever" => true,
        "workdays" => now.weekday().num_days_from_monday() < 5 && (9..18).contains(&now.hour()),
        _ => false,
    }
}

pub fn set_awake(mode: &str) -> Awake {
    use chrono::Timelike;
    let now = chrono::Local::now();
    let until = match mode {
        "hour" => now.timestamp_millis() + 3_600_000,
        "until18" => {
            let t = now.with_hour(18).and_then(|t| t.with_minute(0)).unwrap_or(now);
            if t > now { t.timestamp_millis() } else { (t + chrono::Duration::days(1)).timestamp_millis() }
        }
        _ => 0,
    };
    let a = Awake { mode: if mode == "off" { String::new() } else { mode.into() }, until };
    *AWAKE.lock().unwrap() = a.clone();
    a
}

/// Поток, который держит систему бодрой, пока режим активен (состояние привязано к потоку).
pub fn start_awake_thread() {
    use windows_sys::Win32::System::Power::*;
    std::thread::spawn(|| {
        let mut on = false;
        loop {
            let want = awake_active(&AWAKE.lock().unwrap());
            if want != on {
                unsafe {
                    SetThreadExecutionState(if want { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS });
                }
                on = want;
            }
            let expired = {
                let a = AWAKE.lock().unwrap();
                matches!(a.mode.as_str(), "hour" | "until18") && chrono::Local::now().timestamp_millis() >= a.until
            };
            if expired {
                set_awake("off");
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

pub fn lock_screen() {
    unsafe {
        windows_sys::Win32::System::Shutdown::LockWorkStation();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn list() {
        let w = super::windows();
        assert!(!w.is_empty());
        let p = super::processes(false, 5);
        assert_eq!(p.len(), 5);
        println!("{w:?}\n{p:?}");
    }
}

#[cfg(test)]
mod ext_tests {
    use super::*;
    #[test]
    fn awake_modes() {
        let now = chrono::Local::now().timestamp_millis();
        let a = set_awake("hour");
        assert!(a.until - now >= 3_590_000 && a.until - now <= 3_610_000);
        assert!(awake_active(&a));
        let a = set_awake("until18");
        assert!(a.until > now && a.until - now <= 86_400_000);
        let a = set_awake("off");
        assert!(a.mode.is_empty() && !awake_active(&a));
    }
    #[test]
    fn process_list() {
        let p = processes(true, 20);
        assert!(!p.is_empty());
        assert!(p.iter().any(|x| x.mem_mb > 0));
    }
}
