//! История диктовок (только на устройстве, history.json) и статистика (stats.json): слова, время, wpm, серия дней.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HistoryItem {
    pub id: u64,
    pub ts: i64,
    /// dictation | command | agent | snippet
    pub kind: String,
    pub text: String,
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
    pub audio: bool,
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

/// Средняя скорость печати для «во сколько раз быстрее» и «сэкономлено времени».
pub const TYPING_WPM: f64 = 40.0;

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
        *self.per_day.entry(chrono::Local::now().format("%Y-%m-%d").to_string()).or_insert(0) += words;
    }

    pub fn wpm(&self) -> f64 {
        if self.total_speech_ms < 1000 {
            return 0.0;
        }
        self.total_words as f64 / (self.total_speech_ms as f64 / 60000.0)
    }

    /// Сэкономлено минут: время печати этих слов минус время, ушедшее на речь.
    pub fn saved_min(&self) -> f64 {
        (self.total_words as f64 / TYPING_WPM - self.total_speech_ms as f64 / 60000.0).max(0.0)
    }

    /// Серия дней подряд с диктовкой, заканчивается сегодня или вчера.
    pub fn streak(&self, today: chrono::NaiveDate) -> u32 {
        let has = |d: chrono::NaiveDate| self.per_day.contains_key(&d.format("%Y-%m-%d").to_string());
        let mut d = if has(today) { today } else { today - chrono::Duration::days(1) };
        let mut n = 0;
        while has(d) {
            n += 1;
            d -= chrono::Duration::days(1);
        }
        n
    }

    /// Слова за последние n дней (старые → новые) для полоски на Home.
    pub fn last_days(&self, today: chrono::NaiveDate, n: i64) -> Vec<(String, u64)> {
        (0..n)
            .rev()
            .map(|i| {
                let d = (today - chrono::Duration::days(i)).format("%Y-%m-%d").to_string();
                let w = *self.per_day.get(&d).unwrap_or(&0);
                (d, w)
            })
            .collect()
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

pub fn search<'a>(items: &'a [HistoryItem], q: &str, kind: &str, limit: usize) -> Vec<&'a HistoryItem> {
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(|w| w.to_string()).collect();
    items
        .iter()
        .filter(|i| kind.is_empty() || i.kind == kind)
        .filter(|i| {
            if words.is_empty() {
                return true;
            }
            let hay = format!("{} {} {}", i.text.to_lowercase(), i.raw.to_lowercase(), i.app.to_lowercase());
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stats() {
        let mut s = Stats::default();
        let today = chrono::Local::now().date_naive();
        s.add(120, 60_000);
        assert_eq!(s.wpm().round(), 120.0);
        assert!((s.saved_min() - 2.0).abs() < 1e-9);
        assert_eq!(s.streak(today), 1);
        s.per_day.insert((today - chrono::Duration::days(1)).format("%Y-%m-%d").to_string(), 5);
        s.per_day.insert((today - chrono::Duration::days(3)).format("%Y-%m-%d").to_string(), 5);
        assert_eq!(s.streak(today), 2);
        assert_eq!(s.last_days(today, 14).len(), 14);
        let mut items = vec![HistoryItem { id: 1, ts: 0, ..Default::default() }, HistoryItem { id: 2, ts: 10 * 86_400_000, text: "Hello world".into(), ..Default::default() }];
        assert_eq!(search(&items, "world", "", 10).len(), 1);
        assert_eq!(prune(&mut items, 7, 12 * 86_400_000), vec![1]);
        assert_eq!(items.len(), 1);
    }
}
