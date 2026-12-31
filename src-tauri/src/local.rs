//! Распознавание речи на этом компьютере: GigaAM-v4 (ru+en, с пунктуацией) через sherpa-onnx.
//! Модель скачивается по просьбе человека из Settings, лежит в `<dir>/models/giga-v4/`,
//! загружается в отдельном потоке по первому запросу и выгружается после 10 минут простоя.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-transducer-punct-giga-am-v4-ru-en-2026-11-28.tar.bz2";
const SHA256: &str = "e4221f872c942dd8b552df3c855eb7a7a01ab11893a0aceae7578bef2b5b2b23";
const TOTAL: u64 = 166_999_918;
pub const SIZE_MB: u64 = 167;
/// Через сколько простоя без распознавания модель выгружается из памяти: пока памяти вдоволь, держим её наготове дольше.
fn idle() -> Duration {
    Duration::from_secs(if free_memory_gb() > 3.0 { 60 * 60 } else { 10 * 60 })
}

#[cfg(windows)]
fn free_memory_gb() -> f64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return 0.0;
    }
    m.ullAvailPhys as f64 / (1u64 << 30) as f64
}

#[cfg(not(windows))]
fn free_memory_gb() -> f64 {
    0.0
}

const FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"];
const SAMPLE_RATE: usize = 16_000;
/// Запись длиннее режется по паузам: ищем самую длинную в окне 10–30 с.
const MAX_SECS: usize = 30;
const MIN_SECS: usize = 10;
/// Кадр 20 мс.
const FRAME: usize = 320;
const CANCELLED: &str = "Download cancelled";
const NO_START: &str = "Could not start the download";
const BROKEN: &str = "The download was interrupted";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
    /// exp от среднего ys_log_probs по кусочкам слова.
    pub sure: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Heard {
    pub text: String,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub installed: bool,
    pub busy: bool,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    pub size_mb: u64,
}

struct Progress {
    busy: bool,
    done: u64,
    total: u64,
    error: Option<String>,
}

enum Job {
    Prepare,
    Transcribe(Vec<f32>, tokio::sync::oneshot::Sender<Result<Heard, String>>),
    Unload(SyncSender<()>),
}

struct Inner {
    models: PathBuf,
    model_dir: PathBuf,
    url: String,
    sha: String,
    total: u64,
    progress: Mutex<Progress>,
    cancel: AtomicBool,
    tx: Mutex<Sender<Job>>,
}

pub struct Local {
    /// Сколько раз подряд продолжать загрузку самим, если связь оборвалась.
    retries: u32,
    inner: Arc<Inner>,
}

impl Local {
    pub fn new(dir: &Path) -> Local {
        let models = dir.join("models");
        let mut l = Local::with_source(&models, URL.to_string(), SHA256.to_string(), TOTAL);
        l.retries = 6;
        l
    }

    fn with_source(models: &Path, url: String, sha: String, total: u64) -> Local {
        let model_dir = models.join("giga-v4");
        let (tx, rx) = mpsc::channel();
        let engine_dir = model_dir.clone();
        // обычный приоритет потока, как у остальных потоков Voxly
        let _ = std::thread::Builder::new().name("voxly-local-asr".into()).spawn(move || engine(engine_dir, rx));
        Local {
            retries: 0,
            inner: Arc::new(Inner {
                models: models.to_path_buf(),
                model_dir,
                url,
                sha,
                total,
                progress: Mutex::new(Progress { busy: false, done: 0, total, error: None }),
                cancel: AtomicBool::new(false),
                tx: Mutex::new(tx),
            }),
        }
    }

    fn model_dir(&self) -> PathBuf {
        self.inner.model_dir.clone()
    }

    fn part(&self) -> PathBuf {
        self.inner.models.join("giga-v4.download")
    }

    /// Все четыре файла модели на месте и не пустые.
    pub fn installed(&self) -> bool {
        FILES.iter().all(|f| fs::metadata(self.inner.model_dir.join(f)).map(|m| m.is_file() && m.len() > 0).unwrap_or(false))
    }

