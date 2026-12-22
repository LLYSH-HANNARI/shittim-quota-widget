"use strict";

/**
 * 表情差分包管理器（内置 assets/expressions 全量差分 + 外部用户目录覆盖热重载）
 *
 * 加载优先级（高 -> 低）：
 * 1. 外部用户目录（默认 %APPDATA%/Antigravity/shittim-quota-widget/expressions/<char>/）
 * 2. 仓库内置差分目录（assets/expressions/<char>/，阿罗娜 35 张 + 普拉娜 22 张开箱即用）
 *
 * 输出：
 * - states: 状态名 -> 图片 URL（idle / thinking / warning / error / ...）
 * - byCode: 差分编号 -> 图片 URL（"00".."32" / "99" / "Idle_01"，供台词与事件精细表情切换）
 * - spineOverrides: 可选 spine-map.json 覆盖映射
 */

const fs = require("fs");
const path = require("path");

const EXPRESSION_STATES = [
  "idle",
  "thinking",
  "warning",
  "error",
  "offline",
  "success",
  "petting",
  "pressed",
  "dragged",
  "multi_harness",
  "theme_conflict",
];

const SUPPORTED_IMAGE_EXTS = [".png", ".webp", ".apng", ".gif", ".svg"];

const GUIDE_TEXT = `什亭额度挂件 — 自定义表情差分包使用说明
================================================

内置已自带阿罗娜（35 张）与普拉娜（22 张）完整立绘差分，切换 2D 模式即可开箱使用。
如需替换或自定义差分，将图片放入对应角色目录即可覆盖内置立绘（实时热重载）：

1. 目录结构：
   - arona/ 放阿罗娜的差分图片（透明背景 PNG / WebP / APNG / GIF）
   - plana/ 放普拉娜的差分图片

2. 零配置自动识别：
   - 按状态命名：idle.png / thinking.png / warning.png / error.png / success.png / petting.png / pressed.png / multi_harness.png / theme_conflict.png
   - 按编号命名：arona_spr_04.png、NP0035_spr_14.png 或 04.png（覆盖对应编号差分）

3. 进阶 pack.json 映射（可选）：
   {
     "name": "我的自制差分包",
     "states": {
       "idle": "normal.png",
       "thinking": "think.webp"
     }
   }

4. 自定义 Spine 动画编号映射（可选 spine-map.json）：
   {
     "thinking": "02",
     "multi_harness": "21"
   }
`;

function resolveExpressionsBaseDir(userDataDir, customDir) {
  if (customDir && typeof customDir === "string" && customDir.trim()) {
    return path.resolve(customDir.trim());
  }
  return path.join(userDataDir, "expressions");
}

function ensureExpressionsScaffold(baseDir) {
  try {
    fs.mkdirSync(path.join(baseDir, "arona"), { recursive: true });
    fs.mkdirSync(path.join(baseDir, "plana"), { recursive: true });
    const readmePath = path.join(baseDir, "README.txt");
    if (!fs.existsSync(readmePath)) {
      fs.writeFileSync(readmePath, GUIDE_TEXT, "utf8");
    }
  } catch (_) {
    // Ignore permission errors
  }
}

function isSafeFilename(name) {
  return (
    typeof name === "string" &&
    name.length > 0 &&
    !name.includes("..") &&
    !name.includes("/") &&
    !name.includes("\\") &&
    !name.includes("\0")
  );
}

/**
 * 从文件名提取表情编号（如 arona_spr_04.png -> "04", NP0035_spr_Idle_01.png -> "Idle_01", 17.webp -> "17"）
 */
function extractExpressionCode(filename) {
  const stem = path.basename(filename, path.extname(filename));
  const sprMatch = stem.match(/_spr_([A-Za-z0-9_]+)$/i);
  if (sprMatch && sprMatch[1]) return sprMatch[1];
  if (/^\d{2}$/.test(stem) || /^Idle_01$/i.test(stem)) return stem;
  return null;
}

/**
 * 扫描单个目录内的 pack.json、manifest.json、状态同名图与编号差分图
 */
