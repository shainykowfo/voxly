//! Веб для агента: поиск (DuckDuckGo → Bing), текст страницы, субтитры YouTube (yt-dlp).
use std::os::windows::process::CommandExt;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

pub fn enc(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn entities(s: &str) -> String {
    let mut t = s
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'");
    // числовые &#NNNN;
    while let Some(p) = t.find("&#") {
        let rest = &t[p + 2..];
        let Some(end) = rest.find(';') else { break };
        if end > 7 {
            break;
        }
        let num = &rest[..end];
        let c = if let Some(h) = num.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { num.parse().ok() };
        let rep = c.and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default();
        t.replace_range(p..p + 3 + end, &rep);
    }
    t
}

pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    entities(&out).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Вырезать блоки <tag ...>...</tag> (script/style/nav/…).
fn cut_blocks(html: &str, tag: &str) -> String {
    let lower = html.to_lowercase();
    let (open, close) = (format!("<{tag}"), format!("</{tag}>"));
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(s) = lower[i..].find(&open) {
        let s = i + s;
        out.push_str(&html[i..s]);
        match lower[s..].find(&close) {
            Some(e) => i = s + e + close.len(),
            None => {
                i = html.len();
                break;
            }
        }
    }
    if i < html.len() {
        out.push_str(&html[i..]);
    }
    out
}

pub fn html_to_text(html: &str) -> String {
    let mut h = html.to_string();
    for t in ["script", "style", "noscript", "svg", "nav", "footer", "header", "form", "iframe"] {
        h = cut_blocks(&h, t);
    }
    // абзацы → переводы строк
    let h = h.replace("</p>", "\n").replace("<br>", "\n").replace("</li>", "\n").replace("</h1>", "\n").replace("</h2>", "\n").replace("</h3>", "\n").replace("</tr>", "\n");
    let mut out = String::new();
    for line in h.split('\n') {
        let t = strip_tags(line);
        if t.len() > 1 {
            out.push_str(&t);
            out.push('\n');
        }
    }
    out
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let k = format!("{name}=\"");
    let s = tag.find(&k)? + k.len();
    let e = tag[s..].find('"')? + s;
    Some(&tag[s..e])
}

async fn ddg(c: &reqwest::Client, q: &str) -> Result<Vec<Hit>, String> {
    let html = c
        .post("https://html.duckduckgo.com/html/")
        .header("User-Agent", UA)
        .form(&[("q", q), ("kl", "wt-wt")])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let mut hits = vec![];
    for part in html.split("class=\"result__a\"").skip(1) {
        let tag_end = part.find('>').unwrap_or(0);
        let head = &part[..tag_end];
        let Some(href) = attr(head, "href") else { continue };
        let url = if let Some(p) = href.find("uddg=") {
            let rest = &href[p + 5..];
            dec(rest.split('&').next().unwrap_or(""))
        } else {
            href.to_string()
        };
        if url.contains("duckduckgo.com/y.js") || !url.starts_with("http") {
            continue; // реклама
        }
        let title = strip_tags(&part[tag_end + 1..part.find("</a>").unwrap_or(tag_end + 1)]);
        let snippet = part
            .find("result__snippet")
            .and_then(|s| {
                let r = &part[s..];
                let a = r.find('>')? + 1;
                let b = r.find("</a>")?;
                Some(strip_tags(&r[a..b]))
            })
            .unwrap_or_default();
        hits.push(Hit { title, url, snippet });
        if hits.len() >= 8 {
            break;
        }
    }
    Ok(hits)
}

async fn bing(c: &reqwest::Client, q: &str) -> Result<Vec<Hit>, String> {
    let html = c
        .get(format!("https://www.bing.com/search?q={}&setlang=ru", enc(q)))
        .header("User-Agent", UA)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let mut hits = vec![];
    for part in html.split("<li class=\"b_algo\"").skip(1) {
        let Some(h2) = part.find("<h2") else { continue };
        let r = &part[h2..];
        let Some(a) = r.find("<a ") else { continue };
        let tag = &r[a..r[a..].find('>').map(|x| a + x).unwrap_or(a)];
        let Some(url) = attr(tag, "href") else { continue };
        let te = r.find("</a>").unwrap_or(0);
        let ts = r[a..].find('>').map(|x| a + x + 1).unwrap_or(0);
        let title = if te > ts { strip_tags(&r[ts..te]) } else { String::new() };
        let snippet = part.find("<p").map(|p| {
            let s = &part[p..];
            let e = s.find("</p>").unwrap_or(s.len().min(600));
            strip_tags(&s[..e])
        });
        hits.push(Hit { title, url: entities(url), snippet: snippet.unwrap_or_default() });
        if hits.len() >= 8 {
            break;
        }
    }
    Ok(hits)
}

pub async fn search(c: &reqwest::Client, q: &str) -> Result<Vec<Hit>, String> {
    match ddg(c, q).await {
        Ok(h) if !h.is_empty() => Ok(h),
        _ => bing(c, q).await,
    }
}

pub async fn fetch_text(c: &reqwest::Client, url: &str, max: usize) -> Result<String, String> {
    let r = c
        .get(url)
        .header("User-Agent", UA)
        .header("Accept-Language", "ru,en;q=0.8,de;q=0.6")
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let ct = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let body = r.text().await.map_err(|e| e.to_string())?;
    let text = if ct.contains("html") || body.trim_start().starts_with('<') { html_to_text(&body) } else { body };
    Ok(text.chars().take(max).collect())
}

/// Поиск + чтение первых страниц: компактная выжимка для модели.
pub async fn search_and_read(c: &reqwest::Client, q: &str, pages: usize, per_page: usize) -> Result<String, String> {
    let hits = search(c, q).await?;
    if hits.is_empty() {
        return Err("Поиск ничего не вернул".into());
    }
    let top: Vec<Hit> = hits.iter().take(pages).cloned().collect();
    // параллельно: каждая страница в своей задаче
    let handles: Vec<_> = top
        .iter()
        .map(|h| {
            let (c, u) = (c.clone(), h.url.clone());
            tauri::async_runtime::spawn(async move { fetch_text(&c, &u, per_page).await })
        })
        .collect();
    let mut texts = vec![];
    for h in handles {
        texts.push(h.await.unwrap_or_else(|e| Err(e.to_string())));
    }
    let mut out = String::new();
    for (i, (h, t)) in top.iter().zip(texts).enumerate() {
        out.push_str(&format!("[{}] {} — {}\n", i + 1, h.title, h.url));
        match t {
            Ok(t) if t.len() > 200 => out.push_str(&t),
            _ => out.push_str(&h.snippet),
        }
        out.push_str("\n\n");
    }
    for (i, h) in hits.iter().enumerate().skip(pages).take(3) {
        out.push_str(&format!("[{}] {} — {}: {}\n", i + 1, h.title, h.url, h.snippet));
    }
    Ok(out)
}

fn ytdlp() -> String {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let links = format!("{local}\\Microsoft\\WinGet\\Links\\yt-dlp.exe");
        if std::path::Path::new(&links).exists() {
            return links;
        }
        if let Ok(rd) = std::fs::read_dir(format!("{local}\\Microsoft\\WinGet\\Packages")) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with("yt-dlp.yt-dlp") {
                    let p = e.path().join("yt-dlp.exe");
                    if p.exists() {
                        return p.to_string_lossy().into_owned();
                    }
                }
            }
        }
    }
    "yt-dlp".into()
}

