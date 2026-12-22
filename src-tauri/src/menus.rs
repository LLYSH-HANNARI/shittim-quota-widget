//! 系统托盘、Windows 原生右键菜单、独立控制面板子窗与全局快捷键

use crate::app_state::AppCore;
use crate::runtime::config::resolve_system_dialogue_lang;
use crate::runtime::expression_pack::ensure_expressions_scaffold;
use crate::runtime::paths::{open_folder_in_explorer, APP_VERSION};
use crate::runtime::updater::{apply_staged_update_and_relaunch, check_and_stage_update};
use crate::runtime::watcher::clear_app_lock;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub fn open_settings_window(app: &AppHandle, core: &AppCore) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    let port = core.inner.lock().unwrap().http_port;
    if port == 0 {
        return;
    }
    let url_str = format!(
        "http://127.0.0.1:{}/settings.html?t={}",
        port, core.asset_token
    );
    let Ok(url) = url_str.parse() else {
        return;
    };

    let _ = WebviewWindowBuilder::new(app, "settings", WebviewUrl::External(url))
        .title("SHITTIM QUOTA WIDGET // 控制面板")
        .inner_size(460.0, 760.0)
        .min_inner_size(380.0, 540.0)
        .resizable(true)
        .decorations(true)
        .center()
        .build();
}

pub fn setup_system_tray(app: &AppHandle, core: AppCore) -> tauri::Result<()> {
    let title = MenuItem::with_id(
        app,
        "tray_title",
        format!("什亭额度挂件 v{APP_VERSION} (Rust)"),
        false,
        None::<&str>,
    )?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let open_panel = MenuItem::with_id(app, "tray_settings", "打开控制面板", true, None::<&str>)?;
    let recall = MenuItem::with_id(app, "tray_recall", "唤回 / 显示挂件", true, None::<&str>)?;
    let refresh = MenuItem::with_id(
        app,
        "tray_refresh",
        "立即刷新三端用量与额度",
        true,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let check_upd = MenuItem::with_id(
        app,
        "tray_update",
        "检查 GitHub Release 更新",
        true,
        None::<&str>,
    )?;
    let open_expr = MenuItem::with_id(
        app,
        "tray_open_expr",
        "打开表情差分目录",
        true,
        None::<&str>,
    )?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "tray_quit", "退出挂件", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &title,
            &sep1,
            &open_panel,
            &recall,
            &refresh,
            &sep2,
            &check_upd,
            &open_expr,
            &sep3,
            &quit,
        ],
    )?;

    let icon_path = core.resources.assets_dir.join("logo.png");
    let mut builder = TrayIconBuilder::with_id("shittim-tray")
        .menu(&menu)
        .tooltip(format!("什亭额度挂件 v{APP_VERSION}"))
        .show_menu_on_left_click(false);

    if let Ok(img) = Image::from_path(&icon_path) {
        builder = builder.icon(img);
    } else if let Some(default_icon) = app.default_window_icon() {
        builder = builder.icon(default_icon.clone());
    }

    let core_click = core.clone();
    let core_menu = core.clone();
    builder
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
            | TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                    open_settings_window(tray.app_handle(), &core_click);
                }
            }
        })
        .on_menu_event(move |app, event| {
            handle_menu_action(app, &core_menu, event.id().as_ref());
        })
        .build(app)?;

    Ok(())
}

