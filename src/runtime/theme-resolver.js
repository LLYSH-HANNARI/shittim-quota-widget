"use strict";

/**
 * 三端明暗主题解析与前台焦点仲裁器
 *
 * 读取来源（全纯只读配置）：
 * - Antigravity: shittim-config.json (backgroundMode) -> ~/.gemini/config/config.json (userSettings.themeMode)
 * - Codex: ~/.codex/config.toml (appearanceTheme = "dark" | "light" | "system")
 * - DeepSeek Harness: ~/.dsh/profiles/desktop/cordis.patch.yml (ui-theme.preference) -> skin-center-active.json -> 系统深浅色
 * - System: Electron nativeTheme.shouldUseDarkColors
 */

const fs = require("fs");
const path = require("path");
const os = require("os");
const { getGeminiConfigDir, resolveUserDataDir } = require("./config");

const DARK_SKIN_HINTS = ["dark", "night", "plana", "midnight", "obsidian", "abyss", "shadow"];
const LIGHT_SKIN_HINTS = ["light", "day", "arona", "blue-fantasy", "sky", "snow", "sakura", "cream"];

function readAntigravityTheme(options = {}) {
  const systemIsDark = Boolean(options.systemIsDark ?? true);
  const geminiDir = options.geminiConfigDir || getGeminiConfigDir();
  const userDataDir = options.userDataDir || resolveUserDataDir(options.electronUserData);

  // 若什亭之匣已安装且设置了明确 day/night，优先遵循
  try {
    const shittimRoot = path.join(geminiDir, "plugins", "antigravity-shittim-chest");
    if (fs.existsSync(path.join(shittimRoot, "plugin.json"))) {
      let enabled = true;
      const rootCfgPath = path.join(geminiDir, "config.json");
      if (fs.existsSync(rootCfgPath)) {
        const parsed = JSON.parse(fs.readFileSync(rootCfgPath, "utf8"));
        if (parsed?.plugins?.["antigravity-shittim-chest"]?.enabled === false) {
          enabled = false;
        }
      }
      if (enabled) {
        const shittimCfg = path.join(path.dirname(userDataDir), "shittim-config.json");
        if (fs.existsSync(shittimCfg)) {
          const parsed = JSON.parse(fs.readFileSync(shittimCfg, "utf8"));
          if (parsed?.backgroundMode === "day") return { isNight: false, explicit: true, source: "shittim-chest" };
          if (parsed?.backgroundMode === "night") return { isNight: true, explicit: true, source: "shittim-chest" };
        }
      }
    }
  } catch (_) {}

  try {
    const cfgPath = path.join(geminiDir, "config.json");
    if (fs.existsSync(cfgPath)) {
      const parsed = JSON.parse(fs.readFileSync(cfgPath, "utf8"));
      const mode = String(parsed?.userSettings?.themeMode || "").toUpperCase();
      if (mode.includes("LIGHT")) return { isNight: false, explicit: true, source: "antigravity" };
      if (mode.includes("DARK")) return { isNight: true, explicit: true, source: "antigravity" };
      if (mode.includes("SYSTEM")) return { isNight: systemIsDark, explicit: false, source: "system" };
    }
  } catch (_) {}

  return { isNight: systemIsDark, explicit: false, source: "system" };
}

function readCodexTheme(options = {}) {
  const systemIsDark = Boolean(options.systemIsDark ?? true);
  const codexDir = options.codexDir || path.join(os.homedir(), ".codex");
  const tomlPath = path.join(codexDir, "config.toml");

  try {
    if (fs.existsSync(tomlPath)) {
      const raw = fs.readFileSync(tomlPath, "utf8");
      const m = raw.match(/^\s*appearanceTheme\s*=\s*["']([^"']+)["']/m);
      if (m && m[1]) {
        const val = m[1].trim().toLowerCase();
        if (val === "light") return { isNight: false, explicit: true, source: "codex" };
        if (val === "dark") return { isNight: true, explicit: true, source: "codex" };
        if (val === "system" || val === "auto") {
          return { isNight: systemIsDark, explicit: false, source: "system" };
        }
      }
    }
  } catch (_) {}

  return { isNight: systemIsDark, explicit: false, source: "system" };
}

/**
 * 从 DeepSeek Harness 的 cordis.patch.yml 提取 ui-theme 的 preference（dark | light | system）
 * @param {string} rawYaml
 * @returns {"dark"|"light"|"system"|null}
 */
