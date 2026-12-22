// Voxly dashboard. Tauri: invoke("call", {cmd, args}); browser preview: mock.js.
const T = window.__TAURI__;
const api = (cmd, args = {}) => (T ? T.core.invoke("call", { cmd, args }) : window.MOCK(cmd, args));
const on = (ev, fn) => (T ? T.event.listen(ev, (e) => fn(e.payload)) : window.MOCK_ON && window.MOCK_ON(ev, fn));
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

let S = null; // {settings, has_key, version, mics, autostart}
let page = "home";
const PAGES = [
  ["home", "Home", "house"], ["history", "History", "history"], ["formatting", "Formatting", "type"], ["dictionary", "Dictionary", "book-open"],
  ["snippets", "Snippets", "text-cursor-input"], ["agent", "Agent", "bot"], ["extensions", "Extensions", "puzzle"], ["settings", "Settings", "settings"],
];

// ---------- helpers ----------
function toast(msg) {
  const t = document.createElement("div");
  t.className = "toast"; t.textContent = msg; t.setAttribute("role", "status");
  document.body.appendChild(t);
  setTimeout(() => t.remove(), 1800);
}
const ALT = MAC ? "Option" : "Alt", WIN = MAC ? "Command" : "Win";
const keyLabel = (k) => (k || "").split("+").filter(Boolean).map((p) => `<kbd>${esc({ RAlt: "Right " + ALT, LAlt: "Left " + ALT, RCtrl: "Right Ctrl", LCtrl: "Left Ctrl", LWin: WIN, RWin: WIN, LShift: "Shift", RShift: "Right Shift" }[p] || p)}</kbd>`).join(" ");
const n0 = (n) => Math.round(n).toLocaleString("en-US");
function fmtMin(m) { if (m < 1) return [Math.round(m * 60), "sec"]; if (m < 60) return [Math.round(m), "min"]; return [(m / 60).toFixed(m < 600 ? 1 : 0), "h"]; }
const hhmm = (ts) => new Date(ts).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
function dayKey(ts) {
  const d = new Date(ts), t = new Date(); t.setHours(0, 0, 0, 0);
  const x = new Date(d); x.setHours(0, 0, 0, 0);
  const diff = Math.round((t - x) / 86400000);
  return diff === 0 ? "Today" : diff === 1 ? "Yesterday" : "Earlier";
}
const appName = (exe) => (exe || "").replace(/\.exe$/i, "") || "Unknown app";
const iconCache = {};
async function appIcon(path, exe) {
  const letter = esc((appName(exe)[0] || "?").toUpperCase());
  if (!path) return `<span class="app-ic" aria-hidden="true">${letter}</span>`;
  if (!(path in iconCache)) iconCache[path] = api("icon", { path }).catch(() => "");
  const url = await iconCache[path];
  return url ? `<span class="app-ic"><img src="${url}" alt=""></span>` : `<span class="app-ic" aria-hidden="true">${letter}</span>`;
}
function sw(id, checked, label = "") { return `<label class="switch" title="${esc(label)}"><input type="checkbox" id="${id}" ${checked ? "checked" : ""} aria-label="${esc(label)}"><i></i></label>`; }
function seg(id, value, opts) { return `<div class="seg" id="${id}" role="radiogroup">${opts.map(([v, l]) => `<button role="radio" aria-checked="${v === value}" class="${v === value ? "on" : ""}" data-v="${esc(v)}">${esc(l)}</button>`).join("")}</div>`; }
function bindSeg(id, fn) { $$(`#${id} button`).forEach((b) => (b.onclick = () => { $$(`#${id} button`).forEach((x) => { x.classList.toggle("on", x === b); x.setAttribute("aria-checked", x === b); }); fn(b.dataset.v); })); }

async function save(mut, quiet = false) {
  const next = structuredClone(S.settings);
  mut(next);
  try {
    S = await api("settings_set", { settings: next });
    applyTheme(); renderChrome();
    if (!quiet) toast("Saved");
    return true;
  } catch (e) { toast(String(e)); return false; }
}

function applyTheme() {
  const t = S.settings.theme;
  const dark = t === "system" ? matchMedia("(prefers-color-scheme: dark)").matches : t !== "light";
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  $("#theme").innerHTML = icon(dark ? "sun" : "moon", 17);
}

function renderChrome() {
  $("#ver").textContent = "v" + S.version;
  $("#nav").innerHTML = PAGES.map(([id, label, ic]) => `<button class="nav ${id === page ? "on" : ""}" data-p="${id}" ${id === page ? 'aria-current="page"' : ""}>${icon(ic, 17)}<span>${label}</span></button>`).join("");
  $$("#nav .nav").forEach((b) => (b.onclick = () => go(b.dataset.p)));
  const h = S.settings.hotkeys;
  $("#hint").innerHTML = `Hold ${keyLabel(h.dictate)} and speak. Double-tap for hands-free. <br><b>Esc</b> cancels.`;
}

function go(p) {
  stopMicTest();
  page = p;
  renderChrome();
  $("#scroll").scrollTop = 0;
  (VIEWS[p] || VIEWS.home)();
}

// ---------- macOS permissions ----------
// Without Accessibility macOS gives Voxly no keys and no paste, so ask before anything else.
function permRows(short) {
  const p = S.perms;
  if (!p || (p.accessibility && (short || p.screen))) return "";
  const row = (k, ok, t, d) => (ok ? "" : `<div class="settings-row"><div class="grow"><div class="t">${t}</div><div class="d">${d}</div></div><div class="ctl"><button class="btn ${k === "accessibility" ? "primary" : ""}" data-perm="${k}">Open System Settings</button></div></div>`);
  return `<div class="section" style="margin:0 0 28px"><header><h2>Permissions</h2></header><div class="list">
    ${row("accessibility", p.accessibility, "Accessibility", "Voxly needs it to notice your shortcut and to paste text. Turn on Voxly in the list; it starts working at once.")}
    ${short ? "" : row("screen", p.screen, "Screen Recording", "Optional. The agent uses it for screenshots and the color picker for the pixel you click.")}</div></div>`;
}
let permTimer = null;
function bindPerms() {
  const list = $$("[data-perm]");
  list.forEach((b) => (b.onclick = () => api("permission", { kind: b.dataset.perm })));
  clearInterval(permTimer);
  if (!list.length) return;
  permTimer = setInterval(async () => {
    const was = JSON.stringify(S.perms), next = await api("state");
    if (JSON.stringify(next.perms) === was) return;
    S = next;
    if ($("#otry")) return onboarding(2);
    if (!$("#layer").innerHTML && (page === "home" || page === "settings")) go(page);
  }, 2000);
}

