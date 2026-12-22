use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;
use zip::ZipArchive;

pub const DEFAULT_VERSION: &str = "2.0.0";
pub const SHELL_VERSION: u32 = 1;
pub const REPO_URL: &str = "https://github.com/LLYSH-HANNARI/antigravity-shittim-quota-widget";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginState {
    pub version: String,
    #[serde(default = "default_shell_version")]
    pub shell_version: u32,
    pub auto_update: bool,
    pub check_interval_hours: u64,
    pub mirror_prefix: String,
    pub last_check_at: u64,
    pub pending_update_version: Option<String>,
    pub pending_update_notes: Option<String>,
    #[serde(default)]
    pub pending_shell_upgrade: bool,
}

fn default_shell_version() -> u32 {
    SHELL_VERSION
}

impl Default for PluginState {
    fn default() -> Self {
        Self {
            version: DEFAULT_VERSION.to_string(),
            shell_version: SHELL_VERSION,
            auto_update: true,
            check_interval_hours: 12,
            mirror_prefix: String::new(),
            last_check_at: 0,
            pending_update_version: None,
            pending_update_notes: None,
            pending_shell_upgrade: false,
        }
    }
}

pub fn read_state(app_root: &Path) -> PluginState {
    let state_path = app_root.join("state.json");
    if let Ok(raw) = fs::read_to_string(&state_path) {
        if let Ok(parsed) = serde_json::from_str::<PluginState>(&raw) {
            return parsed;
        }
    }
    PluginState::default()
}

pub fn write_state(app_root: &Path, state: &PluginState) -> Result<()> {
    fs::create_dir_all(app_root)?;
    let state_path = app_root.join("state.json");
    let json = serde_json::to_string_pretty(state)?;
    fs::write(state_path, json)?;
    Ok(())
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..10 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if attempt < 9 {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                }
            }
        }
    }
    Err(last_err.unwrap())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), &dst_path)?;
        }
    }
    Ok(())
}

/// 原子解压 runtime zip 到 staging/ -> 校验核心入口与本地内聚 Spine 资产 -> 切换至 runtime/（自动备份到 backup/）
pub fn extract_runtime_zip_atomic(zip_bytes: &[u8], app_root: &Path) -> Result<()> {
    let reader = io::Cursor::new(zip_bytes);
    let mut archive = ZipArchive::new(reader).context("打开 runtime zip 失败")?;

    let staging_dir = app_root.join("staging");
    let runtime_dir = app_root.join("runtime");
    let backup_dir = app_root.join("backup");

    if staging_dir.exists() {
        fs::remove_dir_all(&staging_dir)?;
    }
    fs::create_dir_all(&staging_dir)?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let Some(rel_path) = file.enclosed_name().map(|p| p.to_path_buf()) else {
            bail!("检测到非法 ZIP 路径穿越条目");
        };
        let out_path = staging_dir.join(&rel_path);
        if file.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out_file = fs::File::create(&out_path)?;
            io::copy(&mut file, &mut out_file)?;
        }
    }

    if !staging_dir.join("shittimQuotaWidget.js").exists()
        || !staging_dir.join("sidecar-panel.html").exists()
        || !staging_dir
            .join("assets")
            .join("spine")
            .join("arona")
            .join("arona_spr.skel")
            .exists()
        || !staging_dir
            .join("assets")
            .join("spine")
            .join("plana")
            .join("plana_spr.skel")
            .exists()
    {
        let _ = fs::remove_dir_all(&staging_dir);
        bail!("runtime zip 缺少核心运行时脚本或阿罗娜/普拉娜 Spine 素材");
    }

    if runtime_dir.exists() {
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(&backup_dir);
        }
        if rename_with_retry(&runtime_dir, &backup_dir).is_err() {
            copy_dir_recursive(&runtime_dir, &backup_dir).context("备份旧 runtime 目录失败")?;
        }
    }
    if rename_with_retry(&staging_dir, &runtime_dir).is_err() {
        copy_dir_recursive(&staging_dir, &runtime_dir).context("切换新 runtime 目录失败")?;
        let _ = fs::remove_dir_all(&staging_dir);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn reject_zip_slip_path_traversal() {
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(io::Cursor::new(&mut buf));
            zw.start_file("../evil.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"boom").unwrap();
            zw.finish().unwrap();
        }
        let tmp =
            std::env::temp_dir().join(format!("shittim_widget_zipslip_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let res = extract_runtime_zip_atomic(&buf, &tmp);
        assert!(res.is_err());
        let _ = fs::remove_dir_all(&tmp);
    }
}
