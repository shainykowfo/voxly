//! Поправки человека без облака: «в понедельник, нет, точнее, во вторник» → «во вторник».
//! Меняем только однородное: день на день, время на время, число на число, имя на имя,
//! слово с тем же предлогом или той же формой. Сомневаешься — оставляешь как сказано.
//! Здесь же слова-паразиты: «ну», «короче», «типа», «как бы», «you know», «halt» — только вставные.
use crate::compose::{toks, Tok};

// ---------------- вычеркнуть последнее предложение ----------------

const SCRATCH: &[&str] = &[
    "вычеркни это", "вычеркни эту фразу", "вычеркните это", "удали это", "удали последнее", "убери это", "сотри это", "отмени это", "забудь это", "не пиши это",
    "scratch that", "strike that", "delete that", "delete this", "remove that", "erase that", "forget that", "cancel that", "never mind", "nevermind",
    "streich das", "streiche das", "streich es", "streiche es", "lösch das", "lösche das", "vergiss das", "vergiss es", "das war falsch",
];

fn scratch_once(text: &str) -> Option<String> {
    let t = toks(text);
    if t.is_empty() {
        return None;
    }
    let mut hit: Option<usize> = None;
    for ph in SCRATCH {
        let ws: Vec<&str> = ph.split(' ').collect();
        if ws.len() > t.len() {
            continue;
        }
        let start = t.len() - ws.len();
        if ws.iter().enumerate().all(|(k, w)| t[start + k].low.as_ref() == *w) {
            hit = Some(hit.map_or(start, |h: usize| h.min(start)));
        }
    }
    let start = hit?;
    // после команды — только знаки и пробелы
    if text[t[t.len() - 1].e..].chars().any(char::is_alphanumeric) {
        return None;
    }
    let prefix = text[..t[start].s].trim_end_matches([' ', '\t', ',', ';', '—', '–', '-']);
    if prefix.trim().is_empty() {
        return Some(String::new());
    }
    // концы предложений: ! ? … новая строка и точка не внутри слова
    let chars: Vec<(usize, char)> = prefix.char_indices().collect();
    let mut ends: Vec<usize> = vec![];
    for (idx, &(i, c)) in chars.iter().enumerate() {
        let end = match c {
            '!' | '?' | '…' | '\n' => true,
            '.' => chars.get(idx + 1).is_none_or(|(_, n)| n.is_whitespace() || matches!(n, '"' | '»' | '“' | ')' | '…')),
            _ => false,
        };
        if end {
            ends.push(i + c.len_utf8());
        }
    }
    let keep = match ends.last() {
        None => 0,
        Some(&p) if p == prefix.len() && ends.len() < 2 => 0,
        Some(&p) if p == prefix.len() => ends[ends.len() - 2],
        Some(&p) => p,
    };
    Some(prefix[..keep].trim_end().to_string())
}

/// «Вычеркни это», «scratch that», «streich das» убирает последнее предложение.
pub fn scratch(text: &str) -> String {
    let mut s = text.to_string();
    for _ in 0..4 {
        match scratch_once(&s) {
            Some(next) if next != s => s = next,
            _ => break,
        }
    }
    s
}

// ---------------- поправки ----------------

/// Поправка из нескольких слов: работает и без запятой перед ней («нет точнее»).
/// Выборка по первому слову, чтобы не перебирать все фразы на каждом слове текста.
fn multi_for(first: &str) -> &'static [&'static str] {
    match first {
        "я" => &["я имел в виду", "я имею в виду"],
        "имею" => &["имею в виду"],
        "точнее" => &["точнее говоря", "точнее сказать"],
        "вернее" => &["вернее сказать"],
        "лучше" => &["лучше сказать"],
        "нет" => &["нет точнее", "нет вернее", "нет лучше", "нет ой"],
        "ой" => &["ой нет"],
        "хотя" => &["хотя нет"],
        "а" => &["а точнее", "а вернее", "а лучше"],
        "то" => &["то есть"],
        "nein" => &["nein genauer", "nein besser", "nein warte"],
        "genauer" => &["genauer gesagt"],
        "besser" => &["besser gesagt"],
        "ich" => &["ich meine"],
        "äh" => &["äh nein"],
        "no" => &["no wait", "no sorry", "no actually"],
        "actually" => &["actually no"],
        "sorry" => &["sorry no"],
        "i" => &["i mean"],
        "or" => &["or rather"],
        "make" => &["make that"],
        "wait" => &["wait no"],
        _ => &[],
    }
}

