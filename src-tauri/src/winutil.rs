//! Win32: активное окно, вставка через буфер (с восстановлением), выделенный текст, иконки приложений, окна без фокуса, автозапуск.
use windows_sys::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Default)]
pub struct Foreground {
    pub hwnd: isize,
    pub exe: String,
    pub path: String,
    pub title: String,
}

pub fn exe_path_of(hwnd: HWND) -> String {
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
        Foreground { hwnd: hwnd as isize, exe, path, title }
    }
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

pub fn send_ctrl(letter: u8) {
    let inputs = [key(VK_CONTROL, false), key(letter as u16, false), key(letter as u16, true), key(VK_CONTROL, true)];
    unsafe {
        SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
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

/// Что было в буфере до нас (текст или картинка) — чтобы вернуть после вставки.
pub enum Saved {
    Text(String),
    Image(arboard::ImageData<'static>),
    Nothing,
}

pub fn save_clipboard() -> Saved {
    let Ok(mut cb) = arboard::Clipboard::new() else { return Saved::Nothing };
    if let Ok(t) = cb.get_text() {
        return Saved::Text(t);
    }
    if let Ok(img) = cb.get_image() {
        return Saved::Image(img.to_owned_img());
    }
    Saved::Nothing
}

pub fn restore_clipboard(s: Saved) {
    crate::ext::ignore_clipboard(600);
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = match s {
            Saved::Text(t) => cb.set_text(t),
            Saved::Image(i) => cb.set_image(i),
            Saved::Nothing => cb.clear(),
        };
    }
}

/// Вставить текст в активное поле. keep=true — текст остаётся в буфере; false — прежний буфер возвращается.
/// Возвращает true, если Ctrl+V нажат (было куда вставлять).
pub fn paste(text: &str, keep: bool) -> Result<bool, String> {
    let saved = if keep { None } else { Some(save_clipboard()) };
    crate::ext::ignore_clipboard(if keep { 0 } else { 900 });
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_text(text.to_string()).map_err(|e| e.to_string())?;
    if !has_paste_target() {
        return Ok(false); // текст остаётся в буфере в любом случае — вставить руками
    }
    std::thread::sleep(std::time::Duration::from_millis(25));
    send_ctrl(b'V');
    if let Some(s) = saved {
        // приложение читает буфер асинхронно — даём ему время
        std::thread::sleep(std::time::Duration::from_millis(220));
        restore_clipboard(s);
    }
    Ok(true)
}

/// Совместимость (тесты input.rs): вставить и оставить в буфере.
pub fn paste_text(text: &str) -> Result<bool, String> {
    paste(text, true)
}

pub fn copy_text(text: &str) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string())).map_err(|e| e.to_string())
}

/// Выделенный текст активного окна через Ctrl+C; буфер обмена возвращается как был. None — ничего не выделено.
pub fn capture_selection() -> Option<String> {
    crate::hook::wait_modifiers_released(700);
    let saved = save_clipboard();
    crate::ext::ignore_clipboard(1200);
    let seq0 = unsafe { GetClipboardSequenceNumber() };
    send_ctrl(b'C');
    let t0 = std::time::Instant::now();
    let mut changed = false;
    while t0.elapsed().as_millis() < 450 {
        std::thread::sleep(std::time::Duration::from_millis(15));
        if unsafe { GetClipboardSequenceNumber() } != seq0 {
            changed = true;
            std::thread::sleep(std::time::Duration::from_millis(30));
            break;
        }
    }
    let text = if changed { arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok() } else { None };
    if changed {
        restore_clipboard(saved);
    }
    text.filter(|t| !t.trim().is_empty())
}

/// Окно никогда не забирает фокус и не мелькает в Alt+Tab.
pub fn make_noactivate(hwnd: isize) {
    unsafe {
        let h = hwnd as HWND;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST) as isize);
    }
}

/// Окно не попадает в скриншоты (агент не видит свои же плашки). Windows 10 2004+.
pub fn exclude_from_capture(hwnd: isize) {
    unsafe {
        SetWindowDisplayAffinity(hwnd as HWND, WDA_EXCLUDEFROMCAPTURE);
    }
}

pub fn show_noactivate(hwnd: isize) {
    unsafe {
        let h = hwnd as HWND;
        ShowWindow(h, SW_SHOWNOACTIVATE);
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Плашки Voxly (островок агента), которые не должны ловить клики агента по координатам.
pub static AGENT_OVERLAYS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

/// Если точка (x, y) попадает в видимую плашку Voxly — спрятать её на время действия и вернуть после.
pub fn with_point_clear<T>(points: &[(i32, i32)], f: impl FnOnce() -> T) -> T {
    let hidden: Vec<isize> = AGENT_OVERLAYS
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|&h| unsafe {
            let mut r: RECT = std::mem::zeroed();
            IsWindowVisible(h as HWND) != 0 && GetWindowRect(h as HWND, &mut r) != 0 && points.iter().any(|&(x, y)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        })
        .collect();
    for &h in &hidden {
        hide(h);
    }
    if !hidden.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    let out = f();
    for &h in &hidden {
        show_noactivate(h);
    }
    out
}

pub fn hide(hwnd: isize) {
    unsafe {
        ShowWindow(hwnd as HWND, SW_HIDE);
    }
}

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

/// RGBA → PNG.
pub fn rgba_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![];
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().ok()?;
        wr.write_image_data(rgba).ok()?;
    }
    Some(out)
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

/// Браузер по умолчанию (для подсказки агенту): Brave | Chrome | Edge | Firefox | Opera | "".
pub fn default_browser() -> String {
    let key = wide("Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\https\\UserChoice");
    let name = wide("ProgId");
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as _, &mut len) };
    if r != 0 {
        return String::new();
    }
    let prog = String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]).to_lowercase();
    for (k, v) in [("brave", "Brave"), ("chrome", "Chrome"), ("msedge", "Edge"), ("firefox", "Firefox"), ("opera", "Opera"), ("vivaldi", "Vivaldi")] {
        if prog.starts_with(k) {
            return v.into();
        }
    }
    String::new()
}

pub fn autostart_enabled() -> bool {
    let (key, name) = (wide(RUN_KEY), wide(RUN_NAME));
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) == 0 }
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_of_explorer() {
        let png = super::exe_icon_png(r"C:\Windows\explorer.exe", 48).expect("icon");
        assert_eq!(&png[1..4], b"PNG");
    }
}
