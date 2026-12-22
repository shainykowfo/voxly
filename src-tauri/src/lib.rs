//! Voxly 0.3 для Windows и macOS — диктовка, правка выделенного голосом, агент с глазами (UI Automation, AX API) и браузером (CDP), провайдеры моделей.
//! Правый Alt: держать — рация, двойной тап — запись до следующего нажатия; RAlt+Space — без рук; Esc — отмена.
mod agent;
mod apps;
mod audio;
mod cdp;
mod clip;
mod codex;
mod ext;
mod groq;
mod history;
mod hook;
#[cfg_attr(windows, path = "win/input.rs")]
#[cfg_attr(target_os = "macos", path = "mac/input.rs")]
mod input;
mod keys;
mod llm;
mod log;
#[cfg(target_os = "macos")]
#[path = "mac/ffi.rs"]
mod mac;
mod mcp;
mod screen;
mod secret;
mod settings;
mod sys;
mod text;
mod uia;
mod updates;
mod web;
#[cfg_attr(windows, path = "win/winutil.rs")]
#[cfg_attr(target_os = "macos", path = "mac/winutil.rs")]
mod winutil;

use history::{HistoryItem, Stats};
use hook::{Action, HotEvent};
use serde_json::{json, Value};
use settings::Settings;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Wry};

/// Предел одной записи (10 минут без рук).
const MAX_SECS: u64 = 600;

// ---------------- состояние ----------------

#[derive(PartialEq, Clone, Copy, Debug)]
enum Phase {
    Idle,
    Recording,
    Processing,
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum Kind {
    Dictate,
    Command,
    Agent,
}

struct Session {
    id: u64,
    kind: Kind,
    pressed: Instant,
    latched: bool,
    /// Первый короткий тап — ждём второй (двойной тап = без рук).
    tap_pending: bool,
    fg: winutil::Foreground,
}

/// Окно команды: ответ на вопрос (без выделения), ждёт Enter — вставить.
#[derive(Default)]
struct CmdState {
    open: bool,
    question: String,
    answer: String,
    target: winutil::Foreground,
    busy: bool,
}

pub struct Core {
    dir: PathBuf,
    settings: Mutex<Settings>,
    history: Mutex<Vec<HistoryItem>>,
    stats: Mutex<Stats>,
    phase: Mutex<Phase>,
    session: Mutex<Option<Session>>,
    recorder: audio::Recorder,
    http: reqwest::Client,
    /// Ключи провайдеров: provider → key (в памяти; на диске только Credential Manager).
    keys: Mutex<std::collections::HashMap<String, String>>,
    cmd: Mutex<CmdState>,
    mics: Mutex<Vec<(String, CheckMenuItem<Wry>)>>,
    overlay_state: Mutex<String>,
    icons: Mutex<std::collections::HashMap<String, String>>,
    mic_test: std::sync::atomic::AtomicBool,
    tasks: Mutex<Vec<agent::Task>>,
    confirm_tx: Mutex<Option<std::sync::mpsc::Sender<bool>>>,
    reminders: Mutex<Vec<Reminder>>,
    agent_busy: std::sync::atomic::AtomicBool,
    palette_prev: Mutex<winutil::Foreground>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
#[serde(default)]
struct Reminder {
    at: i64,
    text: String,
}

type CoreRef = Arc<Core>;
static SESSION_ID: AtomicU64 = AtomicU64::new(1);

impl Core {
    fn load<T: for<'a> serde::Deserialize<'a> + Default>(dir: &PathBuf, name: &str) -> T {
        std::fs::read_to_string(dir.join(name)).ok().and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()).unwrap_or_default()
    }
    fn save<T: serde::Serialize>(&self, name: &str, v: &T) {
        let _ = std::fs::create_dir_all(&self.dir);
        let tmp = self.dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, serde_json::to_vec_pretty(v).unwrap()).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join(name));
        }
    }
    /// Ключ выбранного провайдера (для Groq — запасной env GROQ_API_KEY). Ollama — пусто.
    fn key_of(&self, provider: &str) -> String {
        let p = llm::norm(provider);
        let k = self.keys.lock().unwrap().get(&p).cloned().unwrap_or_default();
        if k.is_empty() && p == "groq" {
            std::env::var("GROQ_API_KEY").unwrap_or_default()
        } else {
            k
        }
    }
    /// Ключ Groq: диктовка, команды и расширения всегда на Groq Whisper.
    fn key(&self) -> String {
        self.key_of("groq")
    }
    fn set_key(&self, provider: &str, key: String) {
        let p = llm::norm(provider);
        let mut m = self.keys.lock().unwrap();
        if key.is_empty() {
            m.remove(&p);
        } else {
            m.insert(p, key);
        }
    }
    fn has_key(&self, provider: &str) -> bool {
        let p = llm::norm(provider);
        p == "ollama" || p == "chatgpt" || !self.key_of(&p).is_empty()
    }
    fn s(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings.lock().unwrap();
        f(&mut s);
        self.save("settings.json", &*s);
    }
    fn push_history(&self, item: HistoryItem) {
        let s = self.s();
        if item.status == "ok" {
            let mut st = self.stats.lock().unwrap();
            if item.kind == "dictation" || item.kind == "snippet" {
                st.add(item.words, item.duration_ms);
            }
            self.save("stats.json", &*st);
        }
        if !s.store_history {
            return;
        }
        let mut h = self.history.lock().unwrap();
        h.retain(|x| x.id != item.id);
        h.insert(0, item);
        let gone = history::prune(&mut h, s.retention_days, chrono::Local::now().timestamp_millis());
        h.truncate(5000);
        self.save("history.json", &*h);
        drop(h);
        for id in gone {
            let _ = std::fs::remove_file(self.dir.join("audio").join(format!("{id}.wav")));
        }
    }
    fn last_text(&self) -> Option<String> {
        self.history.lock().unwrap().iter().find(|x| x.status == "ok" && !x.text.is_empty()).map(|x| x.text.clone())
    }
}

// ---------------- плашка ----------------

static OV_GEN: AtomicU64 = AtomicU64::new(0);
/// Время последнего Esc при работающем агенте (двойной Esc — стоп).
static LAST_ESC: AtomicU64 = AtomicU64::new(0);

fn win_hwnd(app: &AppHandle, label: &str) -> Option<(tauri::WebviewWindow, isize)> {
    let w = app.get_webview_window(label)?;
    #[cfg(windows)]
    let h = w.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(target_os = "macos")]
    let h = w.ns_window().map(|h| h as isize).unwrap_or(0);
    Some((w, h))
}

fn place_bottom(app: &AppHandle, w: &tauri::WebviewWindow, lift_px: f64) {
    let mon = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten());
    if let Some(m) = mon {
        let wa = m.work_area();
        let size = w.outer_size().unwrap_or_default();
        let x = wa.position.x + (wa.size.width as i32 - size.width as i32) / 2;
        let y = wa.position.y + wa.size.height as i32 - size.height as i32 - (lift_px * m.scale_factor()) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

fn pill_lift(core: &Core) -> f64 {
    match core.settings.lock().unwrap().pill_position.as_str() {
        "raised" => 72.0,
        "high" => 200.0,
        _ => 6.0,
    }
}

/// Состояния: hidden | idle | rec | hands | proc | done | err | info. mode: dictate | command | agent.
fn overlay(app: &AppHandle, core: &Core, state: &str, msg: &str, sound: bool, mode: &str) {
    let gen = OV_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let state = if state == "hidden" && core.settings.lock().unwrap().pill_idle { "idle" } else { state };
    *core.overlay_state.lock().unwrap() = state.to_string();
    let _ = app.emit_to("overlay", "overlay-state", json!({"state": state, "msg": msg, "sound": sound && core.settings.lock().unwrap().sounds, "mode": mode}));
    let Some((w, hwnd)) = win_hwnd(app, "overlay") else { return };
    if state == "hidden" || (state == "idle" && winutil::foreground_fullscreen()) {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(240));
            if OV_GEN.load(Ordering::Relaxed) == gen {
                winutil::hide(hwnd);
            }
        });
        return;
    }
    place_bottom(app, &w, pill_lift(core));
    winutil::show_noactivate(hwnd);
}

fn flash(app: &AppHandle, core: &CoreRef, state: &str, msg: &str, ms: u64) {
    overlay(app, core, state, msg, false, "dictate");
    let gen = OV_GEN.load(Ordering::Relaxed);
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        if OV_GEN.load(Ordering::Relaxed) == gen && *core.phase.lock().unwrap() == Phase::Idle {
            overlay(&app, &core, "hidden", "", false, "dictate");
        }
    });
}

fn flash_error(app: &AppHandle, core: &CoreRef, msg: &str) {
    flash(app, core, "err", msg, 3000);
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

/// Idle-плашку прячем, пока активное окно во весь экран (игра, видео).
fn start_idle_watch(app: AppHandle, core: CoreRef) {
    std::thread::spawn(move || {
        let mut was_full = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if core.overlay_state.lock().unwrap().as_str() != "idle" {
                continue;
            }
            let full = winutil::foreground_fullscreen();
            if full != was_full {
                was_full = full;
                if let Some((_, h)) = win_hwnd(&app, "overlay") {
                    if full {
                        winutil::hide(h);
                    } else {
                        overlay(&app, &core, "idle", "", false, "dictate");
                    }
                }
            }
        }
    });
}

fn mode_name(k: Kind) -> &'static str {
    match k {
        Kind::Dictate => "dictate",
        Kind::Command => "command",
        Kind::Agent => "agent",
    }
}

