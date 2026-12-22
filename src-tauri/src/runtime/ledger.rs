use crate::runtime::paths::write_text_atomic;
use chrono::{DateTime, Datelike, Local, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub const VALID_HARNESSES: &[&str] = &["antigravity", "codex", "deepseek"];

pub fn normalize_harness(h: &str) -> String {
    if VALID_HARNESSES.contains(&h) {
        h.to_string()
    } else {
        "antigravity".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordTokens {
    pub input: Option<u64>,
    pub cache: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRecord {
    pub id: String,
    pub harness: String,
    pub session_id: String,
    pub step_index: u64,
    pub timestamp: String,
    pub date: String,
    pub tokens: RecordTokens,
    pub status: String,
    pub kind: String,
    pub quality: String,
}

#[derive(Debug, Clone)]
pub struct StepInput {
    pub harness: String,
    pub session_id: String,
    pub step_index: u64,
    pub created_at: String,
    pub status: String,
    pub input_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerDiskFile {
    schema_version: u32,
    records: Vec<LedgerRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AggregatedTokens {
    pub prompt: Option<u64>,
    pub cache: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BucketSummary {
    pub date: String,
    pub today_tokens: AggregatedTokens,
    pub today_steps: usize,
    pub today_cost: Option<f64>,
    pub today_cache_hit_rate: Option<f64>,
    pub week_tokens: AggregatedTokens,
    pub week_steps: usize,
    pub week_cost: Option<f64>,
    pub week_cache_hit_rate: Option<f64>,
    pub month_tokens: AggregatedTokens,
    pub month_steps: usize,
    pub month_cost: Option<f64>,
    pub month_cache_hit_rate: Option<f64>,
    pub latest: Option<LedgerRecord>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerSnapshot {
    #[serde(flatten)]
    pub total: BucketSummary,
    pub by_harness: HashMap<String, BucketSummary>,
}

pub fn calculate_estimated_cost(tokens: &AggregatedTokens) -> Option<f64> {
    let prompt = tokens.prompt? as f64;
    let output = tokens.output? as f64;
    let cache = tokens.cache.unwrap_or(0) as f64;
    let raw = (prompt * 15.0 + cache * 1.5 + output * 75.0) / 1_000_000.0;
    if raw.is_finite() && raw >= 0.0 {
        Some(raw)
    } else {
        None
    }
}

pub fn calculate_cache_hit_rate(tokens: &AggregatedTokens) -> Option<f64> {
    let prompt = tokens.prompt? as f64;
    let cache = tokens.cache? as f64;
    let total_prompt = prompt + cache;
    if total_prompt <= 0.0 {
        return Some(0.0);
    }
    let rate = (cache / total_prompt) * 100.0;
    if rate.is_finite() {
        Some(rate)
    } else {
        None
    }
}

fn parse_ts_ms(ts: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(ts)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn local_date_from_ms(ts_ms: i64) -> String {
    match Local.timestamp_millis_opt(ts_ms).single() {
        Some(dt) => dt.format("%Y-%m-%d").to_string(),
        None => Local::now().format("%Y-%m-%d").to_string(),
    }
}

fn make_record(step: &StepInput, previous: Option<&LedgerRecord>) -> Option<LedgerRecord> {
    if step.status != "DONE" || step.session_id.is_empty() || step.session_id.len() > 256 {
        return None;
    }
    let ts_ms = parse_ts_ms(step.created_at.trim())?;
    let canonical_ts = previous
        .map(|p| p.timestamp.clone())
        .unwrap_or_else(|| {
            Utc.timestamp_millis_opt(ts_ms)
                .single()
                .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .unwrap_or_else(|| step.created_at.trim().to_string())
        });

    let input = previous.and_then(|p| p.tokens.input).or(step.input_tokens);
    let cache = previous
        .and_then(|p| p.tokens.cache)
        .or(step.cache_read_tokens);
    let output = previous
        .and_then(|p| p.tokens.output)
        .or(step.output_tokens);
    if input.is_none() && cache.is_none() && output.is_none() {
        return None;
    }
    let total = match (input, cache, output) {
        (Some(i), Some(c), Some(o)) => i.checked_add(c).and_then(|s| s.checked_add(o)),
        _ => None,
    };

    let harness = if !step.harness.is_empty() {
        normalize_harness(&step.harness)
    } else if let Some(p) = previous {
        normalize_harness(&p.harness)
    } else {
        "antigravity".to_string()
    };

    let final_ts_ms = parse_ts_ms(&canonical_ts).unwrap_or(ts_ms);
    Some(LedgerRecord {
        id: format!("{}:{}", step.session_id, step.step_index),
        harness,
        session_id: step.session_id.clone(),
        step_index: step.step_index,
        timestamp: canonical_ts,
        date: local_date_from_ms(final_ts_ms),
        tokens: RecordTokens {
            input,
            cache,
            output,
            total,
        },
        status: "DONE".to_string(),
        kind: "model-step".to_string(),
        quality: "observed".to_string(),
    })
}

pub struct UsageLedger {
    storage_path: Option<PathBuf>,
    records: HashMap<String, LedgerRecord>,
}

impl UsageLedger {
    pub fn new(storage_path: Option<PathBuf>) -> Self {
        let mut records = HashMap::new();
        if let Some(ref p) = storage_path {
            if let Ok(raw) = fs::read_to_string(p) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(arr) = val.get("records").and_then(|v| v.as_array()) {
                        for row in arr {
                            let Ok(rec) = serde_json::from_value::<LedgerRecord>(row.clone())
                            else {
                                continue;
                            };
                            let step = StepInput {
                                harness: rec.harness.clone(),
                                session_id: rec.session_id.clone(),
                                step_index: rec.step_index,
                                created_at: rec.timestamp.clone(),
                                status: rec.status.clone(),
                                input_tokens: rec.tokens.input,
                                cache_read_tokens: rec.tokens.cache,
                                output_tokens: rec.tokens.output,
                            };
                            if let Some(valid) = make_record(&step, None) {
                                if valid.id == rec.id {
                                    records.insert(valid.id.clone(), valid);
                                }
                            }
                        }
                    }
                }
            }
        }
        Self {
            storage_path,
            records,
        }
    }

    pub fn record_step(&mut self, step: &StepInput) -> Option<LedgerRecord> {
        let key = format!("{}:{}", step.session_id, step.step_index);
        let prev = self.records.get(&key);
        let next = make_record(step, prev)?;
        if let Some(p) = prev {
            if p.tokens == next.tokens {
                return None;
            }
        }
        self.records.insert(next.id.clone(), next.clone());
        Some(next)
    }

    pub fn save_at(&self, now_ms: i64) {
        let Some(ref path) = self.storage_path else {
            return;
        };
        let cutoff = now_ms - 90 * 86_400_000;
        let rows: Vec<LedgerRecord> = self
            .records
            .values()
            .filter(|r| parse_ts_ms(&r.timestamp).unwrap_or(0) >= cutoff)
            .cloned()
            .collect();
        let file = LedgerDiskFile {
            schema_version: 3,
            records: rows,
        };
        if let Ok(text) = serde_json::to_string_pretty(&file) {
            let _ = write_text_atomic(path, &text);
        }
    }

    pub fn save(&self) {
        self.save_at(Utc::now().timestamp_millis());
    }

    fn aggregate_tokens(rows: &[&LedgerRecord]) -> AggregatedTokens {
        let sum_opt = |f: fn(&RecordTokens) -> Option<u64>| -> Option<u64> {
            if rows.is_empty() {
                return None;
            }
            let mut acc: u64 = 0;
            for r in rows {
                let v = f(&r.tokens)?;
                acc = acc.checked_add(v)?;
            }
            Some(acc)
        };
        AggregatedTokens {
            prompt: sum_opt(|t| t.input),
            cache: sum_opt(|t| t.cache),
            output: sum_opt(|t| t.output),
            total: sum_opt(|t| t.total),
        }
    }

    fn build_bucket_summary(
        all_rows: &[&LedgerRecord],
        date: &str,
        week_start_ms: i64,
        month_start_ms: i64,
    ) -> BucketSummary {
        let today_rows: Vec<&LedgerRecord> = all_rows
            .iter()
            .copied()
            .filter(|r| r.date == date)
            .collect();
        let week_rows: Vec<&LedgerRecord> = all_rows
            .iter()
            .copied()
            .filter(|r| parse_ts_ms(&r.timestamp).unwrap_or(0) >= week_start_ms)
            .collect();
        let month_rows: Vec<&LedgerRecord> = all_rows
            .iter()
            .copied()
            .filter(|r| parse_ts_ms(&r.timestamp).unwrap_or(0) >= month_start_ms)
            .collect();

        let latest = all_rows
            .iter()
            .copied()
            .max_by(|a, b| a.timestamp.cmp(&b.timestamp))
            .cloned();

        let today_tokens = Self::aggregate_tokens(&today_rows);
        let week_tokens = Self::aggregate_tokens(&week_rows);
        let month_tokens = Self::aggregate_tokens(&month_rows);

        BucketSummary {
            date: date.to_string(),
            today_cost: calculate_estimated_cost(&today_tokens),
            today_cache_hit_rate: calculate_cache_hit_rate(&today_tokens),
            today_tokens,
            today_steps: today_rows.len(),
            week_cost: calculate_estimated_cost(&week_tokens),
            week_cache_hit_rate: calculate_cache_hit_rate(&week_tokens),
            week_tokens,
            week_steps: week_rows.len(),
            month_cost: calculate_estimated_cost(&month_tokens),
            month_cache_hit_rate: calculate_cache_hit_rate(&month_tokens),
            month_tokens,
            month_steps: month_rows.len(),
            latest,
        }
    }

    pub fn snapshot_at(&self, now_local: DateTime<Local>) -> LedgerSnapshot {
        let date = now_local.format("%Y-%m-%d").to_string();
        let weekday_offset = now_local.weekday().num_days_from_monday() as i64;
        let today_midnight = Local
            .with_ymd_and_hms(now_local.year(), now_local.month(), now_local.day(), 0, 0, 0)
            .earliest()
            .unwrap_or(now_local);
        let week_start_ms = today_midnight.timestamp_millis() - weekday_offset * 86_400_000;
        let month_start_ms = Local
            .with_ymd_and_hms(now_local.year(), now_local.month(), 1, 0, 0, 0)
            .earliest()
            .unwrap_or(now_local)
            .timestamp_millis();

        let all_rows: Vec<&LedgerRecord> = self.records.values().collect();
        let total = Self::build_bucket_summary(&all_rows, &date, week_start_ms, month_start_ms);

        let mut by_harness = HashMap::new();
        for &h in VALID_HARNESSES {
            let h_rows: Vec<&LedgerRecord> = all_rows
                .iter()
                .copied()
                .filter(|r| normalize_harness(&r.harness) == h)
                .collect();
            by_harness.insert(
                h.to_string(),
                Self::build_bucket_summary(&h_rows, &date, week_start_ms, month_start_ms),
            );
        }

        LedgerSnapshot { total, by_harness }
    }

    pub fn get_snapshot(&self) -> LedgerSnapshot {
        self.snapshot_at(Local::now())
    }
}
