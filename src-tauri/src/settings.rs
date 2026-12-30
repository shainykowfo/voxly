//! Настройки Voxly: клавиши, языки, стили приложений, словарь, сниппеты, приватность.
//! Старые settings.json читаются и переводятся в новый вид (ключ Groq уходит в Credential Manager или Keychain).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    /// Держать — рация; двойной тап — запись до следующего нажатия.
    pub dictate: String,
    /// Запись без рук: старт и стоп одним нажатием.
    pub handsfree: String,
    pub paste_last: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys { dictate: "RAlt".into(), handsfree: "RAlt+Space".into(), paste_last: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub enabled: bool,
    /// false — текст как распознан: только словарь, заглавные буквы и точка.
    pub polish: bool,
    pub prompt: String,
    /// Имена exe (code.exe) — без учёта регистра.
    pub apps: Vec<String>,
    /// Слова в заголовке окна браузера (gmail, telegram).
    pub sites: Vec<String>,
}

impl Default for Style {
    fn default() -> Self {
        Style { id: String::new(), name: String::new(), icon: "type".into(), enabled: true, polish: true, prompt: String::new(), apps: vec![], sites: vec![] }
    }
}

const PROMPT_DEFAULT: &str = "Any text field. Neutral, complete sentences with full punctuation.";
const PROMPT_AI: &str = "A request to an AI assistant. Full punctuation and clear paragraphs. Keep every detail, number, condition and question exactly as meant. Do not make it formal.";
const PROMPT_CODE: &str = "A message in a code editor or terminal. Keep technical terms, commands and flags exact. File names, identifiers and shell commands go in backticks.";
const PROMPT_CHAT: &str = "A chat message to a person. Short and natural, light punctuation, no period after the last sentence.";
const PROMPT_EMAIL: &str = "An email. Complete, polite sentences in paragraphs.";
const PROMPT_NOTES: &str = "Notes in Markdown. Use \"- \" bullets for separate short points and keep headings the speaker names (\"## Heading\").";

/// Описания стилей до 0.5: если человек их не менял, заменяем новыми.
const OLD_PROMPTS: &[(&str, &str)] = &[
    ("default", "Clean up the dictation: remove filler words"),
    ("code", "The text is a prompt or message for a coding tool"),
    ("chat", "Casual chat message. Keep it short and natural"),
    ("email", "Formal email. Complete sentences"),
    ("notes", "Notes in Markdown for Obsidian or Notion"),
];

const AI_APPS: &[&str] = &[
    "claude.exe", "chatgpt.exe", "codex.exe", "opencode.exe", "antigravity.exe", "perplexity.exe", "copilot.exe", "gemini.exe", "grok.exe", "lm studio.exe", "jan.exe", "msty.exe", "cherry studio.exe", "hermes agent.exe", "freebuff.exe",
    "freecode.exe",
];
const AI_SITES: &[&str] = &["claude.ai", "claude", "chatgpt", "gemini", "perplexity", "grok", "deepseek", "copilot", "lovable", "bolt.new", "v0 by vercel", "google ai studio"];

