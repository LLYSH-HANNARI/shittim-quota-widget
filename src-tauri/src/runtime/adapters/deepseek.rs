use crate::runtime::adapters::AdapterEvent;
use crate::runtime::ledger::StepInput;
use chrono::{TimeZone, Utc};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 扫描字节切片中所有 zstd 帧魔数偏移（28 B5 2F FD）
pub fn find_zstd_frame_offsets(buf: &[u8]) -> Vec<usize> {
    let mut offsets = Vec::new();
    if buf.len() < 4 {
        return offsets;
    }
    for i in 0..=buf.len() - 4 {
        if buf[i] == 0x28 && buf[i + 1] == 0xB5 && buf[i + 2] == 0x2F && buf[i + 3] == 0xFD {
            offsets.push(i);
        }
    }
    offsets
}

pub fn decompress_zstd_frame(frame: &[u8]) -> anyhow::Result<Vec<u8>> {
    let decoded = zstd::stream::decode_all(frame)?;
    Ok(decoded)
}

struct DshFileCursor {
    offset: u64,
    baseline_size: u64,
    step_seq: u64,
    current_model: Option<String>,
}

pub struct DeepSeekAdapter {
    dsh_dir: PathBuf,
    explicit_file: Option<PathBuf>,
    cursors: HashMap<PathBuf, DshFileCursor>,
    read_buf: Vec<u8>,
    pub last_file_count: usize,
}

impl DeepSeekAdapter {
    pub fn new(dsh_dir: PathBuf, explicit_file: Option<PathBuf>) -> Self {
        Self {
            dsh_dir,
            explicit_file,
            cursors: HashMap::new(),
            read_buf: Vec::new(),
            last_file_count: 0,
        }
    }

