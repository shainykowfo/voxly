//! Чистые функции над текстом диктовки: слова, выдумки Whisper на тишине, словарь, сниппеты, подсказка распознаванию.

pub fn count_words(s: &str) -> u64 {
    s.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphanumeric())).count() as u64
}

pub fn normalize_phrase(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Подписи к видео, которые Whisper выдумывает на тишине. Сказать такое в диктовке почти невозможно.
pub fn is_subtitle(raw: &str) -> bool {
    let n = normalize_phrase(raw);
    ["", "thanks for watching", "thank you for watching", "продолжение следует", "спасибо за просмотр"].contains(&n.as_str())
        || ["субтитры", "редактор субтитров", "untertitel"].iter().any(|p| n.starts_with(p))
}

/// То же плюс обычные слова: их считаем выдумкой, только если Whisper сам сомневается, что была речь.
pub fn is_hallucination(raw: &str) -> bool {
    is_subtitle(raw) || ["thank you", "you", "bye", "vielen dank", "danke", "спасибо"].contains(&normalize_phrase(raw).as_str())
}

fn norm_words(s: &str) -> String {
    let mut out = String::new();
    let mut space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim_end().to_string()
}

struct Sent {
    lead: String,
    text: String,
    trail: String,
    norm: String,
}

fn split_sentences(text: &str) -> Vec<Sent> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out: Vec<Sent> = vec![];
    let mut i = 0;
    while i < chars.len() {
        // предложение начинается с первого непробельного символа
        let mut j = i;
        while j < chars.len() && chars[j].1.is_whitespace() {
            j += 1;
        }
        if j >= chars.len() {
            break;
        }
        let body_start = chars[j].0;
        let mut k = j;
        while k < chars.len() {
            let c = chars[k].1;
            k += 1;
            if matches!(c, '.' | '!' | '?' | '…') {
                if c == '.' && k < chars.len() && chars[k].1.is_alphanumeric() {
                    continue; // точка внутри слова: Amara.org, deepseek.js
                }
                if c == '.' {
                    // «А. Кулакова»: одиночная заглавная буква с точкой — не конец предложения
                    let mut q = k as isize - 2;
                    while q >= 0 && chars[q as usize].1.is_whitespace() {
                        q -= 1;
                    }
                    let last = q;
                    while q >= 0 && chars[q as usize].1.is_alphabetic() {
                        q -= 1;
                    }
                    let first = q + 1;
                    if last == first && chars[first as usize].1.is_uppercase() && (first == 0 || chars[first as usize - 1].1.is_whitespace() || chars[first as usize - 1].1 == '(') {
                        continue;
                    }
                }
                while k < chars.len() && matches!(chars[k].1, '.' | '!' | '?' | '…' | '"' | '»' | '”' | '\'' | '’') {
                    k += 1;
                }
                break;
            }
        }
        let body_end = if k < chars.len() { chars[k].0 } else { text.len() };
        let mut m = k;
        while m < chars.len() && chars[m].1.is_whitespace() {
            m += 1;
        }
        let trail_end = if m < chars.len() { chars[m].0 } else { text.len() };
        let lead = if i == 0 { text[..body_start].to_string() } else { String::new() };
        out.push(Sent {
            lead,
            text: text[body_start..body_end].to_string(),
            trail: text[body_end..trail_end].to_string(),
            norm: norm_words(&text[body_start..body_end]),
        });
        i = m;
    }
    out
}

fn subtitle_sentence(n: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "субтитры сделал",
        "субтитры делал",
        "субтитры создавал",
        "субтитры подготов",
        "субтитры и перевод",
        "субтитры предоставил",
        "редактор субтитров",
        "корректор субтитров",
        "untertitel der amara",
        "untertitel im auftrag",
        "untertitelung",
        "untertitel von",
        "subtitles by",
        "transcribed by",
    ];
    if PREFIXES.iter().any(|p| n.starts_with(p)) {
        return true;
    }
    if n.contains("dimatorzok") || n.contains("amara org") || n.contains("amaraorg") {
        return true;
    }
    (n.contains("а кулакова") || n.contains("а семкин")) && (n.contains("субтитр") || n.contains("корректор"))
}