pub fn show_widget_context_menu(app: &AppHandle, core: &AppCore) {
    let Some(win) = app.get_webview_window("widget") else {
        return;
    };
    let cfg = core.inner.lock().unwrap().config.clone();
    let sys_lang_label = match resolve_system_dialogue_lang(None) {
        "zh" => "中文",
        "jp" => "日本語",
        _ => "English",
    };

    let build_res: tauri::Result<Menu<tauri::Wry>> = (|| {
        let header = MenuItem::with_id(app, "ctx_hdr", "什亭额度挂件 · 快捷菜单", false, None::<&str>)?;
        let sep1 = PredefinedMenuItem::separator(app)?;
        let open_panel = MenuItem::with_id(app, "ctx_settings", "打开独立控制面板", true, None::<&str>)?;

        // 角色与日夜样式子菜单
        let char_sub = Submenu::with_items(
            app,
            "角色与日夜样式",
            true,
            &[
                &CheckMenuItem::with_id(app, "char_auto", "自动跟随日夜（白天阿罗娜 / 夜晚普拉娜）", true, cfg.character_mode == "auto", None::<&str>)?,
                &CheckMenuItem::with_id(app, "char_arona", "始终阿罗娜 (A.R.O.N.A)", true, cfg.character_mode == "arona", None::<&str>)?,
                &CheckMenuItem::with_id(app, "char_plana", "始终普拉娜 (P.L.A.N.A)", true, cfg.character_mode == "plana", None::<&str>)?,
                &PredefinedMenuItem::separator(app)?,
                &CheckMenuItem::with_id(app, "theme_active", "主题源：跟随前台焦点 Harness（推荐）", true, cfg.theme_source_mode == "active_harness", None::<&str>)?,
                &CheckMenuItem::with_id(app, "theme_agy", "主题源：锁定跟随 Antigravity", true, cfg.theme_source_mode == "antigravity", None::<&str>)?,
                &CheckMenuItem::with_id(app, "theme_codex", "主题源：锁定跟随 Codex", true, cfg.theme_source_mode == "codex", None::<&str>)?,
                &CheckMenuItem::with_id(app, "theme_dsh", "主题源：锁定跟随 DeepSeek Harness", true, cfg.theme_source_mode == "deepseek", None::<&str>)?,
                &CheckMenuItem::with_id(app, "theme_sys", "主题源：跟随系统深浅色", true, cfg.theme_source_mode == "system", None::<&str>)?,
            ],
        )?;

        // 渲染模式子菜单
        let render_sub = Submenu::with_items(
            app,
            "渲染模式",
            true,
            &[
                &CheckMenuItem::with_id(app, "render_spine", "Spine 动态骨骼（默认）", true, cfg.render_mode == "spine", None::<&str>)?,
                &CheckMenuItem::with_id(app, "render_2d", "2D 自定义表情差分包", true, cfg.render_mode == "sprite2d", None::<&str>)?,
                &PredefinedMenuItem::separator(app)?,
                &MenuItem::with_id(app, "ctx_open_expr", "打开差分素材目录 (expressions/)", true, None::<&str>)?,
            ],
        )?;

        let host_follow = CheckMenuItem::with_id(
            app,
            "toggle_display_mode",
            "窗口跟随模式（关闭为桌面常驻）",
            true,
            cfg.display_mode == "host",
            None::<&str>,
        )?;
        let compact_bar = CheckMenuItem::with_id(
            app,
            "toggle_compact",
            "底部常驻紧凑额度条",
            true,
            cfg.compact_bar_visible,
            None::<&str>,
        )?;

        // 台词语言子菜单
        let dlg_sub = Submenu::with_items(
            app,
            "台词显示语言",
            true,
            &[
                &CheckMenuItem::with_id(app, "dlg_auto", format!("跟随系统（当前：{sys_lang_label}）"), true, cfg.dialogue_lang == "auto", None::<&str>)?,
                &CheckMenuItem::with_id(app, "dlg_zh", "中文 (ZH)", true, cfg.dialogue_lang == "zh", None::<&str>)?,
                &CheckMenuItem::with_id(app, "dlg_jp", "日本語 (JP)", true, cfg.dialogue_lang == "jp", None::<&str>)?,
                &CheckMenuItem::with_id(app, "dlg_en", "English (EN)", true, cfg.dialogue_lang == "en", None::<&str>)?,
                &PredefinedMenuItem::separator(app)?,
                &CheckMenuItem::with_id(app, "toggle_idle_chat", "空闲自动闲聊气泡", true, cfg.idle_chatter_enabled, None::<&str>)?,
            ],
        )?;

        // 语音子菜单
        let voice_sub = Submenu::with_items(
            app,
            "角色语音",
            true,
            &[
                &CheckMenuItem::with_id(app, "toggle_voice", "开启角色语音", true, cfg.voice_enabled, None::<&str>)?,
                &PredefinedMenuItem::separator(app)?,
                &CheckMenuItem::with_id(app, "voice_jp", "日语原声 (JP)", true, cfg.voice_lang != "zh", None::<&str>)?,
                &CheckMenuItem::with_id(app, "voice_zh", "中文配音 (ZH，缺省回退日语)", true, cfg.voice_lang == "zh", None::<&str>)?,
            ],
        )?;

        let click_through = CheckMenuItem::with_id(
            app,
            "toggle_click_through",
            format!("鼠标穿透（{} 恢复）", cfg.unblock_shortcut),
            true,
            cfg.click_through,
            None::<&str>,
        )?;
        let sep2 = PredefinedMenuItem::separator(app)?;
        let dock_l = MenuItem::with_id(app, "dock_left", "停靠左下角", true, None::<&str>)?;
        let dock_r = MenuItem::with_id(app, "dock_right", "停靠右下角", true, None::<&str>)?;
        let reset_pos = MenuItem::with_id(app, "reset_pos", "重置位置", true, None::<&str>)?;
        let refresh = MenuItem::with_id(app, "ctx_refresh", "刷新三端用量与额度", true, None::<&str>)?;
        let sep3 = PredefinedMenuItem::separator(app)?;
        let hide = MenuItem::with_id(app, "ctx_hide", "暂时隐藏挂件（快捷键可唤回）", true, None::<&str>)?;
        let quit = MenuItem::with_id(app, "ctx_quit", "退出挂件", true, None::<&str>)?;

        Menu::with_items(
            app,
            &[
                &header,
                &sep1,
                &open_panel,
                &char_sub,
                &render_sub,
                &host_follow,
                &compact_bar,
                &dlg_sub,
                &voice_sub,
                &click_through,
                &sep2,
                &dock_l,
                &dock_r,
                &reset_pos,
                &refresh,
                &sep3,
                &hide,
                &quit,
            ],
        )
    })();

    if let Ok(menu) = build_res {
        {
            let mut st = core.inner.lock().unwrap();
            st.context_menu_open = true;
        }
        let _ = win.popup_menu(&menu);
        {
            let mut st = core.inner.lock().unwrap();
            st.context_menu_open = false;
        }
        core.sync_window_placement(app);
    }
}

