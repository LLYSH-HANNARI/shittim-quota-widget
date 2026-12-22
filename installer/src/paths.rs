use anyhow::{Context, Result};
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(target_os = "windows")]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn current_platform_key() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    return "win32-x64";
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    return "darwin-arm64";
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    return "darwin-x64";
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return "linux-x64";
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
    )))]
    return "unknown";
}

/// 独立 Electron 应用外置运行时与热更新根目录（%LOCALAPPDATA%/ShittimQuotaWidget）
pub fn standalone_app_root() -> Result<PathBuf> {
    if let Ok(v) = env::var("AG_SHITTIM_WIDGET_APP_ROOT") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    if let Some(local) = dirs::data_local_dir() {
        return Ok(local.join("ShittimQuotaWidget"));
    }
    let home = dirs::home_dir().context("无法解析用户主目录")?;
    Ok(home.join(".shittim-quota-widget-app"))
}

/// 获取独立用户数据目录（%APPDATA%/Antigravity/shittim-quota-widget，兼容旧版配置与账本路径）
pub fn user_data_dir() -> Result<PathBuf> {
    if let Ok(v) = env::var("AG_SHITTIM_WIDGET_USER_DATA_DIR") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    if let Some(cfg_dir) = dirs::config_dir() {
        return Ok(cfg_dir.join("Antigravity").join("shittim-quota-widget"));
    }
    let home = dirs::home_dir().context("无法解析用户主目录")?;
    Ok(home.join(".shittim-quota-widget"))
}

pub fn widget_config_path() -> Result<PathBuf> {
    Ok(user_data_dir()?.join("config.json"))
}

pub fn is_pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        if let Ok(out) = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            return text.contains(&pid.to_string());
        }
        false
    }
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

pub fn spawn_detached_executable(exe: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new(exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .with_context(|| format!("启动 {} 失败", exe.display()))?;
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        Command::new(exe)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("启动 {} 失败", exe.display()))?;
        return Ok(());
    }
}