/// Поправка из одного слова: нужна запятая перед ней.
fn is_marker_one(w: &str) -> bool {
    matches!(
        w,
        "нет" | "точнее" | "вернее" | "ой" | "прости" | "простите" | "извини" | "извините" | "пардон" | "неправильно"
            | "nein" | "nee" | "genauer" | "quatsch" | "falsch" | "entschuldige" | "entschuldigung"
            | "actually" | "rather" | "sorry" | "oops" | "whoops" | "wait" | "no"
    )
}

/// Чем можно продолжить поправку после запятой: «нет, точнее, во вторник».
const CONTINUE_ONE: &[&str] = &["точнее", "вернее", "лучше", "давай", "давайте", "нет", "ой", "genauer", "besser", "nein", "nee", "wait", "actually", "sorry", "no", "rather"];

fn marker_at(t: &[Tok], i: usize) -> Option<(usize, bool, bool)> {
    // многословные маркеры проверяем раньше одиночных: «нет точнее» не станет «нет»
    let first = t.get(i)?.low.as_ref();
    for &p in multi_for(first) {
        let mut k = 0;
        let mut ok = true;
        for w in p.split(' ') {
            match t.get(i + k) {
                Some(tok) if tok.low.as_ref() == w => k += 1,
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let special = p == "i mean" || p == "ich meine";
            return Some((k, true, special));
        }
    }
    if i < t.len() && is_marker_one(first) {
        return Some((1, false, false));
    }
    None
}

/// «То есть» почти всегда поясняет сказанное, а не отменяет его.
fn explains(t: &[Tok], i: usize) -> bool {
    t[i].low.as_ref() == "то" && t.get(i + 1).is_some_and(|x| x.low.as_ref() == "есть")
}

/// После «то есть» заменяем только число на число, день на день, время на время и русское имя на имя.
fn replaces(a: &[&Tok], b: &[&Tok], text: &str) -> bool {
    a.iter().zip(b).all(|(x, y)| match kind(x, text) {
        k @ ("num" | "day" | "time") => kind(y, text) == k,
        "name" => kind(y, text) == "name" && [x, y].iter().all(|w| w.low.chars().all(|c| ('\u{0400}'..='\u{04FF}').contains(&c))),
        _ => false,
    })
}

fn sent_end(g: &str) -> bool {
    g.contains(['.', '!', '?', '…', '\n'])
}

/// Начало поправки в позиции i: (сколько слов занял маркер вместе с продолжением).
fn marker_start(text: &str, t: &[Tok], i: usize) -> Option<usize> {
    let (n, strong, special) = marker_at(t, i)?;
    let gap_before = if i > 0 { &text[t[i - 1].e..t[i].s] } else { "" };
    let comma_before = i > 0 && gap_before.contains([',', '—', '–']);
    if explains(t, i) && sent_end(gap_before) {
        return None;
    }
    if !strong && !comma_before {
        return None;
    }
    if special && !comma_before {
        return None;
    }
    let first_after = i + n;
    if first_after >= t.len() {
        return None;
    }
    let gap_after = &text[t[i + n - 1].e..t[first_after].s];
    if sent_end(gap_after) {
        return None;
    }
    if special && !(gap_after.contains(',') || t[first_after].t.chars().next().is_some_and(char::is_uppercase)) {
        return None;
    }
    // «хотя нет, в среду» и «no, at six» — поправка, «хотя нет уверенности» и «no money» — нет
    let first = t[i].low.as_ref();
    if matches!(first, "хотя" | "no") && !gap_after.contains([',', '—', '–']) && marker_at(t, first_after).is_none() {
        return None;
    }
    // перечисление отрицаний: «нет хлеба, нет молока», «no time, no money» — слова не выбрасываем
    if n == 1 && matches!(first, "нет" | "no" | "nein" | "nee") {
        let mut k = i;
        while k > 0 {
            if k < i && sent_end(&text[t[k - 1].e..t[k].s]) {
                break;
            }
            k -= 1;
            let w = t[k].low.as_ref();
            if matches!(w, "нет" | "нету" | "no" | "nein") || w.starts_with("kein") {
                return None;
            }
        }
    }
    // продолжение маркера: «нет, точнее,», «ой, нет,»
    let mut j = i + n;
    loop {
        let Some(next) = t.get(j) else { break };
        let g = &text[t[j - 1].e..next.s];
        if sent_end(g) {
            break;
        }
        let Some((n2, _s2, sp2)) = marker_at(t, j) else { break };
        let allowed = if n2 > 1 { true } else { CONTINUE_ONE.contains(&next.low.as_ref()) };
        if !allowed {
            break;
        }
        if n2 == 1 && !g.contains([',', '—', '–']) && !CONTINUE_ONE.contains(&next.low.as_ref()) {
            break;
        }
        if sp2 && !(g.contains(',') || t.get(j + n2).is_some_and(|x| x.t.chars().next().is_some_and(char::is_uppercase))) {
            break;
        }
        j += n2;
    }
    Some(j - i)
}

fn prep_class(w: &str) -> Option<&'static str> {
    Some(match w {
        "в" | "во" => "prep:v",
        "на" => "prep:na",
        "с" | "со" => "prep:s",
        "к" | "ко" => "prep:k",
        "о" | "об" | "обо" | "про" => "prep:o",
        "у" => "prep:u",
        "от" | "ото" => "prep:ot",
        "до" => "prep:do",
        "по" => "prep:po",
        "за" => "prep:za",
        "под" | "подо" => "prep:pod",
        "над" | "надо" => "prep:nad",
        "из" | "изо" => "prep:iz",
        "без" | "безо" => "prep:bez",
        "для" => "prep:dlya",
        "при" => "prep:pri",
        "через" => "prep:cherez",
        "после" => "prep:posle",
        "перед" | "передо" => "prep:pered",
        "около" => "prep:okolo",
        "возле" => "prep:vozle",
        "из-за" => "prep:izza",
        "из-под" => "prep:izpod",
        "am" | "an" => "prep:an",
        "um" => "prep:um",
        "im" | "in" => "prep:in",
        "auf" => "prep:auf",
        "zu" | "zum" | "zur" => "prep:zu",
        "mit" => "prep:mit",
        "nach" => "prep:nach",
        "vor" => "prep:vor",
        "für" => "prep:fur",
        "von" | "vom" => "prep:von",
        "bei" => "prep:bei",
        "aus" => "prep:aus",
        "über" => "prep:uber",
        "unter" => "prep:unter",
        "bis" => "prep:bis",
        "seit" => "prep:seit",
        "gegen" => "prep:gegen",
        "on" => "prep:on",
        "at" => "prep:at",
        "to" => "prep:to",
        "for" => "prep:for",
        "with" => "prep:with",
        "from" => "prep:from",
        "by" => "prep:by",
        "of" => "prep:of",
        "about" => "prep:about",
        "into" => "prep:into",
        "over" => "prep:over",
        "after" => "prep:after",
        "before" => "prep:before",
        "during" => "prep:during",
        "since" => "prep:since",
        "until" => "prep:until",
        "through" => "prep:through",
        _ => return None,
    })
}

