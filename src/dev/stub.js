// Dev-only: renders tasks.html / palette.html / command.html / overlay.html in a plain browser with sample data.
// Not loaded by the app. Usage: dev/preview.html?page=tasks
(function () {
  const now = Date.now(), H = 3600e3;
  const L = {};
  const tasks = [
    { id: 7, ts: now - 60e3, prompt: "Send Anna the invoice from Downloads in Telegram", status: "running", app: "Telegram.exe", app_path: "", ms: 0,
      steps: [{ label: "Find files “invoice”", status: "ok", detail: "Rechnung-2026-12.pdf — Downloads — 214 KB" }, { label: "Open Telegram", status: "ok", detail: "" }, { label: "Press ctrl+enter", status: "ask", detail: "" }], answer: "", sources: [] },
    { id: 6, ts: now - 0.5 * H, prompt: "Compare flights to Lisbon in February", status: "running", app: "brave.exe", steps: [{ label: "Search the web: flights Berlin Lisbon February", status: "run", detail: "" }], answer: "", sources: [] },
    { id: 5, ts: now - 2 * H, prompt: "Summarize the Q3 report on my desktop", status: "done", app: "explorer.exe", steps: [], answer: "Revenue up 12 %, costs flat.", sources: [] },
    { id: 4, ts: now - 3 * H, prompt: "Rename the files on my desktop by date", status: "done", app: "explorer.exe", steps: [], answer: "", sources: [] },
    { id: 3, ts: now - 26 * H, prompt: "What changed in Rust 1.100?", status: "done", app: "Code.exe", steps: [], answer: "", sources: [] },
    { id: 2, ts: now - 27 * H, prompt: "Remind me to call the dentist at 15:00", status: "done", app: "Notepad.exe", steps: [], answer: "", sources: [] },
    { id: 1, ts: now - 50 * H, prompt: "Close all Chrome windows", status: "error", app: "chrome.exe", steps: [], answer: "The user declined", sources: [] },
  ];
  const clips = [
    { id: 1, ts: now - 2 * 60e3, kind: "text", app: "Telegram.exe", text: "Can we move the call to Thursday 15:00? I'll send the draft before." },
    { id: 2, ts: now - 9 * 60e3, kind: "link", app: "brave.exe", text: "https://tauri.app/plugin/notification/" },
    { id: 3, ts: now - 40 * 60e3, kind: "color", app: "Figma.exe", text: "#7CF0A6" },
    { id: 4, ts: now - 2 * H, kind: "text", app: "Code.exe", text: "cargo build --release && npx tauri build" },
    { id: 5, ts: now - 26 * H, kind: "text", app: "OUTLOOK.EXE", text: "Sehr geehrte Frau Becker,\n\nanbei das Angebot für die Automatisierung der Terminanfragen.\n\nMit freundlichen Grüßen" },
    { id: 6, ts: now - 28 * H, kind: "link", app: "brave.exe", text: "https://github.com/tauri-apps/tauri/releases" },
    { id: 7, ts: now - 52 * H, kind: "text", app: "Notepad.exe", text: "Room 4.12, second floor, ask for the badge" },
  ];
  const procs = [["chrome.exe", 14, 6.2, 2140], ["blender.exe", 1, 18.4, 1210], ["Code.exe", 9, 3.1, 980], ["claude.exe", 6, 2.4, 860], ["Telegram.exe", 1, 0.4, 310], ["explorer.exe", 1, 0.8, 190], ["voxly.exe", 1, 0.1, 64], ["obsidian.exe", 5, 0.2, 420]]
    .map(([name, count, cpu, mem_mb]) => ({ name, count, cpu, mem_mb }));
  const R = {
    tasks: () => ({ busy: true, tasks, reminders: [{ at: now + 2 * H, text: "Call the dentist" }] }),
    clips: (a) => clips.filter((c) => (!a.kind || c.kind === a.kind) && (!a.q || c.text.toLowerCase().includes(a.q.toLowerCase()))),
    processes: (a) => [...procs].sort((x, y) => (a.sort === "mem" ? y.mem_mb - x.mem_mb : y.cpu - x.cpu)),
    state: () => ({ settings: { ext: { clipboard_enter: "paste" } } }),
    icon: () => "",
  };
  window.__TAURI__ = {
    core: { invoke: async (_c, { cmd, args }) => (R[cmd] ? R[cmd](args || {}) : null) },
    event: { listen: async (name, fn) => { L[name] = fn; return () => {}; } },
    window: { getCurrentWindow: () => ({ setSize() {}, onFocusChanged() {} }) },
  };
  window.__emit = (name, payload) => L[name] && L[name]({ payload });
  window.__SAMPLE = { tasks };
})();
