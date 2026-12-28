use chrono::{DateTime, Datelike, Local, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;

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
    #[serde(skip)]
    pub(crate) ts_ms: i64,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LedgerDiskFileRef<'a> {
    schema_version: u32,
    records: Vec<&'a LedgerRecord>,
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
        ts_ms: final_ts_ms,
    })
}

/// 就地校验并规范化从磁盘反序列化的单条记录（与 make_record 规则完全等价，避免构造 StepInput 与重复克隆）
fn validate_loaded_record(mut rec: LedgerRecord) -> Option<LedgerRecord> {
    if rec.status != "DONE" || rec.session_id.is_empty() || rec.session_id.len() > 256 {
        return None;
    }
    let expected_id = format!("{}:{}", rec.session_id, rec.step_index);
    if rec.id != expected_id {
        return None;
    }
    if rec.tokens.input.is_none() && rec.tokens.cache.is_none() && rec.tokens.output.is_none() {
        return None;
    }
    let ts_ms = parse_ts_ms(rec.timestamp.trim())?;
    rec.harness = normalize_harness(&rec.harness);
    rec.tokens.total = match (rec.tokens.input, rec.tokens.cache, rec.tokens.output) {
        (Some(i), Some(c), Some(o)) => i.checked_add(c).and_then(|s| s.checked_add(o)),
        _ => None,
    };
    rec.date = local_date_from_ms(ts_ms);
    rec.kind = "model-step".to_string();
    rec.quality = "observed".to_string();
    rec.ts_ms = ts_ms;
    Some(rec)
}

#[derive(Default)]
struct OptSum {
    count: usize,
    poisoned: bool,
    sum: u64,
}

impl OptSum {
    #[inline]
    fn add(&mut self, v: Option<u64>) {
        self.count += 1;
        if self.poisoned {
            return;
        }
        match v.and_then(|x| self.sum.checked_add(x)) {
            Some(next) => self.sum = next,
            None => self.poisoned = true,
        }
    }

    #[inline]
    fn finish(&self) -> Option<u64> {
        if self.count == 0 || self.poisoned {
            None
        } else {
            Some(self.sum)
        }
    }
}

#[derive(Default)]
struct TokenAcc {
    prompt: OptSum,
    cache: OptSum,
    output: OptSum,
    total: OptSum,
    steps: usize,
}

impl TokenAcc {
    #[inline]
    fn push(&mut self, t: &RecordTokens) {
        self.steps += 1;
        self.prompt.add(t.input);
        self.cache.add(t.cache);
        self.output.add(t.output);
        self.total.add(t.total);
    }

    fn finish(&self) -> AggregatedTokens {
        AggregatedTokens {
            prompt: self.prompt.finish(),
            cache: self.cache.finish(),
            output: self.output.finish(),
            total: self.total.finish(),
        }
    }
}

#[derive(Default)]
struct BucketAcc<'a> {
    today: TokenAcc,
    week: TokenAcc,
    month: TokenAcc,
    latest: Option<&'a LedgerRecord>,
}

impl<'a> BucketAcc<'a> {
    #[inline]
    fn push(&mut self, r: &'a LedgerRecord, date: &str, week_start_ms: i64, month_start_ms: i64) {
        if r.date == date {
            self.today.push(&r.tokens);
        }
        if r.ts_ms >= week_start_ms {
            self.week.push(&r.tokens);
        }
        if r.ts_ms >= month_start_ms {
            self.month.push(&r.tokens);
        }
        if self
            .latest
            .map(|prev| r.timestamp > prev.timestamp)
            .unwrap_or(true)
        {
            self.latest = Some(r);
        }
    }

    fn into_summary(self, date: &str) -> BucketSummary {
        let today_tokens = self.today.finish();
        let week_tokens = self.week.finish();
        let month_tokens = self.month.finish();
        BucketSummary {
            date: date.to_string(),
            today_cost: calculate_estimated_cost(&today_tokens),
            today_cache_hit_rate: calculate_cache_hit_rate(&today_tokens),
            today_tokens,
            today_steps: self.today.steps,
            week_cost: calculate_estimated_cost(&week_tokens),
            week_cache_hit_rate: calculate_cache_hit_rate(&week_tokens),
            week_tokens,
            week_steps: self.week.steps,
            month_cost: calculate_estimated_cost(&month_tokens),
            month_cache_hit_rate: calculate_cache_hit_rate(&month_tokens),
            month_tokens,
            month_steps: self.month.steps,
            latest: self.latest.cloned(),
        }
    }
}

type SnapshotCacheKey = (u64, String, i64, i64);

pub struct UsageLedger {
    storage_path: Option<PathBuf>,
    records: HashMap<String, LedgerRecord>,
    revision: u64,
    dirty: bool,
    cached_snapshot: Option<(SnapshotCacheKey, Arc<LedgerSnapshot>)>,
}

