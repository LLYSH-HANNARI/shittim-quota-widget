use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

pub fn resolve_localized_text(entry: &Value, lang: &str) -> String {
    if let Some(s) = entry.as_str() {
        return s.to_string();
    }
    if let Some(obj) = entry.as_object() {
        for key in [lang, "zh", "jp", "en"] {
            if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                if !s.is_empty() {
                    return s.to_string();
                }
            }
        }
    }
    String::new()
}

pub struct DialogueCatalog {
    specs: HashMap<String, Value>,
}

impl DialogueCatalog {
    pub fn load_from_file(path: &Path) -> Self {
        let mut specs = HashMap::new();
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                for (k, v) in map {
                    specs.insert(k, v);
                }
            }
        }
        Self { specs }
    }

    #[cfg(test)]
    pub fn from_json_str(raw: &str) -> Self {
        let mut specs = HashMap::new();
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) {
            for (k, v) in map {
                specs.insert(k, v);
            }
        }
        Self { specs }
    }

    pub fn get_character_spec(&self, char_id: &str) -> Value {
        self.specs
            .get(char_id)
            .or_else(|| self.specs.get("arona"))
            .cloned()
            .unwrap_or_else(|| serde_json::json!({ "id": char_id, "scenes": {}, "easterEggs": {}, "stateAnimations": {} }))
    }

    pub fn get_merged_spec(
        &self,
        char_id: &str,
        spine_overrides: &HashMap<String, String>,
    ) -> Value {
        let mut spec = self.get_character_spec(char_id);
        if !spine_overrides.is_empty() {
            if let Some(obj) = spec.as_object_mut() {
                let anims = obj
                    .entry("stateAnimations".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(amap) = anims.as_object_mut() {
                    for (k, v) in spine_overrides {
                        amap.insert(k.clone(), Value::String(v.clone()));
                    }
                }
            }
        }
        spec
    }
}

fn harness_display(h: &str) -> &str {
    match h {
        "antigravity" => "Antigravity",
        "codex" => "Codex",
        "deepseek" => "DeepSeek Harness",
        other => other,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EasterEggPayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub id: String,
    pub line: String,
    pub text: Value,
    pub jp_file: Option<String>,
    pub zh_file: Option<String>,
    pub animation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harnesses: Option<Vec<String>>,
}

fn normalize_egg_entry(
    entry: &Value,
    dialogue_lang: &str,
    state: &str,
    kind: Option<&str>,
    title: Option<&str>,
    meta: Option<String>,
    harnesses: Option<Vec<String>>,
) -> Option<EasterEggPayload> {
    let text_val = if let Some(t) = entry.get("text").filter(|v| v.is_object()) {
        t.clone()
    } else if entry.is_object() {
        entry.clone()
    } else {
        let s = entry.as_str().unwrap_or_default().to_string();
        serde_json::json!({ "zh": s, "jp": s, "en": s })
    };
    let line = resolve_localized_text(&text_val, dialogue_lang);
    if line.is_empty() {
        return None;
    }
    Some(EasterEggPayload {
        kind: kind.map(|s| s.to_string()),
        state: state.to_string(),
        title: title.map(|s| s.to_string()),
        id: entry
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        line,
        text: text_val,
        jp_file: entry
            .get("jpFile")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        zh_file: entry
            .get("zhFile")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        animation: entry
            .get("animation")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        meta,
        harnesses,
    })
}

fn pick_random_entry<'a>(pool: &'a [Value], prev_id: Option<&str>) -> Option<&'a Value> {
    if pool.is_empty() {
        return None;
    }
    if pool.len() == 1 {
        return Some(&pool[0]);
    }
    let mut rng = rand::thread_rng();
    let mut picked = &pool[rng.gen_range(0..pool.len())];
    for _ in 0..4 {
        let pid = picked.get("id").and_then(|v| v.as_str());
        if pid.is_none() || pid != prev_id {
            break;
        }
        picked = &pool[rng.gen_range(0..pool.len())];
    }
    Some(picked)
}

