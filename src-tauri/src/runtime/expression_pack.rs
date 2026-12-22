use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const EXPRESSION_STATES: &[&str] = &[
    "idle",
    "thinking",
    "warning",
    "error",
    "offline",
    "success",
    "petting",
    "pressed",
    "dragged",
    "multi_harness",
    "theme_conflict",
];

const SUPPORTED_EXTS: &[&str] = &["png", "webp", "apng", "gif", "svg"];

const GUIDE_TEXT: &str = "\
什亭额度挂件 — 自定义表情差分包使用说明
================================================

内置已自带阿罗娜（35 张）与普拉娜（22 张）完整立绘差分，切换 2D 模式即可开箱使用。
如需替换或自定义差分，将图片放入对应角色目录即可覆盖内置立绘（实时热重载）：

1. 目录结构：
   - arona/ 放阿罗娜的差分图片（透明背景 PNG / WebP / APNG / GIF）
   - plana/ 放普拉娜的差分图片

2. 零配置自动识别：
   - 按状态命名：idle.png / thinking.png / warning.png / error.png / success.png / petting.png / pressed.png / multi_harness.png / theme_conflict.png
   - 按编号命名：arona_spr_04.png、NP0035_spr_14.png 或 04.png（覆盖对应编号差分）

3. 进阶 pack.json 映射（可选）与 spine-map.json（可选）。
";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterExpressionPack {
    pub char_id: String,
    pub available: bool,
    pub source: String,
    pub pack_name: String,
    pub states: HashMap<String, String>,
    pub by_code: HashMap<String, String>,
    pub spine_overrides: HashMap<String, String>,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllExpressionPacks {
    pub base_dir: String,
    pub arona: CharacterExpressionPack,
    pub plana: CharacterExpressionPack,
}

pub fn resolve_expressions_base_dir(user_data_dir: &Path, custom_dir: &str) -> PathBuf {
    let trimmed = custom_dir.trim();
    if !trimmed.is_empty() {
        PathBuf::from(trimmed)
    } else {
        user_data_dir.join("expressions")
    }
}

pub fn ensure_expressions_scaffold(base_dir: &Path) {
    let _ = fs::create_dir_all(base_dir.join("arona"));
    let _ = fs::create_dir_all(base_dir.join("plana"));
    let readme = base_dir.join("README.txt");
    if !readme.exists() {
        let _ = fs::write(readme, GUIDE_TEXT);
    }
}

fn is_safe_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

pub fn extract_expression_code(filename: &str) -> Option<String> {
    let stem = Path::new(filename).file_stem()?.to_str()?;
    let lower = stem.to_ascii_lowercase();
    if let Some(pos) = lower.rfind("_spr_") {
        let code = &stem[pos + 5..];
        if !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Some(code.to_string());
        }
    }
    if stem.len() == 2 && stem.chars().all(|c| c.is_ascii_digit()) {
        return Some(stem.to_string());
    }
    if lower == "idle_01" {
        return Some(stem.to_string());
    }
    None
}

