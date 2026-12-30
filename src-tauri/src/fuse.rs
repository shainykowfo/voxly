//! Кому верить: распознаванию на компьютере (GigaAM) или облачному Whisper.
//! Замер на русской речи: свой распознаватель ошибается вдвое реже, а любая замена его уверенных слов на слова Whisper
//! только портит текст. Whisper нужен для другого: он знает остальные языки и пишет незнакомые имена латиницей.
use crate::local::Word;

/// Ниже этой уверенности слово считаем сомнительным.
const DOUBT: f32 = 0.6;
/// Средняя уверенность всей записи: немецкая речь даёт 0,60–0,74, русская и английская — от 0,79.
const FOREIGN: f32 = 0.765;
/// То же для слова латиницей внутри русской речи.
const NAME: f32 = 0.8;

fn mean(w: &[Word]) -> f32 {
    if w.is_empty() {
        return 0.0;
    }
    w.iter().map(|x| x.sure).sum::<f32>() / w.len() as f32
}

/// Речь не на русском и не на английском: свой распознаватель записал её звуками.
pub fn foreign(words: &[Word]) -> bool {
    let doubts = words.iter().filter(|w| w.sure < DOUBT).count();
    match words.len() {
        0 => false,
        // одно-два слова: средняя уверенность ещё ничего не значит
        1..=3 => mean(words) < 0.55,
        n => mean(words) < FOREIGN && doubts * 100 >= n * 12,
    }
}

/// Сомнительное слово. Слово латиницей среди русских — обычно имя, и в именах свой распознаватель ошибается увереннее.
fn doubtful(w: &Word, russian: bool) -> bool {
    w.sure < if russian && latin(&w.text) { NAME } else { DOUBT }
}

fn russian(words: &[Word]) -> bool {
    words.len() < 4 || words.iter().filter(|w| latin(&w.text)).count() * 2 < words.len()
}

/// Уверен во всём: облако можно не ждать.
pub fn certain(words: &[Word]) -> bool {
    let ru = russian(words);
    !words.is_empty() && !words.iter().any(|w| doubtful(w, ru))
}

/// Кусок, распознанный отдельно, получился чисто: ему можно верить.
pub fn clean(words: &[Word]) -> bool {
    words.len() >= 2 && mean(words) >= 0.8 && words.iter().filter(|w| w.sure < DOUBT).count() * 5 <= words.len()
}

/// Одно-два слова, в которых модель сама сомневается.
pub fn rustle(words: &[Word]) -> bool {
    matches!(words.len(), 1 | 2) && mean(words) < 0.5
}

/// Больше половины слов — латиницей.
pub fn mostly_latin(text: &str) -> bool {
    let n = text.split_whitespace().filter(|w| !key(w).is_empty()).count();
    n > 0 && text.split_whitespace().filter(|w| latin(w)).count() * 2 > n
}

/// Фразы на другом языке внутри записи: сомнительных слов не меньше трёх и не меньше половины. Номера слов [от, до).
pub fn islands(words: &[Word]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < words.len() {
        if words[i].sure >= DOUBT {
            i += 1;
            continue;
        }
        // от сомнительного слова вправо, пока сомнительных не меньше половины
        let (mut n, mut end) = (0, i);
        for j in i..words.len() {
            n += (words[j].sure < DOUBT) as usize;
            if words[j].sure < DOUBT && n >= 3 && n * 2 >= j + 1 - i {
                end = j + 1;
            }
            if n * 3 < j + 1 - i {
                break;
            }
        }
        if end > i {
            out.push((i, end));
        }
        i = end.max(i + 1);
    }
    out
}

fn key(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).map(|c| if c == 'ё' { 'е' } else { c }).collect()
}

fn latin(s: &str) -> bool {
    s.chars().filter(|c| c.is_alphabetic()).count() >= 2 && s.chars().filter(|c| c.is_alphabetic()).all(|c| !('\u{0400}'..='\u{04FF}').contains(&c))
}

