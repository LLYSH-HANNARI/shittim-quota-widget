use crate::runtime::paths::write_text_atomic;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AutoStartTargets {
    pub antigravity: bool,
    pub codex: bool,
    pub deepseek: bool,
}

impl Default for AutoStartTargets {
    fn default() -> Self {
        Self {
            antigravity: true,
            codex: true,
            deepseek: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WidgetConfig {
    pub enabled: bool,
    pub character_mode: String,
    pub theme_source_mode: String,
    pub active_harness_filter: String,
    pub render_mode: String,
    pub expression_pack_dir: String,
    pub display_mode: String,
    pub scale: i32,
    pub dock_side: String,
    pub offset_x: i32,
    pub offset_y: i32,
    pub desktop_x: Option<i32>,
    pub desktop_y: Option<i32>,
    pub always_on_top: bool,
    pub click_through: bool,
    pub snap_to_edge: bool,
    pub bubble_enabled: bool,
    pub bubble_page: String,
    pub bubble_auto_hide_ms: u64,
    pub ui_lang: String,
    pub dialogue_lang: String,
    pub idle_chatter_enabled: bool,
    pub compact_bar_visible: bool,
    pub turn_notify_enabled: bool,
    pub eye_tracking_enabled: bool,
    pub reduced_motion: bool,
    pub voice_enabled: bool,
    pub voice_lang: String,
    pub voice_volume: f64,
    pub cdp_quota_enabled: bool,
    pub cdp_port: u16,
    pub local_rpc_enabled: bool,
    pub manual_quota_enabled: bool,
    pub manual_five_hour: Option<f64>,
    pub manual_weekly: Option<f64>,
    pub agy_daily_token_budget: u64,
    pub codex_daily_token_budget: u64,
    pub dsh_daily_token_budget: u64,
    pub easter_egg_enabled: bool,
    pub easter_egg_cooldown_ms: u64,
    pub auto_start_with_harnesses: bool,
    pub auto_start_targets: AutoStartTargets,
    pub auto_exit_when_harnesses_closed: bool,
    pub recall_shortcut: String,
    pub unblock_shortcut: String,
}

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            character_mode: "auto".into(),
            theme_source_mode: "active_harness".into(),
            active_harness_filter: "all".into(),
            render_mode: "spine".into(),
            expression_pack_dir: String::new(),
            display_mode: "host".into(),
            scale: 210,
            dock_side: "right".into(),
            offset_x: 0,
            offset_y: 0,
            desktop_x: None,
            desktop_y: None,
            always_on_top: true,
            click_through: false,
            snap_to_edge: true,
            bubble_enabled: true,
            bubble_page: "quota".into(),
            bubble_auto_hide_ms: 6500,
            ui_lang: "auto".into(),
            dialogue_lang: "auto".into(),
            idle_chatter_enabled: true,
            compact_bar_visible: true,
            turn_notify_enabled: true,
            eye_tracking_enabled: true,
            reduced_motion: false,
            voice_enabled: false,
            voice_lang: "jp".into(),
            voice_volume: 0.55,
            cdp_quota_enabled: true,
            cdp_port: 9222,
            local_rpc_enabled: false,
            manual_quota_enabled: false,
            manual_five_hour: None,
            manual_weekly: None,
            agy_daily_token_budget: 0,
            codex_daily_token_budget: 0,
            dsh_daily_token_budget: 0,
            easter_egg_enabled: true,
            easter_egg_cooldown_ms: 10 * 60 * 1000,
            auto_start_with_harnesses: false,
            auto_start_targets: AutoStartTargets::default(),
            auto_exit_when_harnesses_closed: true,
            recall_shortcut: "Ctrl+Alt+S".into(),
            unblock_shortcut: "Ctrl+Alt+Shift+S".into(),
        }
    }
}

fn val_to_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return if n.is_finite() { Some(n) } else { None };
    }
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if t.is_empty() {
            return None;
        }
        return t.parse::<f64>().ok().filter(|n| n.is_finite());
    }
    None
}

fn clamp_i32(map: &Map<String, Value>, key: &str, min: i32, max: i32, fallback: i32) -> i32 {
    map.get(key)
        .and_then(val_to_f64)
        .map(|n| n.clamp(min as f64, max as f64).round() as i32)
        .unwrap_or(fallback)
}

fn clamp_u64(map: &Map<String, Value>, key: &str, min: u64, max: u64, fallback: u64) -> u64 {
    map.get(key)
        .and_then(val_to_f64)
        .map(|n| n.clamp(min as f64, max as f64).round() as u64)
        .unwrap_or(fallback)
}

fn normalize_optional_percent(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    if val.is_null() {
        return None;
    }
    let n = val_to_f64(val)?;
    Some((n.clamp(0.0, 100.0) * 10.0).round() / 10.0)
}

fn normalize_optional_coord(v: Option<&Value>) -> Option<i32> {
    let val = v?;
    if val.is_null() {
        return None;
    }
    let n = val_to_f64(val)?;
    if n.abs() > 100_000.0 {
        return None;
    }
    Some(n.round() as i32)
}

