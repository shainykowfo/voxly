//! Настройки Voxly 0.2: клавиши, диктовка, стили (Formatting), словарь, сниппеты, приватность, агент, расширения.
//! Старый settings.json 0.1 читается и мигрирует (ключ Groq уходит в Credential Manager).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    /// Держать — рация; двойной тап — запись до следующего нажатия.
    pub dictate: String,
    /// Запись без рук: старт и стоп одним нажатием.
    pub handsfree: String,
    /// Правка выделенного / вопрос.
    pub command: String,
    pub agent: String,
    pub paste_last: String,
    pub clipboard: String,
    pub color: String,
    pub awake: String,
    pub processes: String,
    pub tasks: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys {
            dictate: "RAlt".into(),
            handsfree: "RAlt+Space".into(),
            command: "LCtrl+LAlt".into(),
            agent: "LCtrl+LWin".into(),
            paste_last: String::new(),
            clipboard: String::new(),
            color: String::new(),
            awake: String::new(),
            processes: String::new(),
            tasks: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub enabled: bool,
    /// false — сырой текст (без LLM), только словарь и заглавная буква.
    pub polish: bool,
    pub prompt: String,
    /// Имена exe (code.exe) — без учёта регистра.
    pub apps: Vec<String>,
    /// Слова в заголовке окна браузера или домены (mail.google.com, gmail).
    pub sites: Vec<String>,
}

impl Default for Style {
    fn default() -> Self {
        Style { id: String::new(), name: String::new(), icon: "type".into(), enabled: true, polish: true, prompt: String::new(), apps: vec![], sites: vec![] }
    }
}

pub const PROMPT_DEFAULT: &str = "Clean up the dictation: remove filler words and false starts, fix grammar, spelling and punctuation. Keep the speaker's own words and meaning. Start a new paragraph when the topic changes. When the speaker clearly enumerates items or steps, format them as a list.";
pub const PROMPT_CODE: &str = "The text is a prompt or message for a coding tool or terminal. Keep technical terms, file names, commands, flags and identifiers exact and wrap code identifiers, file names and shell commands in backticks. No greeting, no sign-off. Use a numbered list for steps.";
pub const PROMPT_CHAT: &str = "Casual chat message. Keep it short and natural, light punctuation, no period after the last sentence. No greeting or sign-off unless spoken.";
pub const PROMPT_EMAIL: &str = "Formal email. Complete sentences, polished punctuation and paragraphs. If the speaker dictates a greeting or a sign-off, put each on its own line. Do not invent content, names or a subject line.";
pub const PROMPT_NOTES: &str = "Notes in Markdown for Obsidian or Notion. Use '- ' bullets for enumerations and short separate points, keep headings the speaker names ('## Heading'). Concise, no filler.";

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
        s("default", "All apps", "layers", PROMPT_DEFAULT, &[], &[]),
        s(
            "code",
            "Code",
            "code",
            PROMPT_CODE,
            &["code.exe", "cursor.exe", "windsurf.exe", "claude.exe", "opencode.exe", "windowsterminal.exe", "wt.exe", "powershell.exe", "pwsh.exe", "cmd.exe", "idea64.exe", "pycharm64.exe", "webstorm64.exe", "rider64.exe", "devenv.exe", "sublime_text.exe", "zed.exe", "alacritty.exe", "wezterm-gui.exe", "warp.exe", "terminal.exe", "iterm2.exe", "ghostty.exe", "xcode.exe"],
            &["github.com", "claude.ai", "chatgpt.com", "stackoverflow", "replit", "codepen", "lovable", "bolt.new", "v0.dev"],
        ),
        s(
            "chat",
            "Chat",
            "message-circle",
            PROMPT_CHAT,
            &["telegram.exe", "whatsapp.exe", "whatsapp.root.exe", "slack.exe", "discord.exe", "signal.exe", "ms-teams.exe", "teams.exe", "viber.exe", "messenger.exe", "messages.exe"],
            &["web.telegram.org", "telegram", "whatsapp", "slack", "discord", "messenger"],
        ),
        s("email", "Email", "mail", PROMPT_EMAIL, &["outlook.exe", "olk.exe", "thunderbird.exe", "hxoutlook.exe", "mail.exe"], &["mail.google.com", "gmail", "outlook.live.com", "outlook", "proton mail", "posteo", "web.de", "gmx"]),
        s("notes", "Notes", "notebook-pen", PROMPT_NOTES, &["obsidian.exe", "notion.exe", "onenote.exe", "logseq.exe", "notes.exe"], &["notion.so", "notion", "obsidian"]),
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct McpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub enabled: bool,
    /// tool name → auto | ask | deny
    pub policy: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AgentSettings {
    /// groq | openrouter | openai | anthropic | gemini | ollama
    pub provider: String,
    pub model: String,
    pub max_steps: u32,
    pub screenshot: bool,
    pub notes_dir: String,
    pub mcp: Vec<McpServer>,
    /// Встроенные инструменты, выключенные пользователем.
    pub disabled_tools: Vec<String>,
    /// Пользователь сам выбрал провайдера (иначе Voxly берёт план ChatGPT, если Codex CLI вошёл).
    pub picked: bool,
}