function scanExpressionDir(charDir, urlPrefix) {
  const states = {};
  const byCode = {};
  const spineOverrides = {};
  let packName = "";
  let fileCount = 0;

  if (!charDir || !fs.existsSync(charDir)) {
    return { states, byCode, spineOverrides, packName, fileCount };
  }

  // 1. 读取可选 spine-map.json
  try {
    const spineMapPath = path.join(charDir, "spine-map.json");
    if (fs.existsSync(spineMapPath)) {
      const parsed = JSON.parse(fs.readFileSync(spineMapPath, "utf8"));
      if (parsed && typeof parsed === "object") {
        for (const st of EXPRESSION_STATES) {
          if (typeof parsed[st] === "string" && parsed[st].trim()) {
            spineOverrides[st] = parsed[st].trim();
          }
        }
      }
    }
  } catch (_) {}

  const makeUrl = (filename) => {
    const full = path.join(charDir, filename);
    if (!fs.existsSync(full) || !fs.statSync(full).isFile()) return null;
    const mtime = Math.round(fs.statSync(full).mtimeMs);
    return `${urlPrefix}/${encodeURIComponent(filename)}?v=${mtime}`;
  };

  // 2. 读取可选 pack.json
  try {
    const packPath = path.join(charDir, "pack.json");
    if (fs.existsSync(packPath)) {
      const parsed = JSON.parse(fs.readFileSync(packPath, "utf8"));
      if (typeof parsed?.name === "string") packName = parsed.name.trim();
      const mapObj = parsed?.states && typeof parsed.states === "object" ? parsed.states : {};
      for (const [st, filename] of Object.entries(mapObj)) {
        if (!EXPRESSION_STATES.includes(st) || !isSafeFilename(filename)) continue;
        const url = makeUrl(filename);
        if (url) states[st] = url;
      }
    }
  } catch (_) {}

  // 3. 扫描目录内所有支持的图片：自动发现状态同名图 + 编号差分图
  try {
    const files = fs.readdirSync(charDir);
    for (const file of files) {
      const ext = path.extname(file).toLowerCase();
      if (!SUPPORTED_IMAGE_EXTS.includes(ext)) continue;
      const url = makeUrl(file);
      if (!url) continue;
      fileCount += 1;

      const lowerStem = path.basename(file, ext).toLowerCase();
      if (EXPRESSION_STATES.includes(lowerStem) && !states[lowerStem]) {
        states[lowerStem] = url;
      }

      const code = extractExpressionCode(file);
      if (code && !byCode[code]) {
        byCode[code] = url;
      }
    }
  } catch (_) {}

  return { states, byCode, spineOverrides, packName, fileCount };
}

/**
 * 加载指定角色的表情差分包（内置 assets/expressions 兜底 + 外部目录覆盖优先）
 * @param {string} baseDir 外部用户 expressions 目录
 * @param {string} charId "arona" | "plana"
 * @param {string} [builtinAssetsDir] 内置 assets 目录（其下含 expressions/<charId>/）
 */
function loadCharacterExpressionPack(baseDir, charId, builtinAssetsDir = "") {
  const builtinCharDir = builtinAssetsDir
    ? path.join(builtinAssetsDir, "expressions", charId)
    : "";
  const externalCharDir = baseDir ? path.join(baseDir, charId) : "";

  const builtin = scanExpressionDir(builtinCharDir, `/assets/expressions/${charId}`);
  const external = scanExpressionDir(externalCharDir, `/expressions/${charId}`);

  const states = { ...builtin.states, ...external.states };
  const byCode = { ...builtin.byCode, ...external.byCode };
  const spineOverrides = { ...builtin.spineOverrides, ...external.spineOverrides };

  const uniqueUrls = new Set([...Object.values(states), ...Object.values(byCode)]);
  const count = uniqueUrls.size;
  const hasBuiltin = builtin.fileCount > 0;
  const hasExternal = external.fileCount > 0;
  const source =
    hasExternal && hasBuiltin
      ? "merged"
      : hasExternal
        ? "external"
        : hasBuiltin
          ? "builtin"
          : "none";

  return {
    charId,
    available: count > 0,
    source,
    packName:
      external.packName ||
      builtin.packName ||
      (count > 0 ? "2D 表情差分包" : ""),
    states,
    byCode,
    spineOverrides,
    count,
  };
}

function loadAllExpressionPacks(baseDir, builtinAssetsDir = "") {
  return {
    baseDir,
    arona: loadCharacterExpressionPack(baseDir, "arona", builtinAssetsDir),
    plana: loadCharacterExpressionPack(baseDir, "plana", builtinAssetsDir),
  };
}

module.exports = {
  EXPRESSION_STATES,
  SUPPORTED_IMAGE_EXTS,
  extractExpressionCode,
  resolveExpressionsBaseDir,
  ensureExpressionsScaffold,
  loadCharacterExpressionPack,
  loadAllExpressionPacks,
};
