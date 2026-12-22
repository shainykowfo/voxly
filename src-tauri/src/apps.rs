//! Приложения меню «Пуск»: поиск по имени и запуск (для агента).
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::Mutex;

pub const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartApp {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "AppID")]
    pub app_id: String,
}

static CACHE: Mutex<Option<(std::time::Instant, Vec<StartApp>)>> = Mutex::new(None);

/// Все приложения меню «Пуск» (обычные и из Store), кэш на 10 минут.
pub fn start_apps() -> Vec<StartApp> {
    if let Some((t, v)) = CACHE.lock().unwrap().as_ref() {
        if t.elapsed().as_secs() < 600 && !v.is_empty() {
            return v.clone();
        }
    }
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | Select Name,AppID | ConvertTo-Json -Compress"])
        .creation_flags(NO_WINDOW)
        .output();
    let Ok(out) = out else { return vec![] };
    let mut apps: Vec<StartApp> = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap_or_default();
    apps.retain(|a| {
        let n = a.name.to_lowercase();
        !n.contains("uninstall") && !n.contains("удалить") && !n.contains("deinstall") && !n.contains("readme")
    });
    *CACHE.lock().unwrap() = Some((std::time::Instant::now(), apps.clone()));
    apps
}

/// Разговорные названия → имя в «Пуске».
fn alias(n: &str) -> &str {
    match n {
        "телега" | "телеграм" | "телеграмм" | "тг" => "telegram",
        "ватсап" | "вотсап" | "whatsapp" => "whatsapp",
        "хром" => "chrome",
        "брейв" | "брэйв" => "brave",
        "блокнот" => "notepad",
        "проводник" | "explorer" => "file explorer",
        "калькулятор" | "rechner" => "calculator",
        "обсидиан" => "obsidian",
        "ноушен" | "ноушн" => "notion",
        "дискорд" => "discord",
        "спотифай" => "spotify",
        "вс код" | "vs code" | "вскод" => "visual studio code",
        "настройки" | "einstellungen" => "settings",
        _ => n,
    }
}

pub fn find<'a>(apps: &'a [StartApp], name: &str) -> Option<&'a StartApp> {
    let n0 = name.trim().to_lowercase();
    let n = alias(n0.as_str());
    if n.is_empty() {
        return None;
    }
    apps.iter()
        .find(|a| a.name.to_lowercase() == n)
        .or_else(|| apps.iter().find(|a| a.name.to_lowercase().starts_with(n)))
        .or_else(|| apps.iter().find(|a| a.name.to_lowercase().contains(n)))
        .or_else(|| apps.iter().find(|a| !a.name.is_empty() && n.contains(&a.name.to_lowercase())))
}

pub fn launch(app: &StartApp) -> Result<(), String> {
    Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{}", app.app_id)).creation_flags(NO_WINDOW).spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn shell_open(target: &str) -> Result<(), String> {
    Command::new("explorer.exe").arg(target).creation_flags(NO_WINDOW).spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn open_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http(s) links".into());
    }
    Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).creation_flags(NO_WINDOW).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Папки пользователя: «Downloads», «Загрузки», «Desktop», %USERPROFILE%…
pub fn user_dir(name: &str) -> Option<std::path::PathBuf> {
    let home = std::path::PathBuf::from(std::env::var("USERPROFILE").ok()?);
    let n = name.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase();
    let sub = match n.as_str() {
        "downloads" | "загрузки" | "download" => "Downloads",
        "documents" | "документы" | "dokumente" => "Documents",
        "desktop" | "рабочий стол" | "schreibtisch" => "Desktop",
        "pictures" | "изображения" | "картинки" | "фото" | "bilder" => "Pictures",
        "videos" | "видео" => "Videos",
        "music" | "музыка" | "musik" => "Music",
        "home" | "домашняя" | "" => "",
        _ => return None,
    };
    Some(if sub.is_empty() { home } else { home.join(sub) })
}

pub fn expand(path: &str) -> String {
    let mut p = path.trim().to_string();
    for (k, v) in std::env::vars() {
        let pat = format!("%{k}%");
        if p.to_uppercase().contains(&pat.to_uppercase()) {
            let i = p.to_uppercase().find(&pat.to_uppercase()).unwrap();
            p.replace_range(i..i + pat.len(), &v);
        }
    }
    if let Some(rest) = p.strip_prefix("~") {
        if let Ok(h) = std::env::var("USERPROFILE") {
            p = format!("{h}{rest}");
        }
    }
    p
}

/// Поиск файлов по словам в имени в папках пользователя; новые — первыми.
pub fn find_files(query: &str, folder: &str, limit: usize) -> Vec<(String, std::time::SystemTime, u64)> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(|w| w.to_string()).collect();
    let roots: Vec<std::path::PathBuf> = if !folder.trim().is_empty() {
        user_dir(folder).or_else(|| Some(std::path::PathBuf::from(expand(folder)))).into_iter().collect()
    } else {
        ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"].iter().filter_map(|d| user_dir(d)).collect()
    };
    let mut out = vec![];
    let mut budget = 40_000u32;
    for r in roots {
        walk(&r, 0, &mut budget, &mut out, &|name: &str| {
            let n = name.to_lowercase();
            !words.is_empty() && words.iter().all(|w| n.contains(w.as_str()))
        });
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.truncate(limit);
    out.into_iter().map(|(p, t, s)| (p.to_string_lossy().to_string(), t, s)).collect()
}

fn walk(dir: &std::path::Path, depth: u32, budget: &mut u32, out: &mut Vec<(std::path::PathBuf, std::time::SystemTime, u64)>, pred: &dyn Fn(&str) -> bool) {
    if depth > 6 || *budget == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "$RECYCLE.BIN" {
            continue;
        }
        let Ok(md) = e.metadata() else { continue };
        if pred(&name) {
            out.push((e.path(), md.modified().unwrap_or(std::time::UNIX_EPOCH), md.len()));
        }
        if md.is_dir() {
            walk(&e.path(), depth + 1, budget, out, pred);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn find_alias() {
        let a = vec![StartApp { name: "Telegram".into(), app_id: "Telegram.TelegramDesktop".into() }, StartApp { name: "Brave".into(), app_id: "Brave".into() }];
        assert_eq!(find(&a, "телега").unwrap().name, "Telegram");
        assert_eq!(find(&a, "Telegram Desktop").unwrap().name, "Telegram");
        assert!(find(&a, "Spotify").is_none());
        assert!(user_dir("Загрузки").unwrap().ends_with("Downloads"));
    }
}
