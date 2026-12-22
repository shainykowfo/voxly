// Agent page (stage 3, 0.3): providers, keys, eyes (UI Automation), browser tabs via CDP.
// Uses helpers from app.js: api, $, $$, esc, icon, sw, seg, bindSeg, save, toast, keyLabel, confirmBox.
const AGENT_TOOLS = [
  ["read_ui", "Read UI", "Reads the active window's controls with names and screen coordinates."],
  ["click", "Click", "Clicks a control by id or a screen point (left, right, middle, double); Send/Delete/Buy buttons ask first."],
  ["type", "Type", "Types or replaces text in a field after checking it is not a password."],
  ["scroll", "Scroll", "Scrolls the page or list with the mouse wheel at an element or the centre of the active window."],
  ["drag", "Drag", "Drags the mouse for scrollbars, sliders, text selection and moving items."],
  ["browser_tabs", "List browser tabs", "Sees open Brave, Chrome and Edge tabs with titles and URLs."],
  ["browser_open", "Open browser tabs", "Opens a URL in a new tab and returns its id."],
  ["browser_switch", "Switch browser tabs", "Brings a matching tab to the front."],
  ["browser_close", "Close browser tabs", "Shows the list of tabs to confirm before closing any."],
  ["open_app", "Open apps", "Starts installed apps by name."], ["open_url", "Open websites", "Opens links in your browser."],
  ["open_path", "Open files and folders", "Downloads, Documents, any path."], ["find_files", "Find files", "Searches file names in your folders."],
  ["web_search", "Search the web", "Reads the top results and names the sources."], ["remind", "Reminders", "Windows notification at a time you say."],
  ["note", "Notes in Obsidian", "Creates a new Markdown note in your notes folder."], ["insert_text", "Insert text", "Pastes into the window you were in."],
  ["press_keys", "Press keys", "Enter, Delete and Alt+F4 need your confirmation."], ["window", "Manage windows", "Closing a window needs your confirmation."],
  ["list_windows", "List windows", "Reads open window titles."], ["end_process", "End processes", "Always asks first."],
  ["extension", "Extensions", "Clipboard history, color picker, processes, keep awake."],
  ["screenshot", "Screenshots", "Only when “Let the agent see the screen” is on and the model has vision."],
];
const AGENT_PROVIDERS = [
  ["chatgpt", "ChatGPT plan (Codex)", "default"],
  ["groq", "Groq", "openai/gpt-oss-120b"],
  ["openrouter", "OpenRouter", "anthropic/claude-sonnet-4.6"],
  ["openai", "OpenAI", "gpt-4.1"],
  ["anthropic", "Anthropic", "claude-sonnet-4-6"],
  ["gemini", "Gemini", "gemini-2.5-flash"],
  ["ollama", "Ollama (local)", "qwen3:8b"],
];
const AGENT_MODELS = {
  chatgpt: ["default", "gpt-6-luna", "gpt-5.6-luna", "gpt-5.6-terra"],
  groq: ["openai/gpt-oss-120b", "openai/gpt-oss-20b", "qwen/qwen3.8-27b"],
  openrouter: ["anthropic/claude-sonnet-4.6", "anthropic/claude-opus-4.6", "anthropic/claude-haiku-4.5", "google/gemini-3.5-flash", "google/gemini-3.1-pro-preview", "openai/gpt-5"],
  openai: ["gpt-5", "gpt-5-mini", "gpt-4.1", "gpt-4o"],
  anthropic: ["claude-sonnet-4-6", "claude-opus-4-6", "claude-haiku-4-5"],
  gemini: ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-3-flash-preview", "gemini-3-pro-preview"],
  ollama: ["qwen3:8b", "qwen3:14b", "llama3.1:8b", "llama3.2:3b", "mistral:7b"],
};
const AGENT_KEY_URL = {
  groq: "https://console.groq.com/keys",
  openrouter: "https://openrouter.ai/keys",
  openai: "https://platform.openai.com/api-keys",
  anthropic: "https://console.anthropic.com/settings/keys",
  gemini: "https://aistudio.google.com/apikey",
};
const AGENT_KEY_HINT = { groq: "gsk_…", openrouter: "sk-or-…", openai: "sk-…", anthropic: "sk-ant-…", gemini: "AIza…" };
let taskQ = "";
window.AgentView = async function () {
  const st = S.settings, ag = st.agent;
  const provider = AGENT_PROVIDERS.some(([id]) => id === ag.provider) ? ag.provider : "groq";
  const pInfo = AGENT_PROVIDERS.find(([id]) => id === provider);
  const pLabel = pInfo[1];
  const model = (ag.model || pInfo[2]).trim();
  const hasKey = provider === "ollama" || (S.keys && S.keys[provider]) || (provider === "groq" && S.has_key);
  const browser = S.browser;
  const r = await api("tasks", { q: taskQ });
  const opt = (v, l, cur) => `<option value="${esc(v)}" ${String(v) === String(cur) ? "selected" : ""}>${esc(l)}</option>`;
  let codex = null;
  if (provider === "chatgpt") { try { codex = await api("codex_status"); } catch { codex = { status: "unknown" }; } }
  const CODEX_TEXT = { chatgpt: ["Signed in with ChatGPT", `Voxly plans with your ChatGPT plan${codex && codex.plan ? ` (${esc(codex.plan)})` : ""} through the Codex CLI. No API key; Codex's own tools stay off — it can only use Voxly's tools.`], "signed-out": ["Codex CLI is not signed in", "Click Sign in, choose “Sign in with ChatGPT” in the browser, then come back."], missing: ["Codex CLI is not installed", "Install it once: npm i -g @openai/codex — then sign in with ChatGPT."], "api-key": ["Codex uses an API key", "Codex is signed in with an API key, not a ChatGPT plan. Run codex login to switch."], unknown: ["Codex status unknown", "Could not check the Codex CLI."] };
  const keyRow = provider === "chatgpt"
    ? `<div class="settings-row"><div class="grow"><div class="t">${CODEX_TEXT[codex.status] ? CODEX_TEXT[codex.status][0] : codex.status}</div><div class="d">${(CODEX_TEXT[codex.status] || CODEX_TEXT.unknown)[1]}</div></div><div class="ctl">${codex.status === "chatgpt" ? `<span class="tag ok">${icon("check", 13)} Ready</span>` : `<button class="btn sm primary" id="cxlogin">Sign in</button>`}</div></div>`
    : provider === "ollama"
    ? `<div class="settings-row"><div class="grow"><div class="t">No key needed</div><div class="d">Ollama runs on this PC at 127.0.0.1:11434. Start it and pull a tool-capable model before running tasks.</div></div><div class="ctl"><button class="btn sm" id="acheck">Check Ollama</button></div></div>`
    : `<div class="settings-row"><div class="grow"><div class="t">${hasKey ? `${pLabel} key saved` : `No ${pLabel} key`}</div><div class="d">${hasKey ? "Stored in Windows Credential Manager. Voxly never shows it." : `${pLabel} key is needed for the agent on this provider.`}</div></div>
        <div class="ctl">${AGENT_KEY_URL[provider] ? `<button class="btn sm" id="agetkey">${icon("external-link", 14)} Get a key</button>` : ""}${hasKey ? `<button class="btn sm danger" id="armkey">Remove</button>` : ""}</div></div>
      <div class="settings-row"><div class="grow"><input class="input" id="akey" type="password" autocomplete="off" spellcheck="false" placeholder="${hasKey ? "Paste a new key to replace it" : esc(AGENT_KEY_HINT[provider] || "API key")}" aria-label="${esc(pLabel)} API key"><div class="err-text" id="akeyerr"></div></div><div class="ctl" style="align-self:flex-start"><button class="btn primary" id="akeybtn">Save key</button></div></div>`;
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>Agent</h1><p>Hold ${keyLabel(st.hotkeys.agent)} and say what to do, or start with “Voxly, …” while dictating. Voxly reads the screen, acts, checks the result — and asks before it sends, closes or ends anything.</p></div>
      <button class="btn" id="panel">${icon("list-checks", 15)} Task panel</button></div>
    <div class="toolbar"><div class="search" style="flex:1">${icon("bot", 16)}<input class="input" id="ask" placeholder="Type a task, e.g. “find the invoice PDF from last week”" aria-label="Task for Voxly"></div><button class="btn primary" id="run">Run</button></div>
    <div class="section"><header><h2>Recent tasks</h2><div class="search" style="width:240px">${icon("search", 15)}<input class="input" id="tq" placeholder="Search tasks" value="${esc(taskQ)}" aria-label="Search tasks"></div></header>
      <div class="list" id="tl">${r.tasks.length ? r.tasks.slice(0, 30).map((t) => `
        <div class="row"><div class="grow"><div class="t" style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(t.prompt)}</div>
          <div class="d" style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${t.status === "error" ? `<span style="color:var(--danger)">${esc(t.answer)}</span>` : esc(t.answer || "—")}</div></div>
          <span class="tag">${t.steps.length} step${t.steps.length === 1 ? "" : "s"}</span><span class="faint" style="font-size:12px;width:92px;text-align:right">${new Date(t.ts).toLocaleString("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })}</span>
          <button class="icon-btn" data-del="${t.id}" title="Delete">${icon("trash-2", 15)}</button></div>`).join("") : `<div class="empty"><b>${taskQ ? "No matches" : "No tasks yet"}</b>${taskQ ? "" : "Try “remind me to call the tax office at 15:00”."}</div>`}</div></div>
    ${r.reminders.length ? `<div class="section"><header><h2>Reminders</h2></header><div class="list">${r.reminders.map((m) => `<div class="row" style="min-height:52px">${icon("bell", 16)}<div class="grow">${esc(m.text)}</div><span class="faint" style="font-size:12px">${new Date(m.at).toLocaleString("en-GB", { weekday: "short", hour: "2-digit", minute: "2-digit" })}</span><button class="icon-btn" data-rem="${m.at}" title="Delete">${icon("x", 15)}</button></div>`).join("")}</div></div>` : ""}
    <div class="section"><header><h2>Settings</h2><span class="faint" style="font-size:12px">Agent only · dictation stays on Groq Whisper</span></header><div class="list">
      <div class="settings-row"><div class="grow"><div class="t">Provider</div><div class="d">Where the agent's model runs. Best: your ChatGPT plan through the Codex CLI (no key). API keys live in Windows Credential Manager.</div></div><div class="ctl"><select class="input" id="aprov">${AGENT_PROVIDERS.map(([id, label]) => opt(id, label, provider)).join("")}</select></div></div>
      <div class="settings-row"><div class="grow"><div class="t">Model</div><div class="d">Any tool-calling model id from ${esc(pLabel)}.${provider === "groq" ? " Falls back to the next Groq model when rate-limited." : ""}</div></div><div class="ctl"><input class="input mono" id="am" list="amlist" style="width:280px" value="${esc(model)}" placeholder="${esc(pInfo[2])}" aria-label="Agent model"><datalist id="amlist">${(AGENT_MODELS[provider] || []).map((m) => `<option value="${esc(m)}"></option>`).join("")}</datalist></div></div>
      ${keyRow}
      <div class="settings-row"><div class="grow"><div class="t">Browser tabs</div><div class="d">${browser ? `Connected: ${esc(browser.name)} · DevTools port ${esc(browser.port)}. Voxly can list, open, switch and close tabs — closing always asks first.` : "Not connected. Start Brave (or Chrome/Edge) once with <span class=\"mono\">--remote-debugging-port=9222</span> to let Voxly list and close tabs. Without it, Voxly can still open pages."}</div></div><div class="ctl"><button class="btn sm" id="bcheck">Check</button></div></div>
      <div class="settings-row"><div class="grow"><div class="t">Step limit</div><div class="d">Voxly stops after this many tool calls.</div></div><div class="ctl"><select class="input" id="ms" style="width:120px">${[5, 10, 15, 25].map((n) => opt(n, n + " steps", ag.max_steps)).join("")}</select></div></div>
      <div class="settings-row"><div class="grow"><div class="t">Let the agent see the screen</div><div class="d">Each step sends a screenshot of the screen you are working on to ${esc(pLabel)}, so it can see apps without accessible controls. Turn off to send only the list of on-screen controls.</div></div><div class="ctl">${sw("shot", ag.screenshot, "Screenshot context")}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Notes folder</div><div class="d">New notes go here.</div></div><div class="ctl"><input class="input" id="nd" style="width:320px" value="${esc(ag.notes_dir)}" aria-label="Notes folder"></div></div>
    </div></div>
    <div class="section"><header><h2>Tools</h2></header><div class="list">${AGENT_TOOLS.map(([id, t, d]) => `<div class="settings-row"><div class="grow"><div class="t">${t}</div><div class="d">${d}</div></div><div class="ctl">${sw("tool-" + id, !ag.disabled_tools.includes(id), t)}</div></div>`).join("")}</div></div>
    <div class="section"><header><h2>Your MCP servers</h2><span class="faint" style="font-size:12px">Each tool: Auto, Ask or Deny</span></header>
      <div class="list" id="mcpl">${ag.mcp.length ? ag.mcp.map((m, i) => `
        <div class="settings-row"><div class="grow"><div class="t">${esc(m.name)}</div><div class="d mono" style="font-size:12px">${esc([m.command, ...m.args].join(" "))}</div><div id="mt-${i}"></div></div>
          <div class="ctl"><button class="btn sm" data-test="${i}">Test</button>${sw("mcp-" + i, m.enabled, "Enabled")}<button class="icon-btn" data-rm="${i}" title="Remove">${icon("trash-2", 15)}</button></div></div>`).join("") : `<div class="empty"><b>No servers</b>Add one below — for example a filesystem or Notion MCP server.</div>`}</div>
      <div class="add-row" style="grid-template-columns:160px 1fr auto;margin-top:12px"><input class="input" id="mn" placeholder="Name" aria-label="Server name"><input class="input mono" id="mc" placeholder="Command, e.g. npx -y @modelcontextprotocol/server-filesystem C:\\Users\\me\\Documents" aria-label="Command"><button class="btn" id="madd">${icon("plus", 14)} Add</button></div>
    </div>`;
  const runTask = async () => { const p = $("#ask").value.trim(); if (!p) return $("#ask").focus(); try { await api("agent_run", { prompt: p }); $("#ask").value = ""; toast("Task started"); } catch (e) { toast(String(e)); } };
  $("#run").onclick = runTask;
  $("#ask").onkeydown = (e) => e.key === "Enter" && runTask();
  $("#panel").onclick = () => api("tasks_show");
  let tt = 0;
  $("#tq").oninput = (e) => { taskQ = e.target.value; clearTimeout(tt); tt = setTimeout(() => AgentView().then(() => { const i = $("#tq"); i.focus(); i.setSelectionRange(i.value.length, i.value.length); }), 200); };
  $$("[data-del]").forEach((b) => (b.onclick = async () => { await api("task_delete", { id: Number(b.dataset.del) }); AgentView(); }));
  $$("[data-rem]").forEach((b) => (b.onclick = async () => { await api("reminder_delete", { at: Number(b.dataset.rem) }); AgentView(); }));
  $("#aprov").onchange = (e) => {
    const next = AGENT_PROVIDERS.find(([id]) => id === e.target.value) || AGENT_PROVIDERS[0];
    save((s) => { s.agent.provider = next[0]; s.agent.model = next[2]; s.agent.picked = true; }).then(AgentView);
  };
  $("#am").onchange = (e) => save((s) => (s.agent.model = e.target.value.trim() || pInfo[2]));
  $("#ms").onchange = (e) => save((s) => (s.agent.max_steps = Number(e.target.value)));
  $("#shot").onchange = (e) => save((s) => (s.agent.screenshot = e.target.checked));
  $("#nd").onchange = (e) => save((s) => (s.agent.notes_dir = e.target.value.trim()));
  if ($("#cxlogin")) $("#cxlogin").onclick = async () => { try { await api("codex_login"); toast("Finish the sign-in in the browser, then press Check"); } catch (e) { toast(String(e)); } };
  if ($("#agetkey")) $("#agetkey").onclick = () => api("open_url", { url: AGENT_KEY_URL[provider] });
  if ($("#armkey")) $("#armkey").onclick = () => confirmBox(`Remove the ${pLabel} key?`, `The agent will not run on ${pLabel} until you add a key again.`, "Remove key", async () => { try { await api("key_clear", { provider }); S = await api("state"); AgentView(); } catch (e) { toast(String(e)); } });
  if ($("#akeybtn")) $("#akeybtn").onclick = async () => {
    const k = $("#akey").value.trim();
    $("#akeyerr").textContent = "";
    $("#akeybtn").disabled = true; $("#akeybtn").textContent = "Checking…";
    try { await api("key_set", { provider, key: k }); S = await api("state"); toast(`${pLabel} key saved`); AgentView(); }
    catch (e) { $("#akeyerr").textContent = String(e); $("#akeybtn").disabled = false; $("#akeybtn").textContent = "Save key"; }
  };
  if ($("#acheck")) $("#acheck").onclick = async () => {
    const b = $("#acheck"); b.disabled = true; b.textContent = "Checking…";
    try { await api("key_set", { provider: "ollama", key: "" }); toast("Ollama is running"); } catch (e) { toast(String(e)); }
    b.disabled = false; b.textContent = "Check Ollama";
  };
  $("#bcheck").onclick = async () => { S = await api("state"); toast(S.browser ? `${S.browser.name} · port ${S.browser.port}` : "No DevTools port found"); AgentView(); };
  AGENT_TOOLS.forEach(([id]) => ($("#tool-" + id).onchange = (e) => save((s) => { s.agent.disabled_tools = s.agent.disabled_tools.filter((x) => x !== id); if (!e.target.checked) s.agent.disabled_tools.push(id); })));
  ag.mcp.forEach((m, i) => {
    $("#mcp-" + i).onchange = (e) => save((s) => (s.agent.mcp[i].enabled = e.target.checked));
    $(`[data-rm="${i}"]`).onclick = () => confirmBox(`Remove ${m.name}?`, "Voxly stops using this MCP server.", "Remove", () => save((s) => s.agent.mcp.splice(i, 1)).then(AgentView));
    $(`[data-test="${i}"]`).onclick = async (ev) => {
      const box = $("#mt-" + i);
      ev.target.textContent = "Testing…";
      try {
        const tools = await api("mcp_test", { server: m });
        const pol = (n) => (m.policy.find(([t]) => t === n) || [n, "ask"])[1];
        box.innerHTML = `<div style="margin-top:10px;display:flex;flex-direction:column;gap:6px">${tools.map((t, k) => `<div style="display:flex;align-items:center;gap:10px"><span class="mono" style="font-size:12px;flex:1">${esc(t.name)}</span>${seg(`pol-${i}-${k}`, pol(t.name), [["auto", "Auto"], ["ask", "Ask"], ["deny", "Deny"]])}</div>`).join("") || '<span class="faint">No tools</span>'}</div>`;
        tools.forEach((t, k) => bindSeg(`pol-${i}-${k}`, (v) => save((s) => { const p = s.agent.mcp[i].policy.filter(([n]) => n !== t.name); p.push([t.name, v]); s.agent.mcp[i].policy = p; }, true)));
        ev.target.textContent = `${tools.length} tools`;
      } catch (e) { box.innerHTML = `<div class="err-text">${esc(e)}</div>`; ev.target.textContent = "Test"; }
    };
  });
  $("#madd").onclick = () => {
    const name = $("#mn").value.trim(), line = $("#mc").value.trim();
    if (!name || !line) return (name ? $("#mc") : $("#mn")).focus();
    const parts = line.match(/"[^"]*"|\S+/g).map((p) => p.replace(/^"|"$/g, ""));
    save((s) => s.agent.mcp.push({ name, command: parts[0], args: parts.slice(1), env: [], enabled: true, policy: [] })).then(AgentView);
  };
};
