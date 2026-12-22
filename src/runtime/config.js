"use strict";

/**
 * 什亭额度挂件持久化配置管理与主题环境解析模块
 *
 * 配置文件位置：%APPDATA%/Antigravity/shittim-quota-widget/config.json
 * （支持通过 AG_SHITTIM_WIDGET_USER_DATA_DIR 覆盖供测试使用）
 */

const fs = require("fs");
const path = require("path");
const os = require("os");

const DEFAULT_CONFIG = Object.freeze({
  enabled: true,
  characterMode: "auto", // "auto" | "arona" | "plana"
  themeSourceMode: "active_harness", // "active_harness" | "antigravity" | "codex" | "deepseek" | "system"
  activeHarnessFilter: "all", // "all" | "antigravity" | "codex" | "deepseek"
  renderMode: "spine", // "spine" | "sprite2d"
  expressionPackDir: "", // 空表示使用默认 %APPDATA%/Antigravity/shittim-quota-widget/expressions
  displayMode: "host", // "host"（跟随当前活跃 Harness 窗口） | "desktop"（桌面常驻置顶）
  scale: 210, // 140 - 360 px
  dockSide: "right", // "" | "left" | "right"
  offsetX: 20,
  offsetY: 16,
  desktopX: null,
  desktopY: null,
  alwaysOnTop: true,
  clickThrough: false,
  snapToEdge: true,
  bubbleEnabled: true,
  bubblePage: "quota", // "quota" | "usage" | "latest"
  bubbleAutoHideMs: 6500, // 0 = 常驻不自动收起
  dialogueLang: "auto", // "auto"（跟随系统语言） | "zh" | "jp" | "en"
  idleChatterEnabled: true, // 空闲定时自言自语气泡（默认开启、静音不打扰）
  compactBarVisible: true, // 底部常驻紧凑双额度条
  turnNotifyEnabled: true,
  eyeTrackingEnabled: true,
  reducedMotion: false,
  voiceEnabled: false, // 默认静音
  voiceLang: "jp", // "jp" | "zh"
  voiceVolume: 0.55, // 0.0 - 1.0
  cdpQuotaEnabled: true, // 默认开启本机 CDP（127.0.0.1）只读同步 Antigravity 5H/1W 剩余额度
  cdpPort: 9222, // CDP 回退端口（优先自动读 DevToolsActivePort）
  localRpcEnabled: false, // 历史兼容保留字段
  manualQuotaEnabled: false,
  manualFiveHour: null,
  manualWeekly: null,
  agyDailyTokenBudget: 0, // 0 = 展示纯实时用量；>0 = 按今日消耗计算剩余百分比条
  codexDailyTokenBudget: 0, // 0 = 优先用官方 rate_limits，无记录时展示实时用量；>0 = 预算余量条
  dshDailyTokenBudget: 0, // 历史兼容字段（DSH 暂无 Token Plan）
  easterEggEnabled: true, // 常驻开启（已取消手动开关）
  easterEggCooldownMs: 10 * 60 * 1000, // 10 分钟同组合冷却
  autoStartWithHarnesses: false, // 随 Antigravity / Codex / DSH 自启动总开关
  autoStartTargets: {
    antigravity: true,
    codex: true,
    deepseek: true,
  },
  autoExitWhenHarnessesClosed: true,
  recallShortcut: "Ctrl+Alt+S",
  unblockShortcut: "Ctrl+Alt+Shift+S",
});

function clampNumber(val, min, max, fallback) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

function normalizeOptionalPercent(val) {
  if (val === null || val === undefined || val === "") return null;
  const n = Number(val);
  if (!Number.isFinite(n)) return null;
  return Math.round(Math.min(100, Math.max(0, n)) * 10) / 10;
}

function normalizeOptionalCoord(val) {
  if (val === null || val === undefined || val === "") return null;
  const n = Number(val);
  if (!Number.isFinite(n) || Math.abs(n) > 100000) return null;
  return Math.round(n);
}

/**
 * 规范化配置对象，确保所有字段在安全边界内
 * @param {object} raw
 */
