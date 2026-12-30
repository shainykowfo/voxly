// Voxly main window. Tauri: invoke("call", {cmd, args}); browser preview: mock.js.
const T = window.__TAURI__;
const api = (cmd, args = {}) => (T ? T.core.invoke("call", { cmd, args }) : window.MOCK(cmd, args));
const on = (ev, fn) => (T ? T.event.listen(ev, (e) => fn(e.payload)) : window.MOCK_ON && window.MOCK_ON(ev, fn));
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

let S = null; // {settings, has_key, version, mics, autostart, perms, limits, dir}
let page = "home", tab = {};
const PAGES = [["home", "Home", "house"], ["history", "History", "history"], ["dictionary", "Dictionary", "book-open"], ["writing", "Writing", "type"], ["settings", "Settings", "settings"]];
const LANGS = { ru: "Russian", de: "German", en: "English", uk: "Ukrainian", pl: "Polish", fr: "French", es: "Spanish", it: "Italian", tr: "Turkish", pt: "Portuguese", nl: "Dutch", cs: "Czech", vi: "Vietnamese" };

// ---------- helpers ----------
function toast(msg, action, fn, ms = 2200) {
  const t = document.createElement("div");
  t.className = "toast"; t.textContent = msg;
  const end = () => { clearTimeout(timer); t.remove(); };
  const timer = setTimeout(end, ms);
  if (action) { const b = document.createElement("button"); b.textContent = action; b.onclick = () => { end(); fn(); }; t.appendChild(b); }
  $("#toasts").replaceChildren(t);
}
const fail = (e) => toast(String(e), null, null, 5000);
const ALT = MAC ? "Option" : "Alt", WIN = MAC ? "Command" : "Win";
const KEYS = { RAlt: "Right " + ALT, LAlt: "Left " + ALT, RCtrl: "Right Ctrl", LCtrl: "Left Ctrl", LWin: WIN, RWin: WIN, LShift: "Shift", RShift: "Right Shift", MiddleMouse: "Middle mouse button", Mouse4: "Mouse button 4", Mouse5: "Mouse button 5", NextTrack: "Next track", PreviousTrack: "Previous track", PlayPause: "Play / pause", VolumeUp: "Volume up", VolumeDown: "Volume down" };
const keyLabel = (k) => (k || "").split("+").filter(Boolean).map((p) => `<kbd>${esc(KEYS[p] || p)}</kbd>`).join(" ");
const normKey = (k) => String(k || "").toLowerCase().replace(/\s+/g, "");
const sameKey = (h) => !!normKey(h.handsfree) && normKey(h.handsfree) === normKey(h.dictate);
const tapOnce = () => sameKey(S.settings.hotkeys) || S.settings.toggle_trigger === "single";
const tapWord = () => (tapOnce() ? "Tap" : "Double-tap");
const n0 = (n) => Math.round(n).toLocaleString("en-US");
const plural = (n, w) => `${n0(n)} ${w}${n === 1 ? "" : "s"}`;
const saved = (m) => (m < 60 ? plural(Math.round(m), "minute") : `${(m / 60).toFixed(m < 600 ? 1 : 0)} hours`);
const hhmm = (ts) => new Date(ts).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
function day(ts) {
  const at = (d) => new Date(d).setHours(0, 0, 0, 0);
  const diff = Math.round((at(Date.now()) - at(ts)) / 864e5);
  if (diff < 2) return diff < 1 ? "Today" : "Yesterday";
  return new Date(ts).toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long", ...(diff > 300 ? { year: "numeric" } : {}) });
}
const NAMES = { chatgpt: "ChatGPT", whatsapp: "WhatsApp", "whatsapp.root": "WhatsApp", code: "VS Code", windowsterminal: "Windows Terminal", wt: "Windows Terminal", mintty: "Git Bash", olk: "Outlook", hxoutlook: "Outlook", msedge: "Edge", "ms-teams": "Teams", opencode: "OpenCode", powershell: "PowerShell", pwsh: "PowerShell", cmd: "Command Prompt", explorer: "File Explorer", onenote: "OneNote", idea64: "IntelliJ IDEA", pycharm64: "PyCharm", webstorm64: "WebStorm", rider64: "Rider", devenv: "Visual Studio", sublime_text: "Sublime Text", "wezterm-gui": "WezTerm", iterm2: "iTerm2", xcode: "Xcode" };
const appName = (exe) => { const n = (exe || "").replace(/\.exe$/i, ""); return NAMES[n.toLowerCase()] || n.replace(/^./, (c) => c.toUpperCase()) || "Unknown app"; };
const iconCache = {};
async function appIcon(path, exe) {
  if (path && !(path in iconCache)) iconCache[path] = api("icon", { path }).catch(() => "");
  const url = path ? await iconCache[path] : "";
  return url ? `<span class="app-ic img"><img src="${url}" alt=""></span>` : `<span class="app-ic" aria-hidden="true">${esc(appName(exe)[0])}</span>`;
}
const sw = (id, on, label) => `<span class="switch"><input type="checkbox" role="switch" id="${id}" ${on ? "checked" : ""} aria-label="${esc(label)}"><i></i></span>`;
const seg = (id, value, opts, cls = "") => `<div class="seg ${cls}" id="${id}" role="radiogroup">${opts.map(([v, l]) => `<button role="radio" aria-checked="${v === value}" tabindex="${v === value ? 0 : -1}" class="${v === value ? "on" : ""}" data-v="${esc(v)}">${esc(l)}</button>`).join("")}</div>`;
function bindSeg(id, fn) {
  const all = $$(`#${id} button`);
  const pick = (b) => { all.forEach((x) => { x.classList.toggle("on", x === b); x.setAttribute("aria-checked", x === b); x.tabIndex = x === b ? 0 : -1; }); fn(b.dataset.v); };
  all.forEach((b, i) => {
    b.onclick = () => pick(b);
    b.onkeydown = (e) => { const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key]; if (!step) return; e.preventDefault(); const n = all[(i + step + all.length) % all.length]; n.focus(); pick(n); const same = $(`#${id} [data-v="${n.dataset.v}"]`); if (same) same.focus(); };
  });
}
const set = (title, desc, ctl) => `<div class="set"><div><div class="t">${title}</div>${desc ? `<div class="d">${desc}</div>` : ""}</div><div class="ctl">${ctl}</div></div>`;
const head = (title, text, right = "") => `<div class="head"><div><h1>${title}</h1>${text ? `<p>${text}</p>` : ""}</div>${right}</div>`;
const show = (html) => ($("#page").innerHTML = html);

async function save(mut, quiet) {
  const next = structuredClone(S.settings);
  mut(next);
  try { S = await api("settings_set", { settings: next }); applyTheme(); if (!quiet) toast("Saved"); return true; } catch (e) { fail(e); return false; }
}
function applyTheme() {
  const t = S.settings.theme;
  const dark = t === "system" ? matchMedia("(prefers-color-scheme: dark)").matches : t !== "light";
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  const b = $("#theme");
  b.innerHTML = icon(dark ? "sun" : "moon", 17);
  b.title = dark ? "Light theme" : "Dark theme"; b.setAttribute("aria-label", b.title);
}
function chrome() {
  $("#ver").textContent = S.version;
  $("#nav").innerHTML = PAGES.map(([id, label, ic]) => `<button class="nav ${id === page ? "on" : ""}" data-p="${id}" title="${label}" ${id === page ? 'aria-current="page"' : ""}>${icon(ic, 17)}<span>${label}</span></button>`).join("");
  $$("#nav .nav").forEach((b) => (b.onclick = () => { go(b.dataset.p); $(`#nav [data-p="${b.dataset.p}"]`).focus(); }));
}
function go(p, sub) {
  if (capturing) stopCapturing();
  stopMic();
  page = VIEWS[p] ? p : "home";
  if (sub) tab[page] = sub;
  opened.id = 0; picked.clear();
  chrome();
  $("#scroll").scrollTop = 0;
  VIEWS[page]();
}

// ---------- dictation rows, shared by Home and History ----------
const opened = { id: 0 }; // row opened for editing
const picked = new Set(); // rows ticked in History