/// Провайдер агента по умолчанию и сильная модель с tool calling.
pub const DEFAULT_PROVIDER: &str = "groq";
pub const DEFAULT_AGENT_MODEL: &str = "openai/gpt-oss-120b";

impl Default for AgentSettings {
    fn default() -> Self {
        let notes = if cfg!(windows) { std::env::var("USERPROFILE").map(|h| format!("{h}\\Documents\\Voxly Notes")).unwrap_or_default() } else { "~/Documents/Voxly Notes".into() };
        AgentSettings { provider: DEFAULT_PROVIDER.into(), model: DEFAULT_AGENT_MODEL.into(), max_steps: 15, screenshot: true, notes_dir: notes, mcp: vec![], disabled_tools: vec![], picked: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExtSettings {
    pub clipboard: bool,
    pub clipboard_keep: String, // day | week | month
    pub clipboard_enter: String, // paste | copy
    pub color: bool,
    pub color_format: String, // hex | rgb | hsl | oklch
    pub awake: bool,
    pub processes: bool,
}

impl Default for ExtSettings {
    fn default() -> Self {
        ExtSettings { clipboard: false, clipboard_keep: "week".into(), clipboard_enter: "paste".into(), color: false, color_format: "hex".into(), awake: false, processes: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Нет в файле — значит формат 0.1 (0), нужна миграция.
    #[serde(default)]
    pub version: u32,
    pub onboarded: bool,
    pub hotkeys: Hotkeys,
    /// double — двойной тап включает запись без рук; single — одиночный тап (как в 0.1).
    pub toggle_trigger: String,
    pub enter_stops: bool,
    /// Языки, на которых диктует человек (автоопределение среди них).
    pub languages: Vec<String>,
    /// Пусто — автоопределение; иначе всегда этот язык.
    pub language_lock: String,
    pub stt_model: String,
    pub llm_model: String,
    pub edit_model: String,
    /// Глобально: полировка (true) или сырой текст (false).
    pub polish: bool,
    pub microphone: String,
    pub autostart: bool,
    pub sounds: bool,
    pub pill_position: String, // bottom | raised | high
    pub pill_idle: bool,
    pub keep_clipboard: bool,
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
    pub agent: AgentSettings,
    pub ext: ExtSettings,

    // ---- поля 0.1: только чтение для миграции ----
    #[serde(skip_serializing)]
    pub groq_key: String,
    #[serde(skip_serializing)]
    pub hotkey: String,
    #[serde(skip_serializing)]
    pub language: String,
    #[serde(skip_serializing)]
    pub ai_cleanup: Option<bool>,
    #[serde(skip_serializing)]
    pub vocabulary: Vec<String>,
}

pub const VERSION: u32 = 4;

/// Стартовый словарь (бывший groq::VOCAB 0.1) — термины, которые Whisper иначе пишет по-русски.
pub const SEED_TERMS: &[&str] = &[
    "Claude Code", "Claude", "Telegram", "Notion", "Obsidian", "TradingView", "Nasdaq", "MNQ", "NQ", "ES", "MES", "GitHub", "YouTube", "Groq", "Voxly",
];

/// Частые ошибки распознавания тикеров: «как слышит Whisper» → как писать.
pub const SEED_ALIASES: &[(&str, &str)] = &[
    ("MNQ", "МНК"),
    ("MNQ", "эм-эн-кью"),
    ("MNQ", "эм эн кью"),
    ("MNQ", "эмэнкью"),
    ("MNQ", "эмэн-кью"),
    ("MNQ", "эм-эн-кю"),
    ("TradingView", "трейдингвью"),
    ("TradingView", "трейдинг вью"),
];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: VERSION,
            onboarded: false,
            hotkeys: Hotkeys::default(),
            toggle_trigger: "double".into(),
            enter_stops: true,
            languages: vec!["ru".into(), "de".into(), "en".into()],
            language_lock: String::new(),
            stt_model: "whisper-large-v3".into(),
            llm_model: "openai/gpt-oss-20b".into(),
            edit_model: "openai/gpt-oss-120b".into(),
            polish: true,
            microphone: String::new(),
            autostart: true,
            sounds: true,
            pill_position: "bottom".into(),
            pill_idle: true,
            keep_clipboard: true,
            paste_to_start: true,
            theme: "dark".into(),
            store_history: true,
            store_audio: false,
            retention_days: 0,
            styles: default_styles(),
            dictionary: Vec::new(),
            snippets: vec![],
            snippet_marker: String::new(),
            agent: AgentSettings::default(),
            ext: ExtSettings::default(),
            groq_key: String::new(),
            hotkey: String::new(),
            language: String::new(),
            ai_cleanup: None,
            vocabulary: vec![],
        }
        .with_seeds()
    }
}

impl Settings {
    fn with_seeds(mut self) -> Self {
        self.ensure_seed_dictionary();
        self
    }

    fn ensure_seed_dictionary(&mut self) {
        for t in SEED_TERMS {
            if !self.dictionary.iter().any(|d| d.from.trim().is_empty() && d.term.eq_ignore_ascii_case(t)) {
                self.dictionary.push(DictEntry { term: (*t).to_string(), from: String::new() });
            }
        }
        for (term, from) in SEED_ALIASES {
            if !self.dictionary.iter().any(|d| d.term.eq_ignore_ascii_case(term) && d.from.eq_ignore_ascii_case(from)) {
                self.dictionary.push(DictEntry { term: (*term).to_string(), from: (*from).to_string() });
            }
        }
    }
}

impl Settings {
    /// Перенос со старого формата. Возвращает старый ключ (его надо положить в Credential Manager).
    pub fn migrate(&mut self) -> Option<String> {
        let key = std::mem::take(&mut self.groq_key);
        if self.version < 2 {
            match self.hotkey.as_str() {
                "right_ctrl" => self.hotkeys.dictate = "RCtrl".into(),
                "ctrl_win" => self.hotkeys.dictate = "LCtrl+LWin".into(),
                _ => {}
            }
            if self.hotkeys.dictate == self.hotkeys.agent {
                self.hotkeys.agent = "RCtrl".into();
            }
            if let Some(c) = self.ai_cleanup {
                self.polish = c;
            }
            for v in std::mem::take(&mut self.vocabulary) {
                if !v.trim().is_empty() && !self.dictionary.iter().any(|d| d.term.eq_ignore_ascii_case(v.trim())) {
                    self.dictionary.push(DictEntry { term: v.trim().into(), from: String::new() });
                }
            }
            // 0.1 диктовал только по-русски (language "ru"); 0.2 — автоопределение RU/DE/EN, фиксация — опция
            self.language_lock = String::new();
        }
        if self.version < 3 {
            // 0.3: провайдеры моделей, новые тикеры в словаре (ES, MES) и замены «МНК»/«эм-эн-кью» → MNQ
            if self.agent.provider.trim().is_empty() {
                self.agent.provider = DEFAULT_PROVIDER.into();
            }
            if self.agent.model.trim().is_empty() || self.agent.model == "qwen/qwen3.8-27b" {
                self.agent.model = DEFAULT_AGENT_MODEL.into();
            }
            self.ensure_seed_dictionary();
        }
        if self.version < 4 {
            // 0.3.1: агент видит экран каждый шаг (как Freefall) и получает запас шагов
            self.agent.screenshot = true;
            if self.agent.max_steps < 15 {
                self.agent.max_steps = 15;
            }
        }
        self.sanitize_hotkeys();
        self.version = VERSION;
        if self.styles.is_empty() {
            self.styles = default_styles();
        }
        if !self.styles.iter().any(|s| s.id == "default") {
            self.styles.insert(0, default_styles().remove(0));
        }
        if self.languages.is_empty() {
            self.languages = vec!["ru".into(), "de".into(), "en".into()];
        }
        self.hotkey.clear();
        self.language.clear();
        self.ai_cleanup = None;
        if key.trim().is_empty() {
            None
        } else {
            Some(key)
        }
    }

    /// Опасные сочетания (одиночная буква и т.п.) сбрасываем на значение по умолчанию.
    pub fn sanitize_hotkeys(&mut self) {
        let d = Hotkeys::default();
        let h = &mut self.hotkeys;
        for (cur, def) in [
            (&mut h.dictate, d.dictate), (&mut h.handsfree, d.handsfree), (&mut h.command, d.command), (&mut h.agent, d.agent),
            (&mut h.paste_last, d.paste_last), (&mut h.clipboard, d.clipboard), (&mut h.color, d.color), (&mut h.awake, d.awake),
            (&mut h.processes, d.processes), (&mut h.tasks, d.tasks),
        ] {
            if !cur.trim().is_empty() && !crate::hook::safe_combo(cur) {
                *cur = def;
            }
        }
    }

    /// Стиль для приложения: сначала по exe, затем по заголовку окна (браузер, сайт). Иначе «All apps».
    pub fn style_for(&self, exe: &str, title: &str) -> &Style {
        let e = exe.to_lowercase();
        let t = title.to_lowercase();
        let browser = crate::text::is_browser(&e);
        let found = self.styles.iter().filter(|s| s.enabled && s.id != "default").find(|s| s.apps.iter().any(|a| a.eq_ignore_ascii_case(&e)));
        let found = found.or_else(|| {
            if !browser {
                return None;
            }
            self.styles.iter().filter(|s| s.enabled && s.id != "default").find(|s| s.sites.iter().any(|w| !w.trim().is_empty() && t.contains(&w.trim().to_lowercase())))
        });
        found.or_else(|| self.styles.iter().find(|s| s.id == "default")).unwrap_or(&self.styles[0])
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
    fn migrate_old() {
        let mut s: Settings = serde_json::from_str(r#"{"hotkey":"right_alt","language":"ru","groq_key":"gsk_test","ai_cleanup":false,"vocabulary":["Kowalski"],"sounds":false}"#).unwrap();
        let k = s.migrate();
        assert_eq!(k.as_deref(), Some("gsk_test"));
        assert!(!s.polish);
        assert!(!s.sounds);
        assert_eq!(s.hotkeys.dictate, "RAlt");
        assert!(s.dictionary.iter().any(|d| d.term == "Kowalski"));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("gsk_test"), "key must not be written back");
        assert!(!json.contains("\"hotkey\""));
        assert_eq!(s.style_for("Telegram.exe", "").id, "chat");
        assert_eq!(s.style_for("brave.exe", "Inbox - Gmail").id, "email");
        assert_eq!(s.style_for("brave.exe", "YouTube").id, "default");
        assert_eq!(s.style_for("notepad.exe", "").id, "default");
        assert_eq!(s.style_for("Code.exe", "main.rs").id, "code");
        assert_eq!(s.style_for("Obsidian.exe", "").id, "notes");
    }

    #[test]
    fn seeds_and_v3_migration() {
        let s = Settings::default();
        assert_eq!(s.version, VERSION);
        assert!(s.agent.screenshot && s.agent.max_steps >= 15);
        assert_eq!(s.agent.provider, "groq");
        assert_eq!(s.agent.model, "openai/gpt-oss-120b");
        for t in ["MNQ", "NQ", "ES", "MES", "TradingView"] {
            assert!(s.dictionary.iter().any(|d| d.term == t && d.from.is_empty()), "missing term {t}");
        }
        let reps = s.replacements();
        assert!(reps.iter().any(|(f, t)| f == "МНК" && t == "MNQ"));
        assert!(reps.iter().any(|(f, t)| f == "эм-эн-кью" && t == "MNQ"));
        assert_eq!(crate::text::apply_replacements("Открой чарт мнк и эм-эн-кью на TradingView.", &reps), "Открой чарт MNQ и MNQ на TradingView.");

        // v2: старый словарь без ES/MES/замен, модель qwen по умолчанию, свой language_lock — не сбрасываем
        let old = r#"{"version":2,"language_lock":"ru","dictionary":[{"term":"MNQ","from":""},{"term":"NQ","from":""},{"term":"TradingView","from":""}],"styles":[],"agent":{"model":"qwen/qwen3.8-27b"}}"#;
        let mut s: Settings = serde_json::from_str(old).unwrap();
        s.migrate();
        assert_eq!(s.version, VERSION);
        assert!(s.agent.screenshot && s.agent.max_steps == 15);
        assert_eq!(s.language_lock, "ru");
        assert_eq!(s.agent.provider, "groq");
        assert_eq!(s.agent.model, "openai/gpt-oss-120b");
        assert!(s.dictionary.iter().any(|d| d.term == "ES" && d.from.is_empty()));
        assert!(s.dictionary.iter().any(|d| d.term == "MES" && d.from.is_empty()));
        assert!(s.dictionary.iter().any(|d| d.term == "MNQ" && d.from == "МНК"));
        // повторная миграция не плодит дубли и не возвращает удалённое
        s.dictionary.retain(|d| d.term != "ES");
        let mut again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        again.migrate();
        assert!(!again.dictionary.iter().any(|d| d.term == "ES"));
        assert_eq!(again.dictionary.iter().filter(|d| d.term == "MNQ" && d.from == "МНК").count(), 1);
    }
}