// ---------- updates ----------
async function showUpdate(u) {
  if (!$("#updbox")) return;
  u = u || (await api("update_status"));
  const box = $("#updbox");
  if (!box) return;
  if (!u || !u.enabled) { box.innerHTML = ""; return; }
  const text = { idle: "Voxly checks for new versions by itself.", checking: "Checking…", latest: "You have the latest version.", downloading: `Downloading ${u.version}…`, ready: `Version ${u.version} is ready. It installs when you quit Voxly or step away for ten minutes.`, error: "The update did not work. Voxly will try again later." }[u.state];
  box.innerHTML = `<header><h2>Updates</h2></header><div class="list"><div class="settings-row"><div class="grow"><div class="t">Version ${esc(u.current)}</div><div class="d">${esc(text)}</div></div><div class="ctl"><button class="btn sm ${u.state === "ready" ? "primary" : ""}" id="updgo" ${["checking", "downloading"].includes(u.state) ? "disabled" : ""}>${u.state === "ready" ? "Restart to update" : "Check now"}</button></div></div></div>`;
  $("#updgo").onclick = () => api(u.state === "ready" ? "update_install" : "update_check").catch((e) => toast(String(e)));
}

// ---------- Home ----------
async function viewHome() {
  const h = await api("home");
  const hr = new Date().getHours();
  const hello = hr < 5 ? "Good night" : hr < 12 ? "Good morning" : hr < 18 ? "Good afternoon" : "Good evening";
  const [sv, su] = fmtMin(h.saved_min);
  const max = Math.max(1, ...h.days.map((d) => d.w));
  const today = h.days.length - 1;
  const strip = h.days.map((d, i) => `<i class="${d.w ? "has" : ""} ${i === today ? "today" : ""}" style="height:${d.w ? Math.max(8, (d.w / max) * 100) : 5}%" title="${d.d}: ${d.w} words"></i>`).join("");
  const fmtDay = (s) => new Date(s + "T12:00:00").toLocaleDateString("en-GB", { day: "numeric", month: "short" });
  const hk = S.settings.hotkeys;
  const tries = ["Open Telegram, find Anna and write that I'm running late — don't send", "Open the release notes and close the other tabs", "Find the invoice PDF from last week", "Scroll down", "Remind me to call the dentist at 15:00"];
  $("#page").innerHTML = `${permRows(true)}
    <div class="hero">
      <div class="hero-top"><div class="grow"><h1>${hello}</h1><p>Hold ${keyLabel(hk.dictate)} to dictate anywhere${hk.agent ? ` · hold ${keyLabel(hk.agent)} and tell Voxly what to do` : ""}.</p></div></div>
      <div class="ask"><span class="ask-ic">${icon("sparkles", 18)}</span><input id="hask" placeholder="Ask Voxly to do something on your ${PC}…" aria-label="Task for Voxly"><button class="btn primary" id="hrun">Run <kbd>↵</kbd></button></div>
      <div class="tries">${tries.map((t) => `<button class="try" data-t="${esc(t)}">${esc(t)}</button>`).join("")}</div>
    </div>
    <div class="kpis">
      <div class="kpi"><div class="label">${icon("type", 15)}Words dictated</div><div class="num">${n0(h.words)}</div><div class="foot">${n0(h.dictations)} dictations</div></div>
      <div class="kpi"><div class="label">${icon("clock", 15)}Time saved</div><div class="num">${sv}<small>${su}</small></div><div class="foot">vs. typing at 40 wpm</div></div>
      <div class="kpi"><div class="label">${icon("gauge", 15)}Speaking speed</div><div class="num">${h.wpm ? n0(h.wpm) : "—"}<small>wpm</small></div><div class="foot">${h.faster ? h.faster.toFixed(1) + "× faster than typing" : "Dictate to see your speed"}</div></div>
      <div class="kpi"><div class="label">${icon("flame", 15)}Day streak</div><div class="num">${h.streak}<small>${h.streak === 1 ? "day" : "days"}</small></div><div class="foot">${h.streak ? "Keep it going tomorrow" : "Dictate today to start one"}</div></div>
    </div>
    <div class="section"><header><h2>Last 14 days</h2><span class="faint mono" style="font-size:12px">${n0(h.days.reduce((a, d) => a + d.w, 0))} words</span></header>
      <div class="card" style="padding:18px 18px 14px"><div class="strip">${strip}</div>
      <div class="strip-axis"><span>${fmtDay(h.days[0].d)}</span><span>Today</span></div></div></div>
    <div class="section"><header><h2>Recent</h2><button class="btn sm" id="all">View all</button></header>
      <div class="list feed" id="feed">${h.recent.length ? "" : `<div class="empty"><b>Nothing here yet</b>Your dictations will show up here.</div>`}</div></div>`;
  $("#all").onclick = () => go("history");
  bindPerms();
  const runAsk = async () => { const p = $("#hask").value.trim(); if (!p) return $("#hask").focus(); try { await api("agent_run", { prompt: p }); $("#hask").value = ""; } catch (e) { toast(String(e)); } };
  $("#hrun").onclick = runAsk;
  $("#hask").onkeydown = (e) => e.key === "Enter" && runAsk();
  document.querySelectorAll(".try").forEach((b) => (b.onclick = () => { $("#hask").value = b.dataset.t; $("#hask").focus(); }));
  const KINDS = { agent: ["Agent", "bot"], command: ["Edit", "pencil"], snippet: ["Snippet", "text-cursor-input"] };
  const rows = await Promise.all(h.recent.map(async (i) => `<div class="row">${await appIcon(i.app_path, i.app)}<div class="grow"><div class="text">${esc(i.kind === "agent" && i.raw ? i.raw : i.text)}</div><div class="d">${esc(appName(i.app))}${KINDS[i.kind] ? ` <span class="kind">${icon(KINDS[i.kind][1], 11)}${KINDS[i.kind][0]}</span>` : ""}</div></div><span class="time">${dayKey(i.ts) === "Today" ? hhmm(i.ts) : new Date(i.ts).toLocaleDateString("en-GB", { day: "numeric", month: "short" })}</span></div>`));
  if (h.recent.length) $("#feed").innerHTML = rows.join("");
}