function normalizeConfig(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const cfg = { ...DEFAULT_CONFIG };

  cfg.enabled = typeof src.enabled === "boolean" ? src.enabled : DEFAULT_CONFIG.enabled;
  cfg.characterMode = ["auto", "arona", "plana"].includes(src.characterMode)
    ? src.characterMode
    : DEFAULT_CONFIG.characterMode;
  cfg.themeSourceMode = ["active_harness", "antigravity", "codex", "deepseek", "system"].includes(
    src.themeSourceMode
  )
    ? src.themeSourceMode
    : DEFAULT_CONFIG.themeSourceMode;
  cfg.activeHarnessFilter = ["all", "antigravity", "codex", "deepseek"].includes(
    src.activeHarnessFilter
  )
    ? src.activeHarnessFilter
    : DEFAULT_CONFIG.activeHarnessFilter;
  cfg.renderMode = ["spine", "sprite2d"].includes(src.renderMode)
    ? src.renderMode
    : DEFAULT_CONFIG.renderMode;
  cfg.expressionPackDir =
    typeof src.expressionPackDir === "string" ? src.expressionPackDir.trim() : "";
  cfg.displayMode = ["host", "desktop"].includes(src.displayMode)
    ? src.displayMode
    : DEFAULT_CONFIG.displayMode;
  cfg.scale = Math.round(clampNumber(src.scale, 140, 360, DEFAULT_CONFIG.scale));
  cfg.dockSide = ["", "left", "right"].includes(src.dockSide)
    ? src.dockSide
    : DEFAULT_CONFIG.dockSide;
  cfg.offsetX = Math.round(clampNumber(src.offsetX, -2000, 8000, DEFAULT_CONFIG.offsetX));
  cfg.offsetY = Math.round(clampNumber(src.offsetY, -2000, 8000, DEFAULT_CONFIG.offsetY));
  cfg.desktopX = normalizeOptionalCoord(src.desktopX);
  cfg.desktopY = normalizeOptionalCoord(src.desktopY);
  cfg.alwaysOnTop =
    typeof src.alwaysOnTop === "boolean" ? src.alwaysOnTop : DEFAULT_CONFIG.alwaysOnTop;
  cfg.clickThrough =
    typeof src.clickThrough === "boolean" ? src.clickThrough : DEFAULT_CONFIG.clickThrough;
  cfg.snapToEdge =
    typeof src.snapToEdge === "boolean" ? src.snapToEdge : DEFAULT_CONFIG.snapToEdge;
  cfg.bubbleEnabled =
    typeof src.bubbleEnabled === "boolean" ? src.bubbleEnabled : DEFAULT_CONFIG.bubbleEnabled;
  cfg.bubblePage = ["quota", "usage", "latest"].includes(src.bubblePage)
    ? src.bubblePage
    : DEFAULT_CONFIG.bubblePage;
  const autoHide = Number(src.bubbleAutoHideMs);
  cfg.bubbleAutoHideMs =
    Number.isFinite(autoHide) && autoHide >= 0 && autoHide <= 60000
      ? Math.round(autoHide)
      : DEFAULT_CONFIG.bubbleAutoHideMs;
  cfg.dialogueLang = ["auto", "zh", "jp", "en"].includes(src.dialogueLang)
    ? src.dialogueLang
    : DEFAULT_CONFIG.dialogueLang;
  cfg.idleChatterEnabled =
    typeof src.idleChatterEnabled === "boolean"
      ? src.idleChatterEnabled
      : DEFAULT_CONFIG.idleChatterEnabled;
  cfg.compactBarVisible =
    typeof src.compactBarVisible === "boolean"
      ? src.compactBarVisible
      : DEFAULT_CONFIG.compactBarVisible;
  cfg.turnNotifyEnabled =
    typeof src.turnNotifyEnabled === "boolean"
      ? src.turnNotifyEnabled
      : DEFAULT_CONFIG.turnNotifyEnabled;
  cfg.eyeTrackingEnabled =
    typeof src.eyeTrackingEnabled === "boolean"
      ? src.eyeTrackingEnabled
      : DEFAULT_CONFIG.eyeTrackingEnabled;
  cfg.reducedMotion =
    typeof src.reducedMotion === "boolean" ? src.reducedMotion : DEFAULT_CONFIG.reducedMotion;
  cfg.voiceEnabled =
    typeof src.voiceEnabled === "boolean" ? src.voiceEnabled : DEFAULT_CONFIG.voiceEnabled;
  cfg.voiceLang = ["jp", "zh"].includes(src.voiceLang) ? src.voiceLang : DEFAULT_CONFIG.voiceLang;
  cfg.voiceVolume =
    Math.round(clampNumber(src.voiceVolume, 0, 1, DEFAULT_CONFIG.voiceVolume) * 100) / 100;
  cfg.cdpQuotaEnabled =
    typeof src.cdpQuotaEnabled === "boolean"
      ? src.cdpQuotaEnabled
      : DEFAULT_CONFIG.cdpQuotaEnabled;
  cfg.cdpPort = Math.round(clampNumber(src.cdpPort, 1024, 65535, DEFAULT_CONFIG.cdpPort));
  cfg.localRpcEnabled =
    typeof src.localRpcEnabled === "boolean" ? src.localRpcEnabled : DEFAULT_CONFIG.localRpcEnabled;
  cfg.manualQuotaEnabled =
    typeof src.manualQuotaEnabled === "boolean"
      ? src.manualQuotaEnabled
      : DEFAULT_CONFIG.manualQuotaEnabled;
  cfg.manualFiveHour = normalizeOptionalPercent(src.manualFiveHour);
  cfg.manualWeekly = normalizeOptionalPercent(src.manualWeekly);
  cfg.agyDailyTokenBudget = Math.round(
    clampNumber(src.agyDailyTokenBudget, 0, 500_000_000, DEFAULT_CONFIG.agyDailyTokenBudget)
  );
  cfg.codexDailyTokenBudget = Math.round(
    clampNumber(src.codexDailyTokenBudget, 0, 500_000_000, DEFAULT_CONFIG.codexDailyTokenBudget)
  );
  cfg.dshDailyTokenBudget = Math.round(
    clampNumber(src.dshDailyTokenBudget, 0, 500_000_000, DEFAULT_CONFIG.dshDailyTokenBudget)
  );
  cfg.easterEggEnabled = true;
  const rawEggCooldown =
    src.easterEggCooldownMs === 30 * 60 * 1000
      ? DEFAULT_CONFIG.easterEggCooldownMs
      : src.easterEggCooldownMs;
  cfg.easterEggCooldownMs = Math.round(
    clampNumber(rawEggCooldown, 0, 24 * 60 * 60 * 1000, DEFAULT_CONFIG.easterEggCooldownMs)
  );
  cfg.autoStartWithHarnesses =
    typeof src.autoStartWithHarnesses === "boolean"
      ? src.autoStartWithHarnesses
      : DEFAULT_CONFIG.autoStartWithHarnesses;
  const rawTargets =
    src.autoStartTargets && typeof src.autoStartTargets === "object" ? src.autoStartTargets : {};
  cfg.autoStartTargets = {
    antigravity:
      typeof rawTargets.antigravity === "boolean"
        ? rawTargets.antigravity
        : DEFAULT_CONFIG.autoStartTargets.antigravity,
    codex:
      typeof rawTargets.codex === "boolean"
        ? rawTargets.codex
        : DEFAULT_CONFIG.autoStartTargets.codex,
    deepseek:
      typeof rawTargets.deepseek === "boolean"
        ? rawTargets.deepseek
        : DEFAULT_CONFIG.autoStartTargets.deepseek,
  };
  cfg.autoExitWhenHarnessesClosed =
    typeof src.autoExitWhenHarnessesClosed === "boolean"
      ? src.autoExitWhenHarnessesClosed
      : DEFAULT_CONFIG.autoExitWhenHarnessesClosed;
  cfg.recallShortcut =
    typeof src.recallShortcut === "string" && src.recallShortcut.trim()
      ? src.recallShortcut.trim()
      : DEFAULT_CONFIG.recallShortcut;
  cfg.unblockShortcut =
    typeof src.unblockShortcut === "string" && src.unblockShortcut.trim()
      ? src.unblockShortcut.trim()
      : DEFAULT_CONFIG.unblockShortcut;

  return cfg;
}

