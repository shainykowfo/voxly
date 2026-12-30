//! Названия программ, сервисов и термины внутри русской речи: «курсор» → Cursor, «Elevron Labs» → ElevenLabs.
//! Сверяем с готовым списком (names.txt) точно, а по звучанию — только слова, которых нет ни в русском, ни в английском
//! словаре. Лишняя замена хуже пропущенной: обычные слова остаются как есть.
use crate::local::Word;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Название|как говорят|обычное слово, меняем рядом с подсказкой|то же, но ещё и только если модель сомневается
const LIST: &str = include_str!("names.txt");
/// Фильтр Блума: словоформы русского (А. И. Лебедев) и английского (SCOWL) словарей LibreOffice.
const KNOWN: &[u8] = include_bytes!("words.bloom");

const SHORT: &[&str] = &[
    "в", "во", "на", "и", "к", "ко", "с", "со", "у", "о", "об", "от", "до", "по", "за", "из", "для", "я", "не", "а", "но", "что", "как", "это", "мне", "его", "ее", "их", "the", "a", "an", "to", "in", "on", "of", "and", "is",
    "it", "for", "with", "my", "me", "der", "die", "das", "und",
];

/// Начала разговорных слов, которых нет в словаре.
const COMMON: &[&str] = &["трейдин", "трейдер", "трэйдин", "ноут", "опенер", "конверти", "флешк", "флэшк", "скальп", "коннект", "контент", "апдейт", "дедлайн", "созвон", "бэктест"];

const HINTS: &[&str] = &[
    "открой", "открою", "открыл", "открыла", "открыть", "откройте", "запусти", "запустить", "запустил", "включи", "установи", "установить", "скачай", "скачать", "обнови", "через", "в", "во", "спроси", "спросил", "попроси", "используй",
    "использую", "использовать", "зайди", "перейди", "подключи",
];

const ENDS: &[&str] = &["а", "у", "ом", "е", "ы", "и", "ов", "ам", "ами", "ах", "ой", "ю", "я"];

/// Слово есть в русском или английском словаре.
pub fn known(word: &str) -> bool {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in word.as_bytes() {
        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    let (a, d, m) = (h & 0xffff_ffff, (h >> 32) | 1, KNOWN.len() as u64 * 8);
    (0..5).all(|i| {
        let x = (a + i * d) % m;
        KNOWN[(x >> 3) as usize] & (1 << (x & 7)) != 0
    })
}

fn low(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

fn norm(s: &str) -> String {
    low(s).chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '.')).collect()
}

fn cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

/// Слова нет в словарях: либо имя, либо модель ослышалась.
fn unknown(w: &str) -> bool {
    let l = low(w);
    if cyrillic(&l) {
        l.split('-').all(|p| !known(p) && !COMMON.iter().any(|c| p.starts_with(c)))
    } else {
        !known(&l.replace('\'', ""))
    }
}

/// Звучание: русская и английская запись одного имени дают почти одну строку.
fn key(s: &str) -> Vec<char> {
    let mut s = low(s);
    if s.contains(|c: char| c.is_ascii_alphabetic()) {
        for (a, b) in [
            ("ph", "f"), ("th", "t"), ("wh", "v"), ("ck", "k"), ("sch", "s"), ("sh", "s"), ("ch", "ç"), ("qu", "kv"), ("x", "ks"), ("ee", "i"), ("ea", "i"), ("oo", "u"), ("ou", "u"), ("ow", "ou"), ("w", "v"), ("y", "i"), ("q", "k"),
            ("ce", "se"), ("ci", "si"), ("c", "k"),
        ] {
            s = s.replace(a, b);
        }
    }
    let mut out = String::new();
    for c in s.chars().filter(|c| c.is_alphanumeric()) {
        let t = match c {
            'а' | 'я' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' | 'э' => "e", 'з' => "z", 'и' | 'ы' => "i", 'й' => "i", 'к' => "k", 'л' => "l", 'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r", 'с' => "s",
            'т' => "t", 'у' | 'ю' => "u", 'ф' => "f", 'ж' => "j", 'х' => "h", 'ц' => "s", 'ч' | 'ç' => "c", 'ш' | 'щ' => "s", 'ъ' | 'ь' => "",
            _ => {
                out.push(c);
                ""
            }
        };
        out.push_str(t);
    }
    let mut v: Vec<char> = out.replace("dj", "j").chars().collect();
    v.dedup();
    v
}