// ---------- History ----------
let histQ = "", histKind = "";
async function viewHistory() {
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>History</h1><p>Stored only on this ${PC}.${S.settings.retention_days ? ` Kept for ${S.settings.retention_days} days.` : ""}</p></div><button class="btn sm danger" id="clear">Clear all</button></div>
    <div class="toolbar"><div class="search">${icon("search", 16)}<input class="input" id="q" placeholder="Search history" value="${esc(histQ)}" aria-label="Search history"></div>
    ${seg("kind", histKind, [["", "All"], ["dictation", "Dictation"], ["command", "Edit"], ["snippet", "Snippets"], ["agent", "Agent"]])}</div>
    <div id="hist" class="hist"></div>`;
  let t = 0;
  $("#q").oninput = (e) => { histQ = e.target.value; clearTimeout(t); t = setTimeout(fillHistory, 120); };
  bindSeg("kind", (v) => { histKind = v; fillHistory(); });
  $("#clear").onclick = () => confirmBox("Clear all history?", `Every dictation stored on this ${PC} is deleted. This can't be undone.`, "Clear history", async () => { await api("history_clear"); fillHistory(); toast("History cleared"); });
  if (!S.settings.store_history) $("#hist").innerHTML = `<div class="note"><b>History is off.</b> Turn on “Store history” in Settings → Privacy to keep your dictations here.</div>`;
  else fillHistory();
}
async function fillHistory() {
  const items = await api("history", { q: histQ, kind: histKind, limit: 500 });
  const box = $("#hist");
  if (!box) return;
  if (!items.length) { box.innerHTML = `<div class="list"><div class="empty"><b>${histQ ? "No matches" : "No history yet"}</b>${histQ ? "Try another word." : "Hold Right Alt and speak — the text appears here."}</div></div>`; return; }
  const groups = {};
  for (const i of items) (groups[dayKey(i.ts)] ||= []).push(i);
  const KIND = { command: "edit", snippet: "snippet", agent: "agent" };
  let html = "";
  for (const g of ["Today", "Yesterday", "Earlier"]) {
    if (!groups[g]) continue;
    const rows = await Promise.all(groups[g].map(async (i) => `
      <div class="row" data-id="${i.id}">${await appIcon(i.app_path, i.app)}
        <div class="grow"><div class="text">${i.status === "ok" ? esc(i.text) : `<span class="faint">${esc(i.raw || "No text")}</span>`}</div>
          <div class="meta"><span>${esc(appName(i.app))}</span><span>·</span><span>${g === "Earlier" ? new Date(i.ts).toLocaleDateString("en-GB", { day: "numeric", month: "short" }) + " " : ""}${hhmm(i.ts)}</span>
          ${i.words ? `<span>·</span><span>${i.words} words</span>` : ""}${i.latency_ms ? `<span>·</span><span class="mono">${(i.latency_ms / 1000).toFixed(2)} s</span>` : ""}
          ${KIND[i.kind] ? `<span class="tag">${KIND[i.kind]}</span>` : ""}${i.status !== "ok" ? `<span class="err">${esc(i.error)}</span>` : ""}</div></div>
        <div class="actions">${i.status === "ok" ? `<button class="icon-btn" data-a="copy" title="Copy">${icon("copy", 16)}</button><button class="icon-btn" data-a="paste" title="Paste again">${icon("clipboard-paste", 16)}</button>` : ""}<button class="icon-btn" data-a="del" title="Delete">${icon("trash-2", 16)}</button></div>
      </div>`));
    html += `<div class="group-title">${g}</div><div class="list">${rows.join("")}</div>`;
  }
  box.innerHTML = html;
  $$("[data-a]", box).forEach((b) => (b.onclick = async () => {
    const id = Number(b.closest(".row").dataset.id);
    if (b.dataset.a === "copy") { await api("history_copy", { id }); toast("Copied"); }
    if (b.dataset.a === "paste") { await api("history_paste", { id }); }
    if (b.dataset.a === "del") { await api("history_delete", { id }); b.closest(".row").remove(); }
  }));
}

