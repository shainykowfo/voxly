//! Windows: буфер обмена целиком (все форматы, до 50 МБ), пометка временного текста,
//! отложенная отдача данных (SetClipboardData с пустым значением и WM_RENDERFORMAT)
//! и окно администратора.
use super::{method_for, PasteEnd};
use crate::winutil;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::Graphics::Gdi::DeleteObject;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Память буфера обмена (GlobalAlloc/GlobalLock/GlobalSize/GlobalFree) без новой возможности в Cargo.toml.
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut core::ffi::c_void;
    fn GlobalLock(mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GlobalUnlock(mem: *mut core::ffi::c_void) -> i32;
    fn GlobalSize(mem: *mut core::ffi::c_void) -> usize;
    fn GlobalFree(mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

const GMEM_MOVEABLE: u32 = 0x0002;
const GMEM_ZEROINIT: u32 = 0x0040;
const CF_BITMAP: u32 = 2;
const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_UNICODETEXT: u32 = 13;
const CF_HTML: &str = "HTML Format";
const CF_RTF: &str = "Rich Text Format";
/// Форматы, где в буфере лежит не блок памяти, а ручка GDI или сама структура с ручкой.
const GDI_HANDLES: &[u32] = &[3 /*CF_METAFILEPICT*/, 9 /*CF_PALETTE*/, 14 /*CF_ENHMETAFILE*/, 0x0080 /*CF_OWNERDISPLAY*/, 0x0082 /*CF_DSPBITMAP*/, 0x0083 /*CF_DSPMETAFILEPICT*/, 0x008E /*CF_DSPENHMETAFILE*/];
/// Больше 50 МБ буфер не копируем: такой формат пропускаем, буфер от этого не ломается.
const MAX_SAVE: usize = 50 * 1024 * 1024;
/// Сколько ждём, пока программа заберёт текст, прежде чем нажать вставку ещё раз.
const WAIT: Duration = Duration::from_millis(900);
/// Одна вставка за раз: буфер общий на всю систему.
static PASTE_LOCK: Mutex<()> = Mutex::new(());

/// Маркеры временного текста: не попадать в историю Win+V и облако.
const MARK_MONITOR: &str = "ExcludeClipboardContentFromMonitorProcessing";
const MARK_HISTORY: &str = "CanIncludeInClipboardHistory";
const MARK_CLOUD: &str = "CanUploadToCloudClipboard";

/// Прежний буфер: каждый формат — байты блока памяти или копия картинки.
enum Item {
    Bytes(u32, Vec<u8>),
    Bitmap(HANDLE),
}

struct Snapshot {
    /// Удалось открыть буфер и прочитать его. false — буфер не наш, возвращать нечего и нельзя.
    ok: bool,
    items: Vec<Item>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        // невосстановленный снимок не должен течь ручками картинок
        for it in &mut self.items {
            if let Item::Bitmap(h) = it {
                if !h.is_null() {
                    unsafe { DeleteObject(*h as _) };
                    *h = std::ptr::null_mut();
                }
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Буфер может быть на миг занят другой программой — пробуем несколько раз.
fn open_clip(owner: isize) -> bool {
    for _ in 0..10 {
        if unsafe { OpenClipboard(owner as HWND) } != 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    crate::log::log(&format!("clipboard: OpenClipboard({owner:#x}) failed: {}", unsafe { GetLastError() }));
    false
}

/// Блок глобальной памяти с копией bytes (его забирает буфер обмена).
/// Хвост блока (GlobalSize больше длины из-за округления) нулевой: строки, которые читают до нуля, не ловят мусор.
fn hglobal(bytes: &[u8]) -> HANDLE {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1));
        if h.is_null() {
            return std::ptr::null_mut();
        }
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalFree(h);
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
        GlobalUnlock(h);
        h
    }
}

fn hglobal_text(text: &str) -> HANDLE {
    let w: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2) };
    hglobal(bytes)
}

fn reg_fmt(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(wide(name).as_ptr()) }
}

