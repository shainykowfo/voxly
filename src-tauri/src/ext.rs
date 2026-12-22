//! Расширения (выключены по умолчанию): история буфера обмена (текст, ссылки, картинки), пипетка цвета.
//! Keep Awake и процессы — в sys.rs.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::System::DataExchange::*;

/// Наши временные записи в буфер (вставка диктовки) не попадают в историю.
pub static IGNORE_UNTIL: AtomicI64 = AtomicI64::new(0);
pub fn ignore_clipboard(ms: i64) {
    let until = chrono::Utc::now().timestamp_millis() + ms;
    if until > IGNORE_UNTIL.load(Ordering::Relaxed) {
        IGNORE_UNTIL.store(until, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Clip {
    pub id: u64,
    pub ts: i64,
    /// text | link | color | image
    pub kind: String,
    pub text: String,
    pub app: String,
    pub w: u32,
    pub h: u32,
    pub hash: u64,
}

pub static CLIP_ON: AtomicBool = AtomicBool::new(false);
pub static CLIP_KEEP_DAYS: AtomicI64 = AtomicI64::new(7);
pub static CLIPS: Mutex<Vec<Clip>> = Mutex::new(Vec::new());
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Менеджеры паролей помечают свои записи — такие не сохраняем.
fn excluded() -> bool {
    unsafe {
        let a = RegisterClipboardFormatW(wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr());
        let b = RegisterClipboardFormatW(wide("Clipboard Viewer Ignore").as_ptr());
        let c = RegisterClipboardFormatW(wide("CanIncludeInClipboardHistory").as_ptr());
        (a != 0 && IsClipboardFormatAvailable(a) != 0) || (b != 0 && IsClipboardFormatAvailable(b) != 0) || (c != 0 && IsClipboardFormatAvailable(c) != 0)
    }
}

pub fn classify(t: &str) -> &'static str {
    let s = t.trim();
    if (s.starts_with("http://") || s.starts_with("https://")) && !s.contains(char::is_whitespace) {
        "link"
    } else if parse_color(s).is_some() {
        "color"
    } else {
        "text"
    }
}

fn clips_dir() -> Option<PathBuf> {
    DIR.lock().unwrap().as_ref().map(|d| d.join("clips"))
}

pub fn image_path(id: u64) -> Option<PathBuf> {
    clips_dir().map(|d| d.join(format!("{id}.png")))
}

fn save_index() {
    let Some(d) = DIR.lock().unwrap().clone() else { return };
    let v = CLIPS.lock().unwrap().clone();
    let tmp = d.join("clipboard.json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec(&v).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, d.join("clipboard.json"));
    }
}

fn drop_image(c: &Clip) {
    if c.kind == "image" {
        if let Some(p) = image_path(c.id) {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn prune(v: &mut Vec<Clip>) {
    let days = CLIP_KEEP_DAYS.load(Ordering::Relaxed);
    if days > 0 {
        let cut = chrono::Local::now().timestamp_millis() - days * 86_400_000;
        v.iter().filter(|c| c.ts < cut).for_each(drop_image);
        v.retain(|c| c.ts >= cut);
    }
    while v.len() > 1000 {
        if let Some(c) = v.pop() {
            drop_image(&c);
        }
    }
}

fn hash_bytes(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

pub fn start_clipboard_watch(dir: PathBuf) {
    if let Ok(s) = std::fs::read_to_string(dir.join("clipboard.json")) {
        let mut v: Vec<Clip> = serde_json::from_str(&s).unwrap_or_default();
        v.retain(|c| c.id != 0);
        *CLIPS.lock().unwrap() = v;
    }
    *DIR.lock().unwrap() = Some(dir);
    std::thread::spawn(move || {
        let mut last = unsafe { GetClipboardSequenceNumber() };
        loop {
            std::thread::sleep(std::time::Duration::from_millis(450));
            let seq = unsafe { GetClipboardSequenceNumber() };
            if seq == last {
                continue;
            }
            last = seq;
            if !CLIP_ON.load(Ordering::Relaxed) || chrono::Utc::now().timestamp_millis() < IGNORE_UNTIL.load(Ordering::Relaxed) || excluded() {
                continue;
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
            let Ok(mut cb) = arboard::Clipboard::new() else { continue };
            let now = chrono::Local::now().timestamp_millis();
            let app = crate::winutil::foreground().exe;
            if let Ok(text) = cb.get_text() {
                if text.trim().is_empty() || text.len() > 200_000 {
                    continue;
                }
                let mut v = CLIPS.lock().unwrap();
                v.retain(|c| !(c.kind != "image" && c.text == text));
                v.insert(0, Clip { id: now as u64, ts: now, kind: classify(&text).into(), text, app, ..Default::default() });
                prune(&mut v);
            } else if let Ok(img) = cb.get_image() {
                if img.width * img.height > 40_000_000 {
                    continue;
                }
                let h = hash_bytes(&img.bytes);
                let mut v = CLIPS.lock().unwrap();
                if let Some(pos) = v.iter().position(|c| c.kind == "image" && c.hash == h) {
                    let mut c = v.remove(pos);
                    c.ts = now;
                    v.insert(0, c);
                } else {
                    let Some(png) = crate::winutil::rgba_png(img.width as u32, img.height as u32, &img.bytes) else { continue };
                    let id = now as u64;
                    let Some(d) = clips_dir() else { continue };
                    let _ = std::fs::create_dir_all(&d);
                    if std::fs::write(d.join(format!("{id}.png")), png).is_err() {
                        continue;
                    }
                    v.insert(0, Clip { id, ts: now, kind: "image".into(), text: format!("Image {}×{}", img.width, img.height), app, w: img.width as u32, h: img.height as u32, hash: h });
                }
                prune(&mut v);
            } else {
                continue;
            }
            save_index();
        }
    });
}

pub fn clips(query: &str, kind: &str, limit: usize) -> Vec<Clip> {
    let q = query.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    CLIPS
        .lock()
        .unwrap()
        .iter()
        .filter(|c| kind.is_empty() || c.kind == kind)
        .filter(|c| {
            let t = format!("{} {}", c.text.to_lowercase(), c.app.to_lowercase());
            words.iter().all(|w| t.contains(w))
        })
        .take(limit)
        .cloned()
        .collect()
}

pub fn delete(id: u64) {
    let mut v = CLIPS.lock().unwrap();
    if let Some(c) = v.iter().find(|c| c.id == id) {
        drop_image(c);
    }
    v.retain(|c| c.id != id);
    drop(v);
    save_index();
}

pub fn clear() {
    CLIPS.lock().unwrap().clear();
    if let Some(d) = clips_dir() {
        let _ = std::fs::remove_dir_all(d);
    }
    save_index();
}

/// Положить запись в буфер обмена (текст или картинку).
pub fn to_clipboard(id: u64) -> Result<Clip, String> {
    let c = CLIPS.lock().unwrap().iter().find(|c| c.id == id).cloned().ok_or("Not found")?;
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    ignore_clipboard(800);
    if c.kind == "image" {
        let (w, h, buf) = decode_png(&image_path(id).ok_or("no dir")?)?;
        cb.set_image(arboard::ImageData { width: w, height: h, bytes: buf.into() }).map_err(|e| e.to_string())?;
    } else {
        cb.set_text(c.text.clone()).map_err(|e| e.to_string())?;
    }
    Ok(c)
}

fn decode_png(p: &std::path::Path) -> Result<(usize, usize, Vec<u8>), String> {
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).map_err(|e| e.to_string())?));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut r = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    if info.color_type != png::ColorType::Rgba {
        return Err("unsupported image".into());
    }
    Ok((info.width as usize, info.height as usize, buf))
}

// ---------------- цвет ----------------

pub static RECENT_COLORS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn parse_color(s: &str) -> Option<(u8, u8, u8)> {
    let t = s.trim().to_lowercase();
    if let Some(h) = t.strip_prefix('#') {
        let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
        if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
            let v = u32::from_str_radix(&h, 16).ok()?;
            return Some(((v >> 16) as u8, (v >> 8) as u8, v as u8));
        }
        return None;
    }
    if let Some(r) = t.strip_prefix("rgb(") {
        let n: Vec<u8> = r.trim_end_matches(')').split(|c| c == ',' || c == ' ').filter(|x| !x.is_empty()).filter_map(|x| x.parse().ok()).collect();
        if n.len() >= 3 {
            return Some((n[0], n[1], n[2]));
        }
    }
    None
}

fn hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if mx == mn {
        return (0.0, 0.0, l * 100.0);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h * 60.0, s * 100.0, l * 100.0)
}

fn oklch(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let lin = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let ll = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    let c = (a * a + bb * bb).sqrt();
    let mut h = bb.atan2(a).to_degrees();
    if h < 0.0 {
        h += 360.0;
    }
    (ll * 100.0, c, h)
}

pub fn format_color(rgb: (u8, u8, u8), fmt: &str) -> String {
    let (r, g, b) = rgb;
    match fmt {
        "rgb" => format!("rgb({r}, {g}, {b})"),
        "hsl" => {
            let (h, s, l) = hsl(r, g, b);
            format!("hsl({:.0}, {:.0}%, {:.0}%)", h, s, l)
        }
        "oklch" => {
            let (l, c, h) = oklch(r, g, b);
            format!("oklch({:.1}% {:.3} {:.1})", l, c, h)
        }
        _ => format!("#{r:02X}{g:02X}{b:02X}"),
    }
}

pub fn remember_color(hex: &str) {
    let mut v = RECENT_COLORS.lock().unwrap();
    v.retain(|c| c != hex);
    v.insert(0, hex.to_string());
    v.truncate(24);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colors() {
        let mint = parse_color("#7cf0a6").unwrap();
        assert_eq!(format_color(mint, "hex"), "#7CF0A6");
        assert_eq!(format_color(mint, "rgb"), "rgb(124, 240, 166)");
        assert_eq!(format_color((255, 0, 0), "hsl"), "hsl(0, 100%, 50%)");
        assert!(format_color((255, 255, 255), "oklch").starts_with("oklch(100.0% 0.000"));
        assert_eq!(classify("https://voxly.app"), "link");
        assert_eq!(classify("#FFF"), "color");
        assert_eq!(classify("hello"), "text");
    }

    #[test]
    fn image_roundtrip_and_search() {
        let dir = std::env::temp_dir().join(format!("voxly-ext-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("clips"));
        *DIR.lock().unwrap() = Some(dir.clone());
        let rgba: Vec<u8> = (0..4 * 3 * 2).map(|i| (i * 10) as u8).collect();
        let png = crate::winutil::rgba_png(3, 2, &rgba).unwrap();
        std::fs::write(image_path(42).unwrap(), png).unwrap();
        let (w, h, back) = decode_png(&image_path(42).unwrap()).unwrap();
        assert_eq!((w, h), (3, 2));
        assert_eq!(back, rgba);
        let now = chrono::Local::now().timestamp_millis();
        {
            let mut v = CLIPS.lock().unwrap();
            v.clear();
            v.push(Clip { id: 1, ts: now, kind: "link".into(), text: "https://voxly.app/docs".into(), app: "chrome.exe".into(), ..Default::default() });
            v.push(Clip { id: 42, ts: now - 1000, kind: "image".into(), text: "Image 3×2".into(), app: "SnippingTool.exe".into(), w: 3, h: 2, ..Default::default() });
            v.push(Clip { id: 3, ts: now - 30 * 86_400_000, kind: "text".into(), text: "old".into(), ..Default::default() });
            prune(&mut v);
            assert_eq!(v.len(), 2, "items older than 7 days are dropped");
        }
        assert_eq!(clips("voxly docs", "", 10).len(), 1);
        assert_eq!(clips("", "image", 10)[0].id, 42);
        assert_eq!(clips("snipping", "", 10).len(), 1);
        delete(42);
        assert!(!image_path(42).unwrap().exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
