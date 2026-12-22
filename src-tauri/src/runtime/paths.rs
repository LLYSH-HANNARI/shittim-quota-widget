use anyhow::{Context, Result};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn current_platform_key() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "win-x64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "win-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "mac-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "mac-x64"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "linux-x64"
    }
}

/// 挂件持久化用户数据目录（与 Electron 版 100% 互通：%APPDATA%/Antigravity/shittim-quota-widget）
pub fn user_data_dir() -> Result<PathBuf> {
    if let Ok(override_dir) = env::var("AG_SHITTIM_WIDGET_USER_DATA_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    let config_dir = dirs::config_dir().context("无法获取系统用户配置目录")?;
    Ok(config_dir.join("Antigravity").join("shittim-quota-widget"))
}

pub fn widget_config_path() -> Result<PathBuf> {
    Ok(user_data_dir()?.join("config.json"))
}

pub fn gemini_config_dir() -> PathBuf {
    if let Ok(override_dir) = env::var("AG_SHITTIM_WIDGET_CONFIG_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".gemini")
        .join("config")
}

pub fn antigravity_app_data_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".gemini")
        .join("antigravity")
}

pub fn codex_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".codex")
}

pub fn dsh_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".dsh")
}

/// 独立更新状态与暂存目录（%LOCALAPPDATA%/ShittimQuotaWidget）
pub fn standalone_app_root() -> Result<PathBuf> {
    if let Ok(override_dir) = env::var("AG_SHITTIM_STANDALONE_ROOT") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    let local_dir = dirs::data_local_dir().context("无法获取系统本地应用数据目录")?;
    Ok(local_dir.join("ShittimQuotaWidget"))
}

/// 探测运行时静态资源根目录（开发期优先 gen-resources / 源码目录，打包后读 exe 同级或 Tauri resource_dir）
#[derive(Debug, Clone)]
pub struct ResolvedResources {
    pub runtime_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub dialogue_json: PathBuf,
    pub is_portable: bool,
}

pub fn resolve_runtime_resources(tauri_resource_dir: Option<&Path>) -> ResolvedResources {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    // 1. 便携版优先：exe 同级存在 resources/ 或直接同级有 assets/ + runtime/
    if let Some(ref dir) = exe_dir {
        let portable_res = dir.join("resources");
        if portable_res.join("dialogue-data.json").exists() && portable_res.join("assets").exists()
        {
            return ResolvedResources {
                runtime_dir: portable_res.join("runtime"),
                assets_dir: portable_res.join("assets"),
                dialogue_json: portable_res.join("dialogue-data.json"),
                is_portable: true,
            };
        }
        if dir.join("dialogue-data.json").exists() && dir.join("assets").exists() {
            return ResolvedResources {
                runtime_dir: dir.join("runtime"),
                assets_dir: dir.join("assets"),
                dialogue_json: dir.join("dialogue-data.json"),
                is_portable: true,
            };
        }
    }

    // 2. Tauri NSIS 安装版：使用 Tauri resource_dir
    if let Some(res_dir) = tauri_resource_dir {
        if res_dir.join("dialogue-data.json").exists() && res_dir.join("assets").exists() {
            return ResolvedResources {
                runtime_dir: res_dir.join("runtime"),
                assets_dir: res_dir.join("assets"),
                dialogue_json: res_dir.join("dialogue-data.json"),
                is_portable: false,
            };
        }
    }

    // 3. 开发模式：沿着 exe 或 cwd 向上定位仓库根目录（直接读取 src/ 前端源码以便热刷新）
    let mut search_roots = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        search_roots.push(cwd);
    }
    if let Some(ref dir) = exe_dir {
        search_roots.push(dir.clone());
    }
    for root in search_roots {
        let mut cur = Some(root.as_path());
        for _ in 0..6 {
            let Some(p) = cur else { break };
            let gen_res = p.join("src-tauri").join("gen-resources");
            if gen_res.join("dialogue-data.json").exists() && p.join("src").join("widget").exists()
            {
                return ResolvedResources {
                    runtime_dir: p.join("src"),
                    assets_dir: if gen_res.join("assets").exists() {
                        gen_res.join("assets")
                    } else {
                        p.join("assets")
                    },
                    dialogue_json: gen_res.join("dialogue-data.json"),
                    is_portable: false,
                };
            }
            cur = p.parent();
        }
    }

    // 4. 最终兜底
    let fallback = exe_dir.unwrap_or_else(|| PathBuf::from("."));
    ResolvedResources {
        runtime_dir: fallback.join("runtime"),
        assets_dir: fallback.join("assets"),
        dialogue_json: fallback.join("dialogue-data.json"),
        is_portable: true,
    }
}

/// 原子写文件（先写 .tmp 再 rename，防止掉电或并发读取半截 JSON）
pub fn write_text_atomic(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|s| s.to_str()).unwrap_or("json")
    ));
    fs::write(&tmp, content.as_bytes())?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, content.as_bytes())?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

/// 检查指定 PID 进程是否仍存活
#[cfg(windows)]
pub fn is_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return false;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code) != 0;
        CloseHandle(handle);
        ok && exit_code == STILL_ACTIVE as u32
    }
}

#[cfg(not(windows))]
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 后台静默拉起 CLI / 守望子进程（不弹黑框）
pub fn spawn_detached(exe: &Path, args: &[&str]) -> Result<()> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW | 0x0000_0200);
    }
    cmd.spawn()
        .with_context(|| format!("后台拉起程序 {} 失败", exe.display()))?;
    Ok(())
}

/// 正规拉起 Windows 桌面 GUI 程序（不附加 CREATE_NO_WINDOW，确保 Electron 窗口正常呈现）
pub fn spawn_gui_app(exe: &Path, args: &[&str]) -> Result<()> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn()
        .with_context(|| format!("启动桌面程序 {} 失败", exe.display()))?;
    Ok(())
}

/// 用系统默认文件管理器打开目录
pub fn open_folder_in_explorer(dir: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("xdg-open").arg(dir).spawn();
    }
    Ok(())
}