/// Настоящая длина данных формата: GlobalSize отдаёт размер блока с округлением,
/// и хвост после конца строки/HTML не должен попасть в снимок.
fn logical_len(fmt: u32, b: &[u8]) -> usize {
    let at_nul = |b: &[u8]| b.iter().position(|&c| c == 0).map(|i| i + 1).unwrap_or(b.len());
    if fmt == CF_UNICODETEXT {
        for (i, u) in b.chunks_exact(2).enumerate() {
            if u16::from_le_bytes([u[0], u[1]]) == 0 {
                return i * 2 + 2;
            }
        }
        return b.len();
    }
    if fmt == CF_TEXT || fmt == CF_OEMTEXT || fmt == reg_fmt(CF_RTF) {
        return at_nul(b);
    }
    if fmt == reg_fmt(CF_HTML) {
        // CF_HTML: заголовок ASCII "EndHTML:<10 цифр>" — смещение конца HTML от начала данных
        let by_header = (|| -> Option<usize> {
            let p = b.windows(8).position(|w| w == &b"EndHTML:"[..])?;
            let digits = b.get(p + 8..p + 18)?;
            let s = std::str::from_utf8(digits).ok()?;
            let end: usize = s.trim().parse().ok()?;
            (end >= p + 18 && end <= b.len()).then_some(end)
        })();
        return by_header.unwrap_or_else(|| at_nul(b));
    }
    b.len()
}

/// Положить формат в открытый буфер; буфер забирает блок себе, при ошибке освобождаем сами.
unsafe fn put(fmt: u32, h: HANDLE) {
    if h.is_null() {
        return;
    }
    if SetClipboardData(fmt, h).is_null() {
        GlobalFree(h);
    }
}

fn dword_bytes(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// Пометить содержимое буфера как временное: без истории Win+V, без облака, без мониторинга.
unsafe fn mark_temp() {
    for name in [MARK_MONITOR, MARK_HISTORY, MARK_CLOUD] {
        let fmt = RegisterClipboardFormatW(wide(name).as_ptr());
        if fmt != 0 {
            put(fmt, hglobal(&dword_bytes(0)));
        }
    }
}

/// Запомнить буфер целиком. Форматы больше 50 МБ (или не влезающие в остаток) пропускаем.
fn save() -> Snapshot {
    let mut snap = Snapshot { ok: false, items: vec![] };
    if !open_clip(0) {
        return snap;
    }
    snap.ok = true;
    let mut total = 0usize;
    unsafe {
        let mut fmt = 0u32;
        loop {
            fmt = EnumClipboardFormats(fmt);
            if fmt == 0 {
                break;
            }
            if GDI_HANDLES.contains(&fmt) {
                continue;
            }
            let h = GetClipboardData(fmt);
            if h.is_null() {
                continue;
            }
            if fmt == CF_BITMAP {
                // картинку копируем отдельной ручкой: байты у неё не в памяти
                let copy = CopyImage(h, IMAGE_BITMAP, 0, 0, 0);
                if !copy.is_null() {
                    snap.items.push(Item::Bitmap(copy));
                }
                continue;
            }
            let size = GlobalSize(h);
            if size == 0 || size > MAX_SAVE.saturating_sub(total) {
                continue;
            }
            let p = GlobalLock(h);
            if p.is_null() {
                continue;
            }
            let bytes = std::slice::from_raw_parts(p as *const u8, size);
            let bytes = bytes[..logical_len(fmt, bytes)].to_vec();
            GlobalUnlock(h);
            total += bytes.len();
            snap.items.push(Item::Bytes(fmt, bytes));
        }
        // без этого буфер остаётся открытым этим потоком, и следующая программа не может его прочитать
        CloseClipboard();
    }
    snap
}

/// Вернуть буфер как был. Пустой снимок — значит, буфер был пуст.
fn restore(snap: &mut Snapshot) -> bool {
    // не смогли прочитать прежний буфер — не трогаем то, что лежит в буфере сейчас
    if !snap.ok || !open_clip(0) {
        return false;
    }
    unsafe {
        if EmptyClipboard() == 0 {
            CloseClipboard();
            return false;
        }
        for it in &mut snap.items {
            match it {
                Item::Bytes(fmt, bytes) => put(*fmt, hglobal(bytes)),
                Item::Bitmap(h) => {
                    // ручка картинки — не блок памяти: её забирает буфер или удаляем сами
                    if SetClipboardData(CF_BITMAP, *h).is_null() {
                        DeleteObject(*h as _);
                    }
                    *h = std::ptr::null_mut();
                }
            }
        }
        CloseClipboard();
    }
    true
}

/// Положить временный текст сразу (без возврата прежнего буфера) и пометить его.
pub fn put_temp_text(text: &str) -> Result<(), String> {
    if !open_clip(0) {
        return Err("Clipboard is busy".into());
    }
    unsafe {
        if EmptyClipboard() == 0 {
            CloseClipboard();
            return Err("Clipboard is busy".into());
        }
        mark_temp();
        put(CF_UNICODETEXT, hglobal_text(text));
        CloseClipboard();
    }
    Ok(())
}

// ---------------- права окна ----------------

fn token_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut tok) == 0 {
            return None;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(tok, TokenElevation, &mut elev as *mut _ as *mut _, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len);
        CloseHandle(tok);
        (ok != 0).then_some(elev.TokenIsElevated != 0)
    }
}

