//! Тишина во время диктовки: музыка и видео молчат, чтобы не попасть в запись и не мешать говорить.
//! Заглушаем устройство вывода и возвращаем только то, что заглушили сами.
use crate::log;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[cfg_attr(windows, path = "win/quiet.rs")]
#[cfg_attr(target_os = "macos", path = "mac/quiet.rs")]
mod sys;

/// Столько ждём, чтобы успел прозвучать сигнал начала.
const AFTER: Duration = Duration::from_millis(250);

static GEN: AtomicU64 = AtomicU64::new(0);
static HELD: Mutex<Option<String>> = Mutex::new(None);
/// Пока звук выключен нами, здесь лежит имя устройства: после сбоя звук вернётся при следующем запуске.
static MARK: Mutex<Option<PathBuf>> = Mutex::new(None);

fn mark(dev: Option<&str>) {
    if let Some(p) = MARK.lock().unwrap().as_ref() {
        let _ = match dev {
            Some(d) => std::fs::write(p, d),
            None => std::fs::remove_file(p),
        };
    }
}

/// Запомнить, где лежит пометка, и вернуть звук, если прошлый запуск оборвался посреди диктовки.
pub fn init(dir: &std::path::Path) {
    let p = dir.join("muted");
    let left = std::fs::read_to_string(&p).ok();
    *MARK.lock().unwrap() = Some(p);
    if let Some(dev) = left {
        std::thread::spawn(move || {
            sys::unmute(&dev);
            mark(None);
        });
    }
}

/// Выключить звук чуть позже начала записи.
pub fn hush() {
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(AFTER);
        let mut held = HELD.lock().unwrap();
        if GEN.load(Ordering::SeqCst) != gen || held.is_some() {
            return;
        }
        match sys::mute() {
            Ok(Some(dev)) => {
                mark(Some(&dev));
                *held = Some(dev);
            }
            Ok(None) => {} // звук и так выключен
            Err(e) => log::log(&format!("mute: {e}")),
        }
    });
}

/// Вернуть звук. Если человек включил его сам, ничего не изменится.
pub fn restore() {
    GEN.fetch_add(1, Ordering::SeqCst);
    unhush();
}

/// То же, но не ждать звуковую систему: из-за неё не должна зависнуть клавиша диктовки.
pub fn restore_soon() {
    GEN.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(unhush);
}

fn unhush() {
    if let Some(dev) = HELD.lock().unwrap().take() {
        sys::unmute(&dev);
        mark(None);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Меняет громкость на этом компьютере на долю секунды: только вручную.
    #[test]
    #[ignore]
    fn mutes_and_brings_back() {
        let before = sys::muted().unwrap();
        hush();
        std::thread::sleep(AFTER + Duration::from_millis(300));
        assert!(sys::muted().unwrap());
        restore();
        assert_eq!(sys::muted().unwrap(), before);
        // выключенный заранее звук остаётся выключенным
        let dev = sys::mute().unwrap();
        hush();
        std::thread::sleep(AFTER + Duration::from_millis(300));
        restore();
        assert!(sys::muted().unwrap());
        if let Some(d) = dev {
            sys::unmute(&d);
        }
        // короткое нажатие: звук не успевает выключиться
        hush();
        restore();
        std::thread::sleep(AFTER + Duration::from_millis(200));
        assert_eq!(sys::muted().unwrap(), before);
    }
}
