//! Скриншоты (GDI) для «зрения» агента, цвет пикселя, геометрия окон и мониторов.
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, Default)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// Кадр последнего скриншота: координаты 0–1000 от модели переводятся в пиксели экрана.
pub static LAST: Mutex<Option<Frame>> = Mutex::new(None);
/// Размер последнего скриншота в пикселях картинки (для image_x/image_y от модели).
pub static LAST_IMG: Mutex<Option<(u32, u32)>> = Mutex::new(None);

/// Пиксель последнего скриншота → пиксель экрана.
pub fn image_to_screen(ix: f64, iy: f64) -> Option<(i32, i32)> {
    let f = (*LAST.lock().unwrap())?;
    let (w, h) = (*LAST_IMG.lock().unwrap())?;
    let x = f.left + (ix.clamp(0.0, w as f64) * f.width as f64 / w.max(1) as f64).round() as i32;
    let y = f.top + (iy.clamp(0.0, h as f64) * f.height as f64 / h.max(1) as f64).round() as i32;
    Some((x, y))
}

pub struct Shot {
    pub jpeg: Vec<u8>,
    pub frame: Frame,
    pub w: u32,
    pub h: u32,
}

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

/// Снимок с уменьшением до max_w по ширине → JPEG (RGB).
pub fn capture(f: Frame, max_w: u32) -> Result<Shot, String> {
    let bgra = grab(f)?;
    let (sw, sh) = (f.width as u32, f.height as u32);
    let scale = if sw > max_w { max_w as f32 / sw as f32 } else { 1.0 };
    let (w, h) = (((sw as f32 * scale).round() as u32).max(1), ((sh as f32 * scale).round() as u32).max(1));
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    // усреднение по блоку (box filter) — текст остаётся читаемым
    for y in 0..h {
        let y0 = (y as f32 / scale) as u32;
        let y1 = (((y + 1) as f32 / scale) as u32).clamp(y0 + 1, sh);
        for x in 0..w {
            let x0 = (x as f32 / scale) as u32;
            let x1 = (((x + 1) as f32 / scale) as u32).clamp(x0 + 1, sw);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for yy in y0..y1.min(sh) {
                let row = (yy * sw) as usize;
                for xx in x0..x1.min(sw) {
                    let p = (row + xx as usize) * 4;
                    b += bgra[p] as u32;
                    g += bgra[p + 1] as u32;
                    r += bgra[p + 2] as u32;
                    n += 1;
                }
            }
            let o = ((y * w + x) * 3) as usize;
            let n = n.max(1);
            rgb[o] = (r / n) as u8;
            rgb[o + 1] = (g / n) as u8;
            rgb[o + 2] = (b / n) as u8;
        }
    }
    let mut jpeg = vec![];
    let enc = jpeg_encoder::Encoder::new(&mut jpeg, 80);
    enc.encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| e.to_string())?;
    *LAST.lock().unwrap() = Some(f);
    *LAST_IMG.lock().unwrap() = Some((w, h));
    Ok(Shot { jpeg, frame: f, w, h })
}

/// Координаты 0–1000 последнего снимка → пиксели экрана.
pub fn to_screen(nx: f64, ny: f64) -> Option<(i32, i32)> {
    let f = (*LAST.lock().unwrap())?;
    let x = f.left + (nx.clamp(0.0, 1000.0) / 1000.0 * f.width as f64).round() as i32;
    let y = f.top + (ny.clamp(0.0, 1000.0) / 1000.0 * f.height as f64).round() as i32;
    Some((x, y))
}

pub fn pixel(x: i32, y: i32) -> (u8, u8, u8) {
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        let c = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        ((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

#[cfg(test)]
mod tests {
    #[test]
    fn scale_coords() {
        *super::LAST.lock().unwrap() = Some(super::Frame { left: 100, top: 50, width: 2000, height: 1000 });
        assert_eq!(super::to_screen(500.0, 500.0), Some((1100, 550)));
        assert_eq!(super::to_screen(0.0, 1000.0), Some((100, 1050)));
    }
}
