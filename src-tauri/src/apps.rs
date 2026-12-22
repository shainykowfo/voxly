//! Приложения системы: поиск по имени и запуск (для агента).
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::Mutex;

/// Запуск консольных программ без всплывающего окна (в macOS окна и так нет).
pub trait Quiet {
    fn quiet(&mut self) -> &mut Self;
}

impl Quiet for Command {
    fn quiet(&mut self) -> &mut Self {
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(self, 0x0800_0000);
        self
    }
}

fn home() -> Option<std::path::PathBuf> {
    std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).ok().map(Into::into)
}

/// Папка данных программ: %APPDATA% или ~/Library/Application Support.
pub fn data_dir() -> std::path::PathBuf {
    if cfg!(windows) {
        std::env::var("APPDATA").unwrap_or_default().into()
    } else {
        home().unwrap_or_default().join("Library/Application Support")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartApp {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "AppID")]
    pub app_id: String,
}

static CACHE: Mutex<Option<(std::time::Instant, Vec<StartApp>)>> = Mutex::new(None);

/// Все приложения (меню «Пуск» или папки Applications), кэш на 10 минут.
pub fn start_apps() -> Vec<StartApp> {
    if let Some((t, v)) = CACHE.lock().unwrap().as_ref() {
        if t.elapsed().as_secs() < 600 && !v.is_empty() {
            return v.clone();
        }
    }
    let mut apps = installed();
    apps.retain(|a| {
        let n = a.name.to_lowercase();
        !n.contains("uninstall") && !n.contains("удалить") && !n.contains("deinstall") && !n.contains("readme")
    });
    *CACHE.lock().unwrap() = Some((std::time::Instant::now(), apps.clone()));
    apps
}

#[cfg(windows)]
fn installed() -> Vec<StartApp> {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | Select Name,AppID | ConvertTo-Json -Compress"])
        .quiet()
        .output();
    out.ok().and_then(|o| serde_json::from_str(&String::from_utf8_lossy(&o.stdout)).ok()).unwrap_or_default()
}

/// Пакеты .app из папок Applications и их подпапок; app_id — путь.
#[cfg(target_os = "macos")]
fn installed() -> Vec<StartApp> {
    fn scan(dir: &std::path::Path, deep: bool, out: &mut Vec<StartApp>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "app") {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
                out.push(StartApp { name, app_id: p.to_string_lossy().to_string() });
            } else if deep && p.is_dir() {
                scan(&p, false, out);
            }
        }
    }
    let mut out = vec![StartApp { name: "Finder".into(), app_id: "/System/Library/CoreServices/Finder.app".into() }];
    for d in ["/Applications".into(), "/System/Applications".into(), home().unwrap_or_default().join("Applications")] {
        scan(&d, true, &mut out);
    }
    out
}

/// Разговорные названия → имя в списке приложений.
fn alias(n: &str) -> &str {
    match n {
        "телега" | "телеграм" | "телеграмм" | "тг" => "telegram",
        "ватсап" | "вотсап" | "whatsapp" => "whatsapp",
        "хром" => "chrome",
        "брейв" | "брэйв" => "brave",
        "блокнот" | "notepad" => if cfg!(windows) { "notepad" } else { "textedit" },
        "проводник" | "explorer" | "file explorer" => if cfg!(windows) { "file explorer" } else { "finder" },
        "калькулятор" | "rechner" => "calculator",
        "обсидиан" => "obsidian",
        "ноушен" | "ноушн" => "notion",
        "дискорд" => "discord",
        "спотифай" => "spotify",
        "вс код" | "vs code" | "вскод" => "visual studio code",
        "настройки" | "einstellungen" | "settings" => if cfg!(windows) { "settings" } else { "system settings" },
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
    if cfg!(windows) {
        shell_open(&format!("shell:AppsFolder\\{}", app.app_id))
    } else {
        shell_open(&app.app_id)
    }
}

pub fn shell_open(target: &str) -> Result<(), String> {
    if !cfg!(windows) && !std::path::Path::new(target).exists() {
        return Err(format!("Not found: {target}"));
    }
    Command::new(if cfg!(windows) { "explorer.exe" } else { "/usr/bin/open" }).arg(target).quiet().spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn open_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http(s) links".into());
    }
    let mut c = if cfg!(windows) { Command::new("rundll32") } else { Command::new("/usr/bin/open") };
    if cfg!(windows) {
        c.arg("url.dll,FileProtocolHandler");
    }
    c.arg(url).quiet().spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Папки пользователя: «Downloads», «Загрузки», «Desktop», %USERPROFILE%…
pub fn user_dir(name: &str) -> Option<std::path::PathBuf> {
    let home = home()?;
    let n = name.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase();
    let sub = match n.as_str() {
        "downloads" | "загрузки" | "download" => "Downloads",
        "documents" | "документы" | "dokumente" => "Documents",
        "desktop" | "рабочий стол" | "schreibtisch" => "Desktop",
        "pictures" | "изображения" | "картинки" | "фото" | "bilder" => "Pictures",
        "videos" | "видео" => if cfg!(windows) { "Videos" } else { "Movies" },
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
        if let Some(h) = home() {
            p = format!("{}{rest}", h.display());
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
        ["desktop", "documents", "downloads", "pictures", "videos", "music"].iter().filter_map(|d| user_dir(d)).collect()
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
