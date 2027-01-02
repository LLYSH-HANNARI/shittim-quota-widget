use crate::app_state::{
    clamp_window_in_bounds_by_anchor, compute_host_docked_bounds, compute_placement_metrics,
    compute_window_dims_logical, default_anchor_rect_logical, point_in_any_logical_rect,
    scale_anchor_to_phys, snap_window_in_bounds_by_anchor, LogicalRect,
};
use crate::runtime::adapters::codex::{parse_codex_rate_limits, CodexAdapter};
use crate::runtime::adapters::deepseek::{find_zstd_frame_offsets, DeepSeekAdapter};
use crate::runtime::adapters::AdapterEvent;
use crate::runtime::cdp_quota::{is_loopback_ws_url, pick_antigravity_page_target};
use crate::runtime::config::{
    normalize_config_value, resolve_effective_dialogue_lang, resolve_system_dialogue_lang,
    WidgetConfig,
};
use crate::runtime::dialogue::{DialogueCatalog, MultiHarnessEasterEgg};
use crate::runtime::ledger::{
    calculate_cache_hit_rate, calculate_estimated_cost, AggregatedTokens, StepInput, UsageLedger,
};
use crate::runtime::pricing::{
    calculate_step_cost_usd, is_deepseek_peak_utc, lookup_model_pricing, resolve_pricing,
};
use crate::runtime::quota_adapter::compute_budget_remaining_percent;
use crate::runtime::state_machine::WidgetStateMachine;
use crate::runtime::theme::{
    parse_dsh_ui_theme_preference, read_deepseek_theme, resolve_multi_harness_theme,
    ThemeResolveInput,
};
use crate::runtime::updater::{apply_mirror, extract_zip_safe, is_newer_version, is_throttled};
use crate::runtime::watcher::{classify_process_name, ScreenRect, WindowBounds};
use chrono::{Local, TimeZone};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn make_temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "shittim-tauri-test-{}-{}",
        tag,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn config_defaults_and_bounds_match_v2_spec() {
    let d = WidgetConfig::default();
    assert!(!d.voice_enabled);
    assert!(d.cdp_quota_enabled);
    assert_eq!(d.cdp_port, 9222);
    assert_eq!(d.dialogue_lang, "auto");
    assert!(d.idle_chatter_enabled);
    assert_eq!(d.bubble_page, "quota");
    assert_eq!(d.offset_x, 0);
    assert_eq!(d.offset_y, 0);

    let norm = normalize_config_value(&serde_json::json!({
        "scale": 999,
        "cdpPort": 80,
        "manualFiveHour": 120.5,
        "dialogueLang": "jp",
        "bubblePage": "invalid",
        "renderMode": "sprite2d",
        "expressionPackDir": "C:\\legacy\\expressions"
    }));
    assert_eq!(norm.scale, 360);
    assert_eq!(norm.cdp_port, 1024);
    assert_eq!(norm.manual_five_hour, Some(100.0));
    assert_eq!(norm.dialogue_lang, "jp");
    assert_eq!(norm.bubble_page, "quota");
    assert_eq!(resolve_system_dialogue_lang(Some("ja-JP")), "jp");
    assert_eq!(resolve_system_dialogue_lang(Some("zh-CN")), "zh");
    assert_eq!(resolve_system_dialogue_lang(Some("en-US")), "en");
    assert_eq!(resolve_effective_dialogue_lang(&norm, Some("en-US")), "jp");
}

#[test]
fn state_machine_transient_and_petting_cooldown() {
    let mut sm = WidgetStateMachine::new("idle");
    sm.set_persistent_state("thinking");
    assert_eq!(sm.current_state(), "thinking");
    assert!(!sm.handle_turn_success());
    assert!(sm.handle_pointer_down());
    assert_eq!(sm.current_state(), "pressed");
    assert!(sm.clear_transient());
    assert_eq!(sm.current_state(), "thinking");
    assert!(sm.handle_petting());
    assert!(!sm.handle_petting());
}

