//! Простой лог в папку данных программы/voxly.log
use std::io::Write;
pub fn log(msg: &str) {
    let dir = format!("{}/io.github.shainykowfo.voxly", crate::apps::data_dir().display());
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.clone() + "/voxly.log";
    // не даём логу расти бесконечно
    if std::fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.clone() + "/voxly.old.log");
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir + "/voxly.log") {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), msg);
    }
}
