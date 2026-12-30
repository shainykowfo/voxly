//! Самообучение: человек исправил 1–3 слова после вставки — добавить пару в словарь.
//! Прочитанный текст существует только в памяти потока наблюдения: ни на диск, ни в журнал он не попадает.
use crate::settings::DictEntry;
use crate::{caret, winutil, Core, CoreRef};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Сколько секунд после вставки следим за местом вставки.
const WATCH_SECS: u64 = 60;
/// Как часто читаем поле, пока человек не ушёл в другое окно.
const EVERY: Duration = Duration::from_secs(2);

// ---------------- что считается исправлением ----------------

/// Пара «как было → как человек исправил» или None, если это не похожая замена 1–3 слов.
/// before и after — текст на месте вставки: что вставил Voxly и что там сейчас.
pub fn suggest(before: &str, after: &str) -> Option<(String, String)> {
    let a = words(before);
    let b = words(after);
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre].text == b[pre].text {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf].text == b[b.len() - 1 - suf].text {
        suf += 1;
    }
    let am = &a[pre..a.len() - suf];
    let bm = &b[pre..b.len() - suf];
    if am.is_empty() || bm.is_empty() {
        return None; // изменений нет, или слово удалили, или слово добавили
    }
    if am.len() > 3 || bm.len() > 3 {
        return None;
    }
    if am.len() == bm.len() {
        for (x, y) in am.iter().zip(bm) {
            if !fixable(&x.text, &y.text) {
                return None;
            }
        }
    } else {
        // склейка или разделение: «гит хаб» ↔ «GitHub»
        let ja: String = am.iter().map(|w| w.text.as_str()).collect();
        let jb: String = bm.iter().map(|w| w.text.as_str()).collect();
        if !fixable(&ja, &jb) {
            return None;
        }
    }
    // меняли только часть строки между общими словами: знаки внутри (Node.js) остаются как были
    let from = before[a[pre].at..a[a.len() - suf - 1].to].to_string();
    let to = after[b[pre].at..b[b.len() - suf - 1].to].to_string();
    Some((from, to))
}

/// Слово текста и где оно стоит в строке (байты).
struct Word {
    text: String,
    at: usize,
    to: usize,
}

/// Слова текста: последовательности букв и цифр; знаки препинания слова не меняют.
fn words(s: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() {
            start.get_or_insert(i);
        } else if let Some(st) = start.take() {
            out.push(Word { text: s[st..i].to_string(), at: st, to: i });
        }
    }
    if let Some(st) = start {
        out.push(Word { text: s[st..].to_string(), at: st, to: s.len() });
    }
    out
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Можно ли принять замену a → b как исправление распознавания.
fn fixable(a: &str, b: &str) -> bool {
    let (x, y) = (norm(a), norm(b));
    if x == y {
        return false; // только регистр или знаки
    }
    let (lx, ly) = (x.chars().count(), y.chars().count());
    if lx < 3 || ly < 3 {
        return false;
    }
    if !x.chars().any(|c| c.is_alphabetic()) || !y.chars().any(|c| c.is_alphabetic()) {
        return false; // одни цифры
    }
    if inflection(a, b, &x, &y) {
        return false; // обычное слово с другим окончанием
    }
    if common(&y) {
        return false; // исправили на обычное словарное слово (привет, сделать, receive), а не на имя или термин
    }
    if typo(b, &x, &y) {
        return false;
    }
    if (x.starts_with(&y) || y.starts_with(&x)) && lx.abs_diff(ly) >= 2 {
        return false; // слово обрезали или приписали к нему лишнее
    }
    spell_similar(&x, &y) || sound_similar(&x, &y)
}

