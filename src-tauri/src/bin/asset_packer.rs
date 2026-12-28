//! 构建期图标生成工具（不链接到主程序二进制）
//!
//! 从 `assets/logo.png` 生成 `src-tauri/icons/icon.ico` 与 `icon.png`（带 mtime 增量跳过）。

use anyhow::{Context, Result};
use clap::Parser;
use image::imageops::FilterType;
use image::ImageFormat;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser)]
struct Args {
    /// 仓库根目录
    #[arg(long)]
    repo_root: PathBuf,
}

fn is_up_to_date(src: &Path, dst: &Path) -> bool {
    let Ok(src_meta) = fs::metadata(src) else {
        return false;
    };
    let Ok(dst_meta) = fs::metadata(dst) else {
        return false;
    };
    match (src_meta.modified(), dst_meta.modified()) {
        (Ok(sm), Ok(dm)) => dm >= sm && dst_meta.len() > 0,
        _ => false,
    }
}

fn generate_tauri_icons(repo_root: &Path) -> Result<()> {
    let logo_path = repo_root.join("assets").join("logo.png");
    let icons_dir = repo_root.join("src-tauri").join("icons");
    fs::create_dir_all(&icons_dir)?;

    let icon_png = icons_dir.join("icon.png");
    let icon_ico = icons_dir.join("icon.ico");

    if is_up_to_date(&logo_path, &icon_png) && is_up_to_date(&logo_path, &icon_ico) {
        return Ok(());
    }

    let img = image::open(&logo_path)
        .with_context(|| format!("读取 logo.png 失败: {}", logo_path.display()))?;
    let sq = img.resize_exact(256, 256, FilterType::Lanczos3);
    sq.save_with_format(&icon_png, ImageFormat::Png)?;
    sq.save_with_format(&icon_ico, ImageFormat::Ico)?;
    println!("[asset-packer] 已生成 Tauri 图标: {}", icons_dir.display());
    Ok(())
}

fn main() -> Result<()> {
    let args = Args::parse();
    generate_tauri_icons(&args.repo_root)?;
    Ok(())
}
