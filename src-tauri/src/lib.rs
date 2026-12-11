//! Voxly — диктовка из трея. Правый Alt: тап — слушаю без рук, ещё тап — вставляю; удержание — рация; Esc — отмена.
mod audio;
mod credential;
mod groq;
mod hook;
mod log;
mod text;
mod winutil;

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Wry};
use text::Category;

/// Короче этого нажатие — «тап»: запись продолжается без удержания.
const TAP_MS: u128 = 600;
/// Предел одной записи.
const MAX_SECS: u64 = 600;

// ---------------- данные ----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkey: String,
    pub language: String,
    /// Only read from older settings.json files; the key lives in Windows Credential Manager.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub groq_key: String,
    pub stt_model: String,
    pub llm_model: String,
    pub microphone: String,
    pub ai_cleanup: bool,
    pub autostart: bool,
    pub sounds: bool,
    /// Свои термины для распознавания (дополняют встроенный словарь).
    pub vocabulary: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "right_alt".into(),
            language: "auto".into(), // set "ru", "en", "de"… if short phrases are misdetected
            groq_key: String::new(),
            stt_model: "whisper-large-v3".into(), // more accurate than turbo outside English
            llm_model: "openai/gpt-oss-20b".into(),
            microphone: String::new(),
            ai_cleanup: true,
            autostart: true,
            sounds: true,
            vocabulary: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HistoryItem {
    pub id: u64,
    pub ts: i64,
    pub text: String,
    pub raw: String,
    pub app: String,
    pub duration_ms: u64,
    pub latency_ms: u64,
    pub status: String,
    pub error: String,
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum Phase {
    Idle,
    Recording,
    Processing,
}

struct Session {
    pressed: Instant,
    latched: bool,
    fg: winutil::Foreground,
}

struct Core {
    dir: PathBuf,
    settings: Mutex<Settings>,
    history: Mutex<Vec<HistoryItem>>,
    phase: Mutex<Phase>,
    session: Mutex<Option<Session>>,
    recorder: audio::Recorder,
    http: reqwest::Client,
    mics: Mutex<Vec<(String, CheckMenuItem<Wry>)>>,
    /// Пункты меню с галочкой (язык, горячая клавиша): id → пункт.
    ui: Mutex<Vec<(String, CheckMenuItem<Wry>)>>,
    title: Mutex<Option<MenuItem<Wry>>>,
    /// Растёт при отмене обработки: `process` бросает запрос, если число изменилось.
    cancel: AtomicU64,
}

type CoreRef = Arc<Core>;

impl Core {
    fn load<T: for<'a> Deserialize<'a> + Default>(dir: &PathBuf, name: &str) -> T {
        std::fs::read_to_string(dir.join(name))
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }
    fn save<T: Serialize>(&self, name: &str, v: &T) {
        let _ = std::fs::create_dir_all(&self.dir);
        let tmp = self.dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap()).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join(name));
        }
    }
    fn key(&self) -> String {
        let mut k = self.settings.lock().unwrap().groq_key.trim().to_string();
        if k.is_empty() {
            k = credential::read(credential::TARGET).unwrap_or_default();
        }
        if k.is_empty() {
            std::env::var("GROQ_API_KEY").unwrap_or_default()
        } else {
            k
        }
    }
    fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings.lock().unwrap();
        f(&mut s);
        self.save("settings.json", &*s);
    }
    fn push_history(&self, item: HistoryItem) {
        let mut h = self.history.lock().unwrap();
        h.retain(|x| x.id != item.id);
        h.insert(0, item);
        h.truncate(30);
        self.save("history.json", &*h);
    }
    fn sounds(&self) -> bool {
        self.settings.lock().unwrap().sounds
    }
    /// Оставить галочку только на одном пункте группы (`lang:`, `hk:`).
    fn set_ui_checked(&self, prefix: &str, id: &str) {
        for (mid, item) in self.ui.lock().unwrap().iter() {
            if mid.starts_with(prefix) {
                let _ = item.set_checked(mid == id);
            }
        }
    }
}

