//! История диктовок (только на устройстве, history.json) и статистика (stats.json).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HistoryItem {
    pub id: u64,
    pub ts: i64,
    /// dictation | snippet; из прежних версий — command | agent
    pub kind: String,
    pub text: String,
    /// Как распознал Whisper, до правки.
    pub raw: String,
    pub app: String,
    pub app_path: String,
    pub title: String,
    pub style: String,
    pub lang: String,
    pub words: u64,
    pub duration_ms: u64,
    pub latency_ms: u64,
    pub status: String,
    pub error: String,
    /// Запись лежит в папке audio.
    pub audio: bool,
    pub letter: bool,
    /// Человек исправил текст в истории.
    pub edited: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Stats {
    pub total_words: u64,
    pub total_speech_ms: u64,
    pub dictations: u64,
    /// YYYY-MM-DD → слова за день
    pub per_day: BTreeMap<String, u64>,
    /// старый формат 0.1
    #[serde(skip_serializing)]
    pub days: Vec<String>,
}

/// Средняя скорость печати — для «сэкономлено времени».
const TYPING_WPM: f64 = 40.0;

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

impl Stats {
    pub fn migrate(&mut self) {
        for d in std::mem::take(&mut self.days) {
            self.per_day.entry(d).or_insert(0);
        }
    }

    pub fn add(&mut self, words: u64, speech_ms: u64) {
        if words == 0 {
            return;
        }
        self.total_words += words;
        self.total_speech_ms += speech_ms;
        self.dictations += 1;
        *self.per_day.entry(today()).or_insert(0) += words;
    }

    pub fn words_today(&self) -> u64 {
        self.per_day.get(&today()).copied().unwrap_or(0)
    }

    /// Сэкономлено минут: время печати этих слов минус время, ушедшее на речь.
    pub fn saved_min(&self) -> f64 {
        (self.total_words as f64 / TYPING_WPM - self.total_speech_ms as f64 / 60000.0).max(0.0)
    }
}

/// Убрать записи старше срока хранения (0 — хранить всегда).
pub fn prune(items: &mut Vec<HistoryItem>, retention_days: u32, now_ms: i64) -> Vec<u64> {
    if retention_days == 0 {
        return vec![];
    }
    let cut = now_ms - retention_days as i64 * 86_400_000;
    let gone: Vec<u64> = items.iter().filter(|i| i.ts < cut).map(|i| i.id).collect();
    items.retain(|i| i.ts >= cut);
    gone
}

/// Все слова запроса есть в тексте, расшифровке или названии приложения. ё и е — одна буква.
pub fn search<'a>(items: &'a [HistoryItem], q: &str) -> Vec<&'a HistoryItem> {
    let low = |s: &str| s.to_lowercase().replace('ё', "е");
    let words: Vec<String> = low(q).split_whitespace().map(|w| w.to_string()).collect();
    items
        .iter()
        .filter(|i| {
            let hay = if words.is_empty() { String::new() } else { low(&format!("{} {} {}", i.text, i.raw, i.app)) };
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stats_and_search() {
        let mut s = Stats::default();
        s.add(120, 60_000);
        assert!((s.saved_min() - 2.0).abs() < 1e-9);
        assert_eq!(s.words_today(), 120);
        let mut items = vec![HistoryItem { id: 1, ts: 0, ..Default::default() }, HistoryItem { id: 2, ts: 10 * 86_400_000, text: "Зелёный свет, world".into(), ..Default::default() }];
        assert_eq!(search(&items, "WORLD зеленый").len(), 1);
        assert_eq!(search(&items, "").len(), 2);
        assert_eq!(prune(&mut items, 7, 12 * 86_400_000), vec![1]);
        assert_eq!(items.len(), 1);
    }
    #[test]
    fn old_records_load() {
        let h: Vec<HistoryItem> = serde_json::from_str(r#"[{"id":5,"kind":"agent","text":"x","status":"ok"}]"#).unwrap();
        assert!(h[0].kind == "agent" && !h[0].edited);
    }
}
