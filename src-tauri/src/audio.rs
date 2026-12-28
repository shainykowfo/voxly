//! Запись микрофона (cpal) в отдельном потоке, уровень громкости для волны, WAV 16 кГц моно.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;

/// Сколько держать микрофон открытым после диктовки: повторный старт — ~50 мс вместо ~450.
const WARM: Duration = Duration::from_secs(180);

type Live = (cpal::Stream, Arc<Mutex<Vec<f32>>>, u32, Arc<Mutex<f32>>, Arc<AtomicBool>);
use std::sync::{Arc, Mutex};

pub static LEVEL: AtomicU32 = AtomicU32::new(0); // f32 bits, 0..1

pub struct Recorded {
    pub samples: Vec<f32>, // моно, 16 кГц
    pub duration_ms: u64,
    pub peak_rms: f32,
}

enum Cmd {
    Start(Option<String>, Sender<Result<(), String>>),
    Stop(Sender<Option<Recorded>>),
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

impl Recorder {
    pub fn new() -> Self {
        let (tx, rx) = channel::<Cmd>();
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                // (поток, имя устройства); поток живёт WARM после последней записи
                let mut active: Option<(Live, Option<String>)> = None;
                loop {
                    let cmd = match rx.recv_timeout(WARM) {
                        Ok(c) => c,
                        Err(RecvTimeoutError::Timeout) => {
                            let idle = active.as_ref().map(|((.., cap), _)| !cap.load(Ordering::Relaxed)).unwrap_or(false);
                            if idle {
                                active = None; // закрыть микрофон после простоя
                            }
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    match cmd {
                        Cmd::Start(dev, reply) => {
                            let same = matches!(&active, Some((_, d)) if *d == dev);
                            if !same {
                                active = None;
                                match open_stream(dev.as_deref()) {
                                    Ok(s) => active = Some((s, dev)),
                                    Err(e) => {
                                        let _ = reply.send(Err(e));
                                        continue;
                                    }
                                }
                            }
                            let ((_, buf, _, peak, cap), _) = active.as_ref().unwrap();
                            buf.lock().unwrap().clear();
                            *peak.lock().unwrap() = 0.0;
                            cap.store(true, Ordering::Relaxed);
                            let _ = reply.send(Ok(()));
                        }
                        Cmd::Stop(reply) => {
                            let out = active.as_ref().map(|((_, buf, rate, peak, cap), _)| {
                                cap.store(false, Ordering::Relaxed);
                                let raw = std::mem::take(&mut *buf.lock().unwrap());
                                let samples = resample(&raw, *rate, 16000);
                                let duration_ms = (samples.len() as u64 * 1000) / 16000;
                                let peak_rms = *peak.lock().unwrap();
                                Recorded { samples, duration_ms, peak_rms }
                            });
                            // пустой буфер = поток умер (микрофон отключили) — переоткрыть в следующий раз
                            if out.as_ref().map(|r| r.samples.is_empty()).unwrap_or(false) {
                                active = None;
                            }
                            LEVEL.store(0, Ordering::Relaxed);
                            let _ = reply.send(out);
                        }
                    }
                }
            })
            .expect("audio thread");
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

fn open_stream(name: Option<&str>) -> Result<Live, String> {
    let host = cpal::default_host();
    let device = match name {
        Some(n) if !n.is_empty() => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|d| d.name().map(|x| x == n).unwrap_or(false))
            .or_else(|| host.default_input_device()),
        _ => host.default_input_device(),
    }
    .ok_or("No microphone found")?;
    let cfg = device.default_input_config().map_err(|e| e.to_string())?;
    let rate = cfg.sample_rate().0;
    let ch = cfg.channels() as usize;
    let buf = Arc::new(Mutex::new(Vec::<f32>::with_capacity(rate as usize * 30)));
    let peak = Arc::new(Mutex::new(0f32));
    let cap = Arc::new(AtomicBool::new(false));
    let err = |e| eprintln!("audio error: {e}");

    fn push(data: &[f32], ch: usize, buf: &Arc<Mutex<Vec<f32>>>, peak: &Arc<Mutex<f32>>, cap: &AtomicBool) {
        if !cap.load(Ordering::Relaxed) {
            return; // микрофон тёплый, но не пишем
        }
        let mut b = buf.lock().unwrap();
        let mut sum = 0f32;
        let mut n = 0usize;
        for frame in data.chunks(ch) {
            let m = frame.iter().sum::<f32>() / ch as f32;
            b.push(m);
            sum += m * m;
            n += 1;
        }
        if n > 0 {
            let rms = (sum / n as f32).sqrt();
            let lvl = (rms * 8.0).min(1.0);
            LEVEL.store(lvl.to_bits(), Ordering::Relaxed);
            let mut p = peak.lock().unwrap();
            if rms > *p {
                *p = rms;
            }
        }
    }

    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => {
            let (b, p, c) = (buf.clone(), peak.clone(), cap.clone());
            device.build_input_stream(&cfg.clone().into(), move |d: &[f32], _: &_| push(d, ch, &b, &p, &c), err, None)
        }
        cpal::SampleFormat::I16 => {
            let (b, p, c) = (buf.clone(), peak.clone(), cap.clone());
            device.build_input_stream(
                &cfg.clone().into(),
                move |d: &[i16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|s| *s as f32 / 32768.0).collect();
                    push(&f, ch, &b, &p, &c)
                },
                err,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let (b, p, c) = (buf.clone(), peak.clone(), cap.clone());
            device.build_input_stream(
                &cfg.clone().into(),
                move |d: &[u16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).collect();
                    push(&f, ch, &b, &p, &c)
                },
                err,
                None,
            )
        }
        f => return Err(format!("Sample format {f:?} is not supported")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, buf, rate, peak, cap))
}

pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio) as usize;
    // Простое усреднение окна перед прореживанием (анти-алиасинг для 48k→16k).
    let win = ratio.max(1.0) as usize;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * ratio;
            let start = pos as usize;
            let end = (start + win).min(input.len());
            let s = &input[start..end.max(start + 1).min(input.len())];
            s.iter().sum::<f32>() / s.len().max(1) as f32
        })
        .collect()
}

/// Обрезать тишину в начале и конце (запас 250 мс): меньше аудио — быстрее Whisper и меньше «галлюцинаций».
pub fn trim_silence(samples: &[f32], peak_rms: f32) -> &[f32] {
    const FRAME: usize = 320; // 20 мс при 16 кГц
    const PAD: usize = 4000; // 250 мс
    let thr = (peak_rms * 0.12).max(0.006);
    let loud = |c: &[f32]| (c.iter().map(|x| x * x).sum::<f32>() / c.len().max(1) as f32).sqrt() > thr;
    let frames: Vec<&[f32]> = samples.chunks(FRAME).collect();
    let (Some(first), Some(last)) = (frames.iter().position(|c| loud(c)), frames.iter().rposition(|c| loud(c))) else {
        return samples;
    };
    let start = (first * FRAME).saturating_sub(PAD);
    let end = ((last + 1) * FRAME + PAD).min(samples.len());
    &samples[start..end]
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
        .filter(|&(_, _, len)| len >= 25_600)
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
        assert_eq!(t.len(), 8000 + 2 * 4000);
        assert_eq!(trim_silence(&[0.0; 1000], 0.0).len(), 1000);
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