/// Текст субтитров YouTube (ручные или авто) через yt-dlp.
pub fn youtube_transcript(url: &str, max: usize) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("voxly_yt_{}", chrono::Utc::now().timestamp_millis()));
    let _ = std::fs::create_dir_all(&dir);
    let out = std::process::Command::new(ytdlp())
        .args(["--skip-download", "--write-subs", "--write-auto-subs", "--sub-langs", "ru.*,en.*,de.*,ru,en,de", "--sub-format", "vtt", "--no-playlist", "-o"])
        .arg(dir.join("v.%(ext)s"))
        .arg(url)
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("yt-dlp не найден: {e}"))?;
    let mut best: Option<std::path::PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "vtt").unwrap_or(false)).collect();
        // ручные субтитры важнее, русский — первым
        files.sort_by_key(|p| {
            let n = p.to_string_lossy().to_lowercase();
            (!n.contains(".ru"), n.contains("-orig"), n.len())
        });
        best = files.into_iter().next();
    }
    let Some(f) = best else {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("У видео нет субтитров ({})", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
    };
    let vtt = std::fs::read_to_string(&f).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut lines: Vec<String> = vec![];
    for l in vtt.lines() {
        let l = l.trim();
        if l.is_empty() || l.contains("-->") || l.starts_with("WEBVTT") || l.starts_with("Kind:") || l.starts_with("Language:") || l.parse::<u32>().is_ok() {
            continue;
        }
        let t = strip_tags(l);
        if t.is_empty() || lines.last().map(|x| x == &t).unwrap_or(false) {
            continue;
        }
        lines.push(t);
    }
    Ok(lines.join(" ").chars().take(max).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn html() {
        let t = super::html_to_text("<html><script>x()</script><p>Привет &amp; <b>мир</b></p><style>a{}</style><p>Второй&#33;</p></html>");
        assert_eq!(t, "Привет & мир\nВторой!\n");
        assert_eq!(super::dec("https%3A%2F%2Fex.com%2Fa%20b"), "https://ex.com/a b");
    }
    #[test]
    #[ignore]
    fn live_search() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let c = crate::groq::client();
        let r = rt.block_on(super::search_and_read(&c, "погода Нюрнберг завтра", 2, 1500)).unwrap();
        println!("{r}");
    }
}
