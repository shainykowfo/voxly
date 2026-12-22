//! Экран в macOS. Координаты — точки: в них же работают мышь и дерево AX.
use super::Frame;
use crate::mac::*;

fn frame(r: Rect) -> Frame {
    Frame { left: r.at.x as i32, top: r.at.y as i32, width: r.size.w as i32, height: r.size.h as i32 }
}

pub fn window_rect(id: isize) -> Option<Frame> {
    window_info(id).map(|w| frame(w.rect)).filter(|f| f.width >= 10)
}

/// Монитор, на котором окно (или основной).
pub fn monitor_rect(id: isize) -> Frame {
    let main = frame(unsafe { CGDisplayBounds(CGMainDisplayID()) });
    let Some(w) = window_rect(id) else { return main };
    let (cx, cy) = (w.left + w.width / 2, w.top + w.height / 2);
    displays().into_iter().map(frame).find(|m| cx >= m.left && cx < m.left + m.width && cy >= m.top && cy < m.top + m.height).unwrap_or(main)
}

/// BGRA-пиксели прямоугольника экрана в масштабе «одна точка — один пиксель».
pub fn grab(f: Frame) -> Result<Vec<u8>, String> {
    static ASKED: std::sync::Once = std::sync::Once::new();
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        ASKED.call_once(|| {
            unsafe { CGRequestScreenCaptureAccess() };
        });
        return Err("Voxly has no Screen Recording permission: System Settings → Privacy & Security → Screen Recording.".into());
    }
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!("voxly-shot-{}-{}.png", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let ok = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-x", "-t", "png", "-R", &format!("{},{},{},{}", f.left, f.top, f.width, f.height)])
        .arg(&file)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let out = if ok { decode(&file, f) } else { Err("Could not capture the screen".into()) };
    let _ = std::fs::remove_file(&file);
    out
}

fn decode(file: &std::path::Path, f: Frame) -> Result<Vec<u8>, String> {
    let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).map_err(|e| e.to_string())?));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let ch = info.color_type.samples();
    if ch < 3 {
        return Err("Unexpected screenshot format".into());
    }
    let (sw, sh, w, h) = (info.width as usize, info.height as usize, f.width as usize, f.height as usize);
    let mut out = vec![0u8; w * h * 4];
    // экран Retina даёт 2×2 пикселя на точку — усредняем
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh / h).max(y * sh / h + 1).min(sh));
        for x in 0..w {
            let (x0, x1) = (x * sw / w, ((x + 1) * sw / w).max(x * sw / w + 1).min(sw));
            let mut sum = [0u32; 3];
            let mut n = 0u32;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = yy * info.line_size + xx * ch;
                    for c in 0..3 {
                        sum[c] += buf[p + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = (y * w + x) * 4;
            for c in 0..3 {
                out[o + 2 - c] = (sum[c] / n.max(1)) as u8;
            }
            out[o + 3] = 255;
        }
    }
    Ok(out)
}

pub fn pixel(x: i32, y: i32) -> (u8, u8, u8) {
    match grab(Frame { left: x, top: y, width: 1, height: 1 }) {
        Ok(p) => (p[2], p[1], p[0]),
        Err(e) => {
            crate::log::log(&format!("pixel: {e}"));
            (0, 0, 0)
        }
    }
}
