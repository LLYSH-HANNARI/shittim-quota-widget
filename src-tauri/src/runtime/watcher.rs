use crate::runtime::paths::{is_pid_alive, spawn_detached, user_data_dir, widget_config_path};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

pub const WATCHER_MUTEX_NAME: &str = "Local\\ShittimQuotaWidget_Watcher_v2\0";
pub const AUTOSTART_REG_VALUE: &str = "ShittimQuotaWidgetWatcher";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct HarnessProbeSnapshot {
    pub running: Vec<String>,
    pub foreground_harness: Option<String>,
    pub foreground_pid: Option<u32>,
    pub foreground_bounds: Option<WindowBounds>,
}

/// 将进程可执行文件名映射为标准 Harness ID（严格白名单，排除后台沙箱/代理子进程）
#[cfg(test)]
pub fn classify_process_name(exe_name: &str) -> Option<&'static str> {
    let lower = exe_name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    match stem {
        "antigravity" | "antigravity ide" => Some("antigravity"),
        "codex" | "chatgpt" | "chatgpt-desktop" => Some("codex"),
        "deepseek harness" | "deepseek-harness" | "dsh" | "dsh-desktop" => Some("deepseek"),
        _ => None,
    }
}

/// 零堆分配 UTF-16 白名单分类（直接对 PROCESSENTRY32W.szExeFile 栈上 ASCII 小写匹配）
#[cfg(windows)]
fn classify_process_name_wide(buf: &[u16]) -> Option<&'static str> {
    let mut end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let mut start = 0usize;
    while start < end && buf[start] <= 0x20 {
        start += 1;
    }
    while end > start && buf[end - 1] <= 0x20 {
        end -= 1;
    }
    let slice = &buf[start..end];
    // 白名单最长项 "deepseek harness.exe" 仅 20 字节，超出必不匹配
    if slice.is_empty() || slice.len() > 24 {
        return None;
    }
    let mut ascii = [0u8; 24];
    for (i, &ch) in slice.iter().enumerate() {
        if ch > 0x7f {
            return None;
        }
        ascii[i] = (ch as u8).to_ascii_lowercase();
    }
    let mut len = slice.len();
    if len >= 4 && &ascii[len - 4..len] == b".exe" {
        len -= 4;
    }
    match &ascii[..len] {
        b"antigravity" | b"antigravity ide" => Some("antigravity"),
        b"codex" | b"chatgpt" | b"chatgpt-desktop" => Some("codex"),
        b"deepseek harness" | b"deepseek-harness" | b"dsh" | b"dsh-desktop" => Some("deepseek"),
        _ => None,
    }
}

#[cfg(windows)]
fn query_pid_harness_fast(pid: u32) -> Option<Option<&'static str>> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return Some(None);
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            // UIPI（管理员宿主进程）等导致无法打开时返回 None，提示调用方回退 Toolhelp32 快照
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        let slice = &buf[..(len as usize).min(buf.len())];
        let start = slice
            .iter()
            .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
            .map(|i| i + 1)
            .unwrap_or(0);
        let mut name_buf = [0u16; 260];
        let tail = &slice[start..];
        let copy_len = tail.len().min(name_buf.len() - 1);
        name_buf[..copy_len].copy_from_slice(&tail[..copy_len]);
        name_buf[copy_len] = 0;
        Some(classify_process_name_wide(&name_buf))
    }
}

/// 快慢双轨三端探测状态机：600ms 仅查前台 PID（零全表枚举，兼容管理员宿主缓存），3000ms 全量 Toolhelp32 刷新在线掩码
#[derive(Default)]
pub struct HarnessProber {
    last_full_scan: Option<Instant>,
    running_mask: u8,
    pid_cache: std::collections::HashMap<u32, &'static str>,
}

impl HarnessProber {
    #[cfg(windows)]
    fn refresh_full_process_table(&mut self) {
        use std::mem::size_of;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };

        self.running_mask = 0;
        self.pid_cache.clear();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap != INVALID_HANDLE_VALUE && !snap.is_null() {
                let mut entry: PROCESSENTRY32W = std::mem::zeroed();
                entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
                if Process32FirstW(snap, &mut entry) != 0 {
                    loop {
                        if let Some(harness) = classify_process_name_wide(&entry.szExeFile) {
                            match harness {
                                "antigravity" => self.running_mask |= 1,
                                "codex" => self.running_mask |= 2,
                                "deepseek" => self.running_mask |= 4,
                                _ => {}
                            }
                            self.pid_cache.insert(entry.th32ProcessID, harness);
                        }
                        if Process32NextW(snap, &mut entry) == 0 {
                            break;
                        }
                    }
                }
                CloseHandle(snap);
            }
        }
        self.last_full_scan = Some(Instant::now());
    }

    #[cfg(windows)]
    pub fn probe(&mut self, full_interval: Duration) -> HarnessProbeSnapshot {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        };

        let need_full = self
            .last_full_scan
            .map(|t| t.elapsed() >= full_interval)
            .unwrap_or(true);
        if need_full {
            self.refresh_full_process_table();
        }

        unsafe {
            let fg_hwnd = GetForegroundWindow();
            let mut fg_pid_cand: u32 = 0;
            if !fg_hwnd.is_null() {
                GetWindowThreadProcessId(fg_hwnd, &mut fg_pid_cand);
            }

            let mut fg_matched: Option<&'static str> = if fg_pid_cand != 0 {
                if let Some(&h) = self.pid_cache.get(&fg_pid_cand) {
                    Some(h)
                } else if need_full {
                    None
                } else {
                    match query_pid_harness_fast(fg_pid_cand) {
                        Some(Some(h)) => {
                            self.pid_cache.insert(fg_pid_cand, h);
                            let bit = match h {
                                "antigravity" => 1,
                                "codex" => 2,
                                "deepseek" => 4,
                                _ => 0,
                            };
                            if (self.running_mask & bit) == 0 {
                                self.running_mask |= bit;
                            }
                            Some(h)
                        }
                        Some(None) => None,
                        None => {
                            // 管理员权限等场景 OpenProcess 失败时回退单次 Toolhelp32，确保不丢失宿主跟随
                            self.refresh_full_process_table();
                            self.pid_cache.get(&fg_pid_cand).copied()
                        }
                    }
                }
            } else {
                None
            };

            let mut running = Vec::with_capacity(3);
            if (self.running_mask & 1) != 0 {
                running.push("antigravity".to_string());
            }
            if (self.running_mask & 2) != 0 {
                running.push("codex".to_string());
            }
            if (self.running_mask & 4) != 0 {
                running.push("deepseek".to_string());
            }

            let mut fg_harness = None;
            let mut fg_pid = None;
            let mut fg_bounds = None;

            if let Some(h) = fg_matched.take() {
                fg_harness = Some(h.to_string());
                fg_pid = Some(fg_pid_cand);
                let mut rect: RECT = std::mem::zeroed();
                if !fg_hwnd.is_null() && GetWindowRect(fg_hwnd, &mut rect) != 0 {
                    let minimized = IsIconic(fg_hwnd) != 0;
                    fg_bounds = Some(WindowBounds {
                        x: rect.left,
                        y: rect.top,
                        width: (rect.right - rect.left).max(0),
                        height: (rect.bottom - rect.top).max(0),
                        minimized,
                    });
                }
            }

            HarnessProbeSnapshot {
                running,
                foreground_harness: fg_harness,
                foreground_pid: fg_pid,
                foreground_bounds: fg_bounds,
            }
        }
    }

    #[cfg(not(windows))]
    pub fn probe(&mut self, _full_interval: Duration) -> HarnessProbeSnapshot {
        HarnessProbeSnapshot::default()
    }
}

