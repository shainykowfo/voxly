//! Буфер обмена: вставка с возвратом прежнего содержимого и таблица способа вставки по программе.
//! Своё устройство буфера — в win/clipboard.rs и mac/clipboard.rs.
use crate::winutil;
use std::time::Duration;

#[cfg_attr(windows, path = "win/clipboard.rs")]
#[cfg_attr(target_os = "macos", path = "mac/clipboard.rs")]
pub(crate) mod sys;

/// Чем закончилась вставка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteEnd {
    /// Программа забрала текст; прежний буфер возвращён (или вернётся сам, если никто его не сменил).
    Pasted,
    /// Текст остался в буфере: вставить руками (нет окна, программа не забрала его и после повтора).
    Copied,
    /// Окно запущено от администратора: клавиши не нажаты, текст остался в буфере.
    Admin,
}

/// Как нажимать вставку в этой программе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteMethod {
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
    CmdV,
}

/// Способ вставки по имени программы (exe) и классу окна. Одно место на всю программу.
/// mintty и PuTTY не понимают Ctrl+V — им нужен Shift+Insert; Windows Terminal — Ctrl+Shift+V; остальные — Ctrl+V.
pub fn method_for(exe: &str, class: &str) -> PasteMethod {
    if cfg!(target_os = "macos") {
        return PasteMethod::CmdV;
    }
    let e = exe.trim().to_ascii_lowercase();
    let c = class.trim().to_ascii_lowercase();
    if matches!(e.as_str(), "mintty.exe" | "putty.exe" | "kitty.exe") || c == "mintty" || c == "putty" {
        return PasteMethod::ShiftInsert;
    }
    if matches!(e.as_str(), "windowsterminal.exe" | "wt.exe") || c == "cascadia_hosting_window_class" {
        return PasteMethod::CtrlShiftV;
    }
    PasteMethod::CtrlV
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

/// Вставить текст в активное поле.
/// keep — текст остаётся в буфере, прежний буфер не возвращается (как раньше).
/// Иначе: все форматы прежнего буфера сохраняются, свой текст помечается как временный,
/// клавиши вставки нажимаются по таблице программ, прежний буфер возвращается,
/// когда программа забрала текст (Windows) или по часам (macOS).
pub fn paste(text: &str, keep: bool) -> Result<PasteEnd, String> {
    if !keep {
        return sys::paste_with_restore(text);
    }
    copy_text(text)?;
    if !winutil::has_paste_target() {
        return Ok(PasteEnd::Copied); // текст остаётся в буфере — вставить руками
    }
    if winutil::target_is_higher() {
        return Ok(PasteEnd::Admin); // клавиши не дойдут до окна администратора
    }
    let fg = winutil::foreground();
    let method = method_for(&fg.exe, &fg.class);
    std::thread::sleep(Duration::from_millis(20));
    winutil::send_paste(method);
    crate::log::log(&format!("paste: kept in clipboard, app {} [{}]", fg.exe, fg.class));
    Ok(PasteEnd::Pasted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_always_pastes_with_cmd_v() {
        assert_eq!(method_for("Terminal", ""), PasteMethod::CmdV);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn paste_method_by_program() {
        // mintty и PuTTY: Shift+Insert
        assert_eq!(method_for("mintty.exe", "mintty"), PasteMethod::ShiftInsert);
        assert_eq!(method_for("MINTTY.EXE", ""), PasteMethod::ShiftInsert);
        assert_eq!(method_for("putty.exe", "PuTTY"), PasteMethod::ShiftInsert);
        assert_eq!(method_for("kitty.exe", "PuTTY"), PasteMethod::ShiftInsert);
        // Windows Terminal: Ctrl+Shift+V
        assert_eq!(method_for("WindowsTerminal.exe", "CASCADIA_HOSTING_WINDOW_CLASS"), PasteMethod::CtrlShiftV);
        assert_eq!(method_for("wt.exe", ""), PasteMethod::CtrlShiftV);
        assert_eq!(method_for("OpenConsole.exe", "CASCADIA_HOSTING_WINDOW_CLASS"), PasteMethod::CtrlShiftV);
        // остальные: Ctrl+V
        for (exe, class) in [
            ("notepad.exe", "Notepad"),
            ("Code.exe", "Chrome_WidgetWin_1"),
            ("powershell.exe", "ConsoleWindowClass"),
            ("msedge.exe", "Chrome_WidgetWin_1"),
            ("Telegram.exe", "Qt51514QWindowIcon"),
            ("", ""),
        ] {
            assert_eq!(method_for(exe, class), PasteMethod::CtrlV, "{exe} {class}");
        }
        // класс важнее имени: окно mintty, запущенное под другим exe
        assert_eq!(method_for("bash.exe", "mintty"), PasteMethod::ShiftInsert);
    }
}
