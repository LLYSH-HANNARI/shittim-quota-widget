//! 受限本机 127.0.0.1 回环 HTTP 静态资产与控制面板 API 服务
//!
//! - 随机端口绑定 127.0.0.1:0，携带 32 字节随机 assetToken 校验（支持同源 Referer 放行）；
//! - 严格防目录穿越，统一服务 Spine 骨骼贴图、白名单语音与前端静态资产；
//! - 完整兼容现有 `sidecar-panel.html` 全部 `/api/*` 路由，实现控制面板零重写。

use crate::app_state::AppCore;
use crate::runtime::cdp_quota::{
    create_antigravity_cdp_shortcut, is_exe_name_running, patch_existing_antigravity_shortcuts,
    read_shortcut_patch_status, restore_patched_antigravity_shortcuts,
};
use crate::runtime::config::{
    resolve_effective_dialogue_lang, resolve_effective_ui_lang, resolve_system_dialogue_lang,
};
use crate::runtime::i18n;
use crate::runtime::paths::spawn_gui_app;
use crate::runtime::updater::{
    apply_staged_update_and_relaunch, check_and_stage_update, read_update_state,
    write_update_state,
};
use crate::runtime::watcher::{clear_app_lock, configure_autostart};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::thread;
use tauri::AppHandle;
use tiny_http::{Header, Method, Request, Response, Server};

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("ogg") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("atlas") | Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn safe_resolve_under_cached(
    base_dir: &Path,
    cached_canon_base: Option<&Path>,
    rel: &str,
) -> Option<PathBuf> {
    let decoded = percent_decode(rel);
    let cleaned = decoded.trim_start_matches('/');
    let rel_path = Path::new(cleaned);
    if rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return None;
    }
    let joined = base_dir.join(rel_path);
    let canon_target = fs::canonicalize(&joined).ok()?;
    let ok_prefix = match cached_canon_base {
        Some(cb) => canon_target.starts_with(cb),
        None => {
            let cb = fs::canonicalize(base_dir).ok()?;
            canon_target.starts_with(&cb)
        }
    };
    if ok_prefix && canon_target.is_file() {
        Some(canon_target)
    } else {
        None
    }
}

fn parse_url_and_token(url: &str) -> (&str, Option<String>) {
    if let Some((path, query)) = url.split_once('?') {
        let mut token = None;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "t" {
                    token = Some(percent_decode(v));
                    break;
                }
            }
        }
        (path, token)
    } else {
        (url, None)
    }
}

fn has_valid_cookie(req: &Request, expected_token: &str) -> bool {
    let needle = format!("shittim_w_tok={expected_token}");
    for h in req.headers() {
        if h.field.equiv("Cookie") && h.value.as_str().contains(&needle) {
            return true;
        }
    }
    false
}

fn check_token_authorized(req: &Request, expected_token: &str, query_token: Option<&str>) -> bool {
    if query_token == Some(expected_token) {
        return true;
    }
    if has_valid_cookie(req, expected_token) {
        return true;
    }
    for h in req.headers() {
        if h.field.equiv("Referer") {
            let val = h.value.as_str();
            if val.contains(&format!("t={expected_token}")) {
                return true;
            }
        }
        if (h.field.equiv("X-Sidecar-Token") || h.field.equiv("X-Shittim-Token"))
            && h.value.as_str() == expected_token
        {
            return true;
        }
    }
    false
}

fn respond_json(req: Request, status: u16, body: Value) {
    let text = body.to_string();
    let resp = Response::from_string(text)
        .with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    let _ = req.respond(resp);
}