#[cfg(windows)]
pub fn probe_harnesses() -> HarnessProbeSnapshot {
    let mut prober = HarnessProber::default();
    prober.probe(Duration::ZERO)
}

#[cfg(not(windows))]
pub fn probe_harnesses() -> HarnessProbeSnapshot {
    HarnessProbeSnapshot::default()
}

/// 直接进程内查询窗口 DPI 缩放系数（约 15ns，避免在 32ms 后台线程调用 tao::scale_factor 阻塞 UI 事件泵）
#[cfg(windows)]
pub fn get_dpi_scale_win32(hwnd_raw: isize) -> f64 {
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if hwnd.is_null() {
        return 1.0;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        (dpi as f64) / 96.0
    }
}

#[cfg(not(windows))]
pub fn get_dpi_scale_win32(_hwnd_raw: isize) -> f64 {
    1.0
}

/// 获取全局鼠标物理坐标（微秒级开销，无需安装任何全局低级钩子）
#[cfg(windows)]
pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        if GetCursorPos(&mut pt) != 0 {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
    None
}

/// 获取指定物理点所在显示器的可用工作区（扣除任务栏，物理像素坐标）
#[cfg(windows)]
pub fn get_work_area_nearest(x: i32, y: i32) -> ScreenRect {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };

    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if !mon.is_null() {
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut info) != 0 {
                let rc = info.rcWork;
                return ScreenRect {
                    x: rc.left,
                    y: rc.top,
                    width: (rc.right - rc.left).max(320),
                    height: (rc.bottom - rc.top).max(240),
                };
            }
        }
    }
    ScreenRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    }
}

#[cfg(not(windows))]
pub fn get_work_area_nearest(_x: i32, _y: i32) -> ScreenRect {
    ScreenRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    }
}

/// 纯净 Win32 零闪烁鼠标穿透切换：
/// 永久保留 WS_EX_LAYERED，仅翻转 WS_EX_TRANSPARENT 单个 bit；
/// 彻底绕开 tao::set_ignore_cursor_events 导致的 SW_HIDE / SWP_FRAMECHANGED / 反复增删 WS_EX_LAYERED 闪烁。
#[cfg(windows)]
pub fn set_click_through_win32(hwnd_raw: isize, ignore: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let base = cur | WS_EX_LAYERED;
        let next = if ignore {
            base | WS_EX_TRANSPARENT
        } else {
            base & !WS_EX_TRANSPARENT
        };
        if next != cur {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize);
        }
    }
}

#[cfg(not(windows))]
pub fn set_click_through_win32(_hwnd_raw: isize, _ignore: bool) {}

/// Win32 无激活、物理像素级窗口定位（跟随时绝不抢夺宿主 IDE 焦点）
#[cfg(windows)]
pub fn set_window_bounds_no_activate(
    hwnd_raw: isize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    always_on_top: bool,
    show_if_hidden: bool,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSENDCHANGING,
        SW_SHOWNOACTIVATE,
    };
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if hwnd.is_null() {
        return;
    }
    let z_order = if always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            z_order,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        );
        if show_if_hidden && !is_window_visible_win32(hwnd_raw) {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

#[cfg(windows)]
pub fn hide_window_win32(hwnd_raw: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if !hwnd.is_null() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(windows)]
pub fn get_window_rect_win32(hwnd_raw: isize) -> Option<ScreenRect> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if hwnd.is_null() {
        return None;
    }
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) != 0 {
            Some(ScreenRect {
                x: rect.left,
                y: rect.top,
                width: (rect.right - rect.left).max(0),
                height: (rect.bottom - rect.top).max(0),
            })
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn is_window_visible_win32(hwnd_raw: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if hwnd.is_null() {
        return false;
    }
    unsafe { IsWindowVisible(hwnd) != 0 }
}

#[cfg(windows)]
pub fn is_window_foreground_win32(hwnd_raw: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let hwnd = hwnd_raw as *mut core::ffi::c_void;
    if hwnd.is_null() {
        return false;
    }
    unsafe { GetForegroundWindow() == hwnd }
}

/// 守望进程单实例互斥锁
#[cfg(windows)]
pub struct WatcherMutexGuard {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Drop for WatcherMutexGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
pub fn try_acquire_watcher_mutex() -> Option<WatcherMutexGuard> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let wide: Vec<u16> = WATCHER_MUTEX_NAME.encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 1, wide.as_ptr());
        if handle.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(WatcherMutexGuard { handle })
    }
}

