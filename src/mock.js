// Browser preview only (no window.__TAURI__): sample data so the dashboard can be designed and screenshotted.
if (!window.__TAURI__) {
  const now = Date.now(), H = 3600e3, D = 86400e3;
  const styles = [
    { id: "default", name: "All apps", icon: "", enabled: true, polish: true, prompt: "Clean up the dictation: remove filler words and false starts, fix grammar, spelling and punctuation. Keep the speaker's own words and meaning.", apps: [], sites: [] },
    { id: "code", name: "Code", icon: "", enabled: true, polish: true, prompt: "The text is a prompt for a coding tool or terminal. Keep technical terms exact and wrap identifiers in backticks.", apps: ["Cursor.exe", "Code.exe", "Claude.exe", "WindowsTerminal.exe"], sites: ["GitHub"] },
    { id: "chat", name: "Chat", icon: "", enabled: true, polish: true, prompt: "Casual chat message. Keep it short and natural, light punctuation.", apps: ["Telegram.exe", "WhatsApp.exe", "slack.exe", "Discord.exe"], sites: ["WhatsApp", "Telegram"] },
    { id: "email", name: "Email", icon: "", enabled: true, polish: true, prompt: "Formal email. Complete sentences, polished punctuation and paragraphs.", apps: ["OUTLOOK.EXE", "olk.exe"], sites: ["Gmail", "Outlook"] },
    { id: "notes", name: "Notes", icon: "", enabled: true, polish: true, prompt: "Notes in Markdown for Obsidian or Notion. Use bullets for enumerations.", apps: ["Obsidian.exe", "Notion.exe"], sites: ["Notion"] },
  ];
  const settings = {
    version: 2, onboarded: true, hotkeys: { dictate: "RAlt", handsfree: "RAlt+Space", command: "LCtrl+LAlt", agent: "LCtrl+LWin", paste_last: "", clipboard: "", color: "", awake: "", processes: "", tasks: "" },
    toggle_trigger: "double", enter_stops: true, languages: ["ru", "de", "en"], language_lock: "", stt_model: "whisper-large-v3", llm_model: "openai/gpt-oss-20b", edit_model: "openai/gpt-oss-120b",
    polish: true, microphone: "", autostart: true, sounds: true, pill_position: "bottom", pill_idle: true, keep_clipboard: true, paste_to_start: true, theme: (location.search.match(/theme=(\w+)/) || [])[1] || "dark",
    store_history: true, store_audio: false, retention_days: 0, styles,
    dictionary: [{ term: "Voxly", from: "" }, { term: "Groq", from: "grok" }, { term: "PostgreSQL", from: "post gres" }, { term: "Nguyen", from: "" }, { term: "Kubernetes", from: "" }, { term: "Obsidian", from: "" }],
    snippets: [{ trigger: "my email", text: "hello@example.com" }, { trigger: "sign off", text: "Best regards,\nAlex" }, { trigger: "today", text: "{date}" }],
    snippet_marker: "tab", agent: { provider: "groq", model: "openai/gpt-oss-120b", max_steps: 10, screenshot: false, notes_dir: "", mcp: [], disabled_tools: [] },
    ext: { clipboard: false, clipboard_keep: "week", clipboard_enter: "paste", color: false, color_format: "hex", awake: false, processes: false },
  };
  const qs = new URLSearchParams(location.search);
  if (qs.get("ext") === "on") Object.assign(settings.ext, { clipboard: true, color: true, awake: true }), Object.assign(settings.hotkeys, { clipboard: "LCtrl+LAlt+V", color: "LCtrl+LAlt+C" });

  const H1 = [
    ["Telegram.exe", "Sure, let's talk tomorrow at ten. I'll send you the link.", "sure lets talk tomorrow at ten ill send you the link", 0.3, "dictation"],
    ["Claude.exe", "Refactor `hook.rs` so that every binding is parsed once and add a test for `RAlt+Space`.", "refactor hook rs so that every binding is parsed once and add a test for r alt plus space", 1.2, "dictation"],
    ["OUTLOOK.EXE", "Sehr geehrte Frau Becker,\n\nvielen Dank für Ihre Nachricht. Die Rechnung schicke ich Ihnen bis Freitag.", "sehr geehrte frau becker vielen dank für ihre nachricht die rechnung schicke ich ihnen bis freitag", 2.5, "dictation"],
    ["Code.exe", "Make the error message shorter and friendlier.", "", 4, "command"],
    ["Obsidian.exe", "## Ideas for the week\n- rewrite the onboarding\n- record a short demo", "ideas for the week rewrite the onboarding record a short demo", 26, "dictation"],
    ["Telegram.exe", "Okay, got it, I'll do it tonight.", "okay got it ill do it tonight", 27, "dictation"],
    ["brave.exe", "Please send me the report by Friday.", "please send me the report by friday", 50, "dictation"],
  ];
  const history = H1.map(([app, text, raw, hAgo, kind], i) => ({ id: i + 1, ts: now - hAgo * H, kind, text, raw: raw || text, app, app_path: "", title: "", style: "", lang: "ru", words: text.split(/\s+/).length, duration_ms: 4200, latency_ms: 620 + i * 40, status: "ok", error: "" }));
  const days = Array.from({ length: 14 }, (_, i) => ({ d: new Date(now - (13 - i) * D).toISOString().slice(0, 10), w: [0, 120, 340, 0, 80, 410, 260, 0, 0, 190, 520, 300, 610, 240][i] }));
  const keys = { groq: true, openrouter: false, openai: false, anthropic: false, gemini: false, ollama: true };
  if (qs.get("onboard") === "1") { settings.onboarded = false; keys.groq = false; }
  const state = () => ({ settings: structuredClone(settings), has_key: keys.groq, keys: { ...keys }, browser: qs.get("cdp") === "off" ? null : { name: "Brave", port: 9222 }, version: "0.3.3", mics: ["Microphone (Shure MV7)", "Headset (Jabra Evolve2)"], autostart: true, perms: qs.get("perms") === "off" ? { accessibility: false, screen: false } : null });
  const listeners = {};
  window.MOCK_ON = (ev, fn) => ((listeners[ev] ||= []).push(fn));
  window.MOCK = async (cmd, a) => {
    switch (cmd) {
      case "state": return state();
      case "home": return { words: 18432, dictations: 812, saved_min: 312, wpm: 148, faster: 3.7, streak: 6, days, recent: history.slice(0, 6) };
      case "settings_set": Object.assign(settings, structuredClone(a.settings)); return state();
      case "key_set": if (a.provider && a.provider !== "ollama") keys[a.provider] = true; return { ok: true };
      case "key_clear": if (a.provider) keys[a.provider] = false; return { ok: true };
      case "history": return history.filter((i) => (!a.kind || i.kind === a.kind) && (!a.q || i.text.toLowerCase().includes(a.q.toLowerCase())));
      case "tasks": return { busy: false, reminders: [{ at: now + 2 * H, text: "Call the dentist" }], tasks: [
        { id: 1, ts: now - 0.4 * H, prompt: "Find the invoice PDF from last week and open it", status: "done", steps: [{ label: "Find files “invoice”", status: "ok", detail: "" }, { label: "Open invoice-2026-12.pdf", status: "ok", detail: "" }], answer: "Opened invoice-2026-12.pdf from Downloads.", sources: [], app: "explorer.exe", ms: 2100 },
        { id: 2, ts: now - 3 * H, prompt: "What changed in Rust 1.100?", status: "done", steps: [{ label: "Search the web: Rust 1.100 release notes", status: "ok", detail: "" }], answer: "Rust 1.100 stabilises async closures in traits and speeds up incremental builds. Sources: releases.rs, blog.rust-lang.org.", sources: [], app: "brave.exe", ms: 3400 },
        { id: 3, ts: now - 26 * H, prompt: "Close Notepad", status: "done", steps: [{ label: "close Notepad", status: "skip", detail: "The user declined" }], answer: "Okay, I left Notepad open.", sources: [], app: "Notepad.exe", ms: 900 }] };
      case "ext_state": return { awake: { mode: "until18", until: new Date().setHours(18, 0, 0, 0), label: "Keeping awake until 18:00" }, colors: ["#7CF0A6", "#0C0D0E", "#FF5F57", "#5B8CFF", "#F4F4F2", "#FFBD5C"], clips: 214 };
      case "update_status": return { enabled: true, current: "0.3.3", state: qs.get("upd") || "latest", version: "0.3.4", error: null };
      case "clips": return [];
      case "processes": return [];
      case "icon": return "";
      case "mic_level": return Math.random() * 0.25;
      case "capture_start": setTimeout(() => (listeners["hotkey-captured"] || []).forEach((f) => f("LCtrl+F9")), 900); return null;
      default: return null;
    }
  };
}
