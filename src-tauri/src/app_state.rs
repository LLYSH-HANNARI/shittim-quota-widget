use crate::runtime::adapters::antigravity::AntigravityAdapter;
use crate::runtime::adapters::codex::{CodexAdapter, CodexQuotaSnapshot};
use crate::runtime::adapters::deepseek::DeepSeekAdapter;
use crate::runtime::adapters::{AdapterEvent, StepNotifyPayload};
use crate::runtime::cdp_quota::detect_antigravity_executable;
use crate::runtime::config::{
    merge_config, read_config_file, resolve_active_character, resolve_effective_dialogue_lang,
    resolve_effective_ui_lang, resolve_system_dialogue_lang, write_config_file, WidgetConfig,
};
use crate::runtime::dialogue::{DialogueCatalog, EasterEggPayload, MultiHarnessEasterEgg};
use crate::runtime::i18n::UiLang;
use crate::runtime::ledger::{LedgerSnapshot, UsageLedger};
use crate::runtime::paths::{
    antigravity_app_data_dir, codex_dir, dsh_dir, ResolvedResources, APP_VERSION,
};
use crate::runtime::quota_adapter::{
    compute_budget_remaining_percent, HybridQuotaAdapter, ManualRefreshResult, QuotaWindowSnapshot,
};
use crate::runtime::state_machine::WidgetStateMachine;
use crate::runtime::theme::{
    detect_system_is_dark, resolve_multi_harness_theme_cached, CachedHarnessThemes, ResolvedTheme,
    ThemeResolveInput,
};
use crate::runtime::updater::{read_update_state, UpdateState};
use crate::runtime::watcher::{
    get_cursor_screen_pos, get_dpi_scale_win32, get_window_rect_win32, get_work_area_nearest,
    hide_window_win32, is_window_foreground_win32, is_window_visible_win32, probe_harnesses,
    set_click_through_win32, set_window_bounds_no_activate, HarnessProbeSnapshot, ScreenRect,
    WindowBounds,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// WebView2 安全精简启动参数（widget 窗与 settings 窗必须逐字节一致，严禁设过低 V8 堆上限或禁用 GPU）
pub const WEBVIEW2_BROWSER_ARGS: &str = "--disable-background-networking --disable-component-update --disable-features=Translate,OptimizationHints,MediaRouter,BackForwardCache,msSmartScreenProtection";

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlacementMetrics {
    pub space_top: f64,
    pub space_bottom: f64,
    pub anchor_center_screen_x: f64,
    pub work_width: f64,
    pub window_width: f64,
    pub anchor_left: f64,
    pub anchor_top: f64,
    pub anchor_width: f64,
    pub anchor_height: f64,
}

pub const POPOVER_RESERVE_TOP: i32 = 280;
pub const POPOVER_RESERVE_BOTTOM: i32 = 280;
pub const COMPACT_BAR_RESERVE: i32 = 34;
pub const SNAP_THRESHOLD_LOGICAL: f64 = 24.0;

#[derive(Debug, Clone)]
pub struct DragSession {
    pub start_x: i32,
    pub start_y: i32,
    pub orig_rect: ScreenRect,
    pub moved: bool,
}

pub struct AdaptersState {
    pub agy_adapter: AntigravityAdapter,
    pub codex_adapter: CodexAdapter,
    pub dsh_adapter: DeepSeekAdapter,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessSummaryPayload {
    pub running: Vec<String>,
    pub foreground: Option<String>,
    pub active: String,
    pub has_theme_conflict: bool,
}

/// 强类型全量快照载荷：使用 Arc 零克隆共享 40KB+ 静态台词树与缓存账本，避免 serde_json::json! 二次 DOM 序列化
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPayload {
    pub version: &'static str,
    pub standalone: bool,
    pub runtime_engine: &'static str,
    pub is_portable: bool,
    pub asset_token: String,
    pub config: WidgetConfig,
    pub ui_lang: &'static str,
    pub system_ui_lang: &'static str,
    pub dialogue_lang: &'static str,
    pub system_dialogue_lang: &'static str,
    pub theme: ResolvedTheme,
    pub state: String,
    pub persistent_state: String,
    pub character_spec: Arc<Value>,
    pub quota_windows: QuotaWindowSnapshot,
    pub codex_quota: CodexQuotaSnapshot,
    pub harnesses: HarnessSummaryPayload,
    pub update_state: UpdateState,
    pub ledger: Arc<LedgerSnapshot>,
    pub placement: Option<PlacementMetrics>,
}

pub struct InnerState {
    pub config: WidgetConfig,
    pub last_config_json: String,
    pub sm: WidgetStateMachine,
    pub ledger: UsageLedger,
    pub codex_quota: CodexQuotaSnapshot,
    pub quota_adapter: HybridQuotaAdapter,
    pub cdp_backoff_secs: u64,
    pub cdp_next_retry_at: Option<Instant>,
    pub dialogue: DialogueCatalog,
    pub easter_egg: MultiHarnessEasterEgg,
    pub probe: HarnessProbeSnapshot,
    pub debounced_fg: Option<String>,
    pub pending_fg: Option<String>,
    pub pending_fg_since: Option<Instant>,
    pub last_focused_harness: Option<String>,
    pub last_active_harness: String,
    pub last_host_bounds: Option<WindowBounds>,
    pub drag: Option<DragSession>,
    pub context_menu_open: bool,
    pub hit_rects: Vec<LogicalRect>,
    pub hit_rects_version: u64,
    pub anchor_rect: Option<LogicalRect>,
    pub last_placement: Option<PlacementMetrics>,
    pub last_ignore_cursor: Option<bool>,
    pub theme_cache: Option<CachedHarnessThemes>,
    pub spec_arona: Arc<Value>,
    pub spec_plana: Arc<Value>,
    pub cached_agy_exe: Option<PathBuf>,
    pub cached_agy_exe_checked_at: Option<Instant>,
    pub had_running_target_harness: bool,
    pub auto_exit_armed_at: Option<Instant>,
    pub step_refresh_due_at: Option<Instant>,
    pub http_port: u16,
    pub quitting: bool,
}

#[derive(Clone)]
pub struct AppCore {
    pub inner: Arc<Mutex<InnerState>>,
    pub adapters: Arc<Mutex<AdaptersState>>,
    pub hit_state_epoch: Arc<AtomicU64>,
    pub hit_wake: Arc<(Mutex<u64>, Condvar)>,
    pub data_wake: Arc<(Mutex<u64>, Condvar)>,
    pub user_data_dir: PathBuf,
    pub config_path: PathBuf,
    pub resources: ResolvedResources,
    pub asset_token: String,
}

pub fn compute_window_dims_logical(scale: i32) -> (i32, i32) {
    let s = scale.clamp(140, 360);
    // 保证 302px 弹窗在人物紧贴屏幕左右边内移后，外侧仍留 >=24px 阴影自然衰减区，杜绝窗口边缘硬切
    let width = (s + 56).max(664 - s);
    let stage_h = ((s as f64) * 1.42).round() as i32;
    let height = POPOVER_RESERVE_TOP + stage_h + COMPACT_BAR_RESERVE + POPOVER_RESERVE_BOTTOM;
    (width, height)
}

pub fn default_anchor_rect_logical(scale: i32, compact_bar_visible: bool) -> LogicalRect {
    let s = scale.clamp(140, 360);
    let (lw, _) = compute_window_dims_logical(s);
    let stage_h = ((s as f64) * 1.42).round();
    let compact_h = if compact_bar_visible { 32.0 } else { 0.0 };
    LogicalRect {
        x: ((lw - s) as f64) / 2.0,
        y: POPOVER_RESERVE_TOP as f64,
        width: s as f64,
        height: stage_h + compact_h,
    }
}

pub fn resolve_effective_anchor_logical(
    cfg: &WidgetConfig,
    reported: Option<&LogicalRect>,
) -> LogicalRect {
    let (lw, lh) = compute_window_dims_logical(cfg.scale);
    if let Some(r) = reported {
        let valid = r.x.is_finite()
            && r.y.is_finite()
            && r.width.is_finite()
            && r.height.is_finite()
            && r.width >= 40.0
            && r.height >= 40.0
            && r.x >= -1.0
            && r.y >= -1.0
            && r.x + r.width <= (lw as f64) + 2.0
            && r.y + r.height <= (lh as f64) + 2.0;
        if valid {
            return LogicalRect {
                x: r.x.clamp(0.0, lw as f64),
                y: r.y.clamp(0.0, lh as f64),
                width: r.width.min(lw as f64),
                height: r.height.min(lh as f64),
            };
        }
    }
    default_anchor_rect_logical(cfg.scale, cfg.compact_bar_visible)
}

pub fn scale_anchor_to_phys(anchor: &LogicalRect, dpi: f64) -> ScreenRect {
    let safe_dpi = if dpi.is_finite() && dpi > 0.1 { dpi } else { 1.0 };
    ScreenRect {
        x: (anchor.x * safe_dpi).round() as i32,
        y: (anchor.y * safe_dpi).round() as i32,
        width: (anchor.width * safe_dpi).round().max(1.0) as i32,
        height: (anchor.height * safe_dpi).round().max(1.0) as i32,
    }
}

/// 按人物可见锚定区域做 0px 贴边限位（允许四周透明弹窗槽越出边界）
pub fn clamp_window_in_bounds_by_anchor(
    x: i32,
    y: i32,
    bounds: ScreenRect,
    anchor_phys: ScreenRect,
) -> (i32, i32) {
    let min_x = bounds.x - anchor_phys.x;
    let max_x = (bounds.x + bounds.width - (anchor_phys.x + anchor_phys.width)).max(min_x);
    let min_y = bounds.y - anchor_phys.y;
    let max_y = (bounds.y + bounds.height - (anchor_phys.y + anchor_phys.height)).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// 四边 0px 边缘吸附（先限位，再对距上/下/左/右 <= snap_px 的边自动吸齐）
pub fn snap_window_in_bounds_by_anchor(
    x: i32,
    y: i32,
    bounds: ScreenRect,
    anchor_phys: ScreenRect,
    snap_px: i32,
    snap_enabled: bool,
) -> (i32, i32, String) {
    let min_x = bounds.x - anchor_phys.x;
    let max_x = (bounds.x + bounds.width - (anchor_phys.x + anchor_phys.width)).max(min_x);
    let min_y = bounds.y - anchor_phys.y;
    let max_y = (bounds.y + bounds.height - (anchor_phys.y + anchor_phys.height)).max(min_y);

    let mut nx = x.clamp(min_x, max_x);
    let mut ny = y.clamp(min_y, max_y);
    let mut dock_side = String::new();

    if snap_enabled && snap_px > 0 {
        let dist_left = nx - min_x;
        let dist_right = max_x - nx;
        if dist_left <= snap_px && dist_left <= dist_right {
            nx = min_x;
            dock_side = "left".to_string();
        } else if dist_right <= snap_px {
            nx = max_x;
            dock_side = "right".to_string();
        }

        let dist_top = ny - min_y;
        let dist_bottom = max_y - ny;
        if dist_top <= snap_px && dist_top <= dist_bottom {
            ny = min_y;
        } else if dist_bottom <= snap_px {
            ny = max_y;
        }
    }

    (nx, ny, dock_side)
}

pub fn clamp_rect_to_work_area_with_anchor(
    x: Option<i32>,
    y: Option<i32>,
    w: i32,
    h: i32,
    anchor_phys: ScreenRect,
) -> (ScreenRect, ScreenRect) {
    let (probe_x, probe_y) = match (x, y) {
        (Some(vx), Some(vy)) => (
            vx + anchor_phys.x + anchor_phys.width / 2,
            vy + anchor_phys.y + anchor_phys.height / 2,
        ),
        _ => (0, 0),
    };
    let area = get_work_area_nearest(probe_x, probe_y);
    let raw_x = x.unwrap_or(area.x + area.width - (anchor_phys.x + anchor_phys.width));
    let raw_y = y.unwrap_or(area.y + area.height - (anchor_phys.y + anchor_phys.height));
    let (cx, cy) = clamp_window_in_bounds_by_anchor(raw_x, raw_y, area, anchor_phys);
    (
        ScreenRect {
            x: cx,
            y: cy,
            width: w,
            height: h,
        },
        area,
    )
}

/// 按人物可见边界 0px 贴合宿主 Harness 窗口内部（透明弹窗槽允许探出宿主外缘，但受显示器兜底避让）
pub fn compute_host_docked_bounds(
    host: WindowBounds,
    cfg: &WidgetConfig,
    dpi_scale: f64,
    anchor_logical: Option<&LogicalRect>,
) -> ScreenRect {
    let (lw, lh) = compute_window_dims_logical(cfg.scale);
    let w = ((lw as f64) * dpi_scale).round() as i32;
    let h = ((lh as f64) * dpi_scale).round() as i32;
    let fallback_anchor;
    let anchor = match anchor_logical {
        Some(a) => a,
        None => {
            fallback_anchor = default_anchor_rect_logical(cfg.scale, cfg.compact_bar_visible);
            &fallback_anchor
        }
    };
    let anchor_phys = scale_anchor_to_phys(anchor, dpi_scale);
    let off_x = ((cfg.offset_x as f64) * dpi_scale).round() as i32;
    let off_y = ((cfg.offset_y as f64) * dpi_scale).round() as i32;

    let raw_x = match cfg.dock_side.as_str() {
        "left" => host.x - anchor_phys.x,
        "right" => host.x + host.width - (anchor_phys.x + anchor_phys.width),
        _ => host.x + host.width - (anchor_phys.x + anchor_phys.width) - off_x,
    };
    let raw_y = host.y + host.height - (anchor_phys.y + anchor_phys.height) - off_y;

    let host_rect = ScreenRect {
        x: host.x,
        y: host.y,
        width: host.width,
        height: host.height,
    };
    let (cx, cy) = clamp_window_in_bounds_by_anchor(raw_x, raw_y, host_rect, anchor_phys);

    ScreenRect {
        x: cx,
        y: cy,
        width: w,
        height: h,
    }
}

/// 计算挂件人物相对于所在物理显示器工作区的逻辑可用空间，驱动前端 HUD/气泡智能避让
pub fn compute_placement_metrics(
    win_rect: ScreenRect,
    work_area: ScreenRect,
    anchor_logical: &LogicalRect,
    dpi: f64,
) -> PlacementMetrics {
    let safe_dpi = if dpi.is_finite() && dpi > 0.1 { dpi } else { 1.0 };
    let anchor_phys = scale_anchor_to_phys(anchor_logical, safe_dpi);
    let anchor_screen_top = win_rect.y + anchor_phys.y;
    let anchor_screen_bottom = anchor_screen_top + anchor_phys.height;
    let anchor_center_x = (win_rect.x + anchor_phys.x) as f64 + (anchor_phys.width as f64) / 2.0;

    PlacementMetrics {
        space_top: ((anchor_screen_top - work_area.y) as f64 / safe_dpi).max(0.0),
        space_bottom: ((work_area.y + work_area.height - anchor_screen_bottom) as f64 / safe_dpi)
            .max(0.0),
        anchor_center_screen_x: (anchor_center_x - work_area.x as f64) / safe_dpi,
        work_width: (work_area.width as f64 / safe_dpi).max(1.0),
        window_width: (win_rect.width as f64 / safe_dpi).max(1.0),
        anchor_left: anchor_logical.x,
        anchor_top: anchor_logical.y,
        anchor_width: anchor_logical.width,
        anchor_height: anchor_logical.height,
    }
}

fn placement_differs(a: &PlacementMetrics, b: &PlacementMetrics) -> bool {
    (a.space_top - b.space_top).abs() > 1.0
        || (a.space_bottom - b.space_bottom).abs() > 1.0
        || (a.anchor_center_screen_x - b.anchor_center_screen_x).abs() > 1.0
        || (a.work_width - b.work_width).abs() > 1.0
        || (a.window_width - b.window_width).abs() > 1.0
        || (a.anchor_left - b.anchor_left).abs() > 1.0
        || (a.anchor_top - b.anchor_top).abs() > 1.0
        || (a.anchor_width - b.anchor_width).abs() > 1.0
        || (a.anchor_height - b.anchor_height).abs() > 1.0
}

pub fn point_in_any_logical_rect_with_margin(
    x: f64,
    y: f64,
    rects: &[LogicalRect],
    margin: f64,
) -> bool {
    rects.iter().any(|r| {
        r.width > 0.5
            && r.height > 0.5
            && x >= r.x - margin
            && x <= r.x + r.width + margin
            && y >= r.y - margin
            && y <= r.y + r.height + margin
    })
}

#[cfg(test)]
pub fn point_in_any_logical_rect(x: f64, y: f64, rects: &[LogicalRect]) -> bool {
    point_in_any_logical_rect_with_margin(x, y, rects, 2.0)
}

impl AppCore {
    pub fn new(user_data_dir: PathBuf, resources: ResolvedResources, asset_token: String) -> Self {
        let _ = std::fs::create_dir_all(&user_data_dir);
        let config_path = user_data_dir.join("config.json");
        let config = read_config_file(&config_path);
        let last_config_json = serde_json::to_string(&config).unwrap_or_default();

        let ledger = UsageLedger::new(Some(user_data_dir.join("usage-ledger.json")));
        let agy_adapter = AntigravityAdapter::new(antigravity_app_data_dir(), None);
        let codex_adapter = CodexAdapter::new(codex_dir(), None);
        let dsh_adapter = DeepSeekAdapter::new(dsh_dir(), None);
        let dialogue = DialogueCatalog::load_from_file(&resources.dialogue_json);
        let spec_arona = Arc::new(dialogue.get_character_spec("arona"));
        let spec_plana = Arc::new(dialogue.get_character_spec("plana"));

        // 启动时同步执行一次轻量化进程与前台探测（~2ms），杜绝首帧因空状态闪现错误主题角色
        let init_probe = probe_harnesses();
        let init_fg = init_probe.foreground_harness.clone();
        let init_active = init_fg
            .clone()
            .or_else(|| init_probe.running.first().cloned())
            .unwrap_or_else(|| "antigravity".to_string());
        let init_host_bounds = init_probe
            .foreground_bounds
            .filter(|fb| !fb.minimized && fb.width >= 320 && fb.height >= 240);

        let adapters = AdaptersState {
            agy_adapter,
            codex_adapter,
            dsh_adapter,
        };

        let inner = InnerState {
            config,
            last_config_json,
            sm: WidgetStateMachine::default(),
            ledger,
            codex_quota: CodexQuotaSnapshot::default(),
            quota_adapter: HybridQuotaAdapter::default(),
            cdp_backoff_secs: 0,
            cdp_next_retry_at: None,
            dialogue,
            easter_egg: MultiHarnessEasterEgg::default(),
            probe: init_probe,
            debounced_fg: init_fg.clone(),
            pending_fg: init_fg.clone(),
            pending_fg_since: None,
            last_focused_harness: init_fg,
            last_active_harness: init_active,
            last_host_bounds: init_host_bounds,
            drag: None,
            context_menu_open: false,
            hit_rects: Vec::new(),
            hit_rects_version: 0,
            anchor_rect: None,
            last_placement: None,
            last_ignore_cursor: None,
            theme_cache: None,
            spec_arona,
            spec_plana,
            cached_agy_exe: None,
            cached_agy_exe_checked_at: None,
            had_running_target_harness: false,
            auto_exit_armed_at: None,
            step_refresh_due_at: None,
            http_port: 0,
            quitting: false,
        };

        Self {
            inner: Arc::new(Mutex::new(inner)),
            adapters: Arc::new(Mutex::new(adapters)),
            hit_state_epoch: Arc::new(AtomicU64::new(1)),
            hit_wake: Arc::new((Mutex::new(0), Condvar::new())),
            data_wake: Arc::new((Mutex::new(0), Condvar::new())),
            user_data_dir,
            config_path,
            resources,
            asset_token,
        }
    }

    pub fn notify_hit_tracker(&self) {
        self.hit_state_epoch.fetch_add(1, Ordering::Release);
        let (lock, cv) = &*self.hit_wake;
        if let Ok(mut seq) = lock.lock() {
            *seq = seq.wrapping_add(1);
            cv.notify_all();
        }
    }

    pub fn notify_data_loop(&self) {
        let (lock, cv) = &*self.data_wake;
        if let Ok(mut seq) = lock.lock() {
            *seq = seq.wrapping_add(1);
            cv.notify_all();
        }
    }

    pub fn reset_cdp_backoff(&self) {
        {
            let mut st = self.inner.lock().unwrap();
            st.cdp_backoff_secs = 0;
            st.cdp_next_retry_at = None;
        }
        self.notify_data_loop();
    }

    pub fn flush_ledger_if_dirty(&self) {
        let mut st = self.inner.lock().unwrap();
        st.ledger.flush_if_dirty();
    }

    pub fn mark_quitting_and_flush(&self) {
        {
            let mut st = self.inner.lock().unwrap();
            st.quitting = true;
            st.ledger.flush_if_dirty();
        }
        self.notify_hit_tracker();
        self.notify_data_loop();
    }

    pub fn compute_theme_locked(&self, st: &mut InnerState) -> ResolvedTheme {
        // 仅当用户显式选择「跟随系统」时才读取 Windows 深浅色配置
        let sys_dark = if st.config.theme_source_mode == "system" {
            detect_system_is_dark()
        } else {
            false
        };
        let input = ThemeResolveInput {
            theme_source_mode: &st.config.theme_source_mode,
            running_harnesses: &st.probe.running,
            foreground_harness: st.debounced_fg.as_deref(),
            last_focused_harness: st.last_focused_harness.as_deref(),
            system_is_dark: sys_dark,
            gemini_config_dir: None,
            codex_dir: None,
            dsh_dir: None,
            user_data_dir: Some(&self.user_data_dir),
        };
        resolve_multi_harness_theme_cached(&input, &mut st.theme_cache)
    }

    /// 带缓存的 Antigravity 可执行路径探测（命中文件失效自动重探，未找到时 20 秒冷却避免 /api/state 高频扫注册表）
    pub fn get_detected_antigravity_exe(&self, force_refresh: bool) -> Option<PathBuf> {
        if !force_refresh {
            let cached = {
                let st = self.inner.lock().unwrap();
                (st.cached_agy_exe.clone(), st.cached_agy_exe_checked_at)
            };
            if let Some(p) = cached.0 {
                if p.is_file() {
                    return Some(p);
                }
            } else if let Some(checked_at) = cached.1 {
                if checked_at.elapsed() < Duration::from_secs(20) {
                    return None;
                }
            }
        }
        let detected = detect_antigravity_executable();
        let mut st = self.inner.lock().unwrap();
        st.cached_agy_exe = detected.clone();
        st.cached_agy_exe_checked_at = Some(Instant::now());
        detected
    }

    pub fn invalidate_detected_agy_exe_cache(&self) {
        let mut st = self.inner.lock().unwrap();
        st.cached_agy_exe = None;
        st.cached_agy_exe_checked_at = None;
    }

    pub fn resolve_active_harness_locked(&self, st: &mut InnerState) -> String {
        let running = &st.probe.running;
        if let Some(ref fg) = st.debounced_fg {
            if running.contains(fg) {
                st.last_active_harness = fg.clone();
                return fg.clone();
            }
        }
        if let Some(ref last) = st.last_focused_harness {
            if running.contains(last) {
                st.last_active_harness = last.clone();
                return last.clone();
            }
        }
        if let Some(first) = running.first() {
            st.last_active_harness = first.clone();
            return first.clone();
        }
        st.last_active_harness.clone()
    }

    pub fn sync_quota_warning_locked(&self, st: &mut InnerState) {
        if !matches!(st.sm.persistent_state(), "idle" | "warning") {
            return;
        }
        let ledger_snap = st.ledger.get_snapshot_cached();
        let agy_today = ledger_snap
            .by_harness
            .get("antigravity")
            .and_then(|b| b.today_tokens.total)
            .unwrap_or(0);
        let codex_today = ledger_snap
            .by_harness
            .get("codex")
            .and_then(|b| b.today_tokens.total)
            .unwrap_or(0);

        let mut vals: Vec<Option<f64>> = vec![
            compute_budget_remaining_percent(agy_today, st.config.agy_daily_token_budget),
            st.codex_quota.five_hour,
            st.codex_quota.weekly,
            compute_budget_remaining_percent(codex_today, st.config.codex_daily_token_budget),
        ];
        if st.config.manual_quota_enabled {
            vals.push(st.config.manual_five_hour);
            vals.push(st.config.manual_weekly);
        }
        if st.quota_adapter.snapshot.source == "cdp" {
            vals.push(st.quota_adapter.snapshot.five_hour);
            vals.push(st.quota_adapter.snapshot.weekly);
        }
        let low = vals
            .into_iter()
            .flatten()
            .any(|v| v.is_finite() && v <= 20.0);
        st.sm
            .set_persistent_state(if low { "warning" } else { "idle" });
    }

    pub fn current_ui_lang(&self) -> UiLang {
        let st = self.inner.lock().unwrap();
        UiLang::from_code(resolve_effective_ui_lang(&st.config, None))
    }

    pub fn build_snapshot(&self) -> SnapshotPayload {
        let mut st = self.inner.lock().unwrap();
        let theme = self.compute_theme_locked(&mut st);
        let char_id = resolve_active_character(&st.config, theme.is_night);
        let char_spec = if char_id == "plana" {
            Arc::clone(&st.spec_plana)
        } else {
            Arc::clone(&st.spec_arona)
        };
        let active_harness = self.resolve_active_harness_locked(&mut st);
        let current_state = st.sm.current_state();
        let persistent_state = st.sm.persistent_state().to_string();
        let update_state: UpdateState = read_update_state();
        let ui_lang = resolve_effective_ui_lang(&st.config, None);
        let dialogue_lang = resolve_effective_dialogue_lang(&st.config, None);
        let system_lang = resolve_system_dialogue_lang(None);
        let ledger_snap = st.ledger.get_snapshot_cached();

        SnapshotPayload {
            version: APP_VERSION,
            standalone: true,
            runtime_engine: "tauri-rust",
            is_portable: self.resources.is_portable,
            asset_token: self.asset_token.clone(),
            config: st.config.clone(),
            ui_lang,
            system_ui_lang: system_lang,
            dialogue_lang,
            system_dialogue_lang: system_lang,
            harnesses: HarnessSummaryPayload {
                running: st.probe.running.clone(),
                foreground: st.debounced_fg.clone(),
                active: active_harness,
                has_theme_conflict: theme.has_theme_conflict,
            },
            theme,
            state: current_state,
            persistent_state,
            character_spec: char_spec,
            quota_windows: st.quota_adapter.snapshot.clone(),
            codex_quota: st.codex_quota.clone(),
            update_state,
            ledger: ledger_snap,
            placement: st.last_placement.clone(),
        }
    }

    pub fn publish_snapshot(&self, app: &AppHandle) {
        let snap = self.build_snapshot();
        if let Some(win) = app.get_webview_window("widget") {
            let _ = win.emit("shittim-widget:snapshot", snap);
        }
    }

    /// 扫描三端本机只读日志（在全局 inner 锁外执行全部磁盘遍历/解压/解析，杜绝阻塞拖拽与穿透）
    pub fn scan_all_adapters(&self, app: &AppHandle) -> (usize, usize, usize) {
        self.scan_all_adapters_mode(app, true)
    }

    pub fn scan_all_adapters_mode(
        &self,
        app: &AppHandle,
        full_discovery: bool,
    ) -> (usize, usize, usize) {
        let needs_backfill = full_discovery && self.adapters.lock().unwrap().agy_adapter.needs_backfill();
        let missing_agy_sessions = if needs_backfill {
            let st = self.inner.lock().unwrap();
            st.ledger.antigravity_sessions_missing_model()
        } else {
            Vec::new()
        };

        let (all_events, counts, codex_quota_latest) = {
            let mut ad = self.adapters.lock().unwrap();
            let mut events = Vec::new();
            events.extend(ad.agy_adapter.scan_with_discovery(full_discovery));
            if needs_backfill {
                events.extend(
                    ad.agy_adapter
                        .scan_missing_sessions_once(&missing_agy_sessions),
                );
            }
            events.extend(ad.codex_adapter.scan_with_discovery(full_discovery));
            events.extend(ad.dsh_adapter.scan_with_discovery(full_discovery));
            let c = (
                ad.agy_adapter.last_file_count,
                ad.codex_adapter.last_file_count,
                ad.dsh_adapter.last_file_count,
            );
            let cq = ad.codex_adapter.quota_snapshot.clone();
            (events, c, cq)
        };

        let mut live_steps: Vec<StepNotifyPayload> = Vec::new();
        let mut changed = false;
        let mut wake_data = false;

        {
            let mut st = self.inner.lock().unwrap();
            if st.codex_quota.five_hour != codex_quota_latest.five_hour
                || st.codex_quota.weekly != codex_quota_latest.weekly
                || st.codex_quota.fetched_at != codex_quota_latest.fetched_at
            {
                st.codex_quota = codex_quota_latest;
                self.sync_quota_warning_locked(&mut st);
                changed = true;
            }

            let mut recorded_any = false;
            let mut had_live_agy_step = false;
            for ev in all_events {
                match ev {
                    AdapterEvent::Step { step, historical } => {
                        if let Some(rec) = st.ledger.record_step(&step) {
                            recorded_any = true;
                            changed = true;
                            if !historical {
                                if step.harness == "antigravity" {
                                    had_live_agy_step = true;
                                }
                                if st.sm.persistent_state() == "thinking" {
                                    st.sm.set_persistent_state("idle");
                                }
                                st.sm.handle_turn_success();
                                live_steps.push(StepNotifyPayload {
                                    harness: rec.harness,
                                    session_id: rec.session_id,
                                    step_index: rec.step_index,
                                    created_at: rec.timestamp,
                                    status: rec.status,
                                    input_tokens: rec.tokens.input,
                                    cache_read_tokens: rec.tokens.cache,
                                    output_tokens: rec.tokens.output,
                                    historical: false,
                                });
                            }
                        }
                    }
                    AdapterEvent::TurnRunning { historical, .. } => {
                        if !historical {
                            st.sm.set_persistent_state("thinking");
                            changed = true;
                        }
                    }
                    AdapterEvent::TurnIdle { historical, .. } => {
                        if !historical && st.sm.persistent_state() == "thinking" {
                            st.sm.set_persistent_state("idle");
                            changed = true;
                        }
                    }
                    AdapterEvent::TurnError { historical, .. } => {
                        if !historical {
                            st.sm.set_persistent_state("error");
                            changed = true;
                        }
                    }
                }
            }

            if recorded_any {
                // 仅更新内存脏标记与告警状态，由 20s 周期防抖与退出钩子批量原子落盘，消除每步重写数 MB SSD 写放大
                self.sync_quota_warning_locked(&mut st);
            }
            if had_live_agy_step && st.config.cdp_quota_enabled {
                st.step_refresh_due_at = Some(Instant::now() + Duration::from_millis(1200));
                wake_data = true;
            }
        }

        if wake_data {
            self.notify_data_loop();
        }
        if let Some(win) = app.get_webview_window("widget") {
            for s in live_steps {
                let _ = win.emit("shittim-widget:step", s);
            }
        }
        if changed {
            self.publish_snapshot(app);
        }
        counts
    }

    pub fn tick_quota(&self, app: &AppHandle, force: bool) {
        let (enabled, port, agy_running, prev_quota, prev_persistent, skip_by_backoff) = {
            let st = self.inner.lock().unwrap();
            let running = st.probe.running.iter().any(|h| h == "antigravity");
            let skip = !force
                && st
                    .cdp_next_retry_at
                    .map(|due| Instant::now() < due)
                    .unwrap_or(false);
            (
                st.config.cdp_quota_enabled,
                st.config.cdp_port,
                running,
                st.quota_adapter.snapshot.clone(),
                st.sm.persistent_state().to_string(),
                skip,
            )
        };

        // Antigravity 未运行时跳过 TCP 探测；若此前在线则先优雅关闭旧连接并切回 offline/cached 状态
        if enabled && !agy_running && !force {
            if !prev_quota.online {
                return;
            }
            let mut reader_adapter = HybridQuotaAdapter::default();
            {
                let mut st = self.inner.lock().unwrap();
                std::mem::swap(&mut st.quota_adapter, &mut reader_adapter);
            }
            let _ = reader_adapter.mark_offline();
            let changed = {
                let mut st = self.inner.lock().unwrap();
                std::mem::swap(&mut st.quota_adapter, &mut reader_adapter);
                self.sync_quota_warning_locked(&mut st);
                !prev_quota.same_business_state(&st.quota_adapter.snapshot)
                    || prev_persistent != st.sm.persistent_state()
            };
            if changed {
                self.publish_snapshot(app);
            }
            return;
        }

        if enabled && skip_by_backoff {
            return;
        }

        let mut reader_adapter = HybridQuotaAdapter::default();
        // 仅在持锁外执行网络/WS IO 阻塞调用，避免卡住 GUI 命令线程
        {
            let mut st = self.inner.lock().unwrap();
            std::mem::swap(&mut st.quota_adapter, &mut reader_adapter);
        }
        let next_snap = reader_adapter.tick(enabled, port);
        let changed = {
            let mut st = self.inner.lock().unwrap();
            std::mem::swap(&mut st.quota_adapter, &mut reader_adapter);
            if !enabled || next_snap.online {
                st.cdp_backoff_secs = 0;
                st.cdp_next_retry_at = None;
            } else {
                let next_secs = match st.cdp_backoff_secs {
                    0 => 30,
                    30 => 60,
                    60 => 120,
                    _ => 300,
                };
                st.cdp_backoff_secs = next_secs;
                st.cdp_next_retry_at = Some(Instant::now() + Duration::from_secs(next_secs));
            }
            self.sync_quota_warning_locked(&mut st);
            !prev_quota.same_business_state(&st.quota_adapter.snapshot)
                || prev_persistent != st.sm.persistent_state()
        };
        if changed {
            self.publish_snapshot(app);
        }
    }

    pub fn manual_refresh_quota(&self, app: &AppHandle) -> ManualRefreshResult {
        self.reset_cdp_backoff();
        self.scan_all_adapters_mode(app, true);
        let (enabled, port) = {
            let st = self.inner.lock().unwrap();
            (st.config.cdp_quota_enabled, st.config.cdp_port)
        };
        let mut reader_adapter = HybridQuotaAdapter::default();
        {
            let mut st = self.inner.lock().unwrap();
            std::mem::swap(&mut st.quota_adapter, &mut reader_adapter);
        }
        let lang = self.current_ui_lang();
        let res = reader_adapter.trigger_manual_refresh(enabled, port, lang);
        {
            let mut st = self.inner.lock().unwrap();
            std::mem::swap(&mut st.quota_adapter, &mut reader_adapter);
            if st.quota_adapter.snapshot.online {
                st.cdp_backoff_secs = 0;
                st.cdp_next_retry_at = None;
            }
            self.sync_quota_warning_locked(&mut st);
        }
        self.publish_snapshot(app);
        res
    }

    /// 返回值表示内部是否已触发并推送了彩蛋快照（供调用方避免重复发双倍快照）
    pub fn evaluate_multi_harness_reactions(&self, app: &AppHandle) -> bool {
        let egg_opt: Option<EasterEggPayload>;
        let should_quit: bool;

        {
            let mut st = self.inner.lock().unwrap();
            let theme = self.compute_theme_locked(&mut st);
            let char_id = resolve_active_character(&st.config, theme.is_night);
            let lang = resolve_effective_dialogue_lang(&st.config, None);
            let now_ms = chrono::Utc::now().timestamp_millis() as u64;
            let running = st.probe.running.clone();
            let egg_enabled = st.config.easter_egg_enabled;
            let egg_cooldown = st.config.easter_egg_cooldown_ms;

            // 直接借用台词树 &Value（通过拆借 MutexGuard 共享不交字段），彻底消除每拍 40KB+ 深克隆
            let empty_fallback = Value::Null;
            let inner = &mut *st;
            let spec_ref = inner
                .dialogue
                .get_character_spec_ref(char_id)
                .unwrap_or(&empty_fallback);
            egg_opt = inner.easter_egg.evaluate(
                &running,
                theme.has_theme_conflict,
                spec_ref,
                lang,
                egg_enabled,
                egg_cooldown,
                now_ms,
            );
            if let Some(ref egg) = egg_opt {
                st.sm.trigger_transient(&egg.state, 4200);
            }

            // 随三端自启且开启「全关自动退出」时，8 秒防抖退出
            should_quit = if st.config.auto_start_with_harnesses
                && st.config.auto_exit_when_harnesses_closed
                && st.config.display_mode == "host"
            {
                let any_target = running.iter().any(|h| match h.as_str() {
                    "antigravity" => st.config.auto_start_targets.antigravity,
                    "codex" => st.config.auto_start_targets.codex,
                    "deepseek" => st.config.auto_start_targets.deepseek,
                    _ => false,
                });
                if any_target {
                    st.had_running_target_harness = true;
                    st.auto_exit_armed_at = None;
                    false
                } else if st.had_running_target_harness {
                    let armed = *st.auto_exit_armed_at.get_or_insert_with(Instant::now);
                    armed.elapsed() >= Duration::from_secs(8)
                } else {
                    false
                }
            } else {
                st.auto_exit_armed_at = None;
                false
            };
        }

        let mut published = false;
        if let Some(egg) = egg_opt {
            if let Some(win) = app.get_webview_window("widget") {
                let _ = win.emit("shittim-widget:easter-egg", egg);
            }
            self.publish_snapshot(app);
            published = true;
        }

        if should_quit {
            self.mark_quitting_and_flush();
            app.exit(0);
        }
        published
    }

    pub fn sync_window_placement(&self, app: &AppHandle) {
        let Some(win) = app.get_webview_window("widget") else {
            return;
        };
        #[cfg(windows)]
        let hwnd = match win.hwnd() {
            Ok(h) => h.0 as isize,
            Err(_) => return,
        };
        #[cfg(windows)]
        let settings_focused = app
            .get_webview_window("settings")
            .and_then(|w| w.hwnd().ok())
            .map(|h| is_window_foreground_win32(h.0 as isize))
            .unwrap_or(false);
        #[cfg(not(windows))]
        let settings_focused = false;

        #[cfg(windows)]
        let dpi_scale = get_dpi_scale_win32(hwnd);
        #[cfg(not(windows))]
        let dpi_scale = win.scale_factor().unwrap_or(1.0);
        let mut st = self.inner.lock().unwrap();
        if st.drag.is_some() {
            return;
        }

        if !st.config.enabled {
            #[cfg(windows)]
            if is_window_visible_win32(hwnd) {
                hide_window_win32(hwnd);
                drop(st);
                self.notify_hit_tracker();
            }
            return;
        }

        let placed_rect: Option<ScreenRect> = if st.config.display_mode == "host" {
            #[cfg(windows)]
            let own_focused =
                st.context_menu_open || is_window_foreground_win32(hwnd) || settings_focused;
            #[cfg(not(windows))]
            let own_focused = st.context_menu_open || settings_focused;

            let mut hb = None;
            if st.probe.foreground_harness.is_some() {
                if let Some(fb) = st.probe.foreground_bounds {
                    if !fb.minimized && fb.width >= 320 && fb.height >= 240 {
                        st.last_host_bounds = Some(fb);
                        hb = Some(fb);
                    }
                }
            } else if own_focused {
                hb = st.last_host_bounds;
            }

            let Some(host_bounds) = hb else {
                #[cfg(windows)]
                if is_window_visible_win32(hwnd) {
                    hide_window_win32(hwnd);
                }
                return;
            };

            let anchor_logical =
                resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
            let target = compute_host_docked_bounds(
                host_bounds,
                &st.config,
                dpi_scale,
                Some(&anchor_logical),
            );
            #[cfg(windows)]
            {
                let need_move = get_window_rect_win32(hwnd)
                    .map(|old| {
                        (old.x - target.x).abs() > 1
                            || (old.y - target.y).abs() > 1
                            || (old.width - target.width).abs() > 1
                            || (old.height - target.height).abs() > 1
                    })
                    .unwrap_or(true);
                let visible = is_window_visible_win32(hwnd);
                if need_move || !visible {
                    set_window_bounds_no_activate(
                        hwnd,
                        target.x,
                        target.y,
                        target.width,
                        target.height,
                        true,
                        true,
                    );
                    if !visible {
                        self.notify_hit_tracker();
                    }
                }
            }
            Some(target)
        } else {
            let (lw, lh) = compute_window_dims_logical(st.config.scale);
            let w_phys = ((lw as f64) * dpi_scale).round() as i32;
            let h_phys = ((lh as f64) * dpi_scale).round() as i32;
            let anchor_logical =
                resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
            let anchor_phys = scale_anchor_to_phys(&anchor_logical, dpi_scale);
            let (placed, _) = clamp_rect_to_work_area_with_anchor(
                st.config.desktop_x,
                st.config.desktop_y,
                w_phys,
                h_phys,
                anchor_phys,
            );
            let always_top = st.config.always_on_top;
            #[cfg(windows)]
            {
                let need_move = get_window_rect_win32(hwnd)
                    .map(|old| {
                        (old.x - placed.x).abs() > 1
                            || (old.y - placed.y).abs() > 1
                            || (old.width - placed.width).abs() > 1
                            || (old.height - placed.height).abs() > 1
                    })
                    .unwrap_or(true);
                let visible = is_window_visible_win32(hwnd);
                if need_move || !visible {
                    set_window_bounds_no_activate(
                        hwnd,
                        placed.x,
                        placed.y,
                        placed.width,
                        placed.height,
                        always_top,
                        true,
                    );
                    if !visible {
                        self.notify_hit_tracker();
                    }
                }
            }
            Some(placed)
        };

        let placement_to_emit = if let Some(rect) = placed_rect {
            let anchor_logical =
                resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
            let anchor_phys = scale_anchor_to_phys(&anchor_logical, dpi_scale);
            let area = get_work_area_nearest(
                rect.x + anchor_phys.x + anchor_phys.width / 2,
                rect.y + anchor_phys.y + anchor_phys.height / 2,
            );
            let metrics = compute_placement_metrics(rect, area, &anchor_logical, dpi_scale);
            let changed = st
                .last_placement
                .as_ref()
                .map(|prev| placement_differs(prev, &metrics))
                .unwrap_or(true);
            if changed {
                st.last_placement = Some(metrics.clone());
                Some(metrics)
            } else {
                None
            }
        } else {
            None
        };
        drop(st);

        if let Some(metrics) = placement_to_emit {
            let _ = win.emit("shittim-widget:placement", metrics);
        }
    }

    pub fn update_hit_and_anchor(
        &self,
        app: &AppHandle,
        rects: Vec<LogicalRect>,
        anchor: Option<LogicalRect>,
    ) {
        let mut anchor_changed = false;
        let is_dragging;
        {
            let mut st = self.inner.lock().unwrap();
            st.hit_rects = rects;
            st.hit_rects_version = st.hit_rects_version.wrapping_add(1);
            is_dragging = st.drag.is_some();
            if let Some(next_raw) = anchor {
                let resolved = resolve_effective_anchor_logical(&st.config, Some(&next_raw));
                let differs = st
                    .anchor_rect
                    .as_ref()
                    .map(|prev| {
                        (prev.x - resolved.x).abs() > 1.5
                            || (prev.y - resolved.y).abs() > 1.5
                            || (prev.width - resolved.width).abs() > 1.5
                            || (prev.height - resolved.height).abs() > 1.5
                    })
                    .unwrap_or(true);
                if differs {
                    st.anchor_rect = Some(resolved);
                    anchor_changed = true;
                }
            }
        }
        self.notify_hit_tracker();
        if anchor_changed && !is_dragging {
            self.sync_window_placement(app);
        }
    }

    fn emit_placement_for_rect(&self, app: &AppHandle, rect: ScreenRect, dpi: f64) {
        let placement_to_emit = {
            let mut st = self.inner.lock().unwrap();
            let anchor_logical =
                resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
            let anchor_phys = scale_anchor_to_phys(&anchor_logical, dpi);
            let area = get_work_area_nearest(
                rect.x + anchor_phys.x + anchor_phys.width / 2,
                rect.y + anchor_phys.y + anchor_phys.height / 2,
            );
            let metrics = compute_placement_metrics(rect, area, &anchor_logical, dpi);
            let changed = st
                .last_placement
                .as_ref()
                .map(|prev| placement_differs(prev, &metrics))
                .unwrap_or(true);
            if changed {
                st.last_placement = Some(metrics.clone());
                Some(metrics)
            } else {
                None
            }
        };
        if let Some(metrics) = placement_to_emit {
            if let Some(win) = app.get_webview_window("widget") {
                let _ = win.emit("shittim-widget:placement", metrics);
            }
        }
    }

    pub fn apply_config_update(
        &self,
        app: &AppHandle,
        partial: &Value,
        persist: bool,
    ) -> SnapshotPayload {
        let prev_cdp_enabled;
        let prev_cdp_port;
        let prev_display_mode;
        let prev_ui_lang;
        let shortcuts_changed;

        {
            let mut st = self.inner.lock().unwrap();
            prev_cdp_enabled = st.config.cdp_quota_enabled;
            prev_cdp_port = st.config.cdp_port;
            prev_display_mode = st.config.display_mode.clone();
            prev_ui_lang = resolve_effective_ui_lang(&st.config, None);
            let prev_recall = st.config.recall_shortcut.clone();
            let prev_unblock = st.config.unblock_shortcut.clone();

            // 从桌面模式切换进宿主跟随模式前，若未记录过桌面坐标则先保存当前窗口位置
            let switching_to_host = partial
                .get("displayMode")
                .and_then(|v| v.as_str())
                == Some("host")
                && prev_display_mode == "desktop";
            let mut patch = partial.clone();
            if switching_to_host
                && st.config.desktop_x.is_none()
                && st.config.desktop_y.is_none()
            {
                #[cfg(windows)]
                if let Some(win) = app.get_webview_window("widget") {
                    if let Ok(h) = win.hwnd() {
                        if let Some(rc) = get_window_rect_win32(h.0 as isize) {
                            if let Some(obj) = patch.as_object_mut() {
                                obj.insert("desktopX".to_string(), serde_json::json!(rc.x));
                                obj.insert("desktopY".to_string(), serde_json::json!(rc.y));
                            }
                        }
                    }
                }
            }

            let next = merge_config(&st.config, &patch);
            let layout_changed = next.scale != st.config.scale
                || next.compact_bar_visible != st.config.compact_bar_visible;
            if layout_changed {
                st.anchor_rect = None;
            }
            shortcuts_changed =
                next.recall_shortcut != prev_recall || next.unblock_shortcut != prev_unblock;
            st.config = next;
            st.last_config_json = serde_json::to_string(&st.config).unwrap_or_default();
            if persist {
                write_config_file(&self.config_path, &st.config);
            }
            self.sync_quota_warning_locked(&mut st);
        }

        let (cdp_changed, ui_lang_changed) = {
            let st = self.inner.lock().unwrap();
            (
                st.config.cdp_quota_enabled != prev_cdp_enabled || st.config.cdp_port != prev_cdp_port,
                resolve_effective_ui_lang(&st.config, None) != prev_ui_lang,
            )
        };

        if shortcuts_changed {
            crate::menus::register_global_shortcuts(app, self);
        }
        if ui_lang_changed {
            crate::menus::refresh_system_tray(app, self);
        }
        self.notify_hit_tracker();
        self.sync_window_placement(app);
        let snap = self.build_snapshot();
        if let Some(win) = app.get_webview_window("widget") {
            let _ = win.emit("shittim-widget:snapshot", &snap);
        }

        if cdp_changed {
            self.reset_cdp_backoff();
            let core_clone = self.clone();
            let app_clone = app.clone();
            std::thread::spawn(move || core_clone.tick_quota(&app_clone, true));
        }

        snap
    }

    pub fn dock_widget(&self, app: &AppHandle, side: &str) {
        let mode = self.inner.lock().unwrap().config.display_mode.clone();
        if mode == "desktop" {
            let Some(win) = app.get_webview_window("widget") else {
                return;
            };
            let dpi = win.scale_factor().unwrap_or(1.0);
            let anchor_phys = {
                let st = self.inner.lock().unwrap();
                let anchor_logical =
                    resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
                scale_anchor_to_phys(&anchor_logical, dpi)
            };
            #[cfg(windows)]
            let cur_pt = win
                .hwnd()
                .ok()
                .and_then(|h| get_window_rect_win32(h.0 as isize))
                .map(|r| {
                    (
                        r.x + anchor_phys.x + anchor_phys.width / 2,
                        r.y + anchor_phys.y + anchor_phys.height / 2,
                    )
                })
                .unwrap_or((0, 0));
            #[cfg(not(windows))]
            let cur_pt = (0, 0);
            let area = get_work_area_nearest(cur_pt.0, cur_pt.1);
            let dx = if side == "left" {
                area.x - anchor_phys.x
            } else {
                area.x + area.width - (anchor_phys.x + anchor_phys.width)
            };
            let dy = area.y + area.height - (anchor_phys.y + anchor_phys.height);
            let _ = self.apply_config_update(
                app,
                &serde_json::json!({ "desktopX": dx, "desktopY": dy }),
                true,
            );
        } else {
            let _ = self.apply_config_update(
                app,
                &serde_json::json!({ "dockSide": side, "offsetX": 0, "offsetY": 0 }),
                true,
            );
        }
    }

    pub fn reset_widget_position(&self, app: &AppHandle) {
        let _ = self.apply_config_update(
            app,
            &serde_json::json!({
                "dockSide": "right",
                "offsetX": 0,
                "offsetY": 0,
                "desktopX": null,
                "desktopY": null
            }),
            true,
        );
    }

    pub fn recall_widget_window(&self, app: &AppHandle) {
        let _ = self.apply_config_update(
            app,
            &serde_json::json!({ "enabled": true, "clickThrough": false }),
            true,
        );
    }

    /// 处理拖拽与抚摸事件（强制使用 Win32 物理坐标避免高 DPI 拖拽漂移）
    pub fn handle_pointer(&self, app: &AppHandle, action: &str) -> Value {
        let Some(win) = app.get_webview_window("widget") else {
            return serde_json::json!({ "moved": false });
        };
        #[cfg(windows)]
        let hwnd = match win.hwnd() {
            Ok(h) => h.0 as isize,
            Err(_) => return serde_json::json!({ "moved": false }),
        };
        #[cfg(windows)]
        let dpi = get_dpi_scale_win32(hwnd);
        #[cfg(not(windows))]
        let dpi = win.scale_factor().unwrap_or(1.0);

        if action == "pet" {
            let triggered = {
                let mut st = self.inner.lock().unwrap();
                st.sm.handle_petting()
            };
            if triggered {
                self.publish_snapshot(app);
            }
            return serde_json::json!({ "moved": false });
        }

        if action == "down" {
            #[cfg(windows)]
            set_click_through_win32(hwnd, false);
            let Some((cx, cy)) = get_cursor_screen_pos() else {
                return serde_json::json!({ "moved": false });
            };
            #[cfg(windows)]
            let Some(orig_rect) = get_window_rect_win32(hwnd) else {
                return serde_json::json!({ "moved": false });
            };
            #[cfg(not(windows))]
            let orig_rect = ScreenRect {
                x: 0,
                y: 0,
                width: 324,
                height: 620,
            };
            {
                let mut st = self.inner.lock().unwrap();
                st.last_ignore_cursor = Some(false);
                st.drag = Some(DragSession {
                    start_x: cx,
                    start_y: cy,
                    orig_rect,
                    moved: false,
                });
                st.sm.handle_pointer_down();
            }
            self.notify_hit_tracker();
            self.publish_snapshot(app);
            return serde_json::json!({ "moved": false });
        }

        if action == "move" {
            let Some((cx, cy)) = get_cursor_screen_pos() else {
                return serde_json::json!({ "moved": false });
            };
            let move_target = {
                let mut st = self.inner.lock().unwrap();
                let display_mode = st.config.display_mode.clone();
                let last_host = st.last_host_bounds;
                let always_top = st.config.always_on_top || display_mode == "host";
                let anchor_logical =
                    resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
                let anchor_phys = scale_anchor_to_phys(&anchor_logical, dpi);
                let Some(ref mut drag) = st.drag else {
                    return serde_json::json!({ "moved": false });
                };
                let dx = cx - drag.start_x;
                let dy = cy - drag.start_y;
                let threshold = (7.0 * dpi).round();
                if !drag.moved && ((dx * dx + dy * dy) as f64).sqrt() <= threshold {
                    return serde_json::json!({ "moved": false });
                }
                let newly_dragged = !drag.moved;
                drag.moved = true;
                let mut nx = drag.orig_rect.x + dx;
                let mut ny = drag.orig_rect.y + dy;
                let w = drag.orig_rect.width;
                let h = drag.orig_rect.height;

                if display_mode == "host" {
                    if let Some(hb) = last_host {
                        let host_rect = ScreenRect {
                            x: hb.x,
                            y: hb.y,
                            width: hb.width,
                            height: hb.height,
                        };
                        let clamped =
                            clamp_window_in_bounds_by_anchor(nx, ny, host_rect, anchor_phys);
                        nx = clamped.0;
                        ny = clamped.1;
                    }
                }
                if newly_dragged {
                    st.sm.handle_drag_start();
                }
                (nx, ny, w, h, always_top, newly_dragged)
            };

            #[cfg(windows)]
            set_window_bounds_no_activate(
                hwnd,
                move_target.0,
                move_target.1,
                move_target.2,
                move_target.3,
                move_target.4,
                false,
            );
            self.emit_placement_for_rect(
                app,
                ScreenRect {
                    x: move_target.0,
                    y: move_target.1,
                    width: move_target.2,
                    height: move_target.3,
                },
                dpi,
            );
            if move_target.5 {
                self.publish_snapshot(app);
            }
            return serde_json::json!({ "moved": true });
        }

        if action == "up" || action == "cancel" {
            let finish_info = {
                let mut st = self.inner.lock().unwrap();
                let Some(drag) = st.drag.take() else {
                    return serde_json::json!({ "moved": false });
                };
                st.sm.handle_pointer_up();
                let anchor_logical =
                    resolve_effective_anchor_logical(&st.config, st.anchor_rect.as_ref());
                (
                    drag.moved,
                    st.config.display_mode.clone(),
                    st.config.snap_to_edge,
                    st.last_host_bounds,
                    scale_anchor_to_phys(&anchor_logical, dpi),
                )
            };

            if finish_info.0 {
                #[cfg(windows)]
                if let Some(b) = get_window_rect_win32(hwnd) {
                    let anchor_phys = finish_info.4;
                    let snap_px = (SNAP_THRESHOLD_LOGICAL * dpi).round() as i32;
                    if finish_info.1 == "host" {
                        if let Some(hb) = finish_info.3 {
                            let host_rect = ScreenRect {
                                x: hb.x,
                                y: hb.y,
                                width: hb.width,
                                height: hb.height,
                            };
                            let (nx, ny, dock_side) = snap_window_in_bounds_by_anchor(
                                b.x,
                                b.y,
                                host_rect,
                                anchor_phys,
                                snap_px,
                                finish_info.2,
                            );
                            let offset_x = (((hb.x + hb.width)
                                - (nx + anchor_phys.x + anchor_phys.width))
                                .max(0) as f64
                                / dpi)
                                .round() as i32;
                            let offset_y = (((hb.y + hb.height)
                                - (ny + anchor_phys.y + anchor_phys.height))
                                .max(0) as f64
                                / dpi)
                                .round() as i32;
                            let _ = self.apply_config_update(
                                app,
                                &serde_json::json!({
                                    "dockSide": dock_side,
                                    "offsetX": offset_x,
                                    "offsetY": offset_y
                                }),
                                true,
                            );
                        }
                    } else {
                        let area = get_work_area_nearest(
                            b.x + anchor_phys.x + anchor_phys.width / 2,
                            b.y + anchor_phys.y + anchor_phys.height / 2,
                        );
                        let (nx, ny, _) = snap_window_in_bounds_by_anchor(
                            b.x,
                            b.y,
                            area,
                            anchor_phys,
                            snap_px,
                            finish_info.2,
                        );
                        let _ = self.apply_config_update(
                            app,
                            &serde_json::json!({ "desktopX": nx, "desktopY": ny }),
                            true,
                        );
                    }
                }
            } else {
                self.publish_snapshot(app);
            }
            self.notify_hit_tracker();
            self.sync_window_placement(app);
            return serde_json::json!({ "moved": finish_info.0 });
        }

        serde_json::json!({ "moved": false })
    }
}