// ---------------- плашка ----------------

/// Поколение состояния плашки: отложенное скрытие не трогает более новое состояние.
static OV_GEN: AtomicU64 = AtomicU64::new(0);

fn overlay_window(app: &AppHandle) -> Option<(tauri::WebviewWindow, isize)> {
    let w = app.get_webview_window("overlay")?;
    let h = w.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    Some((w, h))
}

fn overlay(app: &AppHandle, state: &str, msg: &str, sound: bool) {
    let gen = OV_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let _ = app.emit_to("overlay", "overlay-state", json!({"state": state, "msg": msg, "sound": sound}));
    let Some((w, hwnd)) = overlay_window(app) else { return };
    if state == "hidden" {
        // дать плашке доиграть исчезновение
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(220));
            if OV_GEN.load(Ordering::Relaxed) == gen {
                winutil::hide(hwnd);
            }
        });
        return;
    }
    // монитор, где сейчас курсор (ноутбук или внешний экран)
    let mon = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten());
    if let Some(m) = mon {
        let wa = m.work_area();
        let size = w.outer_size().unwrap_or_default();
        let x = wa.position.x + (wa.size.width as i32 - size.width as i32) / 2;
        let y = wa.position.y + wa.size.height as i32 - size.height as i32 - (8.0 * m.scale_factor()) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    winutil::show_noactivate(hwnd);
}

/// Показать и спрятать через `ms`.
fn flash(app: &AppHandle, state: &str, msg: &str, ms: u64, sound: bool) {
    overlay(app, state, msg, sound);
    let gen = OV_GEN.load(Ordering::Relaxed);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        if OV_GEN.load(Ordering::Relaxed) == gen {
            overlay(&app, "hidden", "", false);
        }
    });
}

fn flash_error(app: &AppHandle, msg: &str) {
    flash(app, "err", msg, 2800, false);
}

fn start_level_pump(app: AppHandle, core: CoreRef) {
    std::thread::spawn(move || {
        while *core.phase.lock().unwrap() == Phase::Recording {
            let lvl = f32::from_bits(audio::LEVEL.load(Ordering::Relaxed));
            let _ = app.emit_to("overlay", "overlay-level", lvl);
            std::thread::sleep(std::time::Duration::from_millis(33));
        }
    });
}

// ---------------- запись ----------------

fn begin(app: &AppHandle, core: &CoreRef) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Idle {
        return;
    }
    let key = core.key();
    if key.is_empty() {
        drop(phase);
        flash_error(app, "No Groq key — open the Voxly tray menu");
        return;
    }
    let fg = winutil::foreground();
    let mic = core.settings.lock().unwrap().microphone.clone();
    let t = Instant::now();
    if let Err(e) = core.recorder.start(if mic.is_empty() { None } else { Some(mic) }) {
        log::log(&format!("mic error: {e}"));
        drop(phase);
        flash_error(app, &format!("Microphone: {e}"));
        return;
    }
    log::log(&format!("mic open {} ms, app {}", t.elapsed().as_millis(), fg.exe));
    *phase = Phase::Recording;
    hook::ACTIVE.store(true, Ordering::Relaxed);
    hook::RECORDING.store(true, Ordering::Relaxed);
    hook::LATCHED.store(false, Ordering::Relaxed);
    *core.session.lock().unwrap() = Some(Session { pressed: Instant::now(), latched: false, fg });
    drop(phase);
    overlay(app, "rec", "", core.sounds());
    start_level_pump(app.clone(), core.clone());
    // TLS к Groq поднимаем, пока человек говорит
    let http = core.http.clone();
    tauri::async_runtime::spawn(async move { groq::warm(&http, &key).await });
}

fn latch(app: &AppHandle, core: &CoreRef) {
    if let Some(s) = core.session.lock().unwrap().as_mut() {
        s.latched = true;
    }
    hook::LATCHED.store(true, Ordering::Relaxed);
    overlay(app, "hands", "", false);
}