const NUM_RU: &[&str] = &[
    "ноль", "один", "одна", "одно", "одной", "одного", "два", "две", "двух", "три", "трех", "трёх", "четыре", "четырех", "пять", "шесть", "семь", "восемь", "девять", "десять",
    "одиннадцать", "двенадцать", "тринадцать", "четырнадцать", "пятнадцать", "шестнадцать", "семнадцать", "восемнадцать", "девятнадцать", "двадцать", "тридцать", "сорок",
    "пятьдесят", "шестьдесят", "семьдесят", "восемьдесят", "девяносто", "сто", "двести", "триста", "четыреста", "пятьсот", "тысяча", "половина", "полвторого", "полтретьего",
];
const NUM_DE: &[&str] = &[
    "null", "eins", "ein", "eine", "einen", "einem", "einer", "zwei", "drei", "vier", "fünf", "fuenf", "sechs", "sieben", "acht", "neun", "zehn", "elf", "zwölf", "zwoelf",
    "dreizehn", "vierzehn", "fünfzehn", "sechzehn", "siebzehn", "achtzehn", "neunzehn", "zwanzig", "dreißig", "dreissig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig", "hundert",
];
const NUM_EN: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred",
];

fn is_number(w: &str) -> bool {
    let digits = !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    digits || NUM_RU.contains(&w) || NUM_DE.contains(&w) || NUM_EN.contains(&w)
}

fn starts_with_any(w: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| w.starts_with(s))
}

