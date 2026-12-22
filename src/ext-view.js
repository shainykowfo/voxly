// Extensions page (stage 4). Helpers from app.js: api, $, $$, esc, icon, sw, seg, bindSeg, save, toast, keyLabel, confirmBox, startCapture.
const EXT = [
  { id: "clipboard", hk: "clipboard", name: "Clipboard history", ic: "clipboard-list", say: "“Voxly, clipboard”", desc: `Text, links and images you copy, searchable and grouped by day. Kept on this ${PC} only. Password managers' entries are skipped.` },
  { id: "color", hk: "color", name: "Color picker", ic: "pipette", say: "“Voxly, color picker”", desc: "Click any pixel on screen and the color is copied in the format you choose." },
  { id: "awake", hk: "awake", name: "Keep awake", ic: "coffee", say: "“Voxly, keep awake until six”", desc: "Stops the computer from sleeping or turning off the screen while you need it." },
  { id: "processes", hk: "processes", name: "Processes", ic: "cpu", say: "“Voxly, processes”", desc: "What uses your CPU and memory right now. Ending an app always asks first." },
];
window.ExtView = async function () {
  const st = S.settings, e = st.ext;
  let es = { awake: { mode: "", label: "" }, colors: [], clips: 0 };
  try { es = await api("ext_state"); } catch { }
  const fmt = e.color_format;
  const hk = (k) => `<button class="btn sm capture" data-hk="${k}">${st.hotkeys[k] ? keyLabel(st.hotkeys[k]) : `<span class="faint">Set shortcut</span>`}</button>${st.hotkeys[k] ? `<button class="icon-btn" data-clr="${k}" title="Remove shortcut">${icon("x", 15)}</button>` : ""}`;
  const body = {
    clipboard: () => `
      <div class="settings-row"><div class="grow"><div class="t">Keep items for</div></div><div class="ctl">${seg("ckeep", e.clipboard_keep, [["day", "1 day"], ["week", "7 days"], ["month", "30 days"]])}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Enter in the list</div><div class="d">${MAC ? "Cmd" : "Ctrl"}+Enter does the other one.</div></div><div class="ctl">${seg("center", e.clipboard_enter, [["paste", "Paste"], ["copy", "Copy"]])}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">${es.clips} items saved</div></div><div class="ctl"><button class="btn sm" data-open="clipboard">Open</button><button class="btn sm" id="cclear" ${es.clips ? "" : "disabled"}>Clear history</button></div></div>`,
    color: () => `
      <div class="settings-row"><div class="grow"><div class="t">Copy as</div></div><div class="ctl">${seg("cfmt", fmt, [["hex", "HEX"], ["rgb", "RGB"], ["hsl", "HSL"], ["oklch", "OKLCH"]])}</div></div>
      <div class="settings-row"><div class="grow"><div class="t">Recent colors</div><div class="d">${es.colors.length ? "Click to copy." : "Colors you pick show up here."}</div>
        ${es.colors.length ? `<div class="swatches">${es.colors.map((c) => `<button class="sw-c" data-hex="${esc(c)}" style="background:${esc(c)}" title="${esc(c)}" aria-label="Copy ${esc(c)}"></button>`).join("")}</div>` : ""}</div>
        <div class="ctl"><button class="btn sm" id="pick">${icon("pipette", 14)} Pick color</button></div></div>`,
    awake: () => `
      <div class="settings-row"><div class="grow"><div class="t">${esc(es.awake.label || "Keep awake is off")}</div><div class="d">${es.awake.mode === "hour" || es.awake.mode === "until18" ? "Until " + new Date(es.awake.until).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) : es.awake.mode === "workdays" ? "Monday to Friday, 9:00–18:00" : "Your normal power settings apply."}</div></div>
        <div class="ctl">${seg("amode", es.awake.mode || "off", [["off", "Off"], ["hour", "1 hour"], ["until18", "Until 18:00"], ["workdays", "Weekdays 9–18"]])}</div></div>`,
    processes: () => `
      <div class="settings-row"><div class="grow"><div class="t">Process list</div><div class="d">Sorted by CPU or memory, refreshed every 2 seconds.</div></div><div class="ctl"><button class="btn sm" data-open="processes">Open</button></div></div>`,
  };
  $("#page").innerHTML = `
    <div class="page-head"><div class="grow"><h1>Extensions</h1><p>Small tools you call with a shortcut or by voice. All are off until you turn them on.</p></div></div>
    ${EXT.map((x) => `
      <div class="section ext ${e[x.id] ? "on" : ""}"><div class="list">
        <div class="settings-row ext-head"><span class="ext-ic">${icon(x.ic, 18)}</span><div class="grow"><div class="t">${x.name}</div><div class="d">${x.desc}</div></div><div class="ctl">${sw("ext-" + x.id, e[x.id], x.name)}</div></div>
        ${e[x.id] ? `<div class="settings-row"><div class="grow"><div class="t">Shortcut</div><div class="d">Or say ${x.say} while holding ${keyLabel(st.hotkeys.agent)}.</div></div><div class="ctl">${hk(x.hk)}</div></div>${body[x.id]()}` : ""}
      </div></div>`).join("")}`;
  EXT.forEach((x) => ($("#ext-" + x.id).onchange = async (ev) => { await save((s) => (s.ext[x.id] = ev.target.checked), true); toast(`${x.name} ${ev.target.checked ? "on" : "off"}`); ExtView(); }));
  $$("[data-hk]").forEach((b) => (b.onclick = () => startCapture(b)));
  $$("[data-clr]").forEach((b) => (b.onclick = () => save((s) => (s.hotkeys[b.dataset.clr] = "")).then(ExtView)));
  $$("[data-open]").forEach((b) => (b.onclick = () => api("palette_open", { name: b.dataset.open }).catch((er) => toast(String(er)))));
  if (e.clipboard) {
    bindSeg("ckeep", (v) => save((s) => (s.ext.clipboard_keep = v), true));
    bindSeg("center", (v) => save((s) => (s.ext.clipboard_enter = v), true));
    $("#cclear").onclick = () => confirmBox("Clear clipboard history?", `All ${es.clips} saved items are deleted from this ${PC}. This can't be undone.`, "Clear", async () => { await api("clips_clear"); toast("Clipboard history cleared"); ExtView(); });
  }
  if (e.color) {
    bindSeg("cfmt", (v) => save((s) => (s.ext.color_format = v), true));
    $("#pick").onclick = () => api("color_pick").catch((er) => toast(String(er)));
    $$("[data-hex]").forEach((b) => (b.onclick = async () => { const out = await api("color_copy", { hex: b.dataset.hex }); toast(`${out} copied`); }));
  }
  if (e.awake) bindSeg("amode", async (v) => { try { await api("awake_set", { mode: v }); } catch (er) { toast(String(er)); } ExtView(); });
};
