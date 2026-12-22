//! Путь диктовки: клавиша → запись → распознавание → правка → вставка → история.
use crate::compose::{self, Shape};
use crate::groq::{self, Fail, Transcript};
use crate::history::HistoryItem;
use crate::hook::{self, Action, HotEvent};
use crate::settings::{Settings, Style};
use crate::{audio, clip, flac, keys, log, text, winutil, Core, CoreRef};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

/// Предел одной записи (10 минут без рук).
const MAX_SECS: u64 = 600;
/// Короче — случайное нажатие.
const MIN_MS: u64 = 300;
/// Тише — микрофон ничего не слышит.
const SILENCE: f32 = 0.004;

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Phase {
    Idle,
    Recording,
}

pub struct Session {
    id: u64,
    pressed: Instant,
    latched: bool,
    /// Первый короткий тап — ждём второй (двойной тап = без рук).
    tap_pending: bool,
    fg: winutil::Foreground,
}

impl Session {
    pub fn latched(&self) -> bool {
        self.latched
    }
}

static SESSION_ID: AtomicU64 = AtomicU64::new(1);

// ---------------- плашка ----------------

static OV_GEN: AtomicU64 = AtomicU64::new(0);

pub fn win_hwnd(app: &AppHandle, label: &str) -> Option<(tauri::WebviewWindow, isize)> {
    let w = app.get_webview_window(label)?;
    #[cfg(windows)]
    let h = w.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(target_os = "macos")]
    let h = w.ns_window().map(|h| h as isize).unwrap_or(0);
    Some((w, h))
}

/// Внизу по центру монитора, где курсор.
fn place(app: &AppHandle, core: &Core, w: &tauri::WebviewWindow) {
    let lift = match core.settings.lock().unwrap().pill_position.as_str() {
        "raised" => 72.0,
        "high" => 200.0,
        _ => 6.0,
    };
    let at_cursor = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    if let Some(m) = at_cursor.or_else(|| w.primary_monitor().ok().flatten()) {
        let wa = m.work_area();
        let size = w.outer_size().unwrap_or_default();
        let x = wa.position.x + (wa.size.width as i32 - size.width as i32) / 2;
        let y = wa.position.y + wa.size.height as i32 - size.height as i32 - (lift * m.scale_factor()) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

/// Состояния: hidden | idle | rec | hands | proc | done | err | info.
pub fn overlay(app: &AppHandle, core: &Core, state: &str, msg: &str, sound: bool) {
    let gen = OV_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let (idle, sounds) = {
        let s = core.settings.lock().unwrap();
        (s.pill_idle, s.sounds)
    };
    let state = if state == "hidden" && idle { "idle" } else { state };
    *core.overlay_state.lock().unwrap() = state.to_string();
    let _ = app.emit_to("overlay", "overlay-state", json!({"state": state, "msg": msg, "sound": sound && sounds}));
    let Some((w, hwnd)) = win_hwnd(app, "overlay") else { return };
    if state == "hidden" || (state == "idle" && winutil::foreground_fullscreen()) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(240));
            if OV_GEN.load(Ordering::Relaxed) == gen {
                winutil::hide(hwnd);
            }
        });
        return;
    }
    place(app, core, &w);
    winutil::show_noactivate(hwnd);
}

/// Показать на ms миллисекунд. Если человек уже говорит дальше, плашку записи не трогаем.
pub fn flash(app: &AppHandle, core: &CoreRef, state: &str, msg: &str, ms: u64) {
    if core.recording() {
        return;
    }
    overlay(app, core, state, msg, false);
    let gen = OV_GEN.load(Ordering::Relaxed);
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        if OV_GEN.load(Ordering::Relaxed) == gen && !core.recording() {
            let next = if core.jobs.load(Ordering::Relaxed) > 0 { "proc" } else { "hidden" };
            overlay(&app, &core, next, "", false);
        }
    });
}

pub fn flash_error(app: &AppHandle, core: &CoreRef, msg: &str) {
    flash(app, core, "err", msg, 3600);
}

fn start_level_pump(app: AppHandle, core: CoreRef) {
    std::thread::spawn(move || {
        while core.recording() {
            let _ = app.emit_to("overlay", "overlay-level", f32::from_bits(audio::LEVEL.load(Ordering::Relaxed)));
            std::thread::sleep(Duration::from_millis(33));
        }
    });
}

