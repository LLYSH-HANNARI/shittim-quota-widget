#!/usr/bin/env node
"use strict";

/**
 * Tauri v2 构建期资产暂存与瘦身脚本（保持仓库原始 assets/ 全量完整）
 *
 * 1. 从 src/data/dialogue.js 同步导出纯数据 src-tauri/gen-resources/dialogue-data.json；
 * 2. 按 dialogue.js 实际引用白名单（135/1053）精准复制 .ogg 语音与 Spine 核心骨骼贴图；
 * 3. 同步前端唯一数据源 src/widget/*、src/vendor/spine-player.js 与 src/sidecar-panel.html；
 * 4. 调用 Rust asset-packer 从 assets/logo.png 生成标准 Tauri 图标。
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);

const REPO_ROOT = path.resolve(__dirname, "..");
const OUT_DIR = path.join(REPO_ROOT, "src-tauri", "gen-resources");

function ensureDir(dir) {
  fs.mkdirSync(dir, { recursive: true });
}

function copyIfChanged(src, dst) {
  if (!fs.existsSync(src)) return false;
  ensureDir(path.dirname(dst));
  if (fs.existsSync(dst)) {
    const s = fs.statSync(src);
    const d = fs.statSync(dst);
    if (d.size === s.size && d.mtimeMs >= s.mtimeMs) {
      return false;
    }
  }
  fs.copyFileSync(src, dst);
  return true;
}

function collectReferencedAudioFiles(specs) {
  const perChar = { arona: new Set(), plana: new Set() };
  for (const charId of ["arona", "plana"]) {
    const spec = specs[charId];
    if (!spec) continue;
    const visitPool = (list) => {
      if (!Array.isArray(list)) return;
      for (const item of list) {
        if (!item || typeof item !== "object") continue;
        if (typeof item.jpFile === "string" && item.jpFile.trim()) {
          perChar[charId].add(item.jpFile.trim());
        }
        if (typeof item.zhFile === "string" && item.zhFile.trim()) {
          perChar[charId].add(item.zhFile.trim());
        }
      }
    };
    if (spec.scenes && typeof spec.scenes === "object") {
      for (const pool of Object.values(spec.scenes)) visitPool(pool);
    }
    if (spec.easterEggs && typeof spec.easterEggs === "object") {
      for (const pool of Object.values(spec.easterEggs)) visitPool(pool);
    }
  }
  return perChar;
}

function removeStaleFiles(dir, keepSet) {
  if (!fs.existsSync(dir)) return;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      removeStaleFiles(full, keepSet);
      try {
        if (fs.readdirSync(full).length === 0) fs.rmdirSync(full);
      } catch (_) {}
    } else if (!keepSet.has(path.resolve(full))) {
      fs.unlinkSync(full);
    }
  }
}

function stageAll({ skipIcons = false } = {}) {
  ensureDir(OUT_DIR);

  // 1. 导出台词纯 JSON 数据（紧凑序列化减小磁盘与启动解析开销）
  const { CHARACTER_SPECS } = require(path.join(REPO_ROOT, "src", "data", "dialogue.js"));
  const dialogueJsonPath = path.join(OUT_DIR, "dialogue-data.json");
  const dialogueJson = JSON.stringify(CHARACTER_SPECS);
  if (!fs.existsSync(dialogueJsonPath) || fs.readFileSync(dialogueJsonPath, "utf8") !== dialogueJson) {
    fs.writeFileSync(dialogueJsonPath, dialogueJson, "utf8");
  }

  // 2. 按白名单同步 Spine 骨骼 + 引用音频
  const audioRefs = collectReferencedAudioFiles(CHARACTER_SPECS);
  const keepSpineFiles = new Set();
  let audioCopied = 0;
  let audioCount = 0;

  for (const charId of ["arona", "plana"]) {
    const srcSpineDir = path.join(REPO_ROOT, "assets", "spine", charId);
    const dstSpineDir = path.join(OUT_DIR, "assets", "spine", charId);
    ensureDir(dstSpineDir);

    // 非音频核心文件（.skel / .atlas / .png）
    for (const ent of fs.readdirSync(srcSpineDir, { withFileTypes: true })) {
      if (!ent.isFile()) continue;
      const src = path.join(srcSpineDir, ent.name);
      const dst = path.join(dstSpineDir, ent.name);
      keepSpineFiles.add(path.resolve(dst));
      copyIfChanged(src, dst);
    }

    // 仅复制白名单内的 .ogg 音频
    for (const relAudio of audioRefs[charId]) {
      const src = path.join(srcSpineDir, "audio", relAudio);
      const dst = path.join(dstSpineDir, "audio", relAudio);
      if (!fs.existsSync(src)) {
        throw new Error(`台词引用音频缺失: ${src}`);
      }
      audioCount += 1;
      keepSpineFiles.add(path.resolve(dst));
      if (copyIfChanged(src, dst)) audioCopied += 1;
    }
  }
  removeStaleFiles(path.join(OUT_DIR, "assets", "spine"), keepSpineFiles);

  // 3. 同步运行期实际引用的根图片资产（仓库内仍完整保留 schale-mark.png）
  for (const name of ["logo.png", "plana-avatar.png"]) {
    const src = path.join(REPO_ROOT, "assets", name);
    if (fs.existsSync(src)) {
      copyIfChanged(src, path.join(OUT_DIR, "assets", name));
    }
  }
  const staleMark = path.join(OUT_DIR, "assets", "schale-mark.png");
  if (fs.existsSync(staleMark)) {
    fs.unlinkSync(staleMark);
  }
  const staleExpressionsDir = path.join(OUT_DIR, "assets", "expressions");
  if (fs.existsSync(staleExpressionsDir)) {
    fs.rmSync(staleExpressionsDir, { recursive: true, force: true });
  }

  // 4. 同步前端唯一数据源（widget / spine-player / sidecar-panel.html）
  const widgetSrcDir = path.join(REPO_ROOT, "src", "widget");
  for (const ent of fs.readdirSync(widgetSrcDir, { withFileTypes: true })) {
    if (!ent.isFile()) continue;
    copyIfChanged(
      path.join(widgetSrcDir, ent.name),
      path.join(OUT_DIR, "runtime", "widget", ent.name)
    );
  }
  copyIfChanged(
    path.join(REPO_ROOT, "src", "vendor", "spine-player.js"),
    path.join(OUT_DIR, "runtime", "vendor", "spine-player.js")
  );
  const staleSpineCss = path.join(OUT_DIR, "runtime", "vendor", "spine-player.css");
  if (fs.existsSync(staleSpineCss)) {
    fs.unlinkSync(staleSpineCss);
  }
  copyIfChanged(
    path.join(REPO_ROOT, "src", "sidecar-panel.html"),
    path.join(OUT_DIR, "runtime", "sidecar-panel.html")
  );

  console.log(
    `[stage-tauri-assets] 已同步 dialogue-data.json、前端源码及 ${audioCount} 份白名单音频（新增/更新 ${audioCopied}）`
  );

  // 5. 确保 src-tauri/icons/icon.ico 与 icon.png 存在（满足 tauri-build 首次编译前置校验）
  const iconsDir = path.join(REPO_ROOT, "src-tauri", "icons");
  ensureDir(iconsDir);
  const logoSrc = path.join(REPO_ROOT, "assets", "logo.png");
  const iconPng = path.join(iconsDir, "icon.png");
  const iconIco = path.join(iconsDir, "icon.ico");
  if (fs.existsSync(logoSrc)) {
    copyIfChanged(logoSrc, iconPng);
    if (!fs.existsSync(iconIco)) {
      const pngData = fs.readFileSync(logoSrc);
      const header = Buffer.alloc(22);
      header.writeUInt16LE(0, 0); // reserved
      header.writeUInt16LE(1, 2); // type: ICO
      header.writeUInt16LE(1, 4); // count: 1
      header.writeUInt8(0, 6); // width: 256
      header.writeUInt8(0, 7); // height: 256
      header.writeUInt8(0, 8); // color palette
      header.writeUInt8(0, 9); // reserved
      header.writeUInt16LE(1, 10); // planes
      header.writeUInt16LE(32, 12); // bpp
      header.writeUInt32LE(pngData.length, 14);
      header.writeUInt32LE(22, 18); // offset
      fs.writeFileSync(iconIco, Buffer.concat([header, pngData]));
    }
  }

  // 6. 调用 Rust asset-packer 生成标准 Tauri 图标（带 mtime 增量跳过）
  if (!skipIcons) {
    execFileSync(
      "cargo",
      [
        "run",
        "--release",
        "--manifest-path",
        path.join(REPO_ROOT, "src-tauri", "Cargo.toml"),
        "--features",
        "asset-packer",
        "--bin",
        "asset-packer",
        "--",
        "--repo-root",
        REPO_ROOT,
      ],
      { stdio: "inherit" }
    );
  }
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === __filename;
if (isMain) {
  const skipIcons = process.argv.includes("--skip-icons");
  stageAll({ skipIcons });
}

export { stageAll };
