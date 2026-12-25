use crate::runtime::paths::{codex_dir, dsh_dir, gemini_config_dir, user_data_dir};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const DARK_SKIN_HINTS: &[&str] = &[
    "dark", "night", "plana", "midnight", "obsidian", "abyss", "shadow",
];
const LIGHT_SKIN_HINTS: &[&str] = &[
    "light",
    "day",
    "arona",
    "blue-fantasy",
    "sky",
    "snow",
    "sakura",
    "cream",
];

#[derive(Debug, Clone)]
pub struct SingleHarnessTheme {
    pub is_night: bool,
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerHarnessNight {
    pub antigravity: bool,
    pub codex: bool,
    pub deepseek: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTheme {
    pub is_night: bool,
    pub decided_by: String,
    pub decided_harness: Option<String>,
    pub has_theme_conflict: bool,
    pub per_harness: PerHarnessNight,
    pub host_is_dark: bool,
    pub shittim_installed: bool,
}

/// 探测 Windows 当前应用深浅色模式（AppsUseLightTheme == 0 表示深色）
#[cfg(windows)]
pub fn detect_system_is_dark() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize") {
        if let Ok(val) = key.get_value::<u32, _>("AppsUseLightTheme") {
            return val == 0;
        }
    }
    true
}

#[cfg(not(windows))]
pub fn detect_system_is_dark() -> bool {
    true
}

