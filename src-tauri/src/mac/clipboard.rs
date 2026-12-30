//! macOS: буфер обмена целиком (все элементы и все их типы) и вставка через Cmd+V.
//! Простая честная версия: прежний буфер возвращается по часам, как раньше (500 мс),
//! если за это время никто не скопировал что-то новое.
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSData, NSString};
use std::time::Duration;

/// Сколько ждём, пока программа прочитает буфер, прежде чем вернуть прежнее.
const RESTORE_DELAY: Duration = Duration::from_millis(500);

/// Больше 50 МБ не копируем: такой формат пропускаем, буфер от этого не ломается.
const MAX_SAVE: usize = 50 * 1024 * 1024;

/// Прежний буфер: элементы, в каждом — пары «тип → байты».
type Saved = Vec<Vec<(String, Vec<u8>)>>;

/// Запомнить буфер целиком. Слишком большие форматы пропускаем.
fn save() -> Saved {
    autoreleasepool(|_| {
        let pb = NSPasteboard::generalPasteboard();
        let mut out: Saved = Vec::new();
        let mut total = 0usize;
        let Some(items) = pb.pasteboardItems() else { return out };
        for item in items.iter() {
            let mut saved: Vec<(String, Vec<u8>)> = Vec::new();
            for ty in item.types().iter() {
                let Some(data) = item.dataForType(&ty) else { continue };
                let bytes = data.to_vec();
                if total.saturating_add(bytes.len()) > MAX_SAVE {
                    continue; // больше 50 МБ — не копируем
                }
                total += bytes.len();
                saved.push((ty.to_string(), bytes));
            }
            if !saved.is_empty() {
                out.push(saved);
            }
        }
        out
    })
}

/// Вернуть буфер как был. Пустой снимок — значит, буфер был пуст.
fn restore(saved: &Saved) {
    autoreleasepool(|_| {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        if saved.is_empty() {
            return;
        }
        let mut objects: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = Vec::new();
        for item_types in saved {
            let item = NSPasteboardItem::new();
            let mut any = false;
            for (ty, bytes) in item_types {
                let data = NSData::with_bytes(bytes);
                if item.setData_forType(&data, &NSString::from_str(ty)) {
                    any = true;
                }
            }
            if any {
                objects.push(ProtocolObject::from_retained(item));
            }
        }
        if !objects.is_empty() {
            let array = NSArray::from_retained_slice(&objects);
            pb.writeObjects(&array);
        }
    });
}

/// Положить свой текст и вернуть номер изменения буфера.
fn put_text(text: &str) -> Result<u32, String> {
    autoreleasepool(|_| {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        if !pb.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
            return Err("Could not put text on the clipboard".into());
        }
        Ok(pb.changeCount() as u32)
    })
}

/// Вставить text с возвратом прежнего буфера целиком. keep=false.
/// Окно администратора и отложенная отдача данных — только в Windows; на Mac всё через Cmd+V.
pub fn paste_with_restore(text: &str) -> Result<super::PasteEnd, String> {
    let saved = save();
    let ours = put_text(text)?;
    if !crate::winutil::has_paste_target() {
        return Ok(super::PasteEnd::Copied); // текст остаётся в буфере — вставить руками
    }
    std::thread::sleep(Duration::from_millis(20));
    crate::winutil::send_ctrl(b'V');
    std::thread::sleep(RESTORE_DELAY);
    // возвращаем прежнее, только если за это время никто не положил в буфер что-то своё
    let same = autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u32 == ours);
    if same {
        restore(&saved);
    }
    Ok(super::PasteEnd::Pasted)
}