fn respond_file(
    req: Request,
    path: &Path,
    set_cookie_token: Option<&str>,
    cache_control: &str,
) {
    let Ok(file) = fs::File::open(path) else {
        let _ = req.respond(Response::from_string("Not found").with_status_code(404));
        return;
    };
    let is_regular_file = file.metadata().map(|m| m.is_file()).unwrap_or(false);
    if !is_regular_file {
        let _ = req.respond(Response::from_string("Not found").with_status_code(404));
        return;
    }
    let mime = mime_for_path(path);
    // 含 Set-Cookie 响应一律强制 no-store，杜绝带凭据响应被中间/浏览器缓存
    let effective_cache = if set_cookie_token.is_some() {
        "no-store"
    } else {
        cache_control
    };
    let mut resp = Response::from_file(file)
        .with_status_code(200)
        .with_header(Header::from_bytes("Content-Type", mime).unwrap())
        .with_header(Header::from_bytes("Cache-Control", effective_cache).unwrap());
    if let Some(tok) = set_cookie_token {
        let cookie = format!("shittim_w_tok={tok}; Path=/; HttpOnly; SameSite=Strict");
        if let Ok(hdr) = Header::from_bytes("Set-Cookie", cookie.as_bytes()) {
            resp = resp.with_header(hdr);
        }
    }
    let _ = req.respond(resp);
}

