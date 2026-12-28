//! 零外部凭据本机 CDP（Chrome DevTools Protocol）只读额度适配器
//!
//! 安全边界：
//! 1. 严格锁定 ws://127.0.0.1:<port>/ 或 ws://localhost:<port>/ 本机回环连接；
//! 2. 绝不触碰 OAuth Token / Cookie / 聊天正文；
//! 3. 后台轮询严格只读页内原生 Gemini Models 额度缓存（5H / 1W）；
//! 4. 仅在用户主动手动刷新且无缓存时，尝试打开宿主 Settings -> Models 预热一次。

use anyhow::{bail, Result};
use serde_json::Value;
use std::fs;
use std::net::TcpStream;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const READ_QUOTA_JS: &str = r#"(async function(){
  const parseReset = (v) => {
    if (!v) return null;
    if (typeof v === "number" && Number.isFinite(v)) return v > 1e12 ? Math.round(v) : Math.round(v * 1000);
    if (typeof v === "string") {
      const s = v.trim();
      if (/^\d+$/.test(s)) { const n = Number(s); return n > 1e12 ? Math.round(n) : Math.round(n * 1000); }
      const ms = Date.parse(s);
      return Number.isFinite(ms) ? ms : null;
    }
    if (typeof v === "object" && v.seconds !== undefined) {
      const n = Number(v.seconds);
      if (Number.isFinite(n) && n > 0) return Math.round(n * 1000);
    }
    return null;
  };
  const extractGroup = (groups) => {
    const group = Array.isArray(groups) ? groups.find((g) => g && g.displayName === "Gemini Models") : null;
    if (!group) return null;
    const out = { fiveHour: null, weekly: null, fiveHourResetAt: null, weeklyResetAt: null, fetchedAt: Date.now(), cacheAvailable: true };
    for (const b of group.buckets || []) {
      const key = b && b.bucketId === "gemini-5h" ? "fiveHour" : b && b.bucketId === "gemini-weekly" ? "weekly" : null;
      const value = b && b.remaining && b.remaining.case === "remainingFraction"
        ? b.remaining.value
        : typeof (b && b.remainingFraction) === "number" ? b.remainingFraction : null;
      if (key && !b.disabled && typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= 1) {
        out[key] = Math.round(value * 1000) / 10;
        const reset = parseReset(b.resetTime || b.resetAt || b.resetTimestamp);
        if (reset) out[key + "ResetAt"] = reset;
      }
    }
    return out;
  };

  // 1. 优先免弹窗调用宿主已登录的 cloudCodeService.retrieveUserQuotaSummary（零界面打扰、不碰凭据）
  const trySvc = async (svc) => {
    const payload = await svc.retrieveUserQuotaSummary(undefined, false);
    return extractGroup(payload && payload.response ? payload.response.groups : payload && payload.groups);
  };
  try {
    if (typeof window !== "undefined" && window.__shittimQuotaSvc && typeof window.__shittimQuotaSvc.retrieveUserQuotaSummary === "function") {
      const hit = await trySvc(window.__shittimQuotaSvc);
      if (hit && (hit.fiveHour !== null || hit.weekly !== null)) return hit;
    }
  } catch (_) {
    if (typeof window !== "undefined") window.__shittimQuotaSvc = null;
  }

  try {
    if (typeof document !== "undefined") {
      const seenSvc = new Set();
      const nodes = document.querySelectorAll("body *");
      let scanned = 0;
      for (const el of nodes) {
        scanned += 1;
        if (scanned > 500) break;
        const fk = Object.keys(el).find((k) => k.startsWith("__reactFiber$"));
        if (!fk) continue;
        let fiber = el[fk];
        for (let i = 0; fiber && i < 60 && !seenSvc.has(fiber); fiber = fiber.return, i += 1) {
          seenSvc.add(fiber);
          const svc = fiber.memoizedProps && fiber.memoizedProps.value && fiber.memoizedProps.value.core && fiber.memoizedProps.value.core.cloudCodeService;
          if (!svc || typeof svc.retrieveUserQuotaSummary !== "function") continue;
          if (typeof window !== "undefined") window.__shittimQuotaSvc = svc;
          try {
            const hit = await trySvc(svc);
            if (hit && (hit.fiveHour !== null || hit.weekly !== null)) return hit;
          } catch (_) {
            if (typeof window !== "undefined" && window.__shittimQuotaSvc === svc) window.__shittimQuotaSvc = null;
          }
          break;
        }
      }
    }
  } catch (_) {}

  // 2. 回退读取页内原生 Models 缓存（兼容新版 nY/mFb 与旧版 pY/jFb 及 React Fiber state）
  const empty = { fiveHour: null, weekly: null, fetchedAt: null, cacheAvailable: false };
  let group = null;
  try {
    const groups = typeof nY !== "undefined" && Array.isArray(nY) ? nY : (typeof pY !== "undefined" && Array.isArray(pY) ? pY : []);
    group = groups.find((g) => g && g.displayName === "Gemini Models") || null;
  } catch (_) {}
  if (!group && typeof document !== "undefined") {
    const seen = new Set();
    const nodes = document.querySelectorAll("[role=dialog] *, #root *, body > div *");
    let scanned = 0;
    for (const el of nodes) {
      scanned += 1;
      if (scanned > 400) break;
      const fiberKey = Object.keys(el).find((k) => k.startsWith("__reactFiber$"));
      if (!fiberKey) continue;
      let fiber = el[fiberKey];
      for (let i = 0; fiber && i < 40; fiber = fiber.return, i += 1) {
        if (seen.has(fiber)) break;
        seen.add(fiber);
        for (let state = fiber.memoizedState, j = 0; state && j < 80; state = state.next, j += 1) {
          if (Array.isArray(state.memoizedState)) {
            const hit = state.memoizedState.find((g) => g && g.displayName === "Gemini Models");
            if (hit) { group = hit; break; }
          }
        }
        if (group) break;
      }
      if (group) break;
    }
  }
  const parsed = extractGroup(group ? [group] : []);
  if (!parsed) return empty;
  try {
    const ts = (typeof nY !== "undefined" && Array.isArray(nY) && typeof mFb === "number") ? mFb : (typeof jFb === "number" ? jFb : null);
    if (typeof ts === "number" && Number.isFinite(ts) && ts > 0 && ts <= Date.now() + 60000) {
      parsed.fetchedAt = ts;
    }
  } catch (_) {}
  return parsed;
})()"#;

