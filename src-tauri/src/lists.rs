//! Списки без облака: «первое… второе… третье», «во-первых… во-вторых», «пункт один… пункт два»,
//! first/second, erstens/zweitens. Нужно не меньше двух по порядку, каждое — в начале части фразы.
//! Вводная фраза заканчивается двоеточием, дальше «1. …» с новой строки.
use crate::compose::{toks, Tok};

fn boundary_before(text: &str, at: usize) -> bool {
    text[..at]
        .trim_end()
        .chars()
        .next_back()
        .is_none_or(|c| matches!(c, ',' | ';' | ':' | '.' | '!' | '?' | '…' | '\n' | '—' | '–' | '-' | '(' | '«' | '"' | '“' | '„' | '»'))
}

/// После порядкового слова без запятой: если дальше идёт существительное, это не список, а оборот.
const RU_NOUNS: &[&str] = &[
    "впечатление", "время", "место", "слово", "правило", "условие", "требование", "задание", "число", "полугодие", "квартал", "слагаемое", "свидание", "сентября", "октября", "ноября", "декабря",
    "января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "число", "дело", "письмо", "сообщение", "заявление", "вопрос", "вариант", "пункт", "пункта", "раз", "раза", "класс", "курс", "этап", "шаг",
];

fn ru_neuter(w: &str) -> Option<u32> {
    Some(match w {
        "первое" => 1,
        "второе" => 2,
        "третье" => 3,
        "четвертое" => 4,
        "пятое" => 5,
        "шестое" => 6,
        "седьмое" => 7,
        "восьмое" => 8,
        "девятое" => 9,
        "десятое" => 10,
        _ => return None,
    })
}

fn ru_masc(w: &str) -> Option<u32> {
    Some(match w {
        "первый" => 1,
        "второй" => 2,
        "третий" => 3,
        "четвертый" => 4,
        "пятый" => 5,
        "шестой" => 6,
        "седьмой" => 7,
        "восьмой" => 8,
        "девятый" => 9,
        "десятый" => 10,
        _ => return None,
    })
}

fn ru_series(w: &str) -> Option<u32> {
    Some(match w {
        "первых" => 1,
        "вторых" => 2,
        "третьих" => 3,
        "четвертых" => 4,
        "пятых" => 5,
        "шестых" => 6,
        "седьмых" => 7,
        "восьмых" => 8,
        "девятых" => 9,
        "десятых" => 10,
        _ => return None,
    })
}

fn card(w: &str, lang: &str) -> Option<u32> {
    let sets: [&[&str]; 10] = match lang {
        "ru" => [
            &["один", "одна", "1"],
            &["два", "две", "2"],
            &["три", "3"],
            &["четыре", "4"],
            &["пять", "5"],
            &["шесть", "6"],
            &["семь", "7"],
            &["восемь", "8"],
            &["девять", "9"],
            &["десять", "10"],
        ],
        "de" => [
            &["eins", "1"],
            &["zwei", "2"],
            &["drei", "3"],
            &["vier", "4"],
            &["fünf", "fuenf", "5"],
            &["sechs", "6"],
            &["sieben", "7"],
            &["acht", "8"],
            &["neun", "9"],
            &["zehn", "10"],
        ],
        _ => [
            &["one", "1"],
            &["two", "2"],
            &["three", "3"],
            &["four", "4"],
            &["five", "5"],
            &["six", "6"],
            &["seven", "7"],
            &["eight", "8"],
            &["nine", "9"],
            &["ten", "10"],
        ],
    };
    sets.iter().position(|set| set.contains(&w)).map(|i| i as u32 + 1)
}

fn de_series(w: &str) -> Option<u32> {
    Some(match w {
        "erstens" => 1,
        "zweitens" => 2,
        "drittens" => 3,
        "viertens" => 4,
        "fünftens" | "fuenftens" => 5,
        "sechstens" => 6,
        "siebtens" => 7,
        "achtens" => 8,
        "neuntens" => 9,
        "zehntens" => 10,
        _ => return None,
    })
}

fn en_series(w: &str) -> Option<u32> {
    Some(match w {
        "first" | "firstly" => 1,
        "second" | "secondly" => 2,
        "third" | "thirdly" => 3,
        "fourth" | "fourthly" => 4,
        "fifth" | "fifthly" => 5,
        "sixth" | "sixthly" => 6,
        "seventh" | "seventhly" => 7,
        "eighth" | "eighthly" => 8,
        "ninth" | "ninthly" => 9,
        "tenth" | "tenthly" => 10,
        _ => return None,
    })
}

