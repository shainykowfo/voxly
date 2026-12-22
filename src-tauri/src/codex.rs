//! «Мой план ChatGPT»: мозг агента через Codex CLI, в который пользователь уже вошёл (`codex login`).
//! Codex работает как `codex app-server` (JSON-RPC по stdio, одна строка — один JSON). Встроенные
//! инструменты Codex (shell, браузер, веб-поиск, MCP, computer use…) выключены, песочница read-only,
//! треды эфемерные; модель получает только инструменты Voxly (dynamicTools) и вызывает их,
//! а Voxly выполняет их у себя — с теми же карточками подтверждения.
//! Идея и порядок блокировки — из Freefall (MIT, providers/chatgpt.py), см. THIRD_PARTY.md. Ключи и
//! токены Codex Voxly не читает и не передаёт: только запускает CLI.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DISABLE: &[&str] = &[
    "shell_tool", "unified_exec", "apps", "plugins", "browser_use", "browser_use_external", "browser_use_full_cdp_access", "computer_use", "in_app_browser",
    "image_generation", "view_image", "multi_agent", "multi_agent_v2", "memories", "hooks", "goals", "sleep_tool", "tool_suggest", "web_search_request",
    "web_search_cached", "standalone_web_search", "skill_mcp_dependency_install", "request_permissions_tool",
];
/// Типы элементов хода, которые допустимы: всё остальное значит, что Codex взялся за свой инструмент.
const ALLOWED_ITEMS: &[&str] = &["userMessage", "agentMessage", "reasoning", "plan", "dynamicToolCall", "contextCompaction"];

pub const SIGN_IN_HINT: &str = "Codex CLI is not signed in. Open a terminal, run `codex login` and choose Sign in with ChatGPT.";
pub const INSTALL_HINT: &str = "Codex CLI is not installed. Install it with `npm i -g @openai/codex`, then run `codex login`.";

fn appdata() -> PathBuf {
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default())
}

/// Нативный codex.exe из npm-установки (обёртка codex.cmd открывала бы консоль).
pub fn find() -> Option<PathBuf> {
    let root = appdata().join("npm").join("node_modules").join("@openai").join("codex");
    let exe = root.join("node_modules").join("@openai").join("codex-win32-x64").join("vendor").join("x86_64-pc-windows-msvc").join("bin").join("codex.exe");
    if exe.is_file() {
        return Some(exe);
    }
    // другой менеджер пакетов: ищем codex.exe рядом с codex в PATH
    for dir in std::env::var("PATH").unwrap_or_default().split(';') {
        let p = PathBuf::from(dir.trim()).join("codex.exe");
        if !dir.trim().is_empty() && p.is_absolute() && p.is_file() {
            return Some(p);
        }
    }
    None
}

fn package_root(exe: &std::path::Path) -> Option<PathBuf> {
    // …/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/<triple>/bin/codex.exe → …/@openai/codex
    let mut p = exe.to_path_buf();
    for _ in 0..7 {
        p = p.parent()?.to_path_buf();
    }
    Some(p).filter(|p| p.join("package.json").is_file())
}

fn command(exe: &std::path::Path) -> Command {
    let mut c = Command::new(exe);
    c.creation_flags(crate::apps::NO_WINDOW).current_dir(workdir()).env("CODEX_MANAGED_BY_NPM", "1");
    if let Some(r) = package_root(exe) {
        c.env("CODEX_MANAGED_PACKAGE_ROOT", r);
    }
    // ключи API других провайдеров Codex не нужны
    for k in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GROQ_API_KEY", "OPENROUTER_API_KEY", "GEMINI_API_KEY"] {
        c.env_remove(k);
    }
    c
}

pub fn workdir() -> PathBuf {
    let d = appdata().join("io.github.shainykowfo.voxly").join("codex-workdir");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn run(exe: &std::path::Path, args: &[&str], timeout: Duration) -> Option<(bool, String)> {
    let mut child = command(exe).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let t0 = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() > timeout => {
                let _ = child.kill();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(_) => return None,
        }
    }
    let out = child.wait_with_output().ok()?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Some((out.status.success(), text))
}

/// chatgpt | api-key | signed-out | missing | unknown. Вывод CLI не логируется и не показывается.
pub fn login_status() -> String {
    let Some(exe) = find() else { return "missing".into() };
    match run(&exe, &["login", "status"], Duration::from_secs(15)) {
        None => "unknown".into(),
        Some((ok, t)) => {
            let t = t.to_lowercase();
            if !ok || t.contains("not logged in") {
                "signed-out".into()
            } else if t.contains("chatgpt") {
                "chatgpt".into()
            } else if t.contains("api key") {
                "api-key".into()
            } else {
                "unknown".into()
            }
        }
    }
}