async function rowHtml(i, tick) {
  const ok = i.status === "ok";
  const btn = (a, ic, l, cls = "") => `<button class="icon-btn ${cls}" data-a="${a}" title="${l}" aria-label="${l}">${icon(ic, 16)}</button>`;
  const tag = i.letter ? "Letter" : i.kind === "snippet" ? "Snippet" : i.kind === "command" || i.kind === "agent" ? "Older version" : "";
  return `<div class="item ${opened.id === i.id ? "open" : ""} ${picked.has(i.id) ? "sel" : ""}" data-id="${i.id}">
    <div class="row" tabindex="0" role="group" aria-label="${esc((ok ? i.text : "Not recognized").slice(0, 80))}">
      ${tick ? `<label class="pick"><input type="checkbox" ${picked.has(i.id) ? "checked" : ""} aria-label="Select"></label>` : ""}${await appIcon(i.app_path, i.app)}
      <div class="body"><div class="text">${ok ? esc(i.text) : `<span class="bad">${esc(i.error || "Not recognized")}</span>`}</div>
        <div class="meta"><span>${esc(appName(i.app))}</span><span>${hhmm(i.ts)}</span>${i.lang ? `<span>${esc(LANGS[i.lang] || i.lang)}</span>` : ""}${tag ? `<span class="tag ${i.letter ? "mint" : ""}">${tag}</span>` : ""}${i.edited ? `<span class="tag">Edited</span>` : ""}</div></div>
      <div class="acts">${ok ? btn("copy", "copy", "Copy") + btn("paste", "clipboard-paste", "Paste again") + btn("edit", "pencil", "Fix the text") : i.audio ? btn("retry", "refresh-cw", "Try again") : ""}${btn("del", "trash-2", "Delete", "del")}</div>
    </div></div>`;
}
function bindRows(box, items, redraw) {
  const byId = new Map(items.map((i) => [i.id, i]));
  $$(".item", box).forEach((el) => {
    const i = byId.get(Number(el.dataset.id)), row = $(".row", el), ok = i.status === "ok";
    const act = (a) => run(a, i, el, redraw);
    $$("[data-a]", row).forEach((b) => (b.onclick = () => act(b.dataset.a)));
    $(".body", row).onclick = () => (getSelection().isCollapsed ? act(ok ? "edit" : i.audio ? "retry" : "") : 0);
    const ck = $(".pick input", row);
    const pick = () => { picked.has(i.id) ? picked.delete(i.id) : picked.add(i.id); el.classList.toggle("sel", picked.has(i.id)); if (ck) ck.checked = picked.has(i.id); histBar(); };
    if (ck) ck.onchange = pick;
    row.onkeydown = (e) => {
      if (e.target !== row) return;
      const near = (n) => { const all = $$(".row", box); const x = all[all.indexOf(row) + n]; if (x) x.focus(); };
      const map = { Enter: () => ok && act(e.ctrlKey || e.metaKey ? "paste" : "copy"), Delete: () => act("del"), Backspace: () => MAC && act("del"), e: () => ok && act("edit"), F2: () => ok && act("edit"), ArrowDown: () => near(1), ArrowUp: () => near(-1), " ": () => ck && pick() };
      if (map[e.key]) { e.preventDefault(); map[e.key](); }
    };
    if (opened.id === i.id) editor(i, el, redraw);
  });
}
async function run(a, i, el, redraw) {
  try {
    if (a === "copy") { await api("history_copy", { id: i.id }); toast("Copied"); }
    if (a === "paste") await api("history_paste", { id: i.id });
    if (a === "edit") {
      const close = opened.id === i.id;
      $$(".item.open").forEach((x) => { x.classList.remove("open"); $(".edit", x)?.remove(); });
      opened.id = close ? 0 : i.id;
      if (!close) { el.classList.add("open"); editor(i, el, redraw, true); } else $(".row", el).focus();
    }
    if (a === "retry") {
      toast("Listening to the recording again…", null, null, 20000);
      await api("history_retry", { id: i.id });
      toast("Done. The text is in your clipboard");
      redraw();
    }
    if (a === "del") {
      const next = el.nextElementSibling || el.previousElementSibling;
      await drop([i.id], redraw);
      if (next && next.isConnected) $(".row", next)?.focus();
    }
  } catch (e) { fail(e); }
}
async function drop(ids, redraw) {
  await api("history_delete", { ids });
  ids.forEach((x) => { picked.delete(x); $(`.item[data-id="${x}"]`)?.remove(); });
  redraw(true);
  toast(ids.length > 1 ? `${ids.length} deleted` : "Deleted", "Undo", () => api("history_undo").then(() => redraw()).catch(fail), 7000);
}
function editor(i, el, redraw, focus) {
  const d = document.createElement("div");
  d.className = "edit";
  const facts = [i.words && plural(i.words, "word"), i.duration_ms && `${(i.duration_ms / 1000).toFixed(0)} s of speech`, i.latency_ms && `ready in ${(i.latency_ms / 1000).toFixed(1)} s`].filter(Boolean).join(", ");
  d.innerHTML = `<textarea class="input" rows="${Math.min(12, Math.max(3, i.text.split("\n").length + Math.floor(i.text.length / 90)))}" aria-label="Text">${esc(i.text)}</textarea>
    ${i.raw && i.raw !== i.text ? `<div class="heard"><b>Heard:</b> ${esc(i.raw)}</div>` : ""}<div class="heard faint">${facts}</div>
    <div class="foot"><button class="btn primary sm" data-e="save">Save and copy</button><button class="btn sm" data-e="paste">Save and paste</button>${i.audio ? `<button class="btn sm" data-e="play">${icon("play", 14)}Play recording</button>` : ""}<button class="btn sm" data-e="close">Close</button></div><div class="ln"></div>`;
  el.appendChild(d);
  const ta = $("textarea", d);
  const store = async () => {
    if (ta.value.trim() === i.text) return [];
    const r = await api("history_fix", { id: i.id, text: ta.value });
    Object.assign(i, r.item);
    $(".row .text", el).textContent = i.text;
    return r.learn;
  };
  const learn = (list) => {
    $(".ln", d).innerHTML = list.map((l, n) => `<div class="learn"><span>Always write <b>${esc(l.term)}</b> instead of “${esc(l.from)}”?</span><button class="btn sm" data-l="${n}">Remember</button></div>`).join("");
    $$("[data-l]", d).forEach((b) => (b.onclick = async () => { S = await api("learn", list[b.dataset.l]); b.closest(".learn").remove(); toast("Added to the dictionary"); }));
  };
  const act = {
    save: async () => { const l = await store(); await api("history_copy", { id: i.id }); toast("Copied"); learn(l); },
    paste: async () => { const l = await store(); await api("history_paste", { id: i.id }); learn(l); },
    play: async () => { const a = new Audio(await api("history_audio", { id: i.id })); a.controls = true; $("[data-e=play]", d).remove(); d.insertBefore(a, $(".foot", d)); a.play(); },
    close: async () => run("edit", i, el, redraw),
  };
  $$("[data-e]", d).forEach((b) => (b.onclick = () => act[b.dataset.e]().catch(fail)));
  ta.onkeydown = (e) => { if (e.key === "Escape") act.close(); if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) act.save().catch(fail); };
  if (focus) { ta.focus(); ta.setSelectionRange(ta.value.length, ta.value.length); d.scrollIntoView({ block: "nearest" }); }
}

// ---------- notices: one at a time, the most important first ----------
async function notice() {
  const box = (t, d, b, fn) => ({ html: `<div class="notice" role="alert"><div><div class="t">${t}</div><div class="d">${d}</div></div><button class="btn primary" id="nact">${b}</button></div>`, fn });
  if (S.perms && !S.perms.accessibility) return box("Voxly can't see your keys yet", "Turn on Voxly under Accessibility. It starts working at once.", "Open System Settings", () => api("permission"));
  if (!S.has_key && !S.own_ready) return box("Set up speech recognition", `Download the speech model to this ${PC} or add a free Groq key.`, "Set up", () => onboarding(0));
  const u = await api("update_status");
  if (u && u.state === "ready") return box(`Voxly ${esc(u.version)} is ready`, "It also installs by itself when you quit Voxly.", "Restart now", () => api("update_install").catch(fail));
  const l = S.limits.listen;
  if (!S.own_ready && l.every((x) => x.left !== null) && l.reduce((a, x) => a + x.left, 0) < 10) return box("Groq's free limit is almost used up", "Requests come back one by one, about every 15 minutes for each model.", "See limits", () => go("settings", "groq"));
  if (!S.own_ready && localStorage.news !== "0.7" && S.settings.languages.some((l) => l === "ru" || l === "en"))
    return box(`Voxly now recognizes speech on your ${PC}`, "Far fewer mistakes in Russian and English, no daily limit, works offline. Downloads 167 MB once.", "Download", () => { localStorage.news = "0.7"; api("local_install").catch(fail); go("settings", "voice"); });
  return null;
}

