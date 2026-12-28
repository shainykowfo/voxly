//! Groq: распознавание речи (Whisper) и правка текста диктовки.
use crate::quota::{Quota, Seen};
use serde_json::{json, Value};
use std::time::Duration;

/// В отладочной сборке адрес можно подменить: проверка вставки и клавиш не тратит бесплатный лимит.
fn base() -> String {
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("VOXLY_GROQ_URL") {
        return u;
    }
    "https://api.groq.com/openai/v1".into()
}

pub const V3: &str = "whisper-large-v3";
pub const TURBO: &str = "whisper-large-v3-turbo";
/// Порядок по качеству и скорости на реальных диктовках; у каждой модели свой дневной запас.
pub const WRITERS: [&str; 3] = ["qwen/qwen3.8-27b", "openai/gpt-oss-120b", "openai/gpt-oss-20b"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Key,
    Limit,
    Net,
    Server,
}

#[derive(Debug, Clone)]
pub struct Fail {
    pub kind: Kind,
    pub msg: String,
}

impl Fail {
    fn net(e: reqwest::Error) -> Fail {
        let msg = if e.is_timeout() { "Groq didn't answer in time" } else { "No connection to Groq. Check your internet" };
        Fail { kind: Kind::Net, msg: msg.into() }
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().connect_timeout(Duration::from_secs(8)).pool_idle_timeout(Duration::from_secs(300)).build().unwrap()
}

/// Поднять TLS-соединение заранее (пока человек говорит), чтобы распознавание не ждало рукопожатия.
pub async fn warm(c: &reqwest::Client, key: &str) {
    if let Ok(r) = c.get(format!("{}/models", base())).bearer_auth(key).timeout(Duration::from_secs(10)).send().await {
        let _ = r.bytes().await;
    }
}

/// Проверить ключ (для первого запуска и настроек).
pub async fn check_key(c: &reqwest::Client, key: &str) -> Result<(), String> {
    let r = c.get(format!("{}/models", base())).bearer_auth(key).timeout(Duration::from_secs(15)).send().await.map_err(|e| Fail::net(e).msg)?;
    let st = r.status().as_u16();
    let body = r.text().await.unwrap_or_default();
    if st == 200 {
        Ok(())
    } else {
        Err(fail(st, &body).msg)
    }
}

fn fail(status: u16, body: &str) -> Fail {
    let said = serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_default();
    let said: String = said.chars().take(160).collect();
    match status {
        401 | 403 => Fail { kind: Kind::Key, msg: "Groq rejected the key. Add a new one in Settings".into() },
        429 => Fail { kind: Kind::Limit, msg: "Groq limit reached".into() },
        413 => Fail { kind: Kind::Server, msg: "The recording is too long for Groq".into() },
        _ => Fail { kind: Kind::Server, msg: format!("Groq error {status}. {said}").trim().to_string() },
    }
}

async fn read(r: Result<reqwest::Response, reqwest::Error>, model: &str, q: &Quota) -> Result<Value, Fail> {
    let r = r.map_err(Fail::net)?;
    let st = r.status().as_u16();
    q.note(model, Seen::from(st, r.headers()), now_ms());
    let body = r.text().await.map_err(Fail::net)?;
    if st != 200 {
        return Err(fail(st, &body));
    }
    serde_json::from_str(&body).map_err(|e| Fail { kind: Kind::Server, msg: format!("Groq sent an unreadable answer: {e}") })
}

pub struct Transcript {
    pub text: String,
    /// Код языка (ru, de, en…) по ответу Whisper; пусто, если не известен.
    pub lang: String,
    /// Whisper зациклился и повторяет одно и то же.
    pub looped: bool,
    /// Сегменты с временем (секунды) и текстом; выдумки и титры выброшены.
    pub parts: Vec<(f32, f32, String)>,
}

/// Имя языка из verbose_json → код ISO 639-1.
pub fn lang_code(name: &str) -> String {
    let n = name.trim().to_lowercase();
    const MAP: &[(&str, &str)] = &[
        ("russian", "ru"), ("german", "de"), ("english", "en"), ("ukrainian", "uk"), ("belarusian", "be"), ("bulgarian", "bg"), ("serbian", "sr"), ("macedonian", "mk"),
        ("kazakh", "kk"), ("dutch", "nl"), ("afrikaans", "af"), ("luxembourgish", "lb"), ("danish", "da"), ("norwegian", "no"), ("swedish", "sv"), ("yiddish", "yi"),
        ("french", "fr"), ("spanish", "es"), ("italian", "it"), ("portuguese", "pt"), ("polish", "pl"), ("czech", "cs"), ("turkish", "tr"), ("vietnamese", "vi"),
        ("chinese", "zh"), ("japanese", "ja"), ("korean", "ko"), ("nynorsk", "nn"), ("welsh", "cy"), ("latin", "la"), ("slovenian", "sl"), ("slovak", "sk"),
    ];
    if n.len() == 2 {
        return n;
    }
    MAP.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string()).unwrap_or(n)
}