fn launch_args(exe: &std::path::Path) -> Result<Vec<String>, String> {
    let feats = run(exe, &["features", "list"], Duration::from_secs(20)).map(|(_, t)| t).unwrap_or_default();
    let have: Vec<&str> = feats.lines().filter_map(|l| l.split_whitespace().next()).collect();
    if !have.contains(&"shell_tool") {
        return Err("This Codex CLI cannot turn off its shell tool, so Voxly will not run it. Update Codex: npm i -g @openai/codex".into());
    }
    let mut args: Vec<String> = vec!["app-server".into()];
    for f in DISABLE.iter().filter(|f| have.contains(f)) {
        args.push("--disable".into());
        args.push((*f).into());
    }
    args.push("-c".into());
    args.push("web_search=\"disabled\"".into());
    // MCP-серверы пользователя в Codex — выключить для этого процесса
    let mut list_args: Vec<&str> = args[1..].iter().map(|s| s.as_str()).collect();
    list_args.extend(["mcp", "list", "--json"]);
    if let Some((true, out)) = run(exe, &list_args, Duration::from_secs(20)) {
        let start = out.find('[').unwrap_or(0);
        if let Ok(Value::Array(v)) = serde_json::from_str::<Value>(out[start..].trim().lines().collect::<Vec<_>>().join("\n").as_str()) {
            for s in v {
                if let Some(n) = s["name"].as_str() {
                    if n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                        args.push("-c".into());
                        args.push(format!("mcp_servers.{n}.enabled=false"));
                    }
                }
            }
        }
    }
    Ok(args)
}

pub struct Client {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Value>>>,
    threads: Mutex<HashMap<String, Sender<Value>>>,
    alive: Arc<AtomicBool>,
    err_tail: Arc<Mutex<Vec<String>>>,
    pub plan: Mutex<String>,
}

static CLIENT: Mutex<Option<Arc<Client>>> = Mutex::new(None);

impl Client {
    fn send(&self, v: &Value) -> Result<(), String> {
        let mut s = self.stdin.lock().unwrap();
        let line = format!("{}\n", serde_json::to_string(v).map_err(|e| e.to_string())?);
        s.write_all(line.as_bytes()).and_then(|_| s.flush()).map_err(|_| "Codex CLI closed its input".to_string())
    }

    pub fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        if !self.alive.load(Ordering::Relaxed) {
            return Err(self.dead_msg());
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(&json!({"method": method, "id": id, "params": params}))?;
        let msg = rx.recv_timeout(timeout).map_err(|_| {
            self.pending.lock().unwrap().remove(&id);
            if self.alive.load(Ordering::Relaxed) { format!("Codex did not answer {method} in {} s", timeout.as_secs()) } else { self.dead_msg() }
        })?;
        if let Some(e) = msg.get("error") {
            return Err(format!("Codex {method} failed: {}", e["message"].as_str().unwrap_or("unknown error").chars().take(300).collect::<String>()));
        }
        Ok(msg.get("result").cloned().unwrap_or(Value::Null))
    }

    pub fn reply(&self, req_id: &Value, result: Value) {
        let _ = self.send(&json!({"id": req_id, "result": result}));
    }

    pub fn reply_err(&self, req_id: &Value, msg: &str) {
        let _ = self.send(&json!({"id": req_id, "error": {"code": -32601, "message": msg}}));
    }

    pub fn subscribe(&self, thread: &str) -> Receiver<Value> {
        let (tx, rx) = channel();
        self.threads.lock().unwrap().insert(thread.to_string(), tx);
        rx
    }