/// Человек испортил или не дописал слово: «просто → просО», «сэр → сээ», «word → wrod».
fn typo(b: &str, x: &str, y: &str) -> bool {
    let known = |w: &str| crate::names::known(&w.replace('ё', "е"));
    let named = b.chars().next().is_some_and(char::is_uppercase) && plain(b);
    if cyrillic(x) && cyrillic(y) {
        // обычное слово не переучиваем; новое должно быть словом или именем
        known(x) || !(named || (known(y) && plain(b)))
    } else if latin(x) && latin(y) {
        // cloud → Claude — имя, word → wrod — опечатка
        known(x) && !b.chars().next().is_some_and(char::is_uppercase)
    } else {
        false
    }
}

/// Правка считается законченной, когда поле дважды подряд прочиталось одинаково.
#[derive(Default)]
struct Steady(Option<(String, String)>);

impl Steady {
    fn see(&mut self, now: Option<(String, String)>) -> Option<(String, String)> {
        let same = now.is_some() && now == self.0;
        self.0 = now;
        if same { self.0.clone() } else { None }
    }
}

/// Написание: расстояние Левенштейна по латинице (кириллица переводится в латиницу).
fn spell_similar(x: &str, y: &str) -> bool {
    let (a, b) = (translit(x), translit(y));
    let max = a.chars().count().max(b.chars().count());
    let allowed = if max <= 6 {
        2
    } else if max <= 12 {
        3
    } else {
        (max as f64 * 0.3).ceil() as usize
    };
    distance(&a, &b) <= allowed
}

/// Звучание: одинаковые после грубой фонетической записи.
fn sound_similar(x: &str, y: &str) -> bool {
    distance(&sound_key(x), &sound_key(y)) <= 1
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Кириллица и немецкие буквы — в латиницу: так сравниваются слова на разных языках.
fn translit(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            'а' => out.push_str("a"),
            'б' => out.push_str("b"),
            'в' => out.push_str("v"),
            'г' => out.push_str("g"),
            'д' => out.push_str("d"),
            'е' | 'ё' | 'э' => out.push_str("e"),
            'ж' => out.push_str("zh"),
            'з' => out.push_str("z"),
            'и' | 'й' | 'ы' => out.push_str("i"),
            'к' => out.push_str("k"),
            'л' => out.push_str("l"),
            'м' => out.push_str("m"),
            'н' => out.push_str("n"),
            'о' => out.push_str("o"),
            'п' => out.push_str("p"),
            'р' => out.push_str("r"),
            'с' => out.push_str("s"),
            'т' => out.push_str("t"),
            'у' => out.push_str("u"),
            'ф' => out.push_str("f"),
            'х' => out.push_str("h"),
            'ц' => out.push_str("ts"),
            'ч' => out.push_str("ch"),
            'ш' | 'щ' => out.push_str("sh"),
            'ъ' | 'ь' => {}
            'ю' => out.push_str("yu"),
            'я' => out.push_str("ya"),
            'ä' => out.push_str("a"),
            'ö' => out.push_str("o"),
            'ü' => out.push_str("u"),
            'ß' => out.push_str("ss"),
            'é' | 'è' | 'ê' => out.push_str("e"),
            c => {
                for l in c.to_lowercase() {
                    out.push(l);
                }
            }
        }
    }
    out
}

/// Грубая запись звучания: как слово слышится, без двойных букв и разницы гласных.
fn sound_key(x: &str) -> String {
    let mut s = translit(x);
    // сочетания букв, которые звучат одинаково в английском и русском
    for (from, to) in [
        ("tion", "\u{1}n"),
        ("sion", "\u{1}n"),
        ("cious", "\u{1}as"),
        ("ough", "o"),
        ("ksh", "\u{1}"),
        ("que", "k"),
        ("ck", "k"),
        ("ph", "f"),
        ("th", "t"),
        ("sh", "\u{1}"),
        ("ch", "\u{2}"),
        ("zh", "\u{3}"),
        ("gh", ""),
        ("ee", "i"),
        ("ea", "i"),
        ("oo", "u"),
        ("ou", "u"),
        ("ew", "u"),
        ("au", "a"),
        ("ai", "a"),
        ("ay", "a"),
        ("ey", "a"),
        ("oa", "o"),
        ("ie", "i"),
    ] {
        s = s.replace(from, to);
    }
    let mut t = String::new();
    for c in s.chars() {
        match c {
            'x' => t.push_str("ks"),
            'w' => t.push_str("v"),
            'q' => t.push_str("k"),
            'c' => t.push_str("k"),
            'y' => t.push_str("i"),
            'j' => t.push_str("\u{3}"),
            _ => t.push(c),
        }
    }
    let t = t.replace('\u{1}', "sh").replace('\u{2}', "ch").replace('\u{3}', "zh");
    // двойные буквы и любые гласные подряд — один звук
    let mut out = String::new();
    for c in t.chars() {
        let c = if matches!(c, 'a' | 'e' | 'i' | 'o' | 'u') { 'a' } else { c };
        if out.chars().last() == Some(c) {
            continue;
        }
        out.push(c);
    }
    out
}