fn vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

fn swap(a: char, b: char) -> f32 {
    if a == b {
        0.0
    } else if ["aoei", "uv", "td", "bp", "gkc", "zsj", "fv"].iter().any(|g| g.contains(a) && g.contains(b)) {
        0.5
    } else {
        1.0
    }
}

fn distance(a: &[char], b: &[char]) -> f32 {
    let drop = |c: char| if vowel(c) { 0.5 } else { 1.0 };
    let mut p = vec![0.0f32];
    for &c in b {
        p.push(p[p.len() - 1] + drop(c));
    }
    for &x in a {
        let mut q = vec![p[0] + drop(x)];
        for (j, &y) in b.iter().enumerate() {
            q.push((p[j + 1] + drop(x)).min(q[j] + drop(y)).min(p[j] + swap(x, y)));
        }
        p = q;
    }
    p[p.len() - 1]
}

#[derive(Default)]
struct List {
    keys: Vec<(&'static str, Vec<Vec<char>>)>,
    /// запись → (название, из скольких слов она бывает)
    exact: HashMap<String, (&'static str, Vec<usize>)>,
    weak: HashMap<String, &'static str>,
    doubt: HashMap<String, &'static str>,
}

/// Запись и её русские падежи, которых нет среди обычных слов.
fn forms(alias: &str) -> Vec<String> {
    let a = norm(alias);
    // «мета» → «мету» обычное слово; у «ютуб» такого не бывает, а фильтр изредка ошибается
    let base = known(&a);
    let mut out = vec![a.clone()];
    if a.chars().count() >= 4 && a.chars().next_back().is_some_and(|c| cyrillic(&c.to_string())) {
        let stem = a.strip_suffix(['а', 'я', 'ь', 'й']).unwrap_or(&a);
        out.extend(ENDS.iter().map(|e| format!("{stem}{e}")).filter(|f| !base || !known(f)));
    }
    out
}

fn list() -> &'static List {
    static L: OnceLock<List> = OnceLock::new();
    L.get_or_init(|| {
        let mut l = List::default();
        for line in LIST.lines().filter(|x| !x.trim().is_empty()) {
            let mut p = line.split('|');
            let name = p.next().unwrap_or("");
            let mut part = || p.next().unwrap_or("").split(',').map(str::trim).filter(|x| !x.is_empty()).collect::<Vec<_>>();
            let (said, weak, doubt) = (part(), part(), part());
            let mut keys: Vec<Vec<char>> = std::iter::once(name).chain(said.iter().copied()).map(key).collect();
            keys.sort();
            keys.dedup();
            l.keys.push((name, keys));
            if !known(&name.to_lowercase()) {
                l.exact.entry(norm(name)).or_insert((name, vec![])).1.push(name.split_whitespace().count());
            }
            for a in said {
                for f in forms(a) {
                    l.exact.entry(f).or_insert((name, vec![])).1.push(a.split_whitespace().count());
                }
            }
            for (from, to) in [(weak, &mut l.weak), (doubt, &mut l.doubt)] {
                for f in from.iter().flat_map(|a| forms(a)) {
                    to.entry(f).or_insert(name);
                }
            }
        }
        l
    })
}

/// Имена из заголовка окна: «main.rs — voxly — Zed» → voxly, Zed. Обычные слова не берём.
pub fn from_title(title: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    title
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| w.len() >= 5 && w.len() <= 24 && w.chars().all(|c| c.is_ascii_alphabetic()) && !known(&w.to_lowercase()) && seen.insert(w.to_lowercase()))
        .take(12)
        .map(String::from)
        .collect()
}