fn respond_preload_js(req: Request) {
    let js = "(function(){var t=new URLSearchParams(window.location.search).get('t')||'';window.sidecar={fetch:function(u,o){o=o||{};var h=new Headers(o.headers||{});h.set('Content-Type','application/json');if(t)h.set('X-Sidecar-Token',t);return fetch(u,Object.assign({},o,{headers:h}));}};})();";
    let resp = Response::from_string(js)
        .with_status_code(200)
        .with_header(Header::from_bytes("Content-Type", "application/javascript; charset=utf-8").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    let _ = req.respond(resp);
}

fn read_json_body(req: &mut Request) -> Value {
    let mut raw = Vec::new();
    let _ = req.as_reader().take(256 * 1024).read_to_end(&mut raw);
    serde_json::from_slice(&raw).unwrap_or_else(|_| serde_json::json!({}))
}

fn handle_api(mut req: Request, pathname: &str, core: &AppCore, app: &AppHandle) {
    let method = req.method().clone();

    if method == Method::Get && pathname == "/api/state" {
        let autostart = configure_autostart(None).unwrap_or(crate::runtime::watcher::AutostartStatus {
            ok: false,
            enabled: false,
            command: None,
            watcher_spawned: false,
        });
        let update_state = read_update_state();
        let detected_agy_exe = core
            .get_detected_antigravity_exe(false)
            .map(|p| p.to_string_lossy().to_string());
        let shortcut_patch = read_shortcut_patch_status();
        let payload = {
            let mut st = core.inner.lock().unwrap();
            let theme = core.compute_theme_locked(&mut st);
            let ui_lang = resolve_effective_ui_lang(&st.config, None);
            let dialogue_lang = resolve_effective_dialogue_lang(&st.config, None);
            let system_lang = resolve_system_dialogue_lang(None);
            serde_json::json!({
                "ok": true,
                "config": st.config,
                "theme": theme,
                "isNight": theme.is_night,
                "uiLang": ui_lang,
                "systemUiLang": system_lang,
                "dialogueLang": dialogue_lang,
                "systemDialogueLang": system_lang,
                "updateState": update_state,
                "autostart": autostart,
                "harnesses": st.probe,
                "quotaWindows": st.quota_adapter.snapshot,
                "detectedAntigravityExe": detected_agy_exe,
                "shortcutPatch": shortcut_patch,
                "standalone": true,
                "runtimeEngine": "tauri-rust",
                "isPortable": core.resources.is_portable,
            })
        };
        respond_json(req, 200, payload);
        return;
    }

    if method == Method::Post && pathname == "/api/config" {
        let partial = read_json_body(&mut req);
        let prev_auto = core.inner.lock().unwrap().config.auto_start_with_harnesses;
        let _ = core.apply_config_update(app, &partial, true);

        if let Some(next_auto) = partial.get("autoStartWithHarnesses").and_then(|v| v.as_bool()) {
            if next_auto != prev_auto {
                let _ = configure_autostart(Some(next_auto));
            }
        }
        let cfg = core.inner.lock().unwrap().config.clone();
        respond_json(req, 200, serde_json::json!({ "ok": true, "config": cfg }));
        return;
    }

    if method == Method::Post && pathname == "/api/refresh" {
        static REFRESH_BUSY: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if REFRESH_BUSY
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            respond_json(req, 200, serde_json::json!({ "ok": true, "busy": true }));
            return;
        }
        let core_c = core.clone();
        let app_c = app.clone();
        thread::spawn(move || {
            let q_res = core_c.manual_refresh_quota(&app_c);
            REFRESH_BUSY.store(false, std::sync::atomic::Ordering::Release);
            respond_json(req, 200, serde_json::json!({ "ok": true, "quota": q_res }));
        });
        return;
    }

    if method == Method::Post && pathname == "/api/cdp/create-shortcut" {
        static CDP_SHORTCUT_BUSY: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if CDP_SHORTCUT_BUSY
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            respond_json(req, 200, serde_json::json!({ "ok": false, "error": "Operation in progress" }));
            return;
        }
        let core_c = core.clone();
        thread::spawn(move || {
            core_c.invalidate_detected_agy_exe_cache();
            let port = core_c.inner.lock().unwrap().config.cdp_port;
            let lang = core_c.current_ui_lang();
            let res = create_antigravity_cdp_shortcut(port, lang);
            CDP_SHORTCUT_BUSY.store(false, std::sync::atomic::Ordering::Release);
            match res {
                Ok((lnk, exe)) => respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": true,
                        "shortcutPath": lnk.to_string_lossy(),
                        "targetExe": exe.to_string_lossy(),
                        "message": i18n::cdp_shortcut_created(lang, port),
                    }),
                ),
                Err(err) => respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": false,
                        "error": format!("{err:#}"),
                    }),
                ),
            }
        });
        return;
    }

    if method == Method::Post && pathname == "/api/cdp/patch-shortcuts" {
        static CDP_PATCH_BUSY: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if CDP_PATCH_BUSY
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            respond_json(req, 200, serde_json::json!({ "ok": false, "error": "Operation in progress" }));
            return;
        }
        let core_c = core.clone();
        thread::spawn(move || {
            core_c.invalidate_detected_agy_exe_cache();
            let port = core_c.inner.lock().unwrap().config.cdp_port;
            let lang = core_c.current_ui_lang();
            let res = patch_existing_antigravity_shortcuts(port, lang);
            CDP_PATCH_BUSY.store(false, std::sync::atomic::Ordering::Release);
            match res {
                Ok(status) => respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": true,
                        "shortcutPatch": status,
                        "message": i18n::cdp_shortcuts_patched(lang, status.patched_count, port),
                    }),
                ),
                Err(err) => respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": false,
                        "error": format!("{err:#}"),
                    }),
                ),
            }
        });
        return;
    }

    if method == Method::Post && pathname == "/api/cdp/restore-shortcuts" {
        static CDP_RESTORE_BUSY: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if CDP_RESTORE_BUSY
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            respond_json(req, 200, serde_json::json!({ "ok": false, "error": "Operation in progress" }));
            return;
        }
        let core_c = core.clone();
        thread::spawn(move || {
            let lang = core_c.current_ui_lang();
            let res = restore_patched_antigravity_shortcuts(lang);
            CDP_RESTORE_BUSY.store(false, std::sync::atomic::Ordering::Release);
            match res {
                Ok(count) => respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": true,
                        "restoredCount": count,
                        "shortcutPatch": read_shortcut_patch_status(),
                        "message": i18n::cdp_shortcuts_restored(lang, count),
                    }),
                ),
                Err(err) => respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": false,
                        "error": format!("{err:#}"),
                    }),
                ),
            }
        });
        return;
    }

    if method == Method::Post && pathname == "/api/cdp/launch" {
        let lang = core.current_ui_lang();
        let (port, cdp_online) = {
            let st = core.inner.lock().unwrap();
            (
                st.config.cdp_port,
                st.quota_adapter.snapshot.source == "cdp" && st.quota_adapter.snapshot.online,
            )
        };
        if cdp_online {
            respond_json(
                req,
                200,
                serde_json::json!({
                    "ok": true,
                    "alreadyConnected": true,
                    "message": i18n::cdp_already_connected(lang, port),
                }),
            );
            return;
        }
        let Some(exe) = core.get_detected_antigravity_exe(true) else {
            respond_json(
                req,
                200,
                serde_json::json!({
                    "ok": false,
                    "error": i18n::cdp_exe_not_found(lang),
                }),
            );
            return;
        };
        let exe_name = exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Antigravity.exe");
        // 精准检查目标可执行文件本身是否在运行，绝不因 Antigravity IDE.exe 误拦
        if is_exe_name_running(exe_name) {
            respond_json(
                req,
                200,
                serde_json::json!({
                    "ok": false,
                    "needQuitFirst": true,
                    "error": i18n::cdp_need_quit_first(lang, exe_name, port),
                }),
            );
            return;
        }
        let arg = format!("--remote-debugging-port={port}");
        match spawn_gui_app(&exe, &[arg.as_str()]) {
            Ok(()) => {
                // 启动后立即清零退避并在 3 秒与 7 秒触发两轮静默 CDP 重探，让进度条自动亮起
                core.reset_cdp_backoff();
                let core_c = core.clone();
                let app_c = app.clone();
                thread::spawn(move || {
                    thread::sleep(std::time::Duration::from_secs(3));
                    core_c.tick_quota(&app_c, true);
                    thread::sleep(std::time::Duration::from_secs(4));
                    core_c.tick_quota(&app_c, true);
                });
                respond_json(
                    req,
                    200,
                    serde_json::json!({
                        "ok": true,
                        "message": i18n::cdp_launched(lang, exe_name, port),
                    }),
                );
            }
            Err(err) => respond_json(
                req,
                200,
                serde_json::json!({
                    "ok": false,
                    "error": format!("{err:#}"),
                }),
            ),
        }
        return;
    }

    if method == Method::Post && pathname == "/api/update/config" {
        let body = read_json_body(&mut req);
        let mut state = read_update_state();
        if let Some(v) = body.get("autoUpdate").and_then(|v| v.as_bool()) {
            state.auto_update = v;
        }
        if let Some(h) = body.get("checkIntervalHours").and_then(|v| v.as_u64()) {
            state.check_interval_hours = h.max(1);
        }
        if let Some(m) = body.get("mirrorPrefix").and_then(|v| v.as_str()) {
            state.mirror_prefix = m.trim().to_string();
        }
        let _ = write_update_state(&state);
        respond_json(req, 200, serde_json::json!({ "ok": true, "updateState": state }));
        return;
    }

    if method == Method::Post && pathname == "/api/update/check" {
        static UPDATE_CHECK_BUSY: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if UPDATE_CHECK_BUSY
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_err()
        {
            respond_json(
                req,
                200,
                serde_json::json!({ "ok": false, "error": "Update check already in progress" }),
            );
            return;
        }
        let core_c = core.clone();
        let app_c = app.clone();
        thread::spawn(move || {
            let lang = core_c.current_ui_lang();
            let res = check_and_stage_update(core_c.resources.is_portable, true, lang);
            UPDATE_CHECK_BUSY.store(false, std::sync::atomic::Ordering::Release);
            core_c.publish_snapshot(&app_c);
            respond_json(
                req,
                200,
                serde_json::json!({
                    "ok": res.ok,
                    "result": res,
                    "error": res.error,
                    "updateState": res.state,
                }),
            );
        });
        return;
    }

    if method == Method::Post && pathname == "/api/relaunch" {
        respond_json(req, 200, serde_json::json!({ "ok": true }));
        let app_clone = app.clone();
        let core_clone = core.clone();
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(200));
            // 拉起新进程前务必先刷盘账本，避免新实例读到旧数据
            core_clone.mark_quitting_and_flush();
            clear_app_lock();
            let _ = apply_staged_update_and_relaunch();
            app_clone.exit(0);
        });
        return;
    }

    respond_json(req, 404, serde_json::json!({ "ok": false, "error": "Not found" }));
}

