//! FLAC без зависимостей: фиксированные предсказатели и коды Райса.
//! Голос 16 кГц становится примерно вдвое меньше WAV, и запись быстрее доходит до Whisper.

const BLOCK: usize = 4096;

#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, bits: u32) {
        if bits == 0 {
            return;
        }
        self.acc = (self.acc << bits) | (v as u64 & ((1u64 << bits) - 1));
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
    }
    /// q нулей и единица.
    fn unary(&mut self, mut q: u32) {
        while q >= 31 {
            self.put(0, 31);
            q -= 31;
        }
        self.put(1, q + 1);
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

fn crc8(d: &[u8]) -> u8 {
    d.iter().fold(0u8, |c, b| (0..8).fold(c ^ b, |c, _| if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 }))
}

fn crc16(d: &[u8]) -> u16 {
    d.iter().fold(0u16, |c, b| (0..8).fold(c ^ ((*b as u16) << 8), |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 }))
}

/// Номер кадра в виде UTF-8.
fn frame_no(b: &mut Bits, n: u32) {
    match n {
        0..=0x7F => b.put(n, 8),
        0x80..=0x7FF => {
            b.put(0xC0 | (n >> 6), 8);
            b.put(0x80 | (n & 0x3F), 8);
        }
        _ => {
            b.put(0xE0 | (n >> 12), 8);
            b.put(0x80 | ((n >> 6) & 0x3F), 8);
            b.put(0x80 | (n & 0x3F), 8);
        }
    }
}

/// Остатки предсказателя порядка 0–4 (без первых order отсчётов).
fn residual(x: &[i32], order: usize) -> Vec<i32> {
    let mut d = x.to_vec();
    for k in 0..order {
        for i in (k + 1..d.len()).rev() {
            d[i] -= d[i - 1];
        }
    }
    d.split_off(order.min(x.len()))
}

fn frame(b: &mut Bits, x: &[i32], no: u32) {
    let start = b.out.len();
    b.put(0xFFF8, 16);
    let full = x.len() == BLOCK;
    b.put(if full { 12 } else { 7 }, 4);
    b.put(5, 4); // 16 кГц
    b.put(0, 4); // моно
    b.put(4, 3); // 16 бит
    b.put(0, 1);
    frame_no(b, no);
    if !full {
        b.put(x.len() as u32 - 1, 16);
    }
    let c = crc8(&b.out[start..]);
    b.put(c as u32, 8);

    let best = (0..=4usize.min(x.len().saturating_sub(1)))
        .map(|o| (residual(x, o), o))
        .min_by_key(|(r, _)| r.iter().map(|v| v.unsigned_abs() as u64).sum::<u64>())
        .unwrap();
    let (res, order) = best;
    b.put(0, 1);
    b.put(8 | order as u32, 6);
    b.put(0, 1);
    for v in &x[..order] {
        b.put(*v as u32, 16);
    }
    let parts: u32 = if full { 4 } else { 0 };
    b.put(0, 2);
    b.put(parts, 4);
    let step = x.len() >> parts;
    let mut at = 0;
    for p in 0..1usize << parts {
        let n = if p == 0 { step - order } else { step };
        let u: Vec<u32> = res[at..at + n].iter().map(|v| ((v << 1) ^ (v >> 31)) as u32).collect();
        at += n;
        let cost = |k: u32| u.iter().map(|v| (v >> k) as u64 + 1 + k as u64).sum::<u64>();
        let k = (0..=14u32).min_by_key(|k| cost(*k)).unwrap_or(0);
        b.put(k, 4);
        for v in u {
            b.unary(v >> k);
            b.put(v, k);
        }
    }
    b.align();
    let c = crc16(&b.out[start..]);
    b.put(c as u32, 16);
}