/// Плашку ожидания прячем, пока активное окно во весь экран (игра, видео).
pub fn start_idle_watch(app: AppHandle, core: CoreRef) {
    std::thread::spawn(move || {
        let mut was_full = false;
        loop {
            std::thread::sleep(Duration::from_millis(1500));
            if core.overlay_state.lock().unwrap().as_str() != "idle" {
                continue;
            }
            let full = winutil::foreground_fullscreen();
            if full != was_full {
                was_full = full;
                if let (true, Some((_, h))) = (full, win_hwnd(&app, "overlay")) {
                    winutil::hide(h);
                } else {
                    overlay(&app, &core, "idle", "", false);
                }
            }
        }
    });
}

// ---------------- запись ----------------

/// Esc и Enter перехватываем, только пока идёт запись.
fn update_grabs(core: &Core) {
    let rec = core.recording();
    let latched = core.session.lock().unwrap().as_ref().is_some_and(|s| s.latched);
    hook::RECORDING.store(rec, Ordering::Relaxed);
    hook::ENTER_GRAB.store(rec && latched && core.settings.lock().unwrap().enter_stops, Ordering::Relaxed);
}

fn begin(app: &AppHandle, core: &CoreRef) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Idle {
        return;
    }
    let key = core.key();
    if key.is_empty() {
        drop(phase);
        flash_error(app, core, "Add your Groq key in Voxly first");
        crate::open_main(app);
        return;
    }
    let fg = winutil::foreground();
    let mic = core.settings.lock().unwrap().microphone.clone();
    let t = Instant::now();
    if let Err(e) = core.recorder.start(Some(mic).filter(|m| !m.is_empty())) {
        log::log(&format!("mic error: {e}"));
        drop(phase);
        flash_error(app, core, &format!("Microphone: {e}"));
        return;
    }
    log::log(&format!("mic open {} ms, app {}", t.elapsed().as_millis(), fg.exe));
    *phase = Phase::Recording;
    *core.session.lock().unwrap() = Some(Session { id: SESSION_ID.fetch_add(1, Ordering::Relaxed), pressed: Instant::now(), latched: false, tap_pending: false, fg });
    drop(phase);
    update_grabs(core);
    overlay(app, core, "rec", "", true);
    start_level_pump(app.clone(), core.clone());
    let http = core.http.clone();
    tauri::async_runtime::spawn(async move { groq::warm(&http, &key).await });
}

fn latch(app: &AppHandle, core: &CoreRef) {
    if let Some(s) = core.session.lock().unwrap().as_mut() {
        s.latched = true;
        s.tap_pending = false;
    }
    update_grabs(core);
    overlay(app, core, "hands", "", false);
}

fn stop(core: &CoreRef) -> Option<(Option<audio::Recorded>, Option<Session>)> {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Recording {
        return None;
    }
    let out = (core.recorder.stop(), core.session.lock().unwrap().take());
    *phase = Phase::Idle;
    drop(phase);
    update_grabs(core);
    Some(out)
}

fn cancel(app: &AppHandle, core: &CoreRef) {
    if stop(core).is_some() {
        overlay(app, core, "hidden", "", true);
    }
}

fn finish(app: &AppHandle, core: &CoreRef) {
    let Some((Some(rec), Some(sess))) = stop(core) else { return overlay(app, core, "hidden", "", false) };
    log::log(&format!("finish: {} ms, peak {:.4}", rec.duration_ms, rec.peak_rms));
    if rec.duration_ms < MIN_MS {
        return overlay(app, core, "hidden", "", false);
    }
    if rec.peak_rms < SILENCE {
        return flash_error(app, core, "Silence. Check the microphone in Settings");
    }
    overlay(app, core, "proc", "", true);
    let job = Job {
        id: chrono::Utc::now().timestamp_millis() as u64,
        turn: core.turn_last.fetch_add(1, Ordering::SeqCst),
        samples: audio::trim_silence(&rec.samples, rec.peak_rms).to_vec(),
        duration_ms: rec.duration_ms,
        fg: sess.fg,
    };
    core.jobs.fetch_add(1, Ordering::SeqCst);
    let (app, core) = (app.clone(), core.clone());
    tauri::async_runtime::spawn(async move {
        let turn = job.turn;
        process(&app, &core, job).await;
        core.jobs.fetch_sub(1, Ordering::SeqCst);
        core.pass_turn(turn);
    });
}