    pub fn unsubscribe(&self, thread: &str) {
        self.threads.lock().unwrap().remove(thread);
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    fn dead_msg(&self) -> String {
        let tail = self.err_tail.lock().unwrap().join(" | ");
        if tail.is_empty() { "Codex CLI stopped".into() } else { format!("Codex CLI stopped: {}", tail.chars().rev().take(300).collect::<String>().chars().rev().collect::<String>()) }
    }

    fn kill(&self) {
        self.alive.store(false, Ordering::Relaxed);
        let _ = self.child.lock().unwrap().kill();
    }
}

fn spawn() -> Result<Arc<Client>, String> {
    let exe = find().ok_or_else(|| INSTALL_HINT.to_string())?;
    let args = launch_args(&exe)?;
    let mut child = command(&exe).args(&args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Could not start Codex CLI: {e}"))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    let alive = Arc::new(AtomicBool::new(true));
    let err_tail = Arc::new(Mutex::new(vec![]));
    let client = Arc::new(Client {
        stdin: Mutex::new(stdin),
        child: Mutex::new(child),
        next: AtomicU64::new(0),
        pending: Mutex::new(HashMap::new()),
        threads: Mutex::new(HashMap::new()),
        alive: alive.clone(),
        err_tail: err_tail.clone(),
        plan: Mutex::new(String::new()),
    });
    {
        let tail = err_tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap();
                t.push(line.chars().take(300).collect());
                if t.len() > 4 {
                    t.remove(0);
                }
            }
        });
    }
    {
        let c = Arc::downgrade(&client);
        let alive = alive.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::with_capacity(1 << 20, stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else { continue };
                let Some(cl) = c.upgrade() else { break };
                if msg.get("method").is_some() {
                    let tid = msg["params"]["threadId"].as_str().unwrap_or("").to_string();
                    let tx = cl.threads.lock().unwrap().get(&tid).cloned();
                    match tx {
                        Some(tx) => {
                            let _ = tx.send(msg);
                        }
                        None => {
                            if let Some(id) = msg.get("id") {
                                cl.reply_err(id, "not supported by Voxly");
                            }
                        }
                    }
                } else if let Some(id) = msg.get("id").and_then(|v| v.as_u64()) {
                    if let Some(tx) = cl.pending.lock().unwrap().remove(&id) {
                        let _ = tx.send(msg);
                    }
                }
            }
            alive.store(false, Ordering::Relaxed);
            if let Some(cl) = c.upgrade() {
                cl.pending.lock().unwrap().clear();
                cl.threads.lock().unwrap().clear();
            }
        });
    }
    client.request("initialize", json!({"clientInfo": {"name": "voxly", "title": "Voxly", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": true}}), Duration::from_secs(30))?;
    client.send(&json!({"method": "initialized"}))?;
    let acct = client.request("account/read", json!({}), Duration::from_secs(30))?;
    if acct["account"].is_null() {
        client.kill();
        return Err(SIGN_IN_HINT.into());
    }
    // план — только для подписи в настройках; сам объект аккаунта нигде не сохраняется
    *client.plan.lock().unwrap() = acct["account"]["planType"].as_str().unwrap_or("").to_string();
    Ok(client)
}

/// Общий app-server (запускается один раз, ~1–2 с; перезапускается, если упал).
pub fn client() -> Result<Arc<Client>, String> {
    let mut g = CLIENT.lock().unwrap();
    if let Some(c) = g.as_ref() {
        if c.alive() {
            return Ok(c.clone());
        }
    }
    let c = spawn()?;
    crate::log::log(&format!("codex: app-server ready, plan {}", c.plan.lock().unwrap()));
    *g = Some(c.clone());
    Ok(c)
}

/// Прогреть заранее, чтобы первая задача не ждала запуска.
pub fn warm() {
    std::thread::spawn(|| {
        if let Err(e) = client() {
            crate::log::log(&format!("codex: {e}"));
        }
    });
}

pub fn shutdown() {
    if let Some(c) = CLIENT.lock().unwrap().take() {
        c.kill();
    }
}

pub fn allowed_item(kind: &str) -> bool {
    ALLOWED_ITEMS.contains(&kind)
}

/// Модели, которые даёт план (id, по умолчанию ли).
pub fn models() -> Result<Vec<(String, bool)>, String> {
    let c = client()?;
    let r = c.request("model/list", json!({}), Duration::from_secs(20))?;
    Ok(r["data"].as_array().map(|v| v.iter().filter_map(|m| Some((m["id"].as_str()?.to_string(), m["isDefault"].as_bool().unwrap_or(false)))).collect()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed() {
        assert!(allowed_item("dynamicToolCall") && allowed_item("agentMessage") && allowed_item("reasoning"));
        assert!(!allowed_item("commandExecution") && !allowed_item("webSearch") && !allowed_item("mcpToolCall"));
    }

    #[test]
    #[ignore]
    fn live_codex_roundtrip() {
        let c = client().expect("codex");
        let tool = json!({"type": "function", "name": "read_screen", "description": "What is on screen.", "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}});
        let st = c.request("thread/start", json!({"baseInstructions": "Use tools. Be brief.", "sandbox": "read-only", "approvalPolicy": "never", "ephemeral": true, "dynamicTools": [tool], "config": {"web_search": "disabled"}, "serviceName": "voxly", "cwd": workdir()}), Duration::from_secs(30)).unwrap();
        let tid = st["thread"]["id"].as_str().unwrap().to_string();
        let rx = c.subscribe(&tid);
        c.request("turn/start", json!({"threadId": tid, "input": [{"type": "text", "text": "Call read_screen and name the app.", "text_elements": []}], "effort": "low"}), Duration::from_secs(30)).unwrap();
        let mut called = false;
        let mut text = String::new();
        loop {
            let m = rx.recv_timeout(Duration::from_secs(90)).expect("msg");
            match m["method"].as_str().unwrap_or("") {
                "item/tool/call" => {
                    called = true;
                    c.reply(&m["id"], json!({"success": true, "contentItems": [{"type": "inputText", "text": "Active window: Telegram — Telegram.exe"}]}));
                }
                "item/agentMessage/delta" => text.push_str(m["params"]["delta"].as_str().unwrap_or("")),
                "turn/completed" => break,
                _ => {}
            }
        }
        println!("answer: {text}");
        assert!(called && text.to_lowercase().contains("telegram"));
    }
}