/// Esc/Enter перехватываем, только когда они нужны Voxly.
fn update_grabs(core: &Core) {
    let rec = *core.phase.lock().unwrap() == Phase::Recording;
    let (latched, kind) = core.session.lock().unwrap().as_ref().map(|s| (s.latched, s.kind)).unwrap_or((false, Kind::Dictate));
    let cmd = core.cmd.lock().unwrap();
    let cmd_ready = cmd.open && !cmd.busy && !cmd.answer.is_empty();
    hook::RECORDING.store(rec, Ordering::Relaxed);
    let confirm = core.confirm_tx.lock().unwrap().is_some();
    let picking = hook::PICKING.load(Ordering::Relaxed);
    let agent = core.agent_busy.load(Ordering::Relaxed);
    hook::ESC_GRAB.store(rec || cmd.open || confirm || picking || agent, Ordering::Relaxed);
    let enter_stop = rec && latched && (kind != Kind::Dictate || core.settings.lock().unwrap().enter_stops);
    hook::ENTER_GRAB.store(enter_stop || (!rec && cmd_ready) || confirm, Ordering::Relaxed);
}

// ---------------- запись ----------------

fn begin(app: &AppHandle, core: &CoreRef, kind: Kind) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Idle {
        return;
    }
    let key = core.key();
    if key.is_empty() {
        drop(phase);
        flash_error(app, core, "No Groq key — open Voxly from the tray");
        return;
    }
    let fg = winutil::foreground();
    let mic = core.settings.lock().unwrap().microphone.clone();
    let t = Instant::now();
    if let Err(e) = core.recorder.start(if mic.is_empty() { None } else { Some(mic) }) {
        log::log(&format!("mic error: {e}"));
        drop(phase);
        flash_error(app, core, &format!("Microphone: {e}"));
        return;
    }
    log::log(&format!("mic open {} ms, {:?}, app {}", t.elapsed().as_millis(), kind, fg.exe));
    *phase = Phase::Recording;
    *core.session.lock().unwrap() = Some(Session { id: SESSION_ID.fetch_add(1, Ordering::Relaxed), kind, pressed: Instant::now(), latched: false, tap_pending: false, fg });
    drop(phase);
    update_grabs(core);
    overlay(app, core, "rec", "", true, mode_name(kind));
    start_level_pump(app.clone(), core.clone());
    let http = core.http.clone();
    tauri::async_runtime::spawn(async move { groq::warm(&http, &key).await });
}

fn latch(app: &AppHandle, core: &CoreRef) {
    let kind = {
        let mut s = core.session.lock().unwrap();
        let Some(s) = s.as_mut() else { return };
        s.latched = true;
        s.tap_pending = false;
        s.kind
    };
    update_grabs(core);
    overlay(app, core, "hands", "", false, mode_name(kind));
}

fn stop_recording(core: &CoreRef) -> (Option<audio::Recorded>, Option<Session>) {
    let rec = core.recorder.stop();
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
    update_grabs(core);
    overlay(app, core, "hidden", "", true, "dictate");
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
        update_grabs(core);
        overlay(app, core, "hidden", "", false, "dictate");
        return;
    };
    log::log(&format!("finish: {} ms, peak {:.4}", rec.duration_ms, rec.peak_rms));
    let silent = rec.peak_rms < 0.004;
    if rec.duration_ms < 300 || silent {
        *phase = Phase::Idle;
        drop(phase);
        update_grabs(core);
        if silent && rec.duration_ms >= 300 {
            flash_error(app, core, "Silence — the microphone hears nothing");
        } else {
            overlay(app, core, "hidden", "", false, "dictate");
        }
        return;
    }
    *phase = Phase::Processing;
    drop(phase);
    update_grabs(core);
    overlay(app, core, "proc", "", true, mode_name(sess.kind));
    let samples = audio::trim_silence(&rec.samples, rec.peak_rms).to_vec();
    let wav = audio::to_wav(&samples);
    let (app2, core2) = (app.clone(), core.clone());
    let id = chrono::Utc::now().timestamp_millis() as u64;
    if core.settings.lock().unwrap().store_audio {
        let _ = std::fs::create_dir_all(core.dir.join("audio"));
        let _ = std::fs::write(core.dir.join("audio").join(format!("{id}.wav")), &wav);
    }
    tauri::async_runtime::spawn(async move {
        match sess.kind {
            Kind::Dictate => process_dictation(&app2, &core2, wav, rec.duration_ms, sess.fg, id).await,
            Kind::Command => process_command(&app2, &core2, wav, rec.duration_ms, sess.fg, id).await,
            Kind::Agent => process_agent(&app2, &core2, wav, rec.duration_ms, sess.fg, id).await,
        }
    });
}

fn set_idle(core: &Core) {
    *core.phase.lock().unwrap() = Phase::Idle;
    update_grabs(core);
}

/// Whisper с повтором (сеть — ещё раз; лимит — запасная модель) и поправкой языка: не из «моих» — повтор с ближайшим.
async fn transcribe_smart(core: &CoreRef, key: &str, wav: Vec<u8>, s: &Settings) -> Result<groq::Transcript, String> {
    let prompt = text::stt_prompt(&s.terms());
    let lang = s.language_lock.clone();
    let mut model = s.stt_model.clone();
    let mut res = groq::transcribe(&core.http, key, wav.clone(), &lang, &prompt, &model).await;
    if let Err(e) = &res {
        if !e.starts_with("Invalid") {
            if e.starts_with("Groq rate limit") {
                model = if s.stt_model == "whisper-large-v3" { "whisper-large-v3-turbo".into() } else { "whisper-large-v3".into() };
            }
            log::log(&format!("stt retry ({model}) after: {}", e.chars().take(160).collect::<String>()));
            res = groq::transcribe(&core.http, key, wav.clone(), &lang, &prompt, &model).await;
        }
    }
    let tr = res?;
    if lang.is_empty() {
        if let Some(fix) = groq::nearest_allowed(&tr.lang, &tr.text, &s.languages) {
            log::log(&format!("lang {} not in {:?} — retry as {fix}", tr.lang, s.languages));
            if let Ok(t2) = groq::transcribe(&core.http, key, wav, &fix, &prompt, &model).await {
                return Ok(groq::Transcript { text: t2.text, lang: fix });
            }
        }
    }
    Ok(tr)
}

/// Вставка в окно, где начали запись (если фокус ушёл), с ожиданием отпускания модификаторов.
async fn paste_into(fg: &winutil::Foreground, text: &str, keep: bool, to_start: bool) -> Result<bool, String> {
    let (fg, text) = (fg.clone(), text.to_string());
    tauri::async_runtime::spawn_blocking(move || {
        hook::wait_modifiers_released(800);
        let cur = winutil::foreground();
        if to_start && fg.hwnd != 0 && cur.hwnd != fg.hwnd && winutil::window_alive(fg.hwnd) && !cur.exe.eq_ignore_ascii_case("voxly.exe") {
            sys::focus(fg.hwnd);
        }
        winutil::paste(&text, keep)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn base_item(kind: &str, fg: &winutil::Foreground, duration_ms: u64, id: u64) -> HistoryItem {
    HistoryItem {
        id,
        ts: chrono::Local::now().timestamp_millis(),
        kind: kind.into(),
        app: fg.exe.clone(),
        app_path: fg.path.clone(),
        title: fg.title.chars().take(120).collect(),
        duration_ms,
        ..Default::default()
    }
}

fn fail(app: &AppHandle, core: &CoreRef, mut item: HistoryItem, e: String) {
    item.status = "error".into();
    item.error = e.clone();
    item.audio = core.dir.join("audio").join(format!("{}.wav", item.id)).exists();
    core.push_history(item);
    set_idle(core);
    let _ = app.emit("history-changed", ());
    flash_error(app, core, &e);
}

/// Whisper → (сниппет | полировка по стилю приложения | сырой текст) → словарь → вставка.
async fn process_dictation(app: &AppHandle, core: &CoreRef, wav: Vec<u8>, duration_ms: u64, fg: winutil::Foreground, id: u64) {
    let t0 = Instant::now();
    let s = core.s();
    let key = core.key();
    let mut item = base_item("dictation", &fg, duration_ms, id);
    let tr = match transcribe_smart(core, &key, wav, &s).await {
        Ok(t) => t,
        Err(e) => return fail(app, core, item, e),
    };
    let t_stt = t0.elapsed().as_millis();
    let raw = tr.text.clone();
    if text::is_hallucination(&raw) {
        set_idle(core);
        flash_error(app, core, "Didn't catch that — try again");
        return;
    }
    item.raw = raw.clone();
    item.lang = tr.lang.clone();

    // «Voxly, …» в начале — задача агенту
    if let Some(cmd) = text::wake_command(&raw) {
        if !cmd.trim().is_empty() {
            set_idle(core);
            run_agent_task(app, core, cmd, fg, id, duration_ms).await;
            return;
        }
    }

    // голосовой сниппет — без LLM
    if let Some(sn) = text::match_snippet(&raw, &s.snippets) {
        let clip = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
        let out = text::expand_vars(&sn.text, &clip);
        let r = paste_into(&fg, &out, false, s.paste_to_start).await;
        set_idle(core);
        finish_flash(app, core, r);
        item.kind = "snippet".into();
        item.text = out;
        item.words = text::count_words(&raw);
        item.style = "snippet".into();
        item.status = "ok".into();
        item.latency_ms = t0.elapsed().as_millis() as u64;
        log::log(&format!("done: snippet, total {} ms", item.latency_ms));
        core.push_history(item);
        let _ = app.emit("history-changed", ());
        return;
    }

    let style = s.style_for(&fg.exe, &fg.title).clone();
    let chat = style.id == "chat";
    let llm = s.polish && style.polish && text::needs_cleanup(&raw);
    let mut out = if llm {
        let terms = s.terms().join(", ");
        match groq::polish(&core.http, &key, &s.llm_model, &raw, &style.prompt, &terms, &fg.exe).await {
            Ok(t) if !t.is_empty() && text::cleanup_is_safe(&raw, &t) => t,
            Ok(t) => {
                log::log(&format!("polish rejected: {} -> {} words", text::count_words(&raw), text::count_words(&t)));
                text::tidy(&raw, chat)
            }
            Err(e) => {
                log::log(&format!("polish error: {}", e.chars().take(160).collect::<String>()));
                text::tidy(&raw, chat)
            }
        }
    } else {
        text::tidy(&raw, chat)
    };
    out = text::apply_replacements(&out, &s.replacements());

    let r = paste_into(&fg, &out, s.keep_clipboard, s.paste_to_start).await;
    set_idle(core);
    finish_flash(app, core, r);

    item.latency_ms = t0.elapsed().as_millis() as u64;
    item.words = text::count_words(&out);
    item.text = out;
    item.style = style.id.clone();
    item.status = "ok".into();
    item.audio = s.store_audio;
    log::log(&format!("done: stt {t_stt} ms, total {} ms, llm {llm}, style {}, lang {}, {} words, app {}", item.latency_ms, style.id, item.lang, item.words, fg.exe));
    core.push_history(item);
    let _ = app.emit("history-changed", ());
}

fn finish_flash(app: &AppHandle, core: &CoreRef, r: Result<bool, String>) {
    match r {
        Ok(true) => flash(app, core, "done", "", 700),
        Ok(false) => flash(app, core, "info", "Copied — press Ctrl+V to paste", 2400),
        Err(e) => flash_error(app, core, &format!("Clipboard: {e}")),
    }
}

// ---------------- правка выделенного / вопрос (Command) ----------------

fn cmd_emit(app: &AppHandle, v: Value) {
    let _ = app.emit_to("command", "cmd", v);
}

fn cmd_show(app: &AppHandle) {
    if let Some((w, hwnd)) = win_hwnd(app, "command") {
        place_bottom(app, &w, 64.0);
        winutil::show_noactivate(hwnd);
    }
}

fn cmd_close(app: &AppHandle, core: &CoreRef) {
    {
        let mut c = core.cmd.lock().unwrap();
        *c = CmdState::default();
    }
    update_grabs(core);
    cmd_emit(app, json!({"type": "close"}));
    if let Some((_, hwnd)) = win_hwnd(app, "command") {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(180));
            winutil::hide(hwnd);
        });
    }
}

