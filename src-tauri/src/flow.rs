//! Путь диктовки: клавиша → запись → распознавание → правка → вставка → история.
use crate::compose::{self, Shape};
use crate::groq::{self, Fail, Transcript};
use crate::history::HistoryItem;
use crate::hook::{self, Action, HotEvent};
use crate::settings::{Settings, Style};
use crate::local::Word;
use crate::{audio, caret, clip, flac, fuse, keys, learn, log, names, quiet, text, winutil, Core, CoreRef};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

/// Предел одной записи: облако принимает около 10 минут, распознаванию на компьютере хватает и 20.
const MAX_SECS: u64 = 600;
const MAX_SECS_OWN: u64 = 1200;
/// Короче — случайное нажатие.
const MIN_MS: u64 = 300;
/// Одно нажатие: удержание короче — запись без рук, от этого порога — рация.
const TAP_HOLD_MS: u64 = 400;
/// Двойной тап: от этого удержания — рация.
const DOUBLE_HOLD_MS: u64 = 320;
/// Двойной тап: сколько ждём второе нажатие.
const DOUBLE_WAIT_MS: u64 = 450;
/// Рация: другая клавиша отменяет запись только в это первое время.
const OTHER_KEY_MS: u128 = 1000;
/// После отпускания рации пишем ещё немного, чтобы не обрезать последнее слово.
const TAIL_MS: u64 = 250;
/// Столько ждём, если речь уже кончилась.
const QUICK_TAIL_MS: u64 = 60;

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
    /// Хвост после отпускания рации (пишем ещё TAIL_MS перед finish).
    tail: bool,
    tail_gen: u64,
    /// Закреплённая запись: ждём отпускание клавиши-модификатора.
    stop_on_up: bool,
    /// За время этого нажатия была другая клавиша (AltGr+Q) — не заканчиваем.
    other_key: bool,
    /// Куски, распознанные на компьютере ещё во время речи.
    ahead: Ahead,
    fg: winutil::Foreground,
}

static TAIL_GEN: AtomicU64 = AtomicU64::new(1);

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
fn place(app: &AppHandle, lift: f64, w: &tauri::WebviewWindow) {
    let at_cursor = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    if let Some(m) = at_cursor.or_else(|| w.primary_monitor().ok().flatten()) {
        let wa = m.work_area();
        let size = w.outer_size().unwrap_or_default();
        let x = wa.position.x + (wa.size.width as i32 - size.width as i32) / 2;
        let y = wa.position.y + wa.size.height as i32 - size.height as i32 - (lift * m.scale_factor()) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
}

/// Что показать плашке.
struct Pill {
    gen: u64,
    state: String,
    msg: String,
    sound: bool,
    lift: f64,
}

/// Состояния: hidden | idle | rec | hands | proc | done | err | info.
/// Окно рисует отдельный поток. Раньше его ждал поток клавиш: на загруженном компьютере окно отвечало через секунды,
/// и всё это время отпускание клавиши и Esc лежали в очереди, а запись не заканчивалась.
pub fn overlay(app: &AppHandle, core: &Core, state: &str, msg: &str, sound: bool) {
    static TX: Mutex<Option<std::sync::mpsc::Sender<Pill>>> = Mutex::new(None);
    let (idle, sounds, lift) = {
        let s = core.settings.lock().unwrap();
        (s.pill_idle, s.sounds, match s.pill_position.as_str() {
            "raised" => 72.0,
            "high" => 200.0,
            _ => 6.0,
        })
    };
    let state = if state == "hidden" && idle { "idle" } else { state };
    // под одним замком: номер, состояние и очередь идут в одном порядке, даже если плашку меняют два потока сразу
    let mut tx = TX.lock().unwrap();
    let gen = OV_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    *core.overlay_state.lock().unwrap() = state.to_string();
    let tx = tx.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Pill>();
        let app = app.clone();
        std::thread::spawn(move || {
            while let Ok(mut p) = rx.recv() {
                let t = Instant::now();
                loop {
                    let _ = app.emit_to("overlay", "overlay-state", json!({"state": p.state, "msg": p.msg, "sound": p.sound}));
                    // отстали: двигать окно нужно только под последнее состояние
                    match rx.try_recv() {
                        Ok(next) => p = next,
                        Err(_) => break,
                    }
                }
                draw(&app, &p);
                if t.elapsed() > Duration::from_millis(700) {
                    log::log(&format!("pill: the window answered in {} ms", t.elapsed().as_millis()));
                }
            }
        });
        tx
    });
    let _ = tx.send(Pill { gen, state: state.into(), msg: msg.into(), sound: sound && sounds, lift });
}