impl UsageLedger {
    pub fn new(storage_path: Option<PathBuf>) -> Self {
        let mut records = HashMap::new();
        if let Some(ref p) = storage_path {
            if let Ok(raw) = fs::read_to_string(p) {
                // 两级加载：优先强类型直反序列化（避免 3MB Value DOM 树峰值内存）；遇单条损坏时回退逐行容错恢复
                if let Ok(disk) = serde_json::from_str::<LedgerDiskFile>(&raw) {
                    records.reserve(disk.records.len());
                    for rec in disk.records {
                        if let Some(valid) = validate_loaded_record(rec) {
                            records.insert(valid.id.clone(), valid);
                        }
                    }
                } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(arr) = val.get("records").and_then(|v| v.as_array()) {
                        records.reserve(arr.len());
                        for row in arr {
                            let Ok(rec) = serde_json::from_value::<LedgerRecord>(row.clone())
                            else {
                                continue;
                            };
                            if let Some(valid) = validate_loaded_record(rec) {
                                records.insert(valid.id.clone(), valid);
                            }
                        }
                    }
                }
            }
        }
        Self {
            storage_path,
            records,
            revision: 0,
            dirty: false,
            cached_snapshot: None,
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
        self.revision = self.revision.wrapping_add(1);
        self.dirty = true;
        self.cached_snapshot = None;
        Some(next)
    }

    pub fn save_at(&mut self, now_ms: i64) {
        let cutoff = now_ms - 90 * 86_400_000;
        let prev_len = self.records.len();
        self.records.retain(|_, r| r.ts_ms >= cutoff);
        if self.records.len() != prev_len {
            self.revision = self.revision.wrapping_add(1);
            self.cached_snapshot = None;
            if self.records.capacity() > self.records.len().saturating_mul(2) + 256 {
                self.records.shrink_to_fit();
            }
        }

        let Some(ref path) = self.storage_path else {
            self.dirty = false;
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let rows: Vec<&LedgerRecord> = self.records.values().collect();
        let file = LedgerDiskFileRef {
            schema_version: 3,
            records: rows,
        };
        let tmp = path.with_extension("json.tmp");
        let write_ok = (|| -> std::io::Result<()> {
            let f = File::create(&tmp)?;
            let mut writer = BufWriter::with_capacity(64 * 1024, f);
            serde_json::to_writer(&mut writer, &file).map_err(std::io::Error::other)?;
            writer.flush()?;
            drop(writer);
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path)?;
            Ok(())
        })();
        if write_ok.is_ok() {
            self.dirty = false;
        } else {
            let _ = fs::remove_file(&tmp);
        }
    }

    pub fn save(&mut self) {
        self.save_at(Utc::now().timestamp_millis());
    }

    pub fn flush_if_dirty(&mut self) {
        if self.dirty {
            self.save();
        }
    }

    fn compute_window_bounds(now_local: DateTime<Local>) -> (String, i64, i64) {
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
        (date, week_start_ms, month_start_ms)
    }

    fn build_snapshot_for_bounds(
        &self,
        date: &str,
        week_start_ms: i64,
        month_start_ms: i64,
    ) -> LedgerSnapshot {
        let mut total_acc = BucketAcc::default();
        let mut agy_acc = BucketAcc::default();
        let mut codex_acc = BucketAcc::default();
        let mut dsh_acc = BucketAcc::default();

        // 单遍聚合 total + 三端分桶，复用预解析的 ts_ms，零中间 Vec 与零 RFC3339 重复解析
        for r in self.records.values() {
            total_acc.push(r, date, week_start_ms, month_start_ms);
            match r.harness.as_str() {
                "codex" => codex_acc.push(r, date, week_start_ms, month_start_ms),
                "deepseek" => dsh_acc.push(r, date, week_start_ms, month_start_ms),
                _ => agy_acc.push(r, date, week_start_ms, month_start_ms),
            }
        }

        let mut by_harness = HashMap::with_capacity(VALID_HARNESSES.len());
        by_harness.insert("antigravity".to_string(), agy_acc.into_summary(date));
        by_harness.insert("codex".to_string(), codex_acc.into_summary(date));
        by_harness.insert("deepseek".to_string(), dsh_acc.into_summary(date));

        LedgerSnapshot {
            total: total_acc.into_summary(date),
            by_harness,
        }
    }

    #[cfg(test)]
    pub fn snapshot_at(&self, now_local: DateTime<Local>) -> LedgerSnapshot {
        let (date, week_start_ms, month_start_ms) = Self::compute_window_bounds(now_local);
        self.build_snapshot_for_bounds(&date, week_start_ms, month_start_ms)
    }

    pub fn get_snapshot_cached(&mut self) -> Arc<LedgerSnapshot> {
        let (date, week_start_ms, month_start_ms) = Self::compute_window_bounds(Local::now());
        if let Some((ref key, ref snap)) = self.cached_snapshot {
            if key.0 == self.revision
                && key.1 == date
                && key.2 == week_start_ms
                && key.3 == month_start_ms
            {
                return Arc::clone(snap);
            }
        }
        let snap = Arc::new(self.build_snapshot_for_bounds(&date, week_start_ms, month_start_ms));
        self.cached_snapshot = Some((
            (self.revision, date, week_start_ms, month_start_ms),
            Arc::clone(&snap),
        ));
        snap
    }
}