/// Маркер списка в позиции i: сколько слов и какой номер.
fn marker_at(text: &str, t: &[Tok], i: usize) -> Option<(usize, u32)> {
    let w = t[i].low.as_ref();
    let next = t.get(i + 1).map(|x| x.low.as_ref());
    let after_byte = t[i].e;
    let comma_after = text[after_byte..].trim_start().starts_with([',', ':']);

    // русский: первое, второе...
    if let Some(num) = ru_neuter(w) {
        if !comma_after {
            if let Some(nx) = next {
                // «первое блюдо», «второе хуже»: слово среднего рода или сравнение, а не пункт списка
                if RU_NOUNS.contains(&nx) || (nx.ends_with(['о', 'е', 'ё', 'я']) && !nx.ends_with("ся")) {
                    return None;
                }
            }
        }
        return Some((1, num));
    }
    if let Some(num) = ru_masc(w) {
        // «первый вариант» — не список; «первый, купи» — список
        if !comma_after {
            return None;
        }
        return Some((1, num));
    }
    // во-первых, во-вторых...
    if let Some(rest) = w.strip_prefix("во-").or_else(|| w.strip_prefix("в-")) {
        if let Some(num) = ru_series(rest) {
            return Some((1, num));
        }
    }
    if matches!(w, "во" | "в") {
        if let Some(num) = next.and_then(ru_series) {
            return Some((2, num));
        }
    }
    // пункт один, пункт два...
    if w == "пункт" {
        if let Some(num) = next.and_then(|x| card(x, "ru").or_else(|| ru_masc(x))) {
            return Some((2, num));
        }
    }
    // немецкий: erstens, zweitens...; Punkt eins...
    if let Some(num) = de_series(w) {
        return Some((1, num));
    }
    if w == "punkt" {
        if let Some(num) = next.and_then(|x| card(x, "de")) {
            return Some((2, num));
        }
    }
    // английский: first, second...; point one...
    if let Some(num) = en_series(w) {
        // «first prize», «second chances»: без запятой после слова это не пункт списка
        if !comma_after && !w.ends_with("ly") {
            return None;
        }
        return Some((1, num));
    }
    if w == "point" {
        if let Some(num) = next.and_then(|x| card(x, "en")) {
            return Some((2, num));
        }
    }
    None
}

struct Mark {
    start_byte: usize,
    content_tok: usize,
    num: u32,
}

fn cap_first(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut done = false;
    for c in s.chars() {
        if !done && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            done = true;
        } else {
            out.push(c);
        }
    }
    out
}

fn build(text: &str, t: &[Tok], ms: &[Mark], run: &[usize]) -> Option<String> {
    let first = &ms[run[0]];
    let lead = text[..first.start_byte].trim_end_matches([' ', '\t', ',', ';', ':', '—', '–', '-', '.', '!', '?']);
    let mut items: Vec<String> = vec![];
    for (pos, &mi) in run.iter().enumerate() {
        let m = &ms[mi];
        let a = t.get(m.content_tok)?.s;
        let b = if pos + 1 < run.len() { ms[run[pos + 1]].start_byte } else { text.len() };
        if a >= b {
            return None;
        }
        let raw = &text[a..b];
        let item = raw.trim_start_matches([' ', '\t', ',', ';', ':', '—', '–', '-']).trim_end_matches([' ', '\t', ',', ';', '—', '–', '-']);
        if !item.chars().any(char::is_alphanumeric) {
            return None;
        }
        let mut s = cap_first(item).trim_end_matches([',', ';', ':']).trim_end().to_string();
        if !s.ends_with(['.', '!', '?', '…', ':', ')', '»', '“', '„', '"']) {
            s.push('.');
        }
        items.push(s);
    }
    let mut out = String::new();
    if !lead.trim().is_empty() {
        out.push_str(lead.trim_end());
        out.push_str(":\n");
    }
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{}. {item}", idx + 1));
    }
    Some(out)
}

/// Собрать список, если в тексте есть не меньше двух пунктов по порядку.
pub fn lists(text: &str) -> String {
    let t = toks(text);
    let mut ms: Vec<Mark> = vec![];
    let mut i = 0;
    while i < t.len() {
        if boundary_before(text, t[i].s) {
            if let Some((n, num)) = marker_at(text, &t, i) {
                let content_tok = i + n;
                if content_tok < t.len() {
                    ms.push(Mark { start_byte: t[i].s, content_tok, num });
                    i = content_tok;
                    continue;
                }
            }
        }
        i += 1;
    }
    for (fi, first) in ms.iter().enumerate() {
        if first.num != 1 {
            continue;
        }
        let mut run = vec![fi];
        let mut expect = 2;
        let mut k = fi + 1;
        while k < ms.len() && ms[k].num == expect {
            run.push(k);
            expect += 1;
            k += 1;
        }
        if run.len() < 2 {
            continue;
        }
        // после списка — или конец текста, или новый список с первого пункта
        if k < ms.len() && ms[k].num != 1 {
            continue;
        }
        if let Some(out) = build(text, &t, &ms, &run) {
            return out;
        }
    }
    text.to_string()
}
