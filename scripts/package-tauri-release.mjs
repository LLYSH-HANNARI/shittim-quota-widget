#!/usr/bin/env node
"use strict";

/**
 * Tauri v2 便携版与 Release 清单打包脚本
 *
 * 产出（默认 dist-tauri/）：
 * 1. Shittim-Quota-Widget-Portable-win-x64/（绿色解压即用：单 exe + 瘦身后 resources/）
 * 2. Shittim-Quota-Widget-Portable-win-x64.zip（供便携版原地自更新与绿色分发）
 * 3. 如已执行 NSIS 打包，自动归集 Shittim-Quota-Widget-Setup-win-x64.exe
 * 4. release-manifest.json（兼容 Rust updater.rs SHA256 + 代理 + 镜像加速）
 */

import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const REPO_ROOT = path.resolve(__dirname, "..");
const OUT_ROOT = path.join(REPO_ROOT, "dist-tauri");
const GEN_RESOURCES = path.join(REPO_ROOT, "src-tauri", "gen-resources");
const RELEASE_BIN = path.join(REPO_ROOT, "src-tauri", "target", "release", "shittim-quota-widget.exe");

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    c ^= buf[i];
    for (let k = 0; k < 8; k += 1) {
      c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
  }
  return (c ^ 0xffffffff) >>> 0;
}

function buildZipBuffer(entries) {
  const localChunks = [];
  const centralChunks = [];
  let offset = 0;

  for (const entry of entries) {
    const nameBuf = Buffer.from(entry.name.replace(/\\/g, "/"), "utf8");
    const raw = entry.data;
    const compressed = zlib.deflateRawSync(raw, { level: 6 });
    const useDeflate = compressed.length < raw.length;
    const body = useDeflate ? compressed : raw;
    const method = useDeflate ? 8 : 0;
    const crc = crc32(raw);

    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x0800, 6);
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(0, 10);
    local.writeUInt16LE(0, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(raw.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    local.writeUInt16LE(0, 28);

    localChunks.push(local, nameBuf, body);

    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0x0800, 8);
    central.writeUInt16LE(method, 10);
    central.writeUInt16LE(0, 12);
    central.writeUInt16LE(0, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(body.length, 20);
    central.writeUInt32LE(raw.length, 24);
    central.writeUInt16LE(nameBuf.length, 28);
    central.writeUInt16LE(0, 30);
    central.writeUInt16LE(0, 32);
    central.writeUInt16LE(0, 34);
    central.writeUInt16LE(0, 36);
    central.writeUInt32LE(0, 38);
    central.writeUInt32LE(offset, 42);

    centralChunks.push(central, nameBuf);
    offset += local.length + nameBuf.length + body.length;
  }

  const centralBuf = Buffer.concat(centralChunks);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(centralBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  return Buffer.concat([...localChunks, centralBuf, eocd]);
}

function copyDirRecursive(src, dst) {
  fs.mkdirSync(dst, { recursive: true });
  for (const ent of fs.readdirSync(src, { withFileTypes: true })) {
    const s = path.join(src, ent.name);
    const d = path.join(dst, ent.name);
    if (ent.isDirectory()) {
      copyDirRecursive(s, d);
    } else if (ent.isFile()) {
      fs.copyFileSync(s, d);
    }
  }
}

function collectFiles(rootDir, prefix = "") {
  const out = [];
  for (const ent of fs.readdirSync(rootDir, { withFileTypes: true })) {
    const full = path.join(rootDir, ent.name);
    const rel = prefix ? `${prefix}/${ent.name}` : ent.name;
    if (ent.isDirectory()) {
      out.push(...collectFiles(full, rel));
    } else if (ent.isFile()) {
      out.push({ name: rel, data: fs.readFileSync(full) });
    }
  }
  return out;
}

function sha256File(filePath) {
  return crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex");
}

function dirSizeBytes(dir) {
  let total = 0;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    total += ent.isDirectory() ? dirSizeBytes(p) : fs.statSync(p).size;
  }
  return total;
}

function main() {
  if (!fs.existsSync(RELEASE_BIN)) {
    throw new Error(`未找到 Release 主程序，请先构建: ${RELEASE_BIN}`);
  }
  if (!fs.existsSync(path.join(GEN_RESOURCES, "dialogue-data.json"))) {
    throw new Error(`未找到暂存瘦身资产，请先运行 node scripts/stage-tauri-assets.mjs`);
  }

  const verMeta = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, "version.json"), "utf8"));
  const portableDir = path.join(OUT_ROOT, "Shittim-Quota-Widget-Portable-win-x64");
  if (fs.existsSync(portableDir)) {
    fs.rmSync(portableDir, { recursive: true, force: true });
  }
  fs.mkdirSync(portableDir, { recursive: true });

  const targetExe = path.join(portableDir, "Shittim-Quota-Widget.exe");
  fs.copyFileSync(RELEASE_BIN, targetExe);
  const wv2Loader = path.join(path.dirname(RELEASE_BIN), "WebView2Loader.dll");
  if (fs.existsSync(wv2Loader)) {
    fs.copyFileSync(wv2Loader, path.join(portableDir, "WebView2Loader.dll"));
  }
  copyDirRecursive(GEN_RESOURCES, path.join(portableDir, "resources"));

  const portableZipName = "Shittim-Quota-Widget-Portable-win-x64.zip";
  const portableZipPath = path.join(OUT_ROOT, portableZipName);
  const zipBuf = buildZipBuffer(collectFiles(portableDir));
  fs.writeFileSync(portableZipPath, zipBuf);

  const manifest = {
    version: verMeta.version,
    shellVersion: 3,
    releaseNotes: `Shittim Quota Widget v${verMeta.version} (Tauri v2 + Rust)`,
    portable: {
      "win-x64": {
        asset: portableZipName,
        sha256: sha256File(portableZipPath),
      },
    },
    installers: {},
  };

  // 若存在 Tauri NSIS 安装包则自动归集并写入 manifest
  const nsisDir = path.join(REPO_ROOT, "src-tauri", "target", "release", "bundle", "nsis");
  if (fs.existsSync(nsisDir)) {
    const setupFile = fs
      .readdirSync(nsisDir)
      .find((f) => f.toLowerCase().endsWith("-setup.exe") || f.toLowerCase().endsWith(".exe"));
    if (setupFile) {
      const targetName = "Shittim-Quota-Widget-Setup-win-x64.exe";
      const dst = path.join(OUT_ROOT, targetName);
      fs.copyFileSync(path.join(nsisDir, setupFile), dst);
      manifest.installers["win-x64"] = {
        asset: targetName,
        sha256: sha256File(dst),
      };
    }
  }

  fs.writeFileSync(
    path.join(OUT_ROOT, "release-manifest.json"),
    JSON.stringify(manifest, null, 2) + "\n",
    "utf8"
  );

  const unpackedMB = (dirSizeBytes(portableDir) / 1048576).toFixed(2);
  const zipMB = (fs.statSync(portableZipPath).size / 1048576).toFixed(2);
  const exeMB = (fs.statSync(targetExe).size / 1048576).toFixed(2);
  console.log(
    `[package-tauri] 便携版打包完成: exe=${exeMB} MB | 解压总计=${unpackedMB} MB | zip=${zipMB} MB`
  );
  console.log(`[package-tauri] 输出目录: ${OUT_ROOT}`);
}

main();
