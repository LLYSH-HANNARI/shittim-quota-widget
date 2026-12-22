use crate::paths::{is_pid_alive, user_data_dir, widget_config_path};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use crate::paths::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

pub const WATCHER_MUTEX_NAME: &str = "Local\\ShittimQuotaWidget_Watcher_v2\0";
pub const AUTOSTART_REG_VALUE: &str = "ShittimQuotaWidgetWatcher";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HarnessProbeSnapshot {
    pub running: Vec<String>,
    pub foreground_harness: Option<String>,
    pub foreground_pid: Option<u32>,
    pub foreground_bounds: Option<WindowBounds>,
}

/// 将进程可执行文件名映射为标准 Harness ID（严格白名单，排除后台沙箱/代理子进程）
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

#[cfg(windows)]
fn wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(windows)]
pub fn probe_harnesses() -> HarnessProbeSnapshot {
    use std::collections::HashMap;
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, RECT};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    };

    let mut running_set: BTreeSet<String> = BTreeSet::new();
    let mut pid_to_harness: HashMap<u32, &'static str> = HashMap::new();

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap != INVALID_HANDLE_VALUE && !snap.is_null() {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let name = wide_to_string(&entry.szExeFile);
                    if let Some(harness) = classify_process_name(&name) {
                        running_set.insert(harness.to_string());
                        pid_to_harness.insert(entry.th32ProcessID, harness);
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }

        let mut fg_harness = None;
        let mut fg_pid = None;
        let mut fg_bounds = None;

        let hwnd = GetForegroundWindow();
        if !hwnd.is_null() {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if let Some(&h) = pid_to_harness.get(&pid) {
                fg_harness = Some(h.to_string());
                fg_pid = Some(pid);
                let mut rect: RECT = std::mem::zeroed();
                if GetWindowRect(hwnd, &mut rect) != 0 {
                    let minimized = IsIconic(hwnd) != 0;
                    fg_bounds = Some(WindowBounds {
                        x: rect.left,
                        y: rect.top,
                        width: (rect.right - rect.left).max(0),
                        height: (rect.bottom - rect.top).max(0),
                        minimized,
                    });
                }
            }
        }

        HarnessProbeSnapshot {
            running: running_set.into_iter().collect(),
            foreground_harness: fg_harness,
            foreground_pid: fg_pid,
            foreground_bounds: fg_bounds,
        }
    }
}

#[cfg(not(windows))]
pub fn probe_harnesses() -> HarnessProbeSnapshot {
    let mut running_set: BTreeSet<String> = BTreeSet::new();
    if let Ok(out) = Command::new("ps").args(["-ax", "-o", "comm="]).output() {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let base = Path::new(line.trim())
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if let Some(h) = classify_process_name(base) {
                running_set.insert(h.to_string());
            }
        }
    }
    HarnessProbeSnapshot {
        running: running_set.into_iter().collect(),
        foreground_harness: None,
        foreground_pid: None,
        foreground_bounds: None,
    }
}

/// 持续以 NDJSON 流输出三端运行状态与前台焦点信息（仅在状态变化或每 5 秒心跳时写出）
pub fn run_monitor_stream(interval_ms: u64) -> Result<()> {
    let tick = Duration::from_millis(interval_ms.clamp(250, 5000));
    let mut last_serialized = String::new();
    let mut last_emit = Instant::now() - Duration::from_secs(60);
    let mut stdout = io::stdout();

    loop {
        let snap = probe_harnesses();
        let line = serde_json::to_string(&snap)?;
        if line != last_serialized || last_emit.elapsed() >= Duration::from_secs(5) {
            if writeln!(stdout, "{line}").is_err() || stdout.flush().is_err() {
                break;
            }
            last_serialized = line;
            last_emit = Instant::now();
        }
        thread::sleep(tick);
    }
    Ok(())
}

/// 尝试获取守望进程单实例互斥锁；若已有守望在运行返回 None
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

fn read_watcher_prefs() -> WatcherPrefs {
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
    let Ok(raw) = fs::read_to_string(&cfg_path) else {
        return WatcherPrefs {
            auto_start_enabled: false,
            targets: default_targets,
        };
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return WatcherPrefs {
            auto_start_enabled: false,
            targets: default_targets,
        };
    };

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

pub fn is_widget_app_running() -> bool {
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
            return true;
        }
    }
    false
}

/// 解析独立 Electron 挂件启动路径（优先显式参数 -> 同级/上级打包产物 -> 默认安装路径）
pub fn resolve_widget_app_exe(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }
    if let Ok(cur) = std::env::current_exe() {
        // 打包后布局：<install>/resources/bin/ag-shittim-quota-widget.exe -> <install>/Shittim Quota Widget.exe
        if let Some(app_root) = cur.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let cand = app_root.join("Shittim Quota Widget.exe");
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    if let Some(local) = dirs::data_local_dir() {
        for cand in [
            local.join("Programs").join("Shittim Quota Widget").join("Shittim Quota Widget.exe"),
            local.join("ShittimQuotaWidget").join("Shittim Quota Widget.exe"),
        ] {
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    None
}

fn spawn_widget_from_watcher(app_exe: &Path, dev_repo: Option<&Path>) -> Result<()> {
    let mut cmd = Command::new(app_exe);
    if let Some(repo) = dev_repo {
        cmd.arg(repo).arg("--dev");
    }
    cmd.arg("--from-watcher")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW | 0x0000_0200);
    }
    cmd.spawn()
        .with_context(|| format!("守望进程拉起挂件 {} 失败", app_exe.display()))?;
    Ok(())
}