fn is_day(w: &str) -> bool {
    let ru = ["понедельник", "вторник", "сред", "четверг", "пятниц", "суббот", "воскресен", "сегодня", "завтра", "послезавтра", "вчера", "позавчера", "январ", "феврал", "март", "апрел", "мая", "июн", "июл", "август", "сентябр", "октябр", "ноябр", "декабр"];
    let de = ["montag", "dienstag", "mittwoch", "donnerstag", "freitag", "samstag", "sonnabend", "sonntag", "heute", "morgen", "gestern", "übermorgen", "januar", "februar", "märz", "april", "mai", "juni", "juli", "august", "september", "oktober", "november", "dezember"];
    let en = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "today", "tomorrow", "yesterday", "january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    starts_with_any(w, &ru) || starts_with_any(w, &de) || starts_with_any(w, &en)
}

fn is_time(w: &str) -> bool {
    let ru = ["час", "минут", "секунд", "утр", "вечер", "ноч", "днём", "днем", "дня", "полдень", "полудн"];
    let de = ["uhr", "minute", "stunde", "vormittag", "nachmittag", "abend", "nacht", "früh", "mittag"];
    let en = ["hour", "minute", "second", "morning", "afternoon", "evening", "night", "o'clock", "am", "pm", "noon", "midnight"];
    starts_with_any(w, &ru) || starts_with_any(w, &de) || starts_with_any(w, &en)
}

/// Что за слово: предлог, число, день, время, имя или обычное слово.
fn kind(tk: &Tok, _text: &str) -> &'static str {
    let w = tk.low.as_ref();
    if let Some(p) = prep_class(w) {
        return p;
    }
    if is_number(w) {
        return "num";
    }
    if is_day(w) {
        return "day";
    }
    if is_time(w) {
        return "time";
    }
    if tk.t.chars().next().is_some_and(char::is_uppercase) {
        return "name";
    }
    "other"
}

/// Та же форма слова: то же окончание (или та же конечная гласная/согласная).
fn same_form(a: &str, b: &str) -> bool {
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    if ca.len() < 2 || cb.len() < 2 {
        return false;
    }
    if a == b {
        return true;
    }
    let tail2 = |c: &[char]| c.len() >= 3;
    if tail2(&ca) && tail2(&cb) && ca[ca.len() - 2..] == cb[cb.len() - 2..] {
        return true;
    }
    fn cls(c: char) -> char {
        match c.to_lowercase().next().unwrap_or(c) {
            'а' | 'я' => 'a',
            'у' | 'ю' => 'u',
            'е' => 'e',
            'и' => 'i',
            'ы' => 'y',
            'о' => 'o',
            'й' | 'ь' => 's',
            c if c.is_alphabetic() => 'c',
            _ => '?',
        }
    }
    let (x, y) = (cls(*ca.last().unwrap_or(&'?')), cls(*cb.last().unwrap_or(&'?')));
    x == y && x != '?'
}

fn homogeneous(a: &[&Tok], b: &[&Tok], text: &str) -> bool {
    if a.is_empty() || a.len() != b.len() {
        return false;
    }
    // слово с тем же предлогом — уже однородное: «про отпуск» → «про зарплату», «в два» → «в три»
    let (ka, kb) = (kind(a[0], text), kind(b[0], text));
    if ka == kb && ka.starts_with("prep:") {
        return true;
    }
    a.iter().zip(b).all(|(x, y)| {
        let (kx, ky) = (kind(x, text), kind(y, text));
        if kx == ky && kx != "other" {
            return true;
        }
        kx == "other" && ky == "other" && same_form(x.low.as_ref(), y.low.as_ref())
    })
}