// ---------- Home ----------
async function viewHome() {
  const [h, note] = await Promise.all([api("home"), notice()]);
  if (page !== "home") return;
  const k = S.settings.hotkeys, recent = h.recent.slice(0, 6);
  const max = Math.max(40, ...h.day.map((d) => d.words));
  const wave = h.day.map((d) => `<button data-id="${d.id}" title="${hhmm(d.ts)}, ${plural(d.words, "word")}" aria-label="${hhmm(d.ts)}, ${plural(d.words, "word")}"><i style="height:${Math.round(6 + 54 * Math.sqrt(d.words / max))}px"></i></button>`).join("");
  show(`${note ? note.html : ""}
    <section class="talk"><div class="top"><div><h1>Hold ${keyLabel(k.dictate)} and speak</h1>
        <p>${tapWord()} to keep listening with your hands free. Esc cancels.</p></div>
        <div class="today num"><b>${n0(h.today)}</b><span>${h.today === 1 ? "word" : "words"} today</span></div></div>
      <div class="wave" role="group" aria-label="Today's dictations">${wave}<span class="rest"></span></div></section>
    <section class="block"><header><h2>Recent</h2>${h.recent.length ? `<button class="link" id="all">All history ${icon("chevron-right", 15)}</button>` : ""}</header>
      <div class="list" id="feed">${recent.length ? (await Promise.all(recent.map((i) => rowHtml(i)))).join("") : `<div class="empty"><b>Your dictations appear here</b>Click into any text field, hold ${keyLabel(k.dictate)} and say a sentence.</div>`}</div>
      ${h.words > 500 ? `<p class="keys num">${n0(h.words)} words dictated in total. That saved you about ${saved(h.saved_min)} of typing.</p>` : ""}</section>`);
  if (note) $("#nact").onclick = note.fn;
  if ($("#all")) $("#all").onclick = () => go("history");
  $$(".wave button").forEach((b) => (b.onclick = () => { go("history"); jump = Number(b.dataset.id); }));
  bindRows($("#feed"), recent, (soft) => (soft ? 0 : viewHome()));
}

// ---------- History ----------
let histQ = "", histLimit = 100, jump = 0, histItems = [];
async function viewHistory() {
  histLimit = 100;
  show(`${head("History", `Stays on this ${PC}${S.settings.retention_days ? ` for ${plural(S.settings.retention_days, "day")}` : ""}. Click a dictation to fix the text or see what was heard.`)}
    <div class="bar" id="bar"></div><div id="hist"></div>`);
  histBar();
  if (!S.settings.store_history) return ($("#hist").innerHTML = `<div class="list"><div class="empty"><b>History is off</b>New dictations are pasted and not saved.<br><button class="btn" id="hon">Turn on history</button></div></div>`), ($("#hon").onclick = async () => { if (await save((s) => (s.store_history = true))) viewHistory(); });
  await fillHistory();
}
function histBar() {
  const bar = $("#bar");
  if (!bar) return;
  if (picked.size) {
    bar.innerHTML = `<div style="flex:1" role="status">${picked.size} selected</div><button class="btn" id="pall">Select all shown</button><button class="btn" id="pnone">Cancel</button><button class="btn danger" id="pdel">Delete selected</button>`;
    $("#pnone").onclick = () => { picked.clear(); fillHistory(); histBar(); };
    $("#pall").onclick = () => { histItems.forEach((i) => picked.add(i.id)); fillHistory(); histBar(); };
    $("#pdel").onclick = () => { drop([...picked], histRedraw).catch(fail); };
    return;
  }
  if ($("#q")) return;
  bar.innerHTML = `<div class="search">${icon("search", 16)}<input class="input" id="q" placeholder="Search text or app" value="${esc(histQ)}" aria-label="Search history"><span class="count" id="qn"></span><button class="icon-btn" id="qx" title="Clear search" aria-label="Clear search">${icon("x", 15)}</button></div><button class="btn danger" id="clear">Delete all</button>`;
  let t = 0;
  const q = $("#q");
  const run = () => { histQ = q.value; histLimit = 100; $("#qx").style.display = histQ ? "" : "none"; clearTimeout(t); t = setTimeout(fillHistory, 110); };
  $("#qx").style.display = histQ ? "" : "none";
  q.oninput = run;
  q.onkeydown = (e) => { if (e.key === "Escape" && q.value) { e.stopPropagation(); q.value = ""; run(); } if (e.key === "ArrowDown") { e.preventDefault(); $("#hist .row")?.focus(); } };
  $("#qx").onclick = () => { q.value = ""; run(); q.focus(); };
  $("#clear").onclick = () => confirmBox("Delete all history?", `Every dictation and recording saved on this ${PC} is deleted. This can't be undone.`, "Delete all", async () => { await api("history_clear"); fillHistory(); });
}
function histRedraw(soft) {
  histBar();
  if (!soft || !$("#hist .item")) return fillHistory();
  $$("#hist .list").forEach((l) => { if (!$(".item", l)) { l.previousElementSibling?.remove(); l.remove(); } });
}
async function fillHistory() {
  const held = document.activeElement?.closest("#hist .item")?.dataset.id;
  const r = await api("history", { q: histQ, limit: jump ? 1000 : histLimit });
  const box = $("#hist");
  if (!box || !S.settings.store_history) return;
  const items = (histItems = r.items);
  if ($("#qn")) $("#qn").textContent = histQ ? `${n0(r.found)} of ${n0(r.total)}` : r.total ? n0(r.total) : "";
  if (!items.length) {
    box.innerHTML = `<div class="list"><div class="empty">${histQ ? `<b>Nothing found for “${esc(histQ)}”</b>Search looks at the text, what was heard and the app name.` : `<b>No dictations yet</b>Hold ${keyLabel(S.settings.hotkeys.dictate)} and speak. The text appears here.`}</div></div>`;
    return;
  }
  const rows = await Promise.all(items.map((i) => rowHtml(i, true)));
  let html = "", cur = "";
  items.forEach((i, n) => { const d = day(i.ts); if (d !== cur) { html += `${cur ? "</div>" : ""}<div class="day">${d}</div><div class="list">`; cur = d; } html += rows[n]; });
  box.innerHTML = `${html}</div>${r.found > items.length ? `<div class="bar" style="justify-content:center;margin-top:14px"><button class="btn" id="more">Show older</button></div>` : ""}
    <p class="keys"><span><kbd>Enter</kbd>copy</span><span><kbd>${MAC ? "Cmd" : "Ctrl"} Enter</kbd>paste</span><span><kbd>E</kbd>fix the text</span><span><kbd>Space</kbd>select</span><span><kbd>Del</kbd>delete</span></p>`;
  if ($("#more")) $("#more").onclick = () => { histLimit += 200; fillHistory(); };
  bindRows(box, items, histRedraw);
  if (held) $(`#hist .item[data-id="${held}"] .row`)?.focus();
  if (jump) { const x = $(`#hist .item[data-id="${jump}"] .row`); jump = 0; if (x) { x.scrollIntoView({ block: "center" }); x.focus(); } }
}

