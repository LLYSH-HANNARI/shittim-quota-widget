import fs from "fs";
import path from "path";
import zlib from "zlib";
import crypto from "crypto";
import { fileURLToPath } from "url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PROJECT_ROOT = path.resolve(__dirname, "..");

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i += 1) {
    let c = i;
    for (let k = 0; k < 8; k += 1) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[i] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    crc = CRC_TABLE[(crc ^ buf[i]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function buildZipBuffer(entries) {
  const localParts = [];
  const centralParts = [];
  let offset = 0;
  const dosTime = 0;
  const dosDate = ((2026 - 1980) << 9) | (11 << 5) | 30;
  const utf8Flag = 0x0800;

  for (const entry of entries) {
    const nameBuf = Buffer.from(entry.name.replace(/\\/g, "/"), "utf8");
    const rawBuf = entry.data;
    const crc = crc32(rawBuf);
    const compressed = zlib.deflateRawSync(rawBuf, { level: 9 });
    const useDeflate = compressed.length < rawBuf.length;
    const method = useDeflate ? 8 : 0;
    const payload = useDeflate ? compressed : rawBuf;

    const localHeader = Buffer.alloc(30);
    localHeader.writeUInt32LE(0x04034b50, 0);
    localHeader.writeUInt16LE(20, 4);
    localHeader.writeUInt16LE(utf8Flag, 6);
    localHeader.writeUInt16LE(method, 8);
    localHeader.writeUInt16LE(dosTime, 10);
    localHeader.writeUInt16LE(dosDate, 12);
    localHeader.writeUInt32LE(crc, 14);
    localHeader.writeUInt32LE(payload.length, 18);
    localHeader.writeUInt32LE(rawBuf.length, 22);
    localHeader.writeUInt16LE(nameBuf.length, 26);
    localHeader.writeUInt16LE(0, 28);
    localParts.push(localHeader, nameBuf, payload);

    const centralHeader = Buffer.alloc(46);
    centralHeader.writeUInt32LE(0x02014b50, 0);
    centralHeader.writeUInt16LE((3 << 8) | 20, 4);
    centralHeader.writeUInt16LE(20, 6);
    centralHeader.writeUInt16LE(utf8Flag, 8);
    centralHeader.writeUInt16LE(method, 10);
    centralHeader.writeUInt16LE(dosTime, 12);
    centralHeader.writeUInt16LE(dosDate, 14);
    centralHeader.writeUInt32LE(crc, 16);
    centralHeader.writeUInt32LE(payload.length, 20);
    centralHeader.writeUInt32LE(rawBuf.length, 24);
    centralHeader.writeUInt16LE(nameBuf.length, 28);
    centralHeader.writeUInt16LE(0, 30);
    centralHeader.writeUInt16LE(0, 32);
    centralHeader.writeUInt16LE(0, 34);
    centralHeader.writeUInt16LE(0, 36);
    centralHeader.writeUInt32LE(0, 38);
    centralHeader.writeUInt32LE(offset, 42);
    centralParts.push(centralHeader, nameBuf);

    offset += localHeader.length + nameBuf.length + payload.length;
  }

  const centralDirBuf = Buffer.concat(centralParts);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(centralDirBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  return Buffer.concat([...localParts, centralDirBuf, eocd]);
}

function collectFilesRecursive(dirPath, prefix) {
  const results = [];
  if (!fs.existsSync(dirPath)) return results;
  for (const ent of fs.readdirSync(dirPath, { withFileTypes: true })) {
    const full = path.join(dirPath, ent.name);
    const rel = prefix ? `${prefix}/${ent.name}` : ent.name;
    if (ent.isDirectory()) {
      results.push(...collectFilesRecursive(full, rel));
    } else if (ent.isFile()) {
      results.push({ name: rel, data: fs.readFileSync(full) });
    }
  }
  return results;
}

function sha256File(filePath) {
  return crypto.createHash("sha256").update(fs.readFileSync(filePath)).digest("hex");
}

function readVersionMeta() {
  return JSON.parse(fs.readFileSync(path.join(PROJECT_ROOT, "version.json"), "utf8"));
}

function packageRuntime(outDir) {
  const meta = readVersionMeta();
  const mainJsPath = path.join(PROJECT_ROOT, "src", "shittimQuotaWidget.patch.js");
  const sidecarPath = path.join(PROJECT_ROOT, "src", "sidecar-panel.html");

  for (const required of [
    mainJsPath,
    sidecarPath,
    path.join(PROJECT_ROOT, "src", "vendor", "spine-player.js"),
    path.join(PROJECT_ROOT, "assets", "spine", "arona", "arona_spr.skel"),
    path.join(PROJECT_ROOT, "assets", "spine", "plana", "plana_spr.skel"),
  ]) {
    if (!fs.existsSync(required)) {
      throw new Error(`缺少必需的本地运行时文件: ${required}`);
    }
  }

  const entries = [
    { name: "shittimQuotaWidget.js", data: fs.readFileSync(mainJsPath) },
    { name: "sidecar-panel.html", data: fs.readFileSync(sidecarPath) },
    {
      name: "runtime-meta.json",
      data: Buffer.from(
        JSON.stringify(
          {
            version: meta.version,
            shellVersion: meta.shellVersion || 1,
            builtAt: new Date().toISOString(),
          },
          null,
          2
        ),
        "utf8"
      ),
    },
    ...collectFilesRecursive(path.join(PROJECT_ROOT, "src", "runtime"), "runtime"),
    ...collectFilesRecursive(path.join(PROJECT_ROOT, "src", "widget"), "widget"),
    ...collectFilesRecursive(path.join(PROJECT_ROOT, "src", "vendor"), "vendor"),
    ...collectFilesRecursive(path.join(PROJECT_ROOT, "assets"), "assets"),
  ];

  const zipBuf = buildZipBuffer(entries);
  const resolvedOut = path.resolve(outDir || path.join(PROJECT_ROOT, "dist-release"));
  fs.mkdirSync(resolvedOut, { recursive: true });
  const outZip = path.join(resolvedOut, "shittim-quota-widget-runtime.zip");
  fs.writeFileSync(outZip, zipBuf);
  console.log(
    `[package-runtime] 已生成发布运行时包: ${outZip} (${entries.length} 个文件, ${zipBuf.length} bytes)`
  );
}

function generateManifest(releaseDir) {
  const meta = readVersionMeta();
  const dir = path.resolve(releaseDir);
  const runtimeZipPath = path.join(dir, "shittim-quota-widget-runtime.zip");
  if (!fs.existsSync(runtimeZipPath)) {
    throw new Error(`缺少运行时包: ${runtimeZipPath}`);
  }

  const installerMap = {
    "win32-x64": "Shittim-Quota-Widget-Setup-win-x64.exe",
    "darwin-arm64": "Shittim-Quota-Widget-macos-arm64.dmg",
    "linux-x64": "Shittim-Quota-Widget-linux-x64.AppImage",
  };
  const installers = {};
  for (const [platformKey, assetName] of Object.entries(installerMap)) {
    const full = path.join(dir, assetName);
    if (fs.existsSync(full)) {
      installers[platformKey] = {
        asset: assetName,
        sha256: sha256File(full),
      };
    }
  }

  const manifest = {
    version: meta.version,
    shellVersion: meta.shellVersion || 1,
    publishedAt: new Date().toISOString(),
    releaseNotes: `什亭额度挂件 Ver.${meta.version}`,
    runtime: {
      asset: "shittim-quota-widget-runtime.zip",
      sha256: sha256File(runtimeZipPath),
    },
    installers,
  };

  const manifestPath = path.join(dir, "manifest.json");
  fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2), "utf8");
  console.log(`[package-runtime] 已生成 Release manifest: ${manifestPath}`);
}

function main() {
  const args = process.argv.slice(2);
  const manifestIdx = args.indexOf("--manifest");
  if (manifestIdx !== -1) {
    const releaseDir = args[manifestIdx + 1];
    if (!releaseDir) throw new Error("请提供 --manifest <releaseDir>");
    generateManifest(releaseDir);
    return;
  }
  const outIdx = args.indexOf("--out");
  const outDir = outIdx !== -1 ? args[outIdx + 1] : "";
  packageRuntime(outDir);
}

main();
