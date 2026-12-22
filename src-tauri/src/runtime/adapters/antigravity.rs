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
    pub last_file_count: usize,
}

impl AntigravityAdapter {
    pub fn new(app_data_dir: PathBuf, explicit_file: Option<PathBuf>) -> Self {
        Self {
            app_data_dir,
            explicit_file,
            cursors: HashMap::new(),
            last_file_count: 0,
        }
    }

    pub fn files(&self) -> Vec<PathBuf> {
        if let Some(ref f) = self.explicit_file {
            return if f.exists() {
                vec![f.clone()]
            } else {
                Vec::new()
            };
        }
        let brain = self.app_data_dir.join("brain");
        let mut list: Vec<(PathBuf, u128)> = Vec::new();
        if let Ok(entries) = fs::read_dir(&brain) {
            for ent in entries.flatten() {
                let path = ent.path();
                if !path.is_dir() {
                    continue;
                }
                let log = path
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
                        list.push((log, mtime));
                    }
                }
            }
        }
        list.sort_by(|a, b| b.1.cmp(&a.1));
        list.into_iter().take(64).map(|(p, _)| p).collect()
    }

    pub fn scan(&mut self) -> Vec<AdapterEvent> {
        let files = self.files();
        let active: HashSet<PathBuf> = files.iter().cloned().collect();
        self.cursors.retain(|k, _| active.contains(k));

        let mut events = Vec::new();
        let mut readable = 0usize;

        for file in files {
            let Ok(meta) = fs::metadata(&file) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let file_size = meta.len();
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
                let mut chunk = vec![0u8; 262_144];
                while cursor.offset < file_size && budget > 0 {
                    let want = ((file_size - cursor.offset) as usize)
                        .min(chunk.len())
                        .min(budget);
                    if fh.seek(SeekFrom::Start(cursor.offset)).is_err() {
                        break;
                    }
                    let Ok(n) = fh.read(&mut chunk[..want]) else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    cursor.offset += n as u64;
                    budget -= n;
                    cursor.pending.extend_from_slice(&chunk[..n]);

                    while let Some(pos) = cursor.pending.iter().position(|&b| b == b'\n') {
                        let line: Vec<u8> = cursor.pending.drain(..=pos).collect();
                        let line = &line[..line.len() - 1];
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
                        let input_tokens = s.get("input_tokens").and_then(|v| v.as_u64());
                        let cache_read_tokens = s.get("cache_read_tokens").and_then(|v| v.as_u64());
                        let output_tokens = s.get("output_tokens").and_then(|v| v.as_u64());

                        let sig = format!(
                            "{status}|{:?}|{:?}|{:?}",
                            input_tokens, cache_read_tokens, output_tokens
                        );
                        if cursor.seen.get(&step_index).map(|v| v.as_str()) == Some(sig.as_str()) {
                            continue;
                        }
                        cursor.seen.insert(step_index, sig);
                        if cursor.seen.len() > 10_000 {
                            cursor.seen.clear();
                        }

                        let historical =
                            cursor.offset.saturating_sub(cursor.pending.len() as u64)
                                <= cursor.baseline_size;
                        let created_at = s
                            .get("created_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();

                        if status == "DONE" {
                            events.push(AdapterEvent::Step {
                                step: StepInput {
                                    harness: "antigravity".to_string(),
                                    session_id: session_id.clone(),
                                    step_index,
                                    created_at,
                                    status,
                                    input_tokens,
                                    cache_read_tokens,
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
