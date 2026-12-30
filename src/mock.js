// Browser preview only (no window.__TAURI__): made-up data, so the window can be designed and photographed.
if (!window.__TAURI__) {
  const qs = new URLSearchParams(location.search), has = (k) => qs.get(k) === "1";
  const now = Date.now(), H = 3600e3;
  const style = (id, name, prompt, apps, sites) => ({ id, name, icon: "", enabled: true, polish: true, prompt, apps, sites });
  const defaults = () => ({
    version: 5, onboarded: true, hotkeys: { dictate: "RAlt", handsfree: "RAlt+Space", paste_last: "" }, toggle_trigger: "double", enter_stops: true, languages: ["ru", "de", "en"], language_lock: "", stt_model: "auto",
    polish: true, letters: true, microphone: "", autostart: true, sounds: true, mute_audio: false, spoken_send: true, continue_text: true, pill_position: "bottom", pill_idle: true, keep_clipboard: true, learn_words: true, mic_ready: false, local_stt: true, paste_to_start: true, theme: qs.get("theme") || "dark", store_history: qs.get("history") !== "off", store_audio: false, retention_days: 0,
    styles: [
      style("default", "Everywhere else", "Any text field. Neutral, complete sentences with full punctuation.", [], []),
      style("ai", "AI chats", "A request to an AI assistant. Full punctuation and clear paragraphs. Keep every detail, number, condition and question exactly as meant.", ["claude.exe", "chatgpt.exe", "perplexity.exe"], ["claude", "chatgpt", "gemini"]),
      style("chat", "Messages", "A chat message to a person. Short and natural, light punctuation, no period after the last sentence.", ["telegram.exe", "whatsapp.exe", "slack.exe", "discord.exe"], ["telegram", "whatsapp"]),
      style("email", "Email", "An email. Complete, polite sentences in paragraphs.", ["outlook.exe", "thunderbird.exe"], ["gmail", "outlook"]),
      style("notes", "Notes", "Notes in Markdown.", ["obsidian.exe", "notion.exe"], ["notion"]),
      { ...style("code", "Code", "A message in a code editor or terminal.", ["code.exe", "cursor.exe", "windowsterminal.exe"], ["github"]), polish: false },
    ],
    dictionary: [["Voxly", ""], ["Groq", "grok"], ["PostgreSQL", "post gres"], ["Nguyen", ""], ["Kubernetes", "кубернетис"], ["Obsidian", ""]].map(([term, from]) => ({ term, from })),
    snippets: [{ trigger: "my email", text: "hello@example.com" }, { trigger: "sign off", text: "Best regards,\nAlex" }], snippet_marker: "tab",
  });
  let settings = defaults(), key = !has("onboard"), nextId = 100;
  if (has("onboard")) settings.onboarded = false;
  const rows = has("empty") || has("onboard") ? [] : [
    ["Outlook.exe", "Здравствуйте, Анна,\n\nпишу насчёт квартиры на Гартенштрассе. Свободна ли она ещё? Мог бы посмотреть её в пятницу после трёх.\n\nLiebe Grüße\nОлег", "Здравствуйте, Анна, э, пишу насчёт квартиры на Гартенштрассе, свободна ли она ещё, мог бы посмотреть её в четверг, нет, в пятницу после трёх. Либо грюсси, Олег", 0.2, "ru", { letter: true }],
    ["Claude.exe", "Before we ship, check three things:\n1. The installer opens on a clean machine.\n2. Old settings survive the update.\n3. The release notes match what changed.", "before we ship check three things first the installer opens on a clean machine second old settings survive the update third the release notes match what changed", 0.6, "en"],
    ["Telegram.exe", "Sure, let's talk tomorrow at ten. I'll send you the link", "sure lets talk tomorrow at uh ten ill send you the link", 1.1, "en"],
    ["Chrome.exe", "", "", 1.6, "", { status: "error", error: "No connection to Groq. Check the internet", audio: true }],
    ["Outlook.exe", "Sehr geehrte Frau Becker,\n\nvielen Dank für Ihre Nachricht. Die Rechnung schicke ich Ihnen bis Freitag.\n\nMit freundlichen Grüßen\nAlex Weber", "sehr geehrte frau becker vielen dank für ihre nachricht die rechnung schicke ich ihnen bis freitag mit freundlichen grüßen alex weber", 2.3, "de", { letter: true }],
    ["Obsidian.exe", "- rewrite the onboarding\n- record a short demo\n- ask Mia about the logo", "rewrite the onboarding record a short demo ask mia about the logo", 3, "en"],
    ["Telegram.exe", "Okay, got it, I'll do it tonight", "", 3.4, "en"], ["Claude.exe", "Объясни, почему тест падает только на macOS, и предложи самое простое исправление.", "", 3.9, "ru"], ["Slack.exe", "Danke, passt so. Ich schaue es mir nach dem Mittag an", "", 4.4, "de"], ["Code.exe", "Rename the function and keep the old name as an alias.", "", 4.9, "en"],
    ["Telegram.exe", "Please send me the report by Friday", "", 26, "en"], ["Notion.exe", "Meeting moved to Thursday, same room.", "", 27, "en"], ["Chrome.exe", "hello@example.com", "my email", 28, "en", { kind: "snippet" }], ["Claude.exe", "Сравни эти два варианта и скажи, какой проще поддерживать.", "", 52, "ru"],
  ];
  const item = ([app, text, raw, h, lang, more = {}], i) => ({ id: i + 1, ts: now - h * H, kind: "dictation", text, raw: raw || text, app, app_path: "", style: "", lang, words: text ? text.split(/\s+/).length : 0, duration_ms: 1200 + text.length * 60, latency_ms: 560 + i * 37, status: "ok", error: "", audio: false, letter: false, edited: false, ...more });
  let items = rows.map(item), trash = [];
  if (has("many")) for (let i = 0; i < 400; i++) items.push({ ...item(rows[i % rows.length], i + 50), ts: now - (60 + i * 5) * H });
  const normKey = (k) => String(k || "").toLowerCase().replace(/\s+/g, "");
  const mods = new Set(["lctrl", "rctrl", "ctrl", "lalt", "ralt", "alt", "lshift", "rshift", "shift", "lwin", "rwin"]);
  const safeCombo = (s) => {
    const parts = String(s || "").split("+").map((x) => x.trim()).filter(Boolean);
    if (!parts.length) return false;
    const modCount = parts.filter((p) => mods.has(p.toLowerCase())).length;
    const rest = parts.filter((p) => !mods.has(p.toLowerCase()));
    if (rest.length > 1) return false;
    if (!rest.length) return modCount > 0;
    const t = rest[0].toUpperCase();
    if (!modCount) return !/^([A-Z0-9]|NUM.+|UP|DOWN|LEFT|RIGHT|SPACE|ENTER|TAB|BACKSPACE|DELETE|ESC|[^A-Z0-9])$/.test(t);
    return true;
  };
  const validate = (s) => {
    const h = s.hotkeys || {};
    if (!String(h.dictate || "").trim()) throw "The dictation shortcut can't be empty";
    for (const [name, k] of [["Dictate", h.dictate], ["Hands-free", h.handsfree], ["Paste last text", h.paste_last]]) {
      if (!String(k || "").trim()) continue;
      if (!safeCombo(k)) throw `${name}: "${k}" would fire while you type. Add Ctrl, Alt or Shift`;
    }
    const paste = normKey(h.paste_last);
    if (paste) {
      for (const [name, k] of [["Dictate", h.dictate], ["Hands-free", h.handsfree]]) {
        if (String(k || "").trim() && normKey(k) === paste) throw `${name} and Paste last text use the same shortcut`;
      }
    }
  };
  const lim = (model, left) => ({ model, left, limit: left === null ? null : 100 });
  const state = () => ({
    settings: structuredClone(settings), has_key: key, own_ready: qs.get("local") === "ready", upgraded: has("news"), version: "0.5.1", mics: ["Microphone (Shure MV7)", "Headset (Jabra Evolve2)"], autostart: true, perms: has("noperm") ? { accessibility: false } : { accessibility: true }, dir: "C:\\Users\\you\\AppData\\Roaming\\Voxly",
    limits: { listen: [lim("whisper-large-v3", has("low") ? 3 : 64), lim("whisper-large-v3-turbo", has("low") ? 0 : 88)], edit: [lim("qwen/qwen3.8-27b", 71), lim("openai/gpt-oss-120b", 97), lim("openai/gpt-oss-20b", null)] },
  });
  const listeners = {};
  const find = (id) => items.find((i) => i.id === id);
  window.MOCK_ON = (ev, fn) => (listeners[ev] ||= []).push(fn);
  window.MOCK = async (cmd, a) => {
    switch (cmd) {
      case "state": case "onboarded": case "settings_import": return state();
      case "settings_set": validate(a.settings); settings = structuredClone(a.settings); return state();
      case "settings_reset": settings = defaults(); return state();
      case "settings_export": return "C:\\Users\\you\\Downloads\\voxly-settings.json";
      case "wipe": items = []; key = false; settings = { ...defaults(), onboarded: false }; return state();
      case "key_set": if (!a.key.startsWith("gsk_")) throw "This doesn't look like a Groq key. It starts with gsk_"; key = true; return state();
      case "key_clear": key = false; return state();
      case "learn": settings.dictionary.unshift(a); return state();
      case "home": { const t = new Date().setHours(0, 0, 0, 0), today = items.filter((i) => i.ts >= t && i.words); return { today: today.reduce((s, i) => s + i.words, 0), words: items.length ? 18432 : 0, saved_min: 312, day: today.map(({ id, ts, words }) => ({ id, ts, words })).reverse(), recent: items.slice(0, 30) }; }
      case "history": { const q = (a.q || "").toLowerCase(), f = items.filter((i) => (i.text + i.raw + i.app).toLowerCase().includes(q)); return { total: items.length, found: f.length, items: structuredClone(f.slice(0, a.limit)) }; }
      case "history_delete": trash = items; items = items.filter((i) => !a.ids.includes(i.id)); return null;
      case "history_undo": items = trash; return null;
      case "history_clear": items = []; return null;
      case "history_fix": { const i = find(a.id); i.text = a.text; i.edited = true; return { item: { ...i }, learn: [{ from: "Гартенштрассе", term: "Gartenstraße" }] }; }
      case "history_retry": Object.assign(find(a.id), { status: "ok", text: "Now it worked.", error: "", audio: false }); return find(a.id);
      case "apps": return ["claude.exe", "telegram.exe", "figma.exe", "chrome.exe", "excel.exe"];
      case "update_status": return { enabled: true, current: "0.5.1", state: qs.get("upd") || "latest", version: "0.5.2", error: null };
      case "local_status": case "local_install": case "local_remove": {
        const l = cmd === "local_install" ? "busy" : cmd === "local_remove" ? "none" : qs.get("local") || "none";
        return { installed: l === "ready", busy: l === "busy", done: l === "busy" ? 71e6 : 0, total: 166999918, error: l === "error" ? "The download was interrupted: no connection. Try again to continue" : null, size_mb: 167 };
      }
      case "local_cancel": return null;
      case "mic_level": return Math.random() * 0.25;
      case "capture_start": case "capture_cancel": return null;
      default: return null;
    }
  };
}