// ---------- Dictionary and snippets ----------
function viewDictionary() {
  const t = (tab.dictionary ||= "words");
  show(`${head("Dictionary", t === "words" ? "Names and terms Voxly should spell your way. Add what it hears to have a wrong spelling replaced every time." : "Say a short phrase and Voxly pastes the full text. With a trigger key you can also type it.")}
    ${seg("dt", t, [["words", "Words"], ["snippets", "Snippets"]], "tabs")}<div id="db"></div>`);
  bindSeg("dt", (v) => { tab.dictionary = v; viewDictionary(); });
  (t === "words" ? words : snippets)();
}
function words() {
  $("#db").innerHTML = `<form class="form" id="f"><input class="input" id="term" placeholder="Write it like this: Kubernetes" aria-label="Correct spelling"><input class="input" id="from" placeholder="Heard as (optional): кубернетис" aria-label="Heard as"><button class="btn primary">Add</button></form>
    <div class="bar" ${S.settings.dictionary.length > 8 ? "" : "hidden"}><div class="search">${icon("search", 16)}<input class="input" id="dq" placeholder="Search words" aria-label="Search words"><span class="count" id="dn" style="right:12px"></span></div></div><div class="list" id="dl"></div>`;
  const fill = () => {
    const q = $("#dq").value.toLowerCase(), all = S.settings.dictionary;
    const list = all.map((x, i) => [x, i]).filter(([x]) => !q || (x.term + " " + x.from).toLowerCase().includes(q)).sort((a, b) => a[0].term.localeCompare(b[0].term));
    $("#dn").textContent = q ? `${list.length} of ${all.length}` : all.length || "";
    $("#dl").innerHTML = list.map(([x, i]) => `<div class="pair"><div><span class="t">${esc(x.term)}</span>${x.from ? `<span class="sub">replaces “${esc(x.from)}”</span>` : ""}</div><button class="icon-btn" data-e="${i}" title="Edit" aria-label="Edit ${esc(x.term)}">${icon("pencil", 15)}</button><button class="icon-btn del" data-i="${i}" title="Delete" aria-label="Delete ${esc(x.term)}">${icon("trash-2", 15)}</button></div>`).join("") || `<div class="empty"><b>${q ? "No matches" : "No words yet"}</b>Add a name, a product or a term you use often.</div>`;
    $$("#dl [data-i]").forEach((b) => (b.onclick = () => { const x = S.settings.dictionary[b.dataset.i]; save((s) => s.dictionary.splice(b.dataset.i, 1), true).then(fill); toast(`Deleted “${x.term}”`, "Undo", () => save((s) => s.dictionary.push(x), true).then(fill), 5000); }));
    $$("#dl [data-e]").forEach((b) => (b.onclick = () => { const x = all[b.dataset.e]; editing = x; $("#term").value = x.term; $("#from").value = x.from; $("#f button").textContent = "Save"; $("#term").focus(); }));
  };
  let editing = null;
  $("#dq").oninput = fill;
  $("#f").onsubmit = async (e) => {
    e.preventDefault();
    const term = $("#term").value.trim(), from = $("#from").value.trim(), low = (s) => s.toLowerCase();
    if (!term) return $("#term").focus();
    const ok = await save((s) => { s.dictionary = s.dictionary.filter((x) => !(editing && x.term === editing.term && x.from === editing.from) && !(from ? low(x.from) === low(from) : !x.from && low(x.term) === low(term))); s.dictionary.push({ term, from }); }, true);
    if (ok) { editing = null; $("#f").reset(); $("#f button").textContent = "Add"; toast("Saved"); fill(); $("#term").focus(); }
  };
  fill();
}
function snippets() {
  $("#db").innerHTML = `<form class="form snip" id="f"><input class="input" id="trg" placeholder="Say this: my address" aria-label="Trigger phrase"><textarea class="input" id="txt" rows="2" placeholder="Paste this. {date}, {time} and {clipboard} are filled in" aria-label="Text to paste"></textarea><button class="btn primary">Add</button></form>
    <div class="list" id="sl"></div>
    <div class="list block">${set("Trigger key for typing", "Type a one-word trigger and press this key.", seg("marker", S.settings.snippet_marker, [["", "Off"], ["tab", "Tab"], ["space", "Space"], ["rshift", "Right Shift"]]))}</div>`;
  let old = "";
  bindSeg("marker", (v) => save((s) => (s.snippet_marker = v)));
  const fill = () => {
    $("#sl").innerHTML = S.settings.snippets.map((x, i) => `<div class="pair"><div><span class="t">${esc(x.trigger)}</span><span class="sub one" style="flex:1 1 200px">${esc(x.text.replace(/\n/g, " "))}</span></div><button class="icon-btn" data-e="${i}" title="Edit" aria-label="Edit ${esc(x.trigger)}">${icon("pencil", 15)}</button><button class="icon-btn del" data-i="${i}" title="Delete" aria-label="Delete ${esc(x.trigger)}">${icon("trash-2", 15)}</button></div>`).join("") || `<div class="empty"><b>No snippets yet</b>Good first ones: your address, your email, a meeting link.</div>`;
    $$("#sl [data-i]").forEach((b) => (b.onclick = () => { const x = S.settings.snippets[b.dataset.i]; save((s) => s.snippets.splice(b.dataset.i, 1), true).then(fill); toast(`Deleted “${x.trigger}”`, "Undo", () => save((s) => s.snippets.push(x), true).then(fill), 5000); }));
    $$("#sl [data-e]").forEach((b) => (b.onclick = () => { const x = S.settings.snippets[b.dataset.e]; old = x.trigger; $("#trg").value = x.trigger; $("#txt").value = x.text; $("#f button").textContent = "Save"; $("#txt").focus(); }));
  };
  $("#f").onsubmit = async (e) => {
    e.preventDefault();
    const trigger = $("#trg").value.trim(), text = $("#txt").value;
    if (!trigger || !text.trim()) return (trigger ? $("#txt") : $("#trg")).focus();
    if (await save((s) => { s.snippets = s.snippets.filter((x) => ![trigger.toLowerCase(), old.toLowerCase()].includes(x.trigger.toLowerCase())); s.snippets.push({ trigger, text }); }, true)) { old = ""; $("#f").reset(); $("#f button").textContent = "Add"; toast("Saved"); fill(); $("#trg").focus(); }
  };
  $("#txt").onkeydown = (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) $("#f").requestSubmit(); };
  fill();
}

// ---------- Writing ----------
const STYLE_IC = { default: "app-window", ai: "sparkles", code: "square-terminal", chat: "message-circle", email: "mail", notes: "notebook-pen" };
const SAID = "Здравствуйте, Анна, э, пишу насчёт квартиры, свободна ли она ещё, либо грюсси, Олег";
function sampleText(p, l) {
  if (!p) return "Здравствуйте, Анна, э, пишу насчёт квартиры, свободна ли она ещё, Liebe Grüße, Олег";
  return l ? "Здравствуйте, Анна,\n\nпишу насчёт квартиры. Свободна ли она ещё?\n\nLiebe Grüße\nОлег" : "Здравствуйте, Анна! Пишу насчёт квартиры. Свободна ли она ещё? Liebe Grüße, Олег";
}
function viewWriting() {
  const st = S.settings;
  const sum = (s) => (s.id === "default" ? "Every app that isn't listed below" : [...new Map([...s.apps.map(appName), ...s.sites.map((x) => NAMES[x.toLowerCase()] || x.replace(/^./, (c) => c.toUpperCase()))].map((x) => [x.toLowerCase(), x])).values()].join(", ") || "No apps yet");
  show(`${head("Writing", "How Voxly turns speech into text. It picks a style by the app or website you're in.")}
    <div class="list">${set("Fix punctuation and wording", "Adds commas, removes “uh” and repeats, keeps the final version when you correct yourself, turns counted points into a list.", sw("polish", st.polish, "Fix punctuation and wording"))}
      ${set("Lay out letters", "Recognizes a greeting and a sign-off, and puts them on their own lines. Works in any app and in mixed languages.", sw("letters", st.letters, "Lay out letters"))}</div>
    <div class="list sample"><div><h3>You say</h3><p>${SAID}</p></div><div><h3>Voxly writes</h3><p id="out"></p></div></div>
    <section class="block"><header><h2>Styles by app</h2></header><div class="list">${st.styles.map((s) => `<button class="set" data-id="${esc(s.id)}"><span class="lead">${icon(STYLE_IC[s.id] || "type", 18)}<span style="min-width:0;flex:1"><span class="t" style="display:block">${esc(s.name)}</span><span class="d one" style="display:block;max-width:none">${esc(sum(s))}</span></span></span><span class="ctl">${s.enabled ? (s.polish ? "" : `<span class="tag">As heard</span>`) : `<span class="tag">Off</span>`}${icon("chevron-right", 16)}</span></button>`).join("")}</div></section>`);
  const sample = () => ($("#out").textContent = sampleText($("#polish").checked, $("#letters").checked));
  sample();
  $("#polish").onchange = (e) => { save((s) => (s.polish = e.target.checked)); sample(); };
  $("#letters").onchange = (e) => { save((s) => (s.letters = e.target.checked)); sample(); };
  $$("[data-id]").forEach((c) => (c.onclick = () => editStyle(c.dataset.id)));
}
async function editStyle(id) {
  const draft = structuredClone(S.settings.styles.find((x) => x.id === id));
  if (!draft) return viewWriting();
  const base = id === "default";
  const used = base ? [] : await api("apps");
  const has = (list, v) => list.some((a) => a.toLowerCase() === v.toLowerCase());
  $("#scroll").scrollTop = 0;
  const chips = (key) => draft[key].map((a, i) => `<span class="chip">${esc(key === "apps" ? appName(a) : a)}<button class="icon-btn" data-k="${key}" data-i="${i}" aria-label="Remove ${esc(a)}">${icon("x", 12)}</button></span>`).join("");
  const draw = () => {
    const suggest = used.filter((a) => !S.settings.styles.some((s) => s.id !== "default" && s.id !== id && has(s.apps, a)) && !has(draft.apps, a)).slice(0, 8);
    show(`<button class="link" id="back" style="margin-bottom:10px">${icon("arrow-left", 15)}Writing</button>
      ${head(esc(draft.name), base ? "Used in every app that has no style of its own." : "Used when one of these apps or websites is in front.", `<button class="btn primary" id="ok">Save</button>`)}
      <div class="list">${base ? "" : set("Use this style", "Off: these apps use “Everywhere else”.", sw("en", draft.enabled, "Use this style"))}${set("Fix punctuation and wording", "Off: text appears here exactly as it was heard.", sw("pol", draft.polish, "Fix punctuation and wording"))}</div>
      <div class="field"><label for="prompt">Style</label><p class="d">Describe the tone in your own words. Voxly keeps your meaning either way.</p><textarea class="input" id="prompt" rows="4" maxlength="800">${esc(draft.prompt)}</textarea></div>
      ${base ? "" : `<div class="field"><div class="lbl">Apps</div><div class="chips">${chips("apps")}</div>${suggest.length ? `<p class="d" style="margin:12px 0 8px">You dictated in these apps too:</p><div class="chips">${suggest.map((a) => `<button class="chip" data-s="${esc(a)}">${icon("plus", 13)}${esc(appName(a))}</button>`).join("")}</div>` : ""}
        <form class="adder" data-f="apps"><input class="input" placeholder="App name: Telegram" aria-label="App name"><button class="btn">Add</button></form></div>
      <div class="field"><div class="lbl">Websites</div><p class="d">A word from the browser tab title.</p><div class="chips">${chips("sites")}</div><form class="adder" data-f="sites"><input class="input" placeholder="Gmail" aria-label="Website"><button class="btn">Add</button></form></div>`}`);
    $("#back").onclick = viewWriting;
    $("#prompt").oninput = (e) => (draft.prompt = e.target.value);
    $("#pol").onchange = (e) => (draft.polish = e.target.checked);
    if ($("#en")) $("#en").onchange = (e) => (draft.enabled = e.target.checked);
    $$("[data-k]").forEach((x) => (x.onclick = () => { draft[x.dataset.k].splice(x.dataset.i, 1); draw(); }));
    $$("[data-s]").forEach((x) => (x.onclick = () => { draft.apps.push(x.dataset.s); draw(); }));
    $$("[data-f]").forEach((f) => (f.onsubmit = (e) => {
      e.preventDefault();
      const key = f.dataset.f, v = $("input", f).value.trim();
      if (!v) return;
      const val = key === "apps" && !/\.exe$/i.test(v) ? v + ".exe" : v;
      if (!has(draft[key], val)) draft[key].push(val);
      draw(); $(`[data-f="${key}"] input`).focus();
    }));
    $("#ok").onclick = async () => { if (await save((s) => (s.styles[s.styles.findIndex((x) => x.id === id)] = draft))) viewWriting(); };
  };
  draw();
}