fn stop_recording(core: &CoreRef) -> (Option<audio::Recorded>, Option<Session>) {
    let rec = core.recorder.stop();
    hook::ACTIVE.store(false, Ordering::Relaxed);
    hook::RECORDING.store(false, Ordering::Relaxed);
    hook::LATCHED.store(false, Ordering::Relaxed);
    (rec, core.session.lock().unwrap().take())
}

fn cancel(app: &AppHandle, core: &CoreRef) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Recording {
        return;
    }
    let _ = stop_recording(core);
    *phase = Phase::Idle;
    drop(phase);
    overlay(app, "hidden", "", core.sounds());
}

/// Esc во время обработки: бросаем запрос к Groq, запись остаётся в last.wav.
fn cancel_processing(app: &AppHandle, core: &CoreRef) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Processing {
        return;
    }
    core.cancel.fetch_add(1, Ordering::Relaxed);
    *phase = Phase::Idle;
    hook::ACTIVE.store(false, Ordering::Relaxed);
    drop(phase);
    flash(app, "info", "Cancelled — kept for retry", 2000, false);
}

/// Завершить обработку. Если её уже отменили и началась новая запись — не трогаем.
fn end_processing(core: &Core) {
    let mut phase = core.phase.lock().unwrap();
    if *phase == Phase::Processing {
        *phase = Phase::Idle;
        hook::ACTIVE.store(false, Ordering::Relaxed);
    }
}

