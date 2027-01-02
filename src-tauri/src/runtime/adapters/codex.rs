use crate::runtime::adapters::AdapterEvent;
use crate::runtime::ledger::StepInput;
use chrono::{DateTime, TimeZone, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexQuotaSnapshot {
    pub five_hour: Option<f64>,
    pub weekly: Option<f64>,
    pub primary_reset_at: Option<Value>,
    pub secondary_reset_at: Option<Value>,
    pub plan_type: Option<String>,
    pub fetched_at: Option<i64>,
    pub online: bool,
    pub source: String,
    pub source_name: String,
    pub model1_label: String,
    pub model2_label: String,
}

impl Default for CodexQuotaSnapshot {
    fn default() -> Self {
        Self {
            five_hour: None,
            weekly: None,
            primary_reset_at: None,
            secondary_reset_at: None,
            plan_type: None,
            fetched_at: None,
            online: false,
            source: "codex-log".to_string(),
            source_name: "Codex 本地日志".to_string(),
            model1_label: "5 小时".to_string(),
            model2_label: "1 周".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCodexRateLimits {
    pub five_hour: Option<f64>,
    pub weekly: Option<f64>,
    pub primary_reset_at: Option<Value>,
    pub secondary_reset_at: Option<Value>,
    pub plan_type: Option<String>,
}

fn extract_window_pct(win: Option<&Value>) -> Option<f64> {
    let obj = win?.as_object()?;
    if let Some(rem) = obj
        .get("remaining_percent")
        .or_else(|| obj.get("remainingPercent"))
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite())
    {
        return Some((rem.clamp(0.0, 100.0) * 10.0).round() / 10.0);
    }
    if let Some(used) = obj
        .get("used_percent")
        .or_else(|| obj.get("usedPercent"))
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite())
    {
        return Some(((100.0 - used).clamp(0.0, 100.0) * 10.0).round() / 10.0);
    }
    if let Some(frac) = obj
        .get("remainingFraction")
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite())
    {
        return Some(((frac * 100.0).clamp(0.0, 100.0) * 10.0).round() / 10.0);
    }
    None
}

pub fn parse_codex_rate_limits(rate_limits: &Value) -> Option<ParsedCodexRateLimits> {
    let obj = rate_limits.as_object()?;
    let primary = extract_window_pct(obj.get("primary"));
    let secondary = extract_window_pct(obj.get("secondary"));
    if primary.is_none() && secondary.is_none() {
        return None;
    }
    let primary_reset_at = obj
        .get("primary")
        .and_then(|w| w.get("resets_at").or_else(|| w.get("resetsAt")))
        .cloned();
    let secondary_reset_at = obj
        .get("secondary")
        .and_then(|w| w.get("resets_at").or_else(|| w.get("resetsAt")))
        .cloned();
    let plan_type = obj
        .get("plan_type")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    Some(ParsedCodexRateLimits {
        five_hour: primary,
        weekly: secondary,
        primary_reset_at,
        secondary_reset_at,
        plan_type,
    })
}

struct CodexFileCursor {
    offset: u64,
    pending: Vec<u8>,
    baseline_size: u64,
    step_seq: u64,
    last_total_tokens: Option<u64>,
    current_model: Option<String>,
    discarding: bool,
}

pub struct CodexAdapter {
    codex_dir: PathBuf,
    explicit_file: Option<PathBuf>,
    cursors: HashMap<PathBuf, CodexFileCursor>,
    pub quota_snapshot: CodexQuotaSnapshot,
    pub last_file_count: usize,
}

impl CodexAdapter {
    pub fn new(codex_dir: PathBuf, explicit_file: Option<PathBuf>) -> Self {
        Self {
            codex_dir,
            explicit_file,
            cursors: HashMap::new(),
            quota_snapshot: CodexQuotaSnapshot::default(),
            last_file_count: 0,
        }
    }

    fn walk_sessions(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, u64, u128)>) {
        if depth > 4 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
        for ent in entries.flatten() {
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            let path = ent.path();
            if ft.is_dir() {
                let name = ent.file_name().to_string_lossy().into_owned();
                subdirs.push((name, path));
            } else if ft.is_file()
                && path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|e| e.eq_ignore_ascii_case("jsonl"))
                    .unwrap_or(false)
            {
                // Windows 下 ent.metadata() 直接复用 FindNextFileW 数据，免除额外 GetFileAttributesExW 系统调用
                if let Ok(meta) = ent.metadata() {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    out.push((path, meta.len(), mtime));
                }
            }
        }
        // 按日期目录倒序遍历（最新年/月/日优先），非纯数字目录排在前面确保兜底不遗漏
        subdirs.sort_by(|(a, _), (b, _)| {
            let a_num = !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit());
            let b_num = !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit());
            match (a_num, b_num) {
                (false, true) => std::cmp::Ordering::Less,
                (true, false) => std::cmp::Ordering::Greater,
                _ => b.cmp(a),
            }
        });
        for (name, sub) in subdirs {
            let is_num = !name.is_empty() && name.bytes().all(|c| c.is_ascii_digit());
            if is_num && out.len() >= 64 && depth >= 1 {
                break;
            }
            Self::walk_sessions(&sub, depth + 1, out);
        }
    }

    fn tracked_files_with_meta(&self) -> Vec<(PathBuf, u64, u128)> {
        let mut list = Vec::with_capacity(self.cursors.len());
        for path in self.cursors.keys() {
            if let Ok(meta) = fs::metadata(path) {
                if meta.is_file() {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    list.push((path.clone(), meta.len(), mtime));
                }
            }
        }
        list
    }

    fn files_with_meta(&self) -> Vec<(PathBuf, u64, u128)> {
        if let Some(ref f) = self.explicit_file {
            return match fs::metadata(f) {
                Ok(meta) if meta.is_file() => {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    vec![(f.clone(), meta.len(), mtime)]
                }
                _ => Vec::new(),
            };
        }
        let mut found = Vec::new();
        Self::walk_sessions(&self.codex_dir.join("sessions"), 0, &mut found);
        found.sort_by_key(|a| std::cmp::Reverse(a.2));
        found.truncate(32);
        found
    }

    #[cfg(test)]
    pub fn scan(&mut self) -> Vec<AdapterEvent> {
        self.scan_with_discovery(true)
    }

    pub fn scan_with_discovery(&mut self, full_discovery: bool) -> Vec<AdapterEvent> {
        let files = if full_discovery || self.cursors.is_empty() || self.explicit_file.is_some() {
            let discovered = self.files_with_meta();
            let active: HashSet<PathBuf> = discovered.iter().map(|(p, _, _)| p.clone()).collect();
            self.cursors.retain(|k, _| active.contains(k));
            discovered
        } else {
            self.tracked_files_with_meta()
        };

        let mut events = Vec::new();
        let mut readable = 0usize;
        let mut latest_quota_ts = self.quota_snapshot.fetched_at.unwrap_or(0);
        let mut chunk: Option<Vec<u8>> = None;

        for (file, file_size, mtime_u128) in files {
            let file_mtime_ms = mtime_u128 as i64;

            let cursor = self
                .cursors
                .entry(file.clone())
                .or_insert_with(|| CodexFileCursor {
                    offset: 0,
                    pending: Vec::new(),
                    baseline_size: file_size,
                    step_seq: 0,
                    last_total_tokens: None,
                    current_model: None,
                    discarding: false,
                });

            if file_size < cursor.offset {
                cursor.offset = 0;
                cursor.pending.clear();
                cursor.baseline_size = file_size;
                cursor.step_seq = 0;
                cursor.last_total_tokens = None;
                cursor.current_model = None;
                cursor.discarding = false;
            }

            if file_size <= cursor.offset {
                readable += 1;
                continue;
            }

            let stem = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("session");
            let session_id = format!("codex:{stem}");

            if let Ok(mut fh) = File::open(&file) {
                let mut budget: usize = 8 * 1024 * 1024;
                let buf = chunk.get_or_insert_with(|| vec![0u8; 262_144]);

                while cursor.offset < file_size && budget > 0 {
                    let want = ((file_size - cursor.offset) as usize)
                        .min(buf.len())
                        .min(budget);
                    if fh.seek(SeekFrom::Start(cursor.offset)).is_err() {
                        break;
                    }
                    let Ok(n) = fh.read(&mut buf[..want]) else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    cursor.offset += n as u64;
                    budget -= n;
                    cursor.pending.extend_from_slice(&buf[..n]);

                    let mut start = 0usize;
                    while let Some(rel_pos) = cursor.pending[start..].iter().position(|&b| b == b'\n')
                    {
                        let nl = start + rel_pos;
                        let line = &cursor.pending[start..nl];
                        let remaining_after = (cursor.pending.len() - (nl + 1)) as u64;
                        start = nl + 1;

                        if cursor.discarding {
                            cursor.discarding = false;
                            continue;
                        }
                        if line.is_empty() || line.len() > 4 * 1024 * 1024 {
                            continue;
                        }
                        let Ok(raw_str) = std::str::from_utf8(line) else {
                            continue;
                        };
                        if !raw_str.contains("\"token_count\"")
                            && !raw_str.contains("\"task_started\"")
                            && !raw_str.contains("\"task_complete\"")
                            && !raw_str.contains("\"turn_context\"")
                            && !raw_str.contains("\"token_usage_record\"")
                        {
                            continue;
                        }

                        let Ok(obj) = serde_json::from_str::<Value>(raw_str) else {
                            continue;
                        };
                        let top_type = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        // turn_context / token_usage_record 携带本轮实际模型名（不重复计步，仅更新上下文模型）
                        if top_type == "turn_context" || top_type == "token_usage_record" {
                            if let Some(m) = obj
                                .pointer("/payload/model")
                                .or_else(|| obj.get("model"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                            {
                                cursor.current_model = Some(m.to_string());
                            }
                            continue;
                        }
                        if top_type != "event_msg" {
                            continue;
                        }
                        let Some(payload) = obj.get("payload") else {
                            continue;
                        };
                        let historical =
                            cursor.offset.saturating_sub(remaining_after) <= cursor.baseline_size;
                        let ptype = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");

                        if ptype == "task_started" {
                            if !historical {
                                events.push(AdapterEvent::TurnRunning { historical });
                            }
                            continue;
                        }
                        if ptype == "task_complete" {
                            if !historical {
                                events.push(AdapterEvent::TurnIdle { historical });
                            }
                            continue;
                        }
                        if ptype == "token_count" {
                            let ts_str = obj
                                .get("timestamp")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| {
                                    Utc.timestamp_millis_opt(file_mtime_ms)
                                        .single()
                                        .map(|dt| {
                                            dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                                        })
                                        .unwrap_or_default()
                                });
                            let ts_ms = DateTime::parse_from_rfc3339(&ts_str)
                                .ok()
                                .map(|dt| dt.timestamp_millis())
                                .unwrap_or(file_mtime_ms);

                            let rl_val = payload
                                .get("rate_limits")
                                .or_else(|| payload.pointer("/info/rate_limits"));
                            if let Some(rl) = rl_val.and_then(parse_codex_rate_limits) {
                                if ts_ms >= latest_quota_ts {
                                    latest_quota_ts = ts_ms;
                                    self.quota_snapshot = CodexQuotaSnapshot {
                                        five_hour: rl.five_hour,
                                        weekly: rl.weekly,
                                        primary_reset_at: rl.primary_reset_at,
                                        secondary_reset_at: rl.secondary_reset_at,
                                        plan_type: rl.plan_type,
                                        fetched_at: Some(ts_ms),
                                        online: true,
                                        source: "codex-log".to_string(),
                                        source_name: "Codex 本地日志".to_string(),
                                        model1_label: "5 小时窗口".to_string(),
                                        model2_label: "1 周窗口".to_string(),
                                    };
                                }
                            }

                            let total_acc = payload
                                .pointer("/info/total_token_usage/total_tokens")
                                .and_then(|v| v.as_u64());
                            if let Some(acc) = total_acc {
                                if cursor.last_total_tokens == Some(acc) {
                                    continue;
                                }
                                cursor.last_total_tokens = Some(acc);
                            }

                            if let Some(last_usage) = payload.pointer("/info/last_token_usage") {
                                let raw_input = last_usage
                                    .get("input_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                let cached = last_usage
                                    .get("cached_input_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                let cache_write = last_usage
                                    .get("cache_write_input_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                // Codex 的 input_tokens 已包含 cached_input_tokens 与 cache_write_input_tokens
                                let uncached = raw_input
                                    .saturating_sub(cached)
                                    .saturating_sub(cache_write);
                                let raw_output = last_usage
                                    .get("output_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                let reasoning_output = last_usage
                                    .get("reasoning_output_tokens")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                // 以 total_tokens 做算术实证校验：实机日志中 last_usage_includes_reasoning: false
                                // 仅表示上下文窗口统计口径，output_tokens 本身已包含 reasoning_output_tokens；
                                // 仅当 total_tokens 精确等于 raw_input + raw_output + reasoning_output 时才累加，防重算与漏算
                                let reported_total = last_usage
                                    .get("total_tokens")
                                    .and_then(|v| v.as_u64());
                                let output = if reasoning_output > 0
                                    && reported_total
                                        == Some(
                                            raw_input
                                                .saturating_add(raw_output)
                                                .saturating_add(reasoning_output),
                                        ) {
                                    raw_output.saturating_add(reasoning_output)
                                } else {
                                    raw_output
                                };
                                if uncached == 0 && cached == 0 && cache_write == 0 && output == 0 {
                                    continue;
                                }
                                let model = payload
                                    .pointer("/info/model")
                                    .or_else(|| payload.get("model"))
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.trim())
                                    .filter(|s| !s.is_empty())
                                    .map(|s| s.to_string())
                                    .or_else(|| cursor.current_model.clone());
                                let step_index = obj
                                    .get("ordinal")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(cursor.step_seq);
                                cursor.step_seq += 1;

                                events.push(AdapterEvent::Step {
                                    step: StepInput {
                                        harness: "codex".to_string(),
                                        model,
                                        session_id: session_id.clone(),
                                        step_index,
                                        created_at: ts_str,
                                        status: "DONE".to_string(),
                                        input_tokens: Some(uncached),
                                        cache_read_tokens: Some(cached),
                                        cache_write_tokens: (cache_write > 0)
                                            .then_some(cache_write),
                                        output_tokens: Some(output),
                                    },
                                    historical,
                                });
                            }
                        }
                    }

                    if start > 0 {
                        cursor.pending.drain(..start);
                    }
                    if cursor.pending.len() > 4 * 1024 * 1024 {
                        cursor.pending.clear();
                        cursor.discarding = true;
                    }
                }
                readable += 1;
            }
        }

        self.last_file_count = readable;
        events
    }
}
