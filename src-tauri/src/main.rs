#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_state;
mod http_server;
mod menus;
mod runtime;
#[cfg(test)]
mod tests;

use app_state::{
    clamp_rect_to_work_area_with_anchor, compute_window_dims_logical, default_anchor_rect_logical,
    point_in_any_logical_rect_with_margin, scale_anchor_to_phys, AppCore, LogicalRect,
    SnapshotPayload, WEBVIEW2_BROWSER_ARGS,
};
use clap::Parser;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use rand::RngCore;
use runtime::config::{
    read_config_file, resolve_active_character, resolve_effective_dialogue_lang,
};
use runtime::paths::{
    codex_dir, dsh_dir, gemini_config_dir, resolve_runtime_resources, user_data_dir, APP_VERSION,
};
use runtime::updater::check_and_stage_update;
use runtime::watcher::{
    cleanup_old_binary, clear_app_lock, configure_autostart, get_cursor_screen_pos,
    get_dpi_scale_win32, get_window_rect_win32, is_window_visible_win32, probe_harnesses,
    run_watch_harnesses, set_click_through_win32, write_app_lock, HarnessProber,
};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

#[derive(Parser, Debug)]
#[command(name = "shittim-quota-widget", version = APP_VERSION)]
struct CliArgs {
    /// 纯 Rust 3MB 守望后台模式（不初始化 WebView2，检测到勾选 Harness 后拉起本程序）
    #[arg(long)]
    watch_harnesses: bool,

    /// 守望轮询间隔秒数
    #[arg(long, default_value_t = 2)]
    interval_secs: u64,

    /// 便携版原地更新后清理旧版 .exe.old
    #[arg(long)]
    cleanup_old: Option<PathBuf>,

    /// 标记由守望进程拉起
    #[arg(long)]
    from_watcher: bool,

    /// 单次输出三端运行状态 JSON 并退出
    #[arg(long)]
    probe_harnesses: bool,

    /// 配置 Windows 开机随三端自启
    #[arg(long)]
    autostart: Option<bool>,
}