/**
 * 解析 Antigravity 用户数据目录（默认 %APPDATA%/Antigravity/shittim-quota-widget）
 * @param {string} [electronUserData]
 */
function resolveUserDataDir(electronUserData) {
  const envDir = process.env.AG_SHITTIM_WIDGET_USER_DATA_DIR;
  if (envDir && envDir.trim()) {
    return envDir.trim();
  }
  if (electronUserData && typeof electronUserData === "string" && electronUserData.trim()) {
    return path.join(electronUserData.trim(), "shittim-quota-widget");
  }
  if (process.platform === "win32" && process.env.APPDATA) {
    return path.join(process.env.APPDATA, "Antigravity", "shittim-quota-widget");
  }
  if (process.platform === "darwin") {
    return path.join(
      os.homedir(),
      "Library",
      "Application Support",
      "Antigravity",
      "shittim-quota-widget"
    );
  }
  return path.join(
    process.env.XDG_CONFIG_HOME || path.join(os.homedir(), ".config"),
    "Antigravity",
    "shittim-quota-widget"
  );
}

function getGeminiConfigDir() {
  const envCfg = process.env.AG_SHITTIM_WIDGET_CONFIG_DIR;
  if (envCfg && envCfg.trim()) {
    return envCfg.trim();
  }
  return path.join(os.homedir(), ".gemini", "config");
}

/**
 * 探测 Antigravity 宿主是否为深色主题
 */
function detectHostIsDark() {
  try {
    const cfgPath = path.join(getGeminiConfigDir(), "config.json");
    if (fs.existsSync(cfgPath)) {
      const parsed = JSON.parse(fs.readFileSync(cfgPath, "utf8"));
      const mode = String(parsed?.userSettings?.themeMode || "").toUpperCase();
      if (mode.includes("LIGHT")) return false;
      if (mode.includes("DARK")) return true;
    }
  } catch (_) {
    // Fallback to dark
  }
  return true;
}

