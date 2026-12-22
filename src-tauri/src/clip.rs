//! Буфер обмена: вставка с возвратом прежнего содержимого.
use crate::winutil::{clipboard_seq, has_paste_target, send_ctrl};
use std::time::Duration;

/// Что было в буфере до нас (текст или картинка) — чтобы вернуть после вставки.
enum Saved {
    Text(String),
    Image(arboard::ImageData<'static>),
    Nothing,
}

/// Буфер может быть на миг занят другой программой — пробуем несколько раз.
fn open() -> Result<arboard::Clipboard, String> {
    let mut last = String::new();
    for _ in 0..5 {
        match arboard::Clipboard::new() {
            Ok(c) => return Ok(c),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(last)
}

fn save() -> Saved {
    let Ok(mut cb) = open() else { return Saved::Nothing };
    if let Ok(t) = cb.get_text() {
        return Saved::Text(t);
    }
    cb.get_image().map(|i| Saved::Image(i.to_owned_img())).unwrap_or(Saved::Nothing)
}

pub fn text() -> String {
    open().ok().and_then(|mut c| c.get_text().ok()).unwrap_or_default()
}

pub fn copy_text(text: &str) -> Result<(), String> {
    let mut last = String::new();
    for _ in 0..5 {
        match open()?.set_text(text.to_string()) {
            Ok(()) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(last)
}

/// Вставить текст в активное поле. keep — текст остаётся в буфере; иначе прежний буфер возвращается.
/// Возвращает true, если Ctrl+V нажат (было куда вставлять).
pub fn paste(text: &str, keep: bool) -> Result<bool, String> {
    let saved = if keep { None } else { Some(save()) };
    copy_text(text)?;
    if !has_paste_target() {
        return Ok(false); // текст остаётся в буфере в любом случае — вставить руками
    }
    let ours = clipboard_seq();
    std::thread::sleep(Duration::from_millis(20));
    send_ctrl(b'V');
    if let Some(s) = saved {
        // приложение читает буфер не сразу: возвращаем прежнее позже и только если его никто не сменил
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            if clipboard_seq() != ours {
                return;
            }
            if let Ok(mut cb) = open() {
                let _ = match s {
                    Saved::Text(t) => cb.set_text(t),
                    Saved::Image(i) => cb.set_image(i),
                    Saved::Nothing => cb.clear(),
                };
            }
        });
    }
    Ok(true)
}