// ---------- Settings ----------
const HOTKEYS = [
  ["dictate", "Dictate", "Hold and speak, release to paste.", false],
  ["handsfree", "Hands-free", "Press once to start and once to finish.", true],
  ["paste_last", "Paste last text", "Pastes the last dictation again.", true],
];
const TABS = [["voice", "Voice"], ["keys", "Shortcuts"], ["app", "App"], ["groq", "Groq"], ["data", "Data and privacy"]];
function viewSettings() {
  const t = (tab.settings ||= "voice");
  show(`${head("Settings", "")}${seg("st", t, TABS, "tabs")}<div id="sb"></div>`);
  bindSeg("st", (v) => { if (capturing) stopCapturing(); stopMic(); tab.settings = v; viewSettings(); });
  ({ voice, keys, app: appTab, groq: groqTab, data })[t]();
}
const opts = (list, cur) => list.map(([v, l]) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${esc(l)}</option>`).join("");
const flag = (id, key) => ($("#" + id).onchange = (e) => save((s) => (s[key] = e.target.checked)));

function langChips(id) { return `<div class="chips" id="${id}">${Object.entries(LANGS).map(([c, l]) => `<button class="chip ${S.settings.languages.includes(c) ? "on" : ""}" data-c="${c}" aria-pressed="${S.settings.languages.includes(c)}">${l}</button>`).join("")}</div>`; }
function bindLangs(id, after) {
  $$(`#${id} .chip`).forEach((c) => (c.onclick = async () => {
    const code = c.dataset.c, has = S.settings.languages.includes(code);
    if (has && S.settings.languages.length === 1) return toast("Keep at least one language");
    if (await save((s) => { s.languages = has ? s.languages.filter((x) => x !== code) : [...s.languages, code]; if (!s.languages.includes(s.language_lock)) s.language_lock = ""; }, true)) { c.classList.toggle("on", !has); c.setAttribute("aria-pressed", !has); if (after) after(); }
  }));
}
/** Распознавание на этом компьютере: скачать модель, следить за загрузкой, включить, удалить. */
let ownState = null;
async function ownRow(st) {
  ownState = st || (await api("local_status"));
  const box = $("#own"), o = ownState, name = `Recognition on this ${PC}`;
  if (!box) return;
  const mb = (n) => Math.round(n / 1e6);
  if (o.busy) {
    const p = o.total ? Math.min(100, Math.round((o.done / o.total) * 100)) : 0;
    box.innerHTML = set(name, `${p < 100 ? `Downloading: ${mb(o.done)} of ${mb(o.total)} MB` : "Unpacking. This takes about a minute"}<div class="meter" style="max-width:240px;margin-top:9px"><i style="width:${p}%"></i></div>`, p < 100 ? `<button class="btn" id="own-stop">Cancel</button>` : "");
  } else if (o.installed) {
    box.innerHTML = set(name, "Russian and English are recognized here, without a daily limit. Groq helps with other languages and unfamiliar names.", `<button class="btn" id="own-rm">Remove</button>${sw("own-on", S.settings.local_stt, name)}`);
    flag("own-on", "local_stt");
  } else {
    box.innerHTML = set(name, `${o.error ? `<span style="color:var(--danger)">${esc(o.error)}</span><br>` : ""}More accurate for Russian and English, no daily limit, works offline. Downloads ${o.size_mb} MB once.`, `<button class="btn" id="own-get">${o.error ? "Try again" : o.done ? "Continue" : "Download"}</button>`);
  }
  if ($("#own-get")) $("#own-get").onclick = async () => ownRow(await api("local_install"));
  if ($("#own-stop")) $("#own-stop").onclick = () => api("local_cancel");
  if ($("#own-rm")) $("#own-rm").onclick = () => confirmBox("Remove the speech model?", `Voxly goes back to Groq for every dictation. You can download the model again later.`, "Remove", async () => ownRow(await api("local_remove")));
}
on("local-progress", (st) => { S.own_ready = st.installed; if (st.installed && ownState && !ownState.installed) toast(`Speech is now recognized on this ${PC}`); ownRow(st); });
function voice() {
  const st = S.settings;
  $("#sb").innerHTML = `<div class="list">
      ${set("Microphone", `<div class="meter" style="max-width:240px;margin-top:9px"><i id="lvl"></i></div>`, `<select class="input" id="mic" aria-label="Microphone">${opts([["", "System default"], ...S.mics.map((m) => [m, m])], st.microphone)}</select><button class="btn" id="mtest">Test</button>`)}
      <div id="own"></div>
      ${set("Keep the microphone ready", "Voxly hears the first word even when you start speaking at once. Your system shows the microphone as in use.", sw("ready", st.mic_ready, "Keep the microphone ready"))}
      <div class="set col"><div class="t">Languages you speak</div><div class="d">Voxly detects them by itself, also inside one sentence. Fewer languages means fewer mistakes.</div>${langChips("langs")}</div>
      ${set("Mute sound while dictating", "Music and videos go silent while you speak, so they don't get into the recording.", sw("mute", st.mute_audio, "Mute sound while dictating"))}
      ${set("Learn words I correct", "When you fix 1–3 words in text Voxly just pasted, Voxly adds the pair to the dictionary. It reads only that place for one minute and keeps nothing.", sw("learn", st.learn_words, "Learn words I correct"))}
      ${set("Always use one language", "Helps when very short phrases are recognized in the wrong language.", `<select class="input" id="lock" aria-label="Always use one language"></select>`)}
      ${set("Recognition with Groq", `Groq models for speech that is not recognized on this ${PC}. Automatic takes the most accurate one.`, `<select class="input" id="stt" aria-label="Recognition">${opts([["auto", "Automatic"], ["whisper-large-v3", "Accurate (large v3)"], ["whisper-large-v3-turbo", "Fast (v3 turbo)"]], st.stt_model)}</select>`)}
    </div>`;
  const lock = () => ($("#lock").innerHTML = opts([["", "Detect automatically"], ...S.settings.languages.map((c) => [c, LANGS[c] || c])], S.settings.language_lock));
  lock(); bindLangs("langs", lock);
  ownRow();
  $("#mic").onchange = (e) => { stopMic(); save((s) => (s.microphone = e.target.value)); };
  $("#mtest").onclick = () => (micTimer ? stopMic() : startMic($("#mic").value, $("#lvl"), $("#mtest")));
  flag("ready", "mic_ready"); flag("mute", "mute_audio"); flag("learn", "learn_words");
  $("#lock").onchange = (e) => save((s) => (s.language_lock = e.target.value));
  $("#stt").onchange = (e) => save((s) => (s.stt_model = e.target.value));
}
const MOD_ORDER = ["LCtrl", "RCtrl", "Ctrl", "LAlt", "RAlt", "Alt", "LShift", "RShift", "Shift", "LWin", "RWin"];
const CODE_NAMES = {
  AltRight: "RAlt", AltLeft: "LAlt", ControlRight: "RCtrl", ControlLeft: "LCtrl", ShiftRight: "RShift", ShiftLeft: "LShift", MetaRight: "RWin", MetaLeft: "LWin",
  Space: "Space", Enter: "Enter", NumpadEnter: "Enter", Tab: "Tab", Escape: "Esc", Backspace: "Backspace", Insert: "Insert", Delete: "Delete", Home: "Home", End: "End",
  PageUp: "PageUp", PageDown: "PageDown", ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", CapsLock: "CapsLock", Pause: "Pause",
  ScrollLock: "ScrollLock", PrintScreen: "PrintScreen", ContextMenu: "Menu", Semicolon: ";", Equal: "=", Comma: ",", Minus: "-", Period: ".", Slash: "/",
  Backquote: "`", BracketLeft: "[", Backslash: "\\", BracketRight: "]", Quote: "'",
};
const codeName = (code) => {
  if (CODE_NAMES[code]) return CODE_NAMES[code];
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  if (/^Numpad[0-9]$/.test(code)) return "Num" + code.slice(6);
  return null;
};
const comboOf = (names) => {
  const mods = MOD_ORDER.filter((m) => names.includes(m));
  const trigger = names.find((n) => !MOD_ORDER.includes(n));
  return [...mods, ...(trigger ? [trigger] : [])].join("+");
};
let capturing = null, capKeys = [], capDown = new Set();