// ---------------- обработка ----------------

/// Записанная диктовка. Следующую можно начинать, не дожидаясь этой: тексты вставятся по очереди.
struct Job {
    id: u64,
    turn: u64,
    samples: Vec<f32>,
    duration_ms: u64,
    fg: winutil::Foreground,
}

fn wav_path(core: &Core, id: u64) -> std::path::PathBuf {
    core.dir.join("audio").join(format!("{id}.wav"))
}

fn keep_audio(core: &Core, id: u64, samples: &[f32]) -> bool {
    let _ = std::fs::create_dir_all(core.dir.join("audio"));
    std::fs::write(wav_path(core, id), audio::to_wav(samples)).is_ok()
}

/// Порядок моделей распознавания: короткую фразу — самой быстрой, длинную — самой точной.
fn listeners(choice: &str, ms: u64) -> [&'static str; 2] {
    match choice {
        groq::TURBO => [groq::TURBO, groq::V3],
        groq::V3 => [groq::V3, groq::TURBO],
        _ if ms < 3500 => [groq::TURBO, groq::V3],
        _ => [groq::V3, groq::TURBO],
    }
}

fn limit_message(secs: u64) -> String {
    match secs {
        0..=90 => format!("Groq needs a short break. Try again in {} s", secs.max(5)),
        _ => format!("Groq's free daily limit is used up. Next slot in {} min", secs.div_ceil(60)),
    }
}

/// Whisper: свободная модель, повтор при сбое сети, поправка языка.
async fn recognize(core: &CoreRef, key: &str, samples: &[f32], ms: u64, s: &Settings) -> Result<Transcript, Fail> {
    let sound = flac::encode(samples);
    let prompt = text::stt_prompt(&s.languages, &s.terms());
    let lang = if s.languages.len() == 1 { s.languages[0].clone() } else { s.language_lock.clone() };
    let order = listeners(&s.stt_model, ms);
    let ask = |lang: String, model: &'static str| {
        let (sound, prompt) = (sound.clone(), prompt.clone());
        async move { groq::transcribe(&core.http, key, sound, &lang, &prompt, model, &core.quota).await }
    };
    let mut last = None;
    let mut looped = None;
    for model in core.quota.ready(&order, 0.0, groq::now_ms()) {
        let mut res = ask(lang.clone(), model).await;
        if matches!(&res, Err(e) if e.kind == groq::Kind::Net) {
            log::log("stt: network, trying again");
            tokio::time::sleep(Duration::from_millis(250)).await;
            res = ask(lang.clone(), model).await;
        }
        match res {
            Ok(t) if t.looped => {
                log::log(&format!("stt: {model} repeats itself"));
                looped = Some(t);
            }
            Ok(t) => {
                if let Some(fix) = Some(&t).filter(|_| lang.is_empty()).and_then(|t| groq::nearest_allowed(&t.lang, &t.text, &s.languages)) {
                    log::log(&format!("stt: heard {}, trying {fix}", t.lang));
                    if let Ok(t2) = ask(fix.clone(), model).await {
                        return Ok(Transcript { lang: fix, ..t2 });
                    }
                }
                let echo = text::echoes_prompt(&t.text, &prompt);
                return Ok(if echo { Transcript { text: String::new(), ..t } } else { t });
            }
            Err(e) => {
                log::log(&format!("stt: {model}: {}", e.msg));
                let fatal = matches!(e.kind, groq::Kind::Key | groq::Kind::Net);
                last = Some(e);
                if fatal {
                    break;
                }
            }
        }
    }
    if let Some(t) = looped {
        return Ok(t);
    }
    match last {
        Some(e) if e.kind != groq::Kind::Limit => Err(e),
        _ => Err(Fail { kind: groq::Kind::Limit, msg: limit_message(core.quota.wait_secs(&order, groq::now_ms())) }),
    }
}