const WARM_CLICK_SETTINGS_JS: &str = "(()=>{if(document.querySelector('[role=dialog]'))return;[...document.querySelectorAll('button')].find(b=>b.innerText&&b.innerText.trim()==='Settings')?.click();})()";
const WARM_CLICK_MODELS_JS: &str = "(()=>{[...document.querySelectorAll('[role=dialog] button')].find(b=>b.innerText&&b.innerText.trim()==='Models')?.click();})()";

#[derive(Debug, Clone, Default)]
pub struct CdpReadSample {
    pub connected: bool,
    pub cache_available: bool,
    pub five_hour: Option<f64>,
    pub weekly: Option<f64>,
    pub fetched_at: Option<i64>,
}

/// 严格校验只允许本机 127.0.0.1 或 localhost 的 ws:// URL
pub fn is_loopback_ws_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("ws://127.0.0.1:") {
        r
    } else if let Some(r) = lower.strip_prefix("ws://localhost:") {
        r
    } else {
        return false;
    };
    let Some((port_str, path)) = rest.split_once('/') else {
        return false;
    };
    !path.is_empty() && port_str.parse::<u16>().is_ok()
}

pub fn pick_antigravity_page_target(targets: &[Value]) -> Option<Value> {
    let pages: Vec<&Value> = targets
        .iter()
        .filter(|t| {
            let is_page = t.get("type").and_then(|v| v.as_str()) == Some("page");
            let ws_ok = t
                .get("webSocketDebuggerUrl")
                .and_then(|v| v.as_str())
                .map(is_loopback_ws_url)
                .unwrap_or(false);
            let title = t
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let not_self = !title.contains("shittim-quota-widget")
                && !title.contains("shittim chest")
                && !title.contains("shittim quota widget");
            is_page && ws_ok && not_self
        })
        .collect();

    if pages.is_empty() {
        return None;
    }

    let is_loopback_http = |u: &str| {
        let l = u.to_ascii_lowercase();
        l.starts_with("http://127.0.0.1:")
            || l.starts_with("http://localhost:")
            || l.starts_with("https://127.0.0.1:")
            || l.starts_with("https://localhost:")
    };

    pages
        .iter()
        .find(|t| {
            t.get("url")
                .and_then(|v| v.as_str())
                .map(is_loopback_http)
                .unwrap_or(false)
        })
        .or_else(|| {
            pages.iter().find(|t| {
                !t.get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .starts_with("devtools://")
            })
        })
        .or_else(|| pages.first())
        .map(|v| (*v).clone())
}

