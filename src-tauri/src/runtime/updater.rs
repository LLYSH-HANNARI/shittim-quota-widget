//! 自研轻量自动更新器（保留 SHA256 校验、Windows 系统代理探测、自定义镜像加速）
//!
//! 同时支持两种打包形态的全自动更新（无需跳转 GitHub Release）：
//! - 便携版：下载 portable zip → SHA256 与防 Zip-Slip 校验 → 将运行中 exe 原子重命名为 `.exe.old`
//!   → 写入新 exe 与瘦身资源 → 拉起新进程 `--cleanup-old <old_exe>` 无缝接管；
//! - NSIS 安装版：下载轻量 NSIS setup exe → SHA256 校验 → 拉起 `/S` 静默覆盖安装并重启。

use crate::runtime::paths::{
    current_platform_key, spawn_detached, standalone_app_root, write_text_atomic, APP_VERSION,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const REPO_URL: &str = "https://github.com/LLYSH-HANNARI/shittim-quota-widget";
pub const SHELL_VERSION: u32 = 3;
const ONE_HOUR_MS: u64 = 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    pub version: String,
    #[serde(default = "default_shell_version")]
    pub shell_version: u32,
    pub auto_update: bool,
    pub check_interval_hours: u64,
    pub mirror_prefix: String,
    pub last_check_at: u64,
    pub last_status: String,
    pub pending_version: Option<String>,
    pub staged_installer: Option<String>,
    pub staged_portable_dir: Option<String>,
    pub last_error: Option<String>,
}