/// Whisper ошибся языком (не из списка) — какой из «моих» ближе всего.
pub fn nearest_allowed(detected: &str, text: &str, allowed: &[String]) -> Option<String> {
    if allowed.is_empty() || detected.is_empty() || allowed.iter().any(|a| a == detected) {
        return None;
    }
    let has = |c: &str| allowed.iter().any(|a| a == c);
    let cyr = text.chars().filter(|c| ('\u{0400}'..='\u{04FF}').contains(c)).count();
    let lat = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if has("ru") && (["uk", "be", "bg", "sr", "mk", "kk"].contains(&detected) || cyr > lat) {
        return Some("ru".into());
    }
    if has("de") && ["nl", "af", "lb", "da", "no", "nn", "sv", "yi"].contains(&detected) {
        return Some("de".into());
    }
    if has("en") {
        return Some("en".into());
    }
    allowed.first().cloned()
}

/// Ответ Whisper без кусков, которые он придумал на тишине.
fn parse(v: &Value, lang: &str) -> Transcript {
    let empty = vec![];
    let segs = v["segments"].as_array().unwrap_or(&empty);
    let num = |s: &Value, k: &str| s[k].as_f64().unwrap_or(0.0);
    let made_up = |s: &Value| {
        let quiet = num(s, "no_speech_prob");
        let sure = num(s, "avg_logprob");
        (quiet > 0.6 && sure < -0.8) || (quiet > 0.3 && crate::text::is_hallucination(s["text"].as_str().unwrap_or("")))
    };
    let full = v["text"].as_str().unwrap_or("").trim().to_string();
    let mut parts: Vec<(f32, f32, String)> = vec![];
    for s in segs {
        if made_up(s) {
            continue;
        }
        let raw = s["text"].as_str().unwrap_or("");
        let clean = crate::text::drop_subtitles(raw);
        let clean = clean.trim();
        if clean.is_empty() {
            continue;
        }
        parts.push((num(s, "start") as f32, num(s, "end") as f32, clean.to_string()));
    }
    let assembled = if segs.is_empty() {
        full
    } else {
        parts.iter().map(|p| p.2.as_str()).collect::<Vec<_>>().join(" ").trim().to_string()
    };
    let text = crate::text::drop_subtitles(&assembled).trim().to_string();
    Transcript {
        text,
        lang: lang_code(v["language"].as_str().unwrap_or(lang)),
        looped: segs.iter().any(|s| num(s, "compression_ratio") > 2.8),
        parts,
    }
}

pub async fn transcribe(c: &reqwest::Client, key: &str, flac: Vec<u8>, lang: &str, prompt: &str, model: &str, q: &Quota) -> Result<Transcript, Fail> {
    let secs = 20 + flac.len() as u64 / 60_000;
    let part = reqwest::multipart::Part::bytes(flac).file_name("audio.flac").mime_str("audio/flac").unwrap();
    let mut form = reqwest::multipart::Form::new().part("file", part).text("model", model.to_string()).text("response_format", "verbose_json").text("temperature", "0");
    if !lang.is_empty() {
        form = form.text("language", lang.to_string());
    }
    if !prompt.is_empty() {
        form = form.text("prompt", prompt.to_string());
    }
    let r = c.post(format!("{}/audio/transcriptions", base())).bearer_auth(key).multipart(form).timeout(Duration::from_secs(secs)).send().await;
    Ok(parse(&read(r, model, q).await?, lang))
}