fn default_active_port_files() -> Vec<PathBuf> {
    let mut files = Vec::with_capacity(4);
    let mut push_unique = |p: PathBuf| {
        if !files.contains(&p) {
            files.push(p);
        }
    };
    if let Some(cfg) = dirs::config_dir() {
        // 优先 Antigravity 桌面端（含 Gemini Models 5H/1W 额度服务），其次 Antigravity IDE
        push_unique(cfg.join("Antigravity").join("DevToolsActivePort"));
        push_unique(cfg.join("Antigravity IDE").join("DevToolsActivePort"));
    }
    if let Some(home) = dirs::home_dir() {
        push_unique(
            home.join("AppData")
                .join("Roaming")
                .join("Antigravity")
                .join("DevToolsActivePort"),
        );
        push_unique(
            home.join("AppData")
                .join("Roaming")
                .join("Antigravity IDE")
                .join("DevToolsActivePort"),
        );
    }
    files
}

/// 从当前运行进程或常见安装位置自动探测 Antigravity 主程序完整路径
/// 优先级：环境变量 > Antigravity.exe（桌面端，含 Gemini Models 额度） > Antigravity IDE.exe
#[cfg(windows)]
pub fn detect_antigravity_executable() -> Option<PathBuf> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if let Ok(env_exe) = std::env::var("ANTIGRAVITY_EXE") {
        let p = PathBuf::from(env_exe.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    // 1. 优先从运行进程里寻找 Antigravity.exe（桌面端），备选 Antigravity IDE.exe
    let mut desktop_running: Option<PathBuf> = None;
    let mut ide_running: Option<PathBuf> = None;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap != INVALID_HANDLE_VALUE && !snap.is_null() {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                    if (name == "antigravity.exe" && desktop_running.is_none())
                        || (name == "antigravity ide.exe" && ide_running.is_none())
                    {
                        let proc_h =
                            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                        if !proc_h.is_null() {
                            let mut buf = [0u16; 1024];
                            let mut size = buf.len() as u32;
                            let ok = QueryFullProcessImageNameW(proc_h, 0, buf.as_mut_ptr(), &mut size) != 0;
                            CloseHandle(proc_h);
                            if ok && size > 0 {
                                let full = String::from_utf16_lossy(&buf[..size as usize]);
                                let p = PathBuf::from(full);
                                if p.is_file() {
                                    if name == "antigravity.exe" {
                                        desktop_running = Some(p);
                                        break;
                                    } else {
                                        ide_running = Some(p);
                                    }
                                }
                            }
                        }
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
    }
    if desktop_running.is_some() {
        return desktop_running;
    }

    // 2. 扫描常见安装目录（同样优先桌面端 Antigravity.exe，其次 Antigravity IDE.exe）
    let mut desktop_candidates: Vec<PathBuf> = Vec::new();
    let mut ide_candidates: Vec<PathBuf> = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        desktop_candidates.push(local.join("Programs").join("antigravity").join("Antigravity.exe"));
        desktop_candidates.push(local.join("Programs").join("Antigravity").join("Antigravity.exe"));
        desktop_candidates.push(local.join("Antigravity").join("Antigravity.exe"));
        ide_candidates.push(local.join("Programs").join("Antigravity IDE").join("Antigravity IDE.exe"));
        ide_candidates.push(local.join("Antigravity IDE").join("Antigravity IDE.exe"));
    }
    for drive in ["C:", "D:", "E:", "F:"] {
        desktop_candidates.push(PathBuf::from(format!("{drive}\\Program Files\\Antigravity\\Antigravity.exe")));
        desktop_candidates.push(PathBuf::from(format!("{drive}\\Antigravity\\Antigravity.exe")));
        ide_candidates.push(PathBuf::from(format!("{drive}\\Antigravity IDE\\Antigravity IDE.exe")));
        ide_candidates.push(PathBuf::from(format!("{drive}\\Program Files\\Antigravity IDE\\Antigravity IDE.exe")));
    }

    desktop_candidates
        .into_iter()
        .find(|p| p.is_file())
        .or(ide_running)
        .or_else(|| ide_candidates.into_iter().find(|p| p.is_file()))
}

#[cfg(not(windows))]
pub fn detect_antigravity_executable() -> Option<PathBuf> {
    None
}

/// 精确判断指定可执行文件名（如 "antigravity.exe"）是否正在运行，避免 Antigravity IDE.exe 误判
#[cfg(windows)]
pub fn is_exe_name_running(target_exe_name: &str) -> bool {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let want = target_exe_name.trim().to_ascii_lowercase();
    if want.is_empty() {
        return false;
    }
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                if name == want {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
pub fn is_exe_name_running(_target_exe_name: &str) -> bool {
    false
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutBackupEntry {
    pub path: String,
    pub original_arguments: String,
    pub target_path: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutPatchStatus {
    pub patched_count: usize,
    pub patched_paths: Vec<String>,
}

fn shortcut_backup_file() -> Option<PathBuf> {
    crate::runtime::paths::user_data_dir()
        .ok()
        .map(|d| d.join("shortcut-backup.json"))
}

pub fn read_shortcut_patch_status() -> ShortcutPatchStatus {
    let Some(path) = shortcut_backup_file() else {
        return ShortcutPatchStatus::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return ShortcutPatchStatus::default();
    };
    let Ok(entries) = serde_json::from_str::<Vec<ShortcutBackupEntry>>(&raw) else {
        return ShortcutPatchStatus::default();
    };
    let paths: Vec<String> = entries.into_iter().map(|e| e.path).collect();
    ShortcutPatchStatus {
        patched_count: paths.len(),
        patched_paths: paths,
    }
}

/// 一键修补桌面与开始菜单中现有的 Antigravity.exe 快捷方式（自动备份原参数，支持随时完整还原）
#[cfg(windows)]
pub fn patch_existing_antigravity_shortcuts(
    port: u16,
    lang: crate::runtime::i18n::UiLang,
) -> Result<ShortcutPatchStatus> {
    use crate::runtime::i18n;
    use crate::runtime::paths::{write_text_atomic, CREATE_NO_WINDOW};
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let backup_path =
        shortcut_backup_file().ok_or_else(|| anyhow::anyhow!(i18n::cdp_err_backup_path(lang)))?;
    let mut backups: Vec<ShortcutBackupEntry> = fs::read_to_string(&backup_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    // 桌面仅扫描顶层 .lnk（避免递归桌面子文件夹耗时），开始菜单限制深度 2，耗时 <0.3s
    let ps_script = format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
$ws = New-Object -ComObject WScript.Shell
$desktop = [Environment]::GetFolderPath('Desktop')
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$links = @()
if ($desktop -and (Test-Path $desktop)) {{
  $links += Get-ChildItem -Path $desktop -File -Filter '*.lnk'
}}
if ($startMenu -and (Test-Path $startMenu)) {{
  $links += Get-ChildItem -Path $startMenu -File -Filter '*.lnk'
  Get-ChildItem -Path $startMenu -Directory | ForEach-Object {{
    $links += Get-ChildItem -Path $_.FullName -File -Filter '*.lnk'
  }}
}}
$found = @()
foreach ($lnk in $links) {{
  if ($lnk.Name -like '*额度同步版*' -or $lnk.Name -like '*Quota Sync*' -or $lnk.Name -like '*クォータ同期*') {{ continue }}
  $sc = $ws.CreateShortcut($lnk.FullName)
  $tp = [string]$sc.TargetPath
  if (-not $tp) {{ continue }}
  $leaf = [System.IO.Path]::GetFileName($tp).ToLowerInvariant()
  if ($leaf -eq 'antigravity.exe') {{
    $orig = [string]$sc.Arguments
    $cleaned = ($orig -replace '(^|\s)--remote-debugging-port=\d+', '').Trim()
    $nextArgs = if ($cleaned) {{ "$cleaned --remote-debugging-port={port}" }} else {{ "--remote-debugging-port={port}" }}
    $sc.Arguments = $nextArgs
    $sc.Save()
    $found += [PSCustomObject]@{{ path = $lnk.FullName; originalArguments = $orig; targetPath = $tp }}
  }}
}}
$found | ConvertTo-Json -Compress -Depth 3"#
    );

    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &ps_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;

    if !out.status.success() {
        bail!("{}", i18n::cdp_err_patch_failed(lang));
    }

    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if stdout.is_empty() {
        bail!("{}", i18n::cdp_err_no_shortcuts_use_create(lang));
    }

    let parsed_val: Value = serde_json::from_str(&stdout)?;
    let list = if let Some(arr) = parsed_val.as_array() {
        arr.clone()
    } else if parsed_val.is_object() {
        vec![parsed_val]
    } else {
        Vec::new()
    };

    if list.is_empty() {
        bail!("{}", i18n::cdp_err_no_shortcuts(lang));
    }

    for item in list {
        let Ok(entry) = serde_json::from_value::<ShortcutBackupEntry>(item) else {
            continue;
        };
        // 仅在首次修补时记录原始 Arguments，避免二次修补覆盖掉真正的原始参数
        if !backups.iter().any(|b| b.path.eq_ignore_ascii_case(&entry.path)) {
            backups.push(entry);
        }
    }

    write_text_atomic(&backup_path, &serde_json::to_string_pretty(&backups)?)?;
    Ok(read_shortcut_patch_status())
}

#[cfg(not(windows))]
pub fn patch_existing_antigravity_shortcuts(
    _port: u16,
    lang: crate::runtime::i18n::UiLang,
) -> Result<ShortcutPatchStatus> {
    bail!("{}", crate::runtime::i18n::cdp_err_windows_only_patch(lang))
}

/// 一键还原所有已修补的 Antigravity 快捷方式参数并清理备份
#[cfg(windows)]
pub fn restore_patched_antigravity_shortcuts(lang: crate::runtime::i18n::UiLang) -> Result<usize> {
    use crate::runtime::i18n;
    use crate::runtime::paths::CREATE_NO_WINDOW;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let backup_path =
        shortcut_backup_file().ok_or_else(|| anyhow::anyhow!(i18n::cdp_err_backup_path(lang)))?;
    let backups: Vec<ShortcutBackupEntry> = fs::read_to_string(&backup_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let esc = |s: &str| s.replace('\'', "''");
    let mut restored = 0usize;

    for entry in &backups {
        let p = PathBuf::from(&entry.path);
        if !p.exists() {
            continue;
        }
        let lnk_s = esc(&entry.path);
        let orig_s = esc(&entry.original_arguments);
        let ps = format!(
            "$ws = New-Object -ComObject WScript.Shell; $sc = $ws.CreateShortcut('{lnk_s}'); $sc.Arguments = '{orig_s}'; $sc.Save();"
        );
        if Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            restored += 1;
        }
    }

    let _ = fs::remove_file(&backup_path);
    Ok(restored)
}

#[cfg(not(windows))]
pub fn restore_patched_antigravity_shortcuts(_lang: crate::runtime::i18n::UiLang) -> Result<usize> {
    Ok(0)
}

/// 在用户桌面生成独立的额度同步快捷方式（不修改宿主原生文件与原快捷方式）
#[cfg(windows)]
pub fn create_antigravity_cdp_shortcut(
    port: u16,
    lang: crate::runtime::i18n::UiLang,
) -> Result<(PathBuf, PathBuf)> {
    use crate::runtime::i18n;
    use crate::runtime::paths::CREATE_NO_WINDOW;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let exe = detect_antigravity_executable()
        .ok_or_else(|| anyhow::anyhow!(i18n::cdp_exe_not_found(lang)))?;
    let desktop = dirs::desktop_dir()
        .ok_or_else(|| anyhow::anyhow!(i18n::cdp_err_desktop_dir(lang)))?;
    let lnk_path = desktop.join(i18n::cdp_shortcut_filename(lang));

    let esc = |s: &str| s.replace('\'', "''");
    let target_s = esc(&exe.to_string_lossy());
    let lnk_s = esc(&lnk_path.to_string_lossy());
    let work_dir_s = esc(
        &exe.parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    );

    let ps_script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $sc = $ws.CreateShortcut('{lnk_s}'); \
         $sc.TargetPath = '{target_s}'; \
         $sc.Arguments = '--remote-debugging-port={port}'; \
         $sc.WorkingDirectory = '{work_dir_s}'; \
         $sc.IconLocation = '{target_s},0'; \
         $sc.Description = 'Launch Antigravity with local 127.0.0.1:{port} read-only quota sync'; \
         $sc.Save();"
    );

    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &ps_script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;

    if !status.success() || !lnk_path.exists() {
        bail!("{}", i18n::cdp_err_create_failed(lang));
    }
    Ok((lnk_path, exe))
}

#[cfg(not(windows))]
pub fn create_antigravity_cdp_shortcut(
    _port: u16,
    lang: crate::runtime::i18n::UiLang,
) -> Result<(PathBuf, PathBuf)> {
    bail!("{}", crate::runtime::i18n::cdp_err_windows_only_create(lang))
}

fn cdp_http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_millis(350))
            .timeout_read(Duration::from_millis(1200))
            .build()
    })
}

