//! Чистые функции над текстом диктовки: слова, галлюцинации Whisper, категория приложения, быстрый путь без LLM.

pub fn count_words(s: &str) -> u64 {
    s.split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_alphanumeric()))
        .count() as u64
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
    ];
    BAD.contains(&n.as_str()) || n.starts_with("субтитры") || n.starts_with("untertitel")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Code,
    Chat,
    Email,
    Other,
}

pub fn category_for(exe: &str, title: &str) -> Category {
    let e = exe.to_lowercase();
    let t = title.to_lowercase();
    const CODE: &[&str] = &[
        "code.exe", "cursor.exe", "windsurf.exe", "windowsterminal.exe", "wt.exe", "powershell.exe",
        "pwsh.exe", "cmd.exe", "idea64.exe", "pycharm64.exe", "webstorm64.exe", "rider64.exe",
        "devenv.exe", "sublime_text.exe", "zed.exe", "claude.exe", "alacritty.exe", "wezterm-gui.exe",
    ];
    const CHAT: &[&str] = &[
        "slack.exe", "discord.exe", "telegram.exe", "whatsapp.exe", "ms-teams.exe", "teams.exe",
        "signal.exe", "messenger.exe", "viber.exe",
    ];
    const MAIL: &[&str] = &["outlook.exe", "olk.exe", "thunderbird.exe", "hxoutlook.exe"];
    const BROWSERS: &[&str] = &["chrome.exe", "msedge.exe", "brave.exe", "firefox.exe", "opera.exe", "arc.exe"];
    if CODE.contains(&e.as_str()) {
        return Category::Code;
    }
    if CHAT.contains(&e.as_str()) {
        return Category::Chat;
    }
    if MAIL.contains(&e.as_str()) {
        return Category::Email;
    }
    if BROWSERS.contains(&e.as_str()) {
        if t.contains("gmail") || t.contains("outlook") || t.contains("proton mail") || t.contains("mail.") {
            return Category::Email;
        }
        if ["slack", "discord", "telegram", "whatsapp", "messenger"].iter().any(|k| t.contains(k)) {
            return Category::Chat;
        }
        if ["github", "chatgpt", "claude", "stack overflow", "codepen", "replit"].iter().any(|k| t.contains(k)) {
            return Category::Code;
        }
    }
    Category::Other
}

/// Слова-паразиты и самоисправления: если они есть, текст нужно чистить моделью.
const MESSY: &[&str] = &[
    "э", "ээ", "эм", "ну", "типа", "короче", "как бы", "то есть", "в смысле", "нет", "точнее", "вернее", "ой", "блин",
    "um", "uh", "like", "i mean", "sorry", "no wait", "actually", "äh", "ähm", "also",
];

fn has_filler(n: &str) -> bool {
    let padded = format!(" {n} ");
    MESSY.iter().any(|m| padded.contains(&format!(" {m} ")))
}

/// Соседний повтор слова: «это это», «the the».
fn has_repeat(n: &str) -> bool {
    let w: Vec<&str> = n.split_whitespace().collect();
    w.windows(2).any(|p| p[0] == p[1] && p[0].len() > 1)
}

/// Нужна ли LLM-чистка. Короткая фраза без паразитов и длинный текст с нормальной
/// пунктуацией идут сразу: экономит 0,5–2 с и не даёт модели портить готовый текст.
pub fn needs_cleanup(raw: &str) -> bool {
    let n = normalize_phrase(raw);
    let words = count_words(raw);
    if has_filler(&n) || has_repeat(&n) {
        return true;
    }
    let marks = raw.matches(['.', ',', '!', '?', ';', ':', '—']).count();
    if words > 8 {
        // Whisper сам расставил знаки и текст чистый — модель только замедлит вставку
        return marks < 2 || !raw.trim_end().ends_with(['.', '!', '?', '…', '»', '"', ')']);
    }
    // Whisper не расставил знаки на фразе из нескольких слов
    words >= 4 && marks == 0
}

/// Слова в нижнем регистре без знаков — для сравнения «что выбросила чистка».
fn tokens(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect()
}

fn negations(s: &str) -> usize {
    const NEG: &[&str] = &["не", "ни", "not", "never"];
    tokens(s).iter().filter(|w| NEG.contains(&w.as_str())).count()
}

/// Настоящие хезитации: только их удаление заведомо не меняет смысл.
/// Слова вроде «like», «нет», «wait» сюда не входят — ими чистка может выбросить смысл.
const FILLER_TOKENS: &[&str] = &[
    "э", "ээ", "эээ", "эм", "мм", "ммм", "hmm", "um", "uh", "umm", "erm", "äh", "ähm", "ну", "типа", "короче", "ой", "блин",
];

/// Оговорка: по ней чистка вправе выбросить осмысленные слова, которые говорящий отменил.
fn has_correction(raw: &str) -> bool {
    let t = raw.to_lowercase();
    const MARK: &[&str] = &["точнее", "вернее", "i mean", "no wait", "sorry", "в смысле", "то есть"];
    MARK.iter().any(|m| t.contains(m))
}