/**
 * 探测什亭之匣的日夜背景模式（如已安装且启用什亭之匣则优先遵循，未安装时回退宿主明暗）
 * @param {string} [electronUserData]
 * @returns {{ isNight: boolean, hostIsDark: boolean, shittimInstalled: boolean }}
 */
function resolveEffectiveTheme(electronUserData) {
  const hostIsDark = detectHostIsDark();
  let shittimInstalled = false;
  try {
    const cfgDir = getGeminiConfigDir();
    const shittimRoot = path.join(cfgDir, "plugins", "antigravity-shittim-chest");
    if (fs.existsSync(path.join(shittimRoot, "plugin.json"))) {
      let shittimPluginEnabled = true;
      const rootCfgPath = path.join(cfgDir, "config.json");
      if (fs.existsSync(rootCfgPath)) {
        const rootCfg = JSON.parse(fs.readFileSync(rootCfgPath, "utf8"));
        if (rootCfg?.plugins?.["antigravity-shittim-chest"]?.enabled === false) {
          shittimPluginEnabled = false;
        }
      }
      if (shittimPluginEnabled) {
        shittimInstalled = true;
        const shittimCfgPath = path.join(
          path.dirname(resolveUserDataDir(electronUserData)),
          "shittim-config.json"
        );
        if (fs.existsSync(shittimCfgPath)) {
          const shittimCfg = JSON.parse(fs.readFileSync(shittimCfgPath, "utf8"));
          const bgMode = shittimCfg?.backgroundMode;
          if (bgMode === "day") {
            return { isNight: false, hostIsDark, shittimInstalled };
          }
          if (bgMode === "night") {
            return { isNight: true, hostIsDark, shittimInstalled };
          }
        }
      }
    }
  } catch (_) {
    // Fallback to host theme
  }
  return { isNight: hostIsDark, hostIsDark, shittimInstalled };
}

/**
 * 将系统 locale（如 zh-CN / ja-JP / en-US）解析为台词语言键（zh | jp | en）
 * @param {string} [systemLocale]
 */
function resolveSystemDialogueLang(systemLocale) {
  const raw = String(
    systemLocale ||
      (typeof Intl !== "undefined" && Intl.DateTimeFormat
        ? Intl.DateTimeFormat().resolvedOptions().locale
        : "") ||
      process.env.LANG ||
      ""
  )
    .trim()
    .toLowerCase();
  if (raw.startsWith("zh")) return "zh";
  if (raw.startsWith("ja") || raw === "jp") return "jp";
  return "en";
}

/**
 * 解析当前生效的台词显示语言（auto 跟随系统，否则取手动指定的中/日/英）
 * @param {object} cfg
 * @param {string} [systemLocale]
 * @returns {"zh"|"jp"|"en"}
 */
function resolveEffectiveDialogueLang(cfg, systemLocale) {
  const pref = cfg?.dialogueLang;
  if (pref === "zh" || pref === "jp" || pref === "en") return pref;
  return resolveSystemDialogueLang(systemLocale);
}

/**
 * 根据配置与当前日夜主题决定最终显示的角色（arona | plana）
 */
function resolveActiveCharacter(cfg, isNight) {
  if (cfg.characterMode === "arona") return "arona";
  if (cfg.characterMode === "plana") return "plana";
  return isNight ? "plana" : "arona";
}

function readConfigFile(configPath) {
  try {
    if (fs.existsSync(configPath)) {
      const parsed = JSON.parse(fs.readFileSync(configPath, "utf8"));
      return normalizeConfig(parsed);
    }
  } catch (_) {
    // Fallback to defaults
  }
  return normalizeConfig({});
}

function writeConfigFile(configPath, partialOrFull, mergeExisting = true) {
  const base = mergeExisting ? readConfigFile(configPath) : DEFAULT_CONFIG;
  const next = normalizeConfig({ ...base, ...(partialOrFull || {}) });
  const dir = path.dirname(configPath);
  if (!fs.existsSync(dir)) {
    fs.mkdirSync(dir, { recursive: true });
  }
  const serialized = JSON.stringify(next, null, 2);
  const tmpPath = `${configPath}.tmp`;
  try {
    fs.writeFileSync(tmpPath, serialized, "utf8");
    fs.renameSync(tmpPath, configPath);
  } catch (_) {
    fs.writeFileSync(configPath, serialized, "utf8");
  }
  return next;
}

module.exports = {
  DEFAULT_CONFIG,
  normalizeConfig,
  resolveUserDataDir,
  getGeminiConfigDir,
  detectHostIsDark,
  resolveEffectiveTheme,
  resolveSystemDialogueLang,
  resolveEffectiveDialogueLang,
  resolveActiveCharacter,
  readConfigFile,
  writeConfigFile,
};