fn fetch_loopback_targets(port: u16) -> Result<Vec<Value>> {
    let url = format!("http://127.0.0.1:{port}/json/list");
    let resp = cdp_http_agent().get(&url).call()?;
    let val: Value = resp.into_json()?;
    Ok(val.as_array().cloned().unwrap_or_default())
}

pub fn discover_cdp_ws_url(fallback_port: u16, custom_port_files: Option<&[PathBuf]>) -> Option<String> {
    let mut ports: Vec<u16> = Vec::new();
    let files = custom_port_files
        .map(|s| s.to_vec())
        .unwrap_or_else(default_active_port_files);

    for f in files {
        if let Ok(raw) = fs::read_to_string(&f) {
            if let Some(first) = raw.lines().next() {
                if let Ok(p) = first.trim().parse::<u16>() {
                    if p > 0 && !ports.contains(&p) {
                        ports.push(p);
                    }
                }
            }
        }
    }
    if fallback_port > 0 && !ports.contains(&fallback_port) {
        ports.push(fallback_port);
    }

    for port in ports {
        if let Ok(targets) = fetch_loopback_targets(port) {
            if let Some(target) = pick_antigravity_page_target(&targets) {
                if let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) {
                    if is_loopback_ws_url(ws_url) {
                        return Some(ws_url.to_string());
                    }
                }
            }
        }
    }
    None
}