/// Длинный текст делим по предложениям: минутный лимит токенов меньше десятиминутной диктовки.
fn chunks(raw: &str, max: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for part in raw.split_inclusive(['.', '!', '?', '…']) {
        let cur = out.last_mut().unwrap();
        if !cur.is_empty() && cur.chars().count() + part.chars().count() > max {
            out.push(part.trim_start().to_string());
        } else {
            cur.push_str(part);
        }
    }
    out
}

/// Правка одного куска: первая свободная модель, при сбое или сомнительном ответе — следующая.
async fn rewrite(core: CoreRef, key: String, raw: String, system: String, langs: Vec<String>, skip: usize) -> Option<String> {
    let t0 = Instant::now();
    let size = raw.chars().count();
    let max = compose::answer_tokens(&raw);
    let need = (system.len() / 4 + size / 2) as f64 + max as f64;
    let mut order = groq::WRITERS;
    order.rotate_left(skip % groq::WRITERS.len());
    let wait = Duration::from_millis(2200 + size as u64 * 3);
    for model in core.quota.ready(&order, need, groq::now_ms()).into_iter().take(2) {
        match groq::write(&core.http, &key, model, &system, &format!("<t>{raw}</t>"), max, wait, &core.quota).await {
            Ok(t) => {
                let t = compose::fix_foreign(&t, &langs);
                if compose::faithful(&raw, &t) {
                    log::log(&format!("edit: {model}, {} ms", t0.elapsed().as_millis()));
                    return Some(t);
                }
                log::log(&format!("edit: {model} changed the meaning ({} -> {} words)", text::count_words(&raw), text::count_words(&t)));
            }
            Err(e) => {
                log::log(&format!("edit: {model}: {}", e.msg));
                if e.kind == groq::Kind::Key {
                    return None;
                }
            }
        }
        if t0.elapsed() > Duration::from_secs(4) {
            return None;
        }
    }
    None
}

/// Сырая расшифровка → готовый текст.
pub async fn refine(core: &CoreRef, key: &str, s: &Settings, raw: &str, style: &Style) -> (String, Shape) {
    let raw = compose::fix_foreign(raw, &s.languages);
    if !style.polish {
        return (text::apply_replacements(&compose::plain_marks(&raw), &s.replacements()), Shape::Plain);
    }
    let shape = if s.letters { compose::shape(&raw, &style.id) } else { Shape::Plain };
    let left: u32 = groq::WRITERS.iter().map(|m| core.quota.left(m, groq::now_ms()).map(|(l, _)| l).unwrap_or(100)).sum();
    let mut done = None;
    if s.polish && compose::needs_model(&raw, shape, left < 40) {
        let parts = chunks(&raw, 3000);
        let one = parts.len() == 1;
        let system = compose::instructions(&s.languages, if one { shape } else { Shape::Plain }, &style.prompt, &s.terms());
        let tasks: Vec<_> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| tauri::async_runtime::spawn(rewrite(core.clone(), key.to_string(), p.clone(), system.clone(), s.languages.clone(), i)))
            .collect();
        let mut out = vec![];
        for (p, t) in parts.iter().zip(tasks) {
            out.push(t.await.ok().flatten().unwrap_or_else(|| compose::tidy(p)));
        }
        done = Some(out.join("\n\n"));
    }
    let out = done.unwrap_or_else(|| if s.polish { compose::tidy(&raw) } else { compose::plain_marks(&raw) });
    // после правки имена с большой буквы и предложения на месте: письмо видно, даже если в расшифровке его не было
    let shape = if s.letters && shape == Shape::Plain { compose::shape(&out, &style.id) } else { shape };
    (text::apply_replacements(&compose::finish(&out, shape, &style.id), &s.replacements()), shape)
}

/// Куда и что вставили в прошлый раз — чтобы следующая диктовка продолжила текст через пробел.
struct Pasted {
    hwnd: isize,
    activity: u64,
    at: Instant,
    text: String,
    letter: bool,
}
static PASTED: Mutex<Option<Pasted>> = Mutex::new(None);

