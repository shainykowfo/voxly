//! Запись микрофона (cpal) в отдельном потоке, уровень громкости для волны, WAV 16 кГц моно.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Сколько держать микрофон открытым после диктовки: повторный старт — ~50 мс вместо ~450.
const WARM: Duration = Duration::from_secs(180);

/// Сколько звука до нажатия клавиши добавлять к записи: люди начинают говорить одновременно с нажатием.
const BEFORE: f32 = 0.35;

/// Держать микрофон открытым всегда (настройка «Keep the microphone ready»).
pub static ALWAYS: AtomicBool = AtomicBool::new(false);

/// Первые 1,5 с записи — полная цифровая тишина: плашка «No sound from the microphone».
pub static NO_SOUND: AtomicBool = AtomicBool::new(false);

/// Микрофон отключили во время записи: записать что успели, дальше — устройство по умолчанию.
pub static LOST: AtomicBool = AtomicBool::new(false);

/// Сколько секунд цифровой тишины в начале записи считаем молчащим микрофоном.
const SILENCE_SECS: f32 = 1.5;

/// Общее состояние потока и его обратного вызова (приходит звук).
struct Shared {
    buf: Mutex<Vec<f32>>,
    before: Mutex<Vec<f32>>,
    peak: Mutex<f32>,
    cap: AtomicBool,
    dead: AtomicBool,
    /// Отсчётов записано с начала записи (без запаса BEFORE).
    captured: AtomicUsize,
    /// За время записи был хоть один ненулевой отсчёт.
    heard: AtomicBool,
    /// Решение «микрофон молчит» уже принято.
    decided: AtomicBool,
    rate: u32,
}

impl Shared {
    fn new(rate: u32) -> Self {
        Shared {
            buf: Mutex::new(Vec::with_capacity(rate as usize * 30)),
            before: Mutex::new(Vec::new()),
            peak: Mutex::new(0f32),
            cap: AtomicBool::new(false),
            dead: AtomicBool::new(false),
            captured: AtomicUsize::new(0),
            heard: AtomicBool::new(false),
            decided: AtomicBool::new(false),
            rate,
        }
    }
}

/// Открытый микрофон. Пока не пишем, помнит только последние BEFORE секунд.
struct Live {
    /// Поток cpal (или пустышка в тестах): живёт, пока жив микрофон.
    _stream: Box<dyn std::any::Any>,
    name: String,
    st: Arc<Shared>,
}

pub static LEVEL: AtomicU32 = AtomicU32::new(0); // f32 bits, 0..1

pub struct Recorded {
    pub samples: Vec<f32>, // моно, 16 кГц
    pub duration_ms: u64,
    pub peak_rms: f32,
}

enum Cmd {
    Start(Option<String>, Sender<Result<(), String>>),
    /// Открыть заранее, не начиная запись.
    Warm(Option<String>),
    Stop(Sender<Option<Recorded>>),
    /// Записанное с этой отметки (отсчёты микрофона), запись продолжается.
    Peek(usize, Sender<Option<(Vec<f32>, u32)>>),
}

pub struct Recorder {
    tx: Sender<Cmd>,
}

pub fn list_inputs() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

/// Источник звука: настоящие устройства (cpal) или подмена в тестах.
trait Backend: Send + 'static {
    fn default_name(&self) -> Option<String>;
    fn open(&self, name: Option<&str>) -> Result<Live, String>;
}

struct CpalBackend;

impl Backend for CpalBackend {
    fn default_name(&self) -> Option<String> {
        default_name()
    }
    fn open(&self, name: Option<&str>) -> Result<Live, String> {
        open_stream(name)
    }
}

