//! Запросы окна Voxly: состояние, настройки, история, микрофон, обновления.
use crate::flow::{self, Phase};
use crate::history::{self, HistoryItem};
use crate::settings::{self, Settings};
use crate::{audio, clip, compose, groq, hook, log, secret, text, updates, winutil, Core, CoreRef};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

#[tauri::command]
pub async fn call(app: AppHandle, core: tauri::State<'_, CoreRef>, cmd: String, args: Value) -> Result<Value, String> {
    let core: CoreRef = core.inner().clone();
    run(&app, &core, &cmd, &args).await
}

fn show(i: &HistoryItem) -> Value {
    json!({"id": i.id, "ts": i.ts, "kind": i.kind, "text": i.text, "raw": i.raw, "app": i.app, "app_path": i.app_path, "style": i.style, "lang": i.lang, "words": i.words,
        "duration_ms": i.duration_ms, "latency_ms": i.latency_ms, "status": i.status, "error": i.error, "audio": i.audio, "letter": i.letter, "edited": i.edited})
}

fn state(core: &Core) -> Value {
    let now = groq::now_ms();
    let limits = |list: &[&str]| list.iter().map(|m| json!({"model": m, "left": core.quota.left(m, now).map(|x| x.0), "limit": core.quota.left(m, now).map(|x| x.1)})).collect::<Vec<_>>();
    json!({
        "settings": core.s(), "has_key": !core.key().is_empty(), "own_ready": core.local.installed(), "version": env!("CARGO_PKG_VERSION"), "mics": audio::list_inputs(), "autostart": winutil::autostart_enabled(),
        "perms": winutil::permissions(), "limits": {"listen": limits(&[groq::V3, groq::TURBO]), "edit": limits(&groq::WRITERS)}, "dir": core.dir.display().to_string(),
        // рядом лежат настройки 0.3: человек обновился и не знает, куда делся агент
        "upgraded": (1..5).any(|v| core.dir.join(format!("settings.v{v}.json")).exists()),
    })
}

fn validate(s: &Settings) -> Result<(), String> {
    let h = &s.hotkeys;
    if h.dictate.trim().is_empty() {
        return Err("The dictation shortcut can't be empty".into());
    }
    let norm = |k: &str| k.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    for (name, k) in [("Dictate", &h.dictate), ("Hands-free", &h.handsfree), ("Paste last text", &h.paste_last)] {
        if k.trim().is_empty() {
            continue;
        }
        if !hook::safe_combo(k) {
            return Err(format!("{name}: \"{k}\" would fire while you type. Hold Ctrl or Alt with it"));
        }
    }
    // Dictate и Hands-free могут делить одну клавишу; Paste last text не делит ни с кем.
    let paste = norm(&h.paste_last);
    if !paste.is_empty() {
        for (name, k) in [("Dictate", &h.dictate), ("Hands-free", &h.handsfree)] {
            if !k.trim().is_empty() && norm(k) == paste {
                return Err(format!("{name} and Paste last text use the same shortcut"));
            }
        }
    }
    Ok(())
}

/// Сохранить настройки и сразу применить.
fn accept(app: &AppHandle, core: &CoreRef, next: Settings) -> Result<Value, String> {
    validate(&next)?;
    let prev = core.s();
    if next.autostart != prev.autostart {
        winutil::set_autostart(next.autostart)?;
    }
    *core.settings.lock().unwrap() = next.clone();
    core.save("settings.json", &next);
    flow::apply_settings(core);
    if !next.store_history && prev.store_history {
        clear_history(core); // хранение выключено — с диска сразу убираем
    }
    if (next.pill_idle != prev.pill_idle || next.pill_position != prev.pill_position) && *core.phase.lock().unwrap() == Phase::Idle {
        flow::overlay(app, core, "hidden", "", false);
    }
    let _ = app.emit("settings-changed", ());
    Ok(state(core))
}