async fn process_command(app: &AppHandle, core: &CoreRef, wav: Vec<u8>, duration_ms: u64, fg: winutil::Foreground, id: u64) {
    let t0 = Instant::now();
    let s = core.s();
    let key = core.key();
    let mut item = base_item("command", &fg, duration_ms, id);
    let refine = {
        let c = core.cmd.lock().unwrap();
        if c.open && !c.answer.is_empty() {
            Some((c.answer.clone(), c.target.clone()))
        } else {
            None
        }
    };
    // выделение читаем, пока идёт распознавание
    let sel_task = if refine.is_none() { Some(tauri::async_runtime::spawn_blocking(winutil::capture_selection)) } else { None };
    let tr = match transcribe_smart(core, &key, wav, &s).await {
        Ok(t) => t,
        Err(e) => return fail(app, core, item, e),
    };
    let instruction = tr.text.trim().to_string();
    let selection = match sel_task {
        Some(t) => t.await.ok().flatten(),
        None => None,
    };
    if instruction.is_empty() || text::is_hallucination(&instruction) {
        set_idle(core);
        flash_error(app, core, "Didn't catch that — try again");
        return;
    }
    item.raw = instruction.clone();
    item.lang = tr.lang.clone();

    if let Some((prev, target)) = refine {
        // уточнение ответа в окне команды
        {
            let mut c = core.cmd.lock().unwrap();
            c.busy = true;
            c.question = instruction.clone();
        }
        update_grabs(core);
        cmd_emit(app, json!({"type": "busy", "question": instruction}));
        set_idle(core);
        overlay(app, core, "hidden", "", false, "command");
        match groq::edit(&core.http, &key, &s.edit_model, &instruction, &prev, &target.exe).await {
            Ok(ans) => cmd_answer(app, core, &instruction, &ans, target, &mut item, t0),
            Err(e) => {
                cmd_emit(app, json!({"type": "error", "text": e}));
                core.cmd.lock().unwrap().busy = false;
                update_grabs(core);
            }
        }
        return;
    }

    if let Some(sel) = selection {
        // правка выделенного: результат заменяет выделение
        match groq::edit(&core.http, &key, &s.edit_model, &instruction, &sel, &fg.exe).await {
            Ok(out) if !out.trim().is_empty() => {
                let r = paste_into(&fg, &out, s.keep_clipboard, s.paste_to_start).await;
                set_idle(core);
                finish_flash(app, core, r);
                item.text = out;
                item.words = text::count_words(&item.text);
                item.style = "edit".into();
                item.status = "ok".into();
                item.latency_ms = t0.elapsed().as_millis() as u64;
                log::log(&format!("done: edit selection {} chars, total {} ms, app {}", sel.chars().count(), item.latency_ms, fg.exe));
                core.push_history(item);
                let _ = app.emit("history-changed", ());
            }
            Ok(_) => {
                set_idle(core);
                flash_error(app, core, "The model returned nothing");
            }
            Err(e) => fail(app, core, item, e),
        }
        return;
    }

    // без выделения — вопрос: ответ в окне команды, Enter — вставить
    {
        let mut c = core.cmd.lock().unwrap();
        c.open = true;
        c.busy = true;
        c.question = instruction.clone();
        c.answer.clear();
        c.target = fg.clone();
    }
    set_idle(core);
    overlay(app, core, "hidden", "", false, "command");
    cmd_emit(app, json!({"type": "open", "question": instruction, "app": fg.exe}));
    cmd_show(app);
    match groq::answer(&core.http, &key, &s.edit_model, &instruction, &fg.exe).await {
        Ok(ans) => cmd_answer(app, core, &instruction, &ans, fg, &mut item, t0),
        Err(e) => {
            cmd_emit(app, json!({"type": "error", "text": e}));
            core.cmd.lock().unwrap().busy = false;
            update_grabs(core);
        }
    }
}

fn cmd_answer(app: &AppHandle, core: &CoreRef, question: &str, ans: &str, target: winutil::Foreground, item: &mut HistoryItem, t0: Instant) {
    {
        let mut c = core.cmd.lock().unwrap();
        c.busy = false;
        c.answer = ans.to_string();
        c.target = target;
        c.open = true;
    }
    update_grabs(core);
    cmd_emit(app, json!({"type": "answer", "question": question, "text": ans}));
    item.text = ans.to_string();
    item.words = text::count_words(question);
    item.style = "answer".into();
    item.status = "ok".into();
    item.latency_ms = t0.elapsed().as_millis() as u64;
    log::log(&format!("done: command answer, total {} ms", item.latency_ms));
    core.push_history(item.clone());
    let _ = app.emit("history-changed", ());
}

fn cmd_paste(app: &AppHandle, core: &CoreRef) {
    let (ans, target) = {
        let c = core.cmd.lock().unwrap();
        (c.answer.clone(), c.target.clone())
    };
    if ans.is_empty() {
        return;
    }
    cmd_close(app, core);
    let keep = core.settings.lock().unwrap().keep_clipboard;
    let (app, core) = (app.clone(), core.clone());
    tauri::async_runtime::spawn(async move {
        let r = paste_into(&target, &ans, keep, true).await;
        finish_flash(&app, &core, r);
    });
}

// ---------------- агент (этап 3) ----------------

async fn process_agent(app: &AppHandle, core: &CoreRef, wav: Vec<u8>, duration_ms: u64, fg: winutil::Foreground, id: u64) {
    let s = core.s();
    let key = core.key();
    let sel_task = tauri::async_runtime::spawn_blocking(winutil::capture_selection);
    let tr = match transcribe_smart(core, &key, wav, &s).await {
        Ok(t) => t,
        Err(e) => return fail(app, core, base_item("agent", &fg, duration_ms, id), e),
    };
    let selection = sel_task.await.ok().flatten();
    let prompt = tr.text.trim().to_string();
    set_idle(core);
    if prompt.is_empty() || text::is_hallucination(&prompt) {
        flash_error(app, core, "Didn't catch that — try again");
        return;
    }
    if let Some((name, mode)) = ext_intent(&prompt).filter(|(n, _)| ext_enabled(core, n)) {
        log::log(&format!("agent: extension {name} {mode} by voice"));
        if let Err(e) = ext_open(app, core, name, mode) {
            flash(app, core, "info", &e, 2400);
        } else if name != "keep_awake" && name != "color_picker" {
            overlay(app, core, "hidden", "", false, "agent");
        }
        return;
    }
    overlay(app, core, "hidden", "", false, "agent");
    start_agent(app, core, prompt, fg, selection, id, duration_ms).await;
}

async fn run_agent_task(app: &AppHandle, core: &CoreRef, prompt: String, fg: winutil::Foreground, id: u64, duration_ms: u64) {
    if let Some((name, mode)) = ext_intent(&prompt).filter(|(n, _)| ext_enabled(core, n)) {
        if let Err(e) = ext_open(app, core, name, mode) {
            flash(app, core, "info", &e, 2400);
        } else if name != "keep_awake" && name != "color_picker" {
            overlay(app, core, "hidden", "", false, "agent");
        }
        return;
    }
    overlay(app, core, "hidden", "", false, "agent");
    start_agent(app, core, prompt, fg, None, id, duration_ms).await;
}

fn tasks_show(app: &AppHandle) {
    if let Some((w, hwnd)) = win_hwnd(app, "tasks") {
        let mon = w.current_monitor().ok().flatten().or_else(|| w.primary_monitor().ok().flatten());
        if let Some(m) = mon {
            let wa = m.work_area();
            let size = w.outer_size().unwrap_or_default();
            let margin = (12.0 * m.scale_factor()) as i32;
            let _ = w.set_position(PhysicalPosition::new(wa.position.x + wa.size.width as i32 - size.width as i32 - margin, wa.position.y + margin));
        }
        winutil::show_noactivate(hwnd);
    }
}