function hkError(k, msg) {
  const e = $(`#hkerr-${k}`);
  if (e) e.textContent = msg || "";
}
function resetCaptureButtons() {
  $$("[data-hk]").forEach((b) => {
    const k = b.dataset.hk;
    b.classList.remove("wait");
    b.innerHTML = S.settings.hotkeys[k] ? keyLabel(S.settings.hotkeys[k]) : `<span class="faint">Set a key</span>`;
  });
}
function showCaptureProgress(name) {
  if (!capturing) return;
  const b = $(`[data-hk="${capturing}"]`);
  if (b) b.innerHTML = name ? `${keyLabel(name)}<span class="faint"> + …</span>` : "Press any key…";
}
function stopCapturing() {
  if (!capturing) return null;
  const k = capturing;
  capturing = null; capKeys = []; capDown.clear();
  api("capture_cancel").catch(() => {});
  resetCaptureButtons();
  return k;
}
function startCapture(k) {
  if (capturing === k) return stopCapturing();
  if (capturing) api("capture_cancel").catch(() => {});
  capturing = k; capKeys = []; capDown.clear();
  resetCaptureButtons();
  hkError(k, "");
  const b = $(`[data-hk="${k}"]`);
  if (b) { b.classList.add("wait"); b.textContent = "Press any key…"; }
  api("capture_start").catch((e) => { stopCapturing(); fail(e); });
}
function keys() {
  const st = S.settings, same = sameKey(st.hotkeys);
  const desc = {
    dictate: "Hold and speak, release to paste.",
    handsfree: same ? "Same key as Dictate: tap to start, tap again to finish, hold to talk." : "Press once to start and once to finish.",
    paste_last: "Pastes the last dictation again.",
  };
  const row = ([k, t, , clear]) => {
    const val = st.hotkeys[k];
    return `<div class="hk-row"><div class="set"><div><div class="t">${t}</div><div class="d">${esc(desc[k])}</div></div>
      <div class="ctl"><div class="hk-pick">
        ${k === "handsfree" && !same && st.hotkeys.dictate ? `<button class="btn" id="hk-same">Same as Dictate</button>` : ""}
        <button class="btn capture" data-hk="${k}" title="Click, then press the new key" aria-label="Change shortcut: ${t}">${val ? keyLabel(val) : `<span class="faint">Set a key</span>`}</button>
      </div>${clear ? `<button class="icon-btn" data-clr="${k}" title="Remove shortcut" aria-label="Remove shortcut: ${t}" ${val ? "" : `style="visibility:hidden"`}>${icon("x", 15)}</button>` : `<span style="width:32px"></span>`}</div></div>
      <div class="err-text hk-err" id="hkerr-${k}" role="alert"></div></div>`;
  };
  $("#sb").innerHTML = `<div class="list">${HOTKEYS.map(row).join("")}
      ${same ? "" : set("Hands-free with the dictate key", "A short press keeps Voxly listening until you press again.", seg("trig", st.toggle_trigger, [["double", "Double tap"], ["single", "Single tap"]]))}
      ${set("Enter finishes hands-free", "Enter stops listening and pastes the text.", sw("enter", st.enter_stops, "Enter finishes hands-free"))}
      ${set("Send by voice", "End with “press enter” and Voxly presses Enter after pasting.", sw("send", st.spoken_send, "Send by voice"))}</div>
    <p class="keys">Click a shortcut, then press the key you want: any key${MAC ? " or a combination" : ", a combination or a side button of the mouse"}. Esc keeps the old one.</p>`;
  $$("[data-hk]").forEach((b) => (b.onclick = () => startCapture(b.dataset.hk)));
  $$("[data-clr]").forEach((b) => (b.onclick = () => setKey(b.dataset.clr, "")));
  if ($("#hk-same")) $("#hk-same").onclick = () => setKey("handsfree", S.settings.hotkeys.dictate);
  if (!same) bindSeg("trig", (v) => save((s) => (s.toggle_trigger = v)));
  flag("enter", "enter_stops"); flag("send", "spoken_send");
}
async function setKey(k, v) {
  capturing = null; capKeys = []; capDown.clear();
  const next = structuredClone(S.settings);
  next.hotkeys[k] = v;
  let err = "";
  try { S = await api("settings_set", { settings: next }); } catch (e) { err = String(e); }
  if (page !== "settings" || tab.settings !== "keys") return;
  keys();
  hkError(k, err);
  if (!err) toast("Shortcut saved");
  $(`[data-hk="${k}"]`)?.focus();
}
on("hotkey-progress", (name) => { if (capturing) showCaptureProgress(name); });
on("hotkey-captured", (name) => {
  const k = capturing;
  if (!k) return;
  capturing = null; capKeys = []; capDown.clear();
  resetCaptureButtons();
  if (!name || name === "Esc") return $(`[data-hk="${k}"]`)?.focus();
  if (name.startsWith("!unsafe:")) {
    startCapture(k); // ждём другую клавишу, второй раз нажимать кнопку не нужно
    return hkError(k, `${name.slice(8)} is used for typing, so it needs Ctrl or ${ALT} with it. Press another key.`);
  }
  setKey(k, name);
});
// запасной путь ввода: обычные keydown/keyup окна, если хук клавишу не поймал (и в браузере)
document.addEventListener("keydown", (e) => {
  if (!capturing) return;
  if (e.code === "Escape" || e.key === "Escape") {
    e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation();
    stopCapturing();
    return;
  }
  if (e.repeat) { e.preventDefault(); e.stopImmediatePropagation(); return; }
  const name = codeName(e.code);
  if (!name) return;
  e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation();
  // правый Alt на немецкой и русской раскладке Windows присылает ещё и левый Ctrl
  if (e.code === "AltRight" && !MAC && capDown.delete("ControlLeft")) capKeys = capKeys.filter((x) => x !== "LCtrl");
  capDown.add(e.code);
  if (!capKeys.includes(name)) capKeys.push(name);
  showCaptureProgress(comboOf(capKeys));
}, true);
document.addEventListener("keyup", (e) => {
  if (!capturing || e.code === "Escape" || !capDown.has(e.code)) return;
  e.preventDefault(); e.stopPropagation(); e.stopImmediatePropagation();
  capDown.delete(e.code);
  if (capDown.size) return;
  const combo = comboOf(capKeys), k = capturing;
  stopCapturing();
  if (combo) setKey(k, combo);
}, true);
document.addEventListener("pointerdown", (e) => {
  if (capturing && !e.target.closest("[data-hk]")) stopCapturing();
}, true);
window.addEventListener("blur", () => { if (capturing) stopCapturing(); });
document.addEventListener("visibilitychange", () => { if (document.hidden && capturing) stopCapturing(); });
function appTab() {
  const st = S.settings;
  $("#sb").innerHTML = `<div class="list">
      ${set("Theme", "", seg("thm", st.theme, [["system", "System"], ["dark", "Dark"], ["light", "Light"]]))}
      ${set("Start with " + (MAC ? "macOS" : "Windows"), "", sw("auto", st.autostart, "Start with the system"))}
      ${set("Sounds", "Short tones when listening starts and stops.", sw("snd", st.sounds, "Sounds"))}
      ${set("Pill while waiting", "A thin line at the edge of the screen. Hidden in full-screen apps.", sw("idle", st.pill_idle, "Pill while waiting"))}
      ${set("Pill position", "", seg("pos", st.pill_position, [["bottom", "Bottom"], ["raised", "Raised"], ["high", "High"]]))}</div>
    <div class="list block">
      ${set("Paste where I started", "If you switch windows while speaking, the text still goes to the first one.", sw("start", st.paste_to_start, "Paste where I started"))}
      ${set("Continue the text in the field", `Voxly looks at the words before the cursor to add a space and choose a capital letter. They stay on this ${PC}.`, sw("cont", st.continue_text, "Continue the text in the field"))}
      ${set("Leave the text in the clipboard", "Off: Voxly puts back what you had copied before.", sw("keep", st.keep_clipboard, "Leave the text in the clipboard"))}</div>
    <div class="list block" id="upd"></div>`;
  bindSeg("thm", (v) => save((s) => (s.theme = v)));
  bindSeg("pos", (v) => save((s) => (s.pill_position = v)));
  flag("auto", "autostart"); flag("snd", "sounds"); flag("idle", "pill_idle"); flag("keep", "keep_clipboard"); flag("start", "paste_to_start"); flag("cont", "continue_text");
  update();
}
// one button in the sidebar: checks, downloads, installs
function sideUpdate(u) {
  const b = $("#upbtn"), ready = u.state === "ready";
  const label = { idle: "Check for updates", checking: "Checking…", latest: "Up to date", downloading: `Downloading ${u.version}…`, ready: `Update to ${u.version}`, error: "Check again" }[u.state];
  b.hidden = !u.enabled;
  b.disabled = ["checking", "downloading"].includes(u.state);
  b.classList.toggle("ready", ready);
  b.title = u.error || (u.state === "latest" ? "Check for updates" : label);
  b.setAttribute("aria-label", label);
  b.innerHTML = `${icon("refresh-cw", 17)}<span>${esc(label)}</span>`;
  b.onclick = () => api(ready ? "update_install" : "update_check").catch(fail);
}
async function update(u) {
  u = u || (await api("update_status"));
  if (!u) return;
  sideUpdate(u);
  const box = $("#upd");
  if (!box) return;
  const text = u.enabled ? { idle: "Voxly looks for new versions by itself.", checking: "Checking…", latest: "This is the latest version.", downloading: `Downloading ${esc(u.version)}…`, ready: `Version ${esc(u.version)} is ready. It installs when you quit Voxly.`, error: "The update didn't work. Voxly tries again later." }[u.state] : "This build is updated by hand.";
  box.innerHTML = set(`Voxly ${esc(u.current)}`, text, u.enabled ? `<button class="btn ${u.state === "ready" ? "primary" : ""}" id="ugo" ${["checking", "downloading"].includes(u.state) ? "disabled" : ""}>${u.state === "ready" ? "Restart now" : "Check for updates"}</button>` : "");
  if ($("#ugo")) $("#ugo").onclick = () => api(u.state === "ready" ? "update_install" : "update_check").catch(fail);
}
async function groqTab() {
  S = await api("state");
  if (!$("#sb") || tab.settings !== "groq") return;
  const names = { "whisper-large-v3": "Speech, accurate", "whisper-large-v3-turbo": "Speech, fast", "qwen/qwen3.8-27b": "Text, first choice", "openai/gpt-oss-120b": "Text, second", "openai/gpt-oss-20b": "Text, third" };
  const rows = [...S.limits.listen, ...S.limits.edit].map((l) => `<span>${names[l.model] || esc(l.model)}</span><span class="meter still"><i style="width:${l.left === null ? 0 : Math.round((l.left / l.limit) * 100)}%"></i></span><span class="num">${l.left === null ? "not used yet" : `${l.left} of ${l.limit}`}</span>`).join("");
  $("#sb").innerHTML = `<div class="list">
      ${set(S.has_key ? "Your key is saved" : "No key yet", S.has_key ? `It is stored in ${VAULT} and never shown again.` : S.own_ready ? "Add one for other languages and for tidying up long texts." : "Voxly needs a free Groq key to recognize speech.", `<button class="btn" id="getkey">${icon("external-link", 14)}Get a key</button>${S.has_key ? `<button class="btn danger" id="rmkey">Remove</button>` : ""}`)}
      <div class="set col"><form class="adder" id="kf" style="margin:0;max-width:none"><input class="input" id="newkey" type="password" autocomplete="off" spellcheck="false" placeholder="${S.has_key ? "Paste a new key to replace it" : "gsk_…"}" aria-label="Groq key"><button class="btn primary" id="setkey">Save key</button></form><div class="err-text" id="keyerr" role="alert"></div></div></div>
    <div class="list block"><div class="set col"><div class="t">Free requests left</div><div class="d">Groq counts each model separately over the last 24 hours. When one runs out, Voxly switches to the next.</div><div class="quota">${rows}</div></div></div>`;
  $("#getkey").onclick = () => api("open_url", { url: "https://console.groq.com/keys" });
  if ($("#rmkey")) $("#rmkey").onclick = () => confirmBox("Remove the Groq key?", S.own_ready ? "Voxly keeps recognizing Russian and English by itself. Other languages need a key." : "Voxly can't recognize speech until you add a key again.", "Remove key", async () => { S = await api("key_clear"); groqTab(); });
  $("#kf").onsubmit = async (e) => {
    e.preventDefault();
    const b = $("#setkey");
    b.disabled = true; b.textContent = "Checking…"; $("#keyerr").textContent = "";
    try { S = await api("key_set", { key: $("#newkey").value }); toast("Key saved"); groqTab(); } catch (x) { $("#keyerr").textContent = String(x); b.disabled = false; b.textContent = "Save key"; }
  };
}
function data() {
  const st = S.settings;
  $("#sb").innerHTML = `<div class="list">
      ${set("Save history", `Only on this ${PC}.`, sw("hist", st.store_history, "Save history"))}
      ${set("Delete history after", "", `<select class="input" id="ret" aria-label="Delete history after">${opts([[0, "Never"], [1, "1 day"], [7, "7 days"], [30, "30 days"], [90, "90 days"]], st.retention_days)}</select>`)}
      ${set("Save recordings", "Lets you listen again. Failed dictations are always saved until you retry or delete them.", sw("aud", st.store_audio, "Save recordings"))}</div>
    <div class="list block"><div class="set col"><div class="t">What leaves this ${PC}</div><table><tr><td>Your voice</td><td>To Groq, to be turned into text.</td></tr><tr><td>The text and your word list</td><td>To Groq, when “Fix punctuation and wording” is on.</td></tr><tr><td>Update check</td><td>To GitHub, without any data about you.</td></tr><tr><td>Everything else</td><td>Stays here. No account, no statistics, no ads.</td></tr></table></div></div>
    <div class="list block">
      ${set("Settings file", "Styles, dictionary, snippets and shortcuts. The key is not included.", `<button class="btn" id="exp">Export</button><button class="btn" id="imp">Import</button><input type="file" id="file" accept=".json,application/json" hidden>`)}
      ${set("Reset settings", "Back to the defaults. Your dictionary, snippets and history stay.", `<button class="btn" id="rst">Reset</button>`)}
      ${set("Delete everything", "History, recordings, dictionary, snippets, settings and the Groq key.", `<button class="btn danger" id="wipe">Delete everything</button>`)}</div>
    <p class="keys path">${esc(S.dir)}</p>`;
  $("#hist").onchange = (e) => {
    if (e.target.checked) return save((s) => (s.store_history = true));
    e.target.checked = true;
    confirmBox("Turn off history?", `New dictations won't be saved, and the history on this ${PC} is deleted.`, "Turn off and delete", () => save((s) => (s.store_history = false)).then(viewSettings));
  };
  flag("aud", "store_audio");
  $("#ret").onchange = (e) => save((s) => (s.retention_days = Number(e.target.value)));
  $("#exp").onclick = () => api("settings_export").then((p) => toast(`Saved to ${p}`, null, null, 5000)).catch(fail);
  $("#imp").onclick = () => $("#file").click();
  $("#file").onchange = async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    const text = await f.text();
    e.target.value = "";
    confirmBox("Import settings?", `Your current styles, dictionary, snippets and shortcuts are replaced by “${f.name}”.`, "Import", async () => { S = await api("settings_import", { text }); applyTheme(); toast("Settings imported"); viewSettings(); });
  };
  $("#rst").onclick = () => confirmBox("Reset settings?", "Shortcuts, styles and options go back to the defaults. Dictionary, snippets, history and the key stay.", "Reset", async () => { S = await api("settings_reset"); applyTheme(); toast("Settings reset"); viewSettings(); });
  $("#wipe").onclick = () => confirmBox("Delete everything?", `Voxly forgets everything it saved on this ${PC}, including your Groq key. This can't be undone.`, "Delete everything", async () => { S = await api("wipe"); applyTheme(); go("home"); onboarding(0); });
}

