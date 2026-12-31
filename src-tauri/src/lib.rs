//! Voxly для Windows и macOS: диктовка в любое приложение.
//! Правый Alt: держать — рация, двойной тап — запись до следующего нажатия; RAlt+Space — без рук; Esc — отмена.
mod audio;
mod caret;
mod clip;
mod compose;
mod edits;
mod flac;
mod flow;
mod fuse;
mod groq;
mod history;
mod hook;
#[cfg(target_os = "macos")]
#[path = "mac/input.rs"]
mod input;
mod ipc;
mod keys;
mod lists;
mod learn;
mod local;
mod names;
mod log;
#[cfg(target_os = "macos")]
#[path = "mac/ffi.rs"]
mod mac;
mod quiet;
mod quota;
mod secret;
mod settings;
mod text;
mod updates;
#[cfg_attr(windows, path = "win/winutil.rs")]
#[cfg_attr(target_os = "macos", path = "mac/winutil.rs")]
mod winutil;

use flow::{flash, flash_error, overlay, Phase, Session};
use history::{HistoryItem, Stats};
use settings::Settings;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub struct Core {
    dir: PathBuf,
    settings: Mutex<Settings>,
    history: Mutex<Vec<HistoryItem>>,
    /// Последнее удалённое из истории: его ещё можно вернуть.
    trash: Mutex<Vec<HistoryItem>>,
    stats: Mutex<Stats>,
    phase: Mutex<Phase>,
    session: Mutex<Option<Session>>,
    recorder: audio::Recorder,
    local: local::Local,
    http: reqwest::Client,
    quota: quota::Quota,
    /// Ключ Groq в памяти; на диске он только в хранилище ключей системы.
    key: Mutex<String>,
    mics: Mutex<Vec<(String, CheckMenuItem<Wry>)>>,
    overlay_state: Mutex<String>,
    icons: Mutex<std::collections::HashMap<String, String>>,
    mic_test: AtomicBool,
    /// Диктовки в обработке и очередь вставки: тексты появляются в том порядке, в каком их сказали.
    jobs: AtomicUsize,
    turn_last: AtomicU64,
    turns: Mutex<(u64, BTreeSet<u64>)>,
}

type CoreRef = Arc<Core>;