/// Поток записи: команды из Recorder и открытый микрофон.
fn run(backend: Box<dyn Backend>, rx: Receiver<Cmd>) {
    // (поток, имя заказанного устройства); поток живёт WARM после последней записи
    let mut active: Option<(Live, Option<String>)> = None;
    loop {
        let capturing = active.as_ref().is_some_and(|(l, _)| l.st.cap.load(Ordering::Relaxed));
        // пока пишем — просыпаемся часто: отключение микрофона должно замечаться сразу
        let wait = if capturing { Duration::from_millis(50) } else { WARM };
        let cmd = match rx.recv_timeout(wait) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => {
                let dead = active.as_ref().is_some_and(|(l, _)| l.st.dead.load(Ordering::Relaxed));
                if capturing {
                    // микрофон отключили посреди записи: говорим об этом, но звук не выбрасываем
                    if dead {
                        LOST.store(true, Ordering::Relaxed);
                    }
                } else if dead || !ALWAYS.load(Ordering::Relaxed) {
                    active = None; // закрыть микрофон после простоя или мёртвый поток
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match cmd {
            Cmd::Warm(dev) => {
                let bad = active.as_ref().is_some_and(|(l, _)| l.st.dead.load(Ordering::Relaxed));
                if active.is_none() || bad {
                    active = backend.open(dev.as_deref()).ok().map(|s| (s, dev));
                }
            }
            Cmd::Start(dev, reply) => {
                // тот же микрофон, он жив, и в системе не выбрали другой
                let same = active.as_ref().is_some_and(|(l, d)| *d == dev && !l.st.dead.load(Ordering::Relaxed) && (dev.is_some() || backend.default_name().is_none_or(|n| n == l.name)));
                if !same {
                    active = None;
                    match backend.open(dev.as_deref()) {
                        Ok(s) => active = Some((s, dev)),
                        Err(e) => {
                            let _ = reply.send(Err(e));
                            continue;
                        }
                    }
                }
                let Some((l, _)) = active.as_ref() else {
                    let _ = reply.send(Err("No microphone found".into()));
                    continue;
                };
                {
                    // под замком буфера: звук, пришедший в этот миг, не попадёт в «до» или мимо
                    let mut b = l.st.buf.lock().unwrap();
                    b.clear();
                    b.append(&mut l.st.before.lock().unwrap());
                    *l.st.peak.lock().unwrap() = 0.0;
                    l.st.captured.store(0, Ordering::Relaxed);
                    l.st.heard.store(false, Ordering::Relaxed);
                    l.st.decided.store(false, Ordering::Relaxed);
                    NO_SOUND.store(false, Ordering::Relaxed);
                    LOST.store(false, Ordering::Relaxed);
                    l.st.cap.store(true, Ordering::Relaxed);
                }
                let _ = reply.send(Ok(()));
            }
            Cmd::Peek(from, reply) => {
                let got = active.as_ref().filter(|(l, _)| l.st.cap.load(Ordering::Relaxed)).map(|(l, _)| (l.st.buf.lock().unwrap().get(from..).unwrap_or(&[]).to_vec(), l.st.rate));
                let _ = reply.send(got);
            }
            Cmd::Stop(reply) => {
                let out = active.as_ref().map(|(l, _)| {
                    l.st.cap.store(false, Ordering::Relaxed);
                    let raw = std::mem::take(&mut *l.st.buf.lock().unwrap());
                    let samples = resample(&raw, l.st.rate, 16000);
                    let duration_ms = (samples.len() as u64 * 1000) / 16000;
                    let peak_rms = *l.st.peak.lock().unwrap();
                    Recorded { samples, duration_ms, peak_rms }
                });
                // поток умер (микрофон отключили) или ничего не записал — в следующий раз открыть заново
                let dead = active.as_ref().is_some_and(|(l, _)| l.st.dead.load(Ordering::Relaxed));
                let empty = out.as_ref().is_some_and(|r| r.samples.is_empty());
                if dead || empty {
                    active = None;
                }
                LEVEL.store(0, Ordering::Relaxed);
                let _ = reply.send(out);
            }
        }
    }
}

impl Recorder {
    pub fn new() -> Self {
        Self::with_backend(Box::new(CpalBackend))
    }

    /// Запись с подменённым источником звука (тесты).
    fn with_backend(backend: Box<dyn Backend>) -> Self {
        let (tx, rx) = channel::<Cmd>();
        std::thread::Builder::new().name("audio".into()).spawn(move || run(backend, rx)).expect("audio thread");
        Recorder { tx }
    }

    pub fn start(&self, device: Option<String>) -> Result<(), String> {
        if test_wavs().is_some() {
            return Ok(()); // автотест: аудио из файла, микрофон не нужен
        }
        let (tx, rx) = channel();
        self.tx.send(Cmd::Start(device, tx)).map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// Открыть микрофон заранее, чтобы первое слово не терялось.
    pub fn warm(&self, device: Option<String>) {
        if test_wavs().is_none() {
            let _ = self.tx.send(Cmd::Warm(device));
        }
    }

    /// Подсмотреть запись, не останавливая её: звук микрофона с отметки from и его частота.
    pub fn peek(&self, from: usize) -> Option<(Vec<f32>, u32)> {
        if test_wavs().is_some() {
            return None;
        }
        let (tx, rx) = channel();
        self.tx.send(Cmd::Peek(from, tx)).ok()?;
        rx.recv().ok().flatten()
    }

    pub fn stop(&self) -> Option<Recorded> {
        if let Some(files) = test_wavs() {
            let i = TEST_IDX.fetch_add(1, Ordering::Relaxed) as usize % files.len();
            let samples = read_wav(&files[i]).ok()?;
            let peak_rms = peak_rms(&samples);
            crate::log::log(&format!("test wav {}", files[i]));
            return Some(Recorded { duration_ms: samples.len() as u64 / 16, samples, peak_rms });
        }
        let (tx, rx) = channel();
        self.tx.send(Cmd::Stop(tx)).ok()?;
        rx.recv().ok().flatten()
    }
}

fn default_name() -> Option<String> {
    cpal::default_host().default_input_device().and_then(|d| d.name().ok())
}

/// Настоящий микрофон: заказанное имя, а если его нет или оно не открылось — системное по умолчанию.
fn open_stream(name: Option<&str>) -> Result<Live, String> {
    let host = cpal::default_host();
    let wanted = name.filter(|n| !n.is_empty());
    let picked = wanted.and_then(|n| host.input_devices().ok()?.filter(|d| d.name().map(|x| x == n).unwrap_or(false)).next());
    let mut last = String::from("No microphone found");
    if let Some(device) = picked {
        match build_stream(&device) {
            Ok(l) => return Ok(l),
            Err(e) => last = e, // устройство нашлось, но не открылось — пробуем системное по умолчанию
        }
    }
    let device = host.default_input_device().ok_or(last)?;
    build_stream(&device)
}

fn build_stream(device: &cpal::Device) -> Result<Live, String> {
    let cfg = device.default_input_config().map_err(|e| e.to_string())?;
    let rate = cfg.sample_rate().0;
    let ch = cfg.channels() as usize;
    let st = Arc::new(Shared::new(rate));
    let keep = (rate as f32 * BEFORE) as usize;
    let gone = st.clone();
    let err = move |e| {
        eprintln!("audio error: {e}");
        gone.dead.store(true, Ordering::Relaxed);
    };
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => {
            let s = st.clone();
            device.build_input_stream(&cfg.clone().into(), move |d: &[f32], _: &_| push(d, ch, keep, &s), err, None)
        }
        cpal::SampleFormat::I16 => {
            let s = st.clone();
            device.build_input_stream(
                &cfg.clone().into(),
                move |d: &[i16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|s| *s as f32 / 32768.0).collect();
                    push(&f, ch, keep, &s)
                },
                err,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let s = st.clone();
            device.build_input_stream(
                &cfg.clone().into(),
                move |d: &[u16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).collect();
                    push(&f, ch, keep, &s)
                },
                err,
                None,
            )
        }
        f => return Err(format!("Sample format {f:?} is not supported")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Live { _stream: Box::new(stream), name: device.name().unwrap_or_default(), st })
}

/// Звук от микрофона: в запись или в запас «до нажатия»; первые 1,5 с тишины — сигнал NO_SOUND.
fn push(data: &[f32], ch: usize, keep: usize, st: &Shared) {
    let mut b = st.buf.lock().unwrap();
    if !st.cap.load(Ordering::Relaxed) {
        // микрофон тёплый, но не пишем: помним только мгновение перед нажатием
        let mut p = st.before.lock().unwrap();
        p.extend(data.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
        let extra = p.len().saturating_sub(keep);
        p.drain(..extra);
        return;
    }
    let mut sum = 0f32;
    let mut n = 0usize;
    let mut sound = false;
    for frame in data.chunks(ch) {
        let m = frame.iter().sum::<f32>() / ch as f32;
        if m != 0.0 {
            sound = true;
        }
        b.push(m);
        sum += m * m;
        n += 1;
    }
    if n > 0 {
        if sound {
            st.heard.store(true, Ordering::Relaxed);
        }
        let total = st.captured.fetch_add(n, Ordering::Relaxed) + n;
        let need = (st.rate as f32 * SILENCE_SECS) as usize;
        if !st.decided.load(Ordering::Relaxed) && total >= need {
            st.decided.store(true, Ordering::Relaxed);
            if !st.heard.load(Ordering::Relaxed) {
                NO_SOUND.store(true, Ordering::Relaxed);
            }
        }
        let rms = (sum / n as f32).sqrt();
        let lvl = (rms * 8.0).min(1.0);
        LEVEL.store(lvl.to_bits(), Ordering::Relaxed);
        let mut p = st.peak.lock().unwrap();
        if rms > *p {
            *p = rms;
        }
    }
}

pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    // Фильтр sinc с окном. Простое усреднение трёх отсчётов пропускало звук выше 8 кГц обратно в речь: «с», «ш», «ч» портились.
    const PHASES: usize = 256;
    let ratio = from as f64 / to as f64;
    let cut = 0.46 * from.min(to) as f64 / from as f64; // чуть ниже половины новой частоты
    let half = (16.0 * ratio.max(1.0)).ceil() as isize;
    let table: Vec<Vec<f32>> = (0..PHASES)
        .map(|ph| {
            let shift = ph as f64 / PHASES as f64;
            let k: Vec<f64> = (1 - half..=half)
                .map(|n| {
                    let t = n as f64 - shift;
                    let x = 2.0 * std::f64::consts::PI * cut * t;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    sinc * (0.54 + 0.46 * (std::f64::consts::PI * t / (half as f64 + 1.0)).cos())
                })
                .collect();
            let sum: f64 = k.iter().sum();
            k.iter().map(|v| (v / sum) as f32).collect()
        })
        .collect();
    let last = input.len() as isize - 1;
    (0..(input.len() as f64 / ratio) as usize)
        .map(|i| {
            let pos = i as f64 * ratio;
            let (mut base, mut ph) = (pos as isize, ((pos.fract() * PHASES as f64).round()) as usize);
            if ph == PHASES {
                (base, ph) = (base + 1, 0);
            }
            let from = base + 1 - half;
            let k = &table[ph];
            if from >= 0 && base + half <= last {
                input[from as usize..].iter().zip(k).map(|(x, w)| x * w).sum::<f32>()
            } else {
                k.iter().enumerate().map(|(n, w)| input[(from + n as isize).clamp(0, last) as usize] * w).sum::<f32>()
            }
        })
        .collect()
}

/// Тихий микрофон поднять до обычной громкости. Возвращает звук и его новую пиковую громкость.
pub fn level(samples: &[f32]) -> (Vec<f32>, f32) {
    if samples.is_empty() {
        return (vec![], 0.0);
    }
    let dc = samples.iter().sum::<f32>() / samples.len() as f32;
    let flat: Vec<f32> = samples.iter().map(|x| x - dc).collect();
    let gain = (0.18 / peak_rms(&flat).max(1e-6)).clamp(1.0, 30.0);
    let out: Vec<f32> = flat.iter().map(|x| (x * gain).clamp(-1.0, 1.0)).collect();
    let peak = peak_rms(&out);
    (out, peak)
}

/// В записи нет речи: микрофон выключен или слышен только ровный фон.
/// Тихую речь издалека (в 5 раз громче фона) тишиной не считаем.
pub fn silent(samples: &[f32]) -> bool {
    let mut rms = frame_rms(samples);
    rms.sort_by(f32::total_cmp);
    let at = |p: f64| rms.get(((rms.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
    // громкость речи берём без щелчков: 2 % самых громких кадров не считаем
    let (loud, noise) = (at(0.98), at(0.2));
    loud < 0.0008 || (loud < 0.004 && loud < noise * 5.0) || (loud < 0.03 && loud < noise * 2.0)
}

/// Самое громкое место едва выше фона.
pub fn faint(samples: &[f32]) -> bool {
    let mut rms = frame_rms(samples);
    rms.sort_by(f32::total_cmp);
    let at = |p: f64| rms.get(((rms.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
    at(0.98) < at(0.2) * 6.0
}

/// Последние 120 мс звучат как фон, а не как речь: человек уже договорил.
pub fn ended(samples: &[f32], rate: u32) -> bool {
    let frame = (rate / 50).max(1) as usize;
    let mut rms: Vec<f32> = samples.chunks_exact(frame).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / frame as f32).sqrt()).collect();
    if rms.len() < 25 {
        return false;
    }
    let last = rms[rms.len() - 6..].iter().copied().fold(0.0, f32::max);
    rms.sort_by(f32::total_cmp);
    let (noise, loud) = (rms[rms.len() / 10], rms[rms.len() * 95 / 100]);
    last < (noise * 1.8).max(loud * 0.03) && last < loud * 0.2
}

/// Обрезать тишину в начале и конце (запас 400 мс): меньше аудио — быстрее Whisper и меньше «галлюцинаций».
/// Порог берём от фона, поэтому тихий конец фразы остаётся.
pub fn trim_silence(samples: &[f32], peak_rms: f32) -> &[f32] {
    const PAD: usize = 6400;
    let speech = speech_frames(samples, peak_rms);
    let (Some(first), Some(last)) = (speech.iter().position(|&s| s), speech.iter().rposition(|&s| s)) else {
        return samples;
    };
    &samples[(first * FRAME).saturating_sub(PAD)..((last + 1) * FRAME + PAD).min(samples.len())]
}

const FRAME: usize = 320; // 20 мс при 16 кГц

fn frame_rms(samples: &[f32]) -> Vec<f32> {
    samples.chunks(FRAME).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len().max(1) as f32).sqrt()).collect()
}

/// Кадры, где есть речь: порог от фона, одиночные щелчки короче 60 мс не в счёт.
fn speech_frames(samples: &[f32], peak_rms: f32) -> Vec<bool> {
    let rms = frame_rms(samples);
    if rms.is_empty() {
        return vec![];
    }
    let mut sorted = rms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let noise = sorted[((sorted.len() - 1) as f64 * 0.2) as usize];
    let thr = (noise * 2.2).max(peak_rms * 0.06).max(0.004).min(peak_rms * 0.12);
    let mut speech: Vec<bool> = rms.iter().map(|&r| r > thr).collect();
    let mut i = 0;
    while i < speech.len() {
        if speech[i] {
            let mut j = i;
            while j < speech.len() && speech[j] {
                j += 1;
            }
            if j - i < 3 {
                for s in &mut speech[i..j] {
                    *s = false;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    speech
}

/// Сжать внутренние паузы длиннее 900 мс до 500 мс (300 мс после речи + 200 мс перед следующей).
pub fn squeeze_pauses(samples: &[f32], peak_rms: f32) -> Vec<f32> {
    if samples.is_empty() {
        return vec![];
    }
    let speech = speech_frames(samples, peak_rms);
    let speech_frames_count = speech.iter().filter(|&&b| b).count();
    let speech_len = speech_frames_count * FRAME;
    if speech_frames_count == 0 || speech_len < 6400 || speech_len * 100 < samples.len() * 15 {
        return samples.to_vec();
    }
    let mut regions: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < speech.len() {
        if speech[i] {
            let s = i;
            while i < speech.len() && speech[i] {
                i += 1;
            }
            regions.push((s * FRAME, (i * FRAME).min(samples.len())));
        } else {
            i += 1;
        }
    }
    const KEEP_TAIL: usize = 4800;
    const KEEP_HEAD: usize = 3200;
    const FADE: usize = 160;
    const LONG_GAP: usize = 14_400;
    let mut out = Vec::with_capacity(samples.len());
    let mut pos = 0;
    for pair in regions.windows(2) {
        let gap_start = pair[0].1;
        let gap_end = pair[1].0;
        if gap_end <= gap_start || gap_end - gap_start <= LONG_GAP {
            continue;
        }
        let tail_end = (gap_start + KEEP_TAIL).min(gap_end);
        let head_start = gap_end.saturating_sub(KEEP_HEAD).max(tail_end);
        out.extend_from_slice(&samples[pos..tail_end]);
        let f = FADE.min(out.len()).min(gap_end.saturating_sub(head_start));
        if f > 0 {
            let base = out.len() - f;
            for k in 0..f {
                let t = (k as f32 + 1.0) / (f as f32 + 1.0);
                out[base + k] = out[base + k] * (1.0 - t) + samples[head_start + k] * t;
            }
            pos = head_start + f;
        } else {
            pos = head_start;
        }
    }
    out.extend_from_slice(&samples[pos..]);
    out
}

/// Участки, где звучит речь, но ни один сегмент Whisper их не покрывает.
pub fn unheard(samples: &[f32], peak_rms: f32, spans: &[(f32, f32)]) -> Vec<(usize, usize)> {
    unheard_from(samples, peak_rms, spans, 25_600)
}

/// Середина самой длинной паузы (от 0,4 с) между from и to: здесь длинную запись можно резать, не задев слово и почти всегда между фразами.
pub fn best_pause(samples: &[f32], from: usize, to: usize) -> Option<usize> {
    pause_of(samples, from, to, 20)
}

/// То же, но пауза не короче quiet кадров по 20 мс.
pub fn pause_of(samples: &[f32], from: usize, to: usize, quiet: usize) -> Option<usize> {
    let speech = speech_frames(samples, peak_rms(samples));
    let (lo, hi) = (from / FRAME, (to / FRAME).min(speech.len()));
    let (mut run, mut best, mut at) = (0, quiet - 1, None);
    for i in lo..hi {
        run = if speech[i] { 0 } else { run + 1 };
        if run > best {
            best = run;
            at = Some((i + 1 - run / 2) * FRAME);
        }
    }
    at
}

/// min — сколько отсчётов речи должно набраться, чтобы участок считался пропущенным.
pub fn unheard_from(samples: &[f32], peak_rms: f32, spans: &[(f32, f32)], min: usize) -> Vec<(usize, usize)> {
    if samples.is_empty() {
        return vec![];
    }
    let speech = speech_frames(samples, peak_rms);
    let n = speech.len();
    let mut covered_frames = vec![false; n];
    let mut covered: Vec<(usize, usize)> = vec![];
    for &(a, b) in spans {
        if b <= a {
            continue;
        }
        let s0 = ((a.max(0.0) * 16000.0) as usize).min(samples.len());
        let e0 = ((b.max(0.0) * 16000.0).ceil() as usize).min(samples.len());
        if e0 <= s0 {
            continue;
        }
        covered.push((s0, e0));
        let f0 = (s0 / FRAME).min(n);
        let f1 = (e0.div_ceil(FRAME)).min(n);
        for c in &mut covered_frames[f0..f1] {
            *c = true;
        }
    }
    let mut runs: Vec<(usize, usize, usize)> = vec![]; // start, end, speech samples
    let mut i = 0;
    while i < n {
        if speech[i] && !covered_frames[i] {
            let s = i;
            let mut count = 0;
            while i < n && speech[i] && !covered_frames[i] {
                count += 1;
                i += 1;
            }
            runs.push((s * FRAME, (i * FRAME).min(samples.len()), count * FRAME));
        } else {
            i += 1;
        }
    }
    let mut merged: Vec<(usize, usize, usize)> = vec![];
    for (s, e, len) in runs {
        if let Some(last) = merged.last_mut() {
            if s.saturating_sub(last.1) < 9600 {
                last.1 = e;
                last.2 += len;
                continue;
            }
        }
        merged.push((s, e, len));
    }
    merged
        .into_iter()
        .filter(|&(_, _, len)| len >= min)
        .map(|(s, e, _)| {
            let mut ns = s.saturating_sub(3200);
            let mut ne = (e + 3200).min(samples.len());
            for &(a, b) in &covered {
                if a < s && b > ns {
                    ns = ns.max(b);
                }
                if b > e && a < ne {
                    ne = ne.min(a);
                }
            }
            (ns, ne.min(samples.len()))
        })
        .filter(|&(s, e)| e > s)
        .collect()
}

static TEST_IDX: AtomicU32 = AtomicU32::new(0);

/// VOXLY_TEST_WAV="a.wav;b.wav" — вместо микрофона по очереди отдаём эти файлы (автотест всего пути с клавишами).
fn test_wavs() -> Option<Vec<String>> {
    let v = std::env::var("VOXLY_TEST_WAV").ok()?;
    let files: Vec<String> = v.split(';').filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).collect();
    if files.is_empty() {
        None
    } else {
        Some(files)
    }
}

/// WAV-файл → моно 16 кГц f32.
pub fn read_wav(path: &str) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => {
            let div = (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().filter_map(|x| x.ok()).map(|x| x as f32 / div).collect()
        }
        hound::SampleFormat::Float => r.samples::<f32>().filter_map(|x| x.ok()).collect(),
    };
    let ch = spec.channels.max(1) as usize;
    let mono: Vec<f32> = raw.chunks(ch).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    Ok(resample(&mono, spec.sample_rate, 16000))
}

/// Пиковая громкость по окнам 20 мс.
pub fn peak_rms(samples: &[f32]) -> f32 {
    samples.chunks(320).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).fold(0f32, f32::max)
}

pub fn to_wav(samples: &[f32]) -> Vec<u8> {
    let spec = hound::WavSpec { channels: 1, sample_rate: 16000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut cur = std::io::Cursor::new(Vec::with_capacity(samples.len() * 2 + 44));
    {
        let mut w = hound::WavWriter::new(&mut cur, spec).unwrap();
        for s in samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
    }
    cur.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn knows_when_speech_has_ended() {
        let tone = |n: usize, a: f32| (0..n).map(move |i| a * (i as f32 * 0.3).sin());
        let done: Vec<f32> = tone(16000, 0.2).chain(tone(3200, 0.002)).collect();
        assert!(ended(&done, 16000));
        let talking: Vec<f32> = tone(3200, 0.002).chain(tone(16000, 0.2)).collect();
        assert!(!ended(&talking, 16000) && !ended(&done[..4000], 16000));
        assert!(faint(&tone(16000, 0.01).collect::<Vec<_>>()) && !faint(&done.iter().copied().chain(tone(16000, 0.002)).collect::<Vec<_>>()));
    }

    #[test]
    fn resample_len_and_wav() {
        let one_sec_48k = vec![0.1f32; 48000];
        let r = resample(&one_sec_48k, 48000, 16000);
        assert_eq!(r.len(), 16000);
        assert!((r[100] - 0.1).abs() < 1e-6);
        let wav = to_wav(&r);
        assert_eq!(wav.len(), 44 + 32000);
        assert_eq!(&wav[0..4], b"RIFF");
    }

    #[test]
    fn trims_silence() {
        let mut s = vec![0.0f32; 16000];
        s.extend(vec![0.3f32; 8000]);
        s.extend(vec![0.0f32; 16000]);
        let t = trim_silence(&s, 0.3);
        assert_eq!(t.len(), 8000 + 2 * 6400);
        assert_eq!(trim_silence(&[0.0; 1000], 0.0).len(), 1000);
    }

    #[test]
    fn resample_keeps_speech_and_drops_what_does_not_fit() {
        let sine = |hz: f32| (0..48000).map(|i| (i as f32 * hz * std::f32::consts::TAU / 48000.0).sin() * 0.5).collect::<Vec<f32>>();
        let loud = |hz: f32| peak_rms(&resample(&sine(hz), 48000, 16000)[1600..14400]);
        assert!(loud(1000.0) > 0.34 && loud(6000.0) > 0.33, "{} {}", loud(1000.0), loud(6000.0));
        assert!(loud(10000.0) < 0.004 && loud(15000.0) < 0.004, "{} {}", loud(10000.0), loud(15000.0));
        assert_eq!(resample(&vec![0.1; 44100], 44100, 16000).len(), 16000);
    }

    #[test]
    fn distant_speech_is_not_silence() {
        let mut far = tone(1000, 0.0002);
        far.extend(tone(1500, 0.003));
        far.extend(tone(500, 0.0002));
        assert!(!silent(&far));
        assert!(silent(&tone(3000, 0.003)) && silent(&tone(3000, 0.02)) && silent(&tone(3000, 0.0)) && silent(&[]));
        assert!(!silent(&tone(3000, 0.05)));
    }

    #[test]
    fn long_speech_is_cut_in_a_pause() {
        let mut s = tone(7000, 0.1);
        s.extend(tone(600, 0.0));
        s.extend(tone(4000, 0.1));
        s.extend(tone(200, 0.0));
        s.extend(tone(1000, 0.1));
        let c = best_pause(&s, 5 * 16000, s.len() - 8000).unwrap();
        assert!((7000 * 16..7600 * 16).contains(&c), "{c}");
        assert_eq!(best_pause(&tone(12000, 0.1), 6 * 16000, 11 * 16000), None);
    }

    #[test]
    fn quiet_microphone_is_leveled_and_quiet_ending_stays() {
        // тихая речь, затем совсем тихое последнее слово, как у человека вдали от ноутбука
        let mut s = tone(300, 0.0004);
        s.extend(tone(1000, 0.02));
        s.extend(tone(700, 0.0005));
        s.extend(tone(400, 0.0045));
        s.extend(tone(1500, 0.0004));
        let (l, p) = level(&s);
        assert!((0.15..0.2).contains(&p), "{p}");
        let t = trim_silence(&l, p);
        assert!(t.len() > (300 + 1000 + 700 + 400) * 16 && t.len() < s.len(), "{}", t.len());
        assert!(level(&tone(500, 0.5)).1 > 0.45);
    }

    fn tone(ms: usize, amp: f32) -> Vec<f32> {
        (0..ms * 16).map(|i| if (i / 8) % 2 == 0 { amp } else { -amp }).collect()
    }

    #[test]
    fn squeezes_long_pauses() {
        let mut s = tone(1000, 0.3);
        s.extend(tone(4000, 0.003));
        s.extend(tone(1000, 0.3));
        let p = peak_rms(&s);
        let out = squeeze_pauses(&s, p);
        let secs = out.len() as f32 / 16000.0;
        assert!((2.4..=2.7).contains(&secs), "{secs}");
        assert_eq!(out[..16000], s[..16000]);
        assert_eq!(out[out.len() - 16000..], s[s.len() - 16000..]);
    }

    #[test]
    fn keeps_short_pause() {
        let mut s = tone(1000, 0.3);
        s.extend(tone(700, 0.0));
        s.extend(tone(1000, 0.3));
        let out = squeeze_pauses(&s, peak_rms(&s));
        assert_eq!(out, s);
    }

    #[test]
    fn keeps_quiet_speech() {
        let mut s = tone(1000, 0.02);
        s.extend(tone(4000, 0.002));
        s.extend(tone(1000, 0.02));
        let out = squeeze_pauses(&s, 0.02);
        assert!(out.len() < s.len());
        let secs = out.len() as f32 / 16000.0;
        assert!((2.4..=2.7).contains(&secs), "{secs}");
        assert!(out[..16000].iter().any(|x| x.abs() > 0.01));
        assert!(out[out.len() - 16000..].iter().any(|x| x.abs() > 0.01));
    }

    #[test]
    fn ignores_click_in_pause() {
        let mut s = tone(1000, 0.3);
        s.extend(tone(2000, 0.0));
        let click_at = s.len() - 16000;
        for x in &mut s[click_at..click_at + 320] {
            *x = 0.8;
        }
        s.extend(tone(1000, 0.3));
        let out = squeeze_pauses(&s, peak_rms(&s));
        let secs = out.len() as f32 / 16000.0;
        assert!((2.4..=2.7).contains(&secs), "{secs}");
    }

    #[test]
    fn empty_and_silence_are_safe() {
        assert!(squeeze_pauses(&[], 0.0).is_empty());
        let sil = vec![0.0f32; 32000];
        assert_eq!(squeeze_pauses(&sil, 0.0).len(), 32000);
        let noise = tone(2000, 0.001);
        assert_eq!(squeeze_pauses(&noise, 0.001).len(), 32000);
    }

    #[test]
    fn finds_unheard_speech() {
        let mut s = tone(2000, 0.3);
        s.extend(tone(1000, 0.001));
        s.extend(tone(3000, 0.3));
        s.extend(tone(1000, 0.001));
        s.extend(tone(2000, 0.3));
        let p = peak_rms(&s);
        assert!(unheard(&s, p, &[(0.0, 2.0), (3.0, 6.0), (7.0, 9.0)]).is_empty());
        let gaps = unheard(&s, p, &[(0.0, 3.0), (6.0, 8.0)]);
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].0 >= 3 * 16000 - 3200 && gaps[0].1 >= 6 * 16000);
        let silent = vec![0.0f32; 64000];
        assert!(unheard(&silent, 0.0, &[(0.0, 1.0), (3.0, 4.0)]).is_empty());
    }

    // ---- запись с подменённым устройством: тишина, отключение, сон, смена устройства ----

    /// Тесты с записью меняют общие флаги NO_SOUND и LOST — идут по одному.
    static RECORDING: Mutex<()> = Mutex::new(());

    fn recording() -> std::sync::MutexGuard<'static, ()> {
        RECORDING.lock().unwrap_or_else(|e| e.into_inner())
    }

    struct FakeInner {
        devices: Mutex<Vec<String>>,
        default: Mutex<String>,
        broken: Mutex<Vec<String>>,
        opened: Mutex<Vec<String>>,
        last: Mutex<Option<Arc<Shared>>>,
    }

    /// Подмена cpal: устройства из списка, звук даёт сам тест.
    #[derive(Clone)]
    struct FakeBackend(Arc<FakeInner>);

    struct FakeMic(Arc<Shared>);

    impl FakeMic {
        /// Отдать звук, как будто его принесло устройство.
        fn push(&self, samples: &[f32]) {
            push(samples, 1, 16000, &self.0);
        }
        /// Устройство пропало: cpal позвал обработчик ошибки.
        fn unplug(&self) {
            self.0.dead.store(true, Ordering::Relaxed);
        }
    }

    impl FakeBackend {
        fn new(devices: &[&str], default: &str) -> Self {
            FakeBackend(Arc::new(FakeInner {
                devices: Mutex::new(devices.iter().map(|s| s.to_string()).collect()),
                default: Mutex::new(default.to_string()),
                broken: Mutex::new(vec![]),
                opened: Mutex::new(vec![]),
                last: Mutex::new(None),
            }))
        }
        fn set_default(&self, name: &str) {
            *self.0.default.lock().unwrap() = name.to_string();
        }
        /// Устройство есть в списке, но не открывается.
        fn break_device(&self, name: &str) {
            self.0.broken.lock().unwrap().push(name.to_string());
        }
        fn opened(&self) -> Vec<String> {
            self.0.opened.lock().unwrap().clone()
        }
        fn mic(&self) -> FakeMic {
            FakeMic(self.0.last.lock().unwrap().clone().expect("устройство не открыто"))
        }
        fn open_live(&self, name: &str) -> Live {
            self.0.opened.lock().unwrap().push(name.to_string());
            let st = Arc::new(Shared::new(16000));
            *self.0.last.lock().unwrap() = Some(st.clone());
            Live { _stream: Box::new(()), name: name.to_string(), st }
        }
    }

    impl Backend for FakeBackend {
        fn default_name(&self) -> Option<String> {
            let d = self.0.default.lock().unwrap().clone();
            (!d.is_empty()).then_some(d)
        }
        /// Повторяет правила open_stream: заказанное имя, иначе системное по умолчанию.
        fn open(&self, name: Option<&str>) -> Result<Live, String> {
            let devices = self.0.devices.lock().unwrap().clone();
            let default = self.0.default.lock().unwrap().clone();
            let broken = |n: &str| self.0.broken.lock().unwrap().iter().any(|b| b == n);
            let mut last = String::from("No microphone found");
            if let Some(n) = name.filter(|n| !n.is_empty()) {
                if devices.iter().any(|d| d == n) {
                    if !broken(n) {
                        return Ok(self.open_live(n));
                    }
                    last = format!("{n}: device is busy");
                }
            }
            if default.is_empty() || !devices.iter().any(|d| d == &default) {
                return Err(last);
            }
            if broken(&default) {
                return Err(format!("{default}: device is busy"));
            }
            Ok(self.open_live(&default))
        }
    }

    #[test]
    fn digital_silence_at_start_warns_once_and_sound_does_not() {
        let _g = recording();
        let b = FakeBackend::new(&["mic"], "mic");
        let r = Recorder::with_backend(Box::new(b.clone()));
        r.start(None).expect("start");
        let mic = b.mic();
        mic.push(&vec![0.0; 16000]);
        assert!(!NO_SOUND.load(Ordering::Relaxed), "1 с — ещё рано");
        mic.push(&vec![0.0; 8000]);
        assert!(NO_SOUND.load(Ordering::Relaxed), "1,5 с цифровой тишины — молчит");
        assert!(r.stop().is_some());
        assert_eq!(b.opened(), ["mic"], "тёплый микрофон не переоткрывается");
        // один ненулевой отсчёт среди тишины — уже не цифровая тишина
        r.start(None).expect("start");
        let mic = b.mic();
        let mut x = vec![0.0f32; 8000];
        x[100] = 0.0001;
        x.extend(vec![0.0; 16000]);
        mic.push(&x);
        assert!(!NO_SOUND.load(Ordering::Relaxed));
        r.stop();
        // 1,4 с тишины — рано
        r.start(None).expect("start");
        b.mic().push(&vec![0.0; 22400]);
        assert!(!NO_SOUND.load(Ordering::Relaxed));
        r.stop();
        // новая запись начинается с чистого флага
        r.start(None).expect("start");
        assert!(!NO_SOUND.load(Ordering::Relaxed));
        b.mic().push(&vec![0.0; 24000]);
        assert!(NO_SOUND.load(Ordering::Relaxed));
        r.stop();
    }

    #[test]
    fn unplug_during_recording_keeps_audio_and_next_start_uses_default() {
        let _g = recording();
        let b = FakeBackend::new(&["usb", "builtin"], "builtin");
        let r = Recorder::with_backend(Box::new(b.clone()));
        r.start(Some("usb".into())).expect("start");
        let mic = b.mic();
        mic.push(&tone(1000, 0.2));
        mic.unplug();
        let t = std::time::Instant::now();
        while !LOST.load(Ordering::Relaxed) && t.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(LOST.load(Ordering::Relaxed), "отключение должно замечаться за секунду");
        let rec = r.stop().expect("звук до отключения сохраняется");
        assert_eq!(rec.samples.len(), 16000);
        assert!(rec.samples.iter().any(|x| x.abs() > 0.1));
        // следующий старт — на устройстве по умолчанию, без перезапуска
        r.start(None).expect("start after unplug");
        assert_eq!(b.opened(), ["usb", "builtin"]);
        assert!(!LOST.load(Ordering::Relaxed), "новая запись — чистый флаг");
        r.stop();
    }

    #[test]
    fn after_sleep_and_device_change_next_dictation_works() {
        let _g = recording();
        let b = FakeBackend::new(&["usb", "builtin"], "usb");
        let r = Recorder::with_backend(Box::new(b.clone()));
        r.start(None).expect("start");
        b.mic().push(&tone(300, 0.2));
        r.stop();
        // сон: поток умер, пока никто не писал
        b.mic().unplug();
        r.start(None).expect("после сна");
        b.mic().push(&tone(300, 0.2));
        r.stop();
        assert_eq!(b.opened(), ["usb", "usb"]);
        // в системе выбрали другой микрофон
        b.set_default("builtin");
        r.start(None).expect("после смены устройства");
        b.mic().push(&tone(300, 0.2));
        r.stop();
        assert_eq!(b.opened(), ["usb", "usb", "builtin"]);
        // тёплый микрофон без изменений не переоткрывается
        r.start(None).expect("тёплый старт");
        b.mic().push(&tone(300, 0.2));
        r.stop();
        assert_eq!(b.opened(), ["usb", "usb", "builtin"]);
    }

    #[test]
    fn missing_or_failing_named_device_falls_back_to_default() {
        let _g = recording();
        // заказанного микрофона нет
        let b = FakeBackend::new(&["builtin"], "builtin");
        let r = Recorder::with_backend(Box::new(b.clone()));
        r.start(Some("usb".into())).expect("нет usb — берём системный");
        assert_eq!(b.opened(), ["builtin"]);
        r.stop();
        // заказанный микрофон есть, но не открылся
        let b = FakeBackend::new(&["usb", "builtin"], "builtin");
        b.break_device("usb");
        let r = Recorder::with_backend(Box::new(b.clone()));
        r.start(Some("usb".into())).expect("usb не открылся — берём системный");
        assert_eq!(b.opened(), ["builtin"]);
        r.stop();
        // микрофонов нет вовсе
        let b = FakeBackend::new(&[], "");
        let r = Recorder::with_backend(Box::new(b));
        assert_eq!(r.start(None).unwrap_err(), "No microphone found");
    }
}

#[cfg(test)]
mod mic_tests {
    /// Реальный микрофон: cargo test --lib mic_records -- --ignored
    #[test]
    #[ignore]
    fn mic_records() {
        let r = super::Recorder::new();
        r.start(None).expect("start");
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let rec = r.stop().expect("recorded");
        println!("duration_ms={} samples={} peak_rms={:.5}", rec.duration_ms, rec.samples.len(), rec.peak_rms);
        assert!(rec.duration_ms > 900 && rec.duration_ms < 1600);
        // тёплый повтор: быстрый старт и только новый звук
        let t = std::time::Instant::now();
        r.start(None).expect("restart");
        let open_ms = t.elapsed().as_millis();
        std::thread::sleep(std::time::Duration::from_millis(600));
        let rec2 = r.stop().expect("recorded2");
        println!("warm open {open_ms} ms, duration_ms={}", rec2.duration_ms);
        assert!(open_ms < 50);
        assert!(rec2.duration_ms > 400 && rec2.duration_ms < 1000);
    }
}