/// Общие слова двух записей по порядку: пары номеров.
fn common(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Слова и знаки: одиночный знак («—») приклеиваем к предыдущему слову, чтобы он не мешал сравнению.
fn glue(it: impl Iterator<Item = (String, Option<Word>)>) -> Vec<(String, Option<Word>)> {
    let mut out: Vec<(String, Option<Word>)> = vec![];
    for (t, w) in it {
        match out.last_mut() {
            Some(l) if key(&t).is_empty() => {
                l.0.push(' ');
                l.0.push_str(&t);
            }
            _ => out.push((t, w)),
        }
    }
    out
}

/// Свой текст, в который из ответа Whisper взяты незнакомые имена. Сколько мест взято — вторым числом.
pub fn merge(own: &[Word], cloud: &str) -> (String, usize) {
    let ru = russian(own);
    let a = glue(own.iter().map(|w| (w.text.clone(), Some(w.clone()))));
    let b = glue(cloud.split_whitespace().map(|t| (t.to_string(), None)));
    if b.is_empty() || a.is_empty() || a.len() > 4000 || b.len() > 4000 {
        return (a.into_iter().map(|x| x.0).collect::<Vec<_>>().join(" "), 0);
    }
    let (ka, kb): (Vec<String>, Vec<String>) = (a.iter().map(|x| key(&x.0)).collect(), b.iter().map(|x| key(&x.0)).collect());
    let mut pairs = common(&ka, &kb);
    pairs.push((a.len(), b.len()));
    let (mut i, mut j, mut out, mut taken): (usize, usize, Vec<String>, usize) = (0, 0, vec![], 0);
    for (x, y) in pairs {
        let (ours, theirs) = (&a[i..x], &b[j..y]);
        // своё слово сомнительное, а у Whisper здесь имя латиницей. Длинные расхождения не трогаем: так терялись целые фразы
        let doubt = ours.iter().any(|t| t.1.as_ref().is_some_and(|w| doubtful(w, ru)));
        let name = doubt && ours.len() <= 3 && theirs.len() <= ours.len() + 2 && theirs.iter().any(|t| latin(&t.0));
        if name {
            taken += 1;
        }
        out.extend((if name { theirs } else { ours }).iter().map(|t| t.0.clone()));
        if x < a.len() {
            out.push(a[x].0.clone());
        }
        (i, j) = (x + 1, y + 1);
    }
    (out.join(" "), taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// «слово:уверенность», по полсекунды на слово.
    fn own(s: &str) -> Vec<Word> {
        s.split_whitespace()
            .enumerate()
            .map(|(i, t)| {
                let (t, p) = t.rsplit_once('~').map_or((t, 0.95), |(t, p)| (t, p.parse().unwrap()));
                Word { text: t.into(), start: i as f32 * 0.5, end: i as f32 * 0.5 + 0.4, sure: p }
            })
            .collect()
    }

    #[test]
    fn own_words_win_over_whisper() {
        // так Whisper ошибался на живых записях
        let (t, n) = merge(&own("У неё частота это~0.5 важно, говоря простыми словами."), "У нее чистота важно говорят простыми словами");
        assert_eq!((t.as_str(), n), ("У неё частота это важно, говоря простыми словами.", 0));
        let (t, _) = merge(&own("Ну~0.4 там пылится пятое-десятое."), "Но появится пять-десять.");
        assert_eq!(t, "Ну там пылится пятое-десятое.");
    }

    #[test]
    fn unknown_names_come_from_whisper() {
        let (t, n) = merge(&own("Я хочу, чтобы ты Voxley~0.51 распознавание довёл"), "Я хочу, чтобы ты в Voxly распознавание довел");
        assert_eq!((t.as_str(), n), ("Я хочу, чтобы ты в Voxly распознавание довёл", 1));
        assert_eq!(merge(&own("Ultrafik.~0.55"), "Ultra Think.").0, "Ultra Think.");
        // уверенное имя не трогаем
        assert_eq!(merge(&own("открой GitHub сейчас"), "открой Git Hub сейчас").0, "открой GitHub сейчас");
    }

    #[test]
    fn whole_phrases_are_never_replaced() {
        // Whisper услышал только английский конец и выбросил русское начало
        let (t, n) = merge(&own("Мы вынуждены поступать так зе~0.4 миниатре~0.5 возьми~0.4 оф~0.3 thing."), "Do you suppose the miniature was a copy of the same thing.");
        assert_eq!((t.as_str(), n), ("Мы вынуждены поступать так зе миниатре возьми оф thing.", 0));
        // выдумка на тишине
        assert_eq!(merge(&own("Отправь им письмо."), "Отправь им письмо. Thanks for watching.").0, "Отправь им письмо.");
    }

    #[test]
    fn foreign_phrases_are_found() {
        assert_eq!(islands(&own("Мы вынуждены поступать зе~0.4 миниатре~0.5 возьми оф~0.3 сейм~0.5 thing.")), [(3, 8)]);
        assert_eq!(islands(&own("Мы это~0.5 вынуждены поступать так~0.4 зачастую интуитивно и быстро~0.5")), []);
        assert_eq!(islands(&own("Либе~0.5 грюсе~0.4 унд~0.5 дальше по-русски говорю я снова")), [(0, 3)]);
        assert!(mostly_latin("Liebe Grüße, Анна") && !mostly_latin("открой GitHub сейчас") && !mostly_latin("—"));
    }

    #[test]
    fn german_is_noticed() {
        let w = |p: &[f32]| p.iter().map(|&sure| Word { text: "x".into(), start: 0.0, end: 0.0, sure }).collect::<Vec<_>>();
        assert!(foreign(&w(&[0.5, 0.7, 0.8, 0.55, 0.9, 0.6])));
        assert!(!foreign(&w(&[0.95, 0.9, 0.5, 0.93, 0.97, 0.9])));
        assert!(!foreign(&w(&[0.6, 0.8])) && foreign(&w(&[0.4, 0.5])) && !foreign(&[]));
        assert!(certain(&w(&[0.9, 0.85])) && !certain(&w(&[0.9, 0.5])) && !certain(&[]));
    }

    #[test]
    fn dashes_do_not_break_the_comparison() {
        let (t, _) = merge(&own("Москва — столица, а Kovalski~0.4 — друг."), "Москва, столица, а Kowalski, друг.");
        assert_eq!(t, "Москва — столица, а Kowalski, друг.");
    }
}
