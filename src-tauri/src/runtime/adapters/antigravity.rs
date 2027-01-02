use crate::runtime::adapters::AdapterEvent;
use crate::runtime::ledger::StepInput;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

struct FileCursor {
    offset: u64,
    pending: Vec<u8>,
    seen: HashMap<u64, String>,
    baseline_size: u64,
    discarding: bool,
}

pub struct AntigravityAdapter {
    app_data_dir: PathBuf,
    explicit_file: Option<PathBuf>,
    cursors: HashMap<PathBuf, FileCursor>,
    backfill_done: bool,
    pub last_file_count: usize,
}

impl AntigravityAdapter {
    pub fn new(app_data_dir: PathBuf, explicit_file: Option<PathBuf>) -> Self {
        Self {
            app_data_dir,
            explicit_file,
            cursors: HashMap::new(),
            backfill_done: false,
            last_file_count: 0,
        }
    }

    pub fn needs_backfill(&self) -> bool {
        !self.backfill_done && self.explicit_file.is_none()
    }

    /// 启动一次性定向回填：仅读取旧账本中缺失 model 的历史 Antigravity 会话日志，
    /// 不修改日常 64 文件轻量监控集合，消除截断导致的旧月度账单回填遗漏
    pub fn scan_missing_sessions_once(&mut self, session_ids: &[String]) -> Vec<AdapterEvent> {
        if self.backfill_done || self.explicit_file.is_some() || session_ids.is_empty() {
            self.backfill_done = true;
            return Vec::new();
        }
        self.backfill_done = true;

        let brain = self.app_data_dir.join("brain");
        let mut events = Vec::new();
        let mut chunk = vec![0u8; 262_144];

        for sid in session_ids {
            // 仅允许单段合法会话目录名，防御路径穿越
            if sid.is_empty()
                || sid.contains('/')
                || sid.contains('\\')
                || sid.contains("..")
            {
                continue;
            }
            let file = brain
                .join(sid)
                .join(".system_generated")
                .join("logs")
                .join("transcript_full.jsonl");
            // 已在活跃 64 文件集合中的会话无需重复回填
            if self.cursors.contains_key(&file) {
                continue;
            }
            let Ok(meta) = fs::metadata(&file) else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 {
                continue;
            }
            let Ok(mut fh) = File::open(&file) else {
                continue;
            };
            let file_size = meta.len();
            let mut offset = 0u64;
            let mut pending: Vec<u8> = Vec::new();
            let mut discarding = false;

            while offset < file_size {
                let want = ((file_size - offset) as usize).min(chunk.len());
                let Ok(n) = fh.read(&mut chunk[..want]) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                offset += n as u64;
                pending.extend_from_slice(&chunk[..n]);

                let mut start = 0usize;
                while let Some(rel_pos) = pending[start..].iter().position(|&b| b == b'\n') {
                    let nl = start + rel_pos;
                    let line = &pending[start..nl];
                    start = nl + 1;

                    if discarding {
                        discarding = false;
                        continue;
                    }
                    if line.is_empty() || line.len() > 4 * 1024 * 1024 {
                        continue;
                    }
                    let Ok(raw_str) = std::str::from_utf8(line) else {
                        continue;
                    };
                    if !raw_str.contains("PLANNER_RESPONSE") {
                        continue;
                    }
                    let Ok(s) = serde_json::from_str::<Value>(raw_str) else {
                        continue;
                    };
                    let Some(step_index) = s.get("step_index").and_then(|v| v.as_u64()) else {
                        continue;
                    };
                    if s.get("source").and_then(|v| v.as_str()) != Some("MODEL")
                        || s.get("type").and_then(|v| v.as_str()) != Some("PLANNER_RESPONSE")
                    {
                        continue;
                    }
                    let status = s.get("status").and_then(|v| v.as_str()).unwrap_or("");
                    if status != "DONE" {
                        continue;
                    }
                    let model = s
                        .get("model")
                        .and_then(|v| v.as_str())
                        .map(|m| m.trim())
                        .filter(|m| !m.is_empty())
                        .map(|m| m.to_string());
                    if model.is_none() {
                        continue;
                    }
                    let input_tokens = s.get("input_tokens").and_then(|v| v.as_u64());
                    let cache_read_tokens = s.get("cache_read_tokens").and_then(|v| v.as_u64());
                    let cache_write_tokens = s
                        .get("cache_write_tokens")
                        .or_else(|| s.get("cache_creation_input_tokens"))
                        .and_then(|v| v.as_u64())
                        .filter(|&v| v > 0);
                    let output_tokens = s.get("output_tokens").and_then(|v| v.as_u64());
                    let created_at = s
                        .get("created_at")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();

                    events.push(AdapterEvent::Step {
                        step: StepInput {
                            harness: "antigravity".to_string(),
                            model,
                            session_id: sid.clone(),
                            step_index,
                            created_at,
                            status: "DONE".to_string(),
                            input_tokens,
                            cache_read_tokens,
                            cache_write_tokens,
                            output_tokens,
                        },
                        historical: true,
                    });
                }

                if start > 0 {
                    pending.drain(..start);
                }
                if pending.len() > 4 * 1024 * 1024 {
                    pending.clear();
                    discarding = true;
                }
            }
        }

        events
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
        let brain = self.app_data_dir.join("brain");
        let mut list: Vec<(PathBuf, u64, u128)> = Vec::new();
        if let Ok(entries) = fs::read_dir(&brain) {
            for ent in entries.flatten() {
                if !ent.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
                    continue;
                }
                let log = ent
                    .path()
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript_full.jsonl");
                if let Ok(meta) = fs::metadata(&log) {
                    if meta.is_file() {
                        let mtime = meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        list.push((log, meta.len(), mtime));
                    }
                }
            }
        }
        list.sort_by_key(|a| std::cmp::Reverse(a.2));
        list.truncate(64);
        list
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
        // 仅在确实有文件增长时按需分配一次并跨文件复用，彻底消除空载每 2.5s 的 16MB 堆分配
        let mut chunk: Option<Vec<u8>> = None;

