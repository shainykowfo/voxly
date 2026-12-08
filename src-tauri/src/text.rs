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
    // Whisper не расставил знаки на фразе из нескольких слов
    words >= 4 && !raw.contains(['.', ',', '!', '?'])
}

/// Быстрый путь: заглавная буква, а в мессенджерах — без точки в конце одной фразы.
/// Чистка не должна менять смысл: если пропало больше четверти слов или вопрос стал утверждением — не доверяем ей.
pub fn cleanup_is_safe(raw: &str, clean: &str) -> bool {
    let (r, c) = (count_words(raw), count_words(clean));
    let q = |s: &str| s.matches('?').count();
    c * 4 >= r * 3 && q(clean) >= q(raw)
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
        assert!(needs_cleanup("Сегодня был долгий созвон, обсудили план, сроки, задачи и следующий шаг."));
        assert_eq!(tidy("привет, как дела.", Category::Chat), "Привет, как дела");
        assert_eq!(tidy("ок. всё.", Category::Chat), "Ок. всё.");
        assert_eq!(tidy("напиши письмо.", Category::Other), "Напиши письмо.");
    }
}