fn clear_history(core: &Core) {
    core.trash.lock().unwrap().clear();
    core.history.lock().unwrap().clear();
    core.save("history.json", &Vec::<HistoryItem>::new());
    let _ = std::fs::remove_dir_all(core.dir.join("audio"));
}

fn parse(v: &Value) -> Result<Settings, String> {
    let mut s: Settings = serde_json::from_value(v.clone()).map_err(|e| format!("This is not a Voxly settings file: {e}"))?;
    s.sanitize();
    Ok(s)
}

async fn run(app: &AppHandle, core: &CoreRef, cmd: &str, args: &Value) -> Result<Value, String> {
    let id = args["id"].as_u64().unwrap_or(0);
    let str = |k: &str| args[k].as_str().unwrap_or("").to_string();
    match cmd {
        "state" => Ok(state(core)),
        "settings_set" => {
            // до приведения в порядок: негодное сочетание — это ошибка, а не повод молча поставить другое
            let raw: Settings = serde_json::from_value(args["settings"].clone()).map_err(|e| e.to_string())?;
            validate(&raw)?;
            accept(app, core, parse(&args["settings"])?)
        }
        "settings_export" => {
            let dir = app.path().download_dir().or_else(|_| app.path().document_dir()).map_err(|e| e.to_string())?;
            let file = dir.join(format!("voxly-settings-{}.json", chrono::Local::now().format("%Y-%m-%d")));
            std::fs::write(&file, serde_json::to_vec_pretty(&core.s()).unwrap_or_default()).map_err(|e| e.to_string())?;
            Ok(json!(file.display().to_string()))
        }
        "settings_import" => {
            let v: Value = serde_json::from_str(str("text").trim_start_matches('\u{feff}')).map_err(|_| "This is not a Voxly settings file")?;
            if !v["hotkeys"].is_object() && !v["styles"].is_array() {
                return Err("This is not a Voxly settings file".into());
            }
            let mut s: Settings = serde_json::from_value(v).map_err(|e| format!("This is not a Voxly settings file: {e}"))?;
            s.migrate();
            s.onboarded = true;
            accept(app, core, s)
        }
        "settings_reset" => {
            // словарь и сниппеты человек набирал сам — их не трогаем
            let old = core.s();
            accept(app, core, Settings { onboarded: true, dictionary: old.dictionary, snippets: old.snippets, ..Default::default() })
        }
        "styles_default" => Ok(json!(settings::default_styles())),
        "wipe" => {
            clear_history(core);
            // вместе с тем, что осталось от прежних версий: копии настроек, журналы, буфер обмена 0.3
            for f in std::fs::read_dir(&core.dir).into_iter().flatten().flatten().map(|f| f.path()) {
                if f.extension().and_then(|e| e.to_str()).is_some_and(|e| ["json", "log", "tmp", "broken"].contains(&e)) {
                    let _ = std::fs::remove_file(&f);
                }
            }
            let _ = std::fs::remove_dir_all(core.dir.join("clips"));
            *core.stats.lock().unwrap() = Default::default();
            secret::delete_all();
            core.set_key(String::new());
            accept(app, core, Settings { autostart: core.s().autostart, ..Default::default() })
        }
        "key_set" => {
            let k = str("key").trim().to_string();
            if !secret::looks_valid(&k) {
                return Err("This doesn't look like a Groq key. It starts with gsk_".into());
            }
            groq::check_key(&core.http, &k).await?;
            secret::write(&k)?;
            core.set_key(k);
            log::log("groq key saved");
            Ok(state(core))
        }
        "key_clear" => {
            secret::delete();
            core.set_key(String::new());
            Ok(state(core))
        }
        "home" => {
            let st = core.stats.lock().unwrap().clone();
            let h = core.history.lock().unwrap();
            let midnight = chrono::Local::now().date_naive().and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(chrono::Local).earliest()).map(|t| t.timestamp_millis()).unwrap_or(i64::MAX);
            let mut day: Vec<Value> = h.iter().take_while(|i| i.ts >= midnight).filter(|i| i.words > 0).take(120).map(|i| json!({"id": i.id, "ts": i.ts, "words": i.words})).collect();
            day.reverse();
            Ok(json!({"today": st.words_today(), "words": st.total_words, "saved_min": st.saved_min(), "day": day, "recent": h.iter().take(30).map(show).collect::<Vec<_>>()}))
        }
        "history" => {
            let limit = args["limit"].as_u64().unwrap_or(200) as usize;
            let h = core.history.lock().unwrap();
            let found = history::search(&h, &str("q"));
            Ok(json!({"total": h.len(), "found": found.len(), "items": found.into_iter().take(limit).map(show).collect::<Vec<_>>()}))
        }
        // программы, в которые уже диктовали: их предлагаем при настройке стилей
        "apps" => {
            let mut n: std::collections::HashMap<String, usize> = Default::default();
            for i in core.history.lock().unwrap().iter().filter(|i| !i.app.is_empty()) {
                *n.entry(i.app.to_lowercase()).or_default() += 1;
            }
            let mut v: Vec<(String, usize)> = n.into_iter().filter(|(a, _)| a != "voxly.exe").collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            Ok(json!(v.into_iter().map(|(a, _)| a).collect::<Vec<_>>()))
        }
        "history_delete" => {
            let ids: Vec<u64> = args["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).collect()).unwrap_or_default();
            core.empty_trash();
            {
                let mut h = core.history.lock().unwrap();
                let (gone, left) = std::mem::take(&mut *h).into_iter().partition(|i| ids.contains(&i.id));
                *h = left;
                *core.trash.lock().unwrap() = gone;
                core.save("history.json", &*h);
            }
            // записи голоса стираем, когда отменить уже нельзя
            let core = core.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(12));
                let same = core.trash.lock().unwrap().first().is_some_and(|i| ids.contains(&i.id));
                if same {
                    core.empty_trash();
                }
            });
            Ok(Value::Null)
        }
        "history_undo" => {
            let mut h = core.history.lock().unwrap();
            h.append(&mut core.trash.lock().unwrap());
            h.sort_by_key(|i| std::cmp::Reverse(i.ts));
            core.save("history.json", &*h);
            Ok(Value::Null)
        }
        "history_clear" => {
            clear_history(core);
            let _ = app.emit("history-changed", ());
            Ok(Value::Null)
        }
        "history_copy" => {
            let i = core.item(id)?;
            clip::copy_text(if args["raw"].as_bool().unwrap_or(false) { &i.raw } else { &i.text })?;
            Ok(Value::Null)
        }
        "history_paste" => {
            let t = core.item(id)?.text;
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.minimize();
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
            flow::paste_ready(app, core, &t).await;
            Ok(Value::Null)
        }
        // исправленный текст сохраняем и предлагаем слова, которые стоит запомнить
        "history_fix" => {
            let new = str("text").trim().to_string();
            if new.is_empty() {
                return Err("The text is empty".into());
            }
            let mut i = core.item(id)?;
            let known = core.s().dictionary;
            let learn: Vec<Value> = compose::corrections(&i.text, &new)
                .into_iter()
                .filter(|(f, t)| !known.iter().any(|d| d.from.to_lowercase() == f.to_lowercase() && d.term == *t))
                .map(|(f, t)| json!({"from": f, "term": t}))
                .collect();
            i.text = new;
            i.words = text::count_words(&i.text);
            i.edited = true;
            core.update_item(i.clone());
            let _ = app.emit("history-changed", ());
            Ok(json!({"item": show(&i), "learn": learn}))
        }
        "history_retry" => Ok(show(&flow::retry(app, core, id).await?)),
        "history_audio" => {
            use base64::Engine;
            let b = std::fs::read(core.dir.join("audio").join(format!("{id}.wav"))).map_err(|_| "The recording is no longer there")?;
            Ok(json!(format!("data:audio/wav;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))))
        }
        "learn" => {
            let (from, term) = (str("from").trim().to_string(), str("term").trim().to_string());
            if term.is_empty() {
                return Err("The word is empty".into());
            }
            core.update_settings(|s| {
                s.dictionary.retain(|d| from.is_empty() || d.from.to_lowercase() != from.to_lowercase());
                s.dictionary.insert(0, settings::DictEntry { term, from });
            });
            let _ = app.emit("settings-changed", ());
            Ok(state(core))
        }
        "icon" => {
            let path = str("path");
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
            hook::capture_start();
            Ok(Value::Null)
        }
        "capture_cancel" => {
            hook::capture_cancel();
            Ok(Value::Null)
        }
        "mic_start" => {
            if core.recording() {
                return Err("Voxly is recording right now".into());
            }
            core.recorder.start(Some(str("device")).filter(|s| !s.is_empty()))?;
            core.mic_test.store(true, Ordering::Relaxed);
            Ok(Value::Null)
        }
        "mic_level" => Ok(json!(f32::from_bits(audio::LEVEL.load(Ordering::Relaxed)))),
        "mic_stop" => {
            if core.mic_test.swap(false, Ordering::Relaxed) && !core.recording() {
                let _ = core.recorder.stop();
            }
            Ok(Value::Null)
        }
        "local_status" => Ok(json!(core.local.status())),
        "local_install" => {
            if !core.local.is_busy() {
                let (app, core) = (app.clone(), core.clone());
                tauri::async_runtime::spawn(async move {
                    let last = std::sync::Mutex::new(std::time::Instant::now());
                    let send = |core: &CoreRef| {
                        let _ = app.emit("local-progress", core.local.status());
                    };
                    let r = core.local.install(&core.http, |_, _| {
                        let mut t = last.lock().unwrap();
                        if t.elapsed().as_millis() >= 200 {
                            *t = std::time::Instant::now();
                            send(&core);
                        }
                    }).await;
                    log::log(&format!("speech model: {}", r.err().unwrap_or_else(|| "installed".into())));
                    send(&core);
                });
            }
            Ok(json!(core.local.status()))
        }
        "local_cancel" => {
            core.local.cancel_install();
            Ok(Value::Null)
        }
        "local_remove" => {
            let c = core.clone();
            tauri::async_runtime::spawn_blocking(move || c.local.remove()).await.map_err(|e| e.to_string())?;
            Ok(json!(core.local.status()))
        }
        "open_url" => {
            let url = str("url");
            if !url.starts_with("https://") {
                return Err("Only https links".into());
            }
            winutil::open_url(&url)?;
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
            winutil::ask_permission();
            Ok(Value::Null)
        }
        "onboarded" => {
            core.update_settings(|s| s.onboarded = true);
            Ok(state(core))
        }
        "win" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = match str("action").as_str() {
                    "min" => w.minimize(),
                    "max" if w.is_maximized().unwrap_or(false) => w.unmaximize(),
                    "max" => w.maximize(),
                    _ => w.close(),
                };
            }
            Ok(Value::Null)
        }
        _ => Err(format!("unknown command {cmd}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_are_checked() {
        let mut s = Settings::default();
        assert!(validate(&s).is_ok());
        // Hands-free на той же клавише, что и Dictate, — можно (без учёта регистра и пробелов)
        s.hotkeys.handsfree = " ralt ".into();
        assert!(validate(&s).is_ok());
        // Paste last text не делит клавишу ни с Dictate, ни с Hands-free
        s.hotkeys.paste_last = "RAlt".into();
        assert!(validate(&s).unwrap_err().contains("same shortcut"));
        s.hotkeys.handsfree = "RAlt+Space".into();
        s.hotkeys.paste_last = " ralt + space ".into();
        assert!(validate(&s).unwrap_err().contains("same shortcut"));
        s.hotkeys.paste_last = "K".into();
        assert!(validate(&s).unwrap_err().contains("while you type"));
        s.hotkeys = settings::Hotkeys { dictate: String::new(), ..Default::default() };
        assert!(validate(&s).is_err());
    }
}