/// Первая поправка в тексте: заменить A на B. None — поправок нет или они неоднородные.
fn fix_one(text: &str) -> Option<String> {
    let t = toks(text);
    for i in 0..t.len() {
        let Some(mn) = marker_start(text, &t, i) else { continue };
        if i == 0 {
            continue;
        }
        let j = i + mn;
        if j >= t.len() {
            continue;
        }
        // A — кусок перед маркером до запятой, тире или конца предложения
        let mut a0 = i - 1;
        while a0 > 0 {
            let g = &text[t[a0 - 1].e..t[a0].s];
            if g.contains([',', ';', '.', '!', '?', '…', '\n', '—', '–']) {
                break;
            }
            a0 -= 1;
        }
        // B — кусок после маркера до запятой, тире или конца предложения
        let mut b1 = j;
        while b1 + 1 < t.len() {
            let g = &text[t[b1].e..t[b1 + 1].s];
            if g.contains([',', ';', '.', '!', '?', '…', '\n', '—', '–']) {
                break;
            }
            b1 += 1;
        }
        let a_seg = &t[a0..i];
        let b_seg = &t[j..=b1];
        let max = a_seg.len().min(b_seg.len());
        for k in (1..=max).rev() {
            let a: Vec<&Tok> = a_seg[a_seg.len() - k..].iter().collect();
            let b: Vec<&Tok> = b_seg[..k].iter().collect();
            if !homogeneous(&a, &b, text) || (explains(&t, i) && !replaces(&a, &b, text)) {
                continue;
            }
            let a_start = t[i - k].s;
            let b_start = t[j].s;
            let b_end = t[j + k - 1].e;
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..a_start]);
            out.push_str(&text[b_start..b_end]);
            out.push_str(&text[b_end..]);
            return Some(out);
        }
        // «в пять часов» → «в шесть», «два билета» → «три»: B короче A, лишний хвост A — уточнение (час, билеты)
        let b_len = b_seg.len();
        if b_len > 0 && b_len < a_seg.len() && !explains(&t, i) {
            for s in (0..=a_seg.len() - b_len).rev() {
                let extra = a_seg.len() - s - b_len;
                if extra == 0 || extra > 2 {
                    continue;
                }
                let a: Vec<&Tok> = a_seg[s..s + b_len].iter().collect();
                let b: Vec<&Tok> = b_seg.iter().collect();
                if !a.iter().zip(&b).any(|(x, y)| {
                    let (kx, ky) = (kind(x, text), kind(y, text));
                    kx == ky && kx != "other"
                }) {
                    continue;
                }
                if !homogeneous(&a, &b, text) {
                    continue;
                }
                if !a_seg[s + b_len..].iter().all(|x| matches!(kind(x, text), "other" | "time")) {
                    continue;
                }
                let a_start = t[a0 + s].s;
                let b_start = t[j].s;
                let b_end = t[j + b_len - 1].e;
                let mut out = String::with_capacity(text.len());
                out.push_str(&text[..a_start]);
                out.push_str(&text[b_start..b_end]);
                out.push_str(&text[b_end..]);
                return Some(out);
            }
        }
    }
    None
}

/// Поправки по порядку, пока находятся.
pub fn corrections(text: &str) -> String {
    let lower = text.to_lowercase();
    let wants_scratch = ["вычеркни", "удали это", "удали последнее", "убери это", "сотри это", "отмени это", "забудь это", "не пиши это", "scratch", "strike that", "delete that", "delete this", "remove that", "erase that", "forget that", "cancel that", "never mind", "nevermind", "streich", "lösch", "vergiss", "das war falsch"]
        .iter()
        .any(|h| lower.contains(h));
    let mut s = if wants_scratch { scratch(text) } else { text.to_string() };
    for _ in 0..8 {
        match fix_one(&s) {
            Some(next) if next != s => s = next,
            _ => break,
        }
    }
    s
}

/// Осталась ли явная поправка, которую правила не разобрали: «купи хлеб, нет, молоко».
pub fn has_correction(text: &str) -> bool {
    let t = toks(text);
    for i in 0..t.len() {
        let Some(mn) = marker_start(text, &t, i) else { continue };
        if i == 0 || i + mn >= t.len() || explains(&t, i) {
            continue;
        }
        // перед маркером есть слова в этом предложении
        let mut a0 = i - 1;
        while a0 > 0 {
            let g = &text[t[a0 - 1].e..t[a0].s];
            if g.contains([',', ';', '.', '!', '?', '…', '\n', '—', '–']) {
                break;
            }
            a0 -= 1;
        }
        if a0 < i {
            return true;
        }
    }
    false
}

// ---------------- слова-паразиты ----------------

/// После «ну» в начале фразы: это уже не паразит, а часть оборота («ну давай», «ну и что»).
const NU_KEEP: &[&str] = &[
    "давай", "давайте", "и", "что", "вот", "ладно", "хорошо", "все", "всё", "как", "так", "нет", "да", "может", "кажется", "пожалуй", "наконец", "уж", "просто", "прям", "прямо", "тебе", "вам",
    "погоди", "постой", "стоп", "хорош", "бывай", "чего", "сколько", "где", "когда", "куда", "зачем", "почему", "кто", "пошли", "поехали", "смотри", "гляди",
];