/// Островок агента: компактная карточка над плашкой (шаг, подтверждение, ответ) вместо большой панели.
fn island_show(app: &AppHandle, _core: &Core) {
    if let Some((w, hwnd)) = win_hwnd(app, "island") {
        if !w.is_visible().unwrap_or(false) {
            place_top(app, &w);
        }
        winutil::show_noactivate(hwnd);
    }
}

/// Сверху по центру монитора, где курсор: не закрывает поля ввода чатов внизу и плашку диктовки.
fn place_top(app: &AppHandle, w: &tauri::WebviewWindow) {
    let mon = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten()).or_else(|| w.primary_monitor().ok().flatten());
    if let Some(m) = mon {
        let wa = m.work_area();
        let size = w.outer_size().unwrap_or_default();
        let _ = w.set_position(PhysicalPosition::new(wa.position.x + (wa.size.width as i32 - size.width as i32) / 2, wa.position.y + (4.0 * m.scale_factor()) as i32));
    }
}

fn island_hide(app: &AppHandle) {
    if let Some((_, hwnd)) = win_hwnd(app, "island") {
        winutil::hide(hwnd);
    }
}

/// Высота островка по содержимому; низ остаётся на месте.
fn island_fit(app: &AppHandle, _core: &Core, h: f64) {
    if let Some(w) = app.get_webview_window("island") {
        let h = h.clamp(60.0, 560.0);
        let _ = w.set_size(tauri::LogicalSize::new(480.0, h));
        // по центру своего монитора, верх на месте
        if let (Ok(Some(m)), Ok(pos), Ok(size)) = (w.current_monitor(), w.outer_position(), w.outer_size()) {
            let wa = m.work_area();
            let _ = w.set_position(PhysicalPosition::new(wa.position.x + (wa.size.width as i32 - size.width as i32) / 2, pos.y));
        }
    }
}

fn tasks_hide(app: &AppHandle) {
    if let Some((_, hwnd)) = win_hwnd(app, "tasks") {
        winutil::hide(hwnd);
    }
}

fn tasks_visible(app: &AppHandle) -> bool {
    app.get_webview_window("tasks").and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::log(&format!("notification: {e}"));
    }
}

fn save_tasks(core: &Core) {
    let t = core.tasks.lock().unwrap().clone();
    core.save("tasks.json", &t);
}

async fn start_agent(app: &AppHandle, core: &CoreRef, prompt: String, fg: winutil::Foreground, selection: Option<String>, id: u64, duration_ms: u64) {
    if core.agent_busy.swap(true, Ordering::Relaxed) {
        flash(app, core, "info", "Agent is busy — press Esc twice to stop it", 2200);
        island_show(app, core);
        return;
    }
    update_grabs(core);
    let s = core.s();
    let provider = llm::norm(&s.agent.provider);
    let model = if s.agent.model.trim().is_empty() { llm::default_model(&provider).to_string() } else { s.agent.model.trim().to_string() };
    let key = if provider == "ollama" { String::new() } else { core.key_of(&provider) };
    let task = agent::Task { id, ts: chrono::Local::now().timestamp_millis(), prompt: prompt.clone(), app: fg.exe.clone(), app_path: fg.path.clone(), status: "running".into(), ..Default::default() };
    let _ = app.emit_to("island", "agent-task", &task);
    let _ = app.emit_to("tasks", "agent-task", &task);
    island_show(app, core);
    let (a1, a2, c2) = (app.clone(), app.clone(), core.clone());
    let a3 = app.clone();
    let c3 = core.clone();
    let hooks = Arc::new(agent::Hooks {
        update: Box::new(move |t: &agent::Task| {
            let _ = a1.emit_to("tasks", "agent-task", t);
            let _ = a1.emit_to("island", "agent-task", t);
        }),
        confirm: Box::new(move |title: &str, detail: &str| {
            let (tx, rx) = std::sync::mpsc::channel();
            *c2.confirm_tx.lock().unwrap() = Some(tx);
            hook::ENTER_GRAB.store(true, Ordering::Relaxed);
            hook::ESC_GRAB.store(true, Ordering::Relaxed);
            island_show(&a2, &c2);
            let _ = a2.emit_to("tasks", "agent-confirm", json!({"title": title, "detail": detail}));
            let _ = a2.emit_to("island", "agent-confirm", json!({"title": title, "detail": detail}));
            rx
        }),
        remind: Box::new(move |at: i64, text: String| {
            let mut r = c3.reminders.lock().unwrap();
            r.push(Reminder { at, text });
            let v = r.clone();
            drop(r);
            c3.save("reminders.json", &v);
            let _ = a3.emit("reminders-changed", ());
        }),
        ext: {
            let (a4, c4) = (app.clone(), core.clone());
            Box::new(move |name: &str, mode: &str| ext_open(&a4, &c4, name, mode))
        },
    });
    let ctx = agent::Ctx { http: core.http.clone(), provider, model, key, settings: s, fg: fg.clone(), selection, hooks };
    log::log(&format!("agent task: {} chars, app {}", prompt.chars().count(), fg.exe));
    let done = agent::run(ctx, task).await;
    core.agent_busy.store(false, Ordering::Relaxed);
    *core.confirm_tx.lock().unwrap() = None;
    update_grabs(core);
    log::log(&format!("agent {}: {} steps, {} ms", done.status, done.steps.len(), done.ms));
    {
        let mut t = core.tasks.lock().unwrap();
        t.retain(|x| x.id != done.id);
        t.insert(0, done.clone());
        t.truncate(300);
    }
    save_tasks(core);
    let _ = app.emit("tasks-changed", ());
    let mut item = base_item("agent", &fg, duration_ms, id);
    item.raw = done.prompt.clone();
    item.text = done.answer.clone();
    item.words = text::count_words(&done.prompt);
    item.status = if done.status == "error" { "error".into() } else { "ok".into() };
    item.error = if done.status == "error" { done.answer.clone() } else { String::new() };
    item.latency_ms = done.ms;
    core.push_history(item);
    let _ = app.emit("history-changed", ());
    let _ = app.emit_to("island", "agent-task", &done);
    island_show(app, core);
    if done.ms > 45000 {
        let body: String = if done.answer.is_empty() { done.prompt.clone() } else { done.answer.clone() };
        notify(app, if done.status == "error" { "Voxly — task failed" } else { "Voxly — task done" }, &body.chars().take(200).collect::<String>());
    }
}

fn answer_confirm(core: &Core, ok: bool) -> bool {
    let tx = core.confirm_tx.lock().unwrap().take();
    let had = tx.is_some();
    if let Some(tx) = tx {
        let _ = tx.send(ok);
    }
    update_grabs(core);
    had
}

/// Напоминания: раз в 10 с, просроченные — уведомлением.
fn start_reminders(app: AppHandle, core: CoreRef) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(10));
        let now = chrono::Local::now().timestamp_millis();
        let due: Vec<Reminder> = {
            let mut r = core.reminders.lock().unwrap();
            let due: Vec<Reminder> = r.iter().filter(|x| x.at <= now).cloned().collect();
            if due.is_empty() {
                continue;
            }
            r.retain(|x| x.at > now);
            let v = r.clone();
            drop(r);
            core.save("reminders.json", &v);
            due
        };
        for d in due {
            notify(&app, "Voxly reminder", &d.text);
            flash(&app, &core, "info", &d.text, 6000);
        }
        let _ = app.emit("reminders-changed", ());
    });
}

// ---------------- расширения ----------------

fn ext_enabled(core: &Core, name: &str) -> bool {
    let e = core.settings.lock().unwrap().ext.clone();
    match name {
        "clipboard" => e.clipboard,
        "color_picker" | "color" => e.color,
        "keep_awake" | "awake" => e.awake,
        "processes" => e.processes,
        _ => false,
    }
}

fn palette_show(app: &AppHandle, core: &CoreRef, mode: &str) {
    let fg = winutil::foreground();
    if !fg.exe.eq_ignore_ascii_case("voxly.exe") {
        *core.palette_prev.lock().unwrap() = fg;
    }
    if let Some(w) = app.get_webview_window("palette") {
        let mon = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten()).or_else(|| w.primary_monitor().ok().flatten());
        if let Some(m) = mon {
            let wa = m.work_area();
            let size = w.outer_size().unwrap_or_default();
            let _ = w.set_position(PhysicalPosition::new(wa.position.x + (wa.size.width as i32 - size.width as i32) / 2, wa.position.y + (wa.size.height as i32 - size.height as i32) / 3));
        }
        let _ = app.emit_to("palette", "palette-mode", mode);
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn palette_hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("palette") {
        let _ = w.hide();
    }
}

fn start_pick(app: &AppHandle, core: &CoreRef) {
    palette_hide(app);
    hook::PICKING.store(true, Ordering::Relaxed);
    hook::ESC_GRAB.store(true, Ordering::Relaxed);
    flash(app, core, "info", "Click anywhere to pick a color · Esc cancels", 15000);
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(15));
        if hook::PICKING.swap(false, Ordering::Relaxed) {
            update_grabs(&core);
            overlay(&app, &core, "hidden", "", false, "dictate");
        }
    });
}

fn awake_label(mode: &str) -> &'static str {
    match mode {
        "hour" => "Keeping awake for 1 hour",
        "until18" => "Keeping awake until 18:00",
        "workdays" => "Keeping awake on weekdays 9–18",
        "forever" => "Keeping awake until you turn it off",
        _ => "Keep awake is off",
    }
}