/// Один вопрос модели. max_tokens входит в минутный лимит, поэтому не просим лишнего.
pub async fn write(c: &reqwest::Client, key: &str, model: &str, system: &str, user: &str, max_tokens: u32, wait: Duration, q: &Quota) -> Result<String, Fail> {
    let mut body = json!({
        "model": model,
        "temperature": 0,
        "max_completion_tokens": max_tokens,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]
    });
    body["reasoning_effort"] = json!(if model.contains("gpt-oss") { "low" } else { "none" });
    let r = c.post(format!("{}/chat/completions", base())).bearer_auth(key).json(&body).timeout(wait).send().await;
    let v = read(r, model, q).await?;
    let choice = &v["choices"][0];
    if choice["finish_reason"] == "length" {
        return Err(Fail { kind: Kind::Server, msg: "the text was cut off".into() });
    }
    Ok(unwrap(choice["message"]["content"].as_str().unwrap_or("")))
}

/// Модель иногда возвращает размышления, теги или кавычки вокруг ответа.
fn unwrap(s: &str) -> String {
    let s = match (s.find("<think>"), s.rfind("</think>")) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &s[..a], &s[b + 8..]),
        _ => s.to_string(),
    };
    let t = s.replace("<t>", "").replace("</t>", "");
    let t = t.trim();
    for (a, b) in [('"', '"'), ('«', '»'), ('„', '“'), ('“', '”')] {
        if let Some(x) = t.strip_prefix(a).and_then(|x| x.strip_suffix(b)) {
            if !x.contains(a) && !x.contains(b) {
                return x.trim().to_string();
            }
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps() {
        assert_eq!(unwrap("<t>Hi there.</t>"), "Hi there.");
        assert_eq!(unwrap("\"Hello\""), "Hello");
        assert_eq!(unwrap("\"ok\" is what he said, \"ok\""), "\"ok\" is what he said, \"ok\"");
        assert_eq!(unwrap("<think>x</think>Answer"), "Answer");
    }

    #[test]
    fn langs() {
        let allowed: Vec<String> = vec!["ru".into(), "de".into(), "en".into()];
        assert_eq!(lang_code("Russian"), "ru");
        assert_eq!(nearest_allowed("uk", "привіт", &allowed).as_deref(), Some("ru"));
        assert_eq!(nearest_allowed("nl", "ich bin", &allowed).as_deref(), Some("de"));
        assert_eq!(nearest_allowed("ru", "привет", &allowed), None);
        assert_eq!(nearest_allowed("fr", "bonjour", &allowed).as_deref(), Some("en"));
    }

    #[test]
    fn drops_invented_segments() {
        let v = json!({"text": "Купи молоко. Спасибо за просмотр!", "language": "Russian", "segments": [
            {"text": " Купи молоко.", "no_speech_prob": 0.01, "avg_logprob": -0.2, "compression_ratio": 1.1},
            {"text": " Спасибо за просмотр!", "no_speech_prob": 0.45, "avg_logprob": -0.5, "compression_ratio": 1.0}]});
        let t = parse(&v, "");
        assert_eq!((t.text.as_str(), t.lang.as_str(), t.looped), ("Купи молоко.", "ru", false));
        let v = json!({"text": "да да да", "segments": [{"text": "да да да", "compression_ratio": 6.0}]});
        assert!(parse(&v, "ru").looped);
    }

    #[test]
    fn errors_say_what_to_do() {
        assert_eq!(fail(401, "").kind, Kind::Key);
        assert_eq!(fail(429, "{}").kind, Kind::Limit);
        assert!(fail(500, r#"{"error":{"message":"boom"}}"#).msg.contains("boom"));
    }
}