fn default_shell_version() -> u32 {
    SHELL_VERSION
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            version: APP_VERSION.to_string(),
            shell_version: SHELL_VERSION,
            auto_update: true,
            check_interval_hours: 6,
            mirror_prefix: String::new(),
            last_check_at: 0,
            last_status: "idle".to_string(),
            pending_version: None,
            staged_installer: None,
            staged_portable_dir: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetMeta {
    pub asset: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseManifest {
    pub version: String,
    #[allow(dead_code)]
    #[serde(default = "default_shell_version")]
    pub shell_version: u32,
    #[serde(default)]
    pub release_notes: Option<String>,
    #[serde(default)]
    pub portable: BTreeMap<String, AssetMeta>,
    #[serde(default)]
    pub installers: BTreeMap<String, AssetMeta>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub ok: bool,
    pub status: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub error: Option<String>,
    pub state: UpdateState,
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn parse_semver(ver: &str) -> Option<(u64, u64, u64)> {
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(remote: &str, local: &str) -> bool {
    match (parse_semver(remote), parse_semver(local)) {
        (Some(r), Some(l)) => r > l,
        _ => remote.trim() != local.trim() && !remote.trim().is_empty(),
    }
}

pub fn is_throttled(last_check_at: u64, check_interval_hours: u64, now_ms: u64) -> bool {
    if last_check_at == 0 {
        return false;
    }
    let interval_ms = check_interval_hours.max(1).saturating_mul(ONE_HOUR_MS);
    now_ms.saturating_sub(last_check_at) < interval_ms
}

pub fn apply_mirror(mirror_prefix: &str, raw_url: &str) -> String {
    let prefix = mirror_prefix.trim();
    if prefix.is_empty() {
        return raw_url.to_string();
    }
    if prefix.ends_with('/') {
        format!("{prefix}{raw_url}")
    } else {
        format!("{prefix}/{raw_url}")
    }
}

type CachedUpdateState = Option<(PathBuf, Option<(u64, u128)>, UpdateState)>;
static UPDATE_STATE_CACHE: std::sync::OnceLock<std::sync::Mutex<CachedUpdateState>> =
    std::sync::OnceLock::new();

pub fn read_update_state() -> UpdateState {
    let Ok(root) = standalone_app_root() else {
        return UpdateState::default();
    };
    let path = root.join("state.json");
    let stamp = fs::metadata(&path).ok().map(|m| {
        let mtime = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        (m.len(), mtime)
    });

    let cache_mutex = UPDATE_STATE_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(guard) = cache_mutex.lock() {
        if let Some((ref cached_path, cached_stamp, ref cached_state)) = *guard {
            if cached_path == &path && cached_stamp == stamp {
                return cached_state.clone();
            }
        }
    }

    let state = match fs::read_to_string(&path) {
        Ok(raw) => {
            let mut s = serde_json::from_str::<UpdateState>(&raw).unwrap_or_default();
            s.version = APP_VERSION.to_string();
            s.shell_version = SHELL_VERSION;
            s
        }
        Err(_) => UpdateState::default(),
    };

    if let Ok(mut guard) = cache_mutex.lock() {
        *guard = Some((path, stamp, state.clone()));
    }
    state
}

pub fn write_update_state(state: &UpdateState) -> Result<()> {
    let root = standalone_app_root()?;
    fs::create_dir_all(&root)?;
    let path = root.join("state.json");
    let content = serde_json::to_string_pretty(state)?;
    write_text_atomic(&path, &content)?;
    if let Some(cache_mutex) = UPDATE_STATE_CACHE.get() {
        if let Ok(mut guard) = cache_mutex.lock() {
            *guard = None;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn detect_windows_system_proxy() -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").ok()?;
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    let trimmed = server.trim();
    if trimmed.is_empty() {
        return None;
    }
    let selected = if trimmed.contains('=') {
        trimmed
            .split(';')
            .find_map(|part| {
                let p = part.trim();
                p.strip_prefix("https=")
                    .or_else(|| p.strip_prefix("http="))
                    .map(|s| s.to_string())
            })
            .unwrap_or_default()
    } else {
        trimmed.to_string()
    };
    if selected.is_empty() {
        return None;
    }
    if selected.contains("://") {
        Some(selected)
    } else {
        Some(format!("http://{selected}"))
    }
}

#[cfg(not(windows))]
fn detect_windows_system_proxy() -> Option<String> {
    None
}

fn build_http_agent() -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60));
    let proxy_env = env::var("HTTPS_PROXY")
        .or_else(|_| env::var("https_proxy"))
        .or_else(|_| env::var("HTTP_PROXY"))
        .or_else(|_| env::var("http_proxy"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(detect_windows_system_proxy);
    if let Some(proxy_url) = proxy_env {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(proxy);
        }
    }
    builder.build()
}

fn fetch_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let resp = agent
        .get(url)
        .set("User-Agent", &format!("shittim-quota-widget/{APP_VERSION}"))
        .call()
        .with_context(|| format!("请求失败: {url}"))?;
    let mut data = Vec::new();
    resp.into_reader()
        .take(128 * 1024 * 1024)
        .read_to_end(&mut data)?;
    Ok(data)
}

/// 安全解压更新包（严格防 Zip-Slip 路径穿越）
pub fn extract_zip_safe(zip_bytes: &[u8], dest_dir: &Path) -> Result<()> {
    if dest_dir.exists() {
        let _ = fs::remove_dir_all(dest_dir);
    }
    fs::create_dir_all(dest_dir)?;

    let cursor = Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).context("无效的 zip 更新包")?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let rel_path = Path::new(entry.name());
        if rel_path.is_absolute()
            || rel_path.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            bail!("检测到非法 zip 路径穿越项: {}", entry.name());
        }
        let target = dest_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&target)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

fn copy_dir_overwrite(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for ent in fs::read_dir(src)? {
        let ent = ent?;
        let sp = ent.path();
        let dp = dst.join(ent.file_name());
        if sp.is_dir() {
            copy_dir_overwrite(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

/// 检查更新并按当前运行形态（便携版 / NSIS 安装版）下载校验暂存
pub fn check_and_stage_update(
    is_portable: bool,
    force: bool,
    lang: crate::runtime::i18n::UiLang,
) -> UpdateCheckResult {
    use crate::runtime::i18n;
    let mut state = read_update_state();
    let now = now_millis();

    if !force && (!state.auto_update || is_throttled(state.last_check_at, state.check_interval_hours, now)) {
        return UpdateCheckResult {
            ok: true,
            status: "skipped".to_string(),
            version: Some(state.version.clone()),
            notes: None,
            error: None,
            state,
        };
    }

    let agent = build_http_agent();
    let manifest_raw_url = format!("{REPO_URL}/releases/latest/download/release-manifest.json");
    let manifest_url = apply_mirror(&state.mirror_prefix, &manifest_raw_url);

    let manifest: ReleaseManifest = match fetch_bytes(&agent, &manifest_url)
        .and_then(|b| serde_json::from_slice(&b).context("解析 release-manifest.json 失败"))
    {
        Ok(m) => m,
        Err(err) => {
            state.last_check_at = now;
            state.last_status = "error".to_string();
            state.last_error = Some(format!("{err:#}"));
            let _ = write_update_state(&state);
            return UpdateCheckResult {
                ok: false,
                status: "error".to_string(),
                version: Some(state.version.clone()),
                notes: None,
                error: state.last_error.clone(),
                state,
            };
        }
    };

    state.last_check_at = now;
    if !is_newer_version(&manifest.version, APP_VERSION) {
        state.last_status = "up_to_date".to_string();
        state.pending_version = None;
        state.staged_installer = None;
        state.staged_portable_dir = None;
        state.last_error = None;
        let _ = write_update_state(&state);
        return UpdateCheckResult {
            ok: true,
            status: "up_to_date".to_string(),
            version: Some(manifest.version),
            notes: manifest.release_notes,
            error: None,
            state,
        };
    }

    let platform = current_platform_key();
    let Ok(app_root) = standalone_app_root() else {
        return UpdateCheckResult {
            ok: false,
            status: "error".to_string(),
            version: Some(manifest.version),
            notes: manifest.release_notes,
            error: Some(i18n::updater_err_cache_dir(lang).to_string()),
            state,
        };
    };

    // 优先匹配当前运行形态：便携版下载 portable zip；NSIS 安装版下载 installer exe
    let stage_result: Result<(String, Option<String>, Option<String>)> = (|| {
        if is_portable {
            if let Some(meta) = manifest.portable.get(platform) {
                let url = apply_mirror(
                    &state.mirror_prefix,
                    &format!("{REPO_URL}/releases/latest/download/{}", meta.asset),
                );
                let bytes = fetch_bytes(&agent, &url)?;
                let actual = sha256_bytes(&bytes);
                if !meta.sha256.trim().is_empty() && !actual.eq_ignore_ascii_case(meta.sha256.trim())
                {
                    bail!("{}", i18n::updater_err_sha256_portable(lang));
                }
                let staging_dir = app_root.join("staging-portable");
                extract_zip_safe(&bytes, &staging_dir)?;
                Ok((
                    "updated".to_string(),
                    None,
                    Some(staging_dir.to_string_lossy().to_string()),
                ))
            } else {
                bail!("{}", i18n::updater_err_missing_portable(lang, platform));
            }
        } else if let Some(meta) = manifest.installers.get(platform) {
            let url = apply_mirror(
                &state.mirror_prefix,
                &format!("{REPO_URL}/releases/latest/download/{}", meta.asset),
            );
            let bytes = fetch_bytes(&agent, &url)?;
            let actual = sha256_bytes(&bytes);
            if !meta.sha256.trim().is_empty() && !actual.eq_ignore_ascii_case(meta.sha256.trim()) {
                bail!("{}", i18n::updater_err_sha256_installer(lang));
            }
            let staged_dir = app_root.join("installers");
            fs::create_dir_all(&staged_dir)?;
            let installer_path = staged_dir.join(&meta.asset);
            fs::write(&installer_path, &bytes)?;
            Ok((
                "updated_shell".to_string(),
                Some(installer_path.to_string_lossy().to_string()),
                None,
            ))
        } else {
            bail!("{}", i18n::updater_err_missing_installer(lang, platform));
        }
    })();

    match stage_result {
        Ok((status, staged_installer, staged_portable_dir)) => {
            state.last_status = status.clone();
            state.pending_version = Some(manifest.version.clone());
            state.staged_installer = staged_installer;
            state.staged_portable_dir = staged_portable_dir;
            state.last_error = None;
            let _ = write_update_state(&state);
            UpdateCheckResult {
                ok: true,
                status,
                version: Some(manifest.version),
                notes: manifest.release_notes,
                error: None,
                state,
            }
        }
        Err(err) => {
            state.last_status = "error".to_string();
            state.last_error = Some(format!("{err:#}"));
            let _ = write_update_state(&state);
            UpdateCheckResult {
                ok: false,
                status: "error".to_string(),
                version: Some(manifest.version),
                notes: manifest.release_notes,
                error: state.last_error.clone(),
                state,
            }
        }
    }
}

/// 应用已暂存更新并拉起新进程：
/// - 便携版：原子将当前 exe 重命名为 `.exe.old`，复制新 exe 与瘦身资源到原位，拉起新 exe `--cleanup-old`；
/// - NSIS 版：拉起静默安装器 `/S`；
/// - 若无暂存更新：仅普通重启自身。
pub fn apply_staged_update_and_relaunch() -> Result<()> {
    let mut state = read_update_state();
    let cur_exe = env::current_exe().context("无法获取自身路径")?;
    let cur_dir = cur_exe
        .parent()
        .context("无法解析当前程序目录")?
        .to_path_buf();

    // 1. 便携版原地原子替换
    if let Some(ref staging_str) = state.staged_portable_dir {
        let staging_dir = PathBuf::from(staging_str);
        if staging_dir.exists() {
            // 在暂存目录寻找新 exe（兼容根目录或单层子目录打包）
            let new_exe = find_staged_exe(&staging_dir, cur_exe.file_name().and_then(|s| s.to_str()))
                .context("暂存便携包内未找到可执行文件")?;
            let staged_root = new_exe.parent().unwrap_or(&staging_dir);

            let old_exe = cur_exe.with_extension("exe.old");
            if old_exe.exists() {
                let _ = fs::remove_file(&old_exe);
            }
            // Windows 允许原地重命名正在运行的 exe
            fs::rename(&cur_exe, &old_exe).context("原地重命名当前可执行文件失败（可能无目录写权限）")?;

            if let Err(err) = fs::copy(&new_exe, &cur_exe) {
                // 失败即刻回滚
                let _ = fs::rename(&old_exe, &cur_exe);
                return Err(err.into());
            }

            // 同步更新便携包附带的瘦身 resources/ 目录
            let staged_res = staged_root.join("resources");
            if staged_res.exists() {
                let _ = copy_dir_overwrite(&staged_res, &cur_dir.join("resources"));
            }

            state.pending_version = None;
            state.staged_portable_dir = None;
            state.last_status = "idle".to_string();
            let _ = write_update_state(&state);
            let _ = fs::remove_dir_all(&staging_dir);

            let old_str = old_exe.to_string_lossy().to_string();
            spawn_detached(&cur_exe, &["--cleanup-old", &old_str])?;
            return Ok(());
        }
    }

    // 2. NSIS 安装版静默覆盖安装
    if let Some(ref installer_str) = state.staged_installer {
        let installer_path = PathBuf::from(installer_str);
        if installer_path.exists() {
            state.pending_version = None;
            state.staged_installer = None;
            state.last_status = "idle".to_string();
            let _ = write_update_state(&state);
            spawn_detached(&installer_path, &["/S"])?;
            return Ok(());
        }
    }

    // 3. 普通重启
    spawn_detached(&cur_exe, &[])?;
    Ok(())
}

fn find_staged_exe(root: &Path, expected_name: Option<&str>) -> Option<PathBuf> {
    if let Some(name) = expected_name {
        let direct = root.join(name);
        if direct.is_file() {
            return Some(direct);
        }
    }
    if let Ok(entries) = fs::read_dir(root) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .map(|e| e.eq_ignore_ascii_case("exe"))
                    .unwrap_or(false)
            {
                return Some(p);
            }
            if p.is_dir() {
                if let Some(found) = find_staged_exe(&p, expected_name) {
                    return Some(found);
                }
            }
        }
    }
    None
}