fn generate_asset_token() -> String {
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

// ==================== Tauri Frontend Commands ====================

#[tauri::command]
fn get_snapshot(core: State<'_, AppCore>) -> SnapshotPayload {
    core.build_snapshot()
}

#[tauri::command]
fn update_config(app: AppHandle, core: State<'_, AppCore>, partial: Value) -> SnapshotPayload {
    core.apply_config_update(&app, &partial, true)
}

#[tauri::command]
fn pointer_event(app: AppHandle, core: State<'_, AppCore>, payload: Value) -> Value {
    let action = payload.get("action").and_then(|v| v.as_str()).unwrap_or("");
    core.handle_pointer(&app, action)
}

#[tauri::command]
fn refresh_quota(app: AppHandle, core: State<'_, AppCore>) -> Value {
    let res = core.manual_refresh_quota(&app);
    serde_json::to_value(res).unwrap_or_else(|_| serde_json::json!({ "ok": false }))
}

#[tauri::command]
fn refresh_logs(app: AppHandle, core: State<'_, AppCore>) -> Value {
    let (agy, codex, dsh) = core.scan_all_adapters(&app);
    let core_c = core.inner().clone();
    let app_c = app.clone();
    thread::spawn(move || core_c.tick_quota(&app_c, true));
    serde_json::json!({
        "ok": true,
        "files": agy + codex + dsh,
        "message": format!("已同步三端日志（AGY {agy} / Codex {codex} / DSH {dsh}）")
    })
}

#[tauri::command]
fn pick_easter_egg(core: State<'_, AppCore>) -> Value {
    let mut st = core.inner.lock().unwrap();
    let theme = core.compute_theme_locked(&mut st);
    let char_id = resolve_active_character(&st.config, theme.is_night);
    let lang = resolve_effective_dialogue_lang(&st.config, None);
    let running = st.probe.running.clone();
    let empty_fallback = Value::Null;
    let inner = &mut *st;
    let spec_ref = inner
        .dialogue
        .get_character_spec_ref(char_id)
        .unwrap_or(&empty_fallback);
    match inner
        .easter_egg
        .maybe_pick_manual_line(&running, theme.has_theme_conflict, spec_ref, lang)
    {
        Some(egg) => serde_json::to_value(egg).unwrap_or(Value::Null),
        None => Value::Null,
    }
}

#[tauri::command]
fn update_hit_rects(
    app: AppHandle,
    core: State<'_, AppCore>,
    rects: Vec<LogicalRect>,
    anchor: Option<LogicalRect>,
) {
    core.update_hit_and_anchor(&app, rects, anchor);
}

#[tauri::command]
fn send_command(app: AppHandle, core: State<'_, AppCore>, command: String, _arg: Option<Value>) {
    match command.as_str() {
        "context-menu" => menus::show_widget_context_menu(&app, &core),
        "open-settings" => menus::open_settings_window(&app, &core),
        "relaunch-update" => menus::handle_menu_action(&app, &core, "relaunch_update"),
        "dock-left" => core.dock_widget(&app, "left"),
        "dock-right" => core.dock_widget(&app, "right"),
        "reset" => core.reset_widget_position(&app),
        _ => {}
    }
}

// ==================== 后台原生守护线程 ====================

/// 32ms 全局光标轮询：直接进程内 GetDpiForWindow（消除 31Hz 跨线程 UI 泵同步）、原子纪元无锁快路径、隐藏态 Condvar(500ms) 低频挂起
fn spawn_hit_and_cursor_tracker(app: AppHandle, core: AppCore) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct HitCheckKey {
        cx: i32,
        cy: i32,
        win_rect: runtime::watcher::ScreenRect,
        dpi_key: i32,
        hit_rects_version: u64,
        drag_active: bool,
        context_menu_open: bool,
        click_through: bool,
        last_ignore_cursor: Option<bool>,
    }

    #[derive(Clone, Copy, Serialize)]
    struct CursorEvent {
        x: f64,
        y: f64,
    }

    thread::spawn(move || {
        let mut last_cursor_emit = Instant::now() - Duration::from_secs(1);
        let mut last_emitted_rel: Option<(f64, f64)> = None;
        let mut last_hit_key: Option<HitCheckKey> = None;
        let mut last_fast_state: Option<(i32, i32, runtime::watcher::ScreenRect, i32, u64)> = None;
        let mut last_cursor_pos: Option<(i32, i32)> = None;
        let mut cursor_moved_at = Instant::now();
        let mut cached_win: Option<tauri::WebviewWindow> = None;
        #[cfg(windows)]
        let mut cached_hwnd: isize = 0;

        let sleep_with_wake = |dur: Duration| {
            let (lock, cv) = &*core.hit_wake;
            if let Ok(guard) = lock.lock() {
                let _ = cv.wait_timeout(guard, dur);
            } else {
                thread::sleep(dur);
            }
        };

        loop {
            if cached_win.is_none() {
                cached_win = app.get_webview_window("widget");
                #[cfg(windows)]
                if let Some(ref w) = cached_win {
                    cached_hwnd = w.hwnd().map(|h| h.0 as isize).unwrap_or(0);
                }
            }
            let Some(ref win) = cached_win else {
                if core.inner.lock().unwrap().quitting {
                    break;
                }
                sleep_with_wake(Duration::from_millis(250));
                continue;
            };
            #[cfg(windows)]
            if cached_hwnd == 0 {
                cached_win = None;
                sleep_with_wake(Duration::from_millis(250));
                continue;
            }

            #[cfg(windows)]
            if !is_window_visible_win32(cached_hwnd) {
                if core.inner.lock().unwrap().quitting {
                    break;
                }
                // 隐藏态严禁无限期挂起，使用 500ms Condvar 兜底，显窗通知瞬间零延迟唤醒
                sleep_with_wake(Duration::from_millis(500));
                continue;
            }

            let Some((cx, cy)) = get_cursor_screen_pos() else {
                sleep_with_wake(Duration::from_millis(64));
                continue;
            };
            if last_cursor_pos != Some((cx, cy)) {
                last_cursor_pos = Some((cx, cy));
                cursor_moved_at = Instant::now();
            }

            #[cfg(windows)]
            let Some(win_rect) = get_window_rect_win32(cached_hwnd) else {
                cached_win = None;
                cached_hwnd = 0;
                sleep_with_wake(Duration::from_millis(120));
                continue;
            };
            #[cfg(not(windows))]
            let win_rect = runtime::watcher::ScreenRect {
                x: 0,
                y: 0,
                width: 324,
                height: 620,
            };

            #[cfg(windows)]
            let dpi = get_dpi_scale_win32(cached_hwnd);
            #[cfg(not(windows))]
            let dpi = win.scale_factor().unwrap_or(1.0);
            let dpi_key = (dpi * 100.0).round() as i32;
            let epoch = core.hit_state_epoch.load(Ordering::Acquire);
            let fast_tuple = (cx, cy, win_rect, dpi_key, epoch);

            // 无锁快路径：鼠标、窗口、DPI 与交互状态纪元均未变化时零 Mutex 争用
            if last_fast_state == Some(fast_tuple) {
                let far_from_win = cx < win_rect.x - 160
                    || cx > win_rect.x + win_rect.width + 160
                    || cy < win_rect.y - 160
                    || cy > win_rect.y + win_rect.height + 160;
                let sleep_ms = if far_from_win && cursor_moved_at.elapsed() >= Duration::from_secs(2)
                {
                    64
                } else {
                    32
                };
                sleep_with_wake(Duration::from_millis(sleep_ms));
                continue;
            }

            let rel_x = (cx - win_rect.x) as f64 / dpi;
            let rel_y = (cy - win_rect.y) as f64 / dpi;

            let (should_ignore, should_emit_cursor, need_update_ignore, low_power_idle) = {
                let mut st = core.inner.lock().unwrap();
                if st.quitting {
                    break;
                }
                let mut hit_key = HitCheckKey {
                    cx,
                    cy,
                    win_rect,
                    dpi_key,
                    hit_rects_version: st.hit_rects_version,
                    drag_active: st.drag.is_some(),
                    context_menu_open: st.context_menu_open,
                    click_through: st.config.click_through,
                    last_ignore_cursor: st.last_ignore_cursor,
                };
                let (ignore, changed) = if last_hit_key == Some(hit_key) {
                    (st.last_ignore_cursor.unwrap_or(false), false)
                } else {
                    let ig = if st.drag.is_some() || st.context_menu_open {
                        false
                    } else if st.config.click_through {
                        true
                    } else if st.hit_rects.is_empty() {
                        false
                    } else {
                        // 滞回防抖：进入交互区容差 1px，离开交互区容差 6px，防止边缘微抖反复翻转样式
                        let margin = if st.last_ignore_cursor == Some(false) {
                            6.0
                        } else {
                            1.0
                        };
                        !point_in_any_logical_rect_with_margin(rel_x, rel_y, &st.hit_rects, margin)
                    };
                    let ch = st.last_ignore_cursor != Some(ig);
                    if ch {
                        st.last_ignore_cursor = Some(ig);
                    }
                    hit_key.last_ignore_cursor = st.last_ignore_cursor;
                    last_hit_key = Some(hit_key);
                    (ig, ch)
                };

                let eye_active = st.config.eye_tracking_enabled && !st.config.reduced_motion;
                let emit_eye = if !eye_active {
                    last_emitted_rel = None;
                    false
                } else {
                    let rel_moved = last_emitted_rel
                        .map(|(lx, ly)| (rel_x - lx).abs() > 0.5 || (rel_y - ly).abs() > 0.5)
                        .unwrap_or(true);
                    rel_moved && last_cursor_emit.elapsed() >= Duration::from_millis(55)
                };
                let idle_ct = st.config.click_through
                    && !eye_active
                    && st.drag.is_none()
                    && !st.context_menu_open;
                (ignore, emit_eye, changed, idle_ct)
            };

            if need_update_ignore {
                #[cfg(windows)]
                set_click_through_win32(cached_hwnd, should_ignore);
                #[cfg(not(windows))]
                let _ = win.set_ignore_cursor_events(should_ignore);
            }
            if should_emit_cursor {
                last_cursor_emit = Instant::now();
                last_emitted_rel = Some((rel_x, rel_y));
                let _ = win.emit(
                    "shittim-widget:cursor",
                    CursorEvent { x: rel_x, y: rel_y },
                );
                // 若因 55ms 节流尚未发完最新坐标，延迟到下拍再收敛 fast_state
                last_fast_state = Some(fast_tuple);
            } else if last_emitted_rel
                .map(|(lx, ly)| (rel_x - lx).abs() <= 0.5 && (rel_y - ly).abs() <= 0.5)
                .unwrap_or(true)
            {
                last_fast_state = Some(fast_tuple);
            }

            if low_power_idle {
                sleep_with_wake(Duration::from_millis(500));
            } else {
                let far_from_win = cx < win_rect.x - 160
                    || cx > win_rect.x + win_rect.width + 160
                    || cy < win_rect.y - 160
                    || cy > win_rect.y + win_rect.height + 160;
                let sleep_ms = if far_from_win && cursor_moved_at.elapsed() >= Duration::from_secs(2)
                {
                    64
                } else {
                    32
                };
                sleep_with_wake(Duration::from_millis(sleep_ms));
            }
        }
    });
}