    fn walk_sessions(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, u64, u128)>) {
        if depth > 3 {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for ent in entries.flatten() {
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            let path = ent.path();
            if ft.is_dir() {
                Self::walk_sessions(&path, depth + 1, out);
            } else if ft.is_file() {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let bytes = name.as_bytes();
                if bytes.len() >= 11 && bytes[bytes.len() - 11..].eq_ignore_ascii_case(b".jsonl.zstd") {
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
        Self::walk_sessions(&self.dsh_dir.join("sessions"), 0, &mut found);
        found.sort_by_key(|a| std::cmp::Reverse(a.2));
        found.truncate(32);
        found
    }

    fn process_decompressed_text(
        text: &str,
        file: &Path,
        file_mtime_ms: i64,
        cursor: &mut DshFileCursor,
        historical: bool,
        events: &mut Vec<AdapterEvent>,
    ) {
        let session_folder = file
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("session");
        let session_id = format!("deepseek:{session_folder}");

        for raw_str in text.lines() {
            if raw_str.is_empty() {
                continue;
            }
            if !raw_str.contains("\"assistant/message\"")
                && !raw_str.contains("\"turn/start\"")
                && !raw_str.contains("\"turn/end\"")
                && !raw_str.contains("\"step/start\"")
                && !raw_str.contains("\"step/end\"")
                && !raw_str.contains("\"model/selection\"")
                && !raw_str.contains("\"request/context\"")
            {
                continue;
            }
            let Ok(obj) = serde_json::from_str::<Value>(raw_str) else {
                continue;
            };
            let ev_type = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if ev_type == "model/selection" || ev_type == "request/context" {
                if let Some(m) = obj
                    .pointer("/data/model")
                    .or_else(|| obj.get("model"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    cursor.current_model = Some(m.to_string());
                }
                continue;
            }
            if ev_type == "turn/start" || ev_type == "step/start" {
                if !historical {
                    events.push(AdapterEvent::TurnRunning { historical });
                }
                continue;
            }
            if ev_type == "turn/end" || ev_type == "step/end" {
                if !historical {
                    events.push(AdapterEvent::TurnIdle { historical });
                }
                continue;
            }
            if ev_type == "assistant/message" {
                let Some(usage) = obj.pointer("/data/usage").or_else(|| obj.get("usage")) else {
                    continue;
                };
                let input = usage
                    .get("inputTokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let cache_read = usage
                    .get("cacheReadTokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let cache_write = usage
                    .get("cacheWriteTokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let output = usage
                    .get("outputTokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if input == 0 && cache_read == 0 && cache_write == 0 && output == 0 {
                    continue;
                }
                let model = obj
                    .pointer("/data/model")
                    .or_else(|| obj.get("model"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .or_else(|| cursor.current_model.clone());

                let ts_iso = obj
                    .get("timestamp")
                    .or_else(|| obj.get("createdAt"))
                    .or_else(|| obj.pointer("/data/createdAt"))
                    .or_else(|| obj.get("time"))
                    .and_then(|v| {
                        if let Some(s) = v.as_str() {
                            Some(s.to_string())
                        } else if let Some(n) = v.as_i64() {
                            Utc.timestamp_millis_opt(n).single().map(|dt| {
                                dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                            })
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| {
                        Utc.timestamp_millis_opt(file_mtime_ms)
                            .single()
                            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                            .unwrap_or_default()
                    });

                let step_index = cursor.step_seq;
                cursor.step_seq += 1;
                events.push(AdapterEvent::Step {
                    step: StepInput {
                        harness: "deepseek".to_string(),
                        model,
                        session_id: session_id.clone(),
                        step_index,
                        created_at: ts_iso,
                        status: "DONE".to_string(),
                        input_tokens: Some(input),
                        cache_read_tokens: Some(cache_read),
                        cache_write_tokens: (cache_write > 0).then_some(cache_write),
                        output_tokens: Some(output),
                    },
                    historical,
                });
            }
        }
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

        for (file, file_size, mtime_u128) in files {
            let file_mtime_ms = mtime_u128 as i64;

            let cursor = self
                .cursors
                .entry(file.clone())
                .or_insert_with(|| DshFileCursor {
                    offset: 0,
                    baseline_size: file_size,
                    step_seq: 0,
                    current_model: None,
                });
            if file_size < cursor.offset {
                cursor.offset = 0;
                cursor.baseline_size = file_size;
                cursor.step_seq = 0;
                cursor.current_model = None;
            }

            if file_size > cursor.offset {
                // 单轮允许按 4MB 分片循环读取直至 EOF（单文件上限 32MB），避免 >4MB 大会话首轮漏步
                let chunk_cap = 4 * 1024 * 1024usize;
                let mut budget = 32 * 1024 * 1024usize;
                if let Ok(mut fh) = File::open(&file) {
                    while cursor.offset < file_size && budget > 0 {
                        let read_len = ((file_size - cursor.offset) as usize)
                            .min(chunk_cap)
                            .min(budget);
                        self.read_buf.resize(read_len, 0);
                        let bytes_read = if fh.seek(SeekFrom::Start(cursor.offset)).is_ok() {
                            fh.read(&mut self.read_buf[..read_len]).unwrap_or(0)
                        } else {
                            0
                        };
                        if bytes_read == 0 {
                            break;
                        }
                        budget = budget.saturating_sub(bytes_read);

                        let slice = &self.read_buf[..bytes_read];
                        let offsets = find_zstd_frame_offsets(slice);
                        let mut consumed = 0usize;

                        for i in 0..offsets.len() {
                            let start = offsets[i];
                            let end = if i + 1 < offsets.len() {
                                offsets[i + 1]
                            } else {
                                slice.len()
                            };
                            let frame = &slice[start..end];
                            match decompress_zstd_frame(frame) {
                                Ok(decoded_bytes) => {
                                    if let Ok(decoded_text) = String::from_utf8(decoded_bytes) {
                                        let abs_end = cursor.offset + end as u64;
                                        let historical = abs_end <= cursor.baseline_size;
                                        Self::process_decompressed_text(
                                            &decoded_text,
                                            &file,
                                            file_mtime_ms,
                                            cursor,
                                            historical,
                                            &mut events,
                                        );
                                    }
                                    consumed = end;
                                }
                                Err(_) => {
                                    if i == offsets.len() - 1 {
                                        break;
                                    }
                                }
                            }
                        }

                        if consumed == 0 && read_len >= chunk_cap && offsets.len() <= 1 {
                            consumed = bytes_read;
                        }
                        if consumed == 0 {
                            break;
                        }
                        cursor.offset += consumed as u64;
                    }
                }
            }
            readable += 1;
        }

        if self.read_buf.capacity() > 512 * 1024 {
            self.read_buf.clear();
            self.read_buf.shrink_to(128 * 1024);
        }
        self.last_file_count = readable;
        events
    }
}
