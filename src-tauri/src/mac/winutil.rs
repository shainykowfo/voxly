//! macOS: активная программа, окна Voxly без фокуса, иконки, автозапуск, разрешения.
//! Чужие окна обозначаем номером CGWindowID, свои — указателем NSWindow.
pub use crate::clip::*;
use crate::mac::*;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSPasteboard, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSData, NSString, NSURL};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Foreground {
    pub hwnd: isize,
    pub exe: String,
    pub path: String,
    pub title: String,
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

pub fn front_pid() -> Option<i32> {
    autoreleasepool(|_| NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier()))
}

/// Имена программ с обычными окнами; first — порядок окон на экране.
pub fn apps(first: &[i32]) -> Vec<(i32, String)> {
    autoreleasepool(|_| {
        let mut v: Vec<(i32, String)> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|a| a.activationPolicy().0 == 0)
            .map(|a| (a.processIdentifier(), exe_name(&a)))
            .collect();
        v.sort_by_key(|(p, _)| first.iter().position(|f| f == p).unwrap_or(usize::MAX));
        v
    })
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
        Foreground { hwnd: id.unwrap_or(0) as isize, exe: exe_name(&app), path, title }
    })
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

/// Есть ли куда вставлять: нет окна (например, рабочий стол) — некуда.
pub fn has_paste_target() -> bool {
    foreground().hwnd != 0
}

pub fn clipboard_seq() -> u32 {
    autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u32)
}

/// Менеджеры паролей помечают свои записи (nspasteboard.org) — такие не сохраняем.
pub fn clipboard_private() -> bool {
    autoreleasepool(|_| {
        NSPasteboard::generalPasteboard().types().is_some_and(|t| {
            t.iter().any(|t| {
                let t = t.to_string();
                ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType", "com.agilebits.onepassword"].contains(&t.as_str())
            })
        })
    })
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

/// Окно не попадает в скриншоты (агент не видит свои же плашки).
pub fn exclude_from_capture(window: isize) {
    on_main(window, |w| unsafe {
        let _: () = msg_send![w, setSharingType: 0usize];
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

/// Плашки Voxly (островок агента), которые не должны ловить клики агента по координатам.
pub static AGENT_OVERLAYS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

/// Если точка (x, y) попадает в видимую плашку Voxly — спрятать её на время действия и вернуть после.
pub fn with_point_clear<T>(points: &[(i32, i32)], f: impl FnOnce() -> T) -> T {
    let me = std::process::id() as i32;
    let mine: Vec<WinInfo> = on_screen().into_iter().filter(|w| w.pid == me).collect();
    let covered = |h: &isize| {
        let n: isize = unsafe { msg_send![*h as *mut AnyObject, windowNumber] };
        mine.iter().filter(|w| w.id as isize == n).any(|w| {
            let (l, t) = (w.rect.at.x, w.rect.at.y);
            points.iter().any(|&(x, y)| (x as f64) >= l && (x as f64) < l + w.rect.size.w && (y as f64) >= t && (y as f64) < t + w.rect.size.h)
        })
    };
    let hidden: Vec<isize> = AGENT_OVERLAYS.lock().unwrap().iter().copied().filter(covered).collect();
    hidden.iter().for_each(|h| hide(*h));
    if !hidden.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(90));
    }
    let out = f();
    hidden.iter().for_each(|h| show_noactivate(*h));
    out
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

/// Программа из Finder получает короткий PATH: добавляем папки Homebrew и npm, где лежат codex и серверы MCP.
pub fn extend_path() {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut v: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    for d in ["/opt/homebrew/bin".into(), "/usr/local/bin".into(), format!("{home}/.local/bin"), format!("{home}/.npm-global/bin"), format!("{home}/.bun/bin")] {
        let d = PathBuf::from(d);
        if !v.contains(&d) {
            v.push(d);
        }
    }
    if let Ok(p) = std::env::join_paths(v) {
        std::env::set_var("PATH", p);
    }
}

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

/// Браузер по умолчанию (для подсказки агенту).
pub fn default_browser() -> String {
    autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str("https://example.com"))?;
        let app = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url)?;
        Path::new(&app.path()?.to_string()).file_stem().map(|s| s.to_string_lossy().to_string())
    })
    .unwrap_or_default()
}

/// Терминал с командой: вход в аккаунт делает сам пользователь.
pub fn open_terminal(exe: &Path, args: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let file = std::env::temp_dir().join("voxly-login.command");
    let quoted = exe.display().to_string().replace('\'', "'\\''");
    std::fs::write(&file, format!("#!/bin/bash\n'{quoted}' {args}\n")).map_err(|e| e.to_string())?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    std::process::Command::new("/usr/bin/open").arg(&file).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Разрешения, без которых macOS не пускает: клавиши и вставка, снимки экрана.
pub fn permissions() -> serde_json::Value {
    serde_json::json!({ "accessibility": trusted(false), "screen": unsafe { CGPreflightScreenCaptureAccess() } })
}

/// Системный запрос и нужная страница настроек.
pub fn ask_permission(kind: &str) {
    let page = if kind == "screen" {
        unsafe { CGRequestScreenCaptureAccess() };
        "Privacy_ScreenCapture"
    } else {
        trusted(true);
        "Privacy_Accessibility"
    };
    let _ = std::process::Command::new("/usr/bin/open").arg(format!("x-apple.systempreferences:com.apple.preference.security?{page}")).spawn();
}