/// Короткая голосовая команда расширению без LLM: «буфер обмена», «пипетка», «не спать до 18».
fn ext_intent(prompt: &str) -> Option<(&'static str, &'static str)> {
    let p = prompt.to_lowercase();
    let p = p.trim_matches(|c: char| !c.is_alphanumeric());
    if p.split_whitespace().count() > 6 {
        return None;
    }
    let has = |ws: &[&str]| ws.iter().any(|w| p.contains(w));
    if has(&["kill", "end ", "закрой", "убей", "beende"]) {
        return None;
    }
    if has(&["clipboard", "буфер", "zwischenablage"]) {
        return Some(("clipboard", ""));
    }
    if has(&["color picker", "pick a color", "pick color", "пипетк", "цвет с экрана", "farbpipette", "farbe aufnehmen"]) {
        return Some(("color_picker", ""));
    }
    if has(&["processes", "task manager", "процесс", "диспетчер задач", "prozesse"]) {
        return Some(("processes", ""));
    }
    if has(&["keep awake", "stay awake", "не спать", "не засыпа", "не усыпля", "wach bleiben", "wachhalten"]) {
        let mode = if has(&[" off", "stop", "выключ", "отключ", " aus", "хватит"]) {
            "off"
        } else if has(&["18", "six", "шест", "sechs"]) {
            "until18"
        } else if has(&["weekday", "work day", "будн", "рабоч", "werktag", "wochentag"]) {
            "workdays"
        } else {
            "hour"
        };
        return Some(("keep_awake", mode));
    }
    None
}

/// Открыть расширение по имени (горячая клавиша, голос, агент).
fn ext_open(app: &AppHandle, core: &CoreRef, name: &str, mode: &str) -> Result<String, String> {
    if !ext_enabled(core, name) {
        return Err(format!("The {} extension is off. Turn it on in Voxly → Extensions.", name.replace('_', " ")));
    }
    match name {
        "clipboard" => {
            palette_show(app, core, "clipboard");
            Ok("Clipboard history is open".into())
        }
        "processes" => {
            palette_show(app, core, "processes");
            Ok("Processes are open".into())
        }
        "color_picker" | "color" => {
            start_pick(app, core);
            Ok("Color picker started: the user clicks a pixel".into())
        }
        "keep_awake" | "awake" => {
            let m = if mode.is_empty() { "hour" } else { mode };
            let a = sys::set_awake(m);
            let msg = awake_label(&a.mode);
            flash(app, core, "info", msg, 2200);
            let _ = app.emit("awake-changed", ());
            Ok(msg.into())
        }
        _ => Err(format!("Unknown extension {name}")),
    }
}

// ---------------- клавиши ----------------

fn tap_ms(core: &Core) -> u128 {
    if core.settings.lock().unwrap().toggle_trigger == "single" {
        600
    } else {
        320
    }
}

/// Двойной тап: второе нажатие не пришло вовремя — одиночный тап ничего не делает.
fn arm_double_tap(app: &AppHandle, core: &CoreRef, sid: u64) {
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(330));
        let pending = core.session.lock().unwrap().as_ref().map(|s| s.id == sid && s.tap_pending).unwrap_or(false);
        if pending {
            cancel(&app, &core);
        }
    });
}

fn on_hot(app: &AppHandle, core: &CoreRef, ev: HotEvent) {
    let phase = *core.phase.lock().unwrap();
    let info = core.session.lock().unwrap().as_ref().map(|s| (s.id, s.kind, s.latched, s.tap_pending, s.pressed.elapsed().as_millis()));
    let kind_of = |a: Action| match a {
        Action::Command => Kind::Command,
        Action::Agent => Kind::Agent,
        _ => Kind::Dictate,
    };
    match ev {
        HotEvent::Down(a @ (Action::Dictate | Action::Command | Action::Agent)) => match (phase, info) {
            (Phase::Idle, _) => begin(app, core, kind_of(a)),
            (Phase::Recording, Some((_, k, latched, pending, _))) => {
                if pending && k == kind_of(a) {
                    latch(app, core); // второй тап — без рук
                } else if latched {
                    finish(app, core);
                }
            }
            _ => {}
        },
        HotEvent::Up(a @ (Action::Dictate | Action::Command | Action::Agent)) => {
            if let (Phase::Recording, Some((sid, k, latched, pending, held))) = (phase, info) {
                if k != kind_of(a) || latched || pending {
                    return;
                }
                if held >= tap_ms(core) {
                    finish(app, core); // рация
                } else if k == Kind::Dictate && core.settings.lock().unwrap().toggle_trigger == "double" {
                    if let Some(s) = core.session.lock().unwrap().as_mut() {
                        s.tap_pending = true;
                    }
                    arm_double_tap(app, core, sid);
                } else {
                    latch(app, core); // короткий тап — слушаю без рук
                }
            }
        }
        HotEvent::Down(Action::HandsFree) => match (phase, info) {
            (Phase::Idle, _) => {
                begin(app, core, Kind::Dictate);
                latch(app, core);
            }
            (Phase::Recording, Some((_, _, latched, _, _))) => {
                if latched {
                    finish(app, core);
                } else {
                    latch(app, core);
                }
            }
            _ => {}
        },
        HotEvent::OtherKey => {
            if let (Phase::Recording, Some((_, _, latched, _, _))) = (phase, info) {
                if !latched {
                    cancel(app, core); // AltGr+клавиша — набор символа, а не диктовка
                }
            }
        }
        HotEvent::Esc => {
            if hook::PICKING.swap(false, Ordering::Relaxed) {
                update_grabs(core);
                overlay(app, core, "hidden", "", false, "dictate");
            } else if answer_confirm(core, false) {
                let _ = app.emit_to("tasks", "agent-confirm", Value::Null);
                let _ = app.emit_to("island", "agent-confirm", Value::Null);
            } else if phase == Phase::Recording {
                cancel(app, core);
            } else if core.agent_busy.load(Ordering::Relaxed) {
                // как во Freefall: Esc дважды — стоп; одиночный Esc не рвёт задачу случайно
                let now = chrono::Local::now().timestamp_millis() as u64;
                let last = LAST_ESC.swap(now, Ordering::Relaxed);
                if now.saturating_sub(last) < 1500 {
                    agent::CANCEL.store(true, Ordering::Relaxed);
                    let _ = app.emit_to("island", "island-hint", "Stopping…");
                } else {
                    let _ = app.emit_to("island", "island-hint", "Esc again to stop");
                }
            } else if core.cmd.lock().unwrap().open {
                cmd_close(app, core);
            }
        }
        HotEvent::Enter => {
            if answer_confirm(core, true) {
                let _ = app.emit_to("tasks", "agent-confirm", Value::Null);
                let _ = app.emit_to("island", "agent-confirm", Value::Null);
            } else if phase == Phase::Recording {
                finish(app, core);
            } else if core.cmd.lock().unwrap().open {
                cmd_paste(app, core);
            }
        }
        HotEvent::Down(Action::Clipboard) => {
            if let Err(e) = ext_open(app, core, "clipboard", "") {
                flash(app, core, "info", &e, 2400);
            }
        }
        HotEvent::Down(Action::Processes) => {
            if let Err(e) = ext_open(app, core, "processes", "") {
                flash(app, core, "info", &e, 2400);
            }
        }
        HotEvent::Down(Action::Color) => {
            if let Err(e) = ext_open(app, core, "color_picker", "") {
                flash(app, core, "info", &e, 2400);
            }
        }
        HotEvent::Down(Action::Awake) => {
            let on = !sys::AWAKE.lock().unwrap().mode.is_empty();
            if let Err(e) = ext_open(app, core, "keep_awake", if on { "off" } else { "hour" }) {
                flash(app, core, "info", &e, 2400);
            }
        }
        HotEvent::Pick(p) => {
            update_grabs(core);
            match p {
                Some((x, y)) => {
                    let rgb = screen::pixel(x, y);
                    let fmt = core.settings.lock().unwrap().ext.color_format.clone();
                    let hex = ext::format_color(rgb, "hex");
                    let out = ext::format_color(rgb, &fmt);
                    ext::remember_color(&hex);
                    let _ = winutil::copy_text(&out);
                    flash(app, core, "done", &format!("{out} copied"), 1800);
                    let _ = app.emit("colors-changed", ());
                }
                None => overlay(app, core, "hidden", "", false, "dictate"),
            }
        }
        HotEvent::Down(Action::Tasks) => {
            if tasks_visible(app) {
                tasks_hide(app);
            } else {
                tasks_show(app);
            }
        }
        HotEvent::Captured(name) => {
            // одиночную букву не сохраняем: она срабатывала бы при каждом наборе текста
            let name = if name == "Esc" || name.is_empty() || hook::safe_combo(&name) { name } else { format!("!unsafe:{name}") };
            let _ = app.emit("hotkey-captured", name);
        }
        HotEvent::Snippet(n, snippet) => {
            let keep = false;
            std::thread::spawn(move || {
                input::tap(keys::VK_BACK, n as u32);
                std::thread::sleep(std::time::Duration::from_millis(30));
                let clip = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                let _ = winutil::paste(&text::expand_vars(&snippet, &clip), keep);
            });
        }
        HotEvent::Down(Action::PasteLast) => {
            if let Some(t) = core.last_text() {
                let fg = winutil::foreground();
                let keep = core.settings.lock().unwrap().keep_clipboard;
                let (app, core) = (app.clone(), core.clone());
                tauri::async_runtime::spawn(async move {
                    let r = paste_into(&fg, &t, keep, false).await;
                    finish_flash(&app, &core, r);
                });
            }
        }
        _ => {}
    }
}

