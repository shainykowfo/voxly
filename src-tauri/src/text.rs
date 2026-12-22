//! Чистые функции над текстом диктовки: слова, галлюцинации Whisper, быстрый путь без LLM, словарь, сниппеты.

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

/// Типичные галлюцинации Whisper на тишине.
pub fn is_hallucination(raw: &str) -> bool {
    let n = normalize_phrase(raw);
    const BAD: &[&str] = &[
        "",
        "thank you",
        "thanks for watching",
        "thank you for watching",
        "you",
        "bye",
        "продолжение следует",
        "субтитры сделал dimatorzok",
        "субтитры создавал dimatorzok",
        "редактор субтитров асемкин корректор амаркина",
        "спасибо за просмотр",
        "untertitel im auftrag des zdf 2017",
        "untertitel der amaraorg community",
        "vielen dank",
    ];
    BAD.contains(&n.as_str()) || n.starts_with("субтитры") || n.starts_with("untertitel")
}

pub fn is_browser(exe_lower: &str) -> bool {
    ["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "arc.exe", "vivaldi.exe", "zen.exe", "comet.exe", "safari.exe"].contains(&exe_lower)
}

/// Слова-паразиты и самоисправления: если они есть, текст нужно чистить моделью.
const MESSY: &[&str] = &[
    "э", "ээ", "эм", "ну", "типа", "короче", "как бы", "то есть", "в смысле", "нет", "точнее", "вернее", "ой", "блин",
    "um", "uh", "like", "i mean", "sorry", "no wait", "actually", "äh", "ähm", "also",
];

/// Нужна ли LLM-чистка. Короткая фраза без паразитов, которую Whisper уже расставил, идёт сразу — экономит 0,3–0,6 с.
pub fn needs_cleanup(raw: &str) -> bool {
    let n = normalize_phrase(raw);
    let words = count_words(raw);
    if words > 8 {
        return true;
    }
    let padded = format!(" {n} ");
    if MESSY.iter().any(|m| padded.contains(&format!(" {m} "))) {
        return true;
    }
    words >= 4 && !raw.contains(['.', ',', '!', '?'])
}

/// Чистка не должна менять смысл: если пропало больше четверти слов или вопрос стал утверждением — не доверяем ей.
pub fn cleanup_is_safe(raw: &str, clean: &str) -> bool {
    let (r, c) = (count_words(raw), count_words(clean));
    let q = |s: &str| s.matches('?').count() + s.matches('？').count();
    c * 4 >= r * 3 && c <= r * 2 + 6 && q(clean) >= q(raw).min(1)
}

/// Быстрый путь: заглавная буква; в чате — без точки в конце одной фразы.
pub fn tidy(raw: &str, chat: bool) -> String {
    let t = raw.trim();
    let mut cs = t.chars();
    let mut out = match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => String::new(),
    };
    if chat && out.ends_with('.') && !out.ends_with("..") && out.matches(['.', '!', '?']).count() == 1 {
        out.pop();
    }
    out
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

/// Подсказка Whisper: термины словаря через запятую, не длиннее ~600 символов (лимит prompt 224 токена).
pub fn stt_prompt(terms: &[String]) -> String {
    let mut out = String::new();
    for t in terms {
        if out.len() + t.len() + 2 > 600 {
            break;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(t);
    }
    out
}

/// Wake word в начале диктовки: «Voxly, открой…» → задача агенту. Имя — одно из первых двух слов.
pub fn wake_command(raw: &str) -> Option<String> {
    let words: Vec<&str> = raw.split_whitespace().collect();
    const NAMES: &[&str] = &["voxly", "воксли", "вокс", "вокслей", "фоксли", "boxly"];
    for i in 0..words.len().min(2) {
        let w = normalize_phrase(words[i]);
        if NAMES.contains(&w.as_str()) {
            if i == 1 && !["hey", "эй", "хей", "ok", "окей", "hi"].contains(&normalize_phrase(words[0]).as_str()) {
                return None;
            }
            let rest = words[i + 1..].join(" ");
            let rest = rest.trim_start_matches(|c: char| c == ',' || c == '.' || c == '!' || c.is_whitespace()).to_string();
            return Some(rest);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(is_hallucination("Продолжение следует..."));
        assert!(!is_hallucination("Thank you for the update, I will check it"));
    }

    #[test]
    fn fast_path() {
        assert!(!needs_cleanup("Напиши письмо."));
        assert!(!needs_cleanup("Привет, как дела?"));
        assert!(needs_cleanup("ну давай завтра"));
        assert!(needs_cleanup("в понедельник нет точнее во вторник"));
        assert_eq!(tidy("привет, как дела.", true), "Привет, как дела");
        assert_eq!(tidy("ок. всё.", true), "Ок. всё.");
        assert_eq!(tidy("напиши письмо.", false), "Напиши письмо.");
        assert!(cleanup_is_safe("это вопрос или нет", "Это вопрос или нет?"));
        assert!(!cleanup_is_safe("один два три четыре пять шесть семь восемь", "Один."));
    }

    #[test]
    fn replacements() {
        let r = vec![("постгрес".to_string(), "PostgreSQL".to_string()), ("нк".to_string(), "NQ".to_string())];
        assert_eq!(apply_replacements("Подними Постгрес и проверь нк.", &r), "Подними PostgreSQL и проверь NQ.");
        assert_eq!(apply_replacements("постгресы не трогай", &r), "постгресы не трогай");
    }

    #[test]
    fn snippets() {
        let s = vec![Snippet { trigger: "моя подпись".into(), text: "С уважением, Анна".into() }, Snippet { trigger: "sig".into(), text: "x".into() }];
        assert_eq!(match_snippet("Моя подпись.", &s).unwrap().text, "С уважением, Анна");
        assert_eq!(match_snippet("вставь моя подпись", &s).unwrap().text, "С уважением, Анна");
        assert!(match_snippet("это моя подпись в письме", &s).is_none());
        assert!(expand_vars("{date} {clipboard}", "buf").ends_with(" buf"));
        assert_eq!(stt_prompt(&["A".into(), "B".into()]), "A, B");
    }

    #[test]
    fn wake() {
        assert_eq!(wake_command("Voxly, открой Telegram").as_deref(), Some("открой Telegram"));
        assert_eq!(wake_command("Эй, Воксли, найди погоду").as_deref(), Some("найди погоду"));
        assert!(wake_command("я думаю Voxly лучше").is_none());
    }
}
