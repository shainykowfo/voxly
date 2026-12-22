//! MCP-клиент (stdio, JSON-RPC 2.0): свои серверы пользователя как инструменты агента.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Conn {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next: u64,
    tools: Vec<Value>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

static CONNS: Mutex<Option<HashMap<String, Conn>>> = Mutex::new(None);

fn request(c: &mut Conn, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
    c.next += 1;
    let id = c.next;
    let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    writeln!(c.stdin, "{msg}").map_err(|e| format!("MCP write: {e}"))?;
    c.stdin.flush().ok();
    let t0 = Instant::now();
    loop {
        let left = timeout.checked_sub(t0.elapsed()).ok_or("MCP server timed out")?;
        let line = c.rx.recv_timeout(left).map_err(|_| "MCP server timed out or exited".to_string())?;
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["id"].as_u64() == Some(id) {
            if let Some(e) = v.get("error") {
                return Err(format!("MCP error: {}", e["message"].as_str().unwrap_or("unknown")));
            }
            return Ok(v["result"].clone());
        }
    }
}

fn notify(c: &mut Conn, method: &str) {
    let _ = writeln!(c.stdin, "{}", json!({"jsonrpc": "2.0", "method": method}));
    c.stdin.flush().ok();
}

fn spawn(s: &crate::settings::McpServer) -> Result<Conn, String> {
    let cmd = s.command.trim();
    let needs_cmd = !cmd.to_lowercase().ends_with(".exe") && !cmd.contains('\\') && !cmd.contains('/');
    let mut pc = if needs_cmd {
        let mut p = Command::new("cmd");
        p.arg("/c").arg(cmd);
        p
    } else {
        Command::new(cmd)
    };
    pc.args(&s.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(crate::apps::NO_WINDOW);
    for (k, v) in &s.env {
        pc.env(k, v);
    }
    let mut child = pc.spawn().map_err(|e| format!("Can't start MCP server {}: {e}", s.name))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut c = Conn { child, stdin, rx, next: 0, tools: vec![] };
    request(&mut c, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "Voxly", "version": env!("CARGO_PKG_VERSION")}}), Duration::from_secs(30))?;
    notify(&mut c, "notifications/initialized");
    let list = request(&mut c, "tools/list", json!({}), Duration::from_secs(20))?;
    c.tools = list["tools"].as_array().cloned().unwrap_or_default();
    crate::log::log(&format!("mcp {}: {} tools", s.name, c.tools.len()));
    Ok(c)
}

/// Инструменты всех включённых серверов: (сервер, описание инструмента). Ошибки — в лог и в список.
pub fn tools(servers: &[crate::settings::McpServer]) -> (Vec<(String, Value)>, Vec<String>) {
    let mut g = CONNS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let enabled: Vec<&crate::settings::McpServer> = servers.iter().filter(|s| s.enabled && !s.command.trim().is_empty()).collect();
    map.retain(|k, c| enabled.iter().any(|s| &s.name == k) && c.child.try_wait().ok().flatten().is_none());
    let mut out = vec![];
    let mut errs = vec![];
    for s in enabled {
        if !map.contains_key(&s.name) {
            match spawn(s) {
                Ok(c) => {
                    map.insert(s.name.clone(), c);
                }
                Err(e) => {
                    crate::log::log(&e);
                    errs.push(e);
                    continue;
                }
            }
        }
        for t in &map[&s.name].tools {
            out.push((s.name.clone(), t.clone()));
        }
    }
    (out, errs)
}

pub fn call(server: &str, tool: &str, args: Value) -> Result<String, String> {
    let mut g = CONNS.lock().unwrap();
    let c = g.as_mut().and_then(|m| m.get_mut(server)).ok_or("MCP server is not running")?;
    let r = request(c, "tools/call", json!({"name": tool, "arguments": args}), Duration::from_secs(90))?;
    let text: Vec<String> = r["content"].as_array().map(|a| a.iter().filter_map(|x| x["text"].as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    let body = if text.is_empty() { r.to_string() } else { text.join("\n") };
    if r["isError"].as_bool() == Some(true) {
        return Err(body);
    }
    Ok(body)
}

/// Имя для модели: только [a-zA-Z0-9_-], до 64 знаков.
pub fn fn_name(server: &str, tool: &str) -> String {
    let clean = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect::<String>();
    let n = format!("mcp__{}__{}", clean(server), clean(tool));
    n.chars().take(64).collect()
}