/// Вставка в окно, где начали запись (если фокус ушёл), когда клавиши отпущены.
async fn paste_into(fg: &winutil::Foreground, text: &str, s: &Settings, letter: bool, to_start: bool) -> Result<bool, String> {
    let (fg, text, keep) = (fg.clone(), text.to_string(), s.keep_clipboard);
    let to_start = to_start && s.paste_to_start;
    tauri::async_runtime::spawn_blocking(move || {
        hook::wait_modifiers_released(800);
        let cur = winutil::foreground();
        let mut target = cur.hwnd;
        if to_start && fg.hwnd != 0 && cur.hwnd != fg.hwnd && winutil::window_alive(fg.hwnd) && !cur.exe.eq_ignore_ascii_case("voxly.exe") && winutil::focus(fg.hwnd) {
            target = fg.hwnd;
        }
        let activity = hook::ACTIVITY.load(Ordering::Relaxed);
        let mut last = PASTED.lock().unwrap();
        let same = last.as_ref().filter(|p| p.hwnd == target && p.activity == activity && p.at.elapsed() < Duration::from_secs(600));
        let glue = same.map(|p| if p.letter { "\n\n" } else { compose::joiner(&p.text, &text) }).unwrap_or("");
        let out = format!("{glue}{text}");
        let r = winutil::paste(&out, keep);
        *last = matches!(r, Ok(true)).then(|| Pasted { hwnd: target, activity, at: Instant::now(), text, letter });
        r
    })
    .await
    .map_err(|e| e.to_string())?
}

fn pasted(app: &AppHandle, core: &CoreRef, r: Result<bool, String>, note: &str) {
    match r {
        Ok(true) => flash(app, core, "done", note, if note.is_empty() { 700 } else { 1100 }),
        Ok(false) => flash(app, core, "info", if cfg!(target_os = "macos") { "Copied. Press Cmd+V to paste" } else { "Copied. Press Ctrl+V to paste" }, 2400),
        Err(e) => flash_error(app, core, &format!("Clipboard: {e}")),
    }
}

fn save(app: &AppHandle, core: &CoreRef, item: HistoryItem) {
    core.push_history(item);
    let _ = app.emit("history-changed", ());
}

async fn process(app: &AppHandle, core: &CoreRef, job: Job) {
    let t0 = Instant::now();
    let s = core.s();
    let key = core.key();
    let fg = &job.fg;
    let mut item = HistoryItem {
        id: job.id,
        ts: chrono::Local::now().timestamp_millis(),
        kind: "dictation".into(),
        app: fg.exe.clone(),
        app_path: fg.path.clone(),
        title: fg.title.chars().take(120).collect(),
        duration_ms: job.duration_ms,
        ..Default::default()
    };
    let heard = match recognize(core, &key, &job.samples, job.duration_ms, &s).await {
        Ok(t) => t,
        Err(e) => {
            // запись не пропадает: её можно распознать позже из истории
            item.audio = s.store_history && keep_audio(core, job.id, &job.samples);
            item.status = "error".into();
            item.error = e.msg.clone();
            let msg = if item.audio { format!("{}. Saved in History", e.msg) } else { e.msg };
            save(app, core, item);
            return flash_error(app, core, &msg);
        }
    };
    let t_stt = t0.elapsed().as_millis();
    if text::is_subtitle(&heard.text) {
        return flash_error(app, core, "Didn't catch that. Try again");
    }
    item.raw = heard.text;
    item.lang = heard.lang;
    let snippet = text::match_snippet(&item.raw, &s.snippets).map(|sn| text::expand_vars(&sn.text, &clip::text()));
    if let Some(t) = snippet {
        item.kind = "snippet".into();
        item.style = "snippet".into();
        item.words = text::count_words(&item.raw);
        item.text = t;
    } else {
        let style = s.style_for(&fg.exe, &fg.title);
        let (out, shape) = refine(core, &key, &s, &item.raw, style).await;
        item.style = style.id.clone();
        item.words = text::count_words(&out);
        item.text = out;
        item.letter = shape == Shape::Letter;
    }
    core.wait_turn(job.turn).await;
    let r = paste_into(fg, &item.text, &s, item.letter, true).await;
    pasted(app, core, r, if item.letter { "Laid out as a letter" } else { "" });
    item.latency_ms = t0.elapsed().as_millis() as u64;
    item.status = "ok".into();
    item.audio = s.store_audio && s.store_history && keep_audio(core, job.id, &job.samples);
    log::log(&format!(
        "done: stt {t_stt} ms, total {} ms, {} s of speech, {} words, style {}, letter {}, lang {}, app {}",
        item.latency_ms,
        job.duration_ms / 1000,
        item.words,
        item.style,
        item.letter,
        item.lang,
        fg.exe
    ));
    save(app, core, item);
}