pub fn read_antigravity_theme(
    system_is_dark: bool,
    gemini_dir: Option<&Path>,
    widget_user_data: Option<&Path>,
) -> SingleHarnessTheme {
    let g_dir = gemini_dir
        .map(PathBuf::from)
        .unwrap_or_else(gemini_config_dir);
    let u_dir = widget_user_data
        .map(PathBuf::from)
        .or_else(|| user_data_dir().ok());

    // 仅读取并解析一次 ~/.gemini/config/config.json，同时供 shittim-chest 开关和 userSettings.themeMode 使用
    let gemini_cfg: Option<Value> = fs::read_to_string(g_dir.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());

    // 1. 若什亭之匣已安装且设置了明确 day/night，优先遵循
    let shittim_plugin = g_dir
        .join("plugins")
        .join("antigravity-shittim-chest")
        .join("plugin.json");
    if shittim_plugin.exists() {
        let enabled = gemini_cfg
            .as_ref()
            .and_then(|v| v.pointer("/plugins/antigravity-shittim-chest/enabled"))
            .and_then(|v| v.as_bool())
            != Some(false);
        if enabled {
            if let Some(parent) = u_dir.as_deref().and_then(|p| p.parent()) {
                let shittim_cfg = parent.join("shittim-config.json");
                if let Ok(raw) = fs::read_to_string(&shittim_cfg) {
                    if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                        match parsed.get("backgroundMode").and_then(|v| v.as_str()) {
                            Some("day") => {
                                return SingleHarnessTheme {
                                    is_night: false,
                                    source: "shittim-chest",
                                };
                            }
                            Some("night") => {
                                return SingleHarnessTheme {
                                    is_night: true,
                                    source: "shittim-chest",
                                };
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    // 2. ~/.gemini/config/config.json userSettings.themeMode
    if let Some(parsed) = gemini_cfg {
        let mode = parsed
            .pointer("/userSettings/themeMode")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        if mode.contains("LIGHT") {
            return SingleHarnessTheme {
                is_night: false,
                source: "antigravity",
            };
        }
        if mode.contains("DARK") {
            return SingleHarnessTheme {
                is_night: true,
                source: "antigravity",
            };
        }
        if mode.contains("SYSTEM") {
            return SingleHarnessTheme {
                is_night: system_is_dark,
                source: "system",
            };
        }
    }

    SingleHarnessTheme {
        is_night: system_is_dark,
        source: "system",
    }
}

pub fn read_codex_theme(system_is_dark: bool, custom_codex_dir: Option<&Path>) -> SingleHarnessTheme {
    let dir = custom_codex_dir.map(PathBuf::from).unwrap_or_else(codex_dir);
    if let Ok(raw) = fs::read_to_string(dir.join("config.toml")) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("appearanceTheme") {
                let rest = rest.trim_start();
                if let Some(val_part) = rest.strip_prefix('=') {
                    let cleaned = val_part
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'')
                        .to_ascii_lowercase();
                    match cleaned.as_str() {
                        "light" => {
                            return SingleHarnessTheme {
                                is_night: false,
                                source: "codex",
                            };
                        }
                        "dark" => {
                            return SingleHarnessTheme {
                                is_night: true,
                                source: "codex",
                            };
                        }
                        "system" | "auto" => {
                            return SingleHarnessTheme {
                                is_night: system_is_dark,
                                source: "system",
                            };
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    SingleHarnessTheme {
        is_night: system_is_dark,
        source: "system",
    }
}

/// 解析 DeepSeek Harness 的 cordis.patch.yml 中的 ui-theme.preference（dark | light | system）
pub fn parse_dsh_ui_theme_preference(raw_yaml: &str) -> Option<&'static str> {
    if raw_yaml.is_empty() {
        return None;
    }

    let mut current_block = String::new();
    let mut blocks: Vec<String> = Vec::new();
    for line in raw_yaml.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("- ") && !current_block.is_empty() {
            blocks.push(std::mem::take(&mut current_block));
        }
        current_block.push_str(line);
        current_block.push('\n');
    }
    if !current_block.is_empty() {
        blocks.push(current_block);
    }

    for block in blocks {
        let lower_block = block.to_ascii_lowercase();
        let is_ui_theme = lower_block.contains("dsh-client-ui-theme")
            || lower_block.lines().any(|l| {
                let t = l.trim().trim_start_matches('-').trim();
                if let Some(rest) = t.strip_prefix("id:") {
                    let v = rest.trim().trim_matches(|c| c == '"' || c == '\'');
                    return v == "ui-theme";
                }
                false
            });
        if !is_ui_theme {
            continue;
        }
        for line in block.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("preference:") {
                let v = rest
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .to_ascii_lowercase();
                match v.as_str() {
                    "dark" | "night" => return Some("dark"),
                    "light" | "day" => return Some("light"),
                    "system" | "auto" => return Some("system"),
                    _ => {}
                }
            }
        }
    }
    None
}

pub fn read_deepseek_theme(system_is_dark: bool, custom_dsh_dir: Option<&Path>) -> SingleHarnessTheme {
    let dir = custom_dsh_dir.map(PathBuf::from).unwrap_or_else(dsh_dir);

    // 1. 最高优先级：~/.dsh/profiles/desktop/cordis.patch.yml
    let candidates = [
        dir.join("profiles").join("desktop").join("cordis.patch.yml"),
        dir.join("cordis.patch.yml"),
    ];
    for patch_path in candidates {
        if let Ok(raw) = fs::read_to_string(&patch_path) {
            if let Some(pref) = parse_dsh_ui_theme_preference(&raw) {
                return match pref {
                    "dark" => SingleHarnessTheme {
                        is_night: true,
                        source: "deepseek",
                    },
                    "light" => SingleHarnessTheme {
                        is_night: false,
                        source: "deepseek",
                    },
                    _ => SingleHarnessTheme {
                        is_night: system_is_dark,
                        source: "system",
                    },
                };
            }
        }
    }

    // 2. 兜底：skin-center-active.json
    if let Ok(raw) = fs::read_to_string(dir.join("skin-center-active.json")) {
        if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
            let active = parsed
                .get("active")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !active.is_empty() {
                if DARK_SKIN_HINTS.iter().any(|k| active.contains(k)) {
                    return SingleHarnessTheme {
                        is_night: true,
                        source: "deepseek",
                    };
                }
                if LIGHT_SKIN_HINTS.iter().any(|k| active.contains(k)) {
                    return SingleHarnessTheme {
                        is_night: false,
                        source: "deepseek",
                    };
                }
            }
        }
    }

    SingleHarnessTheme {
        is_night: system_is_dark,
        source: "system",
    }
}

pub struct ThemeResolveInput<'a> {
    pub theme_source_mode: &'a str,
    pub running_harnesses: &'a [String],
    pub foreground_harness: Option<&'a str>,
    pub last_focused_harness: Option<&'a str>,
    pub system_is_dark: bool,
    pub gemini_config_dir: Option<&'a Path>,
    pub codex_dir: Option<&'a Path>,
    pub dsh_dir: Option<&'a Path>,
    pub user_data_dir: Option<&'a Path>,
}

fn file_stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

#[derive(Clone, PartialEq, Eq)]
pub struct ThemeFilesStamp {
    stamps: [Option<(u64, u128)>; 7],
    system_is_dark: bool,
}

#[derive(Clone)]
pub struct CachedHarnessThemes {
    stamp: ThemeFilesStamp,
    agy: SingleHarnessTheme,
    cdx: SingleHarnessTheme,
    dsh: SingleHarnessTheme,
}

pub fn resolve_multi_harness_theme_cached(
    input: &ThemeResolveInput<'_>,
    cache: &mut Option<CachedHarnessThemes>,
) -> ResolvedTheme {
    let g_dir = input
        .gemini_config_dir
        .map(PathBuf::from)
        .unwrap_or_else(gemini_config_dir);
    let c_dir = input.codex_dir.map(PathBuf::from).unwrap_or_else(codex_dir);
    let d_dir = input.dsh_dir.map(PathBuf::from).unwrap_or_else(dsh_dir);
    let u_parent = input
        .user_data_dir
        .map(PathBuf::from)
        .or_else(|| user_data_dir().ok())
        .and_then(|p| p.parent().map(|pp| pp.to_path_buf()));

    let stamp = ThemeFilesStamp {
        stamps: [
            file_stamp(
                &g_dir
                    .join("plugins")
                    .join("antigravity-shittim-chest")
                    .join("plugin.json"),
            ),
            file_stamp(&g_dir.join("config.json")),
            u_parent
                .as_ref()
                .and_then(|p| file_stamp(&p.join("shittim-config.json"))),
            file_stamp(&c_dir.join("config.toml")),
            file_stamp(&d_dir.join("profiles").join("desktop").join("cordis.patch.yml")),
            file_stamp(&d_dir.join("cordis.patch.yml")),
            file_stamp(&d_dir.join("skin-center-active.json")),
        ],
        system_is_dark: input.system_is_dark,
    };

    let (agy, cdx, dsh) = match cache.as_ref() {
        Some(c) if c.stamp == stamp => (c.agy.clone(), c.cdx.clone(), c.dsh.clone()),
        _ => {
            let agy = read_antigravity_theme(
                input.system_is_dark,
                input.gemini_config_dir,
                input.user_data_dir,
            );
            let cdx = read_codex_theme(input.system_is_dark, input.codex_dir);
            let dsh = read_deepseek_theme(input.system_is_dark, input.dsh_dir);
            *cache = Some(CachedHarnessThemes {
                stamp,
                agy: agy.clone(),
                cdx: cdx.clone(),
                dsh: dsh.clone(),
            });
            (agy, cdx, dsh)
        }
    };

    resolve_with_parsed_themes(input, agy, cdx, dsh)
}

#[cfg(test)]
pub fn resolve_multi_harness_theme(input: &ThemeResolveInput<'_>) -> ResolvedTheme {
    let agy = read_antigravity_theme(
        input.system_is_dark,
        input.gemini_config_dir,
        input.user_data_dir,
    );
    let cdx = read_codex_theme(input.system_is_dark, input.codex_dir);
    let dsh = read_deepseek_theme(input.system_is_dark, input.dsh_dir);
    resolve_with_parsed_themes(input, agy, cdx, dsh)
}

fn resolve_with_parsed_themes(
    input: &ThemeResolveInput<'_>,
    agy: SingleHarnessTheme,
    cdx: SingleHarnessTheme,
    dsh: SingleHarnessTheme,
) -> ResolvedTheme {

    let lookup = |name: &str| -> Option<&SingleHarnessTheme> {
        match name {
            "antigravity" => Some(&agy),
            "codex" => Some(&cdx),
            "deepseek" => Some(&dsh),
            _ => None,
        }
    };

    let running_valid: Vec<&str> = input
        .running_harnesses
        .iter()
        .map(|s| s.as_str())
        .filter(|h| lookup(h).is_some())
        .collect();

    let has_theme_conflict = if running_valid.len() >= 2 {
        let flags: HashSet<bool> = running_valid
            .iter()
            .filter_map(|h| lookup(h).map(|t| t.is_night))
            .collect();
        flags.len() > 1
    } else {
        false
    };

    let (is_night, decided_by, decided_harness) = match input.theme_source_mode {
        "system" => (input.system_is_dark, "system", None),
        "antigravity" | "codex" | "deepseek" => {
            let t = lookup(input.theme_source_mode).unwrap();
            if t.source != "system" {
                (t.is_night, t.source, Some(input.theme_source_mode.to_string()))
            } else {
                // 锁定单个应用但未显式配置明暗时，不回退 Windows 配色，固定默认白天
                (false, "default", Some(input.theme_source_mode.to_string()))
            }
        }
        _ => {
            // 默认模式仅依据三端自身样式，不探测/回退 Windows 配色：
            // 优先当前前台 -> 上次焦点 -> 运行中的应用 -> 本机已配置顺序 (AGY -> Codex -> DSH)
            let mut order: Vec<&'static str> = Vec::with_capacity(6);
            let mut push_unique = |h: &str| {
                let canon = match h {
                    "antigravity" => Some("antigravity"),
                    "codex" => Some("codex"),
                    "deepseek" => Some("deepseek"),
                    _ => None,
                };
                if let Some(c) = canon {
                    if !order.contains(&c) {
                        order.push(c);
                    }
                }
            };
            if let Some(fg) = input.foreground_harness {
                push_unique(fg);
            }
            if let Some(last) = input.last_focused_harness {
                push_unique(last);
            }
            for &h in &running_valid {
                push_unique(h);
            }
            for h in ["antigravity", "codex", "deepseek"] {
                push_unique(h);
            }

            if let Some(h) = order
                .into_iter()
                .find(|h| lookup(h).map(|t| t.source != "system").unwrap_or(false))
            {
                let t = lookup(h).unwrap();
                (t.is_night, t.source, Some(h.to_string()))
            } else {
                (false, "default", None)
            }
        }
    };

    ResolvedTheme {
        is_night,
        decided_by: decided_by.to_string(),
        decided_harness,
        has_theme_conflict,
        per_harness: PerHarnessNight {
            antigravity: agy.is_night,
            codex: cdx.is_night,
            deepseek: dsh.is_night,
        },
        host_is_dark: input.system_is_dark,
        shittim_installed: agy.source == "shittim-chest",
    }
}
