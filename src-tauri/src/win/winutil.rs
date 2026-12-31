//! Windows: активное окно, клавиши вставки, плашка без фокуса, иконки приложений, автозапуск.
pub use crate::clip::*;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Default)]
pub struct Foreground {
    pub hwnd: isize,
    pub exe: String,
    pub path: String,
    pub title: String,
    /// Класс окна (mintty, PuTTY, CASCADIA_HOSTING_WINDOW_CLASS…) — по нему выбираем способ вставки.
    pub class: String,
}

fn exe_path_of(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut pbuf = [0u16; 1024];
        let mut size = pbuf.len() as u32;
        let mut out = String::new();
        if QueryFullProcessImageNameW(h, 0, pbuf.as_mut_ptr(), &mut size) != 0 {
            out = String::from_utf16_lossy(&pbuf[..size as usize]);
        }
        CloseHandle(h);
        out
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
        let path = exe_path_of(hwnd);
        let exe = path.rsplit('\\').next().unwrap_or("").to_string();
        let mut cbuf = [0u16; 128];
        let cn = GetClassNameW(hwnd, cbuf.as_mut_ptr(), cbuf.len() as i32);
        let class = String::from_utf16_lossy(&cbuf[..cn.max(0) as usize]);
        Foreground { hwnd: hwnd as isize, exe, path, title, class }
    }
}

/// Нажать клавиши вставки выбранным способом.
pub fn send_paste(method: crate::clip::PasteMethod) {
    use crate::clip::PasteMethod::*;
    let v = b'V' as u16;
    let inputs: Vec<INPUT> = match method {
        CtrlV | CmdV => vec![key(VK_CONTROL, false), key(v, false), key(v, true), key(VK_CONTROL, true)],
        CtrlShiftV => vec![key(VK_CONTROL, false), key(VK_SHIFT, false), key(v, false), key(v, true), key(VK_SHIFT, true), key(VK_CONTROL, true)],
        ShiftInsert => vec![key(VK_SHIFT, false), key(VK_INSERT, false), key(VK_INSERT, true), key(VK_SHIFT, true)],
    };
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

/// Активное окно запущено от администратора, а Voxly — нет.
pub fn target_is_higher() -> bool {
    crate::clip::sys::target_is_higher()
}

pub fn window_alive(hwnd: isize) -> bool {
    unsafe { hwnd != 0 && IsWindow(hwnd as HWND) != 0 }
}

/// Активное окно на весь монитор (игра, видео, презентация) — idle-плашку прячем.
pub fn foreground_fullscreen() -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, cls.as_mut_ptr(), cls.len() as i32);
        let class = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return false;
        }
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

fn key(vk: u16, up: bool) -> INPUT {
    let mut i: INPUT = unsafe { std::mem::zeroed() };
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: crate::hook::OWN_INPUT };
    i
}

/// Нажать клавишу несколько раз (стереть набранный триггер сниппета).
pub fn tap(vk: u16, times: usize) {
    for _ in 0..times {
        unsafe { SendInput(2, [key(vk, false), key(vk, true)].as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}

/// Вывести окно на передний план.
pub fn focus(hwnd: isize) -> bool {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    unsafe {
        let h = hwnd as HWND;
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        let cur = GetCurrentThreadId();
        let other = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        let attached = other != 0 && other != cur && AttachThreadInput(cur, other, 1) != 0;
        // нажатие несуществующей клавиши снимает запрет Windows на смену активного окна
        SendInput(2, [key(0xE8, false), key(0xE8, true)].as_ptr(), std::mem::size_of::<INPUT>() as i32);
        BringWindowToTop(h);
        let ok = SetForegroundWindow(h) != 0;
        if attached {
            AttachThreadInput(cur, other, 0);
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
        ok || GetForegroundWindow() == h
    }
}

/// Открыть ссылку в браузере по умолчанию.
pub fn open_url(url: &str) -> Result<(), String> {
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Есть ли куда вставлять: нет окна, рабочий стол или панель задач — некуда.
pub fn has_paste_target() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        !matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

/// Сколько секунд пользователь ничего не нажимает.
pub fn idle_secs() -> u64 {
    unsafe {
        let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if GetLastInputInfo(&mut i) == 0 {
            return 0;
        }
        (windows_sys::Win32::System::SystemInformation::GetTickCount().wrapping_sub(i.dwTime) / 1000) as u64
    }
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

/// Разрешения есть только в macOS.
pub fn permissions() -> serde_json::Value {
    serde_json::Value::Null
}

pub fn ask_permission() {}

// ---------- иконки приложений (для ленты и истории) ----------

/// PNG-иконка exe (48 px) или None.
pub fn exe_icon_png(path: &str, size: u32) -> Option<Vec<u8>> {
    use windows_sys::Win32::UI::Shell::SHDefExtractIconW;
    let wpath: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut large: HICON = std::ptr::null_mut();
        if SHDefExtractIconW(wpath.as_ptr(), 0, 0, &mut large, std::ptr::null_mut(), size) != 0 || large.is_null() {
            return None;
        }
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(large, &mut info) == 0 {
            DestroyIcon(large);
            return None;
        }
        let mut bm: BITMAP = std::mem::zeroed();
        GetObjectW(info.hbmColor as _, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _);
        let (w, h) = (bm.bmWidth.max(1), bm.bmHeight.max(1));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(std::ptr::null_mut());
        let ok = GetDIBits(dc, info.hbmColor, 0, h as u32, buf.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS) != 0;
        ReleaseDC(std::ptr::null_mut(), dc);
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor as _);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask as _);
        }
        DestroyIcon(large);
        if !ok {
            return None;
        }
        let no_alpha = buf.chunks(4).all(|p| p[3] == 0);
        for p in buf.chunks_mut(4) {
            p.swap(0, 2); // BGRA → RGBA
            if no_alpha {
                p[3] = 255;
            }
        }
        let mut out = vec![];
        {
            let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().ok()?;
            wr.write_image_data(&buf).ok()?;
        }
        Some(out)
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

/// На занятом компьютере распознавание не должно стоять в общей очереди: в покое Voxly процессор не занимает,
/// а работает доли секунды. Экономный режим Windows для программ без окна тоже отключаем.
pub fn stay_quick() {
    use windows_sys::Win32::System::Threading::*;
    let calm = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: 0 };
    unsafe {
        let me = GetCurrentProcess();
        let a = SetPriorityClass(me, ABOVE_NORMAL_PRIORITY_CLASS);
        let b = SetProcessInformation(me, ProcessPowerThrottling, (&raw const calm).cast(), std::mem::size_of_val(&calm) as u32);
        if a == 0 || b == 0 {
            crate::log::log(&format!("priority: {a} {b}"));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_of_explorer() {
        let png = super::exe_icon_png(r"C:\Windows\explorer.exe", 48).expect("icon");
        assert_eq!(&png[1..4], b"PNG");
    }
}