/// Распознать сохранённую запись ещё раз. Результат — в историю и в буфер обмена.
pub async fn retry(app: &AppHandle, core: &CoreRef, id: u64) -> Result<HistoryItem, String> {
    let mut item = core.item(id)?;
    let s = core.s();
    let key = core.key();
    let samples = audio::read_wav(&wav_path(core, id).to_string_lossy()).map_err(|_| "The recording is no longer there")?;
    let t0 = Instant::now();
    let heard = recognize(core, &key, &samples, item.duration_ms, &s).await.map_err(|e| e.msg)?;
    if text::is_subtitle(&heard.text) {
        return Err("There is no speech in this recording".into());
    }
    let style = s.style_for(&item.app, &item.title);
    let (out, shape) = refine(core, &key, &s, &heard.text, style).await;
    item.raw = heard.text;
    item.lang = heard.lang;
    item.style = style.id.clone();
    item.letter = shape == Shape::Letter;
    item.words = text::count_words(&out);
    item.text = out;
    item.status = "ok".into();
    item.error.clear();
    item.latency_ms = t0.elapsed().as_millis() as u64;
    if !s.store_audio {
        let _ = std::fs::remove_file(wav_path(core, id));
        item.audio = false;
    }
    clip::copy_text(&item.text)?;
    save(app, core, item.clone());
    Ok(item)
}

/// Вставить готовый текст в активное окно (из истории или по клавише).
pub async fn paste_ready(app: &AppHandle, core: &CoreRef, text: &str) {
    let r = paste_into(&winutil::foreground(), text, &core.s(), false, false).await;
    pasted(app, core, r, "");
}

// ---------------- клавиши ----------------

/// Двойной тап: второе нажатие не пришло вовремя — одиночный тап ничего не делает.
fn arm_double_tap(app: &AppHandle, core: &CoreRef, sid: u64) {
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(330));
        if core.session.lock().unwrap().as_ref().is_some_and(|s| s.id == sid && s.tap_pending) {
            cancel(&app, &core);
        }
    });
}

fn on_hot(app: &AppHandle, core: &CoreRef, ev: HotEvent) {
    // идёт запись: (номер, без рук, ждём второй тап, сколько держат)
    let live = core.session.lock().unwrap().as_ref().map(|s| (s.id, s.latched, s.tap_pending, s.pressed.elapsed().as_millis()));
    let double = core.settings.lock().unwrap().toggle_trigger == "double";
    match ev {
        HotEvent::Down(Action::Dictate) => match live {
            None => begin(app, core),
            Some((_, _, true, _)) => latch(app, core), // второй тап — без рук
            Some((_, true, ..)) => finish(app, core),
            _ => {}
        },
        HotEvent::Up(Action::Dictate) => {
            if let Some((id, false, false, held)) = live {
                if held >= if double { 320 } else { 600 } {
                    finish(app, core); // рация
                } else if double {
                    if let Some(s) = core.session.lock().unwrap().as_mut() {
                        s.tap_pending = true;
                    }
                    arm_double_tap(app, core, id);
                } else {
                    latch(app, core); // короткий тап — слушаю без рук
                }
            }
        }
        HotEvent::Down(Action::HandsFree) => match live {
            None => {
                begin(app, core);
                if core.recording() {
                    latch(app, core);
                }
            }
            Some((_, true, ..)) => finish(app, core),
            Some(_) => latch(app, core),
        },
        HotEvent::OtherKey => {
            // AltGr+клавиша — набор символа, а не диктовка
            if matches!(live, Some((_, false, ..))) {
                cancel(app, core);
            }
        }
        HotEvent::Esc => cancel(app, core),
        HotEvent::Enter => finish(app, core),
        HotEvent::Captured(name) => {
            // одиночную букву не сохраняем: она срабатывала бы при каждом наборе текста
            let name = if name == "Esc" || name.is_empty() || hook::safe_combo(&name) { name } else { format!("!unsafe:{name}") };
            let _ = app.emit("hotkey-captured", name);
        }
        HotEvent::Snippet(n, snippet) => {
            std::thread::spawn(move || {
                winutil::tap(keys::VK_BACK, n);
                std::thread::sleep(Duration::from_millis(30));
                let _ = winutil::paste(&text::expand_vars(&snippet, &clip::text()), false);
            });
        }
        HotEvent::Down(Action::PasteLast) => {
            if let Some(t) = core.last_text() {
                let (app, core) = (app.clone(), core.clone());
                tauri::async_runtime::spawn(async move { paste_ready(&app, &core, &t).await });
            }
        }
        HotEvent::Up(_) => {}
    }
}