/// (сколько слов, можно в начале фразы, можно в начале фразы без запятой)
fn filler_at(t: &[Tok], i: usize) -> Option<(usize, bool, bool)> {
    let w = t.get(i)?.low.as_ref();
    let next_is = |x: &str| t.get(i + 1).is_some_and(|n| n.low.as_ref() == x);
    match w {
        "ну" | "короче" | "типа" => Some((1, true, true)),
        "как" if next_is("бы") => Some((2, true, true)),
        "you" if next_is("know") => Some((2, true, false)),
        "halt" => Some((1, false, false)),
        _ => None,
    }
}

fn keep_idiom(phrase: &str, t: &[Tok], after: usize) -> bool {
    let next = t.get(after).map(|x| x.low.as_ref());
    let next2 = t.get(after + 1).map(|x| x.low.as_ref());
    match phrase {
        "ну" => next.is_some_and(|w| NU_KEEP.contains(&w)) || (next == Some("и") && next2 == Some("что")),
        "короче" => next == Some("говоря"),
        "как бы" => next.is_some_and(|w| ["не", "то", "ни", "это"].contains(&w)),
        _ => false,
    }
}

/// Убрать вставные слова-паразиты: «Мы, короче, опоздали» → «Мы опоздали».
pub fn fillers(text: &str) -> String {
    let t = toks(text);
    let mut spans: Vec<(usize, usize)> = vec![];
    for i in 0..t.len() {
        let Some((n, start_ok, no_comma_ok)) = filler_at(&t, i) else { continue };
        let phrase = match t[i].low.as_ref() {
            "ну" => "ну",
            "короче" => "короче",
            "типа" => "типа",
            "как" => "как бы",
            "you" => "you know",
            "halt" => "halt",
            _ => "",
        };
        let prev_end = if i > 0 { t[i - 1].e } else { 0 };
        let gb = &text[prev_end..t[i].s];
        let after = i + n;
        let ga = if after < t.len() { &text[t[i + n - 1].e..t[after].s] } else { &text[t[i + n - 1].e..] };
        let comma_before = gb.contains([',', '—', '–']);
        let comma_after = ga.contains([',', '—', '–']);
        let start = i == 0 || (sent_end(gb) && !comma_before);
        let content = if after >= t.len() || sent_end(ga) {
            0
        } else {
            let mut cnt = 0;
            let mut k = after;
            while k < t.len() {
                if k > after {
                    let g = &text[t[k - 1].e..t[k].s];
                    if sent_end(g) {
                        break;
                    }
                }
                cnt += 1;
                k += 1;
            }
            cnt
        };
        let mut before = 0;
        let mut k = i;
        while k > 0 {
            let g = &text[t[k - 1].e..t[k].s];
            if sent_end(g) {
                break;
            }
            before += 1;
            k -= 1;
        }
        let next = t.get(after).map(|x| x.low.as_ref());
        let next2 = t.get(after + 1).map(|x| x.low.as_ref());
        let removable = if start {
            if !start_ok || content == 0 {
                false
            } else if comma_after {
                // «Ну, давай» — паразит; «Ну, и что?» — оборот
                !(phrase == "ну" && next == Some("и") && next2 == Some("что"))
            } else {
                no_comma_ok && content >= 3 && !keep_idiom(phrase, &t, after)
            }
        } else {
            comma_before && comma_after && before + content >= 2
        };
        if !removable {
            continue;
        }
        let left_end = if comma_before && i > 0 { t[i - 1].e } else { t[i].s };
        let right_start = if after < t.len() { t[after].s } else { text.len() };
        if right_start < left_end {
            continue;
        }
        if let Some(last) = spans.last_mut() {
            if left_end <= last.1 {
                last.1 = last.1.max(right_start);
                continue;
            }
        }
        spans.push((left_end, right_start));
    }
    if spans.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    let push = |out: &mut String, seg: &str| {
        let seg = seg.trim();
        if seg.is_empty() {
            return;
        }
        if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(seg);
    };
    for (a, b) in spans {
        let a = a.max(pos);
        if a > pos {
            push(&mut out, &text[pos..a]);
        }
        pos = b.max(pos);
    }
    if pos < text.len() {
        push(&mut out, &text[pos..]);
    }
    out
}
