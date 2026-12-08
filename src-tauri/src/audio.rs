//! Запись микрофона (cpal) в отдельном потоке, уровень громкости для волны, WAV 16 кГц моно.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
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
                let mut active: Option<(cpal::Stream, Arc<Mutex<Vec<f32>>>, u32, Arc<Mutex<f32>>)> = None;
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        Cmd::Start(dev, reply) => {
                            active = None;
                            match open_stream(dev.as_deref()) {
                                Ok(s) => {
                                    active = Some(s);
                                    let _ = reply.send(Ok(()));
                                }
                                Err(e) => {
                                    let _ = reply.send(Err(e));
                                }
                            }
                        }
                        Cmd::Stop(reply) => {
                            let out = active.take().map(|(stream, buf, rate, peak)| {
                                drop(stream);
                                let raw = std::mem::take(&mut *buf.lock().unwrap());
                                let samples = resample(&raw, rate, 16000);
                                let duration_ms = (samples.len() as u64 * 1000) / 16000;
                                let peak_rms = *peak.lock().unwrap();
                                Recorded { samples, duration_ms, peak_rms }
                            });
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
        let (tx, rx) = channel();
        self.tx.send(Cmd::Start(device, tx)).map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    pub fn stop(&self) -> Option<Recorded> {
        let (tx, rx) = channel();
        self.tx.send(Cmd::Stop(tx)).ok()?;
        rx.recv().ok().flatten()
    }
}

fn open_stream(name: Option<&str>) -> Result<(cpal::Stream, Arc<Mutex<Vec<f32>>>, u32, Arc<Mutex<f32>>), String> {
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
    let err = |e| eprintln!("audio error: {e}");

    fn push(data: &[f32], ch: usize, buf: &Arc<Mutex<Vec<f32>>>, peak: &Arc<Mutex<f32>>) {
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
            let (b, p) = (buf.clone(), peak.clone());
            device.build_input_stream(&cfg.clone().into(), move |d: &[f32], _: &_| push(d, ch, &b, &p), err, None)
        }
        cpal::SampleFormat::I16 => {
            let (b, p) = (buf.clone(), peak.clone());
            device.build_input_stream(
                &cfg.clone().into(),
                move |d: &[i16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|s| *s as f32 / 32768.0).collect();
                    push(&f, ch, &b, &p)
                },
                err,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let (b, p) = (buf.clone(), peak.clone());
            device.build_input_stream(
                &cfg.clone().into(),
                move |d: &[u16], _: &_| {
                    let f: Vec<f32> = d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).collect();
                    push(&f, ch, &b, &p)
                },
                err,
                None,
            )
        }
        f => return Err(format!("Sample format {f:?} is not supported")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, buf, rate, peak))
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
    }
}