/// 同进程 Win32 三端进程/前台窗口监控线程（600ms 轻量前台快轨 + 3000ms 全量进程慢轨 + 职责拆分脏标记）
fn spawn_harness_monitor(app: AppHandle, core: AppCore) {
    thread::spawn(move || {
        let mut prober = HarnessProber::default();
        loop {
            let snap = prober.probe(Duration::from_secs(3));
            let (need_placement, need_reactions, need_snapshot, agy_just_started) = {
                let mut st = core.inner.lock().unwrap();
                if st.quitting {
                    break;
                }
                let running_changed = snap.running != st.probe.running;
                let raw_fg_changed = snap.foreground_harness != st.probe.foreground_harness;
                let bounds_changed = snap.foreground_bounds != st.probe.foreground_bounds;

                let had_agy = st.probe.running.iter().any(|h| h == "antigravity");
                let has_agy = snap.running.iter().any(|h| h == "antigravity");
                let agy_started = !had_agy && has_agy;
                if agy_started {
                    st.cached_agy_exe_checked_at = None;
                }
                if running_changed || raw_fg_changed || bounds_changed {
                    st.probe = snap.clone();
                }

                let mut debounced_changed = false;
                if snap.foreground_harness != st.pending_fg {
                    st.pending_fg = snap.foreground_harness.clone();
                    st.pending_fg_since = Some(Instant::now());
                }
                if let Some(since) = st.pending_fg_since {
                    if since.elapsed() >= Duration::from_millis(450)
                        && st.debounced_fg != st.pending_fg
                    {
                        st.debounced_fg = st.pending_fg.clone();
                        if let Some(ref fg) = st.debounced_fg {
                            st.last_focused_harness = Some(fg.clone());
                        }
                        debounced_changed = true;
                    }
                }
                let sm_expired = st.sm.poll_expiry();
                let is_host_mode = st.config.display_mode == "host";
                let auto_exit_pending = st.auto_exit_armed_at.is_some();

                let placement = is_host_mode && (raw_fg_changed || bounds_changed);
                let reactions = running_changed || debounced_changed || auto_exit_pending;
                let snapshot = running_changed || debounced_changed || sm_expired;
                (placement, reactions, snapshot, agy_started)
            };

            if agy_just_started {
                core.reset_cdp_backoff();
            }
            if need_placement {
                core.sync_window_placement(&app);
            }
            let published_by_egg = if need_reactions {
                core.evaluate_multi_harness_reactions(&app)
            } else {
                false
            };
            if need_snapshot && !published_by_egg {
                core.publish_snapshot(&app);
            }

            thread::sleep(Duration::from_millis(600));
        }
    });
}