function parseDshUiThemePreference(rawYaml) {
  if (typeof rawYaml !== "string" || !rawYaml) return null;
  // 按 YAML 顶层列表项 `- ` 拆块，精准匹配 id: ui-theme 或 @deepseek-ai/dsh-client-ui-theme
  const blocks = rawYaml.split(/(?=^\s*-\s+)/m);
  for (const block of blocks) {
    if (!/(?:\bid:\s*["']?ui-theme["']?|dsh-client-ui-theme)/i.test(block)) {
      continue;
    }
    const m = block.match(/^\s*preference\s*:\s*["']?([a-zA-Z0-9_-]+)["']?/m);
    if (m && m[1]) {
      const val = m[1].trim().toLowerCase();
      if (val === "dark" || val === "night") return "dark";
      if (val === "light" || val === "day") return "light";
      if (val === "system" || val === "auto") return "system";
    }
  }
  return null;
}

function readDeepSeekTheme(options = {}) {
  const systemIsDark = Boolean(options.systemIsDark ?? true);
  const dshDir = options.dshDir || path.join(os.homedir(), ".dsh");

  // 1. 最高优先级：DSH 真实明暗设置（~/.dsh/profiles/desktop/cordis.patch.yml 的 ui-theme.preference）
  const patchCandidates = [
    options.dshPatchPath,
    path.join(dshDir, "profiles", "desktop", "cordis.patch.yml"),
    path.join(dshDir, "cordis.patch.yml"),
  ].filter(Boolean);

  for (const patchPath of patchCandidates) {
    try {
      if (!fs.existsSync(patchPath)) continue;
      const raw = fs.readFileSync(patchPath, "utf8");
      const pref = parseDshUiThemePreference(raw);
      if (pref === "dark") return { isNight: true, explicit: true, source: "deepseek" };
      if (pref === "light") return { isNight: false, explicit: true, source: "deepseek" };
      if (pref === "system") return { isNight: systemIsDark, explicit: false, source: "system" };
    } catch (_) {}
  }

  // 2. 兜底：若用户未在 cordis.patch.yml 设置 ui-theme，再参考皮肤中心与系统主题
  const skinPath = path.join(dshDir, "skin-center-active.json");
  try {
    if (fs.existsSync(skinPath)) {
      const parsed = JSON.parse(fs.readFileSync(skinPath, "utf8"));
      const active = String(parsed?.active || "").toLowerCase();
      if (active) {
        if (DARK_SKIN_HINTS.some((k) => active.includes(k))) {
          return { isNight: true, explicit: true, source: "deepseek" };
        }
        if (LIGHT_SKIN_HINTS.some((k) => active.includes(k))) {
          return { isNight: false, explicit: true, source: "deepseek" };
        }
      }
    }
  } catch (_) {}

  return { isNight: systemIsDark, explicit: false, source: "system" };
}

/**
 * 综合三端主题与前台焦点仲裁最终日夜样式
 */
function resolveMultiHarnessTheme(params = {}) {
  const {
    themeSourceMode = "active_harness",
    runningHarnesses = [],
    foregroundHarness = null,
    lastFocusedHarness = null,
    systemIsDark = true,
    geminiConfigDir,
    codexDir,
    dshDir,
    userDataDir,
    electronUserData,
  } = params;

  const perHarness = {
    antigravity: readAntigravityTheme({ systemIsDark, geminiConfigDir, userDataDir, electronUserData }),
    codex: readCodexTheme({ systemIsDark, codexDir }),
    deepseek: readDeepSeekTheme({ systemIsDark, dshDir }),
  };

  // 检测运行中的多 Harness 是否存在一明一暗的主题冲突
  const runningList = Array.isArray(runningHarnesses)
    ? runningHarnesses.filter((h) => Boolean(perHarness[h]))
    : [];
  let hasThemeConflict = false;
  if (runningList.length >= 2) {
    const nightFlags = new Set(runningList.map((h) => perHarness[h].isNight));
    hasThemeConflict = nightFlags.size > 1;
  }

  let decidedHarness = null;
  let isNight = false;
  let decidedBy = "default";

  if (themeSourceMode === "system") {
    isNight = systemIsDark;
    decidedBy = "system";
  } else if (["antigravity", "codex", "deepseek"].includes(themeSourceMode)) {
    decidedHarness = themeSourceMode;
    if (perHarness[themeSourceMode].explicit) {
      isNight = perHarness[themeSourceMode].isNight;
      decidedBy = perHarness[themeSourceMode].source;
    } else {
      isNight = false;
      decidedBy = "default";
    }
  } else {
    // 默认模式仅依据三端自身样式，不探测/回退 Windows 配色：
    // 优先前台焦点 -> 上次焦点 -> 运行中应用 -> 本机已配置顺序 (AGY -> Codex -> DSH)
    const order = [];
    const pushUnique = (h) => {
      if (h && perHarness[h] && !order.includes(h)) order.push(h);
    };
    pushUnique(foregroundHarness);
    pushUnique(lastFocusedHarness);
    for (const h of runningList) pushUnique(h);
    for (const h of ["antigravity", "codex", "deepseek"]) pushUnique(h);

    const matched = order.find((h) => perHarness[h].explicit) || null;
    if (matched) {
      decidedHarness = matched;
      isNight = perHarness[matched].isNight;
      decidedBy = perHarness[matched].source;
    } else {
      isNight = false;
      decidedBy = "default";
    }
  }

  return {
    isNight,
    decidedBy,
    decidedHarness,
    hasThemeConflict,
    perHarness: {
      antigravity: perHarness.antigravity.isNight,
      codex: perHarness.codex.isNight,
      deepseek: perHarness.deepseek.isNight,
    },
    hostIsDark: systemIsDark,
    shittimInstalled: perHarness.antigravity.source === "shittim-chest",
  };
}

module.exports = {
  readAntigravityTheme,
  readCodexTheme,
  readDeepSeekTheme,
  parseDshUiThemePreference,
  resolveMultiHarnessTheme,
};