fn generic_sentence(n: &str) -> bool {
    const GENERIC: &[&str] = &["продолжение следует", "спасибо за просмотр", "thanks for watching", "thank you for watching", "подписывайтесь на канал"];
    GENERIC.contains(&n)
}

fn clean_dropped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    let mut res = String::with_capacity(out.len());
    let mut it = out.chars().peekable();
    while let Some(c) = it.next() {
        if c == ' ' && matches!(it.peek(), Some(',' | '.' | '!' | '?' | ';' | ':' | '…')) {
            continue;
        }
        res.push(c);
    }
    // висящая запятая в конце строки
    let mut lines: Vec<String> = res.lines().map(|l| l.trim_end().trim_end_matches(',').to_string()).collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) || lines.last().is_some_and(|l| l.trim().is_empty()) {
        if lines.first().is_some_and(|l| l.trim().is_empty()) {
            lines.remove(0);
        } else {
            lines.pop();
        }
    }
    lines.join("\n").trim().to_string()
}

/// Убрать выдуманные Whisper титры и подписи, в том числе внутри текста.
pub fn drop_subtitles(text: &str) -> String {
    if text.trim().is_empty() {
        return text.to_string();
    }
    let sents = split_sentences(text);
    if sents.is_empty() {
        return text.to_string();
    }
    let n = sents.len();
    let mut drop: Vec<bool> = sents.iter().map(|s| subtitle_sentence(&s.norm)).collect();
    if generic_sentence(&sents[n - 1].norm) {
        drop[n - 1] = true;
    }
    loop {
        let mut changed = false;
        for i in 0..n {
            if !drop[i] && generic_sentence(&sents[i].norm) && ((i > 0 && drop[i - 1]) || (i + 1 < n && drop[i + 1])) {
                drop[i] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if !drop.iter().any(|&d| d) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for (i, s) in sents.iter().enumerate() {
        if !drop[i] {
            out.push_str(&s.lead);
            out.push_str(&s.text);
            out.push_str(&s.trail);
        }
    }
    clean_dropped(&out)
}

/// Частые слова, которые звучат как имена из словаря и не должны правиться нечётко.
const COMMON: &[&str] = &[
    "поток", "курсор", "группа", "грок", "клоуд", "код", "открой", "глубокий", "поиск", "проект", "текст", "файл", "слово", "время", "место", "вопрос", "ответ", "работа", "сервер",
    "клиент", "браузер", "папка", "окно", "стол", "доска", "заметка", "нация", "станция", "опция", "функция", "версия", "модель", "пост", "курс", "план", "счет", "счёт", "точка", "строка",
    "кнопка", "стиль", "форма", "письмо", "канал", "общий", "новый", "старый", "быстрый", "простой", "сейчас", "потом", "там", "тут", "здесь", "курсор", "файвер", "группе", "группы",
    "cursor", "render", "notion", "open", "code", "word", "note", "group", "course", "stream", "point", "line", "file", "text", "time", "question", "answer", "work", "server", "client",
    "browser", "folder", "window", "board", "station", "option", "function", "version", "model", "post", "plan", "count", "account", "thread", "shader", "order",
    "kurs", "gruppe", "datei", "fenster", "zeit", "frage", "antwort", "arbeit", "modell", "punkt", "zeile", "seite", "notiz", "stimme", "projekt", "rechner", "tastatur", "maus", "bild", "video",
    "musik", "telefon", "adresse", "nummer", "name", "tag", "nacht", "morgen", "heute", "immer", "wieder", "einfach", "genau", "schnell", "langsam", "klein", "gut", "neu", "alt",
];

fn translit(s: &str) -> String {
    let mut out = String::new();
    let mut latin_only = true;
    for c in s.chars() {
        let lower = c.to_lowercase().next().unwrap_or(c);
        match lower {
            'а' => out.push('a'),
            'б' => out.push('b'),
            'в' => out.push('v'),
            'г' => out.push('g'),
            'д' => out.push('d'),
            'е' | 'ё' | 'э' => out.push('e'),
            'ж' => out.push_str("zh"),
            'з' => out.push('z'),
            'и' | 'й' => out.push('i'),
            'к' => out.push('k'),
            'л' => out.push('l'),
            'м' => out.push('m'),
            'н' => out.push('n'),
            'о' => out.push('o'),
            'п' => out.push('p'),
            'р' => out.push('r'),
            'с' => out.push('s'),
            'т' => out.push('t'),
            'у' => out.push('u'),
            'ф' => out.push('f'),
            'х' => out.push('h'),
            'ц' => out.push_str("ts"),
            'ч' => out.push_str("ch"),
            'ш' | 'щ' => out.push_str("sh"),
            'ъ' | 'ь' => {}
            'ы' => out.push('y'),
            'ю' => out.push_str("yu"),
            'я' => out.push_str("ya"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            c if c.is_ascii_alphabetic() => out.push(c),
            _ => latin_only = false,
        }
        if ('\u{0400}'..='\u{04FF}').contains(&lower) {
            latin_only = false;
        }
    }
    // немая e в конце латинского слова (не после гласной: free, see)
    if latin_only && out.ends_with('e') && out.len() > 3 && out.chars().all(|c| c.is_ascii_alphabetic()) {
        let prev = out.chars().nth(out.chars().count() - 2).unwrap_or('a');
        if !"aeiouy".contains(prev) {
            out.pop();
        }
    }
    out
}

fn sound_key(s: &str) -> String {
    let mut parts = vec![];
    for w in s.split(|c: char| c.is_whitespace() || c == '-') {
        if w.is_empty() {
            continue;
        }
        parts.push(translit(w));
    }
    let joined = parts.join("").to_lowercase();
    let mut r = joined.replace("ph", "f");
    r = r.replace("wh", "w");
    r = r.replace("ck", "k");
    r = r.replace(['c', 'q'], "k");
    r = r.replace('x', "ks");
    r = r.replace('z', "s");
    r = r.replace('y', "i");
    r = r.replace("ee", "i");
    r = r.replace("oo", "u");
    r = r.replace("au", "o");
    r = r.replace("sh", "s");
    r = r.replace('w', "v");
    let mut out = String::with_capacity(r.len());
    let mut prev = None;
    for c in r.chars() {
        if Some(c) != prev {
            out.push(c);
        }
        prev = Some(c);
    }
    out
}

fn edit_distance_one(a: &str, b: &str) -> bool {
    let x: Vec<char> = a.chars().collect();
    let y: Vec<char> = b.chars().collect();
    let (la, lb) = (x.len(), y.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    let (mut i, mut j, mut diff) = (0, 0, 0);
    while i < la && j < lb {
        if x[i] == y[j] {
            i += 1;
            j += 1;
        } else {
            diff += 1;
            if diff > 1 {
                return false;
            }
            if la > lb {
                i += 1;
            } else if lb > la {
                j += 1;
            } else {
                i += 1;
                j += 1;
            }
        }
    }
    diff += (la - i) + (lb - j);
    diff <= 1
}

fn is_cyrillic_word(s: &str) -> bool {
    let c = s.chars().filter(|c| c.is_alphabetic()).count();
    c > 0 && s.chars().all(|c| !c.is_alphabetic() || ('\u{0400}'..='\u{04FF}').contains(&c))
}

const ENDINGS: &[&str] = &["ами", "ом", "ем", "ой", "ов", "ам", "ах", "а", "у", "о", "е", "ы", "и"];

/// Поправить почти верные имена из словаря по звучанию.
pub fn fix_terms(text: &str, terms: &[String]) -> String {
    let terms: Vec<(&str, String)> = terms.iter().map(|t| (t.as_str(), sound_key(t))).filter(|(_, k)| k.chars().count() >= 5).collect();
    if terms.is_empty() {
        return text.to_string();
    }
    // слова с диапазонами; обратные кавычки — защищённые участки
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut protected_ranges: Vec<(usize, usize)> = vec![];
    let mut open: Option<usize> = None;
    for &(i, c) in &chars {
        if c == '`' {
            match open.take() {
                Some(s) => protected_ranges.push((s, i + c.len_utf8())),
                None => open = Some(i),
            }
        }
    }
    if let Some(s) = open {
        protected_ranges.push((s, text.len()));
    }
    let mut words: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < chars.len() {
        if chars[i].1.is_whitespace() {
            i += 1;
            continue;
        }
        let s = i;
        while i < chars.len() && !chars[i].1.is_whitespace() {
            i += 1;
        }
        let start_ch = chars[s].0;
        let end_ch = if i < chars.len() { chars[i].0 } else { text.len() };
        let is_word_char = |c: char| c.is_alphanumeric() || c == '_';
        // обрезаем внешнюю пунктуацию; внутренние точки/косые/собаки остаются защитой
        let mut a = start_ch;
        let mut b = end_ch;
        while a < b && text[a..].chars().next().is_some_and(|c| !is_word_char(c) && !matches!(c, '/' | '\\' | '@' | ':' | '.')) {
            a += text[a..].chars().next().unwrap().len_utf8();
        }
        while b > a {
            let lc = text[..b].chars().next_back().unwrap();
            if is_word_char(lc) || matches!(lc, '/' | '\\' | '@' | '-' | '\'') {
                break;
            }
            b -= lc.len_utf8();
        }
        if a >= b {
            continue;
        }
        let core = &text[a..b];
        let prot = core.contains(['/', '\\', '@', ':', '.', '_']) || core.starts_with("www") || protected_ranges.iter().any(|&(ps, pe)| a < pe && b > ps);
        if !prot {
            words.push((a, b));
        } else {
            words.push((usize::MAX, usize::MAX));
        }
    }
    // защищённые слова рвут окно
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    let mut wi = 0;
    while wi < words.len() {
        let (ws, we) = words[wi];
        if ws == usize::MAX {
            wi += 1;
            continue;
        }
        let mut done = false;
        let max_len = 3.min(words.len() - wi);
        'windows: for len in (1..=max_len).rev() {
            let mut end = we;
            let mut ok = true;
            for k in 1..len {
                let (ns, ne) = words[wi + k];
                if ns == usize::MAX || !text[end..ns].chars().all(char::is_whitespace) {
                    ok = false;
                    break;
                }
                end = ne;
            }
            if !ok {
                continue;
            }
            // предлог или союз рядом с именем — не его часть: «GitHub и», «к Claude Code»
            let (ls, le) = words[wi + len - 1];
            if len > 1 && [&text[ws..we], &text[ls..le]].iter().any(|w| w.chars().count() == 1) {
                continue;
            }
            let span = &text[ws..end];
            let low = span.to_lowercase();
            if COMMON.contains(&low.as_str()) {
                continue;
            }
            let key = sound_key(span);
            let mut hit: Option<&str> = None;
            for (term, tk) in &terms {
                let term: &str = term;
                if low == term.to_lowercase() || span == term {
                    continue;
                }
                if key == *tk && tk.chars().count() >= 5 {
                    hit = Some(term);
                    break;
                }
            }
            if hit.is_none() && len == 1 && is_cyrillic_word(span) {
                let w = span.to_lowercase();
                for suf in ENDINGS {
                    if let Some(stem) = w.strip_suffix(suf) {
                        if stem.is_empty() {
                            continue;
                        }
                        let k = sound_key(stem);
                        if let Some((term, _)) = terms.iter().find(|(_, tk)| *tk == k) {
                            hit = Some(*term);
                            break;
                        }
                    }
                }
            }
            if hit.is_none() {
                for (term, tk) in &terms {
                    let tlen = tk.chars().count();
                    if tlen >= 6 && key.chars().count().abs_diff(tlen) <= 1 && key.chars().next() == tk.chars().next() && edit_distance_one(&key, tk) {
                        hit = Some(*term);
                        break;
                    }
                }
            }
            if let Some(term) = hit {
                out.push_str(&text[pos..ws]);
                out.push_str(term);
                pos = end;
                wi += len;
                done = true;
                break 'windows;
            }
        }
        if !done {
            wi += 1;
        }
    }
    out.push_str(&text[pos..]);
    out
}

pub fn is_browser(exe_lower: &str) -> bool {
    ["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "arc.exe", "vivaldi.exe", "zen.exe", "comet.exe", "safari.exe"].contains(&exe_lower)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Замены словаря по целым словам, без учёта регистра: «постгрес» → «PostgreSQL».
pub fn apply_replacements(text: &str, reps: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (from, to) in reps {
        let f: Vec<char> = from.to_lowercase().chars().collect();
        if f.is_empty() {
            continue;
        }
        let src: Vec<char> = out.chars().collect();
        let low: Vec<char> = src.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
        let mut res = String::with_capacity(out.len());
        let mut i = 0;
        while i < src.len() {
            let fits = i + f.len() <= src.len() && low[i..i + f.len()] == f[..];
            let left_ok = i == 0 || !is_word_char(src[i - 1]);
            let right_ok = i + f.len() >= src.len() || !is_word_char(src[i + f.len()]);
            if fits && left_ok && right_ok {
                res.push_str(to);
                i += f.len();
            } else {
                res.push(src[i]);
                i += 1;
            }
        }
        out = res;
    }
    out
}

const SNIPPET_VERBS: &[&str] = &["вставь", "вставить", "вставь мне", "insert", "paste", "füge ein", "einfügen", "type"];

/// Голосовой триггер: вся диктовка = триггер (или «вставь …» + триггер). Регистр и знаки по краям не важны.
pub fn match_snippet<'a>(raw: &str, snippets: &'a [crate::settings::Snippet]) -> Option<&'a crate::settings::Snippet> {
    let n = normalize_phrase(raw);
    if n.is_empty() {
        return None;
    }
    snippets.iter().find(|s| {
        let t = normalize_phrase(&s.trigger);
        !t.is_empty() && (n == t || SNIPPET_VERBS.iter().any(|v| n == format!("{v} {t}")))
    })
}

/// Живые значения в сниппетах: {clipboard} {date} {time} {datetime}.
pub fn expand_vars(text: &str, clipboard: &str) -> String {
    let now = chrono::Local::now();
    text.replace("{clipboard}", clipboard)
        .replace("{datetime}", &now.format("%d.%m.%Y %H:%M").to_string())
        .replace("{date}", &now.format("%d.%m.%Y").to_string())
        .replace("{time}", &now.format("%H:%M").to_string())
}

/// Образцы речи для Whisper. По ним он ставит запятые и пишет «Liebe Grüße» латиницей, а не «либо грюсси».
const SAMPLES: &[(&str, &str, &str)] = &[
    ("ru", "Здравствуйте, Анна! Спасибо за письмо, я всё посмотрел. Напишите, если что-то нужно.", "С уважением, Олег."),
    ("de", "Hallo Tom, vielen Dank! Ich melde mich morgen.", "Liebe Grüße, Max."),
    ("en", "Hi Kate, thanks for the update.", "Best regards, John."),
];

/// Подсказка Whisper: по фразе на каждом языке человека и слова из словаря. Лимит — 224 токена.
pub fn stt_prompt(langs: &[String], terms: &[String]) -> String {
    let known: Vec<_> = langs.iter().filter_map(|l| SAMPLES.iter().find(|(c, ..)| c == l)).take(3).collect();
    let mut parts: Vec<&str> = vec![];
    if let Some((_, text, bye)) = known.first() {
        // после фразы на первом языке — прощания на остальных: так люди и смешивают языки
        parts.push(text);
        parts.extend(known[1..].iter().map(|(.., b)| *b));
        parts.extend(known[1..].iter().map(|(_, t, _)| *t));
        if known.len() == 1 {
            parts.push(bye);
        }
    }
    let mut s = parts.join(" ");
    let mut list = String::new();
    for t in terms {
        if list.len() + t.len() > 360 {
            break;
        }
        if !list.is_empty() {
            list.push_str(", ");
        }
        list.push_str(t);
    }
    if !list.is_empty() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(&list);
        s.push('.');
    }
    s
}

/// На тишине Whisper иногда повторяет подсказку. Узнаём по длинному совпадению, короткая фраза могла быть сказана.
pub fn echoes_prompt(text: &str, prompt: &str) -> bool {
    let t = normalize_phrase(text);
    count_words(text) >= 6 && normalize_phrase(prompt).contains(&t)
}

/// «Нажми энтер», «press enter», «drück enter» в самом конце: текст без команды и нужно ли нажать Enter.
pub fn take_send(raw: &str) -> (String, bool) {
    const SAY: &[&str] = &["нажми энтер", "нажми интер", "нажми ентер", "нажми enter", "нажать энтер", "нажать enter", "press enter", "hit enter", "drück enter", "drücke enter", "enter drücken"];
    /// После этих слов речь о самой клавише, а не команда.
    const ABOUT: &[&str] = &[
        "чтобы", "если", "когда", "и", "потом", "затем", "просто", "надо", "нужно", "можно", "не", "to", "and", "then", "if", "when", "just", "should", "must", "can", "not", "don", "t", "you", "um", "zu", "und", "dann", "wenn",
        "nicht", "muss", "musst", "kannst", "du",
    ];
    let keep = |s: &str| (s.to_string(), false);
    let mut at = vec![]; // начала слов
    let mut inside = false;
    for (i, c) in raw.char_indices() {
        if c.is_alphanumeric() && !inside {
            at.push(i);
        }
        inside = c.is_alphanumeric();
    }
    if at.len() < 2 {
        return keep(raw);
    }
    let cut = at[at.len() - 2];
    if !SAY.contains(&norm_words(&raw[cut..]).as_str()) {
        return keep(raw);
    }
    let head = raw[..cut].trim_end();
    let sentence = norm_words(head.rsplit(['.', '!', '?', '\n']).next().unwrap_or(""));
    let words: Vec<&str> = sentence.split(' ').collect();
    if words.last().is_some_and(|w| ABOUT.contains(w)) || words.iter().any(|w| ["чтобы", "если", "когда", "if", "when", "wenn"].contains(w)) {
        return keep(raw);
    }
    // «Привет, как дела, нажми энтер.» → запятая в конце больше не нужна
    let text = head.trim_end_matches([',', ';', '—', '–', '-', ' ']);
    (if text.chars().any(char::is_alphanumeric) { text.to_string() } else { String::new() }, true)
}

/// Продолжить текст, который уже стоит перед курсором: пробел и маленькая буква посреди предложения.
pub fn join_after(before: &str, text: &str, german: bool, terms: &[String]) -> String {
    let line = before.rsplit(['\n', '\r', '\u{2029}']).next().unwrap_or("").trim_matches(['\u{200B}', '\u{FEFF}', '\u{FFFC}']);
    let Some(last) = line.chars().last() else { return text.to_string() };
    let glued = last.is_whitespace() || text.starts_with(['.', ',', '!', '?', ':', ';', ')', '\n', ' ']);
    let space = !glued && (last.is_alphanumeric() || matches!(last, ',' | '.' | '!' | '?' | '…' | ':' | ';' | ')' | '»' | '”' | '%'));
    let middle = line.trim_end().chars().last().is_some_and(|c| c.is_alphanumeric() || matches!(c, ',' | ';'));
    let body = if middle && !german { small_first(text, terms) } else { text.to_string() };
    format!("{}{body}", if space { " " } else { "" })
}

/// Первая буква — маленькая, если это обычное слово, а не имя, сокращение или английское «I».
pub fn small_first(text: &str, terms: &[String]) -> String {
    let word: String = text.chars().take_while(|c| c.is_alphanumeric()).collect();
    let mut c = word.chars();
    let Some(first) = c.next().filter(|c| c.is_uppercase()) else { return text.to_string() };
    let latin = first.is_ascii_alphabetic();
    let name = word == "I"
        || c.any(char::is_uppercase)
        || terms.iter().any(|t| t.split_whitespace().next().is_some_and(|h| h.eq_ignore_ascii_case(&word)))
        || (latin && text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)));
    if name {
        return text.to_string();
    }
    first.to_lowercase().chain(text.chars().skip(1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_enter_at_the_end_is_a_command() {
        for (said, text) in [
            ("Привет, как дела? Нажми энтер.", "Привет, как дела?"),
            ("Буду в шесть, нажми Enter", "Буду в шесть"),
            ("Буду в 6 вечера. Нажми Интер.", "Буду в 6 вечера."),
            ("Нажми энтер.", ""),
            ("See you tomorrow. Press enter.", "See you tomorrow."),
            ("I'm on my way, hit Enter!", "I'm on my way"),
            ("Ich komme später. Drück Enter.", "Ich komme später."),
            ("Bis morgen, Enter drücken.", "Bis morgen"),
        ] {
            assert_eq!(take_send(said), (text.to_string(), true), "{said}");
        }
        for said in ["Чтобы отправить, нажми энтер.", "Нажми энтер и подожди.", "Потом просто нажми энтер", "Скажи ему, если не идёт, нажми энтер.", "To send it, you press Enter.", "Then press Enter.", "Don't press enter", "Wenn es fertig ist, drück Enter.", "Энтер", "Отправь.", "Express enter.", ""] {
            assert_eq!(take_send(said), (said.to_string(), false), "{said}");
        }
    }

    #[test]
    fn text_continues_the_field() {
        let terms = vec!["Claude Code".to_string(), "Notion".into()];
        for (before, said, out) in [
            ("", "Привет", "Привет"),
            ("Я думаю", "Что это верно.", " что это верно."),
            ("Я думаю ", "Что это верно.", "что это верно."),
            ("Готово.", "Дальше второй пункт.", " Дальше второй пункт."),
            ("Готово. ", "Дальше", "Дальше"),
            ("Готово\n", "Дальше", "Дальше"),
            ("Список:", "Первое", " Первое"),
            ("Дела, ", "Claude пишет код", "Claude пишет код"),
            ("открой", "Notion", " Notion"),
            ("это", "API сервиса", " API сервиса"),
            ("поставь", "Obsidian на компьютер", " Obsidian на компьютер"),
            ("and then", "I left", " I left"),
            ("and then", "We left", " we left"),
            ("PS C:\\> ", "Привет", "Привет"),
            ("https://", "Example", "Example"),
            ("(", "Смотри ниже", "Смотри ниже"),
            ("слово", ", и ещё", ", и ещё"),
            ("\u{200B}", "Привет", "Привет"),
        ] {
            assert_eq!(join_after(before, said, false, &terms), out, "{before:?} + {said:?}");
        }
        assert_eq!(join_after("Ich habe", "Hunger", true, &terms), " Hunger");
    }
    use crate::settings::Snippet;

    #[test]
    fn words() {
        assert_eq!(count_words(""), 0);
        assert_eq!(count_words("  привет,  мир!  "), 2);
        assert_eq!(count_words("NQ 21500.25 long"), 3);
    }

    #[test]
    fn hallucinations() {
        assert!(is_hallucination("Thank you."));
        assert!(is_subtitle("Продолжение следует..."));
        assert!(!is_subtitle("Vielen Dank."));
        assert!(!is_hallucination("Thank you for the update, I will check it"));
    }

    #[test]
    fn replacements() {
        let r = vec![("постгрес".to_string(), "PostgreSQL".to_string()), ("нк".to_string(), "NQ".to_string())];
        assert_eq!(apply_replacements("Подними Постгрес и проверь нк.", &r), "Подними PostgreSQL и проверь NQ.");
        assert_eq!(apply_replacements("постгресы не трогай", &r), "постгресы не трогай");
    }

    #[test]
    fn snippets() {
        let s = vec![Snippet { trigger: "моя подпись".into(), text: "С уважением, Олег".into() }, Snippet { trigger: "sig".into(), text: "x".into() }];
        assert_eq!(match_snippet("Моя подпись.", &s).unwrap().text, "С уважением, Олег");
        assert_eq!(match_snippet("вставь моя подпись", &s).unwrap().text, "С уважением, Олег");
        assert!(match_snippet("это моя подпись в письме", &s).is_none());
        assert!(expand_vars("{date} {clipboard}", "buf").ends_with(" buf"));
    }

    #[test]
    fn prompt() {
        let l = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let p = stt_prompt(&l(&["ru", "de", "en"]), &l(&["GitHub", "Groq"]));
        assert!(p.starts_with("Здравствуйте") && p.contains("Liebe Grüße") && p.ends_with("GitHub, Groq."), "{p}");
        assert!(p.chars().count() < 420);
        assert_eq!(stt_prompt(&l(&["fr"]), &[]), "");
        assert!(!stt_prompt(&l(&["en"]), &[]).contains("Grüße"));
        assert!(echoes_prompt("Напишите, если что-то нужно. Liebe Grüße, Max.", &p));
        assert!(!echoes_prompt("Спасибо за письмо.", &p));
    }

    #[test]
    fn drops_subtitles_inside_text() {
        assert_eq!(drop_subtitles("Субтитры сделал DimaTorzok."), "");
        assert_eq!(drop_subtitles("Субтитры подготовил Иван."), "");
        assert_eq!(drop_subtitles("Редактор субтитров А. Кулакова."), "");
        assert_eq!(drop_subtitles("Untertitel der Amara.org"), "");
        assert_eq!(drop_subtitles("Subtitles by John"), "");
        assert_eq!(drop_subtitles("Transcribed by Jane."), "");
        assert_eq!(drop_subtitles("Привет. Субтитры сделал DimaTorzok. Как дела?"), "Привет. Как дела?");
        assert_eq!(drop_subtitles("Купи молоко. Спасибо за просмотр!"), "Купи молоко.");
        assert_eq!(drop_subtitles("Привет. Продолжение следует…"), "Привет.");
        assert_eq!(drop_subtitles("Купи хлеб. Спасибо за просмотр. Субтитры сделал DimaTorzok."), "Купи хлеб.");
        assert_eq!(drop_subtitles("Привет.  Субтитры сделал DimaTorzok.  Пока."), "Привет. Пока.");
        assert_eq!(drop_subtitles("Добавь субтитры к видео."), "Добавь субтитры к видео.");
        assert_eq!(drop_subtitles("Субтитры нужны на немецком."), "Субтитры нужны на немецком.");
        assert_eq!(drop_subtitles("Спасибо за просмотр. Теперь проверим настройки."), "Спасибо за просмотр. Теперь проверим настройки.");
        assert_eq!(drop_subtitles("Привет, Дима. Мне корректор субтитров не нужен сегодня."), "Привет, Дима. Мне корректор субтитров не нужен сегодня.");
        assert_eq!(drop_subtitles("Я сказал продолжение следует уже в середине текста. Потом ещё говорил."), "Я сказал продолжение следует уже в середине текста. Потом ещё говорил.");
        assert_eq!(drop_subtitles("Untertitel sind hilfreich."), "Untertitel sind hilfreich.");
    }

    #[test]
    fn fixes_terms_by_sound() {
        let terms: Vec<String> = ["DeepSeek", "FreeBuff", "Wispr Flow", "Claude Code", "Obsidian", "Groq", "Fiverr", "OpenCode"].iter().map(|s| s.to_string()).collect();
        let fix = |s: &str| fix_terms(s, &terms);
        assert_eq!(fix("DeepSeq"), "DeepSeek");
        assert_eq!(fix("дипсик"), "DeepSeek");
        assert_eq!(fix("дипсиком"), "DeepSeek");
        assert_eq!(fix("Deep Seek"), "DeepSeek");
        assert_eq!(fix("Whisperflow"), "Wispr Flow");
        assert_eq!(fix("Wisper Flow"), "Wispr Flow");
        assert_eq!(fix("фрибаф"), "FreeBuff");
        assert_eq!(fix("Free Buff"), "FreeBuff");
        assert_eq!(fix("клод код"), "Claude Code");
        assert_eq!(fix("опен код"), "OpenCode");
        assert_eq!(fix("Открой код и посмотри"), "Открой код и посмотри");
        assert_eq!(fix("поток"), "поток");
        assert_eq!(fix("глубокий поиск"), "глубокий поиск");
        assert_eq!(fix("deepseek.js"), "deepseek.js");
        assert_eq!(fix("группа"), "группа");
        let f = fix("файвер");
        assert!(f == "файвер" || f == "Fiverr");
        assert_eq!(fix("`deepseek`"), "`deepseek`");
        assert_eq!(fix("DeepSeek"), "DeepSeek");
    }
}

#[cfg(test)]
mod fix_terms_edges {
    #[test]
    fn keeps_small_words_and_sentence_ends() {
        let t = ["GitHub", "DeepSeek", "Claude Code"].map(String::from).to_vec();
        assert_eq!(super::fix_terms("Открой Github и проверь, что пишет DeepSeq.", &t), "Открой GitHub и проверь, что пишет DeepSeek.");
        assert_eq!(super::fix_terms("Вернись к CloudCode: файл deepseek.js не трогай.", &t), "Вернись к Claude Code: файл deepseek.js не трогай.");
    }
}