fn pick_enum(map: &Map<String, Value>, key: &str, allowed: &[&str], fallback: &str) -> String {
    map.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| allowed.contains(s))
        .unwrap_or(fallback)
        .to_string()
}

fn pick_bool(map: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    map.get(key).and_then(|v| v.as_bool()).unwrap_or(fallback)
}

/// 严格按边界规则规范化配置对象（兼容老版本字段与缺省字段）
pub fn normalize_config_value(raw: &Value) -> WidgetConfig {
    let d = WidgetConfig::default();
    let Some(map) = raw.as_object() else {
        return d;
    };

    let auto_hide = map
        .get("bubbleAutoHideMs")
        .and_then(val_to_f64)
        .filter(|&n| (0.0..=60_000.0).contains(&n))
        .map(|n| n.round() as u64)
        .unwrap_or(d.bubble_auto_hide_ms);

    let voice_vol = map
        .get("voiceVolume")
        .and_then(val_to_f64)
        .map(|n| (n.clamp(0.0, 1.0) * 100.0).round() / 100.0)
        .unwrap_or(d.voice_volume);

    let cdp_port = clamp_i32(map, "cdpPort", 1024, 65535, d.cdp_port as i32) as u16;

    let raw_targets = map.get("autoStartTargets").and_then(|v| v.as_object());
    let targets = AutoStartTargets {
        antigravity: raw_targets
            .and_then(|t| t.get("antigravity"))
            .and_then(|v| v.as_bool())
            .unwrap_or(d.auto_start_targets.antigravity),
        codex: raw_targets
            .and_then(|t| t.get("codex"))
            .and_then(|v| v.as_bool())
            .unwrap_or(d.auto_start_targets.codex),
        deepseek: raw_targets
            .and_then(|t| t.get("deepseek"))
            .and_then(|v| v.as_bool())
            .unwrap_or(d.auto_start_targets.deepseek),
    };

    let pick_shortcut = |key: &str, fb: &str| {
        map.get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(fb)
            .to_string()
    };

    WidgetConfig {
        enabled: pick_bool(map, "enabled", d.enabled),
        character_mode: pick_enum(map, "characterMode", &["auto", "arona", "plana"], &d.character_mode),
        theme_source_mode: pick_enum(
            map,
            "themeSourceMode",
            &["active_harness", "antigravity", "codex", "deepseek", "system"],
            &d.theme_source_mode,
        ),
        active_harness_filter: pick_enum(
            map,
            "activeHarnessFilter",
            &["all", "antigravity", "codex", "deepseek"],
            &d.active_harness_filter,
        ),
        render_mode: pick_enum(map, "renderMode", &["spine", "sprite2d"], &d.render_mode),
        expression_pack_dir: map
            .get("expressionPackDir")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        display_mode: pick_enum(map, "displayMode", &["host", "desktop"], &d.display_mode),
        scale: clamp_i32(map, "scale", 140, 360, d.scale),
        dock_side: pick_enum(map, "dockSide", &["", "left", "right"], &d.dock_side),
        offset_x: clamp_i32(map, "offsetX", -2000, 8000, d.offset_x),
        offset_y: clamp_i32(map, "offsetY", -2000, 8000, d.offset_y),
        desktop_x: normalize_optional_coord(map.get("desktopX")),
        desktop_y: normalize_optional_coord(map.get("desktopY")),
        always_on_top: pick_bool(map, "alwaysOnTop", d.always_on_top),
        click_through: pick_bool(map, "clickThrough", d.click_through),
        snap_to_edge: pick_bool(map, "snapToEdge", d.snap_to_edge),
        bubble_enabled: pick_bool(map, "bubbleEnabled", d.bubble_enabled),
        bubble_page: pick_enum(map, "bubblePage", &["quota", "usage", "latest"], &d.bubble_page),
        bubble_auto_hide_ms: auto_hide,
        ui_lang: pick_enum(map, "uiLang", &["auto", "zh", "jp", "en"], &d.ui_lang),
        dialogue_lang: pick_enum(map, "dialogueLang", &["auto", "zh", "jp", "en"], &d.dialogue_lang),
        idle_chatter_enabled: pick_bool(map, "idleChatterEnabled", d.idle_chatter_enabled),
        compact_bar_visible: pick_bool(map, "compactBarVisible", d.compact_bar_visible),
        turn_notify_enabled: pick_bool(map, "turnNotifyEnabled", d.turn_notify_enabled),
        eye_tracking_enabled: pick_bool(map, "eyeTrackingEnabled", d.eye_tracking_enabled),
        reduced_motion: pick_bool(map, "reducedMotion", d.reduced_motion),
        voice_enabled: pick_bool(map, "voiceEnabled", d.voice_enabled),
        voice_lang: pick_enum(map, "voiceLang", &["jp", "zh"], &d.voice_lang),
        voice_volume: voice_vol,
        cdp_quota_enabled: pick_bool(map, "cdpQuotaEnabled", d.cdp_quota_enabled),
        cdp_port,
        local_rpc_enabled: pick_bool(map, "localRpcEnabled", d.local_rpc_enabled),
        manual_quota_enabled: pick_bool(map, "manualQuotaEnabled", d.manual_quota_enabled),
        manual_five_hour: normalize_optional_percent(map.get("manualFiveHour")),
        manual_weekly: normalize_optional_percent(map.get("manualWeekly")),
        agy_daily_token_budget: clamp_u64(map, "agyDailyTokenBudget", 0, 500_000_000, d.agy_daily_token_budget),
        codex_daily_token_budget: clamp_u64(map, "codexDailyTokenBudget", 0, 500_000_000, d.codex_daily_token_budget),
        dsh_daily_token_budget: clamp_u64(map, "dshDailyTokenBudget", 0, 500_000_000, d.dsh_daily_token_budget),
        easter_egg_enabled: true,
        easter_egg_cooldown_ms: {
            let v = clamp_u64(map, "easterEggCooldownMs", 0, 86_400_000, d.easter_egg_cooldown_ms);
            if v == 30 * 60 * 1000 {
                d.easter_egg_cooldown_ms
            } else {
                v
            }
        },
        auto_start_with_harnesses: pick_bool(map, "autoStartWithHarnesses", d.auto_start_with_harnesses),
        auto_start_targets: targets,
        auto_exit_when_harnesses_closed: pick_bool(
            map,
            "autoExitWhenHarnessesClosed",
            d.auto_exit_when_harnesses_closed,
        ),
        recall_shortcut: pick_shortcut("recallShortcut", &d.recall_shortcut),
        unblock_shortcut: pick_shortcut("unblockShortcut", &d.unblock_shortcut),
    }
}