/// Похоже ли слово на обычное (со строчной буквы или с заглавной в начале), без цифр и смеси алфавитов.
fn plain(w: &str) -> bool {
    let chars: Vec<char> = w.chars().collect();
    if chars.len() < 3 || !chars.iter().all(|c| c.is_alphabetic()) {
        return false;
    }
    chars[1..].iter().all(|c| c.is_lowercase())
}

fn cyrillic(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn latin(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic())
}

const RU_ENDINGS: &[&str] = &[
    "ами", "ями", "ого", "его", "ому", "ему", "ыми", "ими", "ать", "ять", "ить", "еть", "уть", "оть", "ой", "ый", "ий", "ая", "яя", "ое", "ее", "ые", "ие", "ов", "ев",
    "ам", "ям", "ах", "ях", "ом", "ем", "а", "я", "о", "е", "и", "ы", "у", "ю", "ь", "й",
];
const RU_PREFIXES: &[&str] = &["пере", "про", "под", "раз", "об", "из", "воз", "вз", "по", "за", "на", "при", "от", "до", "вы", "у", "с"];
const EN_ENDINGS: &[&str] = &["ing", "est", "ed", "ly", "es", "er", "s"];

/// Основа слова без окончания и приставки — по ней видно смену окончания.
fn root(w: &str) -> String {
    let mut s = w.to_string();
    let ru = cyrillic(&s);
    let ends = if ru { RU_ENDINGS } else { EN_ENDINGS };
    for _ in 0..2 {
        let mut stripped = false;
        for e in ends {
            if let Some(r) = s.strip_suffix(e) {
                if r.chars().count() >= 3 {
                    s = r.to_string();
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    if ru {
        for p in RU_PREFIXES {
            if let Some(r) = s.strip_prefix(p) {
                if r.chars().count() >= 3 {
                    s = r.to_string();
                    break;
                }
            }
        }
    }
    s
}

/// Обычное слово с другим окончанием или приставкой: «стол → стола», «делать → сделать», «word → words».
fn inflection(a: &str, b: &str, x: &str, y: &str) -> bool {
    if !plain(a) || !plain(b) {
        return false;
    }
    if !((cyrillic(x) && cyrillic(y)) || (latin(x) && latin(y))) {
        return false;
    }
    root(x) == root(y)
}

/// Самые частые слова русского и английского: их правка — почти всегда смысл или окончание, а не термин.
const COMMON: &[&str] = &[
    "кот", "кит", "код", "год", "дом", "том", "вот", "тот", "это", "эта", "эти", "этот", "для", "или", "при", "без", "над", "под", "про", "как", "что", "так", "там", "тут", "где", "уже",
    "ещё", "еще", "они", "она", "оно", "был", "была", "было", "были", "быть", "будет", "есть", "может", "надо", "нужно", "очень", "сейчас", "теперь", "тогда", "здесь", "куда", "откуда",
    "когда", "если", "тоже", "также", "только", "всё", "все", "день", "ночь", "утро", "утром", "вечер", "вечером", "раз", "два", "три", "четыре", "слово", "слова", "дело", "дела", "делать",
    "сделать", "работа", "работает", "работают", "сегодня", "завтра", "послезавтра", "вчера", "вторник", "среда", "среду", "пятница", "суббота", "воскресенье", "понедельник", "четверг",
    "файл", "файла", "файлы", "файлов", "окно", "окна", "строка", "строку", "форма", "формы", "купить", "продать", "почта", "почтой", "один", "одна", "одно", "нет", "да", "хорошо",
    "hello", "hallo", "world", "word", "words", "test", "tests", "text", "mail", "email", "note", "not", "book", "form", "from", "this", "that", "with", "have", "been", "will", "would",
    "could", "should", "about", "there", "their", "they", "them", "then", "than", "when", "what", "which", "while", "where", "horse", "house", "mouse", "open", "close", "start", "stop",
    "work", "works", "worked", "working", "day", "days", "yes", "no", "one", "two", "three", "file", "files", "code", "line", "true", "false", "good", "great", "new", "old", "all", "and",
    "the", "for", "привет", "пока", "спасибо", "пожалуйста", "здравствуйте", "извините", "конечно", "наверное", "вообще", "просто", "можно", "нельзя", "должен", "потому",
    "поэтому", "который", "которая", "которые", "какой", "какая", "какое", "какие", "меня", "тебя", "нас", "вас", "них", "мне", "тебе", "ему", "ей", "нам", "вам", "им", "более",
    "больше", "будто", "ведь", "весь", "вся", "даже", "либо", "наш", "него", "нее", "них", "сам", "свой", "себе", "себя", "снова", "того", "хоть", "чего", "чем", "через", "чтоб",
    "чтобы", "receive", "friend", "people", "please", "thanks", "thank", "because", "write", "right", "through", "thought", "though", "thing", "think", "know", "like", "just",
    "make", "take", "look", "come", "want", "need", "give", "find", "tell", "call", "keep", "feel", "seem", "leave", "mean", "ask", "try", "use", "put", "say", "said", "says",
    "does", "done", "going", "really", "maybe", "every", "never", "always", "other", "after", "before", "again", "still", "even", "much", "many", "some", "more", "most", "very",
    "well", "also", "into", "only", "over", "such", "both", "each", "same", "these", "those", "here", "were", "who", "why", "how", "any", "can", "did", "get", "got", "has",
    "had", "her", "him", "his", "its", "may", "now", "off", "our", "out", "own", "see", "she", "too", "way", "you", "your", "should",
];

fn common(w: &str) -> bool {
    static STEMS: OnceLock<HashSet<String>> = OnceLock::new();
    let set = STEMS.get_or_init(|| {
        let mut s = HashSet::new();
        for w in COMMON {
            s.insert((*w).to_string());
            s.insert(root(w));
        }
        s
    });
    set.contains(w) || set.contains(&root(w))
}

// ---------------- наблюдение за местом вставки ----------------

/// После вставки до 60 с, раз в 2 с (и при уходе из поля), следим только за местом вставки.
/// Ничего не сохраняем и не пишем в журнал.
pub fn watch(app: AppHandle, core: CoreRef, target_hwnd: isize, inserted: String) {
    if !core.s().learn_words || inserted.trim().is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("learn".into()).spawn(move || run(&app, &core, target_hwnd, &inserted));
}

fn run(app: &AppHandle, core: &CoreRef, target: isize, inserted: &str) {
    // поле успевает дорисовать вставленное
    std::thread::sleep(Duration::from_millis(250));
    let mut spot = None;
    for _ in 0..3 {
        if winutil::foreground().hwnd != target {
            return; // человек уже ушёл в другое окно
        }
        if let Some(s) = caret::Spot::new(inserted) {
            spot = Some(s);
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    let Some(spot) = spot else { return };
    let Some((_, first, _)) = spot.read() else { return };
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut steady = Steady::default();
    let start = Instant::now();
    loop {
        std::thread::sleep(EVERY);
        let away = winutil::foreground().hwnd != target;
        if let Some((_, now, _)) = spot.read() {
            if let Some((from, to)) = steady.see(suggest(&first, &now)) {
                let key = (from.to_lowercase(), to.to_lowercase());
                if seen.insert(key) && accept(core, &from, &to) {
                    core.update_settings(|s| s.dictionary.insert(0, DictEntry { term: to.clone(), from: from.clone() }));
                    let _ = app.emit("settings-changed", ());
                    crate::flow::flash(app, core, "done", &format!("Learned: {to}"), 1400);
                    return;
                }
            }
        }
        if away || start.elapsed() >= Duration::from_secs(WATCH_SECS) {
            return;
        }
    }
}

/// Можно ли добавить пару в словарь: настройка включена, пары ещё нет и слово не является уже известным термином.
fn accept(core: &Core, from: &str, to: &str) -> bool {
    if !core.s().learn_words {
        return false;
    }
    let (f, t) = (from.trim().to_lowercase(), to.trim().to_lowercase());
    if f.is_empty() || t.is_empty() || f == t {
        return false;
    }
    let count = |s: &str| s.split_whitespace().count();
    if !(1..=3).contains(&count(from)) || !(1..=3).contains(&count(to)) {
        return false;
    }
    let s = core.s();
    let dict = &s.dictionary;
    // одно и то же не предлагаем дважды: такая замена уже есть
    if dict.iter().any(|d| d.from.trim().to_lowercase() == f) {
        return false;
    }
    // слово уже стоит в словаре как термин: не переучиваем его в другое
    if dict.iter().any(|d| d.from.trim().is_empty() && d.term.trim().to_lowercase() == f) {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yes(before: &str, after: &str, from: &str, to: &str) {
        assert_eq!(suggest(before, after), Some((from.to_string(), to.to_string())), "должно учиться: {before:?} -> {after:?}");
    }

    fn no(before: &str, after: &str) {
        assert_eq!(suggest(before, after), None, "не должно учиться: {before:?} -> {after:?}");
    }

    #[test]
    fn learns_similar_words() {
        // 20+ пар «исправил → запомнил»
        yes("Voxli", "Voxly", "Voxli", "Voxly");
        yes("Voxly", "Voxli", "Voxly", "Voxli");
        yes("кубернетис", "Kubernetes", "кубернетис", "Kubernetes");
        yes("гитхаб", "GitHub", "гитхаб", "GitHub");
        yes("гетхаб", "GitHub", "гетхаб", "GitHub");
        yes("докер", "Docker", "докер", "Docker");
        yes("постгрес", "Postgres", "постгрес", "Postgres");
        yes("реакт", "React", "реакт", "React");
        yes("телеграм", "Telegram", "телеграм", "Telegram");
        yes("тглеграм", "Telegram", "тглеграм", "Telegram");
        yes("клауд", "Claude", "клауд", "Claude");
        yes("клод", "Claude", "клод", "Claude");
        yes("воксли", "Voxly", "воксли", "Voxly");
        yes("войсли", "Voxly", "войсли", "Voxly");
        yes("обсидиан", "Obsidian", "обсидиан", "Obsidian");
        yes("эксель", "Excel", "эксель", "Excel");
        yes("нокшен", "Notion", "нокшен", "Notion");
        yes("ноушен", "Notion", "ноушен", "Notion");
        yes("ноушн", "Notion", "ноушн", "Notion");
        yes("фигма", "Figma", "фигма", "Figma");
        yes("слак", "Slack", "слак", "Slack");
        yes("грок", "Groq", "грок", "Groq");
        yes("чатgpt", "ChatGPT", "чатgpt", "ChatGPT");
        yes("Я пользуюсь кубернетис каждый день.", "Я пользуюсь Kubernetes каждый день.", "кубернетис", "Kubernetes");
        yes("открой гит хаб сейчас", "открой GitHub сейчас", "гит хаб", "GitHub");
        yes("Kubernetes это класно", "Kubernetes это классно", "класно", "классно");
        yes("Docker Dekstop", "Docker Desktop", "Dekstop", "Desktop");
        yes("Докер Десктоп", "Docker Desktop", "Докер Десктоп", "Docker Desktop");
        yes("кубернетис кластер", "Kubernetes кластер", "кубернетис", "Kubernetes");
        yes("постгрес рулит", "Postgres рулит", "постгрес", "Postgres");
        yes("открой ноджс проект", "открой Node.js проект", "ноджс", "Node.js");
        yes("курсор открыт", "Cursor открыт", "курсор", "Cursor");
        yes("виндовс обновился", "Windows обновился", "виндовс", "Windows");
        yes("гугл открыт", "Google открыт", "гугл", "Google");
        yes("яндекс карты", "Yandex карты", "яндекс", "Yandex");
        yes("микрософт ворд", "Microsoft ворд", "микрософт", "Microsoft");
        yes("жупитер ноутбук", "Jupyter ноутбук", "жупитер", "Jupyter");
        yes("питон скрипт", "Python скрипт", "питон", "Python");
        yes("фласк сервер", "Flask сервер", "фласк", "Flask");
        yes("запусти воксли", "запусти Voxly", "воксли", "Voxly");
        yes("cloud", "Claude", "cloud", "Claude");
        yes("класно", "классно", "класно", "классно");
    }

    #[test]
    fn waits_for_a_finished_fix() {
        let pair = |to: &str| Some(("клод".to_string(), to.to_string()));
        let run = |reads: &[Option<(String, String)>]| {
            let mut s = Steady::default();
            reads.iter().filter_map(|r| s.see(r.clone())).last()
        };
        assert_eq!(run(&[pair("Clau"), pair("Claude"), pair("Claude")]), pair("Claude"));
        assert_eq!(run(&[pair("Clau"), pair("Claude"), pair("Claudes")]), None);
        assert_eq!(run(&[pair("Claude"), None, pair("Claude")]), None);
    }

    #[test]
    fn typos_are_not_learned() {
        // человек был на середине правки, и недописанное слово попало в словарь
        no("просто", "просО");
        no("Просто", "ПросО");
        no("сэр", "сээ");
        no("Это просто текст.", "Это просО текст.");
        no("класно", "класнО");
        no("word", "wrod");
    }

    #[test]
    fn skips_other_fixes() {
        // 20+ пар «не надо запоминать»
        no("вторник", "среда");
        no("завтра", "послезавтра");
        no("сегодня", "вчера");
        no("утром", "вечером");
        no("кот", "кит");
        no("делать", "сделать");
        no("сделать", "делать");
        no("стол", "стола");
        no("красный", "красная");
        no("word", "words");
        no("работает", "работают");
        no("Hello", "Hallo");
        no("Voxly", "Vox");
        no("mail", "email");
        no("note", "not");
        no("Voxly это круто", "Voxly круто");
        no("Voxly", "Voxly работает");
        no("Hello world", "Hello big world");
        no("Voxly вставил текст", "текст Voxly вставил");
        no("кубернетис докер", "Docker Kubernetes");
        no("Docker Desktop", "Desktop Docker");
        no("раз два три четыре", "пять шесть семь восемь");
        no("voxly", "Voxly");
        no("GitHub", "github");
        no("Voxly", "Voxly.");
        no("файл", "файла");
        no("файлы", "файлов");
        no("окно", "окна");
        no("строка", "строку");
        no("форма", "формы");
        no("почта", "почтой");
        no("42", "43");
        no("2024", "2025");
        no("start", "stop");
        no("open", "close");
        no("купить", "продать");
        no("Voxly", "Voxly и Docker");
        no("один два", "два один");
        no("тест", "теста");
        no("day", "days");
        no("work", "works");
        no("превет", "привет");
        no("зделать", "сделать");
        no("teh", "the");
        no("recieve", "receive");
        no("react", "reacts");
        no("запусти воксли", "запусти Voxly и всё");
        no("привет мир", "привет, мир!");
        no("спасибо большое", "большое спасибо");
        no("коллеги", "коллеге");
    }
}