#[test]
fn ledger_dedup_and_multi_harness_aggregation() {
    let dir = make_temp_dir("ledger");
    let mut ledger = UsageLedger::new(Some(dir.join("usage-ledger.json")));
    let now_local = Local
        .with_ymd_and_hms(2026, 12, 22, 14, 0, 0)
        .earliest()
        .unwrap();
    let ts = now_local.to_rfc3339();

    let s1 = StepInput {
        harness: "antigravity".into(),
        model: Some("gemini-4-neon-high".into()),
        session_id: "conv-1".into(),
        step_index: 1,
        created_at: ts.clone(),
        status: "DONE".into(),
        input_tokens: Some(1000),
        cache_read_tokens: Some(3000),
        cache_write_tokens: None,
        output_tokens: Some(500),
    };
    assert!(ledger.record_step(&s1).is_some());
    assert!(ledger.record_step(&s1).is_none());

    let s2 = StepInput {
        harness: "codex".into(),
        model: Some("gpt-5.3-codex".into()),
        session_id: "codex:r1".into(),
        step_index: 0,
        created_at: ts,
        status: "DONE".into(),
        input_tokens: Some(200),
        cache_read_tokens: Some(800),
        cache_write_tokens: None,
        output_tokens: Some(100),
    };
    assert!(ledger.record_step(&s2).is_some());

    let snap = ledger.snapshot_at(now_local);
    assert_eq!(snap.total.today_steps, 2);
    assert_eq!(snap.total.today_tokens.total, Some(5600));
    assert_eq!(snap.by_harness["antigravity"].today_steps, 1);
    assert_eq!(snap.by_harness["codex"].today_steps, 1);
    assert_eq!(snap.by_harness["deepseek"].today_steps, 0);

    let hit = calculate_cache_hit_rate(&AggregatedTokens {
        prompt: Some(1000),
        cache: Some(3000),
        output: Some(500),
        total: Some(4500),
    })
    .unwrap();
    assert!((hit - 75.0).abs() < 0.01);
    assert!(calculate_estimated_cost(&snap.total.today_tokens).unwrap() > 0.0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn codex_adapter_parses_rate_limits_and_dedups_tokens() {
    let rl = parse_codex_rate_limits(&serde_json::json!({
        "primary": { "used_percent": 32.5, "resets_at": "2026-12-22T18:00:00Z" },
        "secondary": { "remainingPercent": 81.2 },
        "plan_type": "plus"
    }))
    .unwrap();
    assert_eq!(rl.five_hour, Some(67.5));
    assert_eq!(rl.weekly, Some(81.2));
    assert_eq!(rl.plan_type.as_deref(), Some("plus"));

    let dir = make_temp_dir("codex");
    let file = dir.join("rollout-1.jsonl");
    let line1 = serde_json::json!({
        "type": "event_msg",
        "timestamp": "2026-12-22T10:00:00.000Z",
        "ordinal": 1,
        "payload": {
            "type": "token_count",
            "rate_limits": { "primary": { "used_percent": 20 } },
            "info": {
                "last_token_usage": { "input_tokens": 1000, "cached_input_tokens": 600, "output_tokens": 200 },
                "total_token_usage": { "total_tokens": 1200 }
            }
        }
    });
    fs::write(&file, format!("{line1}\n{line1}\n")).unwrap();

    let mut adapter = CodexAdapter::new(dir.clone(), Some(file));
    let evs = adapter.scan();
    assert_eq!(evs.len(), 1);
    assert_eq!(adapter.quota_snapshot.five_hour, Some(80.0));
    if let AdapterEvent::Step { step, .. } = &evs[0] {
        assert_eq!(step.input_tokens, Some(400));
        assert_eq!(step.cache_read_tokens, Some(600));
        assert_eq!(step.output_tokens, Some(200));
    } else {
        panic!("expected step event");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn deepseek_adapter_decompresses_multiframe_zstd_usage_only() {
    let dir = make_temp_dir("dsh");
    let sess_dir = dir.join("sessions").join("ws").join("sess-1");
    fs::create_dir_all(&sess_dir).unwrap();
    let file = sess_dir.join("session.v4.jsonl.zstd");

    let frame1 = zstd::stream::encode_all(
        serde_json::json!({
            "type": "assistant/message",
            "timestamp": "2026-12-22T11:00:00.000Z",
            "data": { "content": "ignored secret text", "usage": { "inputTokens": 300, "cacheReadTokens": 1200, "outputTokens": 150 } }
        })
        .to_string()
        .as_bytes(),
        1,
    )
    .unwrap();
    let frame2 = zstd::stream::encode_all(
        serde_json::json!({
            "type": "assistant/message",
            "timestamp": "2026-12-22T11:05:00.000Z",
            "data": { "usage": { "inputTokens": 50, "cacheReadTokens": 500, "outputTokens": 80 } }
        })
        .to_string()
        .as_bytes(),
        1,
    )
    .unwrap();

    let mut combined = Vec::new();
    combined.extend_from_slice(&frame1);
    combined.extend_from_slice(&frame2);
    assert_eq!(find_zstd_frame_offsets(&combined).len(), 2);
    fs::write(&file, &combined).unwrap();

    let mut adapter = DeepSeekAdapter::new(dir.clone(), Some(file));
    let evs = adapter.scan();
    assert_eq!(evs.len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dsh_cordis_patch_theme_and_conflict_arbitration() {
    let yaml = r#"
- id: other-plugin
  config:
    preference: light
- id: ui-theme
  name: "@deepseek-ai/dsh-client-ui-theme"
  config:
    preference: dark
"#;
    assert_eq!(parse_dsh_ui_theme_preference(yaml), Some("dark"));

    let dir = make_temp_dir("theme");
    let gemini = dir.join("gemini");
    let codex = dir.join("codex");
    let dsh = dir.join("dsh");
    fs::create_dir_all(&gemini).unwrap();
    fs::create_dir_all(&codex).unwrap();
    fs::create_dir_all(dsh.join("profiles").join("desktop")).unwrap();

    fs::write(
        gemini.join("config.json"),
        r#"{"userSettings":{"themeMode":"DARK"}}"#,
    )
    .unwrap();
    fs::write(codex.join("config.toml"), "appearanceTheme = \"light\"\n").unwrap();
    fs::write(dsh.join("skin-center-active.json"), r#"{"active":"blue-fantasy"}"#).unwrap();
    fs::write(
        dsh.join("profiles").join("desktop").join("cordis.patch.yml"),
        yaml,
    )
    .unwrap();

    // 即使 skin-center 为 blue-fantasy，cordis.patch.yml dark 应优先胜出
    assert!(read_deepseek_theme(false, Some(&dsh)).is_night);

    let running = vec!["antigravity".to_string(), "codex".to_string()];
    let resolved = resolve_multi_harness_theme(&ThemeResolveInput {
        theme_source_mode: "active_harness",
        running_harnesses: &running,
        foreground_harness: Some("codex"),
        last_focused_harness: Some("antigravity"),
        system_is_dark: true,
        gemini_config_dir: Some(&gemini),
        codex_dir: Some(&codex),
        dsh_dir: Some(&dsh),
        user_data_dir: Some(&dir),
    });
    assert!(resolved.has_theme_conflict);
    assert!(!resolved.is_night);
    assert_eq!(resolved.decided_harness.as_deref(), Some("codex"));

    // 未启动任何应用且 Windows 为浅色时，默认模式仍优先读取已配置的 Antigravity 深色，不回退系统浅色
    let empty_running: Vec<String> = Vec::new();
    let offline_resolved = resolve_multi_harness_theme(&ThemeResolveInput {
        theme_source_mode: "active_harness",
        running_harnesses: &empty_running,
        foreground_harness: None,
        last_focused_harness: None,
        system_is_dark: false,
        gemini_config_dir: Some(&gemini),
        codex_dir: Some(&codex),
        dsh_dir: Some(&dsh),
        user_data_dir: Some(&dir),
    });
    assert!(offline_resolved.is_night);
    assert_eq!(offline_resolved.decided_harness.as_deref(), Some("antigravity"));
    assert_eq!(offline_resolved.decided_by, "antigravity");

    // 仅当用户显式切换为跟随系统时，才遵循系统深浅色
    let sys_resolved = resolve_multi_harness_theme(&ThemeResolveInput {
        theme_source_mode: "system",
        running_harnesses: &empty_running,
        foreground_harness: None,
        last_focused_harness: None,
        system_is_dark: false,
        gemini_config_dir: Some(&gemini),
        codex_dir: Some(&codex),
        dsh_dir: Some(&dsh),
        user_data_dir: Some(&dir),
    });
    assert!(!sys_resolved.is_night);
    assert_eq!(sys_resolved.decided_by, "system");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cdp_loopback_validation_and_budget_calculation() {
    assert!(is_loopback_ws_url("ws://127.0.0.1:9222/devtools/page/ABC"));
    assert!(is_loopback_ws_url("ws://localhost:9333/devtools/page/1"));
    assert!(!is_loopback_ws_url("ws://192.168.1.5:9222/devtools/page/1"));
    assert!(!is_loopback_ws_url("wss://example.com/ws"));

    let targets = vec![
        serde_json::json!({
            "type": "page",
            "title": "SHITTIM CHEST // 额度挂件",
            "url": "http://127.0.0.1:50000/",
            "webSocketDebuggerUrl": "ws://127.0.0.1:9222/devtools/page/self"
        }),
        serde_json::json!({
            "type": "page",
            "title": "Antigravity",
            "url": "http://127.0.0.1:3000/",
            "webSocketDebuggerUrl": "ws://127.0.0.1:9222/devtools/page/host"
        }),
    ];
    let picked = pick_antigravity_page_target(&targets).unwrap();
    assert_eq!(picked["title"], "Antigravity");

    assert_eq!(compute_budget_remaining_percent(250_000, 1_000_000), Some(75.0));
    assert_eq!(compute_budget_remaining_percent(100, 0), None);
}

#[test]
fn easter_egg_transition_and_cooldown() {
    let catalog = DialogueCatalog::from_json_str(
        r#"{
            "plana": {
                "id": "plana",
                "easterEggs": {
                    "dual": [{"id": "p_dual_067", "jpFile": "a.ogg", "text": {"zh": "双开", "jp": "二つ", "en": "Dual"}}],
                    "triple": [{"id": "p_tri_065", "jpFile": "b.ogg", "text": {"zh": "三开", "jp": "三つ", "en": "Triple"}}],
                    "themeConflict": [{"id": "p_tc", "text": {"zh": "冲突", "jp": "衝突", "en": "Conflict"}}]
                }
            }
        }"#,
    );
    let spec = catalog.get_character_spec("plana");
    let mut egg = MultiHarnessEasterEgg::default();

    let dual = egg.evaluate(
        &["antigravity".into(), "codex".into()],
        false,
        &spec,
        "zh",
        true,
        600_000,
        10_000,
    );
    assert_eq!(dual.unwrap().id, "p_dual_067");

    // 10 分钟冷却期内不重复触发
    assert!(egg
        .evaluate(&["antigravity".into()], false, &spec, "zh", true, 600_000, 20_000)
        .is_none());
    assert!(egg
        .evaluate(
            &["antigravity".into(), "codex".into()],
            false,
            &spec,
            "zh",
            true,
            600_000,
            30_000
        )
        .is_none());

    // 超过 10 分钟后恢复触发
    assert!(egg
        .evaluate(&["antigravity".into()], false, &spec, "zh", true, 600_000, 620_000)
        .is_none());
    assert!(egg
        .evaluate(
            &["antigravity".into(), "codex".into()],
            false,
            &spec,
            "zh",
            true,
            600_000,
            630_000
        )
        .is_some());

    // 跃迁到三开立即触发 065
    let triple = egg.evaluate(
        &["antigravity".into(), "codex".into(), "deepseek".into()],
        false,
        &spec,
        "en",
        true,
        600_000,
        640_000,
    );
    let t = triple.unwrap();
    assert_eq!(t.id, "p_tri_065");
    assert_eq!(t.line, "Triple");
}

#[test]
fn updater_semver_mirror_and_zip_slip_guard() {
    assert!(is_newer_version("2.2.0", "2.1.0"));
    assert!(!is_newer_version("2.2.0", "2.2.0"));
    assert!(is_throttled(1000, 6, 2000));
    assert_eq!(
        apply_mirror("https://mirror.example", "https://github.com/a/b"),
        "https://mirror.example/https://github.com/a/b"
    );

    // 构造恶意路径穿越 zip，必须拦截
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("../evil.exe", opts).unwrap();
        zw.write_all(b"bad").unwrap();
        zw.finish().unwrap();
    }
    let dest = make_temp_dir("zipslip");
    assert!(extract_zip_safe(buf.get_ref(), &dest).is_err());
    let _ = fs::remove_dir_all(&dest);
}

#[test]
fn host_bounds_clamping_hit_rects_and_process_whitelist() {
    assert_eq!(classify_process_name("Antigravity.exe"), Some("antigravity"));
    assert_eq!(classify_process_name("DeepSeek Harness.exe"), Some("deepseek"));
    assert_eq!(classify_process_name("codex-command-runner.exe"), None);

    // 双槽位尺寸公式：支持最小缩放贴边时 302px 弹窗向内滑移且外侧留 >=24px 阴影自然衰减区
    assert_eq!(compute_window_dims_logical(140), (524, 793));
    assert_eq!(compute_window_dims_logical(210), (454, 892));
    assert_eq!(compute_window_dims_logical(360), (416, 1105));

    let host = WindowBounds {
        x: 100,
        y: 50,
        width: 1200,
        height: 800,
        minimized: false,
    };
    let cfg = WidgetConfig::default();
    let anchor = default_anchor_rect_logical(cfg.scale, cfg.compact_bar_visible);
    let anchor_phys = scale_anchor_to_phys(&anchor, 1.0);
    let docked = compute_host_docked_bounds(host, &cfg, 1.0, None);
    // 窗口完整尺寸不被压扁，且人物可见区域 0px 精准贴合宿主右下角（透明区允许探出宿主外缘）
    assert_eq!((docked.width, docked.height), (454, 892));
    assert_eq!(
        docked.x + anchor_phys.x + anchor_phys.width,
        host.x + host.width
    );
    assert_eq!(
        docked.y + anchor_phys.y + anchor_phys.height,
        host.y + host.height
    );
    assert!(docked.x + docked.width > host.x + host.width);
    assert!(docked.y + docked.height > host.y + host.height);

    // 贴左侧 0px 且保留自由高度偏移
    let mut left_cfg = cfg.clone();
    left_cfg.dock_side = "left".into();
    left_cfg.offset_y = 200;
    let docked_left = compute_host_docked_bounds(host, &left_cfg, 1.0, Some(&anchor));
    assert_eq!(docked_left.x + anchor_phys.x, host.x);
    assert_eq!(
        docked_left.y + anchor_phys.y + anchor_phys.height,
        host.y + host.height - 200
    );

    // 人物贴顶边与四边 24px 吸附验证
    let work = ScreenRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let (clamped_x, clamped_y) = clamp_window_in_bounds_by_anchor(-999, -999, work, anchor_phys);
    assert_eq!(clamped_x + anchor_phys.x, work.x);
    assert_eq!(clamped_y + anchor_phys.y, work.y);

    // 距离左上各 18px（<= 24px）应自动吸附到 0px
    let (snap_x, snap_y, side) = snap_window_in_bounds_by_anchor(
        work.x - anchor_phys.x + 18,
        work.y - anchor_phys.y + 18,
        work,
        anchor_phys,
        24,
        true,
    );
    assert_eq!(snap_x + anchor_phys.x, work.x);
    assert_eq!(snap_y + anchor_phys.y, work.y);
    assert_eq!(side, "left");

    // 贴顶时 space_top == 0 且 space_bottom > 0，前端可据此自动向人物下方翻转弹窗
    let top_rect = ScreenRect {
        x: snap_x,
        y: snap_y,
        width: 454,
        height: 892,
    };
    let metrics = compute_placement_metrics(top_rect, work, &anchor, 1.0);
    assert_eq!(metrics.space_top, 0.0);
    assert!(metrics.space_bottom > 500.0);
    assert!((metrics.anchor_center_screen_x - 105.0).abs() < 0.5);

    let rects = vec![LogicalRect {
        x: 50.0,
        y: 300.0,
        width: 210.0,
        height: 290.0,
    }];
    assert!(point_in_any_logical_rect(100.0, 400.0, &rects));
    assert!(!point_in_any_logical_rect(10.0, 10.0, &rects));
}

#[test]
fn test_ui_lang_and_backend_i18n() {
    use crate::runtime::config::{normalize_config_value, resolve_effective_ui_lang};
    use crate::runtime::i18n::{self, UiLang};

    let cfg = normalize_config_value(&serde_json::json!({
        "uiLang": "auto",
        "dialogueLang": "jp"
    }));
    assert_eq!(cfg.ui_lang, "auto");
    assert_eq!(cfg.dialogue_lang, "jp");
    assert_eq!(resolve_effective_ui_lang(&cfg, Some("zh-CN")), "zh");
    assert_eq!(resolve_effective_ui_lang(&cfg, Some("ja-JP")), "jp");
    assert_eq!(resolve_effective_ui_lang(&cfg, Some("en-US")), "en");

    let forced_en = normalize_config_value(&serde_json::json!({ "uiLang": "en" }));
    assert_eq!(resolve_effective_ui_lang(&forced_en, Some("zh-CN")), "en");

    for (code, expected) in [("zh", "zh"), ("ja-JP", "jp"), ("en-US", "en")] {
        let lang = UiLang::from_code(code);
        assert_eq!(lang.as_code(), expected);
        assert!(!i18n::settings_window_title(lang).is_empty());
        assert!(i18n::app_title_with_version(lang, "2.2.0").contains("2.2.0"));
        assert!(i18n::cdp_shortcuts_patched(lang, 2, 9222).contains("9222"));
        assert!(i18n::quota_refresh_cdp_synced(lang, "80%", "90%").contains("80%"));
    }
}

#[test]
fn official_api_pricing_rules_and_tiers() {
    // 1. 模型匹配与防误判（含 Claude 4.5 日期后缀、Antigravity 代号、占位符兜底）
    assert_eq!(
        lookup_model_pricing("gemini-4-neon-high").unwrap().canonical_id,
        "gemini-4-neon"
    );
    assert_eq!(
        lookup_model_pricing("gemini-4-hydrogen-tiered-high")
            .unwrap()
            .canonical_id,
        "gemini-4-hydrogen"
    );
    assert_eq!(
        lookup_model_pricing("claude-opus-5-5-medium")
            .unwrap()
            .canonical_id,
        "claude-opus-5.5"
    );
    assert_eq!(
        lookup_model_pricing("claude-opus-4-5-20251101")
            .unwrap()
            .canonical_id,
        "claude-opus-4.5"
    );
    assert_eq!(
        lookup_model_pricing("gpt-5.4-mini").unwrap().canonical_id,
        "gpt-5.4-mini"
    );
    assert!(lookup_model_pricing("MODEL_PLACEHOLDER_M535").is_none());
    assert_eq!(
        resolve_pricing("antigravity", Some("MODEL_PLACEHOLDER_M535")).canonical_id,
        "gemini-4-neon"
    );
    assert_eq!(
        resolve_pricing("codex", None).canonical_id,
        "gpt-5.3-codex"
    );
    assert_eq!(
        resolve_pricing("deepseek", None).canonical_id,
        "deepseek-flash"
    );

    // 2. DeepSeek 峰谷 5 折分时判定（2026-12-28 为周一；2026-12-27 为周日）
    let peak_ms = chrono::DateTime::parse_from_rfc3339("2026-12-28T02:30:00Z")
        .unwrap()
        .timestamp_millis(); // 周一北京时间 10:30 -> 高峰
    let offpeak_weekday_ms = chrono::DateTime::parse_from_rfc3339("2026-12-28T05:00:00Z")
        .unwrap()
        .timestamp_millis(); // 周一北京时间 13:00 -> 午间空闲 5 折
    let weekend_ms = chrono::DateTime::parse_from_rfc3339("2026-12-27T02:30:00Z")
        .unwrap()
        .timestamp_millis(); // 周日全天 -> 空闲 5 折
    assert!(is_deepseek_peak_utc(peak_ms));
    assert!(!is_deepseek_peak_utc(offpeak_weekday_ms));
    assert!(!is_deepseek_peak_utc(weekend_ms));

    // deepseek-flash: 1M input + 1M cache_read + 1M output -> 高峰 0.30 + 0.006 + 1.20 = 1.506
    let ds_peak = calculate_step_cost_usd(
        "deepseek",
        Some("deepseek-flash"),
        peak_ms,
        Some(1_000_000),
        Some(1_000_000),
        None,
        Some(1_000_000),
    )
    .unwrap();
    let ds_off = calculate_step_cost_usd(
        "deepseek",
        Some("deepseek-flash"),
        offpeak_weekday_ms,
        Some(1_000_000),
        Some(1_000_000),
        None,
        Some(1_000_000),
    )
    .unwrap();
    assert!((ds_peak - 1.506).abs() < 1e-6);
    assert!((ds_off - 0.753).abs() < 1e-6);

    // 3. 超长上下文阶梯价（GPT-5.4 > 272K，Gemini 3.1 Pro > 200K）
    let gpt54_short = calculate_step_cost_usd(
        "codex",
        Some("gpt-5.4"),
        peak_ms,
        Some(200_000),
        Some(0),
        None,
        Some(100_000),
    )
    .unwrap(); // 0.2*2.5 + 0.1*15 = 2.0
    let gpt54_long = calculate_step_cost_usd(
        "codex",
        Some("gpt-5.4"),
        peak_ms,
        Some(300_000),
        Some(0),
        None,
        Some(100_000),
    )
    .unwrap(); // 0.3*5.0 + 0.1*22.5 = 3.75
    assert!((gpt54_short - 2.0).abs() < 1e-6);
    assert!((gpt54_long - 3.75).abs() < 1e-6);

    // 4. Claude 缓存写入 1.25x（Opus 5.5: input 4 / read 0.2 / write 5 / output 20）
    let claude_cost = calculate_step_cost_usd(
        "antigravity",
        Some("claude-opus-5-5-medium"),
        peak_ms,
        Some(100_000),
        Some(500_000),
        Some(200_000),
        Some(50_000),
    )
    .unwrap(); // 0.4 + 0.1 + 1.0 + 1.0 = 2.5
    assert!((claude_cost - 2.5).abs() < 1e-6);
}

#[test]
fn ledger_per_step_cost_backfill_and_adapter_model_extraction() {
    // 1. 旧账本缺失 model 时先走兜底单价，重扫带 model 后自动回填并切换真实单价
    let dir = make_temp_dir("ledger-backfill");
    let ledger_path = dir.join("usage-ledger.json");
    let ts_utc = "2026-12-28T02:00:00.000Z";
    let now_local = chrono::DateTime::parse_from_rfc3339(ts_utc)
        .unwrap()
        .with_timezone(&Local);

    // 模拟旧版无 model 的磁盘账本
    fs::write(
        &ledger_path,
        serde_json::json!({
            "schemaVersion": 3,
            "records": [{
                "id": "conv-old:1",
                "harness": "antigravity",
                "sessionId": "conv-old",
                "stepIndex": 1,
                "timestamp": ts_utc,
                "date": now_local.format("%Y-%m-%d").to_string(),
                "tokens": { "input": 1_000_000, "cache": 0, "output": 0, "total": 1_000_000 },
                "status": "DONE",
                "kind": "model-step",
                "quality": "observed"
            }]
        })
        .to_string(),
    )
    .unwrap();

    let mut ledger = UsageLedger::new(Some(ledger_path));
    // 未回填前：antigravity 兜底 Gemini 4 Neon -> $3.00
    let before = ledger.snapshot_at(now_local);
    assert!((before.total.today_cost.unwrap() - 3.0).abs() < 1e-6);

    // 重扫日志回填真实模型 gemini-4-hydrogen-tiered-high -> 变为 $1.50
    let backfilled = ledger.record_step(&StepInput {
        harness: "antigravity".into(),
        model: Some("gemini-4-hydrogen-tiered-high".into()),
        session_id: "conv-old".into(),
        step_index: 1,
        created_at: ts_utc.into(),
        status: "DONE".into(),
        input_tokens: Some(1_000_000),
        cache_read_tokens: Some(0),
        cache_write_tokens: None,
        output_tokens: Some(0),
    });
    assert!(backfilled.is_some());
    assert_eq!(
        backfilled.unwrap().model.as_deref(),
        Some("gemini-4-hydrogen-tiered-high")
    );
    let after = ledger.snapshot_at(now_local);
    assert!((after.total.today_cost.unwrap() - 1.5).abs() < 1e-6);

    // 再加一条 DeepSeek 记录，验证 total.today_cost 严格等于各端之和
    ledger.record_step(&StepInput {
        harness: "deepseek".into(),
        model: Some("deepseek-flash".into()),
        session_id: "deepseek:s1".into(),
        step_index: 0,
        created_at: ts_utc.into(),
        status: "DONE".into(),
        input_tokens: Some(1_000_000),
        cache_read_tokens: Some(0),
        cache_write_tokens: None,
        output_tokens: Some(0),
    });
    let sum_snap = ledger.snapshot_at(now_local);
    let agy_c = sum_snap.by_harness["antigravity"].today_cost.unwrap();
    let dsh_c = sum_snap.by_harness["deepseek"].today_cost.unwrap();
    assert!((agy_c - 1.5).abs() < 1e-6);
    assert!((dsh_c - 0.3).abs() < 1e-6);
    assert!((sum_snap.total.today_cost.unwrap() - (agy_c + dsh_c)).abs() < 1e-6);

    // 2. Codex 适配器提取 turn_context.model + cache_write + reasoning 防漏算
    let codex_file = dir.join("rollout-model.jsonl");
    let ctx_line = serde_json::json!({
        "type": "turn_context",
        "payload": { "model": "gpt-5.4" }
    });
    let tok_line = serde_json::json!({
        "type": "event_msg",
        "timestamp": ts_utc,
        "ordinal": 2,
        "payload": {
            "type": "token_count",
            "info": {
                "last_usage_includes_reasoning": false,
                "last_token_usage": {
                    "input_tokens": 1000,
                    "cached_input_tokens": 200,
                    "cache_write_input_tokens": 100,
                    "output_tokens": 300,
                    "reasoning_output_tokens": 50,
                    "total_tokens": 1350
                },
                "total_token_usage": { "total_tokens": 1350 }
            }
        }
    });
    fs::write(&codex_file, format!("{ctx_line}\n{tok_line}\n")).unwrap();
    let mut codex = CodexAdapter::new(dir.clone(), Some(codex_file));
    let codex_evs = codex.scan();
    assert_eq!(codex_evs.len(), 1);
    if let AdapterEvent::Step { step, .. } = &codex_evs[0] {
        assert_eq!(step.model.as_deref(), Some("gpt-5.4"));
        assert_eq!(step.input_tokens, Some(700));
        assert_eq!(step.cache_read_tokens, Some(200));
        assert_eq!(step.cache_write_tokens, Some(100));
        assert_eq!(step.output_tokens, Some(350));
    } else {
        panic!("expected codex step");
    }

    // 3. DeepSeek Harness 适配器提取 model/selection + cacheWriteTokens + time
    let dsh_dir = dir.join("dsh").join("sessions").join("ws").join("s1");
    fs::create_dir_all(&dsh_dir).unwrap();
    let dsh_file = dsh_dir.join("session.v4.jsonl.zstd");
    let dsh_payload = format!(
        "{}\n{}\n",
        serde_json::json!({ "type": "model/selection", "data": { "model": "deepseek-v4-pro" } }),
        serde_json::json!({
            "type": "assistant/message",
            "time": ts_utc,
            "data": { "usage": { "inputTokens": 400, "cacheReadTokens": 100, "cacheWriteTokens": 50, "outputTokens": 200 } }
        })
    );
    let encoded = zstd::stream::encode_all(dsh_payload.as_bytes(), 1).unwrap();
    fs::write(&dsh_file, encoded).unwrap();
    let mut dsh = DeepSeekAdapter::new(dir.join("dsh"), Some(dsh_file));
    let dsh_evs = dsh.scan();
    assert_eq!(dsh_evs.len(), 1);
    if let AdapterEvent::Step { step, .. } = &dsh_evs[0] {
        assert_eq!(step.model.as_deref(), Some("deepseek-v4-pro"));
        assert_eq!(step.cache_write_tokens, Some(50));
        assert_eq!(step.created_at, ts_utc);
    } else {
        panic!("expected dsh step");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn red_team_regression_fixes_for_codex_pricing_backfill_and_cache_write() {
    use crate::runtime::adapters::antigravity::AntigravityAdapter;

    // 1. P0-1: 真实 Codex 语义（last_usage_includes_reasoning: false 但 in+out==total 时绝不重复累加 reasoning）
    let dir = make_temp_dir("redteam-fixes");
    let ts_utc = "2026-12-28T02:00:00.000Z";
    let ts_old_mtime = "2026-12-14T13:32:41.395Z";
    let codex_file = dir.join("rollout-real-reasoning.jsonl");
    let lines = format!(
        "{}\n{}\n",
        serde_json::json!({ "type": "turn_context", "payload": { "model": "gpt-5.3-codex" } }),
        serde_json::json!({
            "type": "event_msg",
            "timestamp": ts_utc,
            "ordinal": 10,
            "payload": {
                "type": "token_count",
                "info": {
                    "last_usage_includes_reasoning": false,
                    "last_token_usage": {
                        "input_tokens": 19318,
                        "cached_input_tokens": 4608,
                        "cache_write_input_tokens": 0,
                        "output_tokens": 556,
                        "reasoning_output_tokens": 281,
                        "total_tokens": 19874
                    },
                    "total_token_usage": { "total_tokens": 19874 }
                }
            }
        })
    );
    fs::write(&codex_file, lines).unwrap();
    let mut codex = CodexAdapter::new(dir.clone(), Some(codex_file));
    let evs = codex.scan();
    assert_eq!(evs.len(), 1);
    if let AdapterEvent::Step { step, .. } = &evs[0] {
        assert_eq!(step.output_tokens, Some(556));
        assert_eq!(step.input_tokens, Some(14710));
        assert_eq!(step.cache_read_tokens, Some(4608));
    } else {
        panic!("expected codex step");
    }

    // 2. P1-2: 补全模型与对抗性误匹配拦截
    assert_eq!(lookup_model_pricing("gemini-4-argon-high").unwrap().canonical_id, "gemini-4-argon");
    assert_eq!(lookup_model_pricing("gemini-2.0-flash").unwrap().canonical_id, "gemini-2.0-flash");
    assert_eq!(lookup_model_pricing("gpt-5-nano").unwrap().canonical_id, "gpt-5-nano");
    assert_eq!(lookup_model_pricing("gpt-5.4-pro").unwrap().canonical_id, "gpt-5.4-pro");
    assert_eq!(lookup_model_pricing("gpt-5.2-pro").unwrap().canonical_id, "gpt-5.2-pro");
    assert_eq!(lookup_model_pricing("gpt-5-pro").unwrap().canonical_id, "gpt-5-pro");
    assert_eq!(lookup_model_pricing("gpt-4o").unwrap().canonical_id, "gpt-4o");
    assert_eq!(lookup_model_pricing("gpt-4o-mini").unwrap().canonical_id, "gpt-4o-mini");
    assert_eq!(lookup_model_pricing("o3-mini").unwrap().canonical_id, "o3-mini");
    assert_eq!(lookup_model_pricing("o3-pro").unwrap().canonical_id, "o3-pro");
    assert_eq!(lookup_model_pricing("o3-2025-04-16").unwrap().canonical_id, "o3");
    assert_eq!(lookup_model_pricing("o1").unwrap().canonical_id, "o1");
    assert_eq!(lookup_model_pricing("claude-opus-4-1").unwrap().canonical_id, "claude-opus-4");
    assert_eq!(lookup_model_pricing("claude-3-opus-20240229").unwrap().canonical_id, "claude-opus-4");
    assert_eq!(lookup_model_pricing("claude-3-haiku-20240307").unwrap().canonical_id, "claude-3-haiku");
    assert_eq!(lookup_model_pricing("claude-3-5-haiku-5-5").unwrap().canonical_id, "claude-3.5-haiku");
    assert!(lookup_model_pricing("my-custom-carbon-model").is_none());
    assert!(lookup_model_pricing("deepseek-r1-distill-qwen-32b").is_none());

    // 3. P1-1 & P1-4 & P3-1 回归
    let mut ledger = UsageLedger::new(None);
    let now_local = chrono::DateTime::parse_from_rfc3339(ts_utc)
        .unwrap()
        .with_timezone(&Local);

    ledger.record_step(&StepInput {
        harness: "codex".into(),
        model: None,
        session_id: "codex:cw".into(),
        step_index: 1,
        created_at: ts_utc.into(),
        status: "DONE".into(),
        input_tokens: Some(8000),
        cache_read_tokens: Some(2000),
        cache_write_tokens: None,
        output_tokens: Some(500),
    });
    let merged = ledger
        .record_step(&StepInput {
            harness: "codex".into(),
            model: Some("gpt-5.4".into()),
            session_id: "codex:cw".into(),
            step_index: 1,
            created_at: ts_utc.into(),
            status: "DONE".into(),
            input_tokens: Some(5000),
            cache_read_tokens: Some(2000),
            cache_write_tokens: Some(3000),
            output_tokens: Some(500),
        })
        .unwrap();
    assert_eq!(merged.tokens.input, Some(5000));
    assert_eq!(merged.tokens.cache_write, Some(3000));
    assert_eq!(merged.tokens.total, Some(10500));

    let snap1 = ledger.snapshot_at(now_local);
    let ct = &snap1.by_harness["codex"].today_tokens;
    assert_eq!(ct.prompt, Some(8000));
    assert_eq!(ct.cache, Some(2000));
    assert_eq!(ct.output, Some(500));
    assert_eq!(ct.total, Some(10500));
    assert!((snap1.by_harness["codex"].today_cache_hit_rate.unwrap() - 20.0).abs() < 0.01);

    ledger.record_step(&StepInput {
        harness: "codex".into(),
        model: Some("gpt-5.4".into()),
        session_id: "codex:cw".into(),
        step_index: 2,
        created_at: ts_utc.into(),
        status: "DONE".into(),
        input_tokens: None,
        cache_read_tokens: None,
        cache_write_tokens: Some(1000),
        output_tokens: None,
    });
    let snap2 = ledger.snapshot_at(now_local);
    assert_eq!(snap2.by_harness["codex"].today_tokens.prompt, Some(9000));
    assert_eq!(snap2.by_harness["codex"].today_tokens.total, Some(11500));

    ledger.record_step(&StepInput {
        harness: "deepseek".into(),
        model: None,
        session_id: "deepseek:ts".into(),
        step_index: 0,
        created_at: ts_old_mtime.into(),
        status: "DONE".into(),
        input_tokens: Some(100),
        cache_read_tokens: Some(0),
        cache_write_tokens: None,
        output_tokens: Some(50),
    });
    let fixed_ts = ledger
        .record_step(&StepInput {
            harness: "deepseek".into(),
            model: Some("deepseek-flash".into()),
            session_id: "deepseek:ts".into(),
            step_index: 0,
            created_at: ts_utc.into(),
            status: "DONE".into(),
            input_tokens: Some(100),
            cache_read_tokens: Some(0),
            cache_write_tokens: None,
            output_tokens: Some(50),
        })
        .unwrap();
    assert_eq!(fixed_ts.timestamp, ts_utc);

    ledger.record_step(&StepInput {
        harness: "antigravity".into(),
        model: Some("MODEL_PLACEHOLDER_M535".into()),
        session_id: "agy-ph".into(),
        step_index: 1,
        created_at: ts_utc.into(),
        status: "DONE".into(),
        input_tokens: Some(100),
        cache_read_tokens: Some(0),
        cache_write_tokens: None,
        output_tokens: Some(50),
    });
    let replaced = ledger
        .record_step(&StepInput {
            harness: "antigravity".into(),
            model: Some("gemini-4-hydrogen-tiered-high".into()),
            session_id: "agy-ph".into(),
            step_index: 1,
            created_at: ts_utc.into(),
            status: "DONE".into(),
            input_tokens: Some(100),
            cache_read_tokens: Some(0),
            cache_write_tokens: None,
            output_tokens: Some(50),
        })
        .unwrap();
    assert_eq!(replaced.model.as_deref(), Some("gemini-4-hydrogen-tiered-high"));

    let cn_model = "模型".repeat(30);
    let cn_rec = ledger
        .record_step(&StepInput {
            harness: "antigravity".into(),
            model: Some(cn_model.clone()),
            session_id: "agy-cn".into(),
            step_index: 1,
            created_at: ts_utc.into(),
            status: "DONE".into(),
            input_tokens: Some(10),
            cache_read_tokens: Some(0),
            cache_write_tokens: None,
            output_tokens: Some(10),
        })
        .unwrap();
    assert_eq!(cn_rec.model.as_deref(), Some(cn_model.as_str()));

    // 4. P1-3: Antigravity 定向回填旧会话（含路径穿越防御）
    let agy_root = dir.join("agy");
    let old_log = agy_root
        .join("brain")
        .join("sess-very-old")
        .join(".system_generated")
        .join("logs")
        .join("transcript_full.jsonl");
    fs::create_dir_all(old_log.parent().unwrap()).unwrap();
    fs::write(
        &old_log,
        format!(
            "{}\n",
            serde_json::json!({
                "step_index": 3,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "created_at": ts_utc,
                "model": "gemini-4-argon-high",
                "input_tokens": 500,
                "cache_read_tokens": 1000,
                "output_tokens": 200
            })
        ),
    )
    .unwrap();
    let mut agy = AntigravityAdapter::new(agy_root, None);
    assert!(agy.needs_backfill());
    let bf_evs = agy.scan_missing_sessions_once(&["sess-very-old".to_string(), "../evil".to_string()]);
    assert!(!agy.needs_backfill());
    assert_eq!(bf_evs.len(), 1);
    if let AdapterEvent::Step { step, historical } = &bf_evs[0] {
        assert!(*historical);
        assert_eq!(step.model.as_deref(), Some("gemini-4-argon-high"));
    } else {
        panic!("expected backfilled agy step");
    }

    let _ = fs::remove_dir_all(&dir);
}