/// 三端日志增量扫描（2.5s 追踪文件快扫 + 8s 固定全目录发现）+ 20s 账本批量落盘 + CDP 退避采样 + Condvar 精准截止唤醒
fn spawn_data_and_quota_loop(app: AppHandle, core: AppCore) {
    // 1. 立即执行一次首轮扫描与 CDP 采样
    let core_init = core.clone();
    let app_init = app.clone();
    thread::spawn(move || {
        core_init.scan_all_adapters_mode(&app_init, true);
        core_init.tick_quota(&app_init, false);
    });

    // 2. 精准截止时间调度循环（彻底替代 400ms 盲等轮询）
    thread::spawn(move || {
        let now0 = Instant::now();
        let mut next_log_scan = now0 + Duration::from_millis(2500);
        let mut next_full_discovery = now0 + Duration::from_secs(8);
        let mut next_cdp_tick = now0 + Duration::from_secs(30);
        let mut next_ledger_flush = now0 + Duration::from_secs(20);
        let mut did_startup_update_check = false;
        let startup_update_due = now0 + Duration::from_secs(12);

        loop {
            let now = Instant::now();
            let (quitting, step_due) = {
                let st = core.inner.lock().unwrap();
                (st.quitting, st.step_refresh_due_at)
            };
            if quitting {
                break;
            }

            let mut earliest = next_log_scan.min(next_cdp_tick).min(next_ledger_flush);
            if !did_startup_update_check {
                earliest = earliest.min(startup_update_due);
            }
            if let Some(sd) = step_due {
                earliest = earliest.min(sd);
            }

            if earliest > now {
                let wait_dur = earliest.saturating_duration_since(now);
                let (lock, cv) = &*core.data_wake;
                if let Ok(guard) = lock.lock() {
                    let _ = cv.wait_timeout(guard, wait_dur);
                } else {
                    thread::sleep(wait_dur);
                }
                continue;
            }

            let now = Instant::now();
            if now >= next_log_scan {
                let do_full = now >= next_full_discovery;
                if do_full {
                    next_full_discovery = now + Duration::from_secs(8);
                }
                next_log_scan = now + Duration::from_millis(2500);
                core.scan_all_adapters_mode(&app, do_full);
            }

            if now >= next_ledger_flush {
                next_ledger_flush = now + Duration::from_secs(20);
                core.flush_ledger_if_dirty();
            }

            let step_refresh_ready = {
                let mut st = core.inner.lock().unwrap();
                if let Some(due) = st.step_refresh_due_at {
                    if now >= due {
                        st.step_refresh_due_at = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };

            if step_refresh_ready || now >= next_cdp_tick {
                next_cdp_tick = now + Duration::from_secs(30);
                core.tick_quota(&app, step_refresh_ready);
            }

            // 启动 12 秒后静默检查一次更新（遵循节流间隔）
            if !did_startup_update_check && now >= startup_update_due {
                did_startup_update_check = true;
                let res = check_and_stage_update(
                    core.resources.is_portable,
                    false,
                    core.current_ui_lang(),
                );
                if matches!(res.status.as_str(), "updated" | "updated_shell") {
                    core.publish_snapshot(&app);
                    if let Some(win) = app.get_webview_window("widget") {
                        let _ = win.emit("shittim-widget:update-ready", res);
                    }
                }
            }
        }
    });
}

/// 文件系统热监听（自身 config.json 与三端主题配置含 cordis.patch.yml）
fn spawn_file_watchers(app: AppHandle, core: AppCore) {
    thread::spawn(move || {
        let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
        let Ok(mut watcher) = RecommendedWatcher::new(tx, notify::Config::default()) else {
            return;
        };

        let dsh_desktop_dir = dsh_dir().join("profiles").join("desktop");
        // 配置目录仅需非递归监听，彻底屏蔽 Antigravity Cache / Codex & DSH 会话日志引发的内核通知风暴
        let non_recursive_dirs = vec![
            core.user_data_dir.clone(),
            core.user_data_dir
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| core.user_data_dir.clone()),
            gemini_config_dir(),
            codex_dir(),
            dsh_dir(),
            dsh_desktop_dir.clone(),
        ];

        let mut dsh_desktop_watched = false;
        for dir in non_recursive_dirs {
            if dir.exists()
                && watcher.watch(&dir, RecursiveMode::NonRecursive).is_ok()
                && dir == dsh_desktop_dir
            {
                dsh_desktop_watched = true;
            }
        }

        let mut last_trigger = Instant::now() - Duration::from_secs(10);
        while let Ok(res) = rx.recv() {
            if core.inner.lock().unwrap().quitting {
                break;
            }
            let Ok(event) = res else { continue };
            if !dsh_desktop_watched
                && dsh_desktop_dir.exists()
                && watcher
                    .watch(&dsh_desktop_dir, RecursiveMode::NonRecursive)
                    .is_ok()
            {
                dsh_desktop_watched = true;
            }
            if last_trigger.elapsed() < Duration::from_millis(120) {
                continue;
            }
            let mut hit_config = false;
            let mut hit_theme = false;

            for path in &event.paths {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if *path == core.config_path {
                    hit_config = true;
                } else if matches!(
                    name.as_str(),
                    "shittim-config.json"
                        | "config.json"
                        | "config.toml"
                        | "skin-center-active.json"
                        | "cordis.patch.yml"
                ) {
                    hit_theme = true;
                }
            }

            if !hit_config && !hit_theme {
                continue;
            }
            last_trigger = Instant::now();

            if hit_config {
                let next = read_config_file(&core.config_path);
                let serialized = serde_json::to_string(&next).unwrap_or_default();
                let diff = core.inner.lock().unwrap().last_config_json != serialized;
                if diff {
                    if let Ok(val) = serde_json::to_value(&next) {
                        let _ = core.apply_config_update(&app, &val, false);
                    }
                }
            }
            if hit_theme {
                core.evaluate_multi_harness_reactions(&app);
                core.publish_snapshot(&app);
            }
        }
    });
}

fn main() {
    let cli = CliArgs::parse();

    // 1. 便携版原地更新清理 .exe.old（启动前静默执行）
    if let Some(ref old_exe) = cli.cleanup_old {
        cleanup_old_binary(old_exe);
    }

    // 2. 纯 Rust 3MB 极轻守望模式（完全不初始化 Tauri / WebView2）
    if cli.watch_harnesses {
        let _ = run_watch_harnesses(cli.interval_secs);
        return;
    }

    if cli.probe_harnesses {
        let snap = probe_harnesses();
        println!(
            "{}",
            serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string())
        );
        return;
    }

    if let Some(enable) = cli.autostart {
        if let Ok(st) = configure_autostart(Some(enable)) {
            println!(
                "{}",
                serde_json::to_string(&st).unwrap_or_else(|_| "{}".to_string())
            );
        }
        return;
    }

    // 3. 启动 Tauri v2 透明桌面挂件 GUI
    let user_dir = user_data_dir().expect("无法获取挂件配置目录");
    let token = generate_asset_token();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(core) = app.try_state::<AppCore>() {
                core.recall_widget_window(app);
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            update_config,
            pointer_event,
            refresh_quota,
            refresh_logs,
            pick_easter_egg,
            update_hit_rects,
            send_command,
        ])
        .on_menu_event(|app, event| {
            if let Some(core) = app.try_state::<AppCore>() {
                menus::handle_menu_action(app, &core, event.id().as_ref());
            }
        })
        .setup(move |app| {
            write_app_lock();
            let res_dir = app.path().resource_dir().ok();
            let resources = resolve_runtime_resources(res_dir.as_deref());
            let core = AppCore::new(user_dir.clone(), resources, token.clone());

            let port = http_server::start_local_http_server(core.clone(), app.handle().clone())?;
            app.manage(core.clone());

            // 创建透明无边框、免任务栏、防闪烁主窗
            let cfg = core.inner.lock().unwrap().config.clone();
            let (lw, lh) = compute_window_dims_logical(cfg.scale);
            let init_anchor = default_anchor_rect_logical(cfg.scale, cfg.compact_bar_visible);
            let (init_rect, _) = clamp_rect_to_work_area_with_anchor(
                cfg.desktop_x,
                cfg.desktop_y,
                lw,
                lh,
                scale_anchor_to_phys(&init_anchor, 1.0),
            );
            let widget_url: tauri::Url = format!("http://127.0.0.1:{port}/?t={}", core.asset_token)
                .parse()
                .expect("合法回环 URL");

            let widget_win =
                WebviewWindowBuilder::new(app, "widget", WebviewUrl::External(widget_url))
                    .title("SHITTIM CHEST // 额度挂件")
                    .additional_browser_args(WEBVIEW2_BROWSER_ARGS)
                    .inner_size(lw as f64, lh as f64)
                    .position(init_rect.x as f64, init_rect.y as f64)
                    .transparent(true)
                    .decorations(false)
                    .shadow(false)
                    .resizable(false)
                    .skip_taskbar(true)
                    .always_on_top(cfg.always_on_top)
                    .visible(false)
                    .build()?;

            // 窗口首次显示前一次性确立 WS_EX_LAYERED，后续只翻转 WS_EX_TRANSPARENT 单个 bit 杜绝 DWM 闪烁
            #[cfg(windows)]
            if let Ok(h) = widget_win.hwnd() {
                set_click_through_win32(h.0 as isize, cfg.click_through);
            }

            let _ = menus::setup_system_tray(app.handle(), core.clone());
            menus::register_global_shortcuts(app.handle(), &core);

            // 启动 4 个轻量后台线程
            spawn_hit_and_cursor_tracker(app.handle().clone(), core.clone());
            spawn_harness_monitor(app.handle().clone(), core.clone());
            spawn_data_and_quota_loop(app.handle().clone(), core.clone());
            spawn_file_watchers(app.handle().clone(), core.clone());

            // 首次定位
            core.sync_window_placement(app.handle());
            Ok(())
        });

    let app = builder
        .build(tauri::generate_context!())
        .expect("构建 Tauri 应用失败");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(core) = app_handle.try_state::<AppCore>() {
                core.mark_quitting_and_flush();
            }
            clear_app_lock();
        }
    });
}