// ---------- Formatting (styles) ----------
const STYLE_IC = { default: "app-window", code: "square-terminal", chat: "message-circle", email: "mail", notes: "notebook-pen" };
async function viewFormatting(editId) {
  const st = S.settings;
  if (editId) return editStyle(editId);
  const last = (await api("history", { q: "", kind: "dictation", limit: 30 })).find((i) => i.raw && i.text && i.raw !== i.text);
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>Formatting</h1><p>Voxly cleans up what you say and matches the style of the app you're in.</p></div></div>
    <div class="list"><div class="settings-row"><div class="grow"><div class="t">AI polish</div><div class="d">Removes filler words and fixes punctuation after recognition. Off: Voxly pastes what Whisper heard, lightly tidied.</div></div><div class="ctl">${sw("polish", st.polish, "AI polish")}</div></div></div>
    ${last ? `<div class="section"><header><h2>Raw vs polished</h2><span class="faint" style="font-size:12px">${esc(appName(last.app))} · ${hhmm(last.ts)}</span></header>
      <div class="compare"><div class="card"><div class="label">What you said</div>${esc(last.raw)}</div><div class="card"><div class="label">What Voxly pasted</div>${esc(last.text)}</div></div></div>` : ""}
    <div class="section"><header><h2>Styles</h2><span class="faint" style="font-size:12px">Picked by app or website</span></header>
      <div class="style-grid">${st.styles.map((s) => `
        <button class="card style-card" data-id="${esc(s.id)}">
          <header>${icon(STYLE_IC[s.id] || "type", 18)}<span class="grow">${esc(s.name)}</span>${s.id === "default" ? `<span class="tag">fallback</span>` : `<span class="tag">${s.enabled ? (s.polish ? "on" : "raw") : "off"}</span>`}</header>
          <div class="apps">${s.id === "default" ? "Every app without its own style" : esc([...s.apps.map(appName), ...s.sites].join(", ") || "No apps yet")}</div>
          <div class="prompt">${esc(s.prompt)}</div>
        </button>`).join("")}</div></div>`;
  $("#polish").onchange = (e) => save((s) => (s.polish = e.target.checked));
  $$(".style-card").forEach((c) => (c.onclick = () => editStyle(c.dataset.id)));
}
function editStyle(id) {
  const s = S.settings.styles.find((x) => x.id === id);
  if (!s) return viewFormatting();
  const draft = structuredClone(s);
  const chips = (arr, key) => arr.map((a, i) => `<span class="chip">${esc(key === "apps" ? a : a)}<span class="x" data-k="${key}" data-i="${i}" role="button" aria-label="Remove ${esc(a)}">${icon("x", 13)}</span></span>`).join("");
  const draw = () => {
    $("#page").innerHTML = `
      <button class="back" id="back">${icon("arrow-left", 15)} Formatting</button>
      <div class="page-head"><div class="grow"><h1>${esc(draft.name)}</h1><p>${draft.id === "default" ? "Used for every app that has no style of its own." : "Used when one of these apps or sites is in front."}</p></div>
        <button class="btn primary" id="savest">Save</button></div>
      <div class="list">
        ${draft.id === "default" ? "" : `<div class="settings-row"><div class="grow"><div class="t">Use this style</div><div class="d">Off: these apps fall back to “All apps”.</div></div><div class="ctl">${sw("en", draft.enabled, "Enabled")}</div></div>`}
        <div class="settings-row"><div class="grow"><div class="t">AI polish</div><div class="d">Off: paste the raw transcript in these apps.</div></div><div class="ctl">${sw("pol", draft.polish, "AI polish")}</div></div>
      </div>
      <div class="field"><label for="prompt">Instructions for the AI</label><textarea class="input" id="prompt" rows="5">${esc(draft.prompt)}</textarea></div>
      ${draft.id === "default" ? "" : `
      <div class="field"><label>Apps (process name)</label><div class="chips">${chips(draft.apps, "apps")}</div>
        <div style="display:flex;gap:8px;margin-top:4px"><input class="input" id="newapp" placeholder="e.g. ${MAC ? "Telegram" : "Telegram.exe"}" style="max-width:280px"><button class="btn sm" id="addapp">${icon("plus", 14)} Add</button></div></div>
      <div class="field"><label>Websites (word in the browser tab title)</label><div class="chips">${chips(draft.sites, "sites")}</div>
        <div style="display:flex;gap:8px;margin-top:4px"><input class="input" id="newsite" placeholder="e.g. Gmail" style="max-width:280px"><button class="btn sm" id="addsite">${icon("plus", 14)} Add</button></div></div>`}`;
    $("#back").onclick = () => viewFormatting();
    $("#prompt").oninput = (e) => (draft.prompt = e.target.value);
    $("#pol").onchange = (e) => (draft.polish = e.target.checked);
    if ($("#en")) $("#en").onchange = (e) => (draft.enabled = e.target.checked);
    $$(".chip .x").forEach((x) => (x.onclick = () => { draft[x.dataset.k].splice(Number(x.dataset.i), 1); draw(); }));
    const add = (inp, key, fix) => { const v = $(inp).value.trim(); if (!v) return; const val = fix(v); if (!draft[key].some((a) => a.toLowerCase() === val.toLowerCase())) draft[key].push(val); draw(); };
    if ($("#addapp")) {
      $("#addapp").onclick = () => add("#newapp", "apps", (v) => (/\.exe$/i.test(v) ? v : v + ".exe"));
      $("#addsite").onclick = () => add("#newsite", "sites", (v) => v);
      $("#newapp").onkeydown = (e) => e.key === "Enter" && $("#addapp").click();
      $("#newsite").onkeydown = (e) => e.key === "Enter" && $("#addsite").click();
    }
    $("#savest").onclick = () => save((st) => { const i = st.styles.findIndex((x) => x.id === draft.id); st.styles[i] = draft; });
  };
  draw();
}

// ---------- Dictionary ----------
async function viewDictionary() {
  const d = S.settings.dictionary;
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>Dictionary</h1><p>Names and terms Voxly should spell right. They are sent to Whisper as hints. Add “heard as” to replace a wrong spelling every time.</p></div></div>
    <div class="add-row"><input class="input" id="term" placeholder="Correct spelling, e.g. Kubernetes" aria-label="Term"><input class="input" id="from" placeholder="Heard as (optional), e.g. кубернетис" aria-label="Heard as"><button class="btn primary" id="add">${icon("plus", 15)} Add</button></div>
    <div class="toolbar"><div class="search">${icon("search", 16)}<input class="input" id="dq" placeholder="Search ${d.length} words" aria-label="Search dictionary"></div></div>
    <div class="list" id="dl"></div>`;
  const fill = () => {
    const q = $("#dq").value.toLowerCase();
    const list = S.settings.dictionary.map((x, i) => [x, i]).filter(([x]) => !q || x.term.toLowerCase().includes(q) || x.from.toLowerCase().includes(q)).reverse();
    $("#dl").innerHTML = list.length ? list.map(([x, i]) => `<div class="row" style="min-height:52px"><div class="grow"><span class="t">${esc(x.term)}</span>${x.from ? ` <span class="arrow">← ${esc(x.from)}</span>` : ""}</div><button class="icon-btn" data-i="${i}" title="Remove">${icon("trash-2", 16)}</button></div>`).join("") : `<div class="empty"><b>${q ? "No matches" : "No words yet"}</b>Add a name or term above.</div>`;
    $$("#dl [data-i]").forEach((b) => (b.onclick = () => save((s) => s.dictionary.splice(Number(b.dataset.i), 1), true).then(fill)));
  };
  $("#dq").oninput = fill;
  const add = async () => {
    const term = $("#term").value.trim(), from = $("#from").value.trim();
    if (!term) return $("#term").focus();
    if (await save((s) => { s.dictionary = s.dictionary.filter((x) => x.term.toLowerCase() !== term.toLowerCase() || x.from !== from); s.dictionary.push({ term, from }); }, true)) { $("#term").value = $("#from").value = ""; toast("Added"); fill(); }
  };
  $("#add").onclick = add;
  $("#term").onkeydown = $("#from").onkeydown = (e) => e.key === "Enter" && add();
  fill();
}