/// Какие слова исходника чистка выбросила, если порядок остальных сохранён.
fn dropped(raw: &str, clean: &str) -> Option<Vec<String>> {
    let (r, c) = (tokens(raw), tokens(clean));
    if c.is_empty() || c.len() > r.len() {
        return None;
    }
    let mut out = Vec::new();
    let mut i = 0;
    for w in &r {
        if i < c.len() && c[i] == *w {
            i += 1;
        } else {
            out.push(w.clone());
        }
    }
    if i == c.len() {
        Some(out)
    } else {
        None
    }
}

/// Чистка не должна менять смысл. Она вправе только выбросить слова: паразиты,
/// повторы или отменённую оговорку. Иначе — не больше четверти слов, без потери
/// отрицания и вопроса.
pub fn cleanup_is_safe(raw: &str, clean: &str) -> bool {
    let (r, c) = (count_words(raw), count_words(clean));
    let q = |s: &str| s.matches('?').count();
    if r == 0 || c == 0 || q(clean) < q(raw) || negations(clean) < negations(raw) {
        return false;
    }
    match dropped(raw, clean) {
        Some(d) if d.iter().all(|w| FILLER_TOKENS.contains(&w.as_str())) => true,
        Some(_) => has_correction(raw),
        None => c * 4 >= r * 3,
    }
}

pub fn tidy(raw: &str, cat: Category) -> String {
    let t = raw.trim();
    let mut cs = t.chars();
    let mut out = match cs.next() {
        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
        None => String::new(),
    };
    if cat == Category::Chat && out.ends_with('.') && !out.ends_with("..") && out.matches(['.', '!', '?']).count() == 1 {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(count_words(""), 0);
        assert_eq!(count_words("  привет,  мир!  "), 2);
        assert_eq!(count_words("a - b"), 2);
        assert_eq!(count_words("GPT 5.5 turbo"), 3);
    }

    #[test]
    fn hallucinations() {
        assert!(is_hallucination("Thank you."));
        assert!(is_hallucination("Продолжение следует..."));
        assert!(is_hallucination("Субтитры сделал DimaTorzok"));
        assert!(!is_hallucination("Thank you for the update, I will check it"));
    }

    #[test]
    fn categories() {
        assert_eq!(category_for("Code.exe", "main.rs"), Category::Code);
        assert_eq!(category_for("slack.exe", ""), Category::Chat);
        assert_eq!(category_for("brave.exe", "Inbox (3) - Gmail"), Category::Email);
        assert_eq!(category_for("brave.exe", "YouTube"), Category::Other);
        assert_eq!(category_for("notepad.exe", ""), Category::Other);
    }

    #[test]
    fn fast_path() {
        assert!(!needs_cleanup("Напиши письмо."));
        assert!(!needs_cleanup("Привет, как дела?"));
        assert!(needs_cleanup("ну давай завтра"));
        assert!(needs_cleanup("в понедельник нет точнее во вторник"));
        assert!(needs_cleanup("откроем новый чат и скажи ему"));
        // длинный текст с пунктуацией и без паразитов идёт без модели
        assert!(!needs_cleanup("Сегодня был долгий созвон, обсудили план, сроки, задачи и следующий шаг."));
        assert!(needs_cleanup("Сегодня был созвон ну обсудили план, сроки, задачи и следующий шаг."));
        assert!(needs_cleanup("это это надо переделать, потом проверить и отправить"));
        assert_eq!(tidy("привет, как дела.", Category::Chat), "Привет, как дела");
        assert_eq!(tidy("ок. всё.", Category::Chat), "Ок. всё.");
        assert_eq!(tidy("напиши письмо.", Category::Other), "Напиши письмо.");
    }

    #[test]
    fn cleanup_guard() {
        // самоисправление: короткий результат — не потеря смысла
        assert!(cleanup_is_safe("в понедельник, нет точнее во вторник", "Во вторник."));
        // удалены только паразиты
        assert!(cleanup_is_safe("ну привет как дела", "Привет, как дела?"));
        // выброшенное отрицание меняет смысл
        assert!(!cleanup_is_safe("я не хочу туда идти", "Я хочу туда идти."));
        assert!(!cleanup_is_safe("I do not want it", "I want it."));
        // вопрос нельзя превратить в утверждение
        assert!(!cleanup_is_safe("это точно сработает, как думаешь?", "Это точно сработает."));
        // модель добавила то, чего не было
        assert!(!cleanup_is_safe("сегодня мы обсудили план и сроки проекта полностью", "Обсудили план, сроки и задачи."));
        // слово-паразит не даёт права выбрасывать смысл
        assert!(!cleanup_is_safe("I actually need the report on Friday, send it today", "Send it today."));
        assert!(!cleanup_is_safe("I like this", "This."));
        assert!(!cleanup_is_safe("нет, я пойду", "Я пойду."));
        assert!(!cleanup_is_safe("wait for me", "For me."));
        assert!(!cleanup_is_safe("", "Что-то."));
    }
}
