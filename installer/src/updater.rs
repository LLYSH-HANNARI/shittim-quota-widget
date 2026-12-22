use crate::paths::{current_platform_key, standalone_app_root};
use crate::plugin::{
    extract_runtime_zip_atomic, read_state, write_state, DEFAULT_VERSION, REPO_URL, SHELL_VERSION,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ONE_HOUR_MS: u64 = 60 * 60 * 1000;

pub fn sha256_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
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
    #[serde(default = "default_shell_version")]
    pub shell_version: u32,
    #[serde(default)]
    pub release_notes: Option<String>,
    pub runtime: AssetMeta,
    #[serde(default)]
    pub installers: BTreeMap<String, AssetMeta>,
}

fn default_shell_version() -> u32 {
    SHELL_VERSION
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateResult {
    pub ok: bool,
    pub status: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub shell_upgrade: bool,
    pub staged_installer: Option<String>,
    pub error: Option<String>,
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
            })
            .unwrap_or("")
            .trim()
    } else {
        trimmed
    };
    if selected.is_empty() {
        None
    } else if selected.contains("://") {
        Some(selected.to_string())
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
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(45))
        .user_agent(&format!("ag-shittim-quota-widget/{DEFAULT_VERSION}"));

    let env_proxy = env::var("HTTPS_PROXY")
        .or_else(|_| env::var("https_proxy"))
        .or_else(|_| env::var("HTTP_PROXY"))
        .or_else(|_| env::var("http_proxy"))
        .ok()
        .filter(|s| !s.trim().is_empty());

    if let Some(proxy_str) = env_proxy.or_else(detect_windows_system_proxy) {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_str) {
            builder = builder.proxy(proxy);
        }
    }
    builder.build()
}