// ---------- Snippets ----------
async function viewSnippets() {
  const st = S.settings;
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>Snippets</h1><p>Say the trigger phrase — or type it and press the marker key — and Voxly pastes the full text.</p></div></div>
    <div class="list"><div class="settings-row"><div class="grow"><div class="t">Typed trigger key</div><div class="d">Type a one-word trigger, then press this key to expand it. Whole words only.</div></div>
      <div class="ctl">${seg("marker", st.snippet_marker, [["", "Off"], ["tab", "Tab"], ["space", "Space"], ["rshift", "Right Shift"]])}</div></div></div>
    <div class="section"><div class="add-row snip"><input class="input" id="trg" placeholder="Trigger, e.g. my email" aria-label="Trigger"><input class="input" id="txt" placeholder="Text to paste — {clipboard} {date} {time} work here" aria-label="Snippet text"><button class="btn primary" id="add">${icon("plus", 15)} Add</button></div>
      <div class="chips" style="margin:-6px 0 16px">${["{clipboard}", "{date}", "{time}", "{datetime}"].map((v) => `<button class="chip" data-v="${v}">${v}</button>`).join("")}</div>
      <div class="list" id="sl"></div></div>`;
  bindSeg("marker", (v) => save((s) => (s.snippet_marker = v)));
  $$(".chip[data-v]").forEach((c) => (c.onclick = () => { const i = $("#txt"); i.value += c.dataset.v; i.focus(); }));
  const fill = () => {
    const l = S.settings.snippets;
    $("#sl").innerHTML = l.length ? l.map((x, i) => `<div class="row"><div style="width:200px;flex:none"><span class="key">${esc(x.trigger)}</span></div><div class="grow muted" style="white-space:pre-wrap;overflow:hidden;text-overflow:ellipsis;max-height:44px">${esc(x.text)}</div><button class="icon-btn" data-i="${i}" title="Remove">${icon("trash-2", 16)}</button></div>`).join("") : `<div class="empty"><b>No snippets yet</b>Try “my address”, “sign off” or “meeting link”.</div>`;
    $$("#sl [data-i]").forEach((b) => (b.onclick = () => save((s) => s.snippets.splice(Number(b.dataset.i), 1), true).then(fill)));
  };
  const add = async () => {
    const trigger = $("#trg").value.trim(), text = $("#txt").value;
    if (!trigger || !text.trim()) return (trigger ? $("#txt") : $("#trg")).focus();
    if (await save((s) => { s.snippets = s.snippets.filter((x) => x.trigger.toLowerCase() !== trigger.toLowerCase()); s.snippets.push({ trigger, text }); }, true)) { $("#trg").value = $("#txt").value = ""; toast("Snippet added"); fill(); }
  };
  $("#add").onclick = add;
  $("#trg").onkeydown = (e) => e.key === "Enter" && $("#txt").focus();
  $("#txt").onkeydown = (e) => e.key === "Enter" && add();
  fill();
}

// ---------- Agent / Extensions (stage 3–4 fill these) ----------
function viewAgent() {
  if (window.AgentView) return window.AgentView();
  $("#page").innerHTML = `<div class="page-head"><div class="grow"><h1>Agent</h1><p>Ask Voxly to do things on your PC by voice.</p></div></div><div class="note"><b>Coming next.</b> Agent mode is not enabled in this build yet.</div>`;
}
function viewExtensions() {
  if (window.ExtView) return window.ExtView();
  $("#page").innerHTML = `<div class="page-head"><div class="grow"><h1>Extensions</h1><p>Small tools you can call by shortcut or by voice.</p></div></div><div class="note"><b>Coming next.</b> Extensions are not enabled in this build yet.</div>`;
}

// ---------- Settings ----------
const HOTKEYS = [
  ["dictate", "Dictate", "Hold to talk. Double-tap to keep listening hands-free.", false],
  ["handsfree", "Hands-free", "Starts listening without holding a key. Press the dictate key or Enter to finish.", true],
  ["command", "Edit with voice", "Select text, hold and say what to change. Nothing selected: ask a question.", true],
  ["agent", "Agent", `Hold and ask Voxly to do something on your ${PC}.`, true],
  ["paste_last", "Paste last dictation", "Pastes your last result again.", true],
  ["tasks", "Task panel", "Shows or hides the agent's task panel.", true],
];
let capturing = null;
async function viewSettings() {
  const st = S.settings;
  const langs = [["ru", "Russian"], ["de", "German"], ["en", "English"], ["uk", "Ukrainian"], ["pl", "Polish"], ["fr", "French"], ["es", "Spanish"], ["it", "Italian"], ["tr", "Turkish"]];
  const opt = (v, l, cur) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${esc(l)}</option>`;
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>Settings</h1></div></div>
    ${permRows()}
    <div class="section" style="margin-top:0"><header><h2>Shortcuts</h2></header><div class="list">
      ${HOTKEYS.map(([k, t, d, clear]) => `<div class="settings-row"><div class="grow"><div class="t">${t}</div><div class="d">${d}</div></div><div class="ctl"><button class="btn capture" data-hk="${k}">${st.hotkeys[k] ? keyLabel(st.hotkeys[k]) : `<span class="faint">Not set</span>`}</button>${clear && st.hotkeys[k] ? `<button class="icon-btn" data-clr="${k}" title="Remove shortcut">${icon("x", 15)}</button>` : ""}</div></div>`).join("")}
      <div class="settings-row"><div class="grow"><div class="t">Tap to keep listening</div><div class="d">How a short press of the dictate key starts hands-free mode.</div></div><div class="ctl">${seg("trig", st.toggle_trigger, [["double", "Double-tap"], ["single", "Single tap"]])}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Enter finishes hands-free</div><div class="d">While Voxly listens hands-free, Enter stops and pastes.</div></div><div class="ctl">${sw("enter", st.enter_stops, "Enter finishes hands-free")}</div></div>
    </div></div>
    <div class="section"><header><h2>Microphone</h2></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">Input device</div><div class="d"><div class="meter" style="max-width:260px;margin-top:8px"><i id="lvl"></i></div></div></div><div class="ctl"><select class="input" id="mic">${opt("", "System default", st.microphone)}${S.mics.map((m) => opt(m, m, st.microphone)).join("")}</select><button class="btn sm" id="mtest">Test</button></div></div>
    </div></div>
    <div class="section"><header><h2>Language</h2></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">Languages you speak</div><div class="d">Voxly detects which one you use, even mixed. Others are corrected to the nearest.</div></div></div>
      <div style="padding:0 20px 16px"><div class="chips" id="langs">${langs.map(([c, l]) => `<button class="chip ${st.languages.includes(c) ? "on" : ""}" data-c="${c}" aria-pressed="${st.languages.includes(c)}">${l}</button>`).join("")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Lock language</div><div class="d">Always recognise one language. Useful for very short phrases.</div></div><div class="ctl"><select class="input" id="lock">${opt("", "Auto-detect", st.language_lock)}${langs.map(([c, l]) => opt(c, l, st.language_lock)).join("")}</select></div></div>
    </div></div>
    <div class="section"><header><h2>Models</h2></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">Speech recognition</div><div class="d">Falls back to the other Whisper model when Groq rate-limits.</div></div><div class="ctl"><select class="input" id="stt">${opt("whisper-large-v3", "Whisper large v3 — accurate", st.stt_model)}${opt("whisper-large-v3-turbo", "Whisper large v3 turbo — fast", st.stt_model)}</select></div></div>
      <div class="settings-row"><div class="grow"><div class="t">Polish</div><div class="d">Cleans up dictation. Small models are faster.</div></div><div class="ctl"><select class="input" id="llm">${["openai/gpt-oss-20b", "openai/gpt-oss-120b", "qwen/qwen3.8-27b"].map((m) => opt(m, m, st.llm_model)).join("")}</select></div></div>
      <div class="settings-row"><div class="grow"><div class="t">Edit and answers</div><div class="d">Used by “Edit with voice”.</div></div><div class="ctl"><select class="input" id="edm">${["openai/gpt-oss-120b", "openai/gpt-oss-20b", "qwen/qwen3.8-27b"].map((m) => opt(m, m, st.edit_model)).join("")}</select></div></div>
    </div></div>
    <div class="section"><header><h2>App</h2></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">Launch at startup</div></div><div class="ctl">${sw("auto", st.autostart, "Launch at startup")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Sounds</div><div class="d">Short tones when listening starts and stops.</div></div><div class="ctl">${sw("snd", st.sounds, "Sounds")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Show idle pill</div><div class="d">A faint line at the bottom of the screen while Voxly waits. Hidden in full-screen apps.</div></div><div class="ctl">${sw("idle", st.pill_idle, "Show idle pill")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Pill position</div></div><div class="ctl">${seg("pos", st.pill_position, [["bottom", "Bottom"], ["raised", "Raised"], ["high", "Higher"]])}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Theme</div></div><div class="ctl">${seg("thm", st.theme, [["dark", "Dark"], ["light", "Light"], ["system", "System"]])}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Keep dictation in clipboard</div><div class="d">Off: Voxly restores what you had copied after pasting.</div></div><div class="ctl">${sw("keep", st.keep_clipboard, "Keep dictation in clipboard")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Paste where I started</div><div class="d">If you switch windows while talking, the text goes back to the window you started in.</div></div><div class="ctl">${sw("start", st.paste_to_start, "Paste where I started")}</div></div>
    </div></div>
    <div class="section"><header><h2>Privacy</h2></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">Store history</div><div class="d">Saved only on this ${PC}. Off deletes the stored history.</div></div><div class="ctl">${sw("hist", st.store_history, "Store history")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Keep audio recordings</div><div class="d">Off by default. Audio is sent to Groq for recognition and not kept.</div></div><div class="ctl">${sw("aud", st.store_audio, "Keep audio recordings")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Delete history after</div></div><div class="ctl"><select class="input" id="ret">${[[0, "Never"], [1, "1 day"], [7, "7 days"], [30, "30 days"], [90, "90 days"]].map(([v, l]) => `<option value="${v}" ${v === st.retention_days ? "selected" : ""}>${l}</option>`).join("")}</select></div></div>
    </div></div>
    <div class="section"><header><h2>Groq API key</h2></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">${S.has_key ? "Key saved" : "No key"}</div><div class="d">${S.has_key ? `Stored in ${VAULT}. Voxly never shows it. Dictation, editing and polishing use Groq; the agent's own provider and key are on the Agent page.` : "Voxly needs a free Groq key for speech recognition, editing and polishing. The agent's own provider is on the Agent page."}</div></div>
        <div class="ctl"><button class="btn sm" id="getkey">${icon("external-link", 14)} Get a key</button>${S.has_key ? `<button class="btn sm danger" id="rmkey">Remove</button>` : ""}</div></div>
      <div class="settings-row"><div class="grow"><input class="input" id="newkey" type="password" autocomplete="off" spellcheck="false" placeholder="${S.has_key ? "Paste a new key to replace it" : "gsk_…"}" aria-label="Groq API key"><div class="err-text" id="keyerr"></div></div><div class="ctl" style="align-self:flex-start"><button class="btn primary" id="setkey">Save key</button></div></div>
    </div></div>
    <div class="section" id="updbox"></div>
    <p class="faint" style="font-size:12px;margin-top:28px">Voxly ${esc(S.version)} · Network: Groq only, plus what you turn on.</p>`;

  bindPerms();
  showUpdate();
  $$("[data-hk]").forEach((b) => (b.onclick = () => startCapture(b)));
  $$("[data-clr]").forEach((b) => (b.onclick = () => save((s) => (s.hotkeys[b.dataset.clr] = "")).then(viewSettings)));
  bindSeg("trig", (v) => save((s) => (s.toggle_trigger = v)));
  $("#enter").onchange = (e) => save((s) => (s.enter_stops = e.target.checked));
  $("#mic").onchange = (e) => save((s) => (s.microphone = e.target.value));
  $("#mtest").onclick = () => (micTimer ? stopMicTest() : startMicTest($("#mic").value, $("#lvl"), $("#mtest")));
  $$("#langs .chip").forEach((c) => (c.onclick = () => {
    const code = c.dataset.c, has = S.settings.languages.includes(code);
    if (has && S.settings.languages.length === 1) return toast("Keep at least one language");
    save((s) => (s.languages = has ? s.languages.filter((x) => x !== code) : [...s.languages, code])).then(() => { c.classList.toggle("on", !has); c.setAttribute("aria-pressed", !has); });
  }));
  $("#lock").onchange = (e) => save((s) => (s.language_lock = e.target.value));
  $("#stt").onchange = (e) => save((s) => (s.stt_model = e.target.value));
  $("#llm").onchange = (e) => save((s) => (s.llm_model = e.target.value));
  $("#edm").onchange = (e) => save((s) => (s.edit_model = e.target.value));
  $("#auto").onchange = (e) => save((s) => (s.autostart = e.target.checked));
  $("#snd").onchange = (e) => save((s) => (s.sounds = e.target.checked));
  $("#idle").onchange = (e) => save((s) => (s.pill_idle = e.target.checked));
  bindSeg("pos", (v) => save((s) => (s.pill_position = v)));
  bindSeg("thm", (v) => save((s) => (s.theme = v)));
  $("#keep").onchange = (e) => save((s) => (s.keep_clipboard = e.target.checked));
  $("#start").onchange = (e) => save((s) => (s.paste_to_start = e.target.checked));
  $("#hist").onchange = (e) => {
    if (!e.target.checked) { e.target.checked = true; return confirmBox("Turn off history?", `Voxly stops saving dictations and deletes the history stored on this ${PC}.`, "Turn off", () => save((s) => (s.store_history = false)).then(viewSettings)); }
    save((s) => (s.store_history = true));
  };
  $("#aud").onchange = (e) => save((s) => (s.store_audio = e.target.checked));
  $("#ret").onchange = (e) => save((s) => (s.retention_days = Number(e.target.value)));
  $("#getkey").onclick = () => api("open_url", { url: "https://console.groq.com/keys" });
  if ($("#rmkey")) $("#rmkey").onclick = () => confirmBox("Remove the Groq key?", "Voxly stops working until you add a key again.", "Remove key", async () => { await api("key_clear"); S = await api("state"); viewSettings(); });
  $("#setkey").onclick = async () => {
    const k = $("#newkey").value.trim();
    $("#keyerr").textContent = "";
    $("#setkey").disabled = true; $("#setkey").textContent = "Checking…";
    try { await api("key_set", { key: k }); $("#newkey").value = ""; S = await api("state"); toast("Key saved"); viewSettings(); }
    catch (e) { $("#keyerr").textContent = String(e); $("#setkey").disabled = false; $("#setkey").textContent = "Save key"; }
  };
}

function startCapture(btn) {
  if (capturing) return;
  capturing = btn.dataset.hk;
  btn.classList.add("wait"); btn.innerHTML = "Press keys…";
  api("capture_start");
}
on("hotkey-captured", async (name) => {
  const k = capturing; capturing = null;
  if (!k) return;
  if (name === "Esc" || !name) { viewSettings(); return; }
  if (name.startsWith("!unsafe:")) { toast(`“${name.slice(8)}” alone would fire while you type. Hold Ctrl, ${ALT} or ${WIN} with it.`); VIEWS[page] ? VIEWS[page]() : viewSettings(); return; }
  await save((s) => (s.hotkeys[k] = name));
  if (page === "settings" || page === "extensions") VIEWS[page]();
});

let micTimer = 0, micBtn = null;
async function startMicTest(device, bar, btn) {
  try { await api("mic_start", { device }); } catch (e) { return toast(String(e)); }
  micBtn = btn; if (btn) btn.textContent = "Stop";
  const t0 = Date.now();
  micTimer = setInterval(async () => {
    const v = await api("mic_level");
    if (bar) bar.style.width = Math.min(100, v * 260) + "%";
    if (Date.now() - t0 > 15000) stopMicTest();
  }, 60);
}
function stopMicTest() {
  if (!micTimer) return;
  clearInterval(micTimer); micTimer = 0;
  api("mic_stop");
  if (micBtn) micBtn.textContent = "Test";
  $$(".meter i").forEach((i) => (i.style.width = "0"));
}

// ---------- modal ----------
function confirmBox(title, text, ok, fn) {
  $("#layer").innerHTML = `<div class="scrim"><div class="modal" role="dialog" aria-modal="true" aria-labelledby="mt"><h3 id="mt">${esc(title)}</h3><p class="muted" style="margin:0">${esc(text)}</p>
    <div class="foot"><span></span><div style="display:flex;gap:8px"><button class="btn" id="mc">Cancel</button><button class="btn primary" id="mo">${esc(ok)}</button></div></div></div></div>`;
  const close = () => ($("#layer").innerHTML = "");
  $("#mc").onclick = close; $("#mo").onclick = () => { close(); fn(); };
  $("#mo").focus();
  $(".scrim").onkeydown = (e) => e.key === "Escape" && close();
}

// ---------- onboarding ----------
function onbArt(step) {
  const a = "#7CF0A6";
  const bars = (x, y, hs) => hs.map((h, i) => `<rect x="${x + i * 10}" y="${y + (32 - h) / 2}" width="5" height="${h}" rx="2.5" fill="${a}"/>`).join("");
  const svgs = [
    // key + voice
    `<svg width="320" height="96" viewBox="0 0 320 96" fill="none" aria-hidden="true"><rect x="34" y="30" width="150" height="36" rx="18" stroke="rgba(255,255,255,.26)" stroke-width="1.5"/><circle cx="56" cy="48" r="5" fill="${a}"/><circle cx="72" cy="48" r="5" fill="rgba(255,255,255,.22)"/><circle cx="88" cy="48" r="5" fill="rgba(255,255,255,.22)"/><circle cx="104" cy="48" r="5" fill="rgba(255,255,255,.22)"/><rect x="122" y="41" width="48" height="14" rx="7" fill="rgba(255,255,255,.14)"/>${bars(206, 48, [14, 26, 38, 22, 32, 16])}</svg>`,
    // microphone
    `<svg width="320" height="96" viewBox="0 0 320 96" fill="none" aria-hidden="true"><rect x="74" y="8" width="32" height="54" rx="16" fill="${a}"/><path d="M60 46c0 16.6 13.4 30 30 30s30-13.4 30-30" stroke="rgba(255,255,255,.3)" stroke-width="1.5" stroke-linecap="round"/><path d="M90 76v10M74 86h32" stroke="rgba(255,255,255,.3)" stroke-width="1.5" stroke-linecap="round"/><rect x="152" y="42" width="110" height="12" rx="6" fill="rgba(255,255,255,.08)"/><rect x="152" y="42" width="72" height="12" rx="6" fill="${a}"/><circle cx="288" cy="48" r="17" stroke="rgba(255,255,255,.2)" stroke-width="1.5"/><path d="M281 48l5 5 9-10" stroke="${a}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
    // try it: text field + pill
    `<svg width="320" height="96" viewBox="0 0 320 96" fill="none" aria-hidden="true"><rect x="34" y="14" width="252" height="44" rx="12" stroke="rgba(255,255,255,.2)" stroke-width="1.5"/><rect x="50" y="28" width="120" height="7" rx="3.5" fill="rgba(255,255,255,.3)"/><rect x="50" y="41" width="176" height="7" rx="3.5" fill="rgba(255,255,255,.14)"/><rect x="80" y="68" width="160" height="14" rx="7" fill="rgba(255,255,255,.07)"/>${bars(104, 75, [5, 9, 13, 8, 11, 6, 10, 6])}</svg>`,
    // shortcuts
    `<svg width="320" height="96" viewBox="0 0 320 96" fill="none" aria-hidden="true"><rect x="36" y="28" width="74" height="40" rx="10" stroke="rgba(255,255,255,.24)" stroke-width="1.5"/><rect x="124" y="28" width="106" height="40" rx="10" stroke="${a}" stroke-width="1.5" fill="rgba(124,240,166,.10)"/><rect x="244" y="28" width="42" height="40" rx="10" stroke="rgba(255,255,255,.24)" stroke-width="1.5"/><path d="M54 48h38M150 48h54M256 48h18" stroke="rgba(255,255,255,.4)" stroke-width="2" stroke-linecap="round"/><path d="M160 42l8 6-8 6" stroke="${a}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  ];
  return svgs[step] || "";
}
function onboarding(step = 0) {
  const steps = 4;
  const bar = `<div class="steps">${Array.from({ length: steps }, (_, i) => `<i class="${i <= step ? "on" : ""}"></i>`).join("")}</div>`;
  const h = S.settings.hotkeys;
  const bodies = [
    `<h3>Connect Groq</h3><p class="muted" style="margin:0 0 16px">Voxly turns speech into text with Groq. Create a free API key and paste it here. It is stored in ${VAULT}. The agent can use any provider later — in Agent → Settings.</p>
     <div style="display:flex;gap:8px"><input class="input" id="okey" type="password" autocomplete="off" spellcheck="false" placeholder="gsk_…" aria-label="Groq API key"><button class="btn" id="oget">${icon("external-link", 14)} Get a key</button></div><div class="err-text" id="oerr">${S.has_key ? '<span class="ok-text">A key is already saved. You can continue.</span>' : ""}</div>`,
    `<h3>Check your microphone</h3><p class="muted" style="margin:0 0 16px">Say something. The bar should move.</p>
     <select class="input" id="omic"><option value="">System default</option>${S.mics.map((m) => `<option ${m === S.settings.microphone ? "selected" : ""}>${esc(m)}</option>`).join("")}</select>
     <div class="meter" style="margin-top:16px"><i id="olvl"></i></div>`,
    `${permRows(true)}<h3>Try it</h3><p class="muted" style="margin:0 0 16px">Click into the box, hold ${keyLabel(h.dictate)} and say a sentence. Release to paste.</p>
     <textarea class="input" id="otry" rows="4" placeholder="Your words land here"></textarea><div class="ok-text" id="ook"></div>`,
    `<h3>You're set</h3><p class="muted" style="margin:0 0 16px">Voxly lives in the ${MAC ? "menu bar" : "tray"}. These keys work in every app:</p>
     <div class="list">${HOTKEYS.filter(([k]) => h[k]).map(([k, t, d]) => `<div class="row" style="min-height:52px"><div class="grow"><div class="t">${t}</div><div class="d">${d}</div></div>${keyLabel(h[k])}</div>`).join("")}</div>`,
  ];
  $("#layer").innerHTML = `<div class="scrim"><div class="modal onb" role="dialog" aria-modal="true">${bar}<div class="onb-art">${onbArt(step)}</div><div class="onb-step">${bodies[step]}</div>
    <div class="foot"><button class="btn" id="oback" ${step ? "" : "style='visibility:hidden'"}>Back</button><button class="btn primary" id="onext">${step === steps - 1 ? "Start using Voxly" : "Continue"}</button></div></div></div>`;
  stopMicTest();
  if (step === 0) $("#oget").onclick = () => api("open_url", { url: "https://console.groq.com/keys" });
  if (step === 1) { startMicTest($("#omic").value, $("#olvl"), null); $("#omic").onchange = (e) => { stopMicTest(); save((s) => (s.microphone = e.target.value), true); startMicTest(e.target.value, $("#olvl"), null); }; }
  bindPerms();
  if (step === 2) setTimeout(() => $("#otry").focus(), 50);
  $("#oback").onclick = () => onboarding(step - 1);
  $("#onext").onclick = async () => {
    if (step === 0) {
      const k = $("#okey").value.trim();
      if (k) {
        $("#onext").disabled = true; $("#onext").textContent = "Checking…";
        try { await api("key_set", { key: k }); S = await api("state"); } catch (e) { $("#oerr").textContent = String(e); $("#onext").disabled = false; $("#onext").textContent = "Continue"; return; }
      } else if (!S.has_key) { $("#oerr").textContent = "Paste your Groq key to continue."; return; }
    }
    if (step === steps - 1) { stopMicTest(); await api("onboarded"); S = await api("state"); $("#layer").innerHTML = ""; go("home"); return; }
    onboarding(step + 1);
  };
}
on("history-changed", () => {
  if ($("#ook")) $("#ook").textContent = "It works. Release, pause, and Voxly pastes — in any app.";
  if (page === "home" && !$("#layer").innerHTML) viewHome();
  if (page === "history") fillHistory();
});
on("update-status", showUpdate);
on("tasks-changed", () => page === "agent" && !$("#layer").innerHTML && viewAgent());
on("settings-changed", async () => { S = await api("state"); applyTheme(); renderChrome(); });
on("navigate", (p) => p && go(p));

const VIEWS = { home: viewHome, history: viewHistory, formatting: () => viewFormatting(), dictionary: viewDictionary, snippets: viewSnippets, agent: viewAgent, extensions: viewExtensions, settings: viewSettings };

// ---------- boot ----------
(async function boot() {
  S = await api("state");
  $("#w-min").innerHTML = icon("minus", 16); $("#w-max").innerHTML = icon("square", 13); $("#w-close").innerHTML = icon("x", 16);
  $("#w-min").onclick = () => api("win", { action: "min" });
  $("#w-max").onclick = () => api("win", { action: "max" });
  $("#w-close").onclick = () => api("win", { action: "close" });
  $("#theme").onclick = () => { const dark = document.documentElement.dataset.theme === "dark"; save((s) => (s.theme = dark ? "light" : "dark"), true); };
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => S.settings.theme === "system" && applyTheme());
  applyTheme();
  addEventListener("hashchange", () => { const p = location.hash.slice(1); if (VIEWS[p]) go(p); });
  const want = (location.hash || "").slice(1);
  go(VIEWS[want] ? want : "home");
  if (!S.settings.onboarded || !S.has_key) onboarding(0);
  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && /^[1-8]$/.test(e.key)) { e.preventDefault(); go(PAGES[Number(e.key) - 1][0]); }
  });
})();
