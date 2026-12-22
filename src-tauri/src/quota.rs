//! Лимиты Groq по моделям: сколько запросов осталось и какая модель сейчас свободна.
//! Бесплатный тариф даёт каждой модели свой дневной запас, поэтому исчерпанную модель сразу пропускаем.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const DAY_MS: f64 = 86_400_000.0;

#[derive(Serialize, Deserialize, Clone, Copy, Default, Debug)]
#[serde(default)]
pub struct Model {
    /// Запросов в сутки по тарифу.
    pub limit: u32,
    pub left: f64,
    /// Когда сервер назвал эти числа (мс).
    pub at: i64,
    /// Токенов осталось в текущей минуте.
    pub tokens: f64,
    pub tokens_limit: f64,
    pub blocked_until: i64,
}

impl Model {
    /// Запас пополняется равномерно, а не в полночь.
    fn left_at(&self, now: i64) -> f64 {
        let back = (now - self.at).max(0) as f64 / DAY_MS * self.limit as f64;
        (self.left + back).min(self.limit as f64)
    }
    fn tokens_at(&self, now: i64) -> f64 {
        if self.tokens_limit <= 0.0 {
            return f64::MAX;
        }
        (self.tokens + (now - self.at).max(0) as f64 / 60_000.0 * self.tokens_limit).min(self.tokens_limit)
    }
}

pub struct Quota {
    map: Mutex<HashMap<String, Model>>,
    file: PathBuf,
}

/// Числа из заголовков ответа.
#[derive(Default, Clone, Copy, Debug)]
pub struct Seen {
    pub limit: Option<u32>,
    pub left: Option<u32>,
    pub tokens_limit: Option<f64>,
    pub tokens: Option<f64>,
    /// Секунды из retry-after при ответе 429.
    pub retry_secs: Option<f64>,
}

impl Seen {
    pub fn from(status: u16, h: &reqwest::header::HeaderMap) -> Seen {
        let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<f64>().ok());
        Seen {
            limit: get("x-ratelimit-limit-requests").map(|v| v as u32),
            left: get("x-ratelimit-remaining-requests").map(|v| v as u32),
            tokens_limit: get("x-ratelimit-limit-tokens"),
            tokens: get("x-ratelimit-remaining-tokens"),
            retry_secs: (status == 429).then(|| get("retry-after").unwrap_or(15.0)),
        }
    }
}

impl Quota {
    pub fn load(dir: &std::path::Path) -> Self {
        let file = dir.join("limits.json");
        let map = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Quota { map: Mutex::new(map), file }
    }

    pub fn note(&self, model: &str, seen: Seen, now: i64) {
        let mut map = self.map.lock().unwrap();
        let m = map.entry(model.to_string()).or_default();
        if seen.limit.is_none() && seen.left.is_none() && seen.retry_secs.is_none() {
            return;
        }
        let left = m.left_at(now);
        m.limit = seen.limit.unwrap_or(m.limit);
        m.left = seen.left.map(|v| v as f64).unwrap_or(left);
        m.tokens_limit = seen.tokens_limit.unwrap_or(m.tokens_limit);
        m.tokens = seen.tokens.unwrap_or(m.tokens_limit);
        m.at = now;
        m.blocked_until = match seen.retry_secs {
            Some(s) => {
                if s > 90.0 {
                    m.left = 0.0;
                }
                now + (s * 1000.0) as i64
            }
            None => 0,
        };
        let _ = std::fs::write(&self.file, serde_json::to_vec(&*map).unwrap_or_default());
    }

    /// Модели по порядку, без занятых и исчерпанных. tokens — сколько нужно на запрос.
    pub fn ready<'a>(&self, order: &[&'a str], tokens: f64, now: i64) -> Vec<&'a str> {
        let map = self.map.lock().unwrap();
        order
            .iter()
            .copied()
            .filter(|m| map.get(*m).map_or(true, |m| now >= m.blocked_until && (m.limit == 0 || m.left_at(now) >= 1.0) && m.tokens_at(now) >= tokens.min(m.tokens_limit * 0.98)))
            .collect()
    }

    /// Сколько запросов осталось у модели; None — ещё не спрашивали.
    pub fn left(&self, model: &str, now: i64) -> Option<(u32, u32)> {
        self.map.lock().unwrap().get(model).filter(|m| m.limit > 0).map(|m| (if now < m.blocked_until && m.left < 1.0 { 0 } else { m.left_at(now) as u32 }, m.limit))
    }

    /// Через сколько секунд освободится первая из моделей.
    pub fn wait_secs(&self, order: &[&str], now: i64) -> u64 {
        let map = self.map.lock().unwrap();
        order
            .iter()
            .filter_map(|m| map.get(*m))
            .map(|m| {
                let refill = if m.limit > 0 { ((1.0 - m.left_at(now)).max(0.0) / m.limit as f64 * DAY_MS) as i64 } else { 0 };
                (m.blocked_until - now).max(refill).max(0) as u64 / 1000
            })
            .min()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_exhausted_models_until_refill() {
        let dir = std::env::temp_dir().join(format!("voxly-quota-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let q = Quota::load(&dir);
        let t = 1_000_000_000_000;
        assert_eq!(q.ready(&["a", "b"], 0.0, t), ["a", "b"]);
        assert_eq!(q.left("a", t), None);
        q.note("a", Seen { limit: Some(100), left: Some(0), retry_secs: Some(864.0), ..Default::default() }, t);
        q.note("b", Seen { limit: Some(100), left: Some(40), tokens_limit: Some(8000.0), tokens: Some(1000.0), ..Default::default() }, t);
        assert_eq!(q.ready(&["a", "b"], 0.0, t), ["b"]);
        assert_eq!(q.left("a", t), Some((0, 100)));
        assert_eq!(q.wait_secs(&["a"], t), 864);
        // минутный запас токенов
        assert!(q.ready(&["b"], 3000.0, t).is_empty());
        assert_eq!(q.ready(&["b"], 3000.0, t + 20_000), ["b"]);
        // через 15 минут вернулся один запрос; состояние переживает перезапуск
        let q = Quota::load(&dir);
        assert_eq!(q.ready(&["a", "b"], 0.0, t + 900_000), ["a", "b"]);
        assert_eq!(q.left("b", t + 864_000), Some((41, 100)));
        // ответ без лимитов (платный тариф) ничего не ломает
        q.note("c", Seen::default(), t);
        assert_eq!(q.ready(&["c"], 500.0, t), ["c"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
