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
}
