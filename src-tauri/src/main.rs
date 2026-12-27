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
    get_window_rect_win32, is_window_visible_win32, probe_harnesses, run_watch_harnesses,
    set_click_through_win32, write_app_lock,
};
use serde_json::Value;
use std::path::PathBuf;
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
fn get_snapshot(core: State<'_, AppCore>) -> Value {
    core.build_snapshot()
}

#[tauri::command]
fn update_config(app: AppHandle, core: State<'_, AppCore>, partial: Value) -> Value {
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
    thread::spawn(move || core_c.tick_quota(&app_c));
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
    let spec = st.dialogue.get_character_spec(char_id);
    let lang = resolve_effective_dialogue_lang(&st.config, None);
    let running = st.probe.running.clone();
    match st
        .easter_egg
        .maybe_pick_manual_line(&running, theme.has_theme_conflict, &spec, lang)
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

/// 30ms 全局光标轮询：同步完成「动态交互矩形自动穿透切换」与「Spine 眼神追踪坐标按需推送」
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

    thread::spawn(move || {
        let mut last_cursor_emit = Instant::now() - Duration::from_secs(1);
        let mut last_emitted_rel: Option<(f64, f64)> = None;
        let mut last_hit_key: Option<HitCheckKey> = None;

        loop {
            thread::sleep(Duration::from_millis(32));
            let Some(win) = app.get_webview_window("widget") else {
                continue;
            };
            #[cfg(windows)]
            let hwnd = match win.hwnd() {
                Ok(h) => h.0 as isize,
                Err(_) => continue,
            };
            #[cfg(windows)]
            if !is_window_visible_win32(hwnd) {
                continue;
            }
            let Some((cx, cy)) = get_cursor_screen_pos() else {
                continue;
            };
            #[cfg(windows)]
            let Some(win_rect) = get_window_rect_win32(hwnd) else {
                continue;
            };
            #[cfg(not(windows))]
            let win_rect = runtime::watcher::ScreenRect {
                x: 0,
                y: 0,
                width: 324,
                height: 620,
            };

            let dpi = win.scale_factor().unwrap_or(1.0);
            let dpi_key = (dpi * 100.0).round() as i32;
            let rel_x = (cx - win_rect.x) as f64 / dpi;
            let rel_y = (cy - win_rect.y) as f64 / dpi;

            let (should_ignore, should_emit_cursor, need_update_ignore) = {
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
                (ignore, emit_eye, changed)
            };

            if need_update_ignore {
                #[cfg(windows)]
                set_click_through_win32(hwnd, should_ignore);
                #[cfg(not(windows))]
                let _ = win.set_ignore_cursor_events(should_ignore);
            }
            if should_emit_cursor {
                last_cursor_emit = Instant::now();
                last_emitted_rel = Some((rel_x, rel_y));
                let _ = win.emit(
                    "shittim-widget:cursor",
                    serde_json::json!({ "x": rel_x, "y": rel_y }),
                );
            }
        }
    });
}

/// 同进程 Win32 三端进程/前台窗口监控线程（零子进程管道序列化，600ms 轮询）
fn spawn_harness_monitor(app: AppHandle, core: AppCore) {
    thread::spawn(move || loop {
        let snap = probe_harnesses();
        let (changed, fg_changed) = {
            let mut st = core.inner.lock().unwrap();
            if st.quitting {
                break;
            }
            let raw_changed = snap != st.probe;
            if raw_changed {
                let had_agy = st.probe.running.iter().any(|h| h == "antigravity");
                let has_agy = snap.running.iter().any(|h| h == "antigravity");
                if !had_agy && has_agy {
                    st.cached_agy_exe_checked_at = None;
                }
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
            // 同时处理状态机瞬态超时恢复
            let sm_expired = st.sm.poll_expiry();
            (raw_changed || sm_expired, debounced_changed)
        };

        if changed || fg_changed {
            core.sync_window_placement(&app);
            core.evaluate_multi_harness_reactions(&app);
            core.publish_snapshot(&app);
        }

        thread::sleep(Duration::from_millis(600));
    });
}

/// 三端日志增量扫描 + 本机 CDP 定时刷新 + 后台静默更新检查
fn spawn_data_and_quota_loop(app: AppHandle, core: AppCore) {
    // 1. 立即执行一次首轮扫描与 CDP 采样
    let core_init = core.clone();
    let app_init = app.clone();
    thread::spawn(move || {
        core_init.scan_all_adapters(&app_init);
        core_init.tick_quota(&app_init);
    });

    // 2. 持续扫描循环
    thread::spawn(move || {
        let mut last_log_scan = Instant::now();
        let mut last_cdp_tick = Instant::now();
        let mut did_startup_update_check = false;
        let started_at = Instant::now();

        loop {
            thread::sleep(Duration::from_millis(400));
            if core.inner.lock().unwrap().quitting {
                break;
            }

            if last_log_scan.elapsed() >= Duration::from_millis(2500) {
                last_log_scan = Instant::now();
                core.scan_all_adapters(&app);
            }

            let step_refresh_ready = {
                let mut st = core.inner.lock().unwrap();
                if let Some(due) = st.step_refresh_due_at {
                    if Instant::now() >= due {
                        st.step_refresh_due_at = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };

            if step_refresh_ready || last_cdp_tick.elapsed() >= Duration::from_secs(30) {
                last_cdp_tick = Instant::now();
                core.tick_quota(&app);
            }

            // 启动 12 秒后静默检查一次更新（遵循节流间隔）
            if !did_startup_update_check && started_at.elapsed() >= Duration::from_secs(12) {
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

/// 文件系统热监听（自身 config.json、三端主题配置含 cordis.patch.yml、外部 expressions 目录）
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
        let init_expr_base = core.inner.lock().unwrap().expressions_base_dir.clone();
        if init_expr_base.exists() {
            let _ = watcher.watch(&init_expr_base, RecursiveMode::Recursive);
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
            let mut hit_expr = false;
            let expr_base = core.inner.lock().unwrap().expressions_base_dir.clone();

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
                } else if path.starts_with(&expr_base) {
                    hit_expr = true;
                }
            }

            if !hit_config && !hit_theme && !hit_expr {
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
            if hit_expr {
                core.reload_expression_packs();
                core.publish_snapshot(&app);
            } else if hit_theme {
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

    app.run(|_app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            clear_app_lock();
        }
    });
}