/// Моно 16 кГц f32 → FLAC 16 бит.
pub fn encode(samples: &[f32]) -> Vec<u8> {
    let pcm: Vec<i32> = samples.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i32).collect();
    let mut b = Bits { out: Vec::with_capacity(pcm.len() + 64), ..Default::default() };
    b.out.extend_from_slice(b"fLaC");
    b.put(0x80, 8);
    b.put(34, 24);
    b.put(BLOCK as u32, 16);
    b.put(BLOCK as u32, 16);
    b.put(0, 24);
    b.put(0, 24);
    b.put(16000, 20);
    b.put(0, 3);
    b.put(15, 5);
    b.put(0, 4);
    b.put(pcm.len() as u32, 32);
    b.out.extend_from_slice(&[0; 16]);
    for (i, x) in pcm.chunks(BLOCK).enumerate() {
        frame(&mut b, x, i as u32);
    }
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Read<'a>(&'a [u8], usize);
    impl Read<'_> {
        fn get(&mut self, n: u32) -> u32 {
            (0..n).fold(0, |v, _| {
                let bit = self.0[self.1 / 8] >> (7 - self.1 % 8) & 1;
                self.1 += 1;
                v << 1 | bit as u32
            })
        }
    }

    /// Маленький декодер по спецификации: проверяем, что звук не меняется.
    fn decode(d: &[u8]) -> Vec<i32> {
        assert_eq!(&d[..4], b"fLaC");
        let mut out = vec![];
        let mut r = Read(d, 42 * 8);
        while r.1 / 8 < d.len() {
            let start = r.1 / 8;
            assert_eq!(r.get(16), 0xFFF8);
            let size = r.get(4);
            r.get(12);
            let first = r.get(8);
            for _ in 0..(first as u8).leading_ones().saturating_sub(1) {
                r.get(8);
            }
            let n = if size == 12 { 4096 } else { r.get(16) as usize + 1 };
            let head = r.1 / 8;
            assert_eq!(r.get(8) as u8, crc8(&d[start..head]));
            r.get(1);
            let order = (r.get(6) - 8) as usize;
            r.get(1);
            let mut x: Vec<i32> = (0..order).map(|_| r.get(16) as u16 as i16 as i32).collect();
            r.get(2);
            let parts = r.get(4);
            for p in 0..1usize << parts {
                let k = r.get(4);
                for _ in 0..(n >> parts) - if p == 0 { order } else { 0 } {
                    let mut q = 0;
                    while r.get(1) == 0 {
                        q += 1;
                    }
                    let u = q << k | r.get(k);
                    let e = (u >> 1) as i32 ^ -((u & 1) as i32);
                    let l = x.len();
                    let g = |i: usize| x[l - i];
                    let pred = match order {
                        0 => 0,
                        1 => g(1),
                        2 => 2 * g(1) - g(2),
                        3 => 3 * g(1) - 3 * g(2) + g(3),
                        _ => 4 * g(1) - 6 * g(2) + 4 * g(3) - g(4),
                    };
                    x.push(pred + e);
                }
            }
            r.1 = r.1.div_ceil(8) * 8;
            let end = r.1 / 8;
            assert_eq!(r.get(16) as u16, crc16(&d[start..end]));
            out.extend(x);
        }
        out
    }

    #[test]
    fn lossless() {
        let mut seed = 1u32;
        let voice: Vec<f32> = (0..16000 * 3 + 777)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 16) as f32 / 65536.0 - 0.5;
                let t = i as f32 / 16000.0;
                (t * 900.0).sin() * 0.4 * (t * 3.0).sin().abs() + noise * 0.01
            })
            .collect();
        for s in [&voice[..], &voice[..1], &voice[..5], &[1.0, -1.0].repeat(5000)[..], &[0.0; 9000][..]] {
            let want: Vec<i32> = s.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i32).collect();
            assert_eq!(decode(&encode(s)), want);
        }
        assert!(encode(&voice).len() * 10 < voice.len() * 2 * 7);
        // длинная запись: номер кадра занимает 2 байта
        let long = voice.repeat(12);
        assert_eq!(decode(&encode(&long)).len(), long.len());
    }
}