    pub fn status(&self) -> Status {
        let p = self.inner.progress.lock().unwrap();
        Status {
            installed: self.installed(),
            busy: p.busy,
            done: p.done,
            total: p.total,
            error: p.error.clone(),
            size_mb: SIZE_MB,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.inner.progress.lock().unwrap().busy
    }

    /// Скачать модель и поставить её на место. Прерванная загрузка продолжается с места (Range).
    pub async fn install(&self, http: &reqwest::Client, progress: impl Fn(u64, u64)) -> Result<(), String> {
        if self.installed() {
            return Ok(());
        }
        {
            let mut p = self.inner.progress.lock().unwrap();
            if p.busy {
                return Err("Download is already in progress".into());
            }
            p.busy = true;
            p.error = None;
            p.total = self.inner.total;
            let have = fs::metadata(self.part()).map(|m| m.len()).unwrap_or(0);
            p.done = if have < self.inner.total { have } else { 0 };
        }
        self.inner.cancel.store(false, Ordering::SeqCst);
        let size = || fs::metadata(self.part()).map(|m| m.len()).unwrap_or(0);
        let (mut tries, mut had) = (0, size());
        let r = loop {
            let r = self.install_inner(http, &progress).await;
            let network = r.as_ref().is_err_and(|e| e.starts_with(NO_START) || e.starts_with(BROKEN));
            if !network || self.inner.cancel.load(Ordering::SeqCst) {
                break r;
            }
            // GitHub нередко рвёт связь: пока файл растёт, счёт попыток начинаем заново
            if size() > had {
                (tries, had) = (0, size());
            }
            if tries >= self.retries {
                break r;
            }
            tries += 1;
            crate::log::log(&format!("speech model: retry {tries} at {had} bytes"));
            tokio::time::sleep(Duration::from_secs(1 << tries.min(4))).await;
        };
        {
            let mut p = self.inner.progress.lock().unwrap();
            p.busy = false;
            match &r {
                Ok(()) => {
                    p.error = None;
                    p.total = self.inner.total;
                    p.done = p.total;
                }
                Err(e) if e == CANCELLED || self.inner.cancel.load(Ordering::SeqCst) => {
                    // человек сам отменил — это не ошибка, недокачанная часть остаётся для продолжения
                    p.error = None;
                    p.total = self.inner.total;
                    p.done = fs::metadata(self.part()).map(|m| m.len()).unwrap_or(0).min(p.total);
                }
                Err(e) => p.error = Some(e.clone()),
            }
        }
        r
    }

    /// Прервать идущую загрузку. Недокачанный архив остаётся, следующий запуск продолжит его.
    pub fn cancel_install(&self) {
        self.inner.cancel.store(true, Ordering::SeqCst);
    }

    /// Выгрузить модель из памяти и удалить только папку `models/giga-v4`.
    pub fn remove(&self) {
        self.cancel_install();
        let (ack, rx) = mpsc::sync_channel(0);
        if self.inner.tx.lock().unwrap().send(Job::Unload(ack)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(5));
        }
        let _ = fs::remove_dir_all(&self.inner.model_dir);
        let mut p = self.inner.progress.lock().unwrap();
        if !p.busy {
            p.error = None;
            p.done = 0;
            p.total = self.inner.total;
        }
    }

    /// Загрузить модель заранее, не дожидаясь диктовки.
    pub fn prepare(&self) {
        if !self.installed() {
            return;
        }
        if let Ok(tx) = self.inner.tx.lock() {
            let _ = tx.send(Job::Prepare);
        }
    }