fn run_controller(app: AppHandle, core: CoreRef, rx: std::sync::mpsc::Receiver<HotEvent>) {
    let (app2, core2) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        while let Ok(ev) = rx.recv() {
            on_hot(&app, &core, ev);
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

/// Применить настройки: клавиши, сниппеты, автозапуск.
fn apply_settings(core: &Core) {
    let s = core.s();
    let h = &s.hotkeys;
    hook::set_bindings(vec![
        (Action::Dictate, h.dictate.clone()),
        (Action::HandsFree, h.handsfree.clone()),
        (Action::Command, h.command.clone()),
        (Action::Agent, h.agent.clone()),
        (Action::PasteLast, h.paste_last.clone()),
        (Action::Tasks, h.tasks.clone()),
        (Action::Clipboard, if s.ext.clipboard { h.clipboard.clone() } else { String::new() }),
        (Action::Color, if s.ext.color { h.color.clone() } else { String::new() }),
        (Action::Awake, if s.ext.awake { h.awake.clone() } else { String::new() }),
        (Action::Processes, if s.ext.processes { h.processes.clone() } else { String::new() }),
    ]);
    ext::CLIP_ON.store(s.ext.clipboard, Ordering::Relaxed);
    ext::CLIP_KEEP_DAYS.store(match s.ext.clipboard_keep.as_str() { "day" => 1, "month" => 30, "forever" => 0, _ => 7 }, Ordering::Relaxed);
    if !s.ext.awake && !sys::AWAKE.lock().unwrap().mode.is_empty() {
        sys::set_awake("off");
    }
    hook::set_expansions(&s.snippets);
    hook::MARKER.store(hook::marker_vk(&s.snippet_marker), Ordering::Relaxed);
}

// ---------------- IPC окон ----------------

#[tauri::command]
async fn call(app: AppHandle, core: tauri::State<'_, CoreRef>, cmd: String, args: Value) -> Result<Value, String> {
    let core: CoreRef = core.inner().clone();
    match cmd.as_str() {
        "cmd_paste" => {
            cmd_paste(&app, &core);
            Ok(Value::Null)
        }
        "cmd_copy" => {
            let a = core.cmd.lock().unwrap().answer.clone();
            winutil::copy_text(&a)?;
            Ok(Value::Null)
        }
        "cmd_close" => {
            cmd_close(&app, &core);
            Ok(Value::Null)
        }
        "cmd_resize" => {
            let h = args["h"].as_f64().unwrap_or(200.0);
            if let Some((w, _)) = win_hwnd(&app, "command") {
                let scale = w.scale_factor().unwrap_or(1.0);
                let width = w.outer_size().map(|s| s.width).unwrap_or(600);
                let _ = w.set_size(PhysicalSize::new(width, (h * scale) as u32));
                place_bottom(&app, &w, 64.0);
            }
            Ok(Value::Null)
        }
        _ => dashboard(&app, &core, &cmd, &args).await,
    }
}

fn item_json(core: &Core, i: &HistoryItem) -> Value {
    let _ = core;
    json!({"id": i.id, "ts": i.ts, "kind": i.kind, "text": i.text, "raw": i.raw, "app": i.app, "app_path": i.app_path, "title": i.title,
        "style": i.style, "lang": i.lang, "words": i.words, "duration_ms": i.duration_ms, "latency_ms": i.latency_ms, "status": i.status, "error": i.error})
}

fn home_json(core: &Core) -> Value {
    let st = core.stats.lock().unwrap().clone();
    let today = chrono::Local::now().date_naive();
    let wpm = st.wpm();
    let recent: Vec<Value> = core.history.lock().unwrap().iter().filter(|i| i.status == "ok").take(8).map(|i| item_json(core, i)).collect();
    json!({
        "words": st.total_words, "dictations": st.dictations, "saved_min": st.saved_min(), "wpm": wpm,
        "faster": if wpm > 0.0 { wpm / history::TYPING_WPM } else { 0.0 }, "streak": st.streak(today),
        "days": st.last_days(today, 14).into_iter().map(|(d, w)| json!({"d": d, "w": w})).collect::<Vec<_>>(),
        "recent": recent,
    })
}

fn state_json(core: &Core) -> Value {
    let mut keys = serde_json::Map::new();
    for p in secret::PROVIDERS {
        keys.insert((*p).to_string(), json!(core.has_key(p)));
    }
    let browser = cdp::detect().map(|b| json!({"name": b.name, "port": b.port}));
    json!({
        "settings": core.s(), "has_key": !core.key().is_empty(), "keys": keys,
        "browser": browser, "version": env!("CARGO_PKG_VERSION"),
        "mics": audio::list_inputs(), "autostart": winutil::autostart_enabled(), "perms": winutil::permissions(),
    })
}

fn validate(s: &Settings) -> Result<(), String> {
    let h = &s.hotkeys;
    let all = [("Dictate", &h.dictate), ("Hands-free", &h.handsfree), ("Command", &h.command), ("Agent", &h.agent), ("Paste last", &h.paste_last), ("Clipboard", &h.clipboard), ("Color picker", &h.color), ("Keep awake", &h.awake), ("Processes", &h.processes), ("Tasks", &h.tasks)];
    let mut seen: Vec<(&str, String)> = vec![];
    for (name, k) in all {
        if k.trim().is_empty() {
            continue;
        }
        let b = hook::parse(k).ok_or(format!("{name}: unknown key \"{k}\""))?;
        if b.trigger.is_none() && b.mods.is_empty() {
            return Err(format!("{name}: empty shortcut"));
        }
        let norm = k.to_lowercase().replace(' ', "");
        if let Some((other, _)) = seen.iter().find(|(_, n)| *n == norm) {
            return Err(format!("{name} and {other} use the same shortcut"));
        }
        seen.push((name, norm));
    }
    if h.dictate.trim().is_empty() {
        return Err("The dictation shortcut can't be empty".into());
    }
    Ok(())
}

fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only https links".into());
    }
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

async fn dashboard(app: &AppHandle, core: &CoreRef, cmd: &str, args: &Value) -> Result<Value, String> {
    let id = args["id"].as_u64().unwrap_or(0);
    match cmd {
        "state" => Ok(state_json(core)),
        "home" => Ok(home_json(core)),
        "settings_set" => {
            let mut next: Settings = serde_json::from_value(args["settings"].clone()).map_err(|e| format!("Bad settings: {e}"))?;
            next.groq_key.clear();
            validate(&next)?;
            let prev = core.s();
            if next.autostart != prev.autostart {
                winutil::set_autostart(next.autostart)?;
            }
            let idle_changed = next.pill_idle != prev.pill_idle || next.pill_position != prev.pill_position;
            *core.settings.lock().unwrap() = next.clone();
            core.save("settings.json", &next);
            apply_settings(core);
            if !next.store_history {
                // хранение выключено — с диска сразу убираем
                core.history.lock().unwrap().clear();
                core.save("history.json", &Vec::<HistoryItem>::new());
            }
            if idle_changed && *core.phase.lock().unwrap() == Phase::Idle {
                overlay(app, core, "hidden", "", false, "dictate");
            }
            let _ = app.emit("settings-changed", ());
            Ok(state_json(core))
        }
        "key_set" => {
            let provider = llm::norm(args["provider"].as_str().unwrap_or("groq"));
            let k = args["key"].as_str().unwrap_or("").trim().to_string();
            if provider == "ollama" {
                llm::check_key(&core.http, &provider, "").await?;
                return Ok(json!({"ok": true}));
            }
            if !secret::looks_valid(&provider, &k) {
                return Err(format!("This doesn't look like a {} key ({}).", llm::provider_label(&provider), secret::prefix_hint(&provider)));
            }
            llm::check_key(&core.http, &provider, &k).await?;
            secret::write(&provider, &k)?;
            core.set_key(&provider, k);
            log::log(&format!("{provider} key saved (Credential Manager)"));
            Ok(json!({"ok": true}))
        }
        "key_clear" => {
            let provider = llm::norm(args["provider"].as_str().unwrap_or("groq"));
            if provider != "ollama" {
                secret::delete(&provider);
                core.set_key(&provider, String::new());
            }
            Ok(json!({"ok": true}))
        }
        "history" => {
            let q = args["q"].as_str().unwrap_or("");
            let kind = args["kind"].as_str().unwrap_or("");
            let limit = args["limit"].as_u64().unwrap_or(400) as usize;
            let h = core.history.lock().unwrap();
            Ok(Value::Array(history::search(&h, q, kind, limit).into_iter().map(|i| item_json(core, i)).collect()))
        }
        "history_delete" => {
            core.history.lock().unwrap().retain(|i| i.id != id);
            let h = core.history.lock().unwrap().clone();
            core.save("history.json", &h);
            let _ = std::fs::remove_file(core.dir.join("audio").join(format!("{id}.wav")));
            Ok(Value::Null)
        }
        "history_clear" => {
            core.history.lock().unwrap().clear();
            core.save("history.json", &Vec::<HistoryItem>::new());
            let _ = std::fs::remove_dir_all(core.dir.join("audio"));
            Ok(Value::Null)
        }
        "history_copy" => {
            let t = core.history.lock().unwrap().iter().find(|i| i.id == id).map(|i| i.text.clone()).ok_or("Not found")?;
            winutil::copy_text(&t)?;
            Ok(Value::Null)
        }
        "history_paste" => {
            let t = core.history.lock().unwrap().iter().find(|i| i.id == id).map(|i| i.text.clone()).ok_or("Not found")?;
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.minimize();
            }
            let keep = core.settings.lock().unwrap().keep_clipboard;
            tokio_sleep(350).await;
            let fg = winutil::foreground();
            let r = paste_into(&fg, &t, keep, false).await;
            finish_flash(app, core, r);
            Ok(Value::Null)
        }
        "icon" => {
            let path = args["path"].as_str().unwrap_or("").to_string();
            if path.is_empty() {
                return Ok(Value::Null);
            }
            if let Some(v) = core.icons.lock().unwrap().get(&path) {
                return Ok(json!(v));
            }
            let p2 = path.clone();
            let png = tauri::async_runtime::spawn_blocking(move || winutil::exe_icon_png(&p2, 32)).await.ok().flatten();
            use base64::Engine;
            let url = png.map(|b| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))).unwrap_or_default();
            core.icons.lock().unwrap().insert(path, url.clone());
            Ok(json!(url))
        }
        "capture_start" => {
            hook::CAPTURE.store(true, Ordering::Relaxed);
            Ok(Value::Null)
        }
        "capture_cancel" => {
            hook::CAPTURE.store(false, Ordering::Relaxed);
            Ok(Value::Null)
        }
        "mic_start" => {
            if *core.phase.lock().unwrap() != Phase::Idle {
                return Err("Busy".into());
            }
            let dev = args["device"].as_str().map(|s| s.to_string()).filter(|s| !s.is_empty());
            core.recorder.start(dev)?;
            core.mic_test.store(true, Ordering::Relaxed);
            Ok(Value::Null)
        }
        "mic_level" => Ok(json!(f32::from_bits(audio::LEVEL.load(Ordering::Relaxed)))),
        "mic_stop" => {
            if core.mic_test.swap(false, Ordering::Relaxed) && *core.phase.lock().unwrap() == Phase::Idle {
                let _ = core.recorder.stop();
            }
            Ok(Value::Null)
        }
        "open_url" => {
            open_url(args["url"].as_str().unwrap_or(""))?;
            Ok(Value::Null)
        }
        "agent_run" => {
            let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
            if prompt.is_empty() {
                return Err("Type what Voxly should do".into());
            }
            let provider = llm::norm(&core.s().agent.provider);
            if llm::requires_key(&provider) && !core.has_key(&provider) {
                return Err(format!("Add a {} key in Settings → Agent first", llm::provider_label(&provider)));
            }
            let (app2, core2) = (app.clone(), core.clone());
            let id = chrono::Utc::now().timestamp_millis() as u64;
            // задача из окна Voxly: свернуть его, чтобы агент видел приложение, в котором работал пользователь
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.minimize();
            }
            tauri::async_runtime::spawn(async move {
                tokio_sleep(350).await;
                let fg = winutil::foreground();
                let fg = if fg.exe.eq_ignore_ascii_case("voxly.exe") { winutil::Foreground::default() } else { fg };
                start_agent(&app2, &core2, prompt, fg, None, id, 0).await
            });
            Ok(Value::Null)
        }
        "agent_stop" => {
            agent::CANCEL.store(true, Ordering::Relaxed);
            answer_confirm(core, false);
            Ok(Value::Null)
        }
        "agent_confirm" => {
            answer_confirm(core, args["ok"].as_bool().unwrap_or(false));
            Ok(Value::Null)
        }
        "tasks" => {
            let q = args["q"].as_str().unwrap_or("").to_lowercase();
            let t = core.tasks.lock().unwrap();
            let list: Vec<&agent::Task> = t.iter().filter(|x| q.is_empty() || x.prompt.to_lowercase().contains(&q) || x.answer.to_lowercase().contains(&q)).take(200).collect();
            Ok(json!({"tasks": list, "busy": core.agent_busy.load(Ordering::Relaxed), "reminders": *core.reminders.lock().unwrap()}))
        }
        "task_delete" => {
            core.tasks.lock().unwrap().retain(|x| x.id != id);
            save_tasks(core);
            Ok(Value::Null)
        }
        "tasks_hide" => {
            tasks_hide(app);
            Ok(Value::Null)
        }
        "tasks_show" => {
            tasks_show(app);
            Ok(Value::Null)
        }
        "island_hide" => {
            island_hide(&app);
            Ok(Value::Null)
        }
        "island_fit" => {
            island_fit(&app, &core, args["h"].as_f64().unwrap_or(120.0));
            Ok(Value::Null)
        }
        "update_status" => Ok(json!(updates::status(app))),
        "update_check" => {
            updates::check(app).await;
            Ok(json!(updates::status(app)))
        }
        "update_install" => {
            updates::install(app, true)?;
            Ok(Value::Null)
        }
        "permission" => {
            winutil::ask_permission(args["kind"].as_str().unwrap_or(""));
            Ok(Value::Null)
        }
        "codex_status" => {
            let st = tauri::async_runtime::spawn_blocking(codex::login_status).await.unwrap_or_else(|_| "unknown".into());
            let plan = if st == "chatgpt" { tauri::async_runtime::spawn_blocking(|| codex::client().map(|c| c.plan.lock().unwrap().clone())).await.ok().and_then(|r| r.ok()).unwrap_or_default() } else { String::new() };
            Ok(json!({"status": st, "plan": plan}))
        }
        "codex_login" => {
            // открыть терминал с `codex login` — вход делает сам пользователь в браузере
            let exe = codex::find().ok_or(codex::INSTALL_HINT)?;
            winutil::open_terminal(&exe, "login")?;
            Ok(Value::Null)
        }
        "reminder_delete" => {
            let at = args["at"].as_i64().unwrap_or(0);
            core.reminders.lock().unwrap().retain(|r| r.at != at);
            let v = core.reminders.lock().unwrap().clone();
            core.save("reminders.json", &v);
            Ok(Value::Null)
        }
        "mcp_test" => {
            let srv: settings::McpServer = serde_json::from_value(args["server"].clone()).map_err(|e| e.to_string())?;
            let mut s2 = srv.clone();
            s2.enabled = true;
            let (tools, errs) = tauri::async_runtime::spawn_blocking(move || mcp::tools(&[s2])).await.map_err(|e| e.to_string())?;
            if let Some(e) = errs.first() {
                return Err(e.clone());
            }
            Ok(json!(tools.iter().map(|(_, t)| json!({"name": t["name"], "description": t["description"]})).collect::<Vec<_>>()))
        }
        "ext_state" => {
            let a = sys::AWAKE.lock().unwrap().clone();
            Ok(json!({"awake": {"mode": a.mode, "until": a.until, "label": awake_label(&a.mode)}, "colors": *ext::RECENT_COLORS.lock().unwrap(), "clips": ext::CLIPS.lock().unwrap().len()}))
        }
        "clips" => {
            let list = ext::clips(args["q"].as_str().unwrap_or(""), args["kind"].as_str().unwrap_or(""), 300);
            Ok(json!(list))
        }
        "clip_image" => {
            let p = ext::image_path(id).ok_or("no image")?;
            let b = std::fs::read(p).map_err(|e| e.to_string())?;
            use base64::Engine;
            Ok(json!(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))))
        }
        "clip_use" => {
            let paste = args["paste"].as_bool().unwrap_or(true);
            ext::to_clipboard(id)?;
            palette_hide(app);
            if paste {
                let prev = core.palette_prev.lock().unwrap().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    if prev.hwnd != 0 && winutil::window_alive(prev.hwnd) {
                        sys::focus(prev.hwnd);
                        std::thread::sleep(std::time::Duration::from_millis(120));
                    }
                    hook::wait_modifiers_released(600);
                    winutil::send_ctrl(b'V');
                });
            }
            Ok(Value::Null)
        }
        "clip_delete" => {
            ext::delete(id);
            Ok(Value::Null)
        }
        "clips_clear" => {
            ext::clear();
            Ok(Value::Null)
        }
        "color_pick" => {
            ext_open(app, core, "color_picker", "")?;
            Ok(Value::Null)
        }
        "color_copy" => {
            let hex = args["hex"].as_str().unwrap_or("");
            let rgb = ext::parse_color(hex).ok_or("bad color")?;
            let fmt = args["format"].as_str().map(|s| s.to_string()).unwrap_or_else(|| core.settings.lock().unwrap().ext.color_format.clone());
            let out = ext::format_color(rgb, &fmt);
            winutil::copy_text(&out)?;
            Ok(json!(out))
        }
        "awake_set" => {
            let m = args["mode"].as_str().unwrap_or("off").to_string();
            Ok(json!(ext_open(app, core, "keep_awake", &m)?))
        }
        "processes" => {
            let sort_cpu = args["sort"].as_str().unwrap_or("cpu") == "cpu";
            let list = tauri::async_runtime::spawn_blocking(move || sys::processes(sort_cpu, 60)).await.map_err(|e| e.to_string())?;
            Ok(json!(list))
        }
        "process_kill" => {
            let name = args["name"].as_str().unwrap_or("").to_string();
            if name.eq_ignore_ascii_case("voxly.exe") || name.is_empty() {
                return Err("Not this one".into());
            }
            Ok(json!(sys::end_process(&name, false)?))
        }
        "palette_hide" => {
            palette_hide(app);
            Ok(Value::Null)
        }
        "palette_open" => {
            ext_open(app, core, args["name"].as_str().unwrap_or(""), "")?;
            Ok(Value::Null)
        }
        "onboarded" => {
            core.update_settings(|s| s.onboarded = true);
            Ok(Value::Null)
        }
        "win" => {
            if let Some(w) = app.get_webview_window("main") {
                match args["action"].as_str().unwrap_or("") {
                    "min" => {
                        let _ = w.minimize();
                    }
                    "max" => {
                        if w.is_maximized().unwrap_or(false) {
                            let _ = w.unmaximize();
                        } else {
                            let _ = w.maximize();
                        }
                    }
                    "close" => {
                        let _ = w.hide();
                    }
                    _ => {}
                }
            }
            Ok(Value::Null)
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}

