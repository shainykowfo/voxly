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
