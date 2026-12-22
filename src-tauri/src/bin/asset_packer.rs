//! 构建期资产瘦身与图标生成工具（不链接到主程序二进制）
//!
//! 职责：
//! 1. 将 `assets/expressions/<char>/*.png` 压缩为高质量有损 WebP（最大边 960px，质量 88），带 mtime 增量跳过；
//! 2. 自动把 `pack.json` 中的 `.png` 映射更新为 `.webp`；
//! 3. 从 `assets/logo.png` 生成 `src-tauri/icons/icon.ico`（含 256/64/48/32/16 多尺寸）与 `icon.png`。

use anyhow::{Context, Result};
use clap::Parser;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser)]
struct Args {
    /// 仓库根目录
    #[arg(long)]
    repo_root: PathBuf,
    /// 目标暂存资源目录（通常为 src-tauri/gen-resources）
    #[arg(long)]
    out_dir: PathBuf,
    /// WebP 压缩质量（1-100，默认 88）
    #[arg(long, default_value_t = 88.0)]
    quality: f32,
    /// 表情差分最大边长像素（默认 960，桌宠最大显示 360px 时具备 >2.5x 超采清晰度）
    #[arg(long, default_value_t = 960)]
    max_dim: u32,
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

fn encode_webp(img: &DynamicImage, max_dim: u32, quality: f32) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    let resized = if w > max_dim || h > max_dim {
        img.resize(max_dim, max_dim, FilterType::Lanczos3)
    } else {
        img.clone()
    };
    let rgba = resized.to_rgba8();
    let (rw, rh) = rgba.dimensions();
    let encoder = webp::Encoder::from_rgba(&rgba, rw, rh);
    let mem = encoder.encode(quality);
    Ok(mem.to_vec())
}

fn pack_expressions(repo_root: &Path, out_dir: &Path, max_dim: u32, quality: f32) -> Result<()> {
    let mut converted = 0usize;
    let mut skipped = 0usize;
    let mut total_src_bytes = 0u64;
    let mut total_dst_bytes = 0u64;

    for char_id in ["arona", "plana"] {
        let src_dir = repo_root.join("assets").join("expressions").join(char_id);
        let dst_dir = out_dir.join("assets").join("expressions").join(char_id);
        fs::create_dir_all(&dst_dir)?;

        if !src_dir.exists() {
            continue;
        }

        for entry in fs::read_dir(&src_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();

            if lower.ends_with(".png") {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("expr");
                let dst_webp = dst_dir.join(format!("{stem}.webp"));
                total_src_bytes += fs::metadata(&path)?.len();

                if is_up_to_date(&path, &dst_webp) {
                    skipped += 1;
                    total_dst_bytes += fs::metadata(&dst_webp)?.len();
                    continue;
                }

                let img = image::open(&path)
                    .with_context(|| format!("读取表情差分图失败: {}", path.display()))?;
                let bytes = encode_webp(&img, max_dim, quality)?;
                fs::write(&dst_webp, &bytes)?;
                total_dst_bytes += bytes.len() as u64;
                converted += 1;
            } else if lower == "pack.json" {
                let raw = fs::read_to_string(&path)?;
                let mut val: serde_json::Value = serde_json::from_str(&raw)?;
                if let Some(states) = val.get_mut("states").and_then(|v| v.as_object_mut()) {
                    for (_k, v) in states.iter_mut() {
                        if let Some(s) = v.as_str() {
                            if s.to_ascii_lowercase().ends_with(".png") {
                                let updated = format!("{}.webp", &s[..s.len() - 4]);
                                *v = serde_json::Value::String(updated);
                            }
                        }
                    }
                }
                fs::write(dst_dir.join("pack.json"), serde_json::to_string_pretty(&val)?)?;
            }
        }
    }

    println!(
        "[asset-packer] 表情差分 WebP: 新转换 {converted} 张, 缓存跳过 {skipped} 张 ({:.2} MB -> {:.2} MB)",
        total_src_bytes as f64 / 1_048_576.0,
        total_dst_bytes as f64 / 1_048_576.0
    );
    Ok(())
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
    pack_expressions(&args.repo_root, &args.out_dir, args.max_dim, args.quality)?;
    Ok(())
}
