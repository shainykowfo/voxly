//! Буфер обмена: вставка с возвратом прежнего содержимого, выделенный текст.
use crate::winutil::{clipboard_seq, has_paste_target, send_ctrl};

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
    let seq0 = clipboard_seq();
    send_ctrl(b'C');
    let t0 = std::time::Instant::now();
    let mut changed = false;
    while t0.elapsed().as_millis() < 450 {
        std::thread::sleep(std::time::Duration::from_millis(15));
        if clipboard_seq() != seq0 {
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