/// 极轻后台守望守护进程（约 3MB 内存）：仅在检测到勾选 Harness 运行且挂件未启动时拉起
pub fn run_watch_harnesses(
    app_exe_opt: Option<&Path>,
    dev_repo_opt: Option<&Path>,
    interval_secs: u64,
) -> Result<()> {
    let Some(_guard) = try_acquire_watcher_mutex() else {
        // 已有守望实例在运行，静默退出绝不重复驻留
        return Ok(());
    };

    let poll = Duration::from_secs(interval_secs.clamp(1, 30));
    let mut last_launch = Instant::now() - Duration::from_secs(60);

    loop {
        let prefs = read_watcher_prefs();
        if !prefs.auto_start_enabled {
            // 用户关闭了「随 Harness 自动启动」，优雅退出守护释放资源
            break;
        }

        if !prefs.targets.is_empty() && last_launch.elapsed() >= Duration::from_secs(6) {
            let snap = probe_harnesses();
            let any_target_running = snap
                .running
                .iter()
                .any(|h| prefs.targets.iter().any(|t| t == h));

            if any_target_running && !is_widget_app_running() {
                if let Some(exe) = resolve_widget_app_exe(app_exe_opt) {
                    if spawn_widget_from_watcher(&exe, dev_repo_opt).is_ok() {
                        last_launch = Instant::now();
                    }
                }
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
pub fn configure_autostart(
    enable: Option<bool>,
    app_exe: Option<&Path>,
    dev_repo: Option<&Path>,
) -> Result<AutostartStatus> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run_path = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    if let Some(flag) = enable {
        let key = hkcu
            .open_subkey_with_flags(run_path, KEY_READ | KEY_WRITE)
            .context("打开 Windows 当前用户启动项注册表失败")?;
        if flag {
            let cur_exe = std::env::current_exe().context("无法获取引擎可执行路径")?;
            let mut cmd_str = format!("\"{}\" watch-harnesses", cur_exe.display());
            if let Some(app) = resolve_widget_app_exe(app_exe).or_else(|| app_exe.map(|p| p.to_path_buf())) {
                cmd_str.push_str(&format!(" --app-exe \"{}\"", app.display()));
            }
            if let Some(repo) = dev_repo {
                cmd_str.push_str(&format!(" --dev-repo \"{}\"", repo.display()));
            }
            key.set_value(AUTOSTART_REG_VALUE, &cmd_str)?;

            // 立即后台拉起守望（内部自带单实例互斥锁，不会重复驻留）
            let mut child = Command::new(&cur_exe);
            child.arg("watch-harnesses");
            if let Some(app) = resolve_widget_app_exe(app_exe).or_else(|| app_exe.map(|p| p.to_path_buf())) {
                child.arg("--app-exe").arg(app);
            }
            if let Some(repo) = dev_repo {
                child.arg("--dev-repo").arg(repo);
            }
            child
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | 0x0000_0200);
            let spawned = child.spawn().is_ok();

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
pub fn configure_autostart(
    enable: Option<bool>,
    _app_exe: Option<&Path>,
    _dev_repo: Option<&Path>,
) -> Result<AutostartStatus> {
    Ok(AutostartStatus {
        ok: true,
        enabled: enable.unwrap_or(false),
        command: None,
        watcher_spawned: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_real_harness_executables_and_reject_helpers() {
        assert_eq!(classify_process_name("Antigravity.exe"), Some("antigravity"));
        assert_eq!(classify_process_name("Antigravity IDE.exe"), Some("antigravity"));
        assert_eq!(classify_process_name("Codex.exe"), Some("codex"));
        assert_eq!(classify_process_name("ChatGPT.exe"), Some("codex"));
        assert_eq!(classify_process_name("chatgpt-desktop.exe"), Some("codex"));
        assert_eq!(classify_process_name("DeepSeek Harness.exe"), Some("deepseek"));
        assert_eq!(classify_process_name("dsh-desktop.exe"), Some("deepseek"));
        assert_eq!(classify_process_name("dsh"), Some("deepseek"));

        // 后台沙箱/代理辅助进程不应误判为已打开 Harness 主程序
        assert_eq!(classify_process_name("codex-windows-sandbox-service.exe"), None);
        assert_eq!(classify_process_name("codex-chrome-native-host.exe"), None);
        assert_eq!(classify_process_name("codex-command-runner.exe"), None);
        assert_eq!(classify_process_name("chrome.exe"), None);
        assert_eq!(classify_process_name("explorer.exe"), None);
    }

    #[test]
    fn probe_harnesses_returns_sorted_unique_list() {
        let snap = probe_harnesses();
        let mut sorted = snap.running.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(snap.running, sorted);
    }
}