pub fn merge_config(base: &WidgetConfig, partial: &Value) -> WidgetConfig {
    let mut merged = serde_json::to_value(base).unwrap_or_else(|_| Value::Object(Map::new()));
    if let (Some(base_obj), Some(patch_obj)) = (merged.as_object_mut(), partial.as_object()) {
        for (k, v) in patch_obj {
            if k == "autoStartTargets" {
                if let (Some(bt), Some(pt)) = (
                    base_obj.get_mut("autoStartTargets").and_then(|x| x.as_object_mut()),
                    v.as_object(),
                ) {
                    for (tk, tv) in pt {
                        bt.insert(tk.clone(), tv.clone());
                    }
                    continue;
                }
            }
            base_obj.insert(k.clone(), v.clone());
        }
    }
    normalize_config_value(&merged)
}

pub fn read_config_file(config_path: &Path) -> WidgetConfig {
    let Ok(raw) = fs::read_to_string(config_path) else {
        return WidgetConfig::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return WidgetConfig::default();
    };
    normalize_config_value(&val)
}

pub fn write_config_file(config_path: &Path, cfg: &WidgetConfig) {
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = write_text_atomic(config_path, &text);
    }
}

pub fn detect_os_locale() -> String {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
        }
        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if len > 1 {
            let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
            if !s.trim().is_empty() {
                return s;
            }
        }
    }
    std::env::var("LANG")
        .or_else(|_| std::env::var("LC_ALL"))
        .unwrap_or_else(|_| "zh-CN".to_string())
}

pub fn resolve_system_dialogue_lang(system_locale: Option<&str>) -> &'static str {
    if let Some(s) = system_locale {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            let raw = trimmed.to_ascii_lowercase();
            return if raw.starts_with("zh") {
                "zh"
            } else if raw.starts_with("ja") || raw == "jp" {
                "jp"
            } else {
                "en"
            };
        }
    }
    static CACHED_SYS_LANG: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    CACHED_SYS_LANG.get_or_init(|| {
        let raw = detect_os_locale().trim().to_ascii_lowercase();
        if raw.starts_with("zh") {
            "zh"
        } else if raw.starts_with("ja") || raw == "jp" {
            "jp"
        } else {
            "en"
        }
    })
}

pub fn resolve_effective_dialogue_lang(cfg: &WidgetConfig, system_locale: Option<&str>) -> &'static str {
    match cfg.dialogue_lang.as_str() {
        "zh" => "zh",
        "jp" => "jp",
        "en" => "en",
        _ => resolve_system_dialogue_lang(system_locale),
    }
}

pub fn resolve_effective_ui_lang(cfg: &WidgetConfig, system_locale: Option<&str>) -> &'static str {
    match cfg.ui_lang.as_str() {
        "zh" => "zh",
        "jp" => "jp",
        "en" => "en",
        _ => resolve_system_dialogue_lang(system_locale),
    }
}

pub fn resolve_active_character(cfg: &WidgetConfig, is_night: bool) -> &'static str {
    match cfg.character_mode.as_str() {
        "arona" => "arona",
        "plana" => "plana",
        _ => {
            if is_night {
                "plana"
            } else {
                "arona"
            }
        }
    }
}