    pub async fn transcribe(&self, samples: Vec<f32>) -> Result<Heard, String> {
        if !self.installed() {
            return Err("The speech model is not downloaded".into());
        }
        if samples.is_empty() {
            return Ok(Heard::default());
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.inner
            .tx
            .lock()
            .unwrap()
            .send(Job::Transcribe(samples, tx))
            .map_err(|_| "Speech recognition is not available".to_string())?;
        rx.await.map_err(|_| "Speech recognition stopped".to_string())?
    }

    async fn install_inner(&self, http: &reqwest::Client, progress: &impl Fn(u64, u64)) -> Result<(), String> {
        fs::create_dir_all(&self.inner.models).map_err(|e| format!("Could not create the model folder: {e}"))?;
        let part = self.part();
        let mut total = self.inner.total;
        let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let mut hasher: Option<Sha256> = None;
        let mut complete = false;

        if have > 0 {
            if have == total {
                let (h, _) = hash_file_async(part.clone()).await?;
                if hex(&h.finalize()).eq_ignore_ascii_case(&self.inner.sha) {
                    complete = true;
                } else {
                    let _ = fs::remove_file(&part);
                    have = 0;
                }
            } else if have > total {
                let _ = fs::remove_file(&part);
                have = 0;
            }
        }

        if !complete {
            let mut attempts = 0;
            loop {
                attempts += 1;
                if self.inner.cancel.load(Ordering::SeqCst) {
                    return Err(CANCELLED.into());
                }
                let mut req = http.get(&self.inner.url);
                if have > 0 {
                    req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
                }
                let resp = req.send().await.map_err(|e| format!("{NO_START}: {}. Check your internet and try again", net_msg(&e)))?;
                let status = resp.status().as_u16();
                if status == 416 && have > 0 {
                    // сервер не принял Range — начинаем файл заново
                    drop(resp);
                    let _ = fs::remove_file(&part);
                    have = 0;
                    if attempts >= 2 {
                        return Err("The download could not be started. Try again".into());
                    }
                    continue;
                }
                if status != 200 && status != 206 {
                    return Err(format!("Download failed (HTTP {status}). Try again later"));
                }
                let (mut file, mut h) = if status == 206 && have > 0 {
                    let (h, len) = hash_file_async(part.clone()).await?;
                    if len != have {
                        let _ = fs::remove_file(&part);
                        have = 0;
                        if attempts >= 2 {
                            return Err("Could not continue the download. Try again".into());
                        }
                        continue;
                    }
                    if let Some(t) = resp
                        .headers()
                        .get(reqwest::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.rsplit('/').next())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                    {
                        total = t;
                    }
                    let f = fs::OpenOptions::new().append(true).open(&part).map_err(|e| format!("Could not save the download: {e}"))?;
                    (f, h)
                } else {
                    if status == 200 {
                        if let Some(len) = resp.content_length() {
                            if len > 0 {
                                total = len;
                            }
                        }
                    } else if have == 0 {
                        if let Some(len) = resp.content_length() {
                            if len > 0 {
                                total = len;
                            }
                        }
                    }
                    have = 0;
                    let f = File::create(&part).map_err(|e| format!("Could not save the download: {e}"))?;
                    (f, Sha256::new())
                };
                {
                    let mut p = self.inner.progress.lock().unwrap();
                    p.total = total;
                    p.done = have;
                }
                progress(have, total);
                let res = stream_to_file(&self.inner, resp, &mut file, &mut h, &mut have, total, progress).await;
                let _ = file.flush();
                if let Err(e) = res {
                    return Err(e);
                }
                hasher = Some(h);
                break;
            }
        }

        let digest = match hasher {
            Some(h) => hex(&h.finalize()),
            None => hex(&hash_file_async(part.clone()).await?.0.finalize()),
        };
        if !digest.eq_ignore_ascii_case(&self.inner.sha) {
            let _ = fs::remove_file(&part);
            {
                let mut p = self.inner.progress.lock().unwrap();
                p.done = 0;
                p.total = self.inner.total;
            }
            return Err("The downloaded model is damaged (checksum mismatch). Try again".into());
        }
        if self.inner.cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        progress(total.max(self.inner.total), total.max(self.inner.total));

        let part2 = part.clone();
        let models = self.inner.models.clone();
        let final_dir = self.model_dir();
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || unpack(&part2, &models, &final_dir, &inner.cancel)).await.map_err(|e| format!("Could not unpack the speech model: {e}"))??;
        let _ = fs::remove_file(&part);
        Ok(())
    }
}

