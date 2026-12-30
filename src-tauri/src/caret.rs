//! Несколько знаков перед курсором в чужом поле: по ним выбираем пробел и первую букву. Дальше памяти они не уходят.
//! И место вставки для самообучения: читаем только его и 24 знака вокруг.
use std::time::Duration;

#[cfg_attr(windows, path = "win/caret.rs")]
#[cfg_attr(target_os = "macos", path = "mac/caret.rs")]
mod sys;

/// Больше не нужно: важны последний знак и начало строки.
const MAX: usize = 40;
/// Сколько знаков слева и справа от места вставки запоминаем как якорь.
const ANCHOR: usize = 24;

/// None — поле не читается, это пароль или программа не ответила вовремя.
pub fn before() -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(sys::before(MAX));
    });
    rx.recv_timeout(Duration::from_millis(150)).ok().flatten()
}

/// Место, куда только что вставили текст. Создаётся и читается в одном потоке (поток самообучения);
/// прочитанный текст нигде не сохраняется.
pub struct Spot(sys::Spot);

impl Spot {
    /// Запомнить место у курсора (курсор сразу после вставленного) и прочитать его.
    /// None — поле не читается, это пароль или вставленное не найдено рядом с курсором.
    pub fn new(inserted: &str) -> Option<Spot> {
        sys::Spot::new(inserted, ANCHOR).map(Spot)
    }

    /// Прочитать то же место снова: (текст слева от места вставки, текст на месте вставки сейчас, текст справа).
    /// None — поле не читается, пароль или якорь потерян.
    pub fn read(&self) -> Option<(String, String, String)> {
        self.0.read()
    }
}