struct Tok {
    lead: String,
    core: String,
    tail: String,
    low: String,
    unknown: bool,
    sure: f32,
}

fn token(w: &Word) -> Tok {
    let edge = |c: char| !(c.is_alphanumeric() || c == '_');
    let t = w.text.as_str();
    let a = t.len() - t.trim_start_matches(edge).len();
    // «C++» и «C#» — знаки часть имени
    let mut b = t.trim_end_matches(edge).len().max(a);
    if t[b..].starts_with("++") {
        b += 2;
    } else if t[b..].starts_with('#') {
        b += 1;
    }
    let core = t[a..b].to_string();
    Tok { lead: t[..a].into(), tail: t[b..].into(), low: low(&core), unknown: !core.is_empty() && unknown(&core), core, sure: w.sure }
}

type Hit = (usize, usize, String);

struct Fix {
    t: Vec<Tok>,
    hit: Vec<Option<usize>>,
    hits: Vec<Hit>,
}

impl Fix {
    fn free(&self, i: usize, n: usize) -> bool {
        (i..i + n).all(|k| !self.t[k].core.is_empty() && self.hit[k].is_none()) && (i..i + n - 1).all(|k| self.t[k].tail.is_empty() && self.t[k + 1].lead.is_empty())
    }
    fn put(&mut self, i: usize, n: usize, name: &str) {
        self.hits.push((i, n, name.into()));
        for k in i..i + n {
            self.hit[k] = Some(self.hits.len() - 1);
        }
    }
    fn near(&self, i: usize) -> bool {
        (i.saturating_sub(5)..(i + 6).min(self.t.len())).any(|j| j != i && self.hit[j].is_some())
    }
    fn short(&self, i: usize) -> bool {
        SHORT.contains(&self.t[i].low.as_str())
    }
    fn joined(&self, i: usize, n: usize) -> String {
        self.t[i..i + n].iter().map(|x| x.core.as_str()).collect()
    }
}