#[cfg(not(windows))]
pub struct WatcherMutexGuard;

#[cfg(not(windows))]
pub fn try_acquire_watcher_mutex() -> Option<WatcherMutexGuard> {
    Some(WatcherMutexGuard)
}

#[derive(Debug, Clone)]
struct WatcherPrefs {
    auto_start_enabled: bool,
    targets: Vec<String>,
}

type FileStamp = (u64, u128);

fn read_file_stamp(path: &std::path::Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

fn read_watcher_prefs_cached(cache: &mut Option<(Option<FileStamp>, WatcherPrefs)>) -> WatcherPrefs {
    let default_targets = vec![
        "antigravity".to_string(),
        "codex".to_string(),
        "deepseek".to_string(),
    ];
    let Ok(cfg_path) = widget_config_path() else {
        return WatcherPrefs {
            auto_start_enabled: false,
            targets: default_targets,
        };
    };
    let stamp = read_file_stamp(&cfg_path);
    if let Some((cached_stamp, ref cached_prefs)) = cache {
        if *cached_stamp == stamp {
            return cached_prefs.clone();
        }
    }
    let parsed = match fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
    {
        Some(val) => {
            let auto_start_enabled = val
                .get("autoStartWithHarnesses")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut targets = Vec::new();
            if let Some(obj) = val.get("autoStartTargets").and_then(|v| v.as_object()) {
                for key in ["antigravity", "codex", "deepseek"] {
                    if obj.get(key).and_then(|v| v.as_bool()).unwrap_or(true) {
                        targets.push(key.to_string());
                    }
                }
            } else {
                targets = default_targets;
            }
            WatcherPrefs {
                auto_start_enabled,
                targets,
            }
        }
        None => WatcherPrefs {
            auto_start_enabled: false,
            targets: default_targets,
        },
    };
    *cache = Some((stamp, parsed.clone()));
    parsed
}

pub fn write_app_lock() {
    if let Ok(dir) = user_data_dir() {
        let _ = fs::create_dir_all(&dir);
        let lock = dir.join(".app.lock");
        let body = serde_json::json!({
            "pid": std::process::id(),
            "startedAt": chrono::Utc::now().timestamp_millis(),
            "runtime": "tauri-rust",
        });
        let _ = fs::write(lock, body.to_string());
    }
}

pub fn clear_app_lock() {
    if let Ok(dir) = user_data_dir() {
        let lock = dir.join(".app.lock");
        if let Ok(raw) = fs::read_to_string(&lock) {
            let own = serde_json::from_str::<serde_json::Value>(&raw)
                .ok()
                .and_then(|v| v.get("pid").and_then(|p| p.as_u64()))
                .map(|p| p as u32 == std::process::id())
                .unwrap_or(false);
            if own {
                let _ = fs::remove_file(lock);
            }
        }
    }
}

fn is_widget_app_running_cached(cached_pid: &mut Option<u32>) -> bool {
    if let Some(pid) = *cached_pid {
        if pid > 0 && is_pid_alive(pid) {
            return true;
        }
        *cached_pid = None;
    }
    let Ok(data_dir) = user_data_dir() else {
        return false;
    };
    let lock_path = data_dir.join(".app.lock");
    let Ok(raw) = fs::read_to_string(&lock_path) else {
        return false;
    };
    let pid_opt = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v.get("pid").and_then(|p| p.as_u64()))
        .or_else(|| raw.trim().parse::<u64>().ok());

    if let Some(pid) = pid_opt {
        if pid > 0 && is_pid_alive(pid as u32) {
            *cached_pid = Some(pid as u32);
            return true;
        }
    }
    false
}

