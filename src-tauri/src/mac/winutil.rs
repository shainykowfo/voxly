//! macOS: активная программа, окна Voxly без фокуса, иконки, автозапуск, разрешения.
//! Чужие окна обозначаем номером CGWindowID, свои — указателем NSWindow.
pub use crate::clip::*;
use crate::mac::*;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSPasteboard, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSData, NSString};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Foreground {
    pub hwnd: isize,
    pub exe: String,
    pub path: String,
    pub title: String,
    /// Имя программы без .exe — для таблицы способов вставки; на Mac везде Cmd+V.
    pub class: String,
}

/// Имя программы в том же виде, что и в Windows («Chrome.exe»): по нему выбираются стили и узнаются браузеры.
fn exe_name(app: &NSRunningApplication) -> String {
    let name = app.bundleURL().and_then(|u| u.path()).map(|p| p.to_string()).and_then(|p| Path::new(&p).file_stem().map(|s| s.to_string_lossy().to_string()));
    let name = name.or_else(|| app.localizedName().map(|n| n.to_string())).unwrap_or_default();
    let short = match name.as_str() {
        "Google Chrome" => "Chrome",
        "Brave Browser" => "Brave",
        "Microsoft Edge" => "msedge",
        "Visual Studio Code" => "Code",
        "Microsoft Outlook" => "Outlook",
        "Microsoft OneNote" => "OneNote",
        "Microsoft Teams" => "Teams",
        "iTerm" => "iTerm2",
        "" => return String::new(),
        n => n,
    };
    format!("{short}.exe")
}

fn front_pid() -> Option<i32> {
    autoreleasepool(|_| NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier()))
}

pub fn foreground() -> Foreground {
    autoreleasepool(|_| {
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else { return Foreground::default() };
        let pid = app.processIdentifier();
        let ax = El::app(pid);
        let win = ax.child("AXFocusedWindow").or_else(|| ax.child("AXMainWindow"));
        let title = win.as_ref().map(|w| w.str("AXTitle")).unwrap_or_default();
        let id = win.and_then(|w| w.window_id()).or_else(|| on_screen().into_iter().find(|w| w.pid == pid && w.layer == 0).map(|w| w.id));
        let path = app.bundleURL().and_then(|u| u.path()).map(|p| p.to_string()).unwrap_or_default();
        let exe = exe_name(&app);
        let class = exe.trim_end_matches(".exe").to_string();
        Foreground { hwnd: id.unwrap_or(0) as isize, exe, path, title, class }
    })
}

/// Вывести окно на передний план вместе с программой.
pub fn focus(id: isize) -> bool {
    let Some(info) = window_info(id) else { return false };
    if let Some(w) = ax_window(id) {
        if w.flag("AXMinimized") {
            w.set_flag("AXMinimized", false);
        }
        w.set_flag("AXMain", true);
        w.act("AXRaise");
    }
    El::app(info.pid).set_flag("AXFrontmost", true);
    std::thread::sleep(std::time::Duration::from_millis(120));
    front_pid() == Some(info.pid)
}

pub fn window_alive(id: isize) -> bool {
    window_info(id).is_some()
}

/// Активное окно на весь монитор (игра, видео, презентация) — idle-плашку прячем.
pub fn foreground_fullscreen() -> bool {
    let Some(pid) = front_pid() else { return false };
    let Some(w) = on_screen().into_iter().find(|w| w.pid == pid && w.layer == 0) else { return false };
    displays().contains(&w.rect)
}

pub fn send_ctrl(letter: u8) {
    crate::input::command(letter);
}

/// Нажать клавиши вставки: на Mac всё через Cmd+V.
pub fn send_paste(_method: crate::clip::PasteMethod) {
    crate::input::command(b'V');
}

/// Окна администратора бывают только в Windows.
pub fn target_is_higher() -> bool {
    false
}

pub use crate::input::tap;

/// Есть ли куда вставлять: нет окна (например, рабочий стол) — некуда.
pub fn has_paste_target() -> bool {
    foreground().hwnd != 0
}

pub fn clipboard_seq() -> u32 {
    autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u32)
}

