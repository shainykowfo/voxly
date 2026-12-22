//! Обновления из GitHub Releases: новая версия скачивается сама, подпись проверяется.
//! Voxly живёт в трее и почти не закрывается, поэтому ставим при выходе, по кнопке
//! или когда за компьютером 10 минут никого нет и Voxly ничего не делает.
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const EVERY: Duration = Duration::from_secs(4 * 60 * 60);
const IDLE_SECS: u64 = 10 * 60;

#[derive(Clone, Serialize)]
pub struct Status {
    /// false — личная сборка: её обновляет сборка из исходников, а не релиз.
    pub enabled: bool,
    pub current: String,
    /// idle | checking | latest | downloading | ready | error
    pub state: &'static str,
    pub version: Option<String>,
    pub error: Option<String>,
}

pub struct Updates {
    status: Mutex<Status>,
    ready: Mutex<Option<(Update, Vec<u8>)>>,
}

fn set(app: &AppHandle, state: &'static str, version: Option<String>, error: Option<String>) {
    let s = {
        let u = app.state::<Updates>();
        let mut s = u.status.lock().unwrap();
        s.state = state;
        s.version = version;
        s.error = error;
        s.clone()
    };
    if let Some(e) = &s.error {
        crate::log::log(&format!("update: {e}"));
    }
    if state == "ready" {
        crate::tray_update(app, s.version.as_deref().unwrap_or(""));
    }
    let _ = app.emit("update-status", s);
}

pub fn status(app: &AppHandle) -> Status {
    app.state::<Updates>().status.lock().unwrap().clone()
}

pub async fn check(app: &AppHandle) {
    let s = status(app);
    if !s.enabled || matches!(s.state, "checking" | "downloading" | "ready") {
        return;
    }
    set(app, "checking", None, None);
    let found = async { app.updater()?.check().await }.await;
    let update = match found {
        Ok(Some(u)) => u,
        Ok(None) => return set(app, "latest", None, None),
        Err(e) => return set(app, "error", None, Some(e.to_string())),
    };
    let version = Some(update.version.clone());
    set(app, "downloading", version.clone(), None);
    // download() сверяет подпись с ключом из tauri.conf.json: чужой файл сюда не попадёт
    match update.download(|_, _| {}, || {}).await {
        Ok(bytes) => {
            *app.state::<Updates>().ready.lock().unwrap() = Some((update, bytes));
            set(app, "ready", version, None);
        }
        Err(e) => set(app, "error", version, Some(e.to_string())),
    }
}

/// Проверка вскоре после старта и затем раз в 4 часа. free — Voxly ничем не занят.
pub fn start(app: &AppHandle, free: impl Fn() -> bool + Send + 'static) {
    let enabled = !cfg!(debug_assertions) && app.config().identifier.starts_with("io.github.");
    let current = app.package_info().version.to_string();
    app.manage(Updates {
        status: Mutex::new(Status { enabled, current, state: "idle", version: None, error: None }),
        ready: Mutex::new(None),
    });
    if !enabled {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        let mut last: Option<Instant> = None;
        loop {
            if last.map_or(true, |t| t.elapsed() >= EVERY) {
                tauri::async_runtime::block_on(check(&app));
                last = Some(Instant::now());
            }
            if status(&app).state == "ready" && free() && crate::winutil::idle_secs() >= IDLE_SECS {
                if let Err(e) = install(&app, true) {
                    set(&app, "error", None, Some(e));
                }
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

/// Поставить скачанную версию. На Windows установщик сам завершает процесс, на macOS пакет меняется на месте.
pub fn install(app: &AppHandle, restart: bool) -> Result<(), String> {
    let Some((update, bytes)) = app.state::<Updates>().ready.lock().unwrap().take() else { return Ok(()) };
    update.restart_after_install(restart).install(bytes).map_err(|e| e.to_string())?;
    if restart {
        app.restart();
    }
    Ok(())
}