/// Исправить названия. mine — словарь человека (важнее списка), window — имена из заголовка окна.
pub fn fix(words: &[Word], mine: &[String], window: &[String]) -> (Vec<Word>, Vec<(String, String)>) {
    if !words.iter().any(|w| cyrillic(&w.text)) && mine.is_empty() {
        return (words.to_vec(), vec![]);
    }
    let russian = words.iter().any(|w| cyrillic(&w.text));
    let l = list();
    let t: Vec<Tok> = words.iter().map(token).collect();
    let len = t.len();
    let mut f = Fix { hit: vec![None; len], hits: vec![], t };
    let own: HashMap<String, &str> = mine.iter().chain(window).map(|x| (norm(x), x.as_str())).collect();
    for n in (1..=4usize).rev() {
        for i in 0..(len + 1).saturating_sub(n) {
            if !f.free(i, n) {
                continue;
            }
            let c = norm(&f.joined(i, n));
            if let Some(name) = own.get(&c) {
                f.put(i, n, name);
            } else if let Some((name, sizes)) = l.exact.get(&c).filter(|_| russian) {
                if n == 1 || c.chars().count() >= 5 && (sizes.contains(&n) || !f.short(i) && !f.short(i + n - 1)) {
                    f.put(i, n, name);
                }
            }
        }
    }
    // по звучанию
    let own_keys: Vec<(&str, Vec<Vec<char>>, bool)> = mine.iter().map(|x| (x.as_str(), vec![key(x)], true)).chain(window.iter().map(|x| (x.as_str(), vec![key(x)], false))).collect();
    let mut found: Vec<(f32, usize, usize, String)> = vec![];
    for n in 1..=3usize {
        for i in 0..(len + 1).saturating_sub(n) {
            if !f.free(i, n) || f.short(i) || f.short(i + n - 1) {
                continue;
            }
            let odd = f.t[i..i + n].iter().filter(|x| x.unknown).count();
            // обычное слово, которое бывает названием, решает подсказка рядом, а не звучание
            if n == 1 && [&l.weak, &l.doubt].iter().any(|m| m.contains_key(&norm(&f.t[i].core))) {
                continue;
            }
            let sure = f.t[i..i + n].iter().map(|x| x.sure).fold(1.0, f32::min);
            if sure > 0.93 || odd == 0 && (sure > 0.8 || mine.is_empty()) {
                continue;
            }
            let k = key(&f.joined(i, n));
            let latin = !cyrillic(&f.joined(i, n));
            if k.len() < 4 || n > 1 && f.t[i..i + n].iter().any(|x| x.core.chars().count() < 2) {
                continue;
            }
            let mut best: Option<(f32, &str)> = None;
            let listed = l.keys.iter().filter(|_| russian && odd > 0).map(|(a, b)| (*a, b, false));
            for (name, keys, is_mine) in own_keys.iter().map(|(a, b, c)| (*a, b, *c)).chain(listed) {
                if odd == 0 && !is_mine {
                    continue;
                }
                for t in keys {
                    let (small, big) = (t.len().min(k.len()), t.len().max(k.len()));
                    if t.len() < 4 || big - small > if small < 6 { 1 } else { 2 } {
                        continue;
                    }
                    let mut d = distance(&k, t) / big as f32;
                    if swap(k[0], t[0]) == 1.0 {
                        d += 0.12;
                    }
                    let mut lim: f32 = match big {
                        0..=4 => 0.12,
                        5 => 0.17,
                        6 | 7 => 0.2,
                        _ => 0.24,
                    };
                    if latin && n == 1 {
                        lim *= 0.8; // латиницей модель пишет и чужие фамилии: Schwager — не Swagger
                    }
                    if n > 1 && odd < n {
                        lim *= 0.7;
                    }
                    if n > 1 {
                        lim = lim.min(if big >= 10 { 0.15 } else { 0.13 });
                    }
                    if is_mine {
                        // слова из обычного словаря ради своего термина меняем только при почти полном совпадении
                        (d, lim) = (d - 0.05, if odd > 0 { lim + 0.03 } else { 0.08 });
                    }
                    // «трейдинг» — не TradingView: целое слово внутри названия ещё не само название
                    let part = || big - small >= 2 && distance(&k[..small], &t[..small]) < 1.0;
                    if d <= lim && best.is_none_or(|b| d < b.0) && !part() {
                        best = Some((d, name));
                    }
                }
            }
            if let Some((d, name)) = best {
                found.push((d - 0.02 * n as f32, i, n, name.into()));
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, i, n, name) in found {
        if f.free(i, n) {
            f.put(i, n, &name);
        }
    }
    // обычные слова, которые бывают названиями: «открой курсор»
    for i in (0..len).filter(|_| russian) {
        if !f.free(i, 1) {
            continue;
        }
        let near = f.near(i);
        if f.t[i].core.contains('-') {
            let parts: Vec<String> = f.t[i]
                .core
                .split('-')
                .map(|p| {
                    let c = norm(p);
                    l.exact.get(&c).map(|x| x.0).or_else(|| if near { l.weak.get(&c).or(l.doubt.get(&c)).copied() } else { None }).unwrap_or(p).to_string()
                })
                .collect();
            let new = parts.join("-");
            if new != f.t[i].core {
                f.put(i, 1, &new);
            }
            continue;
        }
        let c = norm(&f.t[i].core);
        let hint = i > 0 && HINTS.contains(&f.t[i - 1].low.as_str());
        if let Some(name) = l.weak.get(&c).filter(|_| near || hint) {
            f.put(i, 1, name);
        } else if let Some(name) = l.doubt.get(&c).filter(|_| near && (f.t[i].sure < 0.8 || hint && f.t[i].sure < 0.85)) {
            f.put(i, 1, name);
        }
    }
    let (mut out, mut log, mut i): (Vec<Word>, Vec<_>, usize) = (vec![], vec![], 0);
    while i < len {
        let Some((a, n, name)) = f.hit[i].map(|h| f.hits[h].clone()) else {
            out.push(words[i].clone());
            i += 1;
            continue;
        };
        let was = f.t[a..a + n].iter().map(|x| x.core.as_str()).collect::<Vec<_>>().join(" ");
        if was == name {
            out.extend_from_slice(&words[a..a + n]);
        } else {
            out.push(Word { text: format!("{}{}{}", f.t[a].lead, name, f.t[a + n - 1].tail), start: words[a].start, end: words[a + n - 1].end, sure: 0.95 });
            log.push((was, name));
        }
        i = a + n;
    }
    (out, log)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(s: &str, sure: f32, mine: &[&str]) -> String {
        let w: Vec<Word> = s.split_whitespace().map(|t| Word { text: t.into(), start: 0.0, end: 0.0, sure }).collect();
        let mine: Vec<String> = mine.iter().map(|x| x.to_string()).collect();
        fix(&w, &mine, &[]).0.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn writes_names_as_they_are_spelled() {
        for (a, b) in [
            ("Открой курсор и посмотри, что в гитхабе.", "Открой Cursor и посмотри, что в GitHub."),
            ("Подписка на Elevorn Labs и хигсфилд", "Подписка на ElevenLabs и Higgsfield"),
            ("Собери через GitOp Actions, потом клод код.", "Собери через GitHub Actions, потом Claude Code."),
            ("Поставь на ютубе паузу", "Поставь на YouTube паузу"),
            ("Перепиши это на си плюс плюс.", "Перепиши это на C++."),
            ("Открой визуал студио код и проверь", "Открой Visual Studio Code и проверь"),
            ("Включи Spotrify", "Включи Spotify"),
            ("Спроси у чатпт", "Спроси у ChatGPT"),
        ] {
            assert_eq!(say(a, 0.75, &[]), b);
        }
    }

    #[test]
    fn everyday_words_stay() {
        for s in include_str!("../tests/plain_words.txt").lines().filter(|l| !l.is_empty()) {
            for sure in [0.5, 0.75, 0.99] {
                assert_eq!(say(s, sure, &[]), s);
                assert_eq!(say(s, sure, &["Kubernetes", "Voxly", "Supabase", "Obsidian"]), s);
            }
        }
    }

    #[test]
    fn personal_terms_and_window_names() {
        assert_eq!(say("Напиши Екерту про трейдлог", 0.7, &["TradeLog"]), "Напиши Екерту про TradeLog");
        assert_eq!(from_title("main.rs — zephyrix — Google Chrome"), vec!["zephyrix"]);
        let w = vec![Word { text: "Открой".into(), start: 0.0, end: 0.4, sure: 0.9 }, Word { text: "зефирикс".into(), start: 0.4, end: 0.9, sure: 0.6 }];
        assert_eq!(fix(&w, &[], &["zephyrix".into()]).0[1].text, "zephyrix");
    }

    /// Прогон по чужому тексту: VOXLY_CORPUS — файл, по предложению на строку. Печатает все замены.
    #[test]
    #[ignore]
    fn corpus() {
        let Some(p) = std::env::var_os("VOXLY_CORPUS") else { return };
        let (mut n, mut all) = (0, HashMap::<(String, String), usize>::new());
        for l in std::fs::read_to_string(p).unwrap().lines() {
            let w: Vec<Word> = l.split_whitespace().map(|t| Word { text: t.into(), start: 0.0, end: 0.0, sure: 0.7 }).collect();
            n += w.len();
            for r in fix(&w, &[], &[]).1 {
                *all.entry(r).or_default() += 1;
            }
        }
        let mut v: Vec<_> = all.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        println!("{n} words, {} replacements", v.iter().map(|x| x.1).sum::<usize>());
        for ((a, b), c) in v {
            println!("{c}\t{a}\t{b}");
        }
    }
}