async fn stream_to_file(
    inner: &Inner,
    mut resp: reqwest::Response,
    file: &mut File,
    hasher: &mut Sha256,
    have: &mut u64,
    total: u64,
    progress: &impl Fn(u64, u64),
) -> Result<(), String> {
    loop {
        if inner.cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        let chunk = match resp.chunk().await {
            Ok(Some(c)) => c,
            Ok(None) => return Ok(()),
            Err(e) => return Err(format!("{BROKEN}: {}. Try again to continue", net_msg(&e))),
        };
        if chunk.is_empty() {
            continue;
        }
        file.write_all(&chunk).map_err(|e| format!("Could not save the download: {e}"))?;
        hasher.update(&chunk);
        *have += chunk.len() as u64;
        {
            let mut p = inner.progress.lock().unwrap();
            p.done = *have;
            p.total = total;
        }
        progress(*have, total);
    }
}

fn net_msg(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "the server did not answer in time".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.to_string()
    }
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

/// Хеш уже скачанной части и её длина.
async fn hash_file_async(path: PathBuf) -> Result<(Sha256, u64), String> {
    tokio::task::spawn_blocking(move || -> Result<(Sha256, u64), String> {
        let mut f = File::open(&path).map_err(|e| format!("Could not read the downloaded file: {e}"))?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut len = 0u64;
        loop {
            let k = f.read(&mut buf).map_err(|e| format!("Could not read the downloaded file: {e}"))?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            len += k as u64;
        }
        Ok((h, len))
    })
    .await
    .map_err(|e| format!("Could not read the downloaded file: {e}"))?
}