        for (file, file_size, _mtime) in files {
            let cursor = self.cursors.entry(file.clone()).or_insert_with(|| FileCursor {
                offset: 0,
                pending: Vec::new(),
                seen: HashMap::new(),
                baseline_size: file_size,
                discarding: false,
            });
            if file_size < cursor.offset {
                cursor.offset = 0;
                cursor.pending.clear();
                cursor.seen.clear();
                cursor.baseline_size = file_size;
                cursor.discarding = false;
            }

            if file_size <= cursor.offset {
                readable += 1;
                continue;
            }

            let session_id = file
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("local")
                .to_string();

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

                    // 使用游标单遍切行，最后一次性 drain，避免 O(N^2) 搬移与逐行 Vec 分配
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
                        if !raw_str.contains("PLANNER_RESPONSE") {
                            continue;
                        }
                        let Ok(s) = serde_json::from_str::<Value>(raw_str) else {
                            continue;
                        };
                        let Some(step_index) = s.get("step_index").and_then(|v| v.as_u64()) else {
                            continue;
                        };
                        if s.get("source").and_then(|v| v.as_str()) != Some("MODEL")
                            || s.get("type").and_then(|v| v.as_str()) != Some("PLANNER_RESPONSE")
                        {
                            continue;
                        }
                        let status = s
                            .get("status")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let model = s
                            .get("model")
                            .and_then(|v| v.as_str())
                            .map(|m| m.trim())
                            .filter(|m| !m.is_empty())
                            .map(|m| m.to_string());
                        let input_tokens = s.get("input_tokens").and_then(|v| v.as_u64());
                        let cache_read_tokens = s.get("cache_read_tokens").and_then(|v| v.as_u64());
                        let cache_write_tokens = s
                            .get("cache_write_tokens")
                            .or_else(|| s.get("cache_creation_input_tokens"))
                            .and_then(|v| v.as_u64())
                            .filter(|&n| n > 0);
                        let output_tokens = s.get("output_tokens").and_then(|v| v.as_u64());

                        let sig = format!(
                            "{status}|{:?}|{:?}|{:?}|{:?}|{:?}",
                            model, input_tokens, cache_read_tokens, cache_write_tokens, output_tokens
                        );
                        if cursor.seen.get(&step_index).map(|v| v.as_str()) == Some(sig.as_str()) {
                            continue;
                        }
                        cursor.seen.insert(step_index, sig);
                        if cursor.seen.len() > 10_000 {
                            cursor.seen.clear();
                        }

                        let historical =
                            cursor.offset.saturating_sub(remaining_after) <= cursor.baseline_size;
                        let created_at = s
                            .get("created_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();

                        if status == "DONE" {
                            events.push(AdapterEvent::Step {
                                step: StepInput {
                                    harness: "antigravity".to_string(),
                                    model,
                                    session_id: session_id.clone(),
                                    step_index,
                                    created_at,
                                    status,
                                    input_tokens,
                                    cache_read_tokens,
                                    cache_write_tokens,
                                    output_tokens,
                                },
                                historical,
                            });
                        } else if status == "RUNNING" {
                            events.push(AdapterEvent::TurnRunning { historical });
                        } else if status == "ERROR" {
                            events.push(AdapterEvent::TurnError { historical });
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