fn url_encode_segment(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for b in name.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

struct DirScanResult {
    states: HashMap<String, String>,
    by_code: HashMap<String, String>,
    spine_overrides: HashMap<String, String>,
    pack_name: String,
    file_count: usize,
}

fn scan_expression_dir(char_dir: &Path, url_prefix: &str) -> DirScanResult {
    let mut states = HashMap::new();
    let mut by_code = HashMap::new();
    let mut spine_overrides = HashMap::new();
    let mut pack_name = String::new();
    let mut file_count = 0usize;

    if !char_dir.exists() {
        return DirScanResult {
            states,
            by_code,
            spine_overrides,
            pack_name,
            file_count,
        };
    }

    // 1. spine-map.json
    if let Ok(raw) = fs::read_to_string(char_dir.join("spine-map.json")) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
            for &st in EXPRESSION_STATES {
                if let Some(s) = map.get(st).and_then(|v| v.as_str()).map(|x| x.trim()) {
                    if !s.is_empty() {
                        spine_overrides.insert(st.to_string(), s.to_string());
                    }
                }
            }
        }
    }

    let make_url = |filename: &str| -> Option<String> {
        let full = char_dir.join(filename);
        let meta = fs::metadata(&full).ok()?;
        if !meta.is_file() {
            return None;
        }
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        Some(format!("{}/{}?v={}", url_prefix, url_encode_segment(filename), mtime))
    };

    // 2. pack.json
    if let Ok(raw) = fs::read_to_string(char_dir.join("pack.json")) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(name) = val.get("name").and_then(|v| v.as_str()) {
                pack_name = name.trim().to_string();
            }
            if let Some(map) = val.get("states").and_then(|v| v.as_object()) {
                for (st, fname_val) in map {
                    if !EXPRESSION_STATES.contains(&st.as_str()) {
                        continue;
                    }
                    let Some(fname) = fname_val.as_str() else {
                        continue;
                    };
                    if !is_safe_filename(fname) {
                        continue;
                    }
                    if let Some(url) = make_url(fname) {
                        states.insert(st.clone(), url);
                    }
                }
            }
        }
    }

    // 3. 扫描目录图片（自动识别状态名 + 编号差分）
    if let Ok(entries) = fs::read_dir(char_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                continue;
            };
            if !SUPPORTED_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(url) = make_url(file_name) else {
                continue;
            };
            file_count += 1;

            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let lower_stem = stem.to_ascii_lowercase();
                if EXPRESSION_STATES.contains(&lower_stem.as_str())
                    && !states.contains_key(&lower_stem)
                {
                    states.insert(lower_stem, url.clone());
                }
            }

            if let Some(code) = extract_expression_code(file_name) {
                by_code.entry(code).or_insert(url);
            }
        }
    }

    DirScanResult {
        states,
        by_code,
        spine_overrides,
        pack_name,
        file_count,
    }
}

pub fn load_character_expression_pack(
    external_base: &Path,
    char_id: &str,
    builtin_assets_dir: Option<&Path>,
) -> CharacterExpressionPack {
    let builtin = builtin_assets_dir
        .map(|d| {
            scan_expression_dir(
                &d.join("expressions").join(char_id),
                &format!("/assets/expressions/{char_id}"),
            )
        })
        .unwrap_or_else(|| DirScanResult {
            states: HashMap::new(),
            by_code: HashMap::new(),
            spine_overrides: HashMap::new(),
            pack_name: String::new(),
            file_count: 0,
        });

    let external = scan_expression_dir(
        &external_base.join(char_id),
        &format!("/expressions/{char_id}"),
    );

    let mut states = builtin.states;
    states.extend(external.states);
    let mut by_code = builtin.by_code;
    by_code.extend(external.by_code);
    let mut spine_overrides = builtin.spine_overrides;
    spine_overrides.extend(external.spine_overrides);

    let mut unique: HashSet<&str> = HashSet::new();
    for v in states.values() {
        unique.insert(v.as_str());
    }
    for v in by_code.values() {
        unique.insert(v.as_str());
    }
    let count = unique.len();

    let source = match (external.file_count > 0, builtin.file_count > 0) {
        (true, true) => "merged",
        (true, false) => "external",
        (false, true) => "builtin",
        (false, false) => "none",
    };

    let pack_name = if !external.pack_name.is_empty() {
        external.pack_name
    } else if !builtin.pack_name.is_empty() {
        builtin.pack_name
    } else if count > 0 {
        "2D 表情差分包".to_string()
    } else {
        String::new()
    };

    CharacterExpressionPack {
        char_id: char_id.to_string(),
        available: count > 0,
        source: source.to_string(),
        pack_name,
        states,
        by_code,
        spine_overrides,
        count,
    }
}

pub fn load_all_expression_packs(
    external_base: &Path,
    builtin_assets_dir: Option<&Path>,
) -> AllExpressionPacks {
    AllExpressionPacks {
        base_dir: external_base.to_string_lossy().to_string(),
        arona: load_character_expression_pack(external_base, "arona", builtin_assets_dir),
        plana: load_character_expression_pack(external_base, "plana", builtin_assets_dir),
    }
}