struct SyncCdpClient {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    next_id: u64,
}

impl SyncCdpClient {
    fn connect(ws_url: &str) -> Result<Self> {
        if !is_loopback_ws_url(ws_url) {
            bail!("仅允许连接本机 127.0.0.1 / localhost CDP 端点");
        }
        let (ws, _) = tungstenite::connect(ws_url)?;
        if let MaybeTlsStream::Plain(ref tcp) = ws.get_ref() {
            let _ = tcp.set_read_timeout(Some(Duration::from_millis(4500)));
            let _ = tcp.set_write_timeout(Some(Duration::from_millis(2500)));
        }
        Ok(Self { ws, next_id: 0 })
    }

    fn evaluate(&mut self, expression: &str) -> Result<Value> {
        self.next_id += 1;
        let call_id = self.next_id;
        let payload = serde_json::json!({
            "id": call_id,
            "method": "Runtime.evaluate",
            "params": {
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true
            }
        });
        self.ws.send(Message::Text(payload.to_string()))?;

        // 跳过异步事件消息，等待匹配 call_id 的响应
        for _ in 0..64 {
            let msg = self.ws.read()?;
            if let Message::Text(text) = msg {
                let Ok(val) = serde_json::from_str::<Value>(text.as_str()) else {
                    continue;
                };
                if val.get("id").and_then(|v| v.as_u64()) != Some(call_id) {
                    continue;
                }
                if let Some(err) = val.get("error") {
                    bail!(
                        "{}",
                        err.get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("CDP 执行错误")
                    );
                }
                if val.pointer("/result/exceptionDetails").is_some() {
                    bail!("CDP 页面求值异常");
                }
                return Ok(val
                    .pointer("/result/result/value")
                    .cloned()
                    .unwrap_or(Value::Null));
            } else if matches!(msg, Message::Close(_)) {
                bail!("CDP 连接已关闭");
            }
        }
        bail!("CDP 响应超时")
    }