fn unpack(part: &Path, models: &Path, final_dir: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let tmp = models.join(format!("giga-v4.tmp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("Could not unpack the speech model: {e}"))?;
    let res = (|| -> Result<(), String> {
        let file = File::open(part).map_err(|e| format!("Could not open the downloaded archive: {e}"))?;
        let decoder = bzip2::read::BzDecoder::new(file);
        let mut archive = tar::Archive::new(decoder);
        archive.unpack(&tmp).map_err(|e| format!("Could not unpack the speech model: {e}"))?;

        // внутри архива одна папка с файлами модели (или файлы прямо в корне)
        let mut found: Option<PathBuf> = None;
        let mut stack = vec![tmp.clone()];
        while let Some(d) = stack.pop() {
            if FILES.iter().all(|f| d.join(f).is_file()) {
                found = Some(d);
                break;
            }
            if let Ok(rd) = fs::read_dir(&d) {
                for e in rd.flatten() {
                    if e.path().is_dir() {
                        stack.push(e.path());
                    }
                }
            }
        }
        let src = found.ok_or_else(|| "The downloaded archive does not contain the speech model".to_string())?;
        for f in FILES {
            if fs::metadata(src.join(f)).map(|m| m.len()).unwrap_or(0) == 0 {
                return Err("The downloaded model is incomplete. Try again".into());
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        if final_dir.exists() {
            fs::remove_dir_all(final_dir).map_err(|e| format!("Could not replace the speech model: {e}"))?;
        }
        // одно переименование ставит готовую модель на место
        fs::rename(&src, final_dir).map_err(|e| format!("Could not install the speech model: {e}"))?;
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    res
}

fn threads() -> i32 {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) as i32;
    (n / 2).clamp(2, 4)
}

fn load(dir: &Path) -> Result<OfflineRecognizer, String> {
    let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.transducer = OfflineTransducerModelConfig { encoder: Some(p("encoder.int8.onnx")), decoder: Some(p("decoder.onnx")), joiner: Some(p("joiner.onnx")) };
    config.model_config.tokens = Some(p("tokens.txt"));
    config.model_config.model_type = Some("nemo_transducer".into());
    config.model_config.num_threads = threads();
    OfflineRecognizer::create(&config).ok_or_else(|| "Could not load the speech model".to_string())
}

fn engine(dir: PathBuf, rx: Receiver<Job>) {
    let mut model: Option<OfflineRecognizer> = None;
    let mut last = Instant::now();
    loop {
        let wait = if model.is_some() { idle().saturating_sub(last.elapsed()).min(Duration::from_secs(10 * 60)) } else { Duration::from_secs(3600) };
        match rx.recv_timeout(wait) {
            Ok(Job::Prepare) => {
                if model.is_none() {
                    match load(&dir) {
                        Ok(r) => model = Some(r),
                        Err(e) => crate::log::log(&format!("local model: {e}")),
                    }
                }
                last = Instant::now();
            }
            Ok(Job::Transcribe(samples, reply)) => {
                // текст уже пришёл от Whisper: не задерживаем следующую диктовку
                if reply.is_closed() {
                    continue;
                }
                if model.is_none() {
                    match load(&dir) {
                        Ok(r) => model = Some(r),
                        Err(e) => {
                            let _ = reply.send(Err(e));
                            continue;
                        }
                    }
                }
                let r = match model.as_ref() {
                    Some(rec) => recognize(rec, &samples),
                    None => Err("Could not load the speech model".into()),
                };
                last = Instant::now();
                let _ = reply.send(r);
            }
            Ok(Job::Unload(ack)) => {
                // сначала отпускаем модель (файлы больше не открыты), потом отвечаем
                model = None;
                let _ = ack.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                // проверяем раз в 10 минут: памяти могло стать меньше
                if model.is_some() && last.elapsed() >= idle() {
                    model = None;
                    crate::log::log("local model unloaded after idle");
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn recognize(recog: &OfflineRecognizer, samples: &[f32]) -> Result<Heard, String> {
    let mut out = Heard::default();
    let mut texts: Vec<String> = Vec::new();
    for (a, b) in cuts(samples) {
        let stream = recog.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, &samples[a..b]);
        recog.decode(&stream);
        let Some(res) = stream.get_result() else { continue };
        let ts = res.timestamps.unwrap_or_default();
        let dur = res.durations.unwrap_or_default();
        let off = a as f32 / SAMPLE_RATE as f32;
        append(&mut out.words, words(&res.tokens, &ts, &dur, &res.ys_log_probs), off);
        let t = res.text.trim();
        if !t.is_empty() {
            texts.push(t.to_string());
        }
    }
    out.text = texts.join(" ");
    Ok(out)
}

/// Добавить слова следующего куска записи; at — его начало в секундах.
pub fn append(to: &mut Vec<Word>, next: Vec<Word>, at: f32) {
    // пауза пришлась на середину предложения: у следующего куска маленькая буква
    let open = to.last().is_some_and(|w| w.text.ends_with(|c: char| c.is_alphanumeric() || c == ','));
    for (i, w) in next.into_iter().enumerate() {
        let text = if i == 0 && open { crate::text::small_first(&w.text, &[]) } else { w.text };
        to.push(Word { text, start: w.start + at, end: w.end + at, sure: w.sure });
    }
}

/// Собрать слова из кусочков модели: слово начинается с `▁` или пробела в начале токена.
pub fn words(tokens: &[String], timestamps: &[f32], durations: &[f32], log_probs: &[f32]) -> Vec<Word> {
    struct Acc {
        text: String,
        first: usize,
        last: usize,
        sum: f64,
        n: f64,
    }
    let end_of = |i: usize| -> Option<f32> {
        let t = timestamps.get(i).copied()?;
        // звук одного кусочка слова не длиннее: дальше тишина или речь, которую модель не записала
        const MAX: f32 = 0.4;
        if let Some(d) = durations.get(i).copied().filter(|d| *d > 0.0) {
            return Some(t + d.min(MAX));
        }
        Some(timestamps.get(i + 1).copied().unwrap_or(t).clamp(t, t + MAX))
    };
    let finish = |acc: Acc, out: &mut Vec<Word>| {
        let start = timestamps.get(acc.first).copied().unwrap_or(0.0);
        let end = end_of(acc.last).unwrap_or(start).max(start);
        let sure = if acc.n > 0.0 { (acc.sum / acc.n).exp() as f32 } else { 0.0 };
        out.push(Word { text: acc.text, start, end, sure });
    };
    let mut out = Vec::new();
    let mut cur: Option<Acc> = None;
    let mut brk = true;
    for (i, tok) in tokens.iter().enumerate() {
        let mut s = tok.as_str();
        if matches!(s, "<blk>" | "<unk>" | "<s>" | "</s>") {
            continue;
        }
        let mut new_word = false;
        if let Some(rest) = s.strip_prefix('▁').or_else(|| s.strip_prefix(' ')) {
            new_word = true;
            s = rest;
        }
        if s.is_empty() {
            // сам знак границы слова (`▁`): следующее слово начнётся с нового токена
            brk = true;
            continue;
        }
        if new_word || brk || cur.is_none() {
            if let Some(acc) = cur.take() {
                finish(acc, &mut out);
            }
        }
        brk = false;
        let acc = cur.get_or_insert(Acc { text: String::new(), first: i, last: i, sum: 0.0, n: 0.0 });
        acc.text.push_str(s);
        // точку модель ставит и в самом конце записи, далеко от слова
        if s.chars().any(char::is_alphanumeric) {
            acc.last = i;
        }
        if let Some(lp) = log_probs.get(i).copied() {
            acc.sum += lp as f64;
            acc.n += 1.0;
        }
    }
    if let Some(acc) = cur.take() {
        finish(acc, &mut out);
    }
    out
}

/// Разрезать длинную запись (больше 30 с) по самым длинным паузам в окне 10–30 с, кадрами по 20 мс.
/// Куски покрывают всю запись без дыр и нахлёстов.
pub fn cuts(samples: &[f32]) -> Vec<(usize, usize)> {
    let n = samples.len();
    if n == 0 {
        return vec![];
    }
    let max = MAX_SECS * SAMPLE_RATE;
    if n <= max {
        return vec![(0, n)];
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    while n - start > max {
        let piece = &samples[start..start + max];
        // сначала настоящая пауза; если её нет — самые тихие 0,2 с, чтобы не разрезать слово
        let cut = crate::audio::best_pause(piece, MIN_SECS * SAMPLE_RATE, max).unwrap_or_else(|| {
            let e: Vec<f64> = piece.chunks(FRAME).map(|c| c.iter().map(|&x| x as f64 * x as f64).sum()).collect();
            let from = MIN_SECS * SAMPLE_RATE / FRAME;
            let quiet = (from..e.len() - 10).min_by(|&a, &b| e[a..a + 10].iter().sum::<f64>().total_cmp(&e[b..b + 10].iter().sum::<f64>()));
            (quiet.unwrap_or(from) + 5) * FRAME
        });
        let cut = start + cut;
        let cut = cut.clamp(start + 1, n - 1);
        out.push((start, cut));
        start = cut;
    }
    if start < n {
        out.push((start, n));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    #[test]
    fn short_recording_is_one_piece() {
        let s = vec![0.1f32; SAMPLE_RATE * 5];
        assert_eq!(cuts(&s), vec![(0, s.len())]);
        let exact = vec![0.1f32; SAMPLE_RATE * MAX_SECS];
        assert_eq!(cuts(&exact), vec![(0, exact.len())]);
        assert!(cuts(&[0.1f32]).len() == 1);
    }

    #[test]
    fn long_recording_is_cut_at_pauses_without_gaps() {
        // 40 секунд: тишина ровно в районе 18–19 с и ещё одна в 31–32 с
        let mut s: Vec<f32> = (0..SAMPLE_RATE * 40).map(|i| 0.2 + 0.05 * (i as f32 * 0.13).sin()).collect();
        let a = SAMPLE_RATE * 18 + 1000;
        let b = SAMPLE_RATE * 19 + 1000;
        for x in &mut s[a..b] {
            *x = 0.0;
        }
        let c = SAMPLE_RATE * 31 + 2000;
        let d = SAMPLE_RATE * 32 + 2000;
        for x in &mut s[c..d] {
            *x = 0.0;
        }
        let cs = cuts(&s);
        assert!(cs.len() >= 2);
        assert_eq!(cs.first().unwrap().0, 0);
        assert_eq!(cs.last().unwrap().1, s.len());
        for w in cs.windows(2) {
            assert_eq!(w[0].1, w[1].0, "no gaps or overlaps");
        }
        for &(x, y) in &cs {
            assert!(y > x);
            assert!(y - x <= MAX_SECS * SAMPLE_RATE, "piece longer than 30 s");
        }
        assert!(cs[0].1 >= a && cs[0].1 <= b, "first cut should be in the first pause, got {}", cs[0].1);
        // куски вместе покрывают всю запись
        assert_eq!(cs.iter().map(|(x, y)| y - x).sum::<usize>(), s.len());
    }

    #[test]
    fn words_are_built_from_tokens() {
        let tok = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let tokens = tok(&["▁Hel", "lo", "▁world", ".", "▁", "again"]);
        let ts = vec![0.10, 0.30, 0.50, 0.90, 1.00, 1.10];
        let dur = vec![0.20, 0.20, 0.40, 0.10, 0.10, 0.30];
        let lp = vec![-0.1, -0.2, -0.3, -0.4, -0.0, -0.5];
        let ws = words(&tokens, &ts, &dur, &lp);
        assert_eq!(ws.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["Hello", "world.", "again"]);
        assert!((ws[0].start - 0.10).abs() < 1e-6 && (ws[0].end - 0.50).abs() < 1e-6);
        assert!((ws[0].sure - (-0.15f32).exp()).abs() < 1e-5);
        assert!((ws[1].start - 0.50).abs() < 1e-6 && (ws[1].end - 0.90).abs() < 1e-6);
        assert!((ws[1].sure - (-0.35f32).exp()).abs() < 1e-5);
        assert_eq!(ws[2].text, "again");
        assert!((ws[2].start - 1.10).abs() < 1e-6);
        // русские кусочки без ▁ склеиваются в одно слово
        let ru = tok(&["▁при", "вет", "▁ми", "р"]);
        let ws = words(&ru, &[0.0, 0.1, 0.2, 0.3], &[0.1, 0.1, 0.1, 0.1], &[-0.2; 4]);
        assert_eq!(ws.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["привет", "мир"]);
    }

    fn archive() -> (Vec<u8>, String) {
        let mut tar = tar::Builder::new(Vec::new());
        for (name, data) in [("giga/encoder.int8.onnx", b"encoder-bytes".as_slice()), ("giga/decoder.onnx", b"decoder"), ("giga/joiner.onnx", b"joiner"), ("giga/tokens.txt", b"tokens")] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, name, data).unwrap();
        }
        let raw = tar.into_inner().unwrap();
        let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best());
        enc.write_all(&raw).unwrap();
        let bytes = enc.finish().unwrap();
        let mut h = Sha256::new();
        h.update(&bytes);
        (bytes, hex(&h.finalize()))
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("voxly-local-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Мини-сервер: отдаёт архив; на первой попытке обрывает соединение на `break_at` байтах.
    fn serve(bytes: Vec<u8>, break_at: Option<usize>, ranges: Arc<Mutex<Vec<String>>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let Ok(mut s) = stream else { break };
                let mut reader = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let mut range: Option<usize> = None;
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" || h == "\n" {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        let v = v.trim().trim_end_matches('-');
                        ranges.lock().unwrap().push(v.to_string());
                        range = v.parse().ok();
                    }
                }
                let total = bytes.len();
                let from = range.unwrap_or(0);
                if let Some(at) = break_at.filter(|_| n == 0) {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n");
                    let _ = s.write_all(head.as_bytes());
                    let _ = s.write_all(&bytes[..at.min(total)]);
                    let _ = s.flush();
                    continue; // соединение закрывается раньше, чем пришёл весь ответ
                }
                if from > 0 {
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{total}\r\nConnection: close\r\n\r\n",
                        total - from,
                        total - 1
                    );
                    let _ = s.write_all(head.as_bytes());
                    let _ = s.write_all(&bytes[from..]);
                } else {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n");
                    let _ = s.write_all(head.as_bytes());
                    let _ = s.write_all(&bytes);
                }
                let _ = s.flush();
                if n >= 1 || break_at.is_none() {
                    // ещё один запрос (например, отмена) обслужим по кругу
                    if n > 8 {
                        break;
                    }
                }
            }
        });
        format!("http://{addr}/model.tar.bz2")
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn checksum_mismatch_is_rejected_and_file_removed() {
        let dir = temp_dir("sha");
        let (bytes, _) = archive();
        let url = serve(bytes, None, Arc::new(Mutex::new(vec![])));
        let local = Local::with_source(&dir.join("models"), url, "0".repeat(64), 100_000);
        let err = local.install(&client(), |_, _| {}).await.unwrap_err();
        assert!(err.to_lowercase().contains("checksum"), "unexpected error: {err}");
        assert!(!local.installed());
        assert!(!local.part().exists(), "damaged archive must be removed");
        let st = local.status();
        assert!(!st.busy && !st.installed && st.error.is_some());
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn interrupted_download_resumes_with_range() {
        let dir = temp_dir("resume");
        let (bytes, sha) = archive();
        let len = bytes.len();
        let half = len / 2;
        let ranges = Arc::new(Mutex::new(vec![]));
        let url = serve(bytes, Some(half), ranges.clone());
        let local = Local::with_source(&dir.join("models"), url, sha, len as u64);
        // первый раз связь обрывается на половине
        let err = local.install(&client(), |_, _| {}).await.unwrap_err();
        assert!(!err.is_empty());
        assert!(!local.installed());
        assert_eq!(fs::metadata(local.part()).unwrap().len() as usize, half);
        let st = local.status();
        assert!(!st.busy && st.error.is_some());
        // второй раз продолжает с того же места
        local.install(&client(), |_, _| {}).await.unwrap();
        assert!(local.installed(), "model must be installed");
        assert_eq!(fs::read(local.model_dir().join("tokens.txt")).unwrap(), b"tokens");
        assert_eq!(read_ranges(&ranges), vec![half.to_string()]);
        assert!(!local.part().exists(), "archive is removed after install");
        let st = local.status();
        assert!(st.installed && !st.busy && st.error.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    fn read_ranges(r: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        r.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn second_download_is_refused() {
        let dir = temp_dir("busy");
        let (bytes, sha) = archive();
        let len = bytes.len();
        let local = Local::with_source(&dir.join("models"), serve(bytes, None, Arc::new(Mutex::new(vec![]))), sha, len as u64);
        {
            let mut p = local.inner.progress.lock().unwrap();
            p.busy = true;
        }
        let err = local.install(&client(), |_, _| {}).await.unwrap_err();
        assert!(err.contains("already in progress"));
        {
            let mut p = local.inner.progress.lock().unwrap();
            p.busy = false;
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore]
    fn recognizes_model_test_wavs() {
        let dir = PathBuf::from(std::env::var("VOXLY_MODEL_DIR").expect("VOXLY_MODEL_DIR points to the unpacked model folder with test_wavs"));
        let recog = load(&dir).expect("load model");
        let mut reader = hound::WavReader::open(dir.join("test_wavs").join("example.wav")).expect("open test wav");
        assert_eq!(reader.spec().sample_rate, 16000);
        let samples: Vec<f32> = reader.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let heard = recognize(&recog, &samples).expect("recognize");
        println!("text: {}", heard.text);
        println!("words: {} ({:?})", heard.words.len(), heard.words.iter().map(|w| (&w.text, w.start, w.end, w.sure)).collect::<Vec<_>>());
        assert!(!heard.text.is_empty());
        assert!(!heard.words.is_empty());
    }
}