fn draw(app: &AppHandle, p: &Pill) {
    let Some((w, hwnd)) = win_hwnd(app, "overlay") else { return };
    if p.state == "hidden" || (p.state == "idle" && winutil::foreground_fullscreen()) {
        let gen = p.gen;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(240));
            if OV_GEN.load(Ordering::Relaxed) == gen {
                winutil::hide(hwnd);
            }
        });
        return;
    }
    place(app, p.lift, &w);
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
        let mut warned = false;
        while core.recording() {
            let _ = app.emit_to("overlay", "overlay-level", f32::from_bits(audio::LEVEL.load(Ordering::Relaxed)));
            // первые 1,5 с полной цифровой тишины: сказать сразу, запись при этом продолжается
            if !warned && audio::NO_SOUND.load(Ordering::Relaxed) {
                warned = true;
                overlay(&app, &core, "rec", "No sound from the microphone", false);
            }
            // микрофон отключили во время записи: распознаём то, что успели; следующая запись откроет устройство по умолчанию
            if audio::LOST.load(Ordering::Relaxed) {
                log::log("mic lost during recording");
                finish(&app, &core);
                return;
            }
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

/// at — когда нажали клавишу.
fn begin(app: &AppHandle, core: &CoreRef, at: Instant) {
    let mut phase = core.phase.lock().unwrap();
    if *phase != Phase::Idle {
        return;
    }
    let key = core.key();
    let own = own_ready(core, &core.s());
    if key.is_empty() && !own {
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
    let (sid, ahead) = (SESSION_ID.fetch_add(1, Ordering::Relaxed), Ahead::default());
    if own {
        core.local.prepare();
        listen_ahead(core.clone(), sid, ahead.clone());
    }
    *core.session.lock().unwrap() = Some(Session {
        id: sid,
        ahead,
        pressed: at,
        latched: false,
        tap_pending: false,
        tail: false,
        tail_gen: 0,
        stop_on_up: false,
        other_key: false,
        fg,
    });
    drop(phase);
    update_grabs(core);
    #[cfg(debug_assertions)]
    stall(app);
    overlay(app, core, "rec", "", true);
    start_level_pump(app.clone(), core.clone());
    if core.s().mute_audio {
        quiet::hush();
    }
    let http = core.http.clone();
    if !key.is_empty() {
        tauri::async_runtime::spawn(async move { groq::warm(&http, &key).await });
    }
}

/// Проверка: VOXLY_TEST_STALL=мс — окно «замирает» в начале каждой записи, как на загруженном компьютере.
#[cfg(debug_assertions)]
fn stall(app: &AppHandle) {
    if let Some(ms) = std::env::var("VOXLY_TEST_STALL").ok().and_then(|v| v.parse().ok()) {
        let _ = app.run_on_main_thread(move || std::thread::sleep(Duration::from_millis(ms)));
    }
}

fn latch(app: &AppHandle, core: &CoreRef) {
    if let Some(s) = core.session.lock().unwrap().as_mut() {
        s.latched = true;
        s.tap_pending = false;
        s.tail = false;
        s.tail_gen = 0;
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
    quiet::restore_soon();
    update_grabs(core);
    Some(out)
}

/// Запись выброшена. Причина всегда в журнале: раньше потерянную диктовку нельзя было объяснить.
fn cancel(app: &AppHandle, core: &CoreRef, why: &str) {
    if let Some((rec, _)) = stop(core) {
        log::log(&format!("cancel: {why}, {} ms", rec.map_or(0, |r| r.duration_ms)));
        overlay(app, core, "hidden", "", true);
    }
}

fn finish(app: &AppHandle, core: &CoreRef) {
    let Some((Some(rec), Some(sess))) = stop(core) else {
        log::log("finish: no recording");
        return overlay(app, core, "hidden", "", false);
    };
    log::log(&format!("finish: {} ms, peak {:.4}, {}", rec.duration_ms, rec.peak_rms, if sess.latched { "hands" } else { "hold" }));
    if rec.duration_ms < MIN_MS {
        return overlay(app, core, "hidden", "", false);
    }
    if audio::silent(&rec.samples) {
        return flash_error(app, core, "Silence. Check the microphone in Settings");
    }
    overlay(app, core, "proc", "", true);
    let (loud, peak) = audio::level(&rec.samples);
    let samples = audio::squeeze_pauses(audio::trim_silence(&loud, peak), peak);
    log::log(&format!("audio: {:.1} s, sent {:.1} s", rec.duration_ms as f64 / 1000.0, samples.len() as f64 / 16000.0));
    let job = Job {
        id: chrono::Utc::now().timestamp_millis() as u64,
        turn: core.turn_last.fetch_add(1, Ordering::SeqCst),
        samples,
        whole: rec.samples,
        ahead: sess.ahead,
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
    /// Для облака: без тишины и длинных пауз.
    samples: Vec<f32>,
    /// Вся запись и её куски, распознанные ещё во время речи.
    whole: Vec<f32>,
    ahead: Ahead,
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

/// Порядок моделей распознавания: пока дневной запас есть — самая точная, на исходе короткие фразы идут быстрой.
fn listeners(choice: &str, ms: u64, plenty: bool) -> [&'static str; 2] {
    match choice {
        groq::TURBO => [groq::TURBO, groq::V3],
        groq::V3 => [groq::V3, groq::TURBO],
        _ if ms < 3500 && !plenty => [groq::TURBO, groq::V3],
        _ => [groq::V3, groq::TURBO],
    }
}

fn limit_message(secs: u64) -> String {
    match secs {
        0..=90 => format!("Groq needs a short break. Try again in {} s", secs.max(5)),
        _ => format!("Groq's free daily limit is used up. Next slot in {} min", secs.div_ceil(60)),
    }
}

/// Дозаписать речь, которую основной запрос пропустил на длинных паузах.
async fn fill_gaps(core: &CoreRef, samples: &[f32], ms: u64, prompt: &str, lang: &str, mut t: Transcript, model: &'static str) -> Transcript {
    if ms <= 8000 || t.parts.is_empty() || t.text.trim().is_empty() {
        return t;
    }
    let key = core.key();
    let now = groq::now_ms();
    if !core.quota.left(model, now).is_none_or(|(left, _)| left > 20) {
        return t;
    }
    let spans: Vec<(f32, f32)> = t.parts.iter().map(|p| (p.0, p.1)).collect();
    let mut gaps = audio::unheard(samples, audio::peak_rms(samples), &spans);
    if gaps.is_empty() {
        return t;
    }
    gaps.sort_by_key(|&(a, b)| std::cmp::Reverse(b.saturating_sub(a)));
    gaps.truncate(2);
    let other = if model == groq::V3 { groq::TURBO } else { groq::V3 };
    let model2 = if core.quota.ready(&[other], 0.0, now).contains(&other) { other } else { model };
    let jobs: Vec<(usize, usize, Vec<u8>)> = gaps.iter().filter_map(|&(a, b)| {
        let b = b.min(samples.len());
        (b > a).then(|| (a, b, flac::encode(&samples[a..b])))
    }).collect();
    let mut results: Vec<(usize, usize, Result<Transcript, Fail>)> = vec![];
    match jobs.len() {
        0 => {}
        1 => {
            let (a, b, flac) = &jobs[0];
            let r = groq::transcribe(&core.http, &key, flac.clone(), lang, prompt, model2, &core.quota).await;
            results.push((*a, *b, r));
        }
        _ => {
            let (j0, j1) = (&jobs[0], &jobs[1]);
            let f0 = groq::transcribe(&core.http, &key, j0.2.clone(), lang, prompt, model2, &core.quota);
            let f1 = groq::transcribe(&core.http, &key, j1.2.clone(), lang, prompt, model2, &core.quota);
            let (r0, r1) = tokio::join!(f0, f1);
            results.push((j0.0, j0.1, r0));
            results.push((j1.0, j1.1, r1));
        }
    }
    let mut added: Vec<(usize, String)> = vec![];
    for (a, b, r) in results {
        let a_s = a as f32 / 16000.0;
        let b_s = b as f32 / 16000.0;
        let tr = match r {
            Ok(x) => x,
            Err(e) => {
                log::log(&format!("stt: gap {a_s:.1}-{b_s:.1} s: {}", e.msg));
                continue;
            }
        };
        let txt = tr.text.trim();
        if txt.is_empty() || tr.looped || text::is_hallucination(txt) || text::echoes_prompt(txt, prompt) {
            continue;
        }
        let norm = text::normalize_phrase(txt);
        if norm.is_empty() {
            continue;
        }
        let prev = t.parts.iter().filter(|p| p.1 <= a_s + 0.05).max_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
        let next = t.parts.iter().filter(|p| p.0 >= b_s - 0.05).min_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
        let repeat = [prev, next].into_iter().flatten().any(|p| text::normalize_phrase(&p.2).contains(&norm));
        if repeat {
            continue;
        }
        log::log(&format!("stt: gap {a_s:.1}-{b_s:.1} s, added {} words", text::count_words(txt)));
        added.push((a, txt.to_string()));
    }
    if added.is_empty() {
        return t;
    }
    let mut pieces: Vec<(f32, String)> = t.parts.iter().map(|p| (p.0, p.2.clone())).collect();
    for (a, txt) in added {
        pieces.push((a as f32 / 16000.0, txt));
    }
    pieces.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
    t.text = pieces.iter().map(|p| p.1.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    t
}

// ---------------- распознавание на компьютере ----------------

/// Куски длинной диктовки, распознанные во время речи: после остановки ждать только последний.
#[derive(Clone, Default)]
struct Ahead(std::sync::Arc<tokio::sync::Mutex<AheadParts>>);

#[derive(Default)]
struct AheadParts {
    /// Докуда распознано: отсчёты микрофона и его частота.
    raw: usize,
    rate: u32,
    words: Vec<Word>,
    holes: Vec<(f32, f32)>,
}

impl AheadParts {
    /// Докуда распознано, отсчёты 16 кГц.
    fn upto(&self) -> usize {
        if self.rate == 0 { 0 } else { (self.raw as u64 * 16000 / self.rate as u64) as usize }
    }

    fn add(&mut self, (words, holes): Own) {
        let at = self.upto() as f32 / 16000.0;
        crate::local::append(&mut self.words, words, at);
        self.holes.extend(holes.into_iter().map(|h| (h.0 + at, h.1 + at)));
    }
}

/// Слова и секунды, где речь звучала, а слов нет.
type Own = (Vec<Word>, Vec<(f32, f32)>);

/// Распознаём ли на компьютере: модель скачана, включена и знает язык человека.
fn own_ready(core: &Core, s: &Settings) -> bool {
    let knows = |l: &String| l == "ru" || l == "en";
    let lang = if s.language_lock.is_empty() { s.languages.is_empty() || s.languages.iter().any(knows) } else { knows(&s.language_lock) };
    s.local_stt && lang && core.local.installed()
}

/// Один кусок записи: слова, затем второй проход по местам, которые модель пропустила (так бывает, когда человек сменил язык).
async fn own_piece(core: &Core, samples: &[f32]) -> Result<Own, String> {
    if audio::silent(samples) {
        return Ok((vec![], vec![]));
    }
    let (loud, peak) = audio::level(samples);
    let mut words = core.local.transcribe(loud.clone()).await?.words;
    if fuse::foreign(&words) {
        return Ok((words, vec![])); // вся запись на другом языке: по частям слушать нечего
    }
    let secs = loud.len() as f32 / 16000.0;
    let spans: Vec<(f32, f32)> = words.iter().map(|w| (w.start - 0.3, w.end + 0.6)).collect();
    let mut spots: Vec<(f32, f32)> = audio::unheard_from(&loud, peak, &spans, 12_800).into_iter().map(|(a, b)| (a as f32 / 16000.0, b as f32 / 16000.0)).collect();
    spots.extend(fuse::islands(&words).into_iter().map(|(a, b)| (if a == 0 { 0.0 } else { words[a - 1].end }, words.get(b).map_or(secs, |w| w.start))));
    spots.sort_by(|a, b| a.0.total_cmp(&b.0));
    spots.dedup_by(|b, a| b.0 < a.1 + 0.3 && { a.1 = a.1.max(b.1); true });
    // одно-два слова между пропуском и краем записи — обычно обрывки той же чужой фразы
    for s in &mut spots {
        if words.iter().filter(|w| w.start >= s.1 - 0.3).count() <= 2 {
            s.1 = secs;
        }
        if words.iter().filter(|w| w.end <= s.0 + 0.3).count() <= 2 {
            s.0 = 0.0;
        }
    }
    spots.dedup_by(|b, a| b.0 < a.1 && { a.1 = a.1.max(b.1); true });
    let mut holes = vec![];
    for (a, b) in spots.into_iter().take(3) {
        // отдельно от русской речи английскую фразу модель слышит хорошо
        let more = core.local.transcribe(loud[(a * 16000.0) as usize..((b * 16000.0) as usize).min(loud.len())].to_vec()).await?;
        if fuse::clean(&more.words) && (fuse::mostly_latin(&more.text) || !words.iter().any(|w| inside(w, a, b))) {
            put(&mut words, more.words, a, b);
        } else {
            holes.push((a, b));
        }
    }
    Ok((words, holes))
}

fn inside(w: &Word, a: f32, b: f32) -> bool {
    let mid = (w.start + w.end) / 2.0;
    mid >= a && mid < b
}

/// Заменить слова между секундами a и b на next (время в них — от a).
fn put(words: &mut Vec<Word>, next: Vec<Word>, a: f32, b: f32) {
    let i = words.iter().position(|w| (w.start + w.end) / 2.0 >= a).unwrap_or(words.len());
    let n = words[i..].iter().take_while(|w| inside(w, a, b)).count();
    words.splice(i..i + n, next.into_iter().map(|w| Word { start: w.start + a, end: w.end + a, ..w }));
}

/// Пока человек говорит, распознаём готовые куски: режем только в паузах.
fn listen_ahead(core: CoreRef, sid: u64, ahead: Ahead) {
    tauri::async_runtime::spawn(async move {
        let live = |core: &Core| core.session.lock().unwrap().as_ref().is_some_and(|s| s.id == sid);
        loop {
            tokio::time::sleep(Duration::from_millis(900)).await;
            let mut parts = ahead.0.lock().await;
            if !live(&core) {
                return;
            }
            let (from, c) = (parts.raw, core.clone());
            let Ok(Some((raw, rate))) = tauri::async_runtime::spawn_blocking(move || c.recorder.peek(from)).await else { continue };
            if live(&core) {
                if let Err(e) = take_ready(&core, &mut parts, &raw, rate).await {
                    return log::log(&format!("own: {e}"));
                }
            }
        }
    });
}

/// raw — звук, который ещё не распознан. Если его накопилось на кусок и в нём есть пауза, распознать до неё.
async fn take_ready(core: &Core, parts: &mut AheadParts, raw: &[f32], rate: u32) -> Result<(), String> {
    if raw.len() < rate as usize * 8 {
        return Ok(());
    }
    let x = audio::resample(raw, rate, 16000);
    // короткий кусок отрезаем только по долгой паузе — между фразами, чтобы не терять связь слов
    let cut = if x.len() < 12 * 16000 { audio::pause_of(&x, 4 * 16000, x.len() - 3200, 45) } else { audio::best_pause(&x, 5 * 16000, x.len() - 6400) };
    let Some(cut) = cut else { return Ok(()) };
    let own = own_piece(core, &x[..cut]).await?;
    parts.rate = rate;
    parts.add(own);
    parts.raw += (cut as u64 * rate as u64 / 16000) as usize;
    Ok(())
}

/// Слова всей записи: готовые куски и остаток.
async fn own_words(core: &Core, whole: &[f32], ahead: &Ahead) -> Result<Own, String> {
    let mut parts = ahead.0.lock().await;
    let done = parts.upto().min(whole.len());
    if whole.len() - done > 1600 {
        let own = own_piece(core, &whole[done..]).await?;
        parts.add(own);
    }
    Ok((std::mem::take(&mut parts.words), std::mem::take(&mut parts.holes)))
}

/// Сколько ждать своего распознавателя, прежде чем взять готовый ответ Whisper. Обычно хватает 0,2–0,7 с.
const PATIENCE: Duration = Duration::from_millis(1500);

enum Ear<O, C> {
    Own(O),
    Cloud(C),
}

/// Свой ответ, если он успел; потом — чей раньше. Облако без годного ответа (`None`) — ждём свой.
async fn sooner<O, C>(own: impl std::future::Future<Output = O>, patience: Duration, cloud: impl std::future::Future<Output = Option<C>>) -> Ear<O, C> {
    tokio::pin!(own);
    if let Ok(o) = tokio::time::timeout(patience, &mut own).await {
        return Ear::Own(o);
    }
    let other = tokio::select! {
        biased;
        o = &mut own => return Ear::Own(o),
        c = cloud => c,
    };
    match other {
        Some(c) => Ear::Cloud(c),
        None => Ear::Own(own.await),
    }
}

/// Ответу Whisper можно верить и без своего распознавателя: он не зациклен, не пуст и не придуман на шорохе.
fn stands_alone(t: &Transcript, faint: bool) -> bool {
    !t.looped && !t.text.trim().is_empty() && !text::is_hallucination(&t.text) && !(faint && text::count_words(&t.text) < 5)
}

/// Распознать диктовку. Русский и английский — на компьютере; Whisper помогает с другими языками и незнакомыми именами.
async fn hear(core: &CoreRef, key: &str, whole: &[f32], sent: &[f32], ahead: &Ahead, ms: u64, title: &str, s: &Settings) -> Result<Transcript, Fail> {
    if !own_ready(core, s) {
        return recognize(core, key, sent, ms, s).await;
    }
    let t0 = Instant::now();
    let ask = |x: Vec<f32>| {
        let (core, key, s, ms) = (core.clone(), key.to_string(), s.clone(), if x.len() == sent.len() { ms } else { x.len() as u64 / 16 });
        tauri::async_runtime::spawn(async move { recognize(&core, &key, &x, ms, &s).await })
    };
    let left: u32 = [groq::V3, groq::TURBO].iter().map(|m| core.quota.left(m, groq::now_ms()).map_or(100, |(l, _)| l)).sum();
    // пока дневной запас большой, спрашиваем сразу: если помощь понадобится, она уже готова
    let mut cloud = (!key.is_empty() && left > 60).then(|| ask(sent.to_vec()));
    let waited = sooner(own_words(core, whole, ahead), PATIENCE, async {
        // компьютер занят: дальше выигрывает тот, кто ответит раньше
        if cloud.is_none() && !key.is_empty() {
            cloud = Some(ask(sent.to_vec()));
        }
        let t = match cloud.as_mut() {
            Some(h) => h.await.ok().and_then(|r| r.ok()),
            None => None,
        };
        cloud = None;
        t.filter(|t| stands_alone(t, audio::faint(whole)))
    })
    .await;
    let own = match waited {
        Ear::Own(x) => x,
        Ear::Cloud(t) => {
            log::log(&format!("own: busy computer, whisper answered first, {} ms", t0.elapsed().as_millis()));
            return Ok(t);
        }
    };
    let (mut words, holes) = match own {
        Ok(x) => x,
        Err(e) => {
            log::log(&format!("own: {e}"));
            return match cloud {
                Some(h) => h.await.unwrap_or_else(|_| Err(Fail { kind: groq::Kind::Net, msg: "Recognition stopped".into() })),
                None => recognize(core, key, sent, ms, s).await,
            };
        }
    };
    let own_ms = t0.elapsed().as_millis();
    // шорох и шум модель записывает одним-двумя неуверенными словами; настоящее «да» или «стоп» она слышит увереннее
    if fuse::rustle(&words) && audio::faint(whole) {
        log::log("own: noise, no words");
        return Ok(Transcript { text: String::new(), lang: "ru".into(), looped: false, parts: vec![] });
    }
    let others = s.language_lock.is_empty() && s.languages.iter().any(|l| l != "ru" && l != "en");
    let strange = others && fuse::foreign(&words);
    let lost = strange || words.is_empty();
    let mut named = 0;
    if !strange {
        let fixed = names::fix(&words, &s.terms(), &names::from_title(title));
        named = fixed.1.len();
        words = fixed.0;
    }
    // короткую немецкую фразу модель уверенно пишет почти по-английски: латиницу всегда сверяем с Whisper
    let latin = others && fuse::mostly_latin(&words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
    let help = lost || latin || !fuse::certain(&words);
    if help && cloud.is_none() && !key.is_empty() {
        cloud = Some(ask(sent.to_vec()));
    }
    // места, которые свой распознаватель не понял, Whisper слушает отдельно: в общей записи он пишет один язык и теряет другой
    let spots: Vec<_> = if key.is_empty() || strange {
        vec![]
    } else {
        holes.iter().take(3).map(|&(a, b)| (a, b, ask(audio::level(&whole[((a * 16000.0) as usize).min(whole.len())..((b * 16000.0) as usize).min(whole.len())]).0))).collect()
    };
    let wait = |long: bool| if long { Duration::from_secs(12) } else { Duration::from_millis(1200) };
    let answer = match cloud {
        Some(h) if help => tokio::time::timeout(wait(lost), h).await.ok().and_then(|r| r.ok()),
        _ => None,
    };
    let mut filled = 0;
    for (a, b, h) in spots {
        let Some(Ok(t)) = tokio::time::timeout(wait(true), h).await.ok().and_then(|r| r.ok()) else { continue };
        let empty = !words.iter().any(|w| inside(w, a, b));
        if t.looped || text::is_hallucination(&t.text) || !(empty || fuse::mostly_latin(&t.text)) {
            continue;
        }
        let n = t.text.split_whitespace().count().max(1) as f32;
        let next = t.text.split_whitespace().enumerate().map(|(i, w)| Word { text: w.into(), start: (b - a) * i as f32 / n, end: (b - a) * (i + 1) as f32 / n, sure: 1.0 }).collect();
        put(&mut words, next, a, b);
        filled += 1;
    }
    let own = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    let native = |l: &str| l == "ru" || l == "en";
    let own_lang = if own.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)) { "ru" } else { "en" };
    let mut taken = 0;
    let out = match answer {
        // другой язык: свой распознаватель его не знает
        Some(Err(e)) if strange => Err(e),
        Some(Ok(t)) if (strange || latin) && !native(&t.lang) && !t.looped => Ok(t),
        // свой ничего не услышал: Whisper на шуме придумывает короткие русские и английские фразы
        Some(Ok(t)) if words.is_empty() => Ok(if native(&t.lang) && text::count_words(&t.text) < 5 { Transcript { text: String::new(), ..t } } else { t }),
        Some(Ok(t)) if !t.looped => {
            let (text, n) = fuse::merge(&words, &t.text);
            taken = n;
            Ok(Transcript { text, lang: own_lang.into(), looped: false, parts: vec![] })
        }
        _ => Ok(Transcript { text: own, lang: own_lang.into(), looped: false, parts: vec![] }),
    };
    log::log(&format!(
        "own: {own_ms} ms, {} words, {named} names fixed, {}/{} parts heard separately{}; whisper: {}, {taken} names",
        words.len(),
        filled,
        holes.len(),
        if strange { ", another language" } else { "" },
        if help { "asked" } else { "not needed" }
    ));
    out
}

/// Whisper: свободная модель, повтор при сбое сети, поправка языка.
async fn recognize(core: &CoreRef, key: &str, samples: &[f32], ms: u64, s: &Settings) -> Result<Transcript, Fail> {
    let sound = flac::encode(samples);
    let prompt = text::stt_prompt(&s.languages, &s.terms());
    let lang = if s.languages.len() == 1 { s.languages[0].clone() } else { s.language_lock.clone() };
    let plenty = core.quota.left(groq::V3, groq::now_ms()).is_none_or(|(left, _)| left > 25);
    let order = listeners(&s.stt_model, ms, plenty);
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
                if let Some(fix) = lang.is_empty().then_some(&t).and_then(|t| groq::nearest_allowed(&t.lang, &t.text, &s.languages)) {
                    log::log(&format!("stt: heard {}, trying {fix}", t.lang));
                    if let Ok(t2) = ask(fix.clone(), model).await {
                        let t2 = Transcript { lang: fix.clone(), ..t2 };
                        let echo = text::echoes_prompt(&t2.text, &prompt);
                        let t2 = if echo { Transcript { text: String::new(), ..t2 } } else { t2 };
                        return Ok(fill_gaps(core, samples, ms, &prompt, &fix, t2, model).await);
                    }
                }
                let echo = text::echoes_prompt(&t.text, &prompt);
                let t = if echo { Transcript { text: String::new(), ..t } } else { t };
                let heard_lang = if t.lang.is_empty() { lang.clone() } else { t.lang.clone() };
                return Ok(fill_gaps(core, samples, ms, &prompt, &heard_lang, t, model).await);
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
                if matches!(e.kind, groq::Kind::Key | groq::Kind::Net) {
                    return None; // без интернета вторая модель тоже не ответит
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
    let raw = text::apply_replacements(&raw, &s.replacements());
    let raw = text::fix_terms(&raw, &s.terms());
    if !style.polish {
        return (compose::plain_marks(&raw), Shape::Plain);
    }
    let shape = if s.letters { compose::shape(&raw, &style.id) } else { Shape::Plain };
    // сперва вся правка без облака; облако — только если после неё осталось что решать
    let clean = if s.polish { compose::tidy(&raw) } else { compose::plain_marks(&raw) };
    let left: u32 = groq::WRITERS.iter().map(|m| core.quota.left(m, groq::now_ms()).map(|(l, _)| l).unwrap_or(100)).sum();
    let mut done = None;
    if s.polish && !key.is_empty() && compose::needs_model(&clean, shape, left < 40) {
        let parts = chunks(&clean, 3000);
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
    let out = done.unwrap_or(clean);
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
/// Enter после вставки: только если впереди то же окно, где начали говорить.
async fn press_enter(fg: &winutil::Foreground) {
    tokio::time::sleep(Duration::from_millis(150)).await;
    let hwnd = fg.hwnd;
    let _ = tauri::async_runtime::spawn_blocking(move || {
        hook::wait_modifiers_released(800);
        if hwnd != 0 && winutil::foreground().hwnd == hwnd {
            winutil::tap(keys::VK_RETURN, 1);
        }
    })
    .await;
}

/// Что получилось при вставке: итог, окно-цель и вставленный текст (для самообучения).
struct Pasting {
    end: clip::PasteEnd,
    target: isize,
    text: String,
}

/// lang — язык диктовки; пусто, если текст вставляем как есть (из истории).
async fn paste_into(fg: &winutil::Foreground, text: &str, s: &Settings, letter: bool, to_start: bool, lang: &str) -> Result<Pasting, String> {
    let (fg, text, keep) = (fg.clone(), text.to_string(), s.keep_clipboard);
    let (look, german) = (s.continue_text && !lang.is_empty() && !letter, lang == "de");
    let terms: Vec<String> = s.dictionary.iter().map(|d| d.term.clone()).collect();
    let to_start = to_start && s.paste_to_start;
    // вставка готового текста из истории (paste_ready: letter=false, to_start=false, lang="") не склеивается с прошлой диктовкой
    let from_history = !letter && !to_start && lang.is_empty();
    tauri::async_runtime::spawn_blocking(move || {
        hook::wait_modifiers_released(800);
        let cur = winutil::foreground();
        let mut target = cur.hwnd;
        if to_start && fg.hwnd != 0 && cur.hwnd != fg.hwnd && winutil::window_alive(fg.hwnd) && !cur.exe.eq_ignore_ascii_case("voxly.exe") && winutil::focus(fg.hwnd) {
            target = fg.hwnd;
        }
        let activity = hook::ACTIVITY.load(Ordering::Relaxed);
        let mut last = PASTED.lock().unwrap();
        let same = if from_history { None } else { last.as_ref().filter(|p| p.hwnd == target && p.activity == activity && p.at.elapsed() < Duration::from_secs(600)) };
        let glue = same.map(|p| if p.letter { "\n\n" } else { compose::joiner(&p.text, &text) }).unwrap_or("");
        let out = match same.is_none().then(|| if look { caret::before() } else { None }).flatten() {
            Some(before) => text::join_after(&before, &text, german, &terms),
            None => format!("{glue}{text}"),
        };
        match winutil::paste(&out, keep) {
            Ok(end) => {
                *last = (end == clip::PasteEnd::Pasted && !from_history).then(|| Pasted { hwnd: target, activity, at: Instant::now(), text: text.clone(), letter });
                Ok(Pasting { end, target, text: out })
            }
            Err(e) => Err(e),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn pasted(app: &AppHandle, core: &CoreRef, r: Result<clip::PasteEnd, String>, note: &str) {
    match r {
        Ok(clip::PasteEnd::Pasted) => flash(app, core, "done", note, if note.is_empty() { 700 } else { 1100 }),
        Ok(clip::PasteEnd::Admin) => flash(app, core, "info", "This app runs as administrator. Press Ctrl+V", 3600),
        Ok(clip::PasteEnd::Copied) => flash(app, core, "info", if cfg!(target_os = "macos") { "Copied. Press Cmd+V to paste" } else { "Copied. Press Ctrl+V to paste" }, 2400),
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
    let heard = match hear(core, &key, &job.whole, &job.samples, &job.ahead, job.duration_ms, &job.fg.title, &s).await {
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
    let (said, send) = if s.spoken_send { text::take_send(&heard.text) } else { (heard.text, false) };
    if said.is_empty() {
        // вся диктовка — команда: отправляем то, что уже набрано
        core.wait_turn(job.turn).await;
        press_enter(fg).await;
        return flash(app, core, "done", "", 700);
    }
    item.raw = said;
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
    let r = paste_into(fg, &item.text, &s, item.letter, true, &item.lang).await;
    let end = r.as_ref().map(|p| p.end).map_err(|e| e.clone());
    if send && end == Ok(clip::PasteEnd::Pasted) {
        press_enter(fg).await;
    }
    // человек исправил слово после вставки — запомнить пару (только если вставка удалась)
    if let Ok(p) = &r {
        if p.end == clip::PasteEnd::Pasted {
            learn::watch(app.clone(), core.clone(), p.target, p.text.clone());
        }
    }
    pasted(app, core, end, if item.letter { "Laid out as a letter" } else { "" });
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
    let heard = hear(core, &key, &samples, &samples, &Ahead::default(), item.duration_ms, &item.title, &s).await.map_err(|e| e.msg)?;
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
    let r = paste_into(&winutil::foreground(), text, &core.s(), false, false, "").await;
    pasted(app, core, r.map(|p| p.end), "");
}

// ---------------- клавиши ----------------

/// Двойной тап: второе нажатие не пришло вовремя — одиночный тап ничего не делает.
fn arm_double_tap(app: &AppHandle, core: &CoreRef, sid: u64) {
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(DOUBLE_WAIT_MS));
        if core.session.lock().unwrap().as_ref().is_some_and(|s| s.id == sid && s.tap_pending) {
            cancel(&app, &core, "single tap");
            flash(&app, &core, "info", "Hold the key while you talk, or tap it twice", 2600);
        }
    });
}

/// Закреплённая запись: обычная клавиша (F8) заканчивает её сразу по нажатию;
/// клавиша-модификатор (RAlt) — по отпусканию, если во время нажатия не было другой клавиши
/// (AltGr+Q = @ на немецкой раскладке — это символ, а не стоп).
fn latched_stops(on_down: bool, modifier_key: bool, other_key: bool) -> bool {
    if on_down {
        !modifier_key
    } else {
        !other_key
    }
}

/// Другая клавиша при зажатой AltGr: в первый миг это символ (AltGr+Q = @), и записи быть не должно.
/// Позже человек уже говорит: случайная клавиша не должна выбросить его слова.
fn other_key_cancels(held_ms: u128) -> bool {
    held_ms < OTHER_KEY_MS
}

/// Хвост после отпускания рации: пишем ещё TAIL_MS и только потом finish,
/// не блокируя поток хука. Esc отменяет запись, новое нажатие отменяет хвост.
fn schedule_tail(app: &AppHandle, core: &CoreRef, sid: u64) {
    let gen = TAIL_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    {
        let mut g = core.session.lock().unwrap();
        match g.as_mut() {
            Some(s) if s.id == sid && !s.latched => {
                s.tail = true;
                s.tail_gen = gen;
            }
            _ => return,
        }
    }
    let (app, core) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        // обычно человек отпускает клавишу, уже договорив: тогда ждать весь хвост незачем
        std::thread::sleep(Duration::from_millis(QUICK_TAIL_MS));
        if !core.recorder.peek(0).is_some_and(|(x, rate)| audio::ended(&x[x.len().saturating_sub(rate as usize * 8)..], rate)) {
            std::thread::sleep(Duration::from_millis(TAIL_MS - QUICK_TAIL_MS));
        }
        let fire = {
            let mut g = core.session.lock().unwrap();
            match g.as_mut() {
                Some(s) if s.id == sid && s.tail && s.tail_gen == gen => {
                    s.tail = false;
                    true
                }
                _ => false,
            }
        };
        if fire {
            finish(&app, &core);
        }
    });
}

/// at — когда клавишу нажали или отпустили на самом деле: очередь и нагрузка удержание не меняют.
fn on_hot(app: &AppHandle, core: &CoreRef, ev: HotEvent, at: Instant) {
    // новое нажатие во время хвоста: отложенный finish отменяем, запись продолжается
    if matches!(ev, HotEvent::Down(_)) {
        if let Some(s) = core.session.lock().unwrap().as_mut() {
            if s.tail {
                s.tail = false;
                s.tail_gen = 0;
            }
        }
    }
    // идёт запись: (номер, без рук, ждём второй тап, сколько держат)
    let live = core.session.lock().unwrap().as_ref().map(|s| (s.id, s.latched, s.tap_pending, at.saturating_duration_since(s.pressed).as_millis()));
    let tap_once = core.s().tap_once();
    let modifier_key = hook::parse(&core.s().hotkeys.dictate).is_some_and(|b| b.trigger.is_none());
    match ev {
        HotEvent::Down(Action::Dictate) => match live {
            None => begin(app, core, at),
            Some((_, _, true, _)) => latch(app, core), // второй тап — без рук
            Some((_, true, ..)) => {
                if latched_stops(true, modifier_key, false) {
                    finish(app, core);
                } else if let Some(s) = core.session.lock().unwrap().as_mut() {
                    s.stop_on_up = true;
                    s.other_key = false;
                }
            }
            _ => {}
        },
        HotEvent::Up(Action::Dictate) => match live {
            Some((id, false, false, held)) => {
                let push_to_talk = held >= if tap_once { TAP_HOLD_MS as u128 } else { DOUBLE_HOLD_MS as u128 };
                if push_to_talk {
                    schedule_tail(app, core, id); // рация: дописываем хвост
                } else if !tap_once {
                    if let Some(s) = core.session.lock().unwrap().as_mut() {
                        s.tap_pending = true;
                    }
                    arm_double_tap(app, core, id);
                } else {
                    latch(app, core); // короткий тап — слушаю без рук
                }
            }
            Some((_, true, ..)) => {
                let stop = {
                    let mut g = core.session.lock().unwrap();
                    match g.as_mut() {
                        Some(s) if s.latched && s.stop_on_up => {
                            let other = s.other_key;
                            s.stop_on_up = false;
                            s.other_key = false;
                            latched_stops(false, modifier_key, other)
                        }
                        _ => false,
                    }
                };
                if stop {
                    finish(app, core);
                }
            }
            _ => {}
        },
        HotEvent::Down(Action::HandsFree) => match live {
            None => {
                begin(app, core, at);
                if core.recording() {
                    latch(app, core);
                }
            }
            Some((_, true, ..)) => finish(app, core),
            Some(_) => latch(app, core),
        },
        HotEvent::OtherKey => {
            let latched = core.session.lock().unwrap().as_ref().is_some_and(|s| s.latched);
            if latched {
                // AltGr+клавиша в закреплённой записи: это символ, не конец записи
                if let Some(s) = core.session.lock().unwrap().as_mut() {
                    s.other_key = true;
                }
            } else if matches!(live, Some((_, false, _, held)) if other_key_cancels(held)) {
                // AltGr+клавиша в рации — набор символа, а не диктовка
                cancel(app, core, "another key");
            }
        }
        HotEvent::Esc => cancel(app, core, "Esc"),
        HotEvent::Enter => finish(app, core),
        HotEvent::Captured(name) => {
            // одиночную букву не сохраняем: она срабатывала бы при каждом наборе текста
            let name = if name == "Esc" || name.is_empty() || hook::safe_combo(&name) { name } else { format!("!unsafe:{name}") };
            let _ = app.emit("hotkey-captured", name);
        }
        HotEvent::Progress(name) => {
            let _ = app.emit("hotkey-progress", name);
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

pub fn run_controller(app: AppHandle, core: CoreRef, rx: std::sync::mpsc::Receiver<(HotEvent, Instant)>) {
    let (app2, core2) = (app.clone(), core.clone());
    std::thread::spawn(move || {
        while let Ok((ev, at)) = rx.recv() {
            let late = at.elapsed().as_millis();
            if late > 500 {
                log::log(&format!("keys: an event waited {late} ms"));
            }
            on_hot(&app, &core, ev, at);
        }
    });
    // предел длины записи
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        let secs = core2.session.lock().unwrap().as_ref().map_or(0, |s| s.pressed.elapsed().as_secs());
        if secs >= MAX_SECS && (secs >= MAX_SECS_OWN || !own_ready(&core2, &core2.s())) {
            finish(&app2, &core2);
        }
    });
}

/// Применить настройки: клавиши и сниппеты.
pub fn apply_settings(core: &Core) {
    let s = core.s();
    let mut binds = vec![(Action::Dictate, s.hotkeys.dictate.clone())];
    // та же клавиша, что и диктовка: Hands-free разбирает сама диктовка по тапу/удержанию
    if !s.same_key() {
        binds.push((Action::HandsFree, s.hotkeys.handsfree.clone()));
    }
    binds.push((Action::PasteLast, s.hotkeys.paste_last.clone()));
    hook::set_bindings(binds);
    hook::set_expansions(&s.snippets);
    hook::MARKER.store(hook::marker_vk(&s.snippet_marker), Ordering::Relaxed);
    audio::ALWAYS.store(s.mic_ready, Ordering::Relaxed);
    if s.mic_ready && !core.key().is_empty() {
        core.recorder.warm(Some(s.microphone.clone()).filter(|m| !m.is_empty()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latched_record_and_altgr() {
        // обычная клавиша (F8) заканчивает закреплённую запись сразу на нажатии
        assert!(latched_stops(true, false, false));
        // клавиша-модификатор (RAlt) — только на отпускании
        assert!(!latched_stops(true, true, false));
        // отпустили без другой клавиши — конец записи
        assert!(latched_stops(false, true, false));
        // за время нажатия был AltGr+Q (OtherKey) — запись продолжается
        assert!(!latched_stops(false, true, true));
    }

    #[test]
    fn other_key_cancels_only_at_the_start() {
        assert!(other_key_cancels(80)); // AltGr+Q = @
        assert!(!other_key_cancels(12_000)); // человек говорит 12 секунд и задел клавишу
    }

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
        log::init(dir.clone());
        let mut s = Settings::default();
        s.languages = ["ru", "de", "en"].map(String::from).to_vec();
        s.stt_model = std::env::var("VOXLY_STT").unwrap_or(s.stt_model);
        // VOXLY_TERMS=Voxly,GitHub — слова из словаря человека
        let terms = std::env::var("VOXLY_TERMS").unwrap_or_default();
        s.dictionary = terms.split(',').filter(|t| !t.is_empty()).map(|t| crate::settings::DictEntry { term: t.into(), from: String::new() }).collect();
        let core: CoreRef = std::sync::Arc::new(Core::new(dir, s.clone(), vec![], Default::default(), String::new()));
        let key = core.key();
        for line in list.lines().filter(|l| l.contains('|')) {
            let (style, what) = line.split_once('|').unwrap();
            let t0 = Instant::now();
            let raw = if what.ends_with(".wav") {
                // весь путь диктовки; модель лежит в voxly-live/models. VOXLY_OFFLINE=1 — без облака
                let whole = audio::read_wav(what).unwrap();
                let (loud, peak) = audio::level(&whole);
                let samples = audio::squeeze_pauses(audio::trim_silence(&loud, peak), peak);
                let key = if std::env::var("VOXLY_OFFLINE").is_ok() { String::new() } else { key.clone() };
                let ahead = Ahead::default();
                if std::env::var("VOXLY_AHEAD").is_ok() {
                    // как при живой записи: звук прибывает по секунде
                    let mut parts = ahead.0.lock().await;
                    for sec in 1..=whole.len() / 16000 {
                        let from = parts.raw;
                        take_ready(&core, &mut parts, &whole[from..sec * 16000], 16000).await.unwrap();
                    }
                }
                let t0 = Instant::now();
                let r = hear(&core, &key, &whole, &samples, &ahead, whole.len() as u64 / 16, "", &s).await;
                println!("\n{what}: {} ms", t0.elapsed().as_millis());
                match r {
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
            let (out, shape) = if style.id == "raw" { (raw.clone(), Shape::Plain) } else { refine(&core, if std::env::var("VOXLY_OFFLINE").is_ok() { "" } else { &key }, &s, &raw, style).await };
            println!("\n### {} {shape:?}, speech {heard} ms, total {} ms\nRAW {raw}\nOUT {out}", style.id, t0.elapsed().as_millis());
        }
    }

    #[tokio::test]
    async fn slow_computer_does_not_hold_the_text() {
        let after = |ms: u64, v: &'static str| async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            v
        };
        let cloud = |ms: u64, v: Option<&'static str>| async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            v
        };
        let p = Duration::from_millis(100);
        assert!(matches!(sooner(after(10, "own"), p, cloud(0, Some("cloud"))).await, Ear::Own("own")), "свой успел");
        assert!(matches!(sooner(after(3000, "own"), p, cloud(20, Some("cloud"))).await, Ear::Cloud("cloud")), "свой завис");
        assert!(matches!(sooner(after(300, "own"), p, cloud(3000, Some("cloud"))).await, Ear::Own("own")), "облако медленнее");
        assert!(matches!(sooner(after(300, "own"), p, cloud(0, None)).await, Ear::Own("own")), "облако не помогло");
    }

    #[test]
    fn whisper_alone_must_be_trustworthy() {
        let t = |text: &str, looped| Transcript { text: text.into(), lang: "ru".into(), looped, parts: vec![] };
        assert!(stands_alone(&t("Привет", false), false));
        assert!(!stands_alone(&t("Привет", false), true));
        assert!(!stands_alone(&t(" ", false), false));
        assert!(!stands_alone(&t("Проверь, пожалуйста, что там с заказом", true), false));
    }

    #[test]
    fn picks_the_listener() {
        assert_eq!(listeners("auto", 2000, true)[0], groq::V3);
        assert_eq!(listeners("auto", 2000, false)[0], groq::TURBO);
        assert_eq!(listeners("auto", 9000, false), [groq::V3, groq::TURBO]);
        assert_eq!(listeners(groq::TURBO, 9000, true)[0], groq::TURBO);
        assert!(limit_message(864).contains("15 min") && limit_message(3).contains("5 s"));
    }
}