pub fn handle_menu_action(app: &AppHandle, core: &AppCore, id: &str) {
    match id {
        "tray_settings" | "ctx_settings" => open_settings_window(app, core),
        "tray_recall" => core.recall_widget_window(app),
        "tray_refresh" | "ctx_refresh" => {
            let core_c = core.clone();
            let app_c = app.clone();
            std::thread::spawn(move || {
                let _ = core_c.manual_refresh_quota(&app_c);
            });
        }
        "tray_update" => {
            let core_c = core.clone();
            let app_c = app.clone();
            std::thread::spawn(move || {
                let res = check_and_stage_update(core_c.resources.is_portable, true);
                core_c.publish_snapshot(&app_c);
                if matches!(res.status.as_str(), "updated" | "updated_shell") {
                    if let Some(win) = app_c.get_webview_window("widget") {
                        use tauri::Emitter;
                        let _ = win.emit("shittim-widget:update-ready", res);
                    }
                }
            });
        }
        "tray_open_expr" | "ctx_open_expr" => {
            core.reload_expression_packs();
            let dir = core.inner.lock().unwrap().expressions_base_dir.clone();
            ensure_expressions_scaffold(&dir);
            let _ = open_folder_in_explorer(&dir);
        }
        "char_auto" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "characterMode": "auto" }), true);
        }
        "char_arona" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "characterMode": "arona" }), true);
        }
        "char_plana" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "characterMode": "plana" }), true);
        }
        "theme_active" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "themeSourceMode": "active_harness" }), true);
        }
        "theme_agy" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "themeSourceMode": "antigravity" }), true);
        }
        "theme_codex" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "themeSourceMode": "codex" }), true);
        }
        "theme_dsh" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "themeSourceMode": "deepseek" }), true);
        }
        "theme_sys" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "themeSourceMode": "system" }), true);
        }
        "render_spine" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "renderMode": "spine" }), true);
        }
        "render_2d" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "renderMode": "sprite2d" }), true);
        }
        "toggle_display_mode" => {
            let cur = core.inner.lock().unwrap().config.display_mode.clone();
            let next = if cur == "host" { "desktop" } else { "host" };
            let _ = core.apply_config_update(app, &serde_json::json!({ "displayMode": next }), true);
        }
        "toggle_compact" => {
            let cur = core.inner.lock().unwrap().config.compact_bar_visible;
            let _ = core.apply_config_update(app, &serde_json::json!({ "compactBarVisible": !cur }), true);
        }
        "dlg_auto" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "dialogueLang": "auto" }), true);
        }
        "dlg_zh" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "dialogueLang": "zh" }), true);
        }
        "dlg_jp" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "dialogueLang": "jp" }), true);
        }
        "dlg_en" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "dialogueLang": "en" }), true);
        }
        "toggle_idle_chat" => {
            let cur = core.inner.lock().unwrap().config.idle_chatter_enabled;
            let _ = core.apply_config_update(app, &serde_json::json!({ "idleChatterEnabled": !cur }), true);
        }
        "toggle_voice" => {
            let cur = core.inner.lock().unwrap().config.voice_enabled;
            let _ = core.apply_config_update(app, &serde_json::json!({ "voiceEnabled": !cur }), true);
        }
        "voice_jp" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "voiceLang": "jp" }), true);
        }
        "voice_zh" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "voiceLang": "zh" }), true);
        }
        "toggle_click_through" => {
            let cur = core.inner.lock().unwrap().config.click_through;
            let _ = core.apply_config_update(app, &serde_json::json!({ "clickThrough": !cur }), true);
        }
        "dock_left" => core.dock_widget(app, "left"),
        "dock_right" => core.dock_widget(app, "right"),
        "reset_pos" => core.reset_widget_position(app),
        "ctx_hide" => {
            let _ = core.apply_config_update(app, &serde_json::json!({ "enabled": false }), true);
        }
        "relaunch_update" => {
            let app_c = app.clone();
            let core_c = core.clone();
            std::thread::spawn(move || {
                {
                    let mut st = core_c.inner.lock().unwrap();
                    st.quitting = true;
                }
                clear_app_lock();
                let _ = apply_staged_update_and_relaunch();
                app_c.exit(0);
            });
        }
        "tray_quit" | "ctx_quit" => {
            {
                let mut st = core.inner.lock().unwrap();
                st.quitting = true;
            }
            clear_app_lock();
            app.exit(0);
        }
        _ => {}
    }
}

pub fn register_global_shortcuts(app: &AppHandle, core: &AppCore) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    let (recall_str, unblock_str) = {
        let st = core.inner.lock().unwrap();
        (
            st.config.recall_shortcut.clone(),
            st.config.unblock_shortcut.clone(),
        )
    };

    let core_r = core.clone();
    let _ = gs.on_shortcut(recall_str.as_str(), move |app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            core_r.recall_widget_window(app);
        }
    });

    if unblock_str != recall_str {
        let core_u = core.clone();
        let _ = gs.on_shortcut(unblock_str.as_str(), move |app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let _ = core_u.apply_config_update(
                    app,
                    &serde_json::json!({ "enabled": true, "clickThrough": false }),
                    true,
                );
            }
        });
    }
}