// ---------- microphone check ----------
let micTimer = 0, micBtn = null, micRun = 0;
async function startMic(device, bar, btn) {
  const run = ++micRun;
  try { await api("mic_start", { device }); } catch (e) { return fail(e); }
  if (run !== micRun) return;
  micBtn = btn; if (btn) btn.textContent = "Stop";
  const t0 = Date.now();
  micTimer = setInterval(async () => {
    const v = await api("mic_level");
    if (bar) bar.style.width = Math.min(100, v * 260) + "%";
    if (btn && Date.now() - t0 > 15000) stopMic();
  }, 60);
}
function stopMic() {
  micRun++;
  if (!micTimer) return;
  clearInterval(micTimer); micTimer = 0;
  api("mic_stop");
  if (micBtn && micBtn.isConnected) micBtn.textContent = "Test";
  $$(".meter:not(.still) i").forEach((i) => (i.style.width = "0"));
}

// ---------- dialogs ----------
let back = null;
function dialog(html, onEsc) {
  if (!$("#layer").innerHTML) back = document.activeElement;
  $("#layer").innerHTML = `<div class="scrim"><div class="modal" role="dialog" aria-modal="true" aria-labelledby="mt">${html}</div></div>`;
  $(".app").inert = true;
  $(".scrim").onkeydown = (e) => { if (e.key === "Escape" && onEsc) { e.stopPropagation(); onEsc(); } };
}
function closeDialog() { $("#layer").innerHTML = ""; $(".app").inert = false; if (back && back.isConnected) back.focus(); back = null; }
function confirmBox(title, text, ok, fn) {
  dialog(`<h2 id="mt">${esc(title)}</h2><p>${esc(text)}</p><div class="foot"><button class="btn" id="mc">Cancel</button><button class="btn primary" id="mo">${esc(ok)}</button></div>`, closeDialog);
  $("#mc").onclick = closeDialog;
  $("#mo").onclick = () => { closeDialog(); Promise.resolve(fn()).catch(fail); };
  $("#mc").focus();
}