#[derive(Default)]
pub struct MultiHarnessEasterEgg {
    last_count: usize,
    last_conflict: bool,
    cooldown_map: HashMap<String, u64>,
    last_entry_id: Option<String>,
}

impl MultiHarnessEasterEgg {
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate(
        &mut self,
        running_harnesses: &[String],
        has_theme_conflict: bool,
        character_spec: &Value,
        dialogue_lang: &str,
        enabled: bool,
        cooldown_ms: u64,
        now_ms: u64,
    ) -> Option<EasterEggPayload> {
        let sorted: Vec<String> = running_harnesses
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let count = sorted.len();
        let prev_count = self.last_count;
        let prev_conflict = self.last_conflict;
        self.last_count = count;
        self.last_conflict = has_theme_conflict && count >= 2;

        if !enabled || count < 2 {
            return None;
        }

        let kind = if count >= 3 && prev_count < 3 {
            "triple"
        } else if count == 2 && prev_count < 2 {
            "dual"
        } else if has_theme_conflict && !prev_conflict {
            "theme_conflict"
        } else {
            return None;
        };

        let key = format!("{kind}:{}", sorted.join("+"));
        if let Some(&last_at) = self.cooldown_map.get(&key) {
            if cooldown_ms > 0 && now_ms.saturating_sub(last_at) < cooldown_ms {
                return None;
            }
        }
        self.cooldown_map.insert(key, now_ms);

        let pool_key = match kind {
            "triple" => "triple",
            "theme_conflict" => "themeConflict",
            _ => "dual",
        };
        let pool = character_spec
            .pointer(&format!("/easterEggs/{pool_key}"))
            .and_then(|v| v.as_array())?;

        // 首次跃迁优先命中首位标志性台词（如普拉娜 065 三开、067 双开）
        let raw_entry = if self.last_entry_id.is_none() && !pool.is_empty() {
            &pool[0]
        } else {
            pick_random_entry(pool, self.last_entry_id.as_deref())?
        };

        let state = if kind == "theme_conflict" {
            "theme_conflict"
        } else {
            "multi_harness"
        };
        let title = match kind {
            "triple" => "三端并发 · 总力战模式",
            "theme_conflict" => "日夜冲突 · 自动换班",
            _ => "双 Harness 联动彩蛋",
        };
        let names = sorted
            .iter()
            .map(|h| harness_display(h))
            .collect::<Vec<_>>()
            .join(" + ");

        let payload = normalize_egg_entry(
            raw_entry,
            dialogue_lang,
            state,
            Some(kind),
            Some(title),
            Some(format!("运行中：{names}")),
            Some(sorted),
        )?;
        self.last_entry_id = Some(payload.id.clone());
        Some(payload)
    }

    pub fn maybe_pick_manual_line(
        &mut self,
        running_harnesses: &[String],
        has_theme_conflict: bool,
        character_spec: &Value,
        dialogue_lang: &str,
    ) -> Option<EasterEggPayload> {
        let unique: BTreeSet<&String> = running_harnesses.iter().collect();
        let count = unique.len();
        if count < 2 {
            return None;
        }
        let mut rng = rand::thread_rng();
        if rng.gen::<f64>() > 0.42 {
            return None;
        }
        let pool_key = if count >= 3 {
            "triple"
        } else if has_theme_conflict && rng.gen::<f64>() > 0.5 {
            "themeConflict"
        } else {
            "dual"
        };
        let pool = character_spec
            .pointer(&format!("/easterEggs/{pool_key}"))
            .and_then(|v| v.as_array())?;
        let raw_entry = pick_random_entry(pool, self.last_entry_id.as_deref())?;
        let state = if has_theme_conflict && count == 2 {
            "theme_conflict"
        } else {
            "multi_harness"
        };
        let payload = normalize_egg_entry(raw_entry, dialogue_lang, state, None, None, None, None)?;
        self.last_entry_id = Some(payload.id.clone());
        Some(payload)
    }
}