pub fn start_local_http_server(core: AppCore, app: AppHandle) -> anyhow::Result<u16> {
    let server = Server::http("127.0.0.1:0")
        .map_err(|e| anyhow::anyhow!("启动本地回环资产服务失败: {e}"))?;
    let port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .ok_or_else(|| anyhow::anyhow!("无法获取回环服务端口"))?;

    {
        let mut st = core.inner.lock().unwrap();
        st.http_port = port;
    }

    thread::spawn(move || {
        // 预缓存不变静态目录的规范基路径，减少每请求一次 canonicalize 系统调用（仍对目标路径做严格穿越校验）
        let widget_base = core.resources.runtime_dir.join("widget");
        let vendor_base = core.resources.runtime_dir.join("vendor");
        let runtime_base = core.resources.runtime_dir.clone();
        let assets_base = core.resources.assets_dir.clone();
        let canon_widget = fs::canonicalize(&widget_base).ok();
        let canon_vendor = fs::canonicalize(&vendor_base).ok();
        let canon_runtime = fs::canonicalize(&runtime_base).ok();
        let canon_assets = fs::canonicalize(&assets_base).ok();

        #[cfg(not(debug_assertions))]
        const STATIC_IMMUTABLE_CACHE: &str = "private, max-age=86400, immutable";
        #[cfg(debug_assertions)]
        const STATIC_IMMUTABLE_CACHE: &str = "private, max-age=300";

        for req in server.incoming_requests() {
            let url = req.url().to_string();
            let (pathname, q_token) = parse_url_and_token(&url);
            if !check_token_authorized(&req, &core.asset_token, q_token.as_deref()) {
                let _ = req.respond(Response::from_string("Forbidden").with_status_code(403));
                continue;
            }

            if pathname.starts_with("/api/") {
                handle_api(req, pathname, &core, &app);
                continue;
            }

            if pathname == "/preload.js" {
                respond_preload_js(req);
                continue;
            }

            // 首次通过 ?t=<token> 加载页面时种下 HttpOnly Cookie，确保 Spine 内部贴图与音频子请求稳定鉴权
            let set_cookie_tok = if q_token.as_deref() == Some(core.asset_token.as_str())
                && !has_valid_cookie(&req, &core.asset_token)
            {
                Some(core.asset_token.as_str())
            } else {
                None
            };

            let mut cache_control = "no-store";
            let target: Option<PathBuf> = if pathname == "/" || pathname == "/index.html" {
                safe_resolve_under_cached(&widget_base, canon_widget.as_deref(), "index.html")
            } else if pathname == "/settings.html" {
                safe_resolve_under_cached(
                    &runtime_base,
                    canon_runtime.as_deref(),
                    "sidecar-panel.html",
                )
            } else if let Some(rel) = pathname.strip_prefix("/widget/") {
                #[cfg(not(debug_assertions))]
                {
                    cache_control = "private, max-age=3600";
                }
                safe_resolve_under_cached(&widget_base, canon_widget.as_deref(), rel)
            } else if let Some(rel) = pathname.strip_prefix("/vendor/") {
                cache_control = STATIC_IMMUTABLE_CACHE;
                safe_resolve_under_cached(&vendor_base, canon_vendor.as_deref(), rel)
            } else if let Some(rel) = pathname.strip_prefix("/assets/") {
                cache_control = STATIC_IMMUTABLE_CACHE;
                safe_resolve_under_cached(&assets_base, canon_assets.as_deref(), rel)
            } else {
                None
            };

            if let Some(file_path) = target {
                respond_file(req, &file_path, set_cookie_tok, cache_control);
            } else {
                let _ = req.respond(Response::from_string("Not found").with_status_code(404));
            }
        }
    });

    Ok(port)
}