/// Ждём отмены, пока поколение не изменилось. `select!` бросает запрос к Groq.
async fn wait_cancel(core: &Core, gen: u64) {
    while core.cancel.load(Ordering::Relaxed) == gen {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn finish(app: &AppHandle, core: &CoreRef) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Recording {
        return;
    }
    let (rec, sess) = stop_recording(core);
    let (Some(rec), Some(sess)) = (rec, sess) else {
        *phase = Phase::Idle;
        drop(phase);
        overlay(app, "hidden", "", false);
        return;
    };
    log::log(&format!("finish: {} ms, peak {:.4}", rec.duration_ms, rec.peak_rms));
    if rec.duration_ms < 300 {
        *phase = Phase::Idle;
        drop(phase);
        overlay(app, "hidden", "", false);
        return;
    }
    if rec.peak_rms < 0.004 {
        *phase = Phase::Idle;
        drop(phase);
        flash_error(app, "Silence — the microphone hears nothing");
        return;
    }
    let wav = audio::to_wav(audio::trim_silence(&rec.samples, rec.peak_rms));
    // Запись остаётся на диске: ошибка сети или Esc во время обработки не теряют диктовку.
    let _ = std::fs::write(core.dir.join("last.wav"), &wav);
    drop(phase);
    start_process(app, core, wav, rec.duration_ms, sess.fg);
}

fn start_process(app: &AppHandle, core: &CoreRef, wav: Vec<u8>, duration_ms: u64, fg: winutil::Foreground) {
    let gen = {
        let mut phase = core.phase.lock().unwrap();
        if *phase != Phase::Idle {
            return;
        }
        *phase = Phase::Processing;
        // Поколение берём под замком: Esc после этой точки обязан отменить запрос.
        core.cancel.load(Ordering::Relaxed)
    };
    hook::ACTIVE.store(true, Ordering::Relaxed);
    overlay(app, "proc", "", core.sounds());
    let (app2, core2) = (app.clone(), core.clone());
    tauri::async_runtime::spawn(async move {
        process(&app2, &core2, wav, duration_ms, fg, gen).await;
    });
}

/// Whisper → (при необходимости) чистка → вставка в активное поле.
async fn process(app: &AppHandle, core: &CoreRef, wav: Vec<u8>, duration_ms: u64, fg: winutil::Foreground, gen: u64) {
    let t0 = Instant::now();
    let s = core.settings.lock().unwrap().clone();
    let key = core.key();
    let mut item = HistoryItem { id: chrono::Utc::now().timestamp_millis() as u64, ts: chrono::Local::now().timestamp_millis(), app: fg.exe.clone(), duration_ms, ..Default::default() };
    let vocab = if s.vocabulary.is_empty() { groq::VOCAB.to_string() } else { format!("{}, {}", s.vocabulary.join(", "), groq::VOCAB) };
    let fail = |item: &mut HistoryItem, e: String| {
        item.status = "error".into();
        item.error = e.clone();
        core.push_history(item.clone());
        end_processing(core);
        flash_error(app, &e);
    };

    let prompt = groq::stt_prompt(&vocab);
    // Повтор, чтобы запись не терялась: сеть моргнула — ещё раз; лимит — запасная модель (у неё свой лимит).
    let mut res = tokio::select! {
        r = groq::transcribe(&core.http, &key, wav.clone(), &s.language, &prompt, &s.stt_model) => r,
        _ = wait_cancel(core, gen) => return,
    };
    if let Err(e) = &res {
        let backup = if !e.starts_with("Groq rate limit") { s.stt_model.as_str() } else if s.stt_model == "whisper-large-v3" { "whisper-large-v3-turbo" } else { "whisper-large-v3" };
        if !e.starts_with("Invalid") {
            log::log(&format!("stt retry ({backup}) after: {e}"));
            res = tokio::select! {
                r = groq::transcribe(&core.http, &key, wav, &s.language, &prompt, backup) => r,
                _ = wait_cancel(core, gen) => return,
            };
        }
    }
    if core.cancel.load(Ordering::Relaxed) != gen {
        return;
    }
    let raw = match res {
        Ok(r) => r,
        Err(e) => return fail(&mut item, e),
    };
    let t_stt = t0.elapsed().as_millis();
    if text::is_hallucination(&raw) {
        end_processing(core);
        flash_error(app, "Didn't catch that — try again");
        return;
    }
    item.raw = raw.clone();

    let cat = text::category_for(&fg.exe, &fg.title);
    let style = match cat {
        Category::Chat => "casual",
        Category::Email => "formal",
        _ => "standard",
    };
    let llm = s.ai_cleanup && text::needs_cleanup(&raw);
    let out = if llm {
        let cleaned = tokio::select! {
            r = groq::cleanup(&core.http, &key, &s.llm_model, &raw, style, "", &vocab, &fg.exe) => Some(r),
            _ = wait_cancel(core, gen) => None,
        };
        match cleaned {
            None => return,
            Some(Ok(t)) if !t.is_empty() && text::cleanup_is_safe(&raw, &t) => t,
            Some(Ok(t)) => {
                log::log(&format!("cleanup rejected: {} -> {} words", text::count_words(&raw), text::count_words(&t)));
                text::tidy(&raw, cat)
            }
            Some(Err(_)) => text::tidy(&raw, cat),
        }
    } else {
        text::tidy(&raw, cat)
    };

    if core.cancel.load(Ordering::Relaxed) != gen {
        return;
    }
    let o = out.clone();
    let (expect, exe, elevated) = (fg.hwnd, fg.exe.clone(), fg.elevated);
    let pasted = tauri::async_runtime::spawn_blocking(move || {
        hook::wait_modifiers_released(800);
        winutil::paste_text(&o, expect, &exe, elevated)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    end_processing(core);
    match pasted {
        Ok(winutil::Paste::Done) => flash(app, "done", "", 650, false),
        Ok(winutil::Paste::NoTarget) => flash(app, "info", "Copied — press Ctrl+V to paste", 2200, false),
        Ok(winutil::Paste::WindowChanged) => flash(app, "info", "Another window is in focus — copied", 2800, false),
        Ok(winutil::Paste::Elevated) => flash(app, "info", "Admin window — copied, press Ctrl+V", 3000, false),
        Ok(winutil::Paste::Blocked) => flash(app, "info", "Paste blocked — copied, press Ctrl+V", 3000, false),
        Err(e) => flash_error(app, &format!("Clipboard: {e}")),
    }

    item.latency_ms = t0.elapsed().as_millis() as u64;
    item.text = out;
    item.status = "ok".into();
    log::log(&format!("done: stt {t_stt} ms, total {} ms, llm {llm}, {} words, app {}", item.latency_ms, text::count_words(&item.text), fg.exe));
    core.push_history(item);
}

// ---------------- клавиши ----------------

fn run_controller(app: AppHandle, core: CoreRef, rx: std::sync::mpsc::Receiver<hook::HotEvent>) {
    use hook::HotEvent::*;
    let (app2, core2) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        while let Ok(ev) = rx.recv() {
            let phase = *core.phase.lock().unwrap();
            let (latched, held_ms) = core.session.lock().unwrap().as_ref().map(|s| (s.latched, s.pressed.elapsed().as_millis())).unwrap_or((false, 0));
            match (ev, phase) {
                (Down, Phase::Idle) => begin(&app, &core),
                (Down, Phase::Recording) if latched => finish(&app, &core),
                (Up, Phase::Recording) if !latched => {
                    if held_ms < TAP_MS {
                        latch(&app, &core);
                    } else {
                        finish(&app, &core);
                    }
                }
                // AltGr+клавиша (@, €, {) — это набор символа, а не диктовка
                (OtherKey, Phase::Recording) if !latched => cancel(&app, &core),
                (Cancel, Phase::Recording) => cancel(&app, &core),
                (Cancel, Phase::Processing) => cancel_processing(&app, &core),
                (Enter, Phase::Recording) => finish(&app, &core),
                _ => {}
            }
        }
    });
    // предел длины записи
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let over = core2.session.lock().unwrap().as_ref().map(|s| s.pressed.elapsed().as_secs() >= MAX_SECS).unwrap_or(false);
        if over {
            finish(&app2, &core2);
        }
    });
}

