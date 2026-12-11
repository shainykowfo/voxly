//! Win32: активное окно, вставка через буфер обмена, плашка без фокуса.
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Default)]
pub struct Foreground {
    pub hwnd: isize,
    pub exe: String,
    pub title: String,
    /// Процесс окна не открывается для чтения — обычно это окно с правами администратора.
    pub elevated: bool,
}

/// Имя exe окна. Второе значение — процесс защищён (вероятно, запущен от администратора).
fn window_exe(hwnd: HWND) -> (String, bool) {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return (String::new(), false);
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return (String::new(), true);
        }
        let mut pbuf = [0u16; 1024];
        let mut size = pbuf.len() as u32;
        let mut exe = String::new();
        if QueryFullProcessImageNameW(h, 0, pbuf.as_mut_ptr(), &mut size) != 0 {
            let full = String::from_utf16_lossy(&pbuf[..size as usize]);
            exe = full.rsplit('\\').next().unwrap_or("").to_string();
        }
        CloseHandle(h);
        (exe, false)
    }
}

pub fn foreground() -> Foreground {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return Foreground::default();
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let (exe, elevated) = window_exe(hwnd);
        Foreground { hwnd: hwnd as isize, exe, title, elevated }
    }
}

fn key(vk: u16, up: bool) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: crate::hook::OWN_INPUT };
    i
}

/// true — Windows приняла все нажатия. Ноль — ввод заблокирован (UIPI).
pub fn send_ctrl_v() -> bool {
    let inputs = [key(VK_CONTROL, false), key(b'V' as u16, false), key(b'V' as u16, true), key(VK_CONTROL, true)];
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) == inputs.len() as u32 }
}

/// Некуда вставлять: нет окна, рабочий стол или панель задач.
fn is_desktop(hwnd: HWND) -> bool {
    unsafe {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paste {
    Done,
    NoTarget,
    /// Фокус ушёл в другое приложение — не вставляем, текст остаётся в буфере.
    WindowChanged,
    /// Окно с правами администратора: SendInput туда не проходит.
    Elevated,
    /// Windows отклонила нажатия: текст остался в буфере.
    Blocked,
}

/// Текст всегда остаётся в буфере обмена (можно вставить ещё раз вручную).
/// Ctrl+V жмём, только если фокус там же, где начиналась диктовка.
pub fn paste_text(text: &str, expected: isize, expected_exe: &str, elevated: bool) -> Result<Paste, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_text(text.to_string()).map_err(|e| e.to_string())?;
    if elevated {
        return Ok(Paste::Elevated);
    }
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() || is_desktop(hwnd) {
        return Ok(Paste::NoTarget);
    }
    if expected != 0 && hwnd as isize != expected {
        let (exe, protected) = window_exe(hwnd);
        if protected {
            return Ok(Paste::Elevated);
        }
        if !exe.is_empty() && !expected_exe.is_empty() && !exe.eq_ignore_ascii_case(expected_exe) {
            return Ok(Paste::WindowChanged);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(25));
    if !send_ctrl_v() {
        return Ok(Paste::Blocked);
    }
    Ok(Paste::Done)
}

pub fn copy_text(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text.to_string()))
        .map_err(|e| e.to_string())
}

/// Окно никогда не забирает фокус и не мелькает в Alt+Tab.
pub fn make_noactivate(hwnd: isize) {
    unsafe {
        let h = hwnd as HWND;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST) as isize);
    }
}

pub fn show_noactivate(hwnd: isize) {
    unsafe {
        let h = hwnd as HWND;
        ShowWindow(h, SW_SHOWNOACTIVATE);
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

pub fn hide(hwnd: isize) {
    unsafe {
        ShowWindow(hwnd as HWND, SW_HIDE);
    }
}


// ---------- автозапуск при входе (HKCU\…\Run) ----------
use windows_sys::Win32::System::Registry::*;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Voxly";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let (key, name) = (wide(RUN_KEY), wide(RUN_NAME));
    unsafe {
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let val = wide(&format!("\"{}\" --autostart", exe.display()));
            let r = RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, val.as_ptr() as _, (val.len() * 2) as u32);
            if r != 0 {
                return Err(format!("registry: code {r}"));
            }
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
    Ok(())
}

pub fn autostart_enabled() -> bool {
    let (key, name) = (wide(RUN_KEY), wide(RUN_NAME));
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) == 0 }
}
