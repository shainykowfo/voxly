//! Экран в Windows: GDI и DWM.
use super::Frame;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn window_rect(hwnd: isize) -> Option<Frame> {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        let ok = DwmGetWindowAttribute(hwnd as HWND, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32) == 0
            || GetWindowRect(hwnd as HWND, &mut r) != 0;
        if !ok || r.right - r.left < 10 {
            return None;
        }
        Some(Frame { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
    }
}

/// Монитор, на котором окно (или основной).
pub fn monitor_rect(hwnd: isize) -> Frame {
    unsafe {
        let m = MonitorFromWindow(hwnd as HWND, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut mi) != 0 {
            let r = mi.rcMonitor;
            return Frame { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };
        }
        Frame { left: 0, top: 0, width: GetSystemMetrics(SM_CXSCREEN), height: GetSystemMetrics(SM_CYSCREEN) }
    }
}

/// BGRA-пиксели прямоугольника экрана.
pub fn grab(f: Frame) -> Result<Vec<u8>, String> {
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("GetDC".into());
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, f.width, f.height);
        let old = SelectObject(mem, bmp as HGDIOBJ);
        let ok = BitBlt(mem, 0, 0, f.width, f.height, screen, f.left, f.top, SRCCOPY | CAPTUREBLT) != 0;
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = f.width;
        bi.bmiHeader.biHeight = -f.height; // сверху вниз
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut buf = vec![0u8; (f.width * f.height * 4) as usize];
        let lines = GetDIBits(mem, bmp, 0, f.height as u32, buf.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
        SelectObject(mem, old);
        DeleteObject(bmp as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if !ok || lines == 0 {
            return Err("Не удалось снять экран".into());
        }
        Ok(buf)
    }
}

pub fn pixel(x: i32, y: i32) -> (u8, u8, u8) {
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let c = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        ((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    }
}