// ---------------- трей ----------------

fn hotkey_label(s: &str) -> &'static str {
    match s {
        "right_ctrl" => "Right Ctrl",
        "ctrl_win" => "Ctrl + Win",
        _ => "Right Alt",
    }
}

fn build_tray(app: &tauri::App, core: &CoreRef) -> tauri::Result<()> {
    use tauri::tray::TrayIconBuilder;
    let s = core.settings.lock().unwrap().clone();
    let hk = hotkey_label(&s.hotkey);

    let title = MenuItem::with_id(app, "title", format!("Voxly · {hk}"), false, None::<&str>)?;
    let how = MenuItem::with_id(app, "how", "Press — speak — press again", false, None::<&str>)?;
    let copy = MenuItem::with_id(app, "copy", "Copy last text", true, None::<&str>)?;
    let retry = MenuItem::with_id(app, "retry", "Retry last recording", true, None::<&str>)?;
    let cleanup = CheckMenuItem::with_id(app, "cleanup", "AI cleanup", true, s.ai_cleanup, None::<&str>)?;
    let lang_items = [("lang:auto", "Auto"), ("lang:en", "English"), ("lang:ru", "Русский"), ("lang:de", "Deutsch")]
        .iter()
        .map(|(id, name)| {
            CheckMenuItem::with_id(app, *id, *name, true, s.language == id.trim_start_matches("lang:"), None::<&str>)
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let lang_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = lang_items.iter().map(|m| m as &dyn tauri::menu::IsMenuItem<Wry>).collect();
    let languages = Submenu::with_items(app, "Language", true, &lang_refs)?;
    let hk_items = [("hk:right_alt", "Right Alt"), ("hk:right_ctrl", "Right Ctrl"), ("hk:ctrl_win", "Ctrl + Win")]
        .iter()
        .map(|(id, name)| {
            CheckMenuItem::with_id(app, *id, *name, true, s.hotkey == id.trim_start_matches("hk:"), None::<&str>)
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let hk_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = hk_items.iter().map(|m| m as &dyn tauri::menu::IsMenuItem<Wry>).collect();
    let hotkeys = Submenu::with_items(app, "Hotkey", true, &hk_refs)?;
    let mut mic_items = vec![("".to_string(), CheckMenuItem::with_id(app, "mic:", "Default (Windows)", true, s.microphone.is_empty(), None::<&str>)?)];
    for (i, name) in audio::list_inputs().into_iter().enumerate() {
        let on = s.microphone == name;
        mic_items.push((name.clone(), CheckMenuItem::with_id(app, format!("mic:{i}"), &name, true, on, None::<&str>)?));
    }
    let mic_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = mic_items.iter().map(|(_, m)| m as &dyn tauri::menu::IsMenuItem<Wry>).collect();
    let mics = Submenu::with_items(app, "Microphone", true, &mic_refs)?;
    let sounds = CheckMenuItem::with_id(app, "sounds", "Start and stop sounds", true, s.sounds, None::<&str>)?;
    let auto = CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, winutil::autostart_enabled(), None::<&str>)?;
    let key = MenuItem::with_id(app, "key", if core.key().is_empty() { "Paste Groq key from clipboard" } else { "Replace Groq key from clipboard" }, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[&title, &how, &sep()?, &copy, &retry, &sep()?, &languages, &cleanup, &sep()?, &mics, &sounds, &auto, &hotkeys, &key, &sep()?, &quit],
    )?;
    *core.mics.lock().unwrap() = mic_items;
    *core.ui.lock().unwrap() = lang_items.iter().chain(hk_items.iter()).map(|m| (m.id().as_ref().to_string(), m.clone())).collect();
    *core.title.lock().unwrap() = Some(title.clone());

    let core = core.clone();
    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip(format!("Voxly — {hk}: press and speak"))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, e| {
            let id = e.id.as_ref();
            match id {
                "quit" => app.exit(0),
                "copy" => {
                    let last = core.history.lock().unwrap().iter().find(|x| x.status == "ok" && !x.text.is_empty()).map(|x| x.text.clone());
                    match last {
                        Some(t) => {
                            let _ = winutil::copy_text(&t);
                            flash(app, "info", "Copied", 1400, false);
                        }
                        None => flash(app, "info", "Nothing to copy yet", 1600, false),
                    }
                }
                "cleanup" => {
                    let on = !core.settings.lock().unwrap().ai_cleanup;
                    core.update_settings(|s| s.ai_cleanup = on);
                    flash(app, "info", if on { "AI cleanup: on" } else { "AI cleanup: off" }, 1400, false);
                }
                "retry" => match std::fs::read(core.dir.join("last.wav")) {
                    Ok(wav) => {
                        let duration_ms = (wav.len().saturating_sub(44) as u64 * 1000) / 32000;
                        // Меню только что закрылось: его окно не должно стать целью. Вставляем в текущий фокус.
                        let fg = winutil::Foreground { hwnd: 0, ..winutil::foreground() };
                        start_process(app, &core, wav, duration_ms, fg);
                    }
                    Err(_) => flash(app, "info", "No recording to retry yet", 1600, false),
                },
                _ if id.starts_with("lang:") => {
                    let lang = id.trim_start_matches("lang:").to_string();
                    core.update_settings(|s| s.language = lang);
                    core.set_ui_checked("lang:", id);
                    flash(app, "info", &format!("Language: {}", id.trim_start_matches("lang:")), 1400, false);
                }
                _ if id.starts_with("hk:") => {
                    let hk = id.trim_start_matches("hk:").to_string();
                    hook::MODE.store(hook::mode_from_str(&hk), Ordering::Relaxed);
                    core.update_settings(|s| s.hotkey = hk.clone());
                    core.set_ui_checked("hk:", id);
                    if let Some(t) = core.title.lock().unwrap().as_ref() {
                        let _ = t.set_text(format!("Voxly · {}", hotkey_label(&hk)));
                    }
                    flash(app, "info", &format!("Hotkey: {}", hotkey_label(&hk)), 1400, false);
                }
                "sounds" => core.update_settings(|s| s.sounds = !s.sounds),
                "autostart" => {
                    let on = !winutil::autostart_enabled();
                    if let Err(e) = winutil::set_autostart(on) {
                        flash_error(app, &format!("Autostart: {e}"));
                    }
                    core.update_settings(|s| s.autostart = on);
                }
                "key" => {
                    let clip = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                    let k = clip.trim().to_string();
                    if k.starts_with("gsk_") && k.len() > 30 && !k.contains(char::is_whitespace) {
                        match credential::write(credential::TARGET, &k) {
                            Ok(()) => {
                                core.update_settings(|s| s.groq_key.clear());
                                flash(app, "info", "Groq key saved", 1800, false);
                            }
                            Err(e) => flash_error(app, &format!("Could not save the key: {e}")),
                        }
                    } else {
                        flash_error(app, "No Groq key (gsk_…) in the clipboard");
                    }
                }
                _ if id.starts_with("mic:") => {
                    let mics = core.mics.lock().unwrap();
                    let chosen = mics.iter().find(|(_, m)| m.id().as_ref() == id).map(|(n, _)| n.clone()).unwrap_or_default();
                    for (n, m) in mics.iter() {
                        let _ = m.set_checked(*n == chosen);
                    }
                    drop(mics);
                    core.update_settings(|s| s.microphone = chosen);
                }
                _ => {}
            }
        })
        .build(app)?;
    Ok(())
}

// ---------------- запуск ----------------

/// Moves a plain-text key from settings.json into Credential Manager. On failure it stays where it was.
fn migrate_key(s: &mut Settings) {
    let k = s.groq_key.trim();
    if k.is_empty() {
        return;
    }
    match credential::write(credential::TARGET, k) {
        Ok(()) => s.groq_key.clear(),
        Err(e) => log::log(&format!("key migration: {e}")),
    }
}

/// Takes the key over from the settings.json of the pre-rename app. The field is removed from
/// that file only after the key is safely stored; without the old folder nothing happens.
fn import_old_key(old: &std::path::Path, target: &str) -> Result<(), String> {
    let Ok(text) = std::fs::read_to_string(old) else { return Ok(()) };
    let mut json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let key = json.get("groq_key").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
    if key.is_empty() {
        return Ok(());
    }
    credential::write(target, &key)?;
    if credential::read(target).as_deref() != Some(key.as_str()) {
        return Err("stored key does not match".into());
    }
    if let Some(o) = json.as_object_mut() {
        o.remove("groq_key");
    }
    let tmp = old.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&json).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, old).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            flash(app, "info", "Voxly is already running — see the tray", 2200, false);
        }))
        .setup(|app| {
            let dir = app.path().app_data_dir().expect("app data dir");
            let mut settings: Settings = Core::load(&dir, "settings.json");
            migrate_key(&mut settings);
            if settings.groq_key.is_empty() && credential::read(credential::TARGET).is_none() {
                let old = dir.with_file_name("com.vlad.voxly").join("settings.json");
                if let Err(e) = import_old_key(&old, credential::TARGET) {
                    log::log(&format!("old key import: {e}"));
                }
            }
            hook::MODE.store(hook::mode_from_str(&settings.hotkey), Ordering::Relaxed);
            if let Err(e) = winutil::set_autostart(settings.autostart) {
                log::log(&format!("autostart: {e}"));
            }
            let core: CoreRef = Arc::new(Core {
                history: Mutex::new(Core::load(&dir, "history.json")),
                settings: Mutex::new(settings),
                dir,
                phase: Mutex::new(Phase::Idle),
                session: Mutex::new(None),
                recorder: audio::Recorder::new(),
                http: groq::client(),
                mics: Mutex::new(vec![]),
                ui: Mutex::new(vec![]),
                title: Mutex::new(None),
                cancel: AtomicU64::new(0),
            });
            core.save("settings.json", &*core.settings.lock().unwrap());
            app.manage(core.clone());

            if let Some((w, hwnd)) = overlay_window(app.handle()) {
                let _ = w.set_ignore_cursor_events(true);
                winutil::make_noactivate(hwnd);
            }
            build_tray(app, &core)?;

            let (tx, rx) = std::sync::mpsc::channel();
            hook::start(tx);
            run_controller(app.handle().clone(), core.clone(), rx);

            // ручной запуск — коротко показать, что Voxly жив; при входе в Windows — молча
            if !std::env::args().any(|a| a == "--autostart") {
                let (app, core) = (app.handle().clone(), core.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(900));
                    let hk = hotkey_label(&core.settings.lock().unwrap().hotkey);
                    flash(&app, "info", &format!("Voxly is in the tray · {hk}"), 2400, false);
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn defaults() {
        let s = super::Settings::default();
        assert_eq!(s.hotkey, "right_alt");
        assert!(s.autostart && s.sounds && s.ai_cleanup);
        // старый settings.json с лишними полями читается
        let old: super::Settings = serde_json::from_str(r#"{"hotkey":"right_alt","groq_key":"gsk_x","commands_enabled":true}"#).unwrap();
        assert_eq!(old.groq_key, "gsk_x");
        assert!(old.autostart);
        // an empty key is never written back to disk
        assert!(!serde_json::to_string(&s).unwrap().contains("groq_key"));
    }
    #[test]
    fn old_key_import() {
        let dir = std::env::temp_dir().join("voxly-test-old-key");
        std::fs::create_dir_all(&dir).unwrap();
        let (old, target) = (dir.join("settings.json"), "voxly-test/old-key");
        // no old folder: nothing happens
        super::import_old_key(&dir.join("missing").join("settings.json"), target).unwrap();
        assert_eq!(crate::credential::read(target), None);
        // a failed store leaves the old file untouched
        let src = "\u{feff}{\"hotkey\":\"right_alt\",\"groq_key\":\"gsk_old\"}";
        std::fs::write(&old, src).unwrap();
        assert!(super::import_old_key(&old, "").is_err());
        assert_eq!(std::fs::read_to_string(&old).unwrap(), src);
        super::import_old_key(&old, target).unwrap();
        assert_eq!(crate::credential::read(target).as_deref(), Some("gsk_old"));
        let left = std::fs::read_to_string(&old).unwrap();
        assert!(!left.contains("groq_key") && left.contains("right_alt"));
        unsafe {
            let name: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
            windows_sys::Win32::Security::Credentials::CredDeleteW(name.as_ptr(), windows_sys::Win32::Security::Credentials::CRED_TYPE_GENERIC, 0);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod live {
    /// Весь путь диктовки на WAV-файлах: VOXLY_WAVS="a.wav;b.wav" cargo test --lib live_dictation -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_dictation() {
        let s = super::Settings { groq_key: std::env::var("GROQ_API_KEY").expect("GROQ_API_KEY"), ..Default::default() };
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let c = crate::groq::client();
            crate::groq::warm(&c, &s.groq_key).await;
            for f in std::env::var("VOXLY_WAVS").unwrap().split(';') {
                let mut r = hound::WavReader::open(f).unwrap();
                let spec = r.spec();
                let raw: Vec<f32> = r.samples::<i16>().map(|x| x.unwrap() as f32 / 32768.0).collect();
                let mono: Vec<f32> = raw.chunks(spec.channels as usize).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
                let samples = crate::audio::resample(&mono, spec.sample_rate, 16000);
                let peak = samples.chunks(320).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).fold(0f32, f32::max);
                let trimmed = crate::audio::trim_silence(&samples, peak);
                let wav = crate::audio::to_wav(trimmed);
                let t0 = std::time::Instant::now();
                let text = crate::groq::transcribe(&c, &s.groq_key, wav, "auto", &crate::groq::stt_prompt(crate::groq::VOCAB), &s.stt_model).await.unwrap();
                let t1 = t0.elapsed().as_millis();
                let llm = crate::text::needs_cleanup(&text);
                let out = if llm {
                    crate::groq::cleanup(&c, &s.groq_key, &s.llm_model, &text, "standard", "", crate::groq::VOCAB, "notepad.exe").await.unwrap()
                } else {
                    crate::text::tidy(&text, crate::text::Category::Other)
                };
                println!("{f}\n  audio {} -> {} ms | stt {t1} ms | total {} ms | llm {llm}\n  RAW: {text}\n  OUT: {out}", samples.len() / 16, trimmed.len() / 16, t0.elapsed().as_millis());
            }
        });
    }
}