    fn close(&mut self) {
        let _ = self.ws.close(None);
    }
}

pub struct CdpQuotaReader {
    client: Option<SyncCdpClient>,
    last_port: u16,
}

impl Default for CdpQuotaReader {
    fn default() -> Self {
        Self {
            client: None,
            last_port: 9222,
        }
    }
}

impl CdpQuotaReader {
    fn ensure_connected(&mut self, fallback_port: u16) -> bool {
        if self.client.is_some() && self.last_port == fallback_port {
            return true;
        }
        self.close();
        self.last_port = fallback_port;
        let Some(ws_url) = discover_cdp_ws_url(fallback_port, None) else {
            return false;
        };
        match SyncCdpClient::connect(&ws_url) {
            Ok(c) => {
                self.client = Some(c);
                true
            }
            Err(_) => false,
        }
    }

    pub fn read_quota(&mut self, fallback_port: u16) -> CdpReadSample {
        if !self.ensure_connected(fallback_port) {
            return CdpReadSample::default();
        }
        let res = self
            .client
            .as_mut()
            .unwrap()
            .evaluate(READ_QUOTA_JS);
        match res {
            Ok(val) => {
                let norm = |k: &str| {
                    val.get(k)
                        .and_then(|v| v.as_f64())
                        .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
                        .map(|n| (n * 10.0).round() / 10.0)
                };
                CdpReadSample {
                    connected: true,
                    cache_available: val
                        .get("cacheAvailable")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    five_hour: norm("fiveHour"),
                    weekly: norm("weekly"),
                    fetched_at: val.get("fetchedAt").and_then(|v| v.as_i64()),
                }
            }
            Err(_) => {
                self.close();
                CdpReadSample::default()
            }
        }
    }

    pub fn warm_models_cache_and_read(&mut self, fallback_port: u16) -> CdpReadSample {
        let first = self.read_quota(fallback_port);
        if !first.connected {
            return first;
        }
        if first.cache_available && (first.five_hour.is_some() || first.weekly.is_some()) {
            return first;
        }
        if !self.ensure_connected(fallback_port) {
            return first;
        }
        let ok = (|| -> Result<()> {
            let client = self.client.as_mut().unwrap();
            let _ = client.evaluate(WARM_CLICK_SETTINGS_JS)?;
            thread::sleep(Duration::from_millis(350));
            let _ = client.evaluate(WARM_CLICK_MODELS_JS)?;
            thread::sleep(Duration::from_millis(1100));
            Ok(())
        })();
        if ok.is_err() {
            self.close();
            return first;
        }
        self.read_quota(fallback_port)
    }

    pub fn close(&mut self) {
        if let Some(mut c) = self.client.take() {
            c.close();
        }
    }
}
