//! Браузер напрямую: вкладки Brave / Chrome / Edge через Chrome DevTools Protocol.
//! Работает, только если браузер запущен с `--remote-debugging-port=9222`; локальный HTTP
//! к `/json/version`, `/json/list`, `/json/new`, `/json/activate/<id>`, `/json/close/<id>`.
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Browser {
    pub port: u16,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub id: String,
    pub title: String,
    pub url: String,
}

pub const PORTS: std::ops::RangeInclusive<u16> = 9222..=9232;

static CACHE: Mutex<Option<(Instant, Option<Browser>)>> = Mutex::new(None);

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn dechunk(mut b: &[u8]) -> String {
    let mut out = Vec::new();
    loop {
        let Some(pos) = find(b, b"\r\n") else { break };
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[..pos]).trim().split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        b = &b[pos + 2..];
        if size == 0 {
            break;
        }
        let n = size.min(b.len());
        out.extend_from_slice(&b[..n]);
        b = &b[n..];
        if b.starts_with(b"\r\n") {
            b = &b[2..];
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_http(buf: &[u8]) -> Result<String, String> {
    let pos = find(buf, b"\r\n\r\n").ok_or("Bad HTTP response from the browser")?;
    let head = String::from_utf8_lossy(&buf[..pos]);
    let mut lines = head.lines();
    let status = lines.next().unwrap_or("");
    let code = status.split_whitespace().nth(1).unwrap_or("0").to_string();
    let mut chunked = false;
    for l in lines {
        let l = l.to_lowercase();
        if l.starts_with("transfer-encoding:") && l.contains("chunked") {
            chunked = true;
        }
    }
    let body = &buf[pos + 4..];
    let text = if chunked { dechunk(body) } else { String::from_utf8_lossy(body).to_string() };
    if code.starts_with('2') {
        Ok(text)
    } else {
        Err(format!("Browser said {status}: {}", text.trim().chars().take(160).collect::<String>()))
    }
}

fn http(port: u16, method: &str, path: &str, timeout: Duration) -> Result<String, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("No DevTools port {port}: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    parse_http(&buf)
}

pub fn version(port: u16) -> Result<Browser, String> {
    let txt = http(port, "GET", "/json/version", Duration::from_millis(700))?;
    let v: Value = serde_json::from_str(&txt).map_err(|_| "Not a DevTools endpoint".to_string())?;
    let name = v["Browser"].as_str().unwrap_or("Browser").to_string();
    if name.is_empty() {
        return Err("Not a DevTools endpoint".into());
    }
    Ok(Browser { port, name })
}

/// Порты, которые кто-то слушает на этом ПК (IPv4). None — не удалось узнать.
/// Так поиск DevTools-порта не ждёт таймаутов на закрытых портах (Windows долго отказывает).
fn listening_ports() -> Option<Vec<u16>> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    let mut size: u32 = 0;
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_LISTENER, 0);
    }
    if size == 0 {
        return Some(vec![]);
    }
    let mut buf = vec![0u8; size as usize];
    let rc = unsafe { GetExtendedTcpTable(buf.as_mut_ptr() as *mut _, &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if rc != 0 {
        return None;
    }
    let mut out = Vec::new();
    unsafe {
        let t = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
        let n = t.dwNumEntries as usize;
        let rows = std::slice::from_raw_parts(t.table.as_ptr(), n);
        for row in rows {
            out.push(u16::from_be((row.dwLocalPort & 0xffff) as u16));
        }
    }
    Some(out)
}

/// Найти браузер с открытым DevTools-портом (9222–9232). Результат кэшируется на 3 с.
pub fn detect() -> Option<Browser> {
    if let Some((t, b)) = CACHE.lock().unwrap().as_ref() {
        if t.elapsed() < Duration::from_secs(3) {
            return b.clone();
        }
    }
    let mut found = None;
    match listening_ports() {
        Some(ports) => {
            for port in PORTS {
                if ports.contains(&port) {
                    if let Ok(b) = version(port) {
                        found = Some(b);
                        break;
                    }
                }
            }
        }
        None => {
            if let Ok(b) = version(9222) {
                found = Some(b);
            }
        }
    }
    *CACHE.lock().unwrap() = Some((Instant::now(), found.clone()));
    found
}

fn need() -> Result<Browser, String> {
    detect().ok_or_else(|| {
        "No browser DevTools port (Brave was not started with --remote-debugging-port=9222).".to_string()
    })
}

pub fn list_on(port: u16) -> Result<Vec<Tab>, String> {
    let txt = http(port, "GET", "/json/list", Duration::from_millis(1200))?;
    let v: Value = serde_json::from_str(&txt).map_err(|e| format!("Bad tab list: {e}"))?;
    Ok(parse_tabs(&v))
}

pub fn parse_tabs(v: &Value) -> Vec<Tab> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter(|t| t["type"].as_str() == Some("page"))
                .filter(|t| {
                    let u = t["url"].as_str().unwrap_or("");
                    !u.starts_with("devtools://")
                })
                .filter_map(|t| {
                    let id = t["id"].as_str().unwrap_or("").to_string();
                    if id.is_empty() {
                        return None;
                    }
                    Some(Tab { id, title: t["title"].as_str().unwrap_or("").to_string(), url: t["url"].as_str().unwrap_or("").to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn list() -> Result<(Browser, Vec<Tab>), String> {
    let b = need()?;
    let tabs = list_on(b.port)?;
    Ok((b, tabs))
}

fn encode_url(u: &str) -> String {
    let mut out = String::new();
    for b in u.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn find_title(port: u16, id: &str) -> Tab {
    list_on(port).ok().and_then(|l| l.into_iter().find(|t| t.id == id)).unwrap_or(Tab { id: id.into(), ..Default::default() })
}

/// Открыть новую вкладку с URL и вернуть её (id, заголовок после загрузки).
pub fn open(url: &str) -> Result<(Browser, Tab), String> {
    let b = need()?;
    // DevTools HTTP API: PUT /json/new?{url} — адрес идёт сразу в query, без префикса "url=".
    let path = format!("/json/new?{}", encode_url(url));
    let txt = http(b.port, "PUT", &path, Duration::from_millis(1500)).or_else(|_| http(b.port, "GET", &path, Duration::from_millis(1500)))?;
    let v: Value = serde_json::from_str(&txt).map_err(|e| format!("Bad /json/new reply: {e}"))?;
    let id = v["id"].as_str().unwrap_or("").to_string();
    if id.is_empty() {
        return Err("The browser did not return a new tab id".into());
    }
    std::thread::sleep(Duration::from_millis(900));
    Ok((b.clone(), find_title(b.port, &id)))
}

fn focus_browser(b: &Browser) {
    let n = b.name.to_lowercase();
    let exe = if n.contains("brave") {
        "brave"
    } else if n.contains("edg") {
        "msedge"
    } else if n.contains("chrome") || n.contains("chromium") {
        "chrome"
    } else {
        return;
    };
    if let Some(w) = crate::sys::find_window(exe) {
        crate::sys::focus(w.hwnd);
    }
}

pub fn activate(id: &str) -> Result<Tab, String> {
    let b = need()?;
    let tabs = list_on(b.port)?;
    let tab = tabs.iter().find(|t| t.id == id).cloned().ok_or_else(|| format!("No browser tab with id {id}. Call browser_tabs for current ids."))?;
    let _ = http(b.port, "GET", &format!("/json/activate/{}", encode_url(id)), Duration::from_millis(1200))?;
    std::thread::sleep(Duration::from_millis(150));
    focus_browser(&b);
    Ok(tab)
}

pub fn close(id: &str) -> Result<Tab, String> {
    let b = need()?;
    let tab = list_on(b.port)?.into_iter().find(|t| t.id == id).ok_or_else(|| format!("No browser tab with id {id}"))?;
    let _ = http(b.port, "GET", &format!("/json/close/{}", encode_url(id)), Duration::from_millis(1200))?;
    Ok(tab)
}

/// Короткая строка вкладки для списков и карточек.
pub fn tab_line(t: &Tab) -> String {
    let title: String = if t.title.is_empty() { "(untitled)".into() } else { t.title.chars().take(80).collect() };
    let url: String = t.url.chars().take(140).collect();
    format!("{} — {} — {}", t.id, title, url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_and_format() {
        let v = json!([
            {"id": "A1", "type": "page", "title": "TradingView — MNQ1!", "url": "https://www.tradingview.com/chart/?symbol=MNQ1!"},
            {"id": "S1", "type": "service_worker", "title": "sw", "url": "https://example.com/sw.js"},
            {"id": "D1", "type": "page", "title": "DevTools", "url": "devtools://devtools/bundled/inspector.html"},
            {"id": "B2", "type": "page", "title": "Telegram", "url": "https://web.telegram.org/a/"}
        ]);
        let tabs = parse_tabs(&v);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].id, "A1");
        assert_eq!(tabs[1].id, "B2");
        assert!(tab_line(&tabs[0]).contains("A1 — TradingView — MNQ1! — https://www.tradingview.com/chart/"));
        assert_eq!(encode_url("https://a.b/?x=1&y=2"), "https%3A%2F%2Fa.b%2F%3Fx%3D1%26y%3D2");
    }

    #[test]
    fn http_parse() {
        assert_eq!(parse_http(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]").unwrap(), "[]");
        let ch = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n[]\r\n0\r\n\r\n";
        assert_eq!(parse_http(ch).unwrap(), "[]");
        assert!(parse_http(b"HTTP/1.1 404 Not Found\r\n\r\nno such target").is_err());
    }

    /// Live: cargo test --release --lib cdp::tests::live_cdp -- --ignored --nocapture
    /// Нужен браузер с --remote-debugging-port=9222 (можно Edge --headless=new с временным профилем).
    #[test]
    #[ignore]
    fn live_cdp() {
        let b = detect().expect("no browser with remote debugging on 9222-9232");
        println!("detected: {} on {}", b.name, b.port);
        let base = "http://127.0.0.1:8765/index.html";
        let (_, t1) = open(&format!("{base}?tab=1")).unwrap();
        let (_, t2) = open(&format!("{base}?tab=2")).unwrap();
        println!("opened: [{}] {} — {}", t1.id, t1.title, t1.url);
        println!("opened: [{}] {} — {}", t2.id, t2.title, t2.url);
        let (_, tabs) = list().unwrap();
        let urls: Vec<&str> = tabs.iter().map(|t| t.url.as_str()).collect();
        assert!(urls.iter().any(|u| u.contains("tab=1")), "{urls:?}");
        assert!(urls.iter().any(|u| u.contains("tab=2")), "{urls:?}");
        let act = activate(&t1.id).unwrap();
        assert_eq!(act.id, t1.id);
        let closed = close(&t2.id).unwrap();
        assert_eq!(closed.id, t2.id);
        let (_, after) = list().unwrap();
        assert!(!after.iter().any(|t| t.id == t2.id), "tab 2 still listed");
        assert!(after.iter().any(|t| t.id == t1.id), "tab 1 disappeared");
        close(&t1.id).unwrap();
        let (_, left) = list().unwrap();
        assert!(!left.iter().any(|t| t.id == t1.id));
        println!("list after close: {} tabs left", left.len());
        println!("ok: detect -> open x2 -> list -> activate -> close -> list");
    }
}
