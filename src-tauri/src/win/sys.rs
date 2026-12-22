//! Окна и питание в Windows.
use super::Win;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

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

/// Не давать системе уснуть. Состояние привязано к потоку, поэтому вызывать из одного и того же.
pub fn keep_awake(on: bool) {
    use windows_sys::Win32::System::Power::*;
    unsafe {
        SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS });
    }
}