pub fn run_controller(app: AppHandle, core: CoreRef, rx: std::sync::mpsc::Receiver<HotEvent>) {
    let (app2, core2) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        while let Ok(ev) = rx.recv() {
            on_hot(&app, &core, ev);
        }
    });
    // предел длины записи
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        if core2.session.lock().unwrap().as_ref().is_some_and(|s| s.pressed.elapsed().as_secs() >= MAX_SECS) {
            finish(&app2, &core2);
        }
    });
}

/// Применить настройки: клавиши и сниппеты.
pub fn apply_settings(core: &Core) {
    let s = core.s();
    hook::set_bindings(vec![(Action::Dictate, s.hotkeys.dictate.clone()), (Action::HandsFree, s.hotkeys.handsfree.clone()), (Action::PasteLast, s.hotkeys.paste_last.clone())]);
    hook::set_expansions(&s.snippets);
    hook::MARKER.store(hook::marker_vk(&s.snippet_marker), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_split_by_sentences() {
        let one = "Это предложение про длинную диктовку. ".repeat(200);
        let v = chunks(&one, 3000);
        assert!(v.len() == 3 && v.iter().all(|c| c.chars().count() <= 3000 && c.starts_with("Это") && c.trim_end().ends_with('.')));
        assert_eq!(v.iter().map(|c| text::count_words(c)).sum::<u64>(), text::count_words(&one));
        assert_eq!(chunks("Коротко.", 3000), ["Коротко."]);
    }

    /// Живая проверка всего пути без микрофона и вставки. Файл VOXLY_LIVE: в каждой строке «стиль|путь к wav» или «стиль|текст».
    /// VOXLY_LIVE=cases.txt GROQ_API_KEY=… cargo test live -- --ignored --nocapture
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn live() {
        let list = std::fs::read_to_string(std::env::var("VOXLY_LIVE").expect("VOXLY_LIVE")).unwrap();
        let dir = std::env::temp_dir().join("voxly-live");
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::default();
        s.languages = ["ru", "de", "en"].map(String::from).to_vec();
        let core: CoreRef = std::sync::Arc::new(Core::new(dir, s.clone(), vec![], Default::default(), String::new()));
        let key = core.key();
        for line in list.lines().filter(|l| l.contains('|')) {
            let (style, what) = line.split_once('|').unwrap();
            let t0 = Instant::now();
            let raw = if what.ends_with(".wav") {
                let samples = audio::read_wav(what).unwrap();
                let ms = samples.len() as u64 / 16;
                match recognize(&core, &key, &samples, ms, &s).await {
                    Ok(t) => t.text,
                    Err(e) => {
                        println!("\n### {what}: {}", e.msg);
                        continue;
                    }
                }
            } else {
                what.to_string()
            };
            let heard = t0.elapsed().as_millis();
            let style = s.styles.iter().find(|x| x.id == style).unwrap();
            let (out, shape) = refine(&core, &key, &s, &raw, style).await;
            println!("\n### {} {shape:?}, speech {heard} ms, total {} ms\nRAW {raw}\nOUT {out}", style.id, t0.elapsed().as_millis());
        }
    }

    #[test]
    fn picks_the_listener() {
        assert_eq!(listeners("auto", 2000)[0], groq::TURBO);
        assert_eq!(listeners("auto", 9000), [groq::V3, groq::TURBO]);
        assert_eq!(listeners(groq::TURBO, 9000)[0], groq::TURBO);
        assert!(limit_message(864).contains("15 min") && limit_message(3).contains("5 s"));
    }
}
