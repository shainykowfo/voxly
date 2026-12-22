//! Синтетический ввод в macOS: CGEvent. Свои события помечены, чтобы перехватчик их пропускал.
use crate::keys::*;
use crate::mac::*;
use std::time::Duration;

/// Метка наших событий (поле eventSourceUserData).
pub const OWN: i64 = 0x564F58;

/// Код клавиши macOS (положение на клавиатуре) ↔ общий код.
const KEYS: &[(u16, u16)] = &[
    (0, 0x41), (1, 0x53), (2, 0x44), (3, 0x46), (4, 0x48), (5, 0x47), (6, 0x5A), (7, 0x58), (8, 0x43), (9, 0x56), (11, 0x42), (12, 0x51), (13, 0x57), (14, 0x45), (15, 0x52),
    (16, 0x59), (17, 0x54), (31, 0x4F), (32, 0x55), (34, 0x49), (35, 0x50), (37, 0x4C), (38, 0x4A), (40, 0x4B), (45, 0x4E), (46, 0x4D),
    (29, 0x30), (18, 0x31), (19, 0x32), (20, 0x33), (21, 0x34), (23, 0x35), (22, 0x36), (26, 0x37), (28, 0x38), (25, 0x39),
    (24, VK_OEM_PLUS), (27, VK_OEM_MINUS), (30, VK_OEM_6), (33, VK_OEM_4), (39, VK_OEM_7), (41, VK_OEM_1), (42, VK_OEM_5), (43, VK_OEM_COMMA), (44, VK_OEM_2), (47, VK_OEM_PERIOD), (50, VK_OEM_3),
    (36, VK_RETURN), (76, VK_RETURN), (48, VK_TAB), (49, VK_SPACE), (51, VK_BACK), (53, VK_ESCAPE), (117, VK_DELETE), (114, VK_INSERT),
    (115, VK_HOME), (119, VK_END), (116, VK_PRIOR), (121, VK_NEXT), (123, VK_LEFT), (124, VK_RIGHT), (125, VK_DOWN), (126, VK_UP),
    (122, VK_F1), (120, VK_F1 + 1), (99, VK_F1 + 2), (118, VK_F1 + 3), (96, VK_F1 + 4), (97, VK_F1 + 5), (98, VK_F1 + 6), (100, VK_F1 + 7), (101, VK_F1 + 8), (109, VK_F1 + 9),
    (103, VK_F1 + 10), (111, VK_F1 + 11), (105, VK_F1 + 12), (107, VK_F1 + 13), (113, VK_F1 + 14), (106, VK_F1 + 15), (64, VK_F1 + 16), (79, VK_F1 + 17), (80, VK_F1 + 18), (90, VK_F1 + 19),
    (82, VK_NUMPAD0), (83, VK_NUMPAD0 + 1), (84, VK_NUMPAD0 + 2), (85, VK_NUMPAD0 + 3), (86, VK_NUMPAD0 + 4), (87, VK_NUMPAD0 + 5), (88, VK_NUMPAD0 + 6), (89, VK_NUMPAD0 + 7), (91, VK_NUMPAD0 + 8), (92, VK_NUMPAD0 + 9),
    (59, VK_LCONTROL), (62, VK_RCONTROL), (58, VK_LMENU), (61, VK_RMENU), (56, VK_LSHIFT), (60, VK_RSHIFT), (55, VK_LWIN), (54, VK_RWIN), (57, VK_CAPITAL),
];

pub fn vk_of_mac(code: u16) -> Option<u16> {
    KEYS.iter().find(|(m, _)| *m == code).map(|(_, v)| *v)
}

fn mac_of(vk: u16) -> Option<u16> {
    KEYS.iter().find(|(_, v)| *v == vk).map(|(m, _)| *m)
}

/// Отправить событие со своей меткой и освободить его.
fn post(make: impl FnOnce(SourceRef) -> EventRef) {
    unsafe {
        let src = CGEventSourceCreate(-1);
        let ev = make(src);
        if !ev.is_null() {
            CGEventSetIntegerValueField(ev, FIELD_USER, OWN);
            CGEventPost(0, ev);
            CFRelease(ev);
        }
        if !src.is_null() {
            CFRelease(src);
        }
    }
}

fn key(code: u16, down: bool, flags: u64) {
    post(|s| unsafe {
        let ev = CGEventCreateKeyboardEvent(s, code, down);
        if !ev.is_null() {
            CGEventSetFlags(ev, (CGEventGetFlags(ev) & !(SHIFT | CONTROL | OPTION | COMMAND)) | flags);
        }
        ev
    });
}

fn stroke(code: u16, flags: u64) {
    key(code, true, flags);
    std::thread::sleep(Duration::from_millis(8));
    key(code, false, flags);
}

/// Cmd + буква.
pub fn command(letter: u8) {
    if let Some(c) = mac_of(letter as u16) {
        stroke(c, COMMAND);
    }
}

/// Нажать клавишу несколько раз (стереть набранный триггер сниппета).
pub fn tap(vk: u16, times: usize) {
    if let Some(c) = mac_of(vk) {
        for _ in 0..times {
            stroke(c, 0);
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}
