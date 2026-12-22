//! Система: окна (список, фокус, свернуть/развернуть/закрыть), процессы, keep awake, блокировка.
use serde::Serialize;
use std::sync::Mutex;

#[cfg_attr(windows, path = "win/sys.rs")]
#[cfg_attr(target_os = "macos", path = "mac/sys.rs")]
mod os;
pub use os::{focus, window_action, windows};

#[derive(Debug, Clone, Serialize)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub exe: String,
    pub minimized: bool,
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace(".exe", "")
}

/// Найти окно по части заголовка или имени программы.
pub fn find_window(q: &str) -> Option<Win> {
    let q = norm(q.trim());
    if q.is_empty() {
        return None;
    }
    let all = windows();
    all.iter()
        .find(|w| norm(&w.exe) == q)
        .or_else(|| all.iter().find(|w| norm(&w.exe).contains(&q) || q.contains(&norm(&w.exe)) && !w.exe.is_empty()))
        .or_else(|| all.iter().find(|w| w.title.to_lowercase().contains(&q)))
        .or_else(|| {
            // по словам: «окно телеграма» → telegram
            let words: Vec<&str> = q.split_whitespace().filter(|w| w.len() >= 3).collect();
            all.iter().find(|w| {
                let hay = format!("{} {}", w.title.to_lowercase(), norm(&w.exe));
                words.iter().any(|x| hay.contains(&x.chars().take(5).collect::<String>()))
            })
        })
        .cloned()
}

// ---------------- процессы ----------------

#[derive(Debug, Clone, Serialize)]
pub struct Proc {
    pub name: String,
    pub count: usize,
    pub cpu: f32,
    pub mem_mb: u64,
}

pub fn processes(sort_cpu: bool, top: usize) -> Vec<Proc> {
    use sysinfo::{ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::All, true);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(std::time::Duration::from_millis(250)));
    s.refresh_processes(ProcessesToUpdate::All, true);
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    let mut map: std::collections::HashMap<String, Proc> = std::collections::HashMap::new();
    for p in s.processes().values() {
        let name = p.name().to_string_lossy().to_string();
        if name.is_empty() || name == "System Idle Process" {
            continue;
        }
        let e = map.entry(name.to_lowercase()).or_insert(Proc { name: name.clone(), count: 0, cpu: 0.0, mem_mb: 0 });
        e.count += 1;
        e.cpu += p.cpu_usage() / cpus;
        e.mem_mb += p.memory() / 1_048_576;
    }
    let mut v: Vec<Proc> = map.into_values().collect();
    if sort_cpu {
        v.sort_by(|a, b| b.cpu.partial_cmp(&a.cpu).unwrap_or(std::cmp::Ordering::Equal));
    } else {
        v.sort_by(|a, b| b.mem_mb.cmp(&a.mem_mb));
    }
    v.truncate(top);
    v
}

/// Завершить все процессы с этим именем; restart — запустить заново.
pub fn end_process(name: &str, restart: bool) -> Result<String, String> {
    use sysinfo::{ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::All, true);
    let n = name.trim().to_lowercase();
    let n = n.trim_end_matches(".exe");
    let mut exe = None;
    let mut killed = 0;
    for p in s.processes().values() {
        let pn = p.name().to_string_lossy().to_lowercase();
        if pn.trim_end_matches(".exe") == n {
            if exe.is_none() {
                exe = p.exe().map(|x| x.to_path_buf());
            }
            if p.kill() {
                killed += 1;
            }
        }
    }
    if killed == 0 {
        return Err(format!("Процесс «{name}» не найден"));
    }
    if restart {
        if let Some(e) = exe {
            std::thread::sleep(std::time::Duration::from_millis(800));
            std::process::Command::new(e).spawn().map_err(|e| e.to_string())?;
            return Ok(format!("Перезапустил {name}"));
        }
    }
    Ok(format!("Завершил {name} ({killed})"))
}

// ---------------- keep awake ----------------

#[derive(Debug, Clone, Serialize, Default)]
pub struct Awake {
    pub mode: String,  // off | hour | until18 | workdays | forever
    pub until: i64,    // ms, 0 = без срока
}

pub static AWAKE: Mutex<Awake> = Mutex::new(Awake { mode: String::new(), until: 0 });

fn awake_active(a: &Awake) -> bool {
    use chrono::{Datelike, Timelike};
    let now = chrono::Local::now();
    match a.mode.as_str() {
        "hour" | "until18" => now.timestamp_millis() < a.until,
        "forever" => true,
        "workdays" => now.weekday().num_days_from_monday() < 5 && (9..18).contains(&now.hour()),
        _ => false,
    }
}

pub fn set_awake(mode: &str) -> Awake {
    use chrono::Timelike;
    let now = chrono::Local::now();
    let until = match mode {
        "hour" => now.timestamp_millis() + 3_600_000,
        "until18" => {
            let t = now.with_hour(18).and_then(|t| t.with_minute(0)).unwrap_or(now);
            if t > now { t.timestamp_millis() } else { (t + chrono::Duration::days(1)).timestamp_millis() }
        }
        _ => 0,
    };
    let a = Awake { mode: if mode == "off" { String::new() } else { mode.into() }, until };
    *AWAKE.lock().unwrap() = a.clone();
    a
}

/// Поток, который держит систему бодрой, пока режим активен (состояние привязано к потоку).
pub fn start_awake_thread() {
    std::thread::spawn(|| {
        let mut on = false;
        loop {
            let want = awake_active(&AWAKE.lock().unwrap());
            if want != on {
                os::keep_awake(want);
                on = want;
            }
            let expired = {
                let a = AWAKE.lock().unwrap();
                matches!(a.mode.as_str(), "hour" | "until18") && chrono::Local::now().timestamp_millis() >= a.until
            };
            if expired {
                set_awake("off");
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn list() {
        let w = super::windows();
        // macOS shows windows only after the Accessibility permission, which a test run does not have
        assert!(!w.is_empty() || cfg!(target_os = "macos"));
        let p = super::processes(false, 5);
        assert_eq!(p.len(), 5);
        println!("{w:?}\n{p:?}");
    }
}

#[cfg(test)]
mod ext_tests {
    use super::*;
    #[test]
    fn awake_modes() {
        let now = chrono::Local::now().timestamp_millis();
        let a = set_awake("hour");
        assert!(a.until - now >= 3_590_000 && a.until - now <= 3_610_000);
        assert!(awake_active(&a));
        let a = set_awake("until18");
        assert!(a.until > now && a.until - now <= 86_400_000);
        let a = set_awake("off");
        assert!(a.mode.is_empty() && !awake_active(&a));
    }
    #[test]
    fn process_list() {
        let p = processes(true, 20);
        assert!(!p.is_empty());
        assert!(p.iter().any(|x| x.mem_mb > 0));
    }
}