async fn tokio_sleep(ms: u64) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(std::time::Duration::from_millis(ms))).await;
}

// ---------------- трей ----------------

fn build_tray(app: &tauri::App, core: &CoreRef) -> tauri::Result<()> {
    use tauri::tray::TrayIconBuilder;
    let s = core.s();
    let title = MenuItem::with_id(app, "title", format!("Voxly · {}", hook::label(&s.hotkeys.dictate)), false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Voxly", true, None::<&str>)?;
    let copy = MenuItem::with_id(app, "copy", "Copy last text", true, None::<&str>)?;
    let mut mic_items = vec![("".to_string(), CheckMenuItem::with_id(app, "mic:", "System default", true, s.microphone.is_empty(), None::<&str>)?)];
    for (i, name) in audio::list_inputs().into_iter().enumerate() {
        let on = s.microphone == name;
        mic_items.push((name.clone(), CheckMenuItem::with_id(app, format!("mic:{i}"), &name, true, on, None::<&str>)?));
    }
    let mic_refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = mic_items.iter().map(|(_, m)| m as &dyn tauri::menu::IsMenuItem<Wry>).collect();
    let mics = Submenu::with_items(app, "Microphone", true, &mic_refs)?;
    let sounds = CheckMenuItem::with_id(app, "sounds", "Start and stop sounds", true, s.sounds, None::<&str>)?;
    let auto = CheckMenuItem::with_id(app, "autostart", "Launch at startup", true, winutil::autostart_enabled(), None::<&str>)?;
    let key = MenuItem::with_id(app, "key", if core.key().is_empty() { "Paste Groq key from clipboard" } else { "Replace Groq key from clipboard" }, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Voxly", true, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "Up to date", false, None::<&str>)?;
    app.manage(TrayUpdate(update.clone()));
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&title, &open, &sep()?, &copy, &mics, &sounds, &auto, &key, &sep()?, &update, &quit])?;
    *core.mics.lock().unwrap() = mic_items;

    let core = core.clone();
    TrayIconBuilder::with_id("tray")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip(format!("Voxly — hold {} and speak", hook::label(&s.hotkeys.dictate)))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, e| {
            let id = e.id.as_ref();
            match id {
                "quit" => app.exit(0),
                "open" => open_main(app, ""),
                "update" => {
                    if let Err(e) = updates::install(app, true) {
                        flash_error(app, &core, &e);
                    }
                }
                "copy" => match core.last_text() {
                    Some(t) => {
                        let _ = winutil::copy_text(&t);
                        flash(app, &core, "info", "Copied", 1400);
                    }
                    None => flash(app, &core, "info", "Nothing to copy yet", 1600),
                },
                "sounds" => core.update_settings(|s| s.sounds = !s.sounds),
                "autostart" => {
                    let on = !winutil::autostart_enabled();
                    if let Err(e) = winutil::set_autostart(on) {
                        flash_error(app, &core, &format!("Autostart: {e}"));
                    }
                    core.update_settings(|s| s.autostart = on);
                }
                "key" => {
                    let clip = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
                    let k = clip.trim().to_string();
                    if secret::looks_valid("groq", &k) {
                        match secret::write("groq", &k) {
                            Ok(()) => {
                                core.set_key("groq", k);
                                let _ = arboard::Clipboard::new().and_then(|mut c| c.clear());
                                flash(app, &core, "info", "Groq key saved", 2000);
                            }
                            Err(e) => flash_error(app, &core, &e),
                        }
                    } else {
                        flash_error(app, &core, "No Groq key (gsk_…) in the clipboard");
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

/// Пункт меню «Restart to update», активен после загрузки новой версии.
struct TrayUpdate(MenuItem<Wry>);

pub(crate) fn tray_update(app: &AppHandle, version: &str) {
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

fn open_main(app: &AppHandle, page: &str) {
    if let Some(w) = app.get_webview_window("main") {
        dock(app, true);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        if !page.is_empty() {
            let _ = app.emit_to("main", "navigate", page);
        }
    }
}

// ---------------- запуск ----------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            open_main(app, "");
        }))
        .invoke_handler(tauri::generate_handler![call])
        .on_window_event(|w, e| {
            // крестик главного окна — свернуть в трей, Voxly продолжает работать
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                if w.label() == "main" {
                    api.prevent_close();
                    let _ = w.hide();
                    dock(w.app_handle(), false);
                }
            }
        })
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                winutil::extend_path();
                if let Some(w) = app.get_webview_window("main") {
                    // родные кнопки окна вместо нарисованных
                    let _ = w.set_decorations(true);
                    let _ = w.set_title_bar_style(tauri::TitleBarStyle::Overlay);
                    let _ = w.set_title("");
                }
            }
            let dir = app.path().app_data_dir().expect("app data dir");
            let mut settings: Settings = Core::load(&dir, "settings.json");
            let old_key = settings.migrate();
            if old_key.is_some() {
                settings.onboarded = true; // перенос с 0.1 — онбординг не нужен
            }
            // ключи: Credential Manager по провайдерам; старый ключ Groq из settings.json переносим и стираем с диска
            let mut keys: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for p in secret::PROVIDERS {
                if let Some(k) = secret::read(p) {
                    keys.insert((*p).to_string(), k);
                }
            }
            if let Some(k) = old_key {
                if !keys.contains_key("groq") {
                    match secret::write("groq", &k) {
                        Ok(()) if secret::read("groq").as_deref() == Some(k.trim()) => {
                            log::log("groq key moved to Credential Manager");
                            keys.insert("groq".into(), k.trim().to_string());
                        }
                        _ => log::log("groq key: Credential Manager write failed, key stays in memory only"),
                    }
                }
                if !keys.contains_key("groq") {
                    keys.insert("groq".into(), k.trim().to_string());
                }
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
            let dir_tasks = dir.clone();
            let core: CoreRef = Arc::new(Core {
                history: Mutex::new(hist),
                stats: Mutex::new(stats),
                settings: Mutex::new(settings),
                dir,
                phase: Mutex::new(Phase::Idle),
                session: Mutex::new(None),
                recorder: audio::Recorder::new(),
                http: groq::client(),
                keys: Mutex::new(keys),
                cmd: Mutex::new(CmdState::default()),
                mics: Mutex::new(vec![]),
                overlay_state: Mutex::new("hidden".into()),
                icons: Mutex::new(Default::default()),
                mic_test: std::sync::atomic::AtomicBool::new(false),
                tasks: Mutex::new(Core::load(&dir_tasks, "tasks.json")),
                confirm_tx: Mutex::new(None),
                reminders: Mutex::new(Core::load(&dir_tasks, "reminders.json")),
                agent_busy: std::sync::atomic::AtomicBool::new(false),
                palette_prev: Mutex::new(winutil::Foreground::default()),
            });
            core.save("settings.json", &*core.settings.lock().unwrap());
            app.manage(core.clone());

            for label in ["overlay", "command", "tasks", "island"] {
                if let Some((w, hwnd)) = win_hwnd(app.handle(), label) {
                    if label == "overlay" {
                        let _ = w.set_ignore_cursor_events(true);
                    }
                    winutil::make_noactivate(hwnd);
                    winutil::exclude_from_capture(hwnd);
                    if label == "island" || label == "tasks" {
                        winutil::AGENT_OVERLAYS.lock().unwrap().push(hwnd);
                    }
                }
            }
            build_tray(app, &core)?;
            apply_settings(&core);

            let (tx, rx) = std::sync::mpsc::channel();
            hook::start(tx);
            run_controller(app.handle().clone(), core.clone(), rx);
            start_idle_watch(app.handle().clone(), core.clone());
            start_reminders(app.handle().clone(), core.clone());
            ext::start_clipboard_watch(core.dir.clone());
            sys::start_awake_thread();
            {
                let (core, app_h) = (core.clone(), app.handle().clone());
                updates::start(app.handle(), move || {
                    let quiet = *core.phase.lock().unwrap() == Phase::Idle && !core.agent_busy.load(Ordering::Relaxed);
                    quiet && !app_h.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false)
                });
            }

            // мозг агента: план ChatGPT через Codex CLI, если пользователь вошёл и сам не выбрал другого провайдера
            {
                let core3 = core.clone();
                std::thread::spawn(move || {
                    let st = codex::login_status();
                    log::log(&format!("codex: {st}"));
                    if st != "chatgpt" {
                        return;
                    }
                    let s = core3.s();
                    if !s.agent.picked && s.agent.provider != "chatgpt" {
                        core3.update_settings(|s| {
                            s.agent.provider = "chatgpt".into();
                            s.agent.model = "default".into();
                        });
                        log::log("agent: provider set to ChatGPT plan (Codex signed in)");
                    }
                    if core3.s().agent.provider == "chatgpt" {
                        codex::warm();
                    }
                });
            }

            let (app_h, core2) = (app.handle().clone(), core.clone());
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(900));
                let first = !core2.s().onboarded || core2.key().is_empty();
                if first {
                    open_main(&app_h, "");
                }
                if std::env::args().any(|a| a == "--autostart") || first {
                    overlay(&app_h, &core2, "hidden", "", false, "dictate");
                } else {
                    flash(&app_h, &core2, "info", &format!("Voxly is ready · hold {}", hook::label(&core2.s().hotkeys.dictate)), 2200);
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, ev| match ev {
            tauri::RunEvent::Exit => {
                codex::shutdown();
                if let Err(e) = updates::install(app, false) {
                    log::log(&format!("update: {e}"));
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => open_main(app, ""),
            _ => {}
        });
}

#[cfg(test)]
mod ext_tests {
    #[test]
    fn intents() {
        assert_eq!(super::ext_intent("Открой буфер обмена."), Some(("clipboard", "")));
        assert_eq!(super::ext_intent("keep awake until six"), Some(("keep_awake", "until18")));
        assert_eq!(super::ext_intent("Не спать до 18"), Some(("keep_awake", "until18")));
        assert_eq!(super::ext_intent("Пипетка"), Some(("color_picker", "")));
        assert_eq!(super::ext_intent("Kill the chrome processes"), None);
        assert_eq!(super::ext_intent("find the invoice I copied to the clipboard last week and send it"), None);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn defaults() {
        let s = super::Settings::default();
        assert_eq!(s.hotkeys.dictate, "RAlt");
        assert!(s.autostart && s.sounds && s.polish);
        assert!(s.language_lock.is_empty());
    }
}