impl Core {
    fn new(dir: PathBuf, settings: Settings, history: Vec<HistoryItem>, stats: Stats, key: String) -> Core {
        Core {
            settings: Mutex::new(settings),
            history: Mutex::new(history),
            trash: Mutex::new(vec![]),
            stats: Mutex::new(stats),
            phase: Mutex::new(Phase::Idle),
            session: Mutex::new(None),
            recorder: audio::Recorder::new(),
            local: local::Local::new(&dir),
            http: groq::client(),
            quota: quota::Quota::load(&dir),
            key: Mutex::new(key),
            mics: Mutex::new(vec![]),
            overlay_state: Mutex::new("hidden".into()),
            icons: Mutex::new(Default::default()),
            mic_test: AtomicBool::new(false),
            jobs: AtomicUsize::new(0),
            turn_last: AtomicU64::new(0),
            turns: Mutex::new((0, BTreeSet::new())),
            dir,
        }
    }
    fn load<T: serde::de::DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
        let Ok(s) = std::fs::read_to_string(dir.join(name)) else { return T::default() };
        serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|e| {
            // повреждённый файл не затираем: копия остаётся рядом
            log::log(&format!("{name}: {e}"));
            let _ = std::fs::copy(dir.join(name), dir.join(format!("{name}.broken")));
            T::default()
        })
    }
    fn save<T: serde::Serialize>(&self, name: &str, v: &T) {
        let tmp = self.dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap()).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join(name));
        }
    }
    fn key(&self) -> String {
        let k = self.key.lock().unwrap().clone();
        if k.is_empty() {
            std::env::var("GROQ_API_KEY").unwrap_or_default()
        } else {
            k
        }
    }
    fn set_key(&self, key: String) {
        *self.key.lock().unwrap() = key;
    }
    fn s(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings.lock().unwrap();
        f(&mut s);
        self.save("settings.json", &*s);
    }
    fn recording(&self) -> bool {
        *self.phase.lock().unwrap() == Phase::Recording
    }
    fn item(&self, id: u64) -> Result<HistoryItem, String> {
        self.history.lock().unwrap().iter().find(|i| i.id == id).cloned().ok_or("This entry is no longer in the history".into())
    }
    fn update_item(&self, item: HistoryItem) {
        let mut h = self.history.lock().unwrap();
        if let Some(x) = h.iter_mut().find(|x| x.id == item.id) {
            *x = item;
        }
        self.save("history.json", &*h);
    }
    fn push_history(&self, item: HistoryItem) {
        let s = self.s();
        if item.status == "ok" {
            let mut st = self.stats.lock().unwrap();
            st.add(item.words, item.duration_ms);
            self.save("stats.json", &*st);
        }
        if !s.store_history {
            return;
        }
        let mut h = self.history.lock().unwrap();
        match h.iter_mut().find(|x| x.id == item.id) {
            Some(x) => *x = item,
            None => h.insert(0, item),
        }
        let gone = history::prune(&mut h, s.retention_days, chrono::Local::now().timestamp_millis());
        h.truncate(5000);
        self.save("history.json", &*h);
        drop(h);
        for id in gone {
            let _ = std::fs::remove_file(self.dir.join("audio").join(format!("{id}.wav")));
        }
    }
    fn empty_trash(&self) {
        for i in std::mem::take(&mut *self.trash.lock().unwrap()) {
            let _ = std::fs::remove_file(self.dir.join("audio").join(format!("{}.wav", i.id)));
        }
    }
    fn last_text(&self) -> Option<String> {
        self.history.lock().unwrap().iter().find(|x| x.status == "ok" && !x.text.is_empty()).map(|x| x.text.clone())
    }

    /// Ждать, пока вставятся прошлые диктовки и человек отпустит клавишу следующей (с зажатым Alt вставка не сработает).
    async fn wait_turn(&self, turn: u64) {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(180) {
            let first = self.turns.lock().unwrap().0 >= turn;
            let holding = self.recording() && !self.session.lock().unwrap().as_ref().is_some_and(|s| s.latched());
            if first && !holding {
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }
    fn pass_turn(&self, turn: u64) {
        let mut t = self.turns.lock().unwrap();
        t.1.insert(turn);
        while t.1.contains(&t.0) {
            let now = t.0;
            t.1.remove(&now);
            t.0 += 1;
        }
    }
}

// ---------------- трей ----------------

fn build_tray(app: &tauri::App, core: &CoreRef) -> tauri::Result<()> {
    use tauri::tray::TrayIconBuilder;
    let s = core.s();
    let open = MenuItem::with_id(app, "open", "Open Voxly", true, None::<&str>)?;
    let copy = MenuItem::with_id(app, "copy", "Copy last text", true, None::<&str>)?;
    let mut mics = vec![(String::new(), CheckMenuItem::with_id(app, "mic:", "System default", true, s.microphone.is_empty(), None::<&str>)?)];
    for (i, name) in audio::list_inputs().into_iter().enumerate() {
        let item = CheckMenuItem::with_id(app, format!("mic:{i}"), &name, true, s.microphone == name, None::<&str>)?;
        mics.push((name, item));
    }
    let refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = mics.iter().map(|(_, m)| m as &dyn tauri::menu::IsMenuItem<Wry>).collect();
    let mic_menu = Submenu::with_items(app, "Microphone", true, &refs)?;
    let update = MenuItem::with_id(app, "update", "Up to date", false, None::<&str>)?;
    app.manage(TrayUpdate(update.clone()));
    let quit = MenuItem::with_id(app, "quit", "Quit Voxly", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&open, &copy, &mic_menu, &sep()?, &update, &quit])?;
    *core.mics.lock().unwrap() = mics;

    let core = core.clone();
    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip(format!("Voxly: hold {} and speak", hook::label(&s.hotkeys.dictate)))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, e| match e.id.as_ref() {
            "quit" => app.exit(0),
            "open" => open_main(app),
            "update" => {
                if let Err(e) = updates::install(app, true) {
                    flash_error(app, &core, &e);
                }
            }
            "copy" => match core.last_text() {
                Some(t) => {
                    let _ = clip::copy_text(&t);
                    flash(app, &core, "info", "Copied", 1400);
                }
                None => flash(app, &core, "info", "Nothing to copy yet", 1600),
            },
            id if id.starts_with("mic:") => {
                let mics = core.mics.lock().unwrap();
                let chosen = mics.iter().find(|(_, m)| m.id().as_ref() == id).map(|(n, _)| n.clone()).unwrap_or_default();
                for (n, m) in mics.iter() {
                    let _ = m.set_checked(*n == chosen);
                }
                drop(mics);
                core.update_settings(|s| s.microphone = chosen);
                let _ = app.emit("settings-changed", ());
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// Пункт меню «Restart to update», активен после загрузки новой версии.
struct TrayUpdate(MenuItem<Wry>);

fn tray_update(app: &AppHandle, version: &str) {
    if let Some(t) = app.try_state::<TrayUpdate>() {
        let _ = t.0.set_text(format!("Restart to update to {version}"));
        let _ = t.0.set_enabled(true);
    }
}

/// macOS: значок в Dock есть, только пока открыто главное окно.
fn dock(app: &AppHandle, on: bool) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(if on { tauri::ActivationPolicy::Regular } else { tauri::ActivationPolicy::Accessory });
    #[cfg(not(target_os = "macos"))]
    let _ = (app, on);
}

/// Запасная папка браузера: обычную может держать процесс, оставшийся от аварийно закрытого Voxly.
static SPARE_DIR: AtomicBool = AtomicBool::new(false);

/// Окно по описанию из tauri.conf.json.
fn window<'a>(app: &'a AppHandle, label: &str) -> tauri::Result<tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>> {
    let conf = app.config().app.windows.iter().find(|w| w.label == label).cloned().ok_or(tauri::Error::WindowNotFound)?;
    // родные кнопки окна вместо нарисованных
    #[cfg(target_os = "macos")]
    let conf = if label == "main" { tauri::utils::config::WindowConfig { decorations: true, title_bar_style: tauri::TitleBarStyle::Overlay, title: String::new(), ..conf } } else { conf };
    let b = tauri::WebviewWindowBuilder::from_config(app, &conf)?;
    Ok(if SPARE_DIR.load(Ordering::Relaxed) { b.data_directory(app.path().app_local_data_dir()?.join("webview-spare")) } else { b })
}

/// Плашка. После сбоя или обновления прежний процесс браузера ещё занимает свою папку: ждём его, потом берём запасную.
fn open_overlay(app: &AppHandle) -> tauri::Result<()> {
    for left in (0..=8).rev() {
        SPARE_DIR.store(left == 0, Ordering::Relaxed);
        match window(app, "overlay").and_then(|b| b.build()) {
            Ok(_) => return Ok(()),
            Err(e) if left == 0 => return Err(e),
            Err(e) => log::log(&format!("overlay: {e}, trying again")),
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    Ok(())
}

/// Главное окно создаём, когда его открывают, и убираем совсем, когда закрывают: в фоне остаётся одна плашка.
fn open_main(app: &AppHandle) {
    static ONE: Mutex<()> = Mutex::new(());
    let app = app.clone();
    // отдельный поток: из обработчика событий Windows создавать окно нельзя, он зависает
    std::thread::spawn(move || {
        let _one = ONE.lock();
        dock(&app, true);
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
            return;
        }
        let made = window(&app, "main").and_then(|b| {
            b.on_page_load(|w, p| {
                if p.event() == tauri::webview::PageLoadEvent::Finished {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            })
            .build()
        });
        if let Err(e) = made {
            log::log(&format!("main window: {e}"));
        }
    });
}

// ---------------- запуск ----------------

/// Настройки с диска. Файл прежней версии остаётся рядом, чтобы к ней можно было вернуться.
fn load_settings(dir: &Path) -> (Settings, Option<String>) {
    let mut s: Settings = Core::load(dir, "settings.json");
    let old = s.version;
    let key = s.migrate();
    if old < settings::VERSION && dir.join("settings.json").exists() && key.is_none() {
        let _ = std::fs::copy(dir.join("settings.json"), dir.join(format!("settings.v{old}.json")));
    }
    if key.is_some() {
        s.onboarded = true; // перенос с 0.1 — знакомство не нужно
    }
    (s, key)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Иначе tao подписывает процесс на raw input, пока окно Voxly активно, и Windows перестаёт звать наш перехват клавиш:
        // в своём окне не работали ни диктовка, ни запись сочетания в настройках.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| open_main(app)))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![ipc::call])
        .on_window_event(|w, e| {
            if w.label() == "main" && matches!(e, tauri::WindowEvent::Destroyed) {
                dock(w.app_handle(), false);
            }
        })
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let dir = app.path().app_data_dir().expect("app data dir");
            log::init(dir.clone());
            winutil::stay_quick();
            quiet::init(&dir);
            log::log(&format!("start {}", env!("CARGO_PKG_VERSION")));
            let (settings, old_key) = load_settings(&dir);
            let mut key = secret::read().unwrap_or_default();
            if let (true, Some(k)) = (key.is_empty(), old_key) {
                // ключ из settings.json 0.1 переносим в хранилище системы и стираем с диска
                if let Err(e) = secret::write(&k) {
                    log::log(&format!("groq key stays in memory only: {e}"));
                }
                key = k.trim().to_string();
            }
            if let Err(e) = winutil::set_autostart(settings.autostart) {
                log::log(&format!("autostart: {e}"));
            }
            let mut stats: Stats = Core::load(&dir, "stats.json");
            stats.migrate();
            let mut hist: Vec<HistoryItem> = Core::load(&dir, "history.json");
            for h in hist.iter_mut() {
                if h.kind.is_empty() {
                    h.kind = "dictation".into();
                }
                if h.words == 0 {
                    h.words = text::count_words(&h.text);
                }
            }
            let core: CoreRef = Arc::new(Core::new(dir, settings, hist, stats, key));
            core.save("settings.json", &*core.settings.lock().unwrap());
            app.manage(core.clone());

            open_overlay(app.handle())?;
            if let Some((w, hwnd)) = flow::win_hwnd(app.handle(), "overlay") {
                let _ = w.set_ignore_cursor_events(true);
                winutil::make_noactivate(hwnd);
            }
            build_tray(app, &core)?;
            flow::apply_settings(&core);

            let (tx, rx) = std::sync::mpsc::channel();
            hook::start(tx);
            flow::run_controller(app.handle().clone(), core.clone(), rx);
            flow::start_idle_watch(app.handle().clone(), core.clone());
            let (core2, app2) = (core.clone(), app.handle().clone());
            updates::start(app.handle(), move || {
                let quiet = !core2.recording() && core2.jobs.load(Ordering::Relaxed) == 0;
                quiet && !app2.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false)
            });

            let app = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(900));
                overlay(&app, &core, "hidden", "", false);
                // открыли сами — показываем окно; запустилась вместе с системой — молча ждём клавишу
                if !core.s().onboarded || (core.key().is_empty() && !core.local.installed()) || !std::env::args().any(|a| a == "--autostart") {
                    open_main(&app);
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, ev| match ev {
            tauri::RunEvent::Exit => {
                quiet::restore();
                if let Some(core) = app.try_state::<CoreRef>() {
                    core.empty_trash();
                }
                if let Err(e) = updates::install(app, false) {
                    log::log(&format!("update: {e}"));
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => open_main(app),
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_stay_next_to_new_ones() {
        let dir = std::env::temp_dir().join(format!("voxly-core-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), r#"{"version":4,"theme":"light","agent":{"model":"x"}}"#).unwrap();
        let (s, key) = load_settings(&dir);
        assert!(s.theme == "light" && key.is_none());
        assert!(std::fs::read_to_string(dir.join("settings.v4.json")).unwrap().contains("agent"));
        std::fs::write(dir.join("history.json"), "[{broken").unwrap();
        assert!(Core::load::<Vec<HistoryItem>>(&dir, "history.json").is_empty());
        assert!(dir.join("history.json.broken").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