/// Сколько секунд пользователь ничего не нажимает.
pub fn idle_secs() -> u64 {
    unsafe { CGEventSourceSecondsSinceLastEventType(1, u32::MAX) as u64 }
}

// ---------- окна Voxly ----------

/// AppKit меняет окна только в главном потоке.
fn on_main(window: isize, f: impl FnOnce(*mut AnyObject) + Send + 'static) {
    if window != 0 {
        dispatch2::DispatchQueue::main().exec_async(move || f(window as *mut AnyObject));
    }
}

/// Плашка поверх всех окон и рабочих столов, в том числе над полноэкранными программами.
pub fn make_noactivate(window: isize) {
    on_main(window, |w| unsafe {
        // canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary
        let _: () = msg_send![w, setCollectionBehavior: (1usize << 0) | (1 << 4) | (1 << 6) | (1 << 8)];
        let _: () = msg_send![w, setLevel: 25isize];
        let _: () = msg_send![w, setHidesOnDeactivate: false];
    });
}

pub fn show_noactivate(window: isize) {
    on_main(window, |w| unsafe {
        let _: () = msg_send![w, orderFrontRegardless];
    });
}

pub fn hide(window: isize) {
    on_main(window, |w| unsafe {
        let _: () = msg_send![w, orderOut: std::ptr::null::<AnyObject>()];
    });
}

// ---------- иконки ----------

/// PNG-иконка программы.
pub fn exe_icon_png(path: &str, size: u32) -> Option<Vec<u8>> {
    if !Path::new(path).exists() {
        return None;
    }
    autoreleasepool(|_| unsafe {
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        let px = (size * 2) as isize;
        let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
        let rep: *mut AnyObject = msg_send![rep, initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(), pixelsWide: px, pixelsHigh: px, bitsPerSample: 8isize, samplesPerPixel: 4isize, hasAlpha: true, isPlanar: false, colorSpaceName: &*NSString::from_str("NSDeviceRGBColorSpace"), bytesPerRow: 0isize, bitsPerPixel: 0isize];
        let rep: Retained<AnyObject> = Retained::from_raw(rep)?;
        let ctx: *mut AnyObject = msg_send![class!(NSGraphicsContext), graphicsContextWithBitmapImageRep: &*rep];
        if ctx.is_null() {
            return None;
        }
        let gc = class!(NSGraphicsContext);
        let _: () = msg_send![gc, saveGraphicsState];
        let _: () = msg_send![gc, setCurrentContext: ctx];
        let r = objc2_foundation::NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(px as f64, px as f64));
        let _: () = msg_send![&*icon, drawInRect: r];
        let _: () = msg_send![gc, restoreGraphicsState];
        let props: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        let data: Option<Retained<NSData>> = msg_send![&*rep, representationUsingType: 4usize, properties: props];
        data.map(|d| d.to_vec())
    })
}

// ---------- система ----------

fn agent_file() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/LaunchAgents/app.voxly.autostart.plist")
}

/// Автозапуск при входе — LaunchAgent.
pub fn set_autostart(on: bool) -> Result<(), String> {
    let file = agent_file();
    if !on {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    if exe.starts_with("/Volumes/") || exe.contains("/AppTranslocation/") {
        return Err("move Voxly to the Applications folder first".into());
    }
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>app.voxly.autostart</string>\n  <key>ProgramArguments</key><array><string>{exe}</string><string>--autostart</string></array>\n  <key>RunAtLoad</key><true/>\n  <key>ProcessType</key><string>Interactive</string>\n</dict>\n</plist>\n"
    );
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/"))).and_then(|_| std::fs::write(&file, plist)).map_err(|e| e.to_string())
}

pub fn autostart_enabled() -> bool {
    agent_file().is_file()
}

/// Открыть ссылку в браузере по умолчанию.
pub fn open_url(url: &str) -> Result<(), String> {
    std::process::Command::new("/usr/bin/open").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Разрешение, без которого macOS не пускает ни клавиши, ни вставку.
pub fn permissions() -> serde_json::Value {
    serde_json::json!({ "accessibility": trusted(false) })
}

/// Системный запрос и нужная страница настроек.
pub fn ask_permission() {
    trusted(true);
    let _ = open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
}

/// Нужно только на Windows.
pub fn stay_quick() {}