// ---------- first run: key, microphone, first sentence ----------
let step = 0;
function onboarding(n = 0) {
  step = n;
  stopMic();
  const h = S.settings.hotkeys;
  const bodies = [
    `<h2 id="mt">Set up speech recognition</h2><p>One of these is enough. Both together work best.</p><div class="list" id="own" style="margin:14px 0"></div>
     <p><b>Groq</b> recognizes all other languages and tidies up long texts. Create a free key and paste it here. It is stored in ${VAULT}.</p>
     <form class="adder" id="of" style="max-width:none"><input class="input" style="margin:0" id="okey" type="password" autocomplete="off" spellcheck="false" placeholder="gsk_…" aria-label="Groq key"><button type="button" class="btn" style="height:36px" id="oget">${icon("external-link", 14)}Get a key</button></form><div class="err-text" id="oerr" role="alert"></div>${S.has_key ? `<div class="ok-text">A key is already saved. You can continue.</div>` : ""}`,
    `<h2 id="mt">Microphone and languages</h2><p>Say something. The bar should move.</p><div class="meter" style="margin-top:14px"><i id="olvl"></i></div>
     <select class="input" id="omic" aria-label="Microphone">${opts([["", "System default microphone"], ...S.mics.map((m) => [m, m])], S.settings.microphone)}</select><p style="margin-top:18px">Which languages do you speak?</p>${langChips("olangs")}`,
    `<h2 id="mt">Say your first sentence</h2><p>Click into the box, hold ${keyLabel(h.dictate)}, speak and release.</p><textarea class="input" id="otry" rows="4" aria-label="Try dictation here"></textarea><div class="ok-text" id="ook" role="status"></div>
     <p style="margin-top:14px">It works the same in every app. ${tapWord()} the key to speak with your hands free. Voxly stays in the ${MAC ? "menu bar" : "tray"} when you close this window.</p>`,
  ];
  dialog(`<div class="steps">Step ${n + 1} of 3</div>${bodies[n]}<div class="foot">${n ? `<button class="btn far" id="oback">Back</button>` : ""}<button class="btn primary" id="onext">${n === 2 ? "Start using Voxly" : "Continue"}</button></div>`);
  if (n) $("#oback").onclick = () => onboarding(n - 1);
  if (n === 0) { ownRow(); $("#oget").onclick = () => api("open_url", { url: "https://console.groq.com/keys" }); $("#of").onsubmit = (e) => { e.preventDefault(); $("#onext").click(); }; $("#okey").focus(); }
  if (n === 1) { startMic($("#omic").value, $("#olvl"), null); bindLangs("olangs"); $("#omic").onchange = (e) => { stopMic(); save((s) => (s.microphone = e.target.value), true); startMic(e.target.value, $("#olvl"), null); }; }
  if (n === 2) $("#otry").focus();
  $("#onext").onclick = async () => {
    const b = $("#onext");
    if (n === 0) {
      const k = $("#okey").value.trim();
      if (!k && !S.has_key && !(ownState && (ownState.installed || ownState.busy))) { $("#oerr").textContent = "Download the speech model or paste a Groq key to continue."; return $("#okey").focus(); }
      if (k) {
        b.disabled = true; b.textContent = "Checking…";
        try { S = await api("key_set", { key: k }); } catch (e) { $("#oerr").textContent = String(e); b.disabled = false; b.textContent = "Continue"; return; }
      }
    }
    if (n < 2) return onboarding(n + 1);
    S = await api("onboarded");
    closeDialog(); go("home");
  };
}

// ---------- events ----------
on("history-changed", () => {
  if ($("#ook")) $("#ook").textContent = "It works. This is all you need to know.";
  if (opened.id || $("#layer").innerHTML) return; // never close an editor under the user's hands
  if (page === "home") viewHome();
  if (page === "history") fillHistory();
});
on("settings-changed", async () => { S = await api("state"); applyTheme(); });
on("update-status", (u) => { update(u); if (page === "home" && u.state === "ready" && !opened.id) viewHome(); });
// macOS: the notice about Accessibility goes away as soon as the permission is there
setInterval(async () => {
  if (!S || !S.perms || S.perms.accessibility || document.hidden) return;
  S = await api("state");
  if (S.perms.accessibility && page === "home" && !$("#layer").innerHTML) viewHome();
}, 2000);

const VIEWS = { home: viewHome, history: viewHistory, dictionary: viewDictionary, writing: viewWriting, settings: viewSettings };

(async function boot() {
  S = await api("state");
  for (const [id, ic, s, action] of [["w-min", "minus", 16, "min"], ["w-max", "square", 13, "max"], ["w-close", "x", 16, "close"]]) { $("#" + id).innerHTML = icon(ic, s); $("#" + id).onclick = () => { api("win", { action }); }; }
  $("#theme").onclick = () => save((s) => (s.theme = document.documentElement.dataset.theme === "dark" ? "light" : "dark"), true);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => S.settings.theme === "system" && applyTheme());
  applyTheme();
  const [p, sub] = location.hash.slice(1).split("/");
  go(p || "home", sub);
  update().catch(() => {});
  if (!S.settings.onboarded || !(S.has_key || S.own_ready)) onboarding(0);
  document.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || $("#layer").innerHTML) return;
    if (/^[1-5]$/.test(e.key)) { e.preventDefault(); go(PAGES[e.key - 1][0]); }
    if (e.key.toLowerCase() === "f") { e.preventDefault(); if (page !== "history") go("history"); $("#q")?.focus(); }
  });
})();