/// Активное окно запущено от администратора, а Voxly — нет: Windows не пропустит наши клавиши.
pub fn target_is_higher() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return false;
        }
        let target = token_elevated(proc);
        CloseHandle(proc);
        target == Some(true) && token_elevated(GetCurrentProcess()) != Some(true)
    }
}

// ---------------- отложенная отдача текста ----------------

/// Текст, который отдадим, когда программа попросит его из буфера.
static DELAY_TEXT: Mutex<Option<Vec<u16>>> = Mutex::new(None);
/// Программа забрала текст (пришёл WM_RENDERFORMAT).
static TAKEN: AtomicBool = AtomicBool::new(false);
/// Буфер у нас отобрали (кто-то скопировал своё).
static LOST: AtomicBool = AtomicBool::new(false);

fn render_text() -> HANDLE {
    let Ok(g) = DELAY_TEXT.lock() else { return std::ptr::null_mut() };
    let Some(w) = g.as_ref() else { return std::ptr::null_mut() };
    let bytes = unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2) };
    hglobal(bytes)
}

/// Отдать текст в уже открытый нами буфер (CF_UNICODETEXT).
unsafe fn deliver_text() {
    let h = render_text();
    if !h.is_null() && SetClipboardData(CF_UNICODETEXT, h).is_null() {
        GlobalFree(h);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_RENDERFORMAT => {
            if wp as u32 == CF_UNICODETEXT {
                deliver_text();
                TAKEN.store(true, Ordering::SeqCst);
            }
            0
        }
        WM_RENDERALLFORMATS => {
            // окно-владелец закрывается, пока буфер с отложенными данными ещё у него: отдаём текст сейчас
            if OpenClipboard(hwnd) != 0 {
                deliver_text();
                CloseClipboard();
            }
            0
        }
        WM_DESTROYCLIPBOARD => {
            LOST.store(true, Ordering::SeqCst);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn owner_class() -> windows_sys::core::PCWSTR {
    static CLASS: OnceLock<Vec<u16>> = OnceLock::new();
    let name = CLASS.get_or_init(|| {
        let w = wide("VoxlyPasteOwner");
        unsafe {
            let hmod = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hmod,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: w.as_ptr(),
            };
            RegisterClassW(&wc); // уже зарегистрирован — не беда
        }
        w
    });
    name.as_ptr()
}

/// Скрытое окно этого потока: ему Windows шлёт WM_RENDERFORMAT, когда программа читает буфер.
fn make_owner() -> HWND {
    unsafe {
        CreateWindowExW(0, owner_class(), std::ptr::null(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null_mut())
    }
}

fn pump() {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Крутить очередь сообщений этого потока, пока текст не забрали или не вышло время.
fn wait_taken(limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        pump();
        if TAKEN.load(Ordering::SeqCst) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn owner(hwnd: HWND) -> bool {
    unsafe { GetClipboardOwner() == hwnd }
}

/// Отдать текст сразу, пока буфер ещё наш: он остаётся в буфере для ручного Ctrl+V.
fn render_now(hwnd: HWND) {
    if !owner(hwnd) {
        return;
    }
    if open_clip(hwnd as isize) {
        unsafe {
            deliver_text();
            CloseClipboard();
        }
    }
}

/// Вставка с полным возвратом буфера и проверкой, что программа текст забрала.
/// keep=false: сюда попадает только когда текст не должен остаться в буфере.
pub fn paste_with_restore(text: &str) -> Result<PasteEnd, String> {
    let _one = PASTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let t0 = Instant::now();
    let fg = winutil::foreground();
    crate::log::log(&format!("paste: start, app {} [{}]", fg.exe, fg.class));
    // окно администратора: клавиши до него не дойдут — оставляем текст в буфере
    if winutil::target_is_higher() {
        put_temp_text(text)?;
        crate::log::log(&format!("paste: admin window, text left in clipboard, app {}", fg.exe));
        return Ok(PasteEnd::Admin);
    }
    if !winutil::has_paste_target() {
        put_temp_text(text)?;
        crate::log::log(&format!("paste: no target ({}) [{}], text left in clipboard", fg.exe, fg.class));
        return Ok(PasteEnd::Copied);
    }
    let method = method_for(&fg.exe, &fg.class);
    let mut snap = save();
    if !snap.ok {
        // прежний буфер не прочитался: не рискуем стереть его без возврата
        crate::log::log("paste: clipboard busy, nothing done");
        return Err("Clipboard is busy".into());
    }
    {
        let mut g = DELAY_TEXT.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(text.encode_utf16().chain(Some(0)).collect());
    }
    TAKEN.store(false, Ordering::SeqCst);
    LOST.store(false, Ordering::SeqCst);
    let hwnd = make_owner();
    if hwnd.is_null() {
        *DELAY_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        put_temp_text(text)?;
        crate::log::log("paste: owner window failed, text left in clipboard");
        return Ok(PasteEnd::Copied);
    }
    // буфер наш: владелец — скрытое окно; текст пока не отдаём, а отмечаем «отдадим по запросу»
    let armed = if open_clip(hwnd as isize) {
        unsafe {
            let ok = EmptyClipboard() != 0;
            if ok {
                mark_temp();
                SetClipboardData(CF_UNICODETEXT, std::ptr::null_mut());
            } else {
                crate::log::log(&format!("clipboard: EmptyClipboard failed: {}", GetLastError()));
            }
            CloseClipboard();
            ok
        }
    } else {
        false
    };
    if !armed {
        unsafe { DestroyWindow(hwnd) };
        pump();
        *DELAY_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        put_temp_text(text)?;
        crate::log::log("paste: clipboard is not ours, text left in clipboard");
        return Ok(PasteEnd::Copied);
    }
    std::thread::sleep(Duration::from_millis(20));
    winutil::send_paste(method);
    let mut taken = wait_taken(WAIT);
    let mut retried = false;
    // не забрали за 900 мс — один повтор, и только если впереди всё то же окно и буфер ещё наш
    if !taken && owner(hwnd) && !LOST.load(Ordering::SeqCst) && winutil::foreground().hwnd == fg.hwnd {
        TAKEN.store(false, Ordering::SeqCst);
        retried = true;
        winutil::send_paste(method);
        taken = wait_taken(WAIT);
    }
    let end = if taken {
        // дать программе дочитать буфер и вернуть прежний, если его никто не сменил
        std::thread::sleep(Duration::from_millis(70));
        if owner(hwnd) && !LOST.load(Ordering::SeqCst) && snap.ok {
            restore(&mut snap);
        }
        PasteEnd::Pasted
    } else {
        // текст остаётся в буфере: отдаём сразу, чтобы он был готов к ручному Ctrl+V
        render_now(hwnd);
        PasteEnd::Copied
    };
    *DELAY_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    unsafe { DestroyWindow(hwnd) };
    pump();
    crate::log::log(&format!(
        "paste: {}, {}, {} ms, {} keys, app {}",
        match end {
            PasteEnd::Pasted => "taken",
            PasteEnd::Copied => "not taken",
            PasteEnd::Admin => "admin",
        },
        if retried { "retry" } else { "first try" },
        t0.elapsed().as_millis(),
        match method {
            super::PasteMethod::CtrlV => "Ctrl+V",
            super::PasteMethod::CtrlShiftV => "Ctrl+Shift+V",
            super::PasteMethod::ShiftInsert => "Shift+Insert",
            super::PasteMethod::CmdV => "Cmd+V",
        },
        fg.exe
    ));
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(name: &str) -> u32 {
        unsafe { RegisterClipboardFormatW(wide(name).as_ptr()) }
    }

    /// Записать в буфер набор форматов (как это делает другая программа).
    fn fill(formats: &[(u32, Vec<u8>)]) {
        assert!(open_clip(0));
        unsafe {
            assert_ne!(EmptyClipboard(), 0);
            for (fmt, bytes) in formats {
                put(*fmt, hglobal(bytes));
            }
            CloseClipboard();
        }
    }

    /// Прочитать формат из буфера как байты блока памяти.
    fn read(fmt: u32) -> Option<Vec<u8>> {
        if !open_clip(0) {
            return None;
        }
        let out = unsafe {
            let h = GetClipboardData(fmt);
            if h.is_null() {
                None
            } else {
                let size = GlobalSize(h);
                let p = GlobalLock(h);
                let v = (!p.is_null() && size > 0).then(|| std::slice::from_raw_parts(p as *const u8, size).to_vec());
                GlobalUnlock(h);
                v
            }
        };
        unsafe { CloseClipboard() };
        out
    }

    fn utf16(s: &str) -> Vec<u8> {
        let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
        unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2).to_vec() }
    }

    fn has(fmt: u32) -> bool {
        unsafe { IsClipboardFormatAvailable(fmt) != 0 }
    }

    /// Список файлов для CF_HDROP: DROPFILES (20 байт) и пути через ноль.
    fn drop_files(files: &[&str]) -> Vec<u8> {
        let mut out = vec![0u8; 20];
        out[0..4].copy_from_slice(&20u32.to_le_bytes()); // pFiles
        out[16..20].copy_from_slice(&1u32.to_le_bytes()); // fWide = TRUE
        for f in files {
            for u in f.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out.extend_from_slice(&[0, 0]);
        }
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// Все проверки буфера идут по одной: буфер обмена общий на всю систему.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        PASTE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn temp_text_is_marked_and_not_for_history() {
        let _one = lock();
        put_temp_text("Привет").unwrap();
        let text = read(CF_UNICODETEXT).expect("text");
        assert_eq!(text, utf16("Привет"));
        let flag = |name: &str| read(reg(name)).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(1);
        assert_eq!(flag(MARK_HISTORY), 0);
        assert_eq!(flag(MARK_CLOUD), 0);
        assert!(has(reg(MARK_MONITOR)), "ExcludeClipboardContentFromMonitorProcessing must be set");
        // своё сообщение буфер тоже должен считать временным
        assert_eq!(flag(MARK_MONITOR), 0);
    }

    #[test]
    fn returns_text_html_rtf_and_files_intact() {
        let _one = lock();
        let (html, rtf) = (reg("HTML Format"), reg("Rich Text Format"));
        let html_data = "Version:0.9\r\nStartHTML:0000000105\r\n<html><body><b>Привет</b></body></html>".as_bytes().to_vec();
        let rtf_data = "{\\rtf1\\ansi Привет}".as_bytes().to_vec();
        let files = drop_files(&[r"C:\Temp\один.txt", r"C:\Temp\two.txt"]);
        let original = vec![(CF_UNICODETEXT, utf16("Старое")), (html, html_data.clone()), (rtf, rtf_data.clone()), (15, files.clone())];
        fill(&original);

        let mut snap = save();
        // после сохранения буфер обязан быть закрыт: его должна прочитать другая нить (и другая программа)
        assert_eq!(std::thread::spawn(|| read(CF_UNICODETEXT)).join().unwrap(), Some(utf16("Старое")), "clipboard must be closed after save");
        // Windows сам добавляет к тексту CF_TEXT, CF_OEMTEXT, CF_LOCALE — сохраняем всё, что есть
        assert!(snap.items.len() >= 4, "all four formats saved");
        for fmt in [CF_UNICODETEXT, html, rtf, 15] {
            assert!(snap.items.iter().any(|it| matches!(it, Item::Bytes(f, _) if *f == fmt)), "format {fmt} saved");
        }
        put_temp_text("Новое").unwrap();
        assert_eq!(read(CF_UNICODETEXT).unwrap(), utf16("Новое"));
        assert!(restore(&mut snap));

        assert_eq!(read(CF_UNICODETEXT).unwrap(), utf16("Старое"));
        assert_eq!(read(html).unwrap(), html_data);
        assert_eq!(read(rtf).unwrap(), rtf_data);
        assert_eq!(read(15).unwrap(), files);
        // маркеров временного текста в возвращённом буфере нет
        assert!(!has(reg(MARK_HISTORY)) && !has(reg(MARK_MONITOR)));
    }

    #[test]
    fn slack_past_the_end_of_text_formats_is_not_saved() {
        let _one = lock();
        // HTML: после EndHTML в блоке лежит мусор от округления GlobalSize — он не должен вернуться в буфер
        let html = b"Version:0.9\r\nStartHTML:0000000097\r\nEndHTML:0000000083\r\n<html><body>ok</body></html>";
        assert_eq!(html.len(), 83);
        let mut with_slack = html.to_vec();
        with_slack.extend_from_slice(&[0x41, 0x40, 0xDE, 0xAD, 0xBE, 0xEF, 0x02]);
        assert!(open_clip(0));
        unsafe {
            EmptyClipboard();
            put(reg(CF_HTML), hglobal(&with_slack));
            put(CF_UNICODETEXT, hglobal(&[0x41, 0x00, 0x00, 0x00, 0x42, 0x00, 0x7F, 0x7F]));
            CloseClipboard();
        }
        let mut snap = save();
        assert!(snap.items.iter().any(|it| matches!(it, Item::Bytes(f, b) if *f == reg(CF_HTML) && b == html)));
        assert!(snap.items.iter().any(|it| matches!(it, Item::Bytes(f, b) if *f == CF_UNICODETEXT && b == &[0x41, 0x00, 0x00, 0x00])));
        put_temp_text("Новое").unwrap();
        assert!(restore(&mut snap));
        assert_eq!(read(reg(CF_HTML)).unwrap(), html.to_vec());
    }

    #[test]
    fn failed_save_never_wipes_the_clipboard() {
        let _one = lock();
        put_temp_text("Не трогать").unwrap();
        // снимок, который не смог прочитать буфер, ничего не возвращает и не очищает
        let mut bad = Snapshot { ok: false, items: vec![] };
        assert!(!restore(&mut bad));
        assert_eq!(read(CF_UNICODETEXT), Some(utf16("Не трогать")));
    }

    #[test]
    fn returns_image_and_handles_over_50_mb() {
        let _one = lock();
        // картинка: ручка CF_BITMAP копируется отдельно
        let bmp = unsafe { windows_sys::Win32::Graphics::Gdi::CreateBitmap(2, 2, 1, 32, std::ptr::null()) };
        assert!(!bmp.is_null());
        assert!(open_clip(0));
        unsafe {
            EmptyClipboard();
            SetClipboardData(CF_BITMAP, bmp as HANDLE);
            CloseClipboard();
        }
        let mut snap = save();
        assert!(snap.items.iter().any(|it| matches!(it, Item::Bitmap(h) if !h.is_null())), "bitmap saved");
        put_temp_text("Новое").unwrap();
        assert!(restore(&mut snap));
        assert!(has(CF_BITMAP), "bitmap is back");

        // огромный формат пропускаем, маленький рядом сохраняем
        let big = 60 * 1024 * 1024usize;
        let png = reg("PNG");
        assert!(open_clip(0));
        unsafe {
            EmptyClipboard();
            // блок без копирования содержимого: нули и так нули
            let h = GlobalAlloc(GMEM_MOVEABLE, big);
            assert!(!h.is_null());
            SetClipboardData(png, h);
            put(reg("Voxly Test Small"), hglobal(b"small"));
            CloseClipboard();
        }
        let mut snap = save();
        put_temp_text("Новое").unwrap();
        assert!(restore(&mut snap));
        assert!(read(reg("Voxly Test Small")).is_some(), "small format survives");
    }

    #[test]
    fn delayed_text_is_rendered_on_request_and_owner_sees_it() {
        let _one = lock();
        *DELAY_TEXT.lock().unwrap() = Some("Проверка №1".encode_utf16().chain(Some(0)).collect());
        TAKEN.store(false, Ordering::SeqCst);
        LOST.store(false, Ordering::SeqCst);
        let hwnd = make_owner();
        assert!(!hwnd.is_null());
        assert!(open_clip(hwnd as isize));
        unsafe {
            assert_ne!(EmptyClipboard(), 0);
            mark_temp();
            assert!(SetClipboardData(CF_UNICODETEXT, std::ptr::null_mut()).is_null(), "delayed: empty value");
            CloseClipboard();
        }
        // «другая программа» читает буфер, пока наш поток крутит очередь сообщений
        let reader = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(60));
            let got = read(CF_UNICODETEXT);
            assert_eq!(got, Some(utf16("Проверка №1")));
        });
        let taken = wait_taken(Duration::from_secs(3));
        reader.join().unwrap();
        assert!(taken, "WM_RENDERFORMAT must arrive");
        assert!(TAKEN.load(Ordering::SeqCst));
        assert!(owner(hwnd));
        // после первого запроса данные уже готовы: повторное чтение не ждёт
        assert_eq!(read(CF_UNICODETEXT), Some(utf16("Проверка №1")));
        *DELAY_TEXT.lock().unwrap() = None;
        unsafe { DestroyWindow(hwnd) };
        pump();

        // никто не забрал — текст отдаётся сразу и остаётся в буфере
        assert_eq!(put_temp_text("Остаётся"), Ok(()));
        assert_eq!(read(CF_UNICODETEXT), Some(utf16("Остаётся")));
    }
}