/// 单二进制二合一纯 Rust 守望循环（约 3MB 内存，完全不初始化 WebView2）
pub fn run_watch_harnesses(interval_secs: u64) -> Result<()> {
    let Some(_guard) = try_acquire_watcher_mutex() else {
        return Ok(());
    };
    let cur_exe = std::env::current_exe().context("无法获取自身可执行路径")?;
    let poll = Duration::from_secs(interval_secs.clamp(1, 30));
    let mut last_launch = Instant::now() - Duration::from_secs(60);
    let mut prefs_cache: Option<(Option<FileStamp>, WatcherPrefs)> = None;
    let mut cached_widget_pid: Option<u32> = None;

    loop {
        let prefs = read_watcher_prefs_cached(&mut prefs_cache);
        if !prefs.auto_start_enabled {
            break;
        }

        // 先做 O(1) 挂件进程存活检查：挂件已在运行时直接跳过全量进程快照枚举
        if !prefs.targets.is_empty()
            && last_launch.elapsed() >= Duration::from_secs(6)
            && !is_widget_app_running_cached(&mut cached_widget_pid)
        {
            let snap = probe_harnesses();
            let any_target = snap
                .running
                .iter()
                .any(|h| prefs.targets.iter().any(|t| t == h));
            if any_target && spawn_detached(&cur_exe, &["--from-watcher"]).is_ok() {
                last_launch = Instant::now();
            }
        }
        thread::sleep(poll);
    }

    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutostartStatus {
    pub ok: bool,
    pub enabled: bool,
    pub command: Option<String>,
    pub watcher_spawned: bool,
}

#[cfg(windows)]
pub fn configure_autostart(enable: Option<bool>) -> Result<AutostartStatus> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_path = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    if let Some(flag) = enable {
        let key = hkcu
            .open_subkey_with_flags(run_path, KEY_READ | KEY_WRITE)
            .context("打开 Windows 当前用户启动项注册表失败")?;
        if flag {
            let cur_exe = std::env::current_exe().context("无法获取程序可执行路径")?;
            let cmd_str = format!("\"{}\" --watch-harnesses", cur_exe.display());
            key.set_value(AUTOSTART_REG_VALUE, &cmd_str)?;
            let spawned = spawn_detached(&cur_exe, &["--watch-harnesses"]).is_ok();
            return Ok(AutostartStatus {
                ok: true,
                enabled: true,
                command: Some(cmd_str),
                watcher_spawned: spawned,
            });
        } else {
            let _ = key.delete_value(AUTOSTART_REG_VALUE);
            return Ok(AutostartStatus {
                ok: true,
                enabled: false,
                command: None,
                watcher_spawned: false,
            });
        }
    }

    let key = hkcu.open_subkey_with_flags(run_path, KEY_READ).ok();
    let existing: Option<String> = key.and_then(|k| k.get_value(AUTOSTART_REG_VALUE).ok());
    Ok(AutostartStatus {
        ok: true,
        enabled: existing.is_some(),
        command: existing,
        watcher_spawned: false,
    })
}

#[cfg(not(windows))]
pub fn configure_autostart(enable: Option<bool>) -> Result<AutostartStatus> {
    Ok(AutostartStatus {
        ok: true,
        enabled: enable.unwrap_or(false),
        command: None,
        watcher_spawned: false,
    })
}

/// 退避清理便携版原地更新留下的 .exe.old 文件
pub fn cleanup_old_binary(old_path: &Path) {
    for _ in 0..20 {
        if !old_path.exists() {
            return;
        }
        if fs::remove_file(old_path).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(250));
    }
}