fn fetch_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let resp = agent
        .get(url)
        .call()
        .with_context(|| format!("请求 {url} 失败"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(256 * 1024 * 1024)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

fn fetch_manifest(agent: &ureq::Agent, mirror_prefix: &str) -> Result<ReleaseManifest> {
    let latest_manifest_url = apply_mirror(
        mirror_prefix,
        &format!("{REPO_URL}/releases/latest/download/manifest.json"),
    );

    if let Ok(bytes) = fetch_bytes(agent, &latest_manifest_url) {
        if let Ok(manifest) = serde_json::from_slice::<ReleaseManifest>(&bytes) {
            return Ok(manifest);
        }
    }

    if mirror_prefix.trim().is_empty() {
        let api_url =
            "https://api.github.com/repos/LLYSH-HANNARI/antigravity-shittim-quota-widget/releases/latest";
        if let Ok(api_bytes) = fetch_bytes(agent, api_url) {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&api_bytes) {
                if let Some(tag) = val.get("tag_name").and_then(|t| t.as_str()) {
                    let tag_manifest_url =
                        format!("{REPO_URL}/releases/download/{tag}/manifest.json");
                    let bytes = fetch_bytes(agent, &tag_manifest_url)?;
                    return serde_json::from_slice::<ReleaseManifest>(&bytes)
                        .context("解析 Release manifest.json 失败");
                }
            }
        }
    }

    bail!("无法获取 GitHub Release manifest.json，请检查网络、系统代理或镜像前缀配置")
}

/// 独立 Electron 应用双层热更新：
/// L1: 日常 ~5MB runtime.zip 原子解压替换到 %LOCALAPPDATA%/ShittimQuotaWidget/runtime（带 backup 回滚）；
/// L2: 当 manifest.shellVersion > SHELL_VERSION 时，额外下载并校验新版壳安装器至 shell-staging/ 待重启执行。
pub fn check_and_apply_standalone_update(background: bool, force: bool) -> Result<UpdateResult> {
    let root = standalone_app_root()?;
    fs::create_dir_all(&root)?;
    let mut state = read_state(&root);
    let now = now_millis();

    if background
        && !force
        && is_throttled(state.last_check_at, state.check_interval_hours, now)
    {
        return Ok(UpdateResult {
            ok: true,
            status: "throttled".to_string(),
            version: None,
            notes: None,
            shell_upgrade: false,
            staged_installer: None,
            error: None,
        });
    }

    let agent = build_http_agent();
    let manifest = fetch_manifest(&agent, &state.mirror_prefix)?;

    state.last_check_at = now;
    if !is_newer_version(&manifest.version, &state.version) {
        write_state(&root, &state)?;
        return Ok(UpdateResult {
            ok: true,
            status: "up_to_date".to_string(),
            version: Some(state.version.clone()),
            notes: None,
            shell_upgrade: false,
            staged_installer: None,
            error: None,
        });
    }

    let tag = if manifest.version.starts_with('v') {
        manifest.version.clone()
    } else {
        format!("v{}", manifest.version)
    };

    // L1: 下载并 SHA256 校验轻量 runtime.zip
    let runtime_url = apply_mirror(
        &state.mirror_prefix,
        &format!("{REPO_URL}/releases/download/{tag}/{}", manifest.runtime.asset),
    );
    let runtime_zip = fetch_bytes(&agent, &runtime_url)?;
    let actual_runtime_hash = sha256_bytes(&runtime_zip);
    if !actual_runtime_hash.eq_ignore_ascii_case(&manifest.runtime.sha256) {
        bail!(
            "shittim-quota-widget-runtime.zip SHA256 校验失败 (预期 {}, 实际 {})",
            manifest.runtime.sha256,
            actual_runtime_hash
        );
    }
    extract_runtime_zip_atomic(&runtime_zip, &root)?;

    // L2: 如底层壳版本升级且发布清单包含当前平台安装器，则预下载校验并暂存
    let mut shell_upgrade = manifest.shell_version > SHELL_VERSION;
    let mut staged_installer_path: Option<String> = None;
    let platform_key = current_platform_key();

    if shell_upgrade {
        if let Some(inst_meta) = manifest.installers.get(platform_key) {
            let inst_url = apply_mirror(
                &state.mirror_prefix,
                &format!("{REPO_URL}/releases/download/{tag}/{}", inst_meta.asset),
            );
            let inst_bytes = fetch_bytes(&agent, &inst_url)?;
            let actual_hash = sha256_bytes(&inst_bytes);
            if !actual_hash.eq_ignore_ascii_case(&inst_meta.sha256) {
                bail!("外壳安装器 {} SHA256 校验失败", inst_meta.asset);
            }
            let staged_dir = root.join("shell-staging");
            fs::create_dir_all(&staged_dir)?;
            let dest = staged_dir.join(&inst_meta.asset);
            fs::write(&dest, &inst_bytes)?;
            staged_installer_path = Some(dest.to_string_lossy().to_string());
        } else {
            shell_upgrade = false;
        }
    }

    state.version = manifest.version.clone();
    state.pending_update_version = Some(manifest.version.clone());
    state.pending_update_notes = manifest.release_notes.clone();
    state.pending_shell_upgrade = shell_upgrade;
    write_state(&root, &state)?;

    Ok(UpdateResult {
        ok: true,
        status: if shell_upgrade {
            "updated_shell".to_string()
        } else {
            "updated".to_string()
        },
        version: Some(manifest.version),
        notes: manifest.release_notes,
        shell_upgrade,
        staged_installer: staged_installer_path,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compare_throttle_and_mirror_work() {
        assert_eq!(parse_semver("v2.0.1"), Some((2, 0, 1)));
        assert_eq!(parse_semver("2.1.0-beta.1"), Some((2, 1, 0)));
        assert!(is_newer_version("2.0.1", "2.0.0"));
        assert!(!is_newer_version("2.0.0", "2.0.0"));
        assert!(!is_newer_version("1.9.9", "2.0.0"));

        let base = 1_700_000_000_000u64;
        assert!(!is_throttled(0, 12, base));
        assert!(is_throttled(base, 12, base + 6 * ONE_HOUR_MS));
        assert!(!is_throttled(base, 12, base + 12 * ONE_HOUR_MS));

        assert_eq!(
            apply_mirror("https://ghproxy.net", "https://github.com/a/b"),
            "https://ghproxy.net/https://github.com/a/b"
        );
        assert_eq!(
            apply_mirror("https://ghproxy.net/", "https://github.com/a/b"),
            "https://ghproxy.net/https://github.com/a/b"
        );
        assert_eq!(
            apply_mirror("", "https://github.com/a/b"),
            "https://github.com/a/b"
        );
    }
}