pub fn default_styles() -> Vec<Style> {
    let s = |id: &str, name: &str, icon: &str, prompt: &str, apps: &[&str], sites: &[&str]| Style {
        id: id.into(),
        name: name.into(),
        icon: icon.into(),
        prompt: prompt.into(),
        apps: apps.iter().map(|x| x.to_string()).collect(),
        sites: sites.iter().map(|x| x.to_string()).collect(),
        ..Default::default()
    };
    vec![
        s("default", "Everywhere else", "layers", PROMPT_DEFAULT, &[], &[]),
        s("ai", "AI chats", "sparkles", PROMPT_AI, AI_APPS, AI_SITES),
        s(
            "chat",
            "Messages",
            "message-circle",
            PROMPT_CHAT,
            &["telegram.exe", "whatsapp.exe", "whatsapp.root.exe", "slack.exe", "discord.exe", "signal.exe", "ms-teams.exe", "teams.exe", "viber.exe", "messenger.exe", "messages.exe"],
            &["telegram", "whatsapp", "slack", "discord", "messenger"],
        ),
        s(
            "email",
            "Email",
            "mail",
            PROMPT_EMAIL,
            &["outlook.exe", "olk.exe", "thunderbird.exe", "hxoutlook.exe", "mail.exe", "spark.exe"],
            &["gmail", "outlook", "proton mail", "posteo", "web.de", "gmx", "mail.google.com", "yahoo mail"],
        ),
        s("notes", "Notes", "notebook-pen", PROMPT_NOTES, &["obsidian.exe", "notion.exe", "onenote.exe", "logseq.exe", "notes.exe"], &["notion", "obsidian"]),
        s(
            "code",
            "Code",
            "code",
            PROMPT_CODE,
            &[
                "code.exe", "cursor.exe", "windsurf.exe", "windowsterminal.exe", "wt.exe", "mintty.exe", "powershell.exe", "pwsh.exe", "cmd.exe", "idea64.exe", "pycharm64.exe", "webstorm64.exe", "rider64.exe", "devenv.exe",
                "sublime_text.exe", "zed.exe", "alacritty.exe", "wezterm-gui.exe", "warp.exe", "terminal.exe", "iterm2.exe", "ghostty.exe", "xcode.exe",
            ],
            &["github", "stackoverflow", "stack overflow", "replit", "codepen"],
        ),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct DictEntry {
    /// Как писать: «PostgreSQL».
    pub term: String,
    /// Пусто — просто термин; иначе замена «постгрес» → term.
    pub from: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Snippet {
    pub trigger: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Нет в файле — значит формат 0.1 (0), нужен перевод.
    #[serde(default)]
    pub version: u32,
    pub onboarded: bool,
    pub hotkeys: Hotkeys,
    /// double — двойной тап включает запись без рук; single — одиночный тап.
    pub toggle_trigger: String,
    pub enter_stops: bool,
    /// Языки, на которых диктует человек (автоопределение среди них).
    pub languages: Vec<String>,
    /// Пусто — автоопределение; иначе всегда этот язык.
    pub language_lock: String,
    /// auto | whisper-large-v3 | whisper-large-v3-turbo
    pub stt_model: String,
    /// Правка моделью: запятые, оговорки, списки. false — текст как распознан.
    pub polish: bool,
    /// Раскладывать письма: приветствие, текст, прощание, имя.
    pub letters: bool,
    pub microphone: String,
    /// Распознавание на этом компьютере (GigaAM-v4): работает, только когда модель скачана.
    pub local_stt: bool,
    pub autostart: bool,
    pub sounds: bool,
    /// Музыка и видео молчат, пока идёт диктовка.
    pub mute_audio: bool,
    /// «Нажми энтер» в конце фразы нажимает Enter после вставки.
    pub spoken_send: bool,
    /// Продолжать текст в поле: пробел и маленькая буква по словам перед курсором.
    pub continue_text: bool,
    pub pill_position: String, // bottom | raised | high
    pub pill_idle: bool,
    pub keep_clipboard: bool,
    /// Самообучение: человек исправил 1–3 слова после вставки — добавить пару в словарь.
    pub learn_words: bool,
    /// Микрофон открыт всегда: первое слово не теряется.
    pub mic_ready: bool,
    /// Если фокус ушёл во время записи — вернуть его в окно, где начали.
    pub paste_to_start: bool,
    pub theme: String, // dark | light | system
    pub store_history: bool,
    pub store_audio: bool,
    pub retention_days: u32, // 0 — всегда
    pub styles: Vec<Style>,
    pub dictionary: Vec<DictEntry>,
    pub snippets: Vec<Snippet>,
    /// Пусто — печатные триггеры выключены; иначе маркер-клавиша: tab | space | enter | rshift.
    pub snippet_marker: String,

    // ---- поля 0.1: только чтение для перевода ----
    #[serde(skip_serializing)]
    pub groq_key: String,
    #[serde(skip_serializing)]
    pub hotkey: String,
    #[serde(skip_serializing)]
    pub ai_cleanup: Option<bool>,
    #[serde(skip_serializing)]
    pub vocabulary: Vec<String>,
}

pub const VERSION: u32 = 5;

/// Стартовый словарь: названия, которые Whisper иначе пишет по-русски.
const SEED_TERMS: &[&str] = &["Claude Code", "Claude", "ChatGPT", "Telegram", "Notion", "Obsidian", "GitHub", "YouTube", "Groq", "Voxly"];

/// Частые ошибки распознавания: «как слышит Whisper» → как писать.
const SEED_ALIASES: &[(&str, &str)] = &[
    ("GitHub", "гитхаб"),
    ("GitHub", "гитоб"),
];

impl Default for Settings {
    fn default() -> Self {
        let mut s = Settings {
            version: VERSION,
            onboarded: false,
            hotkeys: Hotkeys::default(),
            toggle_trigger: "double".into(),
            enter_stops: true,
            languages: vec!["ru".into(), "de".into(), "en".into()],
            language_lock: String::new(),
            stt_model: "auto".into(),
            polish: true,
            letters: true,
            microphone: String::new(),
            local_stt: true,
            autostart: true,
            sounds: true,
            mute_audio: false,
            spoken_send: true,
            continue_text: true,
            pill_position: "bottom".into(),
            pill_idle: true,
            keep_clipboard: true,
            learn_words: true,
            mic_ready: false,
            paste_to_start: true,
            theme: "system".into(),
            store_history: true,
            store_audio: false,
            retention_days: 0,
            styles: default_styles(),
            dictionary: Vec::new(),
            snippets: vec![],
            snippet_marker: String::new(),
            groq_key: String::new(),
            hotkey: String::new(),
            ai_cleanup: None,
            vocabulary: vec![],
        };
        s.seed_dictionary(SEED_TERMS, SEED_ALIASES);
        s
    }
}

impl Settings {
    /// Hands-free назначен на ту же клавишу, что и Dictate (без учёта регистра и пробелов).
    pub fn same_key(&self) -> bool {
        let norm = |k: &str| k.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        let dictate = norm(&self.hotkeys.dictate);
        !dictate.is_empty() && norm(&self.hotkeys.handsfree) == dictate
    }

    /// Короткий тап включает запись без рук: одна клавиша на оба дела или режим single.
    pub fn tap_once(&self) -> bool {
        self.same_key() || self.toggle_trigger == "single"
    }

    fn seed_dictionary(&mut self, terms: &[&str], aliases: &[(&str, &str)]) {
        for t in terms {
            if !self.dictionary.iter().any(|d| d.from.trim().is_empty() && d.term.eq_ignore_ascii_case(t)) {
                self.dictionary.push(DictEntry { term: (*t).to_string(), from: String::new() });
            }
        }
        for (term, from) in aliases {
            if !self.dictionary.iter().any(|d| d.from.to_lowercase() == from.to_lowercase()) {
                self.dictionary.push(DictEntry { term: (*term).to_string(), from: (*from).to_string() });
            }
        }
    }

    /// Перенос со старого формата. Возвращает старый ключ (его надо положить в хранилище ключей системы).
    pub fn migrate(&mut self) -> Option<String> {
        let key = std::mem::take(&mut self.groq_key);
        let old = self.version;
        if old < 2 {
            match self.hotkey.as_str() {
                "right_ctrl" => self.hotkeys.dictate = "RCtrl".into(),
                "ctrl_win" => self.hotkeys.dictate = "LCtrl+LWin".into(),
                _ => {}
            }
            if let Some(c) = self.ai_cleanup {
                self.polish = c;
            }
            for v in std::mem::take(&mut self.vocabulary) {
                if !v.trim().is_empty() && !self.dictionary.iter().any(|d| d.term.eq_ignore_ascii_case(v.trim())) {
                    self.dictionary.push(DictEntry { term: v.trim().into(), from: String::new() });
                }
            }
            // 0.1 диктовал только по-русски; дальше — автоопределение, один язык — по желанию
            self.language_lock = String::new();
        }
        if old < 3 {
            self.seed_dictionary(SEED_TERMS, SEED_ALIASES);
        }
        if old < VERSION {
            // 0.5: модель распознавания выбирает Voxly, у ИИ-чатов свой стиль
            self.stt_model = "auto".into();
            self.seed_dictionary(&[], SEED_ALIASES);
            self.upgrade_styles();
        }
        self.sanitize();
        self.version = VERSION;
        self.hotkey.clear();
        self.ai_cleanup = None;
        Some(key).filter(|k| !k.trim().is_empty())
    }

    /// Новые описания и отдельный стиль для ИИ-чатов. Свои тексты и списки приложений остаются.
    fn upgrade_styles(&mut self) {
        let fresh = default_styles();
        for s in self.styles.iter_mut() {
            let Some(new) = fresh.iter().find(|n| n.id == s.id) else { continue };
            if OLD_PROMPTS.iter().any(|(id, start)| *id == s.id && s.prompt.starts_with(start)) {
                s.prompt = new.prompt.clone();
            }
            if ["All apps", "Chat"].contains(&s.name.as_str()) {
                s.name = new.name.clone();
            }
        }
        if !self.styles.is_empty() && !self.styles.iter().any(|s| s.id == "ai") {
            let ai = fresh.into_iter().find(|s| s.id == "ai").unwrap();
            for s in self.styles.iter_mut().filter(|s| s.id == "code") {
                s.apps.retain(|a| !ai.apps.iter().any(|x| x.eq_ignore_ascii_case(a)));
                s.sites.retain(|a| !["claude.ai", "chatgpt.com", "lovable", "bolt.new", "v0.dev"].contains(&a.as_str()));
                if !s.apps.iter().any(|a| a == "mintty.exe") {
                    s.apps.push("mintty.exe".into());
                }
            }
            // приложения, которым человек уже выбрал другой стиль, не забираем
            let taken: Vec<String> = self.styles.iter().flat_map(|s| s.apps.iter().map(|a| a.to_lowercase())).collect();
            let ai = Style { apps: ai.apps.into_iter().filter(|a| !taken.contains(a)).collect(), ..ai };
            self.styles.insert(1.min(self.styles.len()), ai);
        }
    }

    /// Привести в рабочий вид то, что могло прийти из старого или чужого файла.
    pub fn sanitize(&mut self) {
        let d = Hotkeys::default();
        let h = &mut self.hotkeys;
        for (cur, def) in [(&mut h.dictate, d.dictate), (&mut h.handsfree, d.handsfree), (&mut h.paste_last, d.paste_last)] {
            // одиночная буква срабатывала бы при наборе текста
            if !cur.trim().is_empty() && !crate::hook::safe_combo(cur) {
                *cur = def;
            }
        }
        if h.dictate.trim().is_empty() {
            h.dictate = "RAlt".into();
        }
        if self.styles.is_empty() {
            self.styles = default_styles();
        }
        if !self.styles.iter().any(|s| s.id == "default") {
            self.styles.insert(0, default_styles().remove(0));
        }
        if self.languages.is_empty() {
            self.languages = vec!["ru".into(), "de".into(), "en".into()];
        }
        if !["auto", crate::groq::V3, crate::groq::TURBO].contains(&self.stt_model.as_str()) {
            self.stt_model = "auto".into();
        }
    }

    /// Стиль для приложения: сначала по exe, затем по заголовку окна браузера. Иначе — общий.
    pub fn style_for(&self, exe: &str, title: &str) -> &Style {
        let e = exe.to_lowercase();
        let t = title.to_lowercase();
        let live = || self.styles.iter().filter(|s| s.enabled && s.id != "default");
        let by_app = live().find(|s| s.apps.iter().any(|a| a.trim().eq_ignore_ascii_case(&e)));
        let by_site = || {
            if !crate::text::is_browser(&e) {
                return None;
            }
            live().find(|s| s.sites.iter().any(|w| !w.trim().is_empty() && t.contains(&w.trim().to_lowercase())))
        };
        by_app.or_else(by_site).or_else(|| self.styles.iter().find(|s| s.id == "default")).unwrap_or(&self.styles[0])
    }

    pub fn terms(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        self.dictionary.iter().map(|d| d.term.trim().to_string()).filter(|t| !t.is_empty() && seen.insert(t.to_lowercase())).collect()
    }

    pub fn replacements(&self) -> Vec<(String, String)> {
        self.dictionary.iter().filter(|d| !d.from.trim().is_empty() && !d.term.trim().is_empty()).map(|d| (d.from.trim().to_string(), d.term.trim().to_string())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_the_first_version() {
        let mut s: Settings = serde_json::from_str(r#"{"hotkey":"right_alt","language":"ru","groq_key":"gsk_test","ai_cleanup":false,"vocabulary":["Kowalski"],"sounds":false}"#).unwrap();
        let k = s.migrate();
        assert_eq!(k.as_deref(), Some("gsk_test"));
        assert!(!s.polish && !s.sounds);
        assert_eq!(s.hotkeys.dictate, "RAlt");
        assert!(s.dictionary.iter().any(|d| d.term == "Kowalski"));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("gsk_test"), "key must not be written back");
        assert!(!json.contains("\"hotkey\""));
        for (exe, title, id) in [
            ("Telegram.exe", "", "chat"), ("brave.exe", "Inbox - Gmail", "email"), ("brave.exe", "YouTube", "default"), ("notepad.exe", "", "default"), ("Code.exe", "main.rs", "code"),
            ("Obsidian.exe", "", "notes"), ("claude.exe", "", "ai"), ("chrome.exe", "ChatGPT", "ai"),
        ] {
            assert_eq!(s.style_for(exe, title).id, id, "{exe} {title}");
        }
    }

    #[test]
    fn from_0_3_keeps_what_the_user_chose() {
        let old = r#"{"version":4,"onboarded":true,"language_lock":"ru","stt_model":"whisper-large-v3-turbo","llm_model":"openai/gpt-oss-20b","theme":"light",
            "hotkeys":{"dictate":"RCtrl","handsfree":"","command":"","agent":"R","paste_last":"LCtrl+LAlt"},
            "dictionary":[{"term":"Groq","from":""}],"snippets":[{"trigger":"addr","text":"Main st. 1"}],
            "styles":[{"id":"default","name":"All apps","prompt":"Clean up the dictation: remove filler words and false starts"},
                      {"id":"code","name":"Code","prompt":"my own prompt","apps":["code.exe","claude.exe","my-ide.exe"],"sites":["claude.ai","github.com"]},
                      {"id":"mine","name":"Work","prompt":"x","apps":["chatgpt.exe"]}],
            "agent":{"provider":"chatgpt","mcp":[]},"ext":{"clipboard":true}}"#;
        let mut s: Settings = serde_json::from_str(old).unwrap();
        assert!(s.migrate().is_none());
        assert_eq!((s.version, s.stt_model.as_str(), s.language_lock.as_str(), s.theme.as_str()), (VERSION, "auto", "ru", "light"));
        assert_eq!((s.hotkeys.dictate.as_str(), s.hotkeys.handsfree.as_str(), s.hotkeys.paste_last.as_str()), ("RCtrl", "", "LCtrl+LAlt"));
        assert_eq!(s.snippets.len(), 1);
        assert_eq!(s.styles[0].prompt, PROMPT_DEFAULT);
        let code = s.styles.iter().find(|x| x.id == "code").unwrap();
        assert_eq!(code.prompt, "my own prompt");
        assert_eq!(code.apps, ["code.exe", "my-ide.exe", "mintty.exe"]);
        assert_eq!(code.sites, ["github.com"]);
        assert_eq!(s.style_for("claude.exe", "").id, "ai");
        assert_eq!(s.style_for("ChatGPT.exe", "").id, "mine");
        // удалённые пользователем слова не возвращаются, повторный запуск ничего не меняет
        assert!(!s.dictionary.iter().any(|d| d.term == "ES"));
        assert_eq!(s.dictionary.iter().filter(|d| d.term == "GitHub").count(), 2);
        s.dictionary.retain(|d| d.term != "GitHub");
        let mut again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        again.migrate();
        assert_eq!(serde_json::to_string(&again).unwrap(), serde_json::to_string(&s).unwrap());
    }

    #[test]
    fn dictionary() {
        let s = Settings::default();
        assert!(s.polish && s.letters && s.autostart && s.language_lock.is_empty());
        assert_eq!(crate::text::apply_replacements("Открой гитхаб, потом гитоб.", &s.replacements()), "Открой GitHub, потом GitHub.");
        assert_eq!(s.terms().iter().filter(|t| *t == "Groq").count(), 1);
    }

    #[test]
    fn same_key_and_tap_once() {
        let mut s = Settings::default();
        assert!(!s.same_key() && !s.tap_once());
        s.hotkeys.handsfree = " ralt ".into();
        assert!(s.same_key() && s.tap_once());
        s.hotkeys.handsfree.clear();
        assert!(!s.same_key() && !s.tap_once());
        s.hotkeys.handsfree = "RAlt+Space".into();
        s.toggle_trigger = "single".into();
        assert!(!s.same_key() && s.tap_once());
        s.toggle_trigger = "double".into();
        assert!(!s.tap_once());
    }
}
