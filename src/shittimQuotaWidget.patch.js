"use strict";

/**
 * 什亭额度挂件 v2.0（Shittim Quota Widget）独立 Electron 主进程总控运行时
 *
 * 核心职责：
 * 1. 受限回环静态与控制面板服务（127.0.0.1:0 + 随机 token），服务 widget/、vendor/、assets/、
 *    外部 expressions/ 差分包及独立设置窗 /settings.html + /api/*；
 * 2. 驱动 Antigravity / Codex / DeepSeek Harness 三端只读日志适配器、可选本机 RPC 与 v3 分类账本；
 * 3. 通过极轻 Rust Win32 流监听三端运行态与前台焦点，实现主题焦点仲裁、多开彩蛋与窗口停靠；
 * 4. 维护系统托盘、独立设置窗、随三端自启/全关释放内存、双层热更新提示与全局快捷键。
 */

Object.defineProperty(exports, "__esModule", { value: true });
exports.initShittimQuotaWidgetRuntime = initShittimQuotaWidgetRuntime;
exports.attachShittimQuotaWidget = attachShittimQuotaWidget;
exports.recallWidgetWindow = recallWidgetWindow;

const electron = require("electron");
const {
  app,
  BrowserWindow,
  screen,
  ipcMain,
  Menu,
  Tray,
  nativeImage,
  nativeTheme,
  globalShortcut,
  powerMonitor,
  shell,
} = electron;
const fs = require("fs");
const path = require("path");
const os = require("os");
const http = require("http");
const crypto = require("crypto");

const {
  resolveUserDataDir,
  getGeminiConfigDir,
  resolveSystemDialogueLang,
  resolveEffectiveDialogueLang,
  resolveActiveCharacter,
  readConfigFile,
  writeConfigFile,
} = require("./runtime/config");
const { WidgetStateMachine } = require("./runtime/state-machine");
const { UsageLedger } = require("./runtime/ledger");
const { TranscriptAdapter } = require("./runtime/transcript-adapter");
const { CodexAdapter } = require("./runtime/adapters/codex");
const { DeepSeekAdapter } = require("./runtime/adapters/deepseek");
const { HybridQuotaAdapter, computeBudgetRemainingPercent } = require("./runtime/quota-adapter");
const { getCharacterSpec } = require("./runtime/dialogue");
const { resolveMultiHarnessTheme } = require("./runtime/theme-resolver");
const { MultiHarnessEasterEgg } = require("./runtime/easter-egg");
const {
  resolveExpressionsBaseDir,
  ensureExpressionsScaffold,
  loadAllExpressionPacks,
} = require("./runtime/expression-pack");
const {
  HarnessMonitor,
  resolveEngineBinaryPath,
  runEngineJson,
} = require("./runtime/harness-monitor");

function resolveDefaultPaths() {
  const prodAssets = path.join(__dirname, "assets");
  if (fs.existsSync(prodAssets)) {
    return { runtimeDir: __dirname, assetsDir: prodAssets };
  }
  return {
    runtimeDir: __dirname,
    assetsDir: path.resolve(__dirname, "..", "assets"),
  };
}

const defaultPaths = resolveDefaultPaths();
const runtimeContext = {
  standalone: true,
  pluginRoot: "",
  runtimeDir: defaultPaths.runtimeDir,
  assetsDir: defaultPaths.assetsDir,
  isDevMode: false,
  devRepoRoot: "",
  engineBinPath: null,
  version: "2.1.0",
  hostBridge: null,
};

let attached = false;
let assetServer = null;
let assetServerPort = 0;
const assetToken = crypto.randomBytes(16).toString("hex");

let widgetWin = null;
let settingsWin = null;
let tray = null;
let config = null;
let configPath = "";
let userDataDir = "";
let expressionsBaseDir = "";
let expressionPacks = null;

let ledger = null;
let sm = null;
let transcriptAdapter = null;
let codexAdapter = null;
let deepSeekAdapter = null;
let quotaAdapter = null;
let harnessMonitor = null;
let easterEgg = null;

let dragState = null;
let contextMenuOpen = false;
let reportedAnchorRect = null;
let lastPlacementMetrics = null;
let cursorTimer = null;
let ledgerSaveTimer = null;
let autoExitTimer = null;
let hadRunningTargetHarness = false;
let isQuitting = false;
let runningSteps = new Set();
let lastConfigSerialized = "";
let registeredShortcuts = [];
let lastHostBounds = null;
let lastActiveHarness = "antigravity";

function initShittimQuotaWidgetRuntime(ctx) {
  if (!ctx || typeof ctx !== "object") return;
  if (typeof ctx.standalone === "boolean") runtimeContext.standalone = ctx.standalone;
  if (typeof ctx.pluginRoot === "string") runtimeContext.pluginRoot = ctx.pluginRoot;
  if (typeof ctx.runtimeDir === "string" && ctx.runtimeDir) runtimeContext.runtimeDir = ctx.runtimeDir;
  if (typeof ctx.assetsDir === "string" && ctx.assetsDir) runtimeContext.assetsDir = ctx.assetsDir;
  if (typeof ctx.isDevMode === "boolean") runtimeContext.isDevMode = ctx.isDevMode;
  if (typeof ctx.devRepoRoot === "string") runtimeContext.devRepoRoot = ctx.devRepoRoot;
  if (typeof ctx.engineBinPath === "string") runtimeContext.engineBinPath = ctx.engineBinPath;
  if (typeof ctx.version === "string" && ctx.version) runtimeContext.version = ctx.version;
  if (ctx.hostBridge && typeof ctx.hostBridge === "object") runtimeContext.hostBridge = ctx.hostBridge;
}

// ==================== 本地受限回环服务（静态资产 + 设置窗 API） ====================
const MIME_MAP = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".cjs": "application/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".png": "image/png",
  ".webp": "image/webp",
  ".gif": "image/gif",
  ".apng": "image/apng",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".svg": "image/svg+xml",
  ".ogg": "audio/ogg",
  ".atlas": "text/plain; charset=utf-8",
  ".skel": "application/octet-stream",
};

function safeResolveUnder(baseDir, relParts) {
  if (!baseDir) return null;
  const baseResolved = path.resolve(baseDir);
  const candidate = path.resolve(baseResolved, ...relParts);
  const rel = path.relative(baseResolved, candidate);
  if (rel.startsWith("..") || path.isAbsolute(rel)) return null;
  return candidate;
}

function readJsonBody(req) {
  return new Promise((resolve) => {
    let raw = "";
    req.on("data", (chunk) => {
      raw += chunk;
      if (raw.length > 256 * 1024) raw = raw.slice(0, 256 * 1024);
    });
    req.on("end", () => {
      try {
        resolve(raw ? JSON.parse(raw) : {});
      } catch (_) {
        resolve({});
      }
    });
    req.on("error", () => resolve({}));
  });
}

function sendJson(res, statusCode, payload) {
  const buf = Buffer.from(JSON.stringify(payload), "utf8");
  res.writeHead(statusCode, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": String(buf.length),
    "Cache-Control": "no-store",
  });
  res.end(buf);
}

async function handleApiRoute(req, res, pathname) {
  const engineBin = resolveEngineBinaryPath(runtimeContext);

  if (req.method === "GET" && pathname === "/api/state") {
    const theme = computeCurrentTheme();
    const updateState = runtimeContext.hostBridge?.getState
      ? runtimeContext.hostBridge.getState()
      : { version: runtimeContext.version, standalone: runtimeContext.standalone };
    const autostart = engineBin
      ? await runEngineJson(engineBin, ["autostart", "--json"], 6000)
      : { ok: false, enabled: Boolean(config?.autoStartWithHarnesses) };
    sendJson(res, 200, {
      ok: true,
      config,
      theme,
      isNight: theme.isNight,
      dialogueLang: getEffectiveDialogueLang(),
      systemDialogueLang: getSystemDialogueLang(),
      updateState,
      autostart,
      harnesses: harnessMonitor ? harnessMonitor.snapshot : { running: [] },
      quotaWindows: quotaAdapter ? quotaAdapter.snapshot : null,
      expressionPacks,
      expressionsBaseDir,
      standalone: runtimeContext.standalone,
    });
    return;
  }

  if (req.method === "POST" && pathname === "/api/config") {
    const partial = await readJsonBody(req);
    const prevAutoStart = Boolean(config?.autoStartWithHarnesses);
    applyConfigUpdate(partial, true);

    // 若用户切换了「随三端自启动」，立刻同步 Windows 注册表与极轻 Rust 守望进程
    if (
      typeof partial.autoStartWithHarnesses === "boolean" &&
      partial.autoStartWithHarnesses !== prevAutoStart &&
      engineBin
    ) {
      const args = [
        "autostart",
        "--enable",
        partial.autoStartWithHarnesses ? "true" : "false",
        "--json",
      ];
      if (runtimeContext.hostBridge?.appExePath) {
        args.push("--app-exe", runtimeContext.hostBridge.appExePath);
      }
      if (runtimeContext.devRepoRoot) {
        args.push("--dev-repo", runtimeContext.devRepoRoot);
      }
      await runEngineJson(engineBin, args, 8000);
    }

    sendJson(res, 200, { ok: true, config });
    return;
  }

  if (req.method === "POST" && pathname === "/api/refresh") {
    refreshAllDataSources();
    const qRes = await quotaAdapter.triggerManualRefresh();
    publishSnapshot();
    sendJson(res, 200, { ok: true, quota: qRes });
    return;
  }

  if (req.method === "POST" && pathname === "/api/open-expressions") {
    reloadExpressionPacks();
    ensureExpressionsScaffold(expressionsBaseDir);
    try {
      await shell.openPath(expressionsBaseDir);
      sendJson(res, 200, { ok: true, dir: expressionsBaseDir });
    } catch (err) {
      sendJson(res, 500, { ok: false, error: String(err?.message || err) });
    }
    return;
  }

  if (req.method === "POST" && pathname === "/api/reload-expressions") {
    reloadExpressionPacks();
    publishSnapshot();
    sendJson(res, 200, { ok: true, expressionPacks });
    return;
  }

  if (req.method === "POST" && pathname === "/api/update/config") {
    const body = await readJsonBody(req);
    const nextState = runtimeContext.hostBridge?.saveUpdateConfig
      ? await runtimeContext.hostBridge.saveUpdateConfig(body)
      : {};
    sendJson(res, 200, { ok: true, updateState: nextState });
    return;
  }

  if (req.method === "POST" && pathname === "/api/update/check") {
    if (!runtimeContext.hostBridge?.checkForUpdate) {
      sendJson(res, 200, { ok: false, error: "当前运行模式未挂载更新桥接" });
      return;
    }
    const result = await runtimeContext.hostBridge.checkForUpdate(true);
    sendJson(res, 200, {
      ok: Boolean(result?.ok),
      result,
      error: result?.error,
      updateState: result?.state || runtimeContext.hostBridge.getState(),
    });
    return;
  }

  if (req.method === "POST" && pathname === "/api/relaunch") {
    sendJson(res, 200, { ok: true });
    setTimeout(() => {
      if (runtimeContext.hostBridge?.triggerRelaunch) {
        runtimeContext.hostBridge.triggerRelaunch();
      } else {
        app.relaunch();
        app.exit(0);
      }
    }, 200);
    return;
  }

  sendJson(res, 404, { ok: false, error: "Not found" });
}

function ensureAssetServer() {
  if (assetServer && assetServerPort > 0) {
    return Promise.resolve(assetServerPort);
  }
  return new Promise((resolve, reject) => {
    assetServer = http.createServer((req, res) => {
      (async () => {
        const reqUrl = new URL(req.url || "/", "http://127.0.0.1");
        const pathname = decodeURIComponent(reqUrl.pathname || "/");
        if (pathname.includes("\0") || pathname.includes("..")) {
          res.writeHead(400);
          res.end("Bad request");
          return;
        }

        const qTok = reqUrl.searchParams.get("t");
        const hdrTok = String(req.headers["x-sidecar-token"] || "");
        const cookieHeader = String(req.headers.cookie || "");
        const hasCookie = cookieHeader.includes(`shittim_w_tok=${assetToken}`);
        if (qTok !== assetToken && hdrTok !== assetToken && !hasCookie) {
          res.writeHead(403);
          res.end("Forbidden");
          return;
        }

        if (pathname.startsWith("/api/")) {
          await handleApiRoute(req, res, pathname);
          return;
        }

        if (req.method !== "GET" && req.method !== "HEAD") {
          res.writeHead(405);
          res.end();
          return;
        }

        if (pathname === "/preload.js") {
          const js = `(function(){var t=new URLSearchParams(window.location.search).get('t')||'';window.sidecar={fetch:function(u,o){o=o||{};var h=new Headers(o.headers||{});h.set('Content-Type','application/json');if(t)h.set('X-Sidecar-Token',t);return fetch(u,Object.assign({},o,{headers:h}));}};})();`;
          const buf = Buffer.from(js, "utf8");
          res.writeHead(200, {
            "Content-Type": "application/javascript; charset=utf-8",
            "Content-Length": String(buf.length),
            "Cache-Control": "no-store",
          });
          res.end(req.method === "HEAD" ? undefined : buf);
          return;
        }

        let targetFile = null;
        if (pathname === "/" || pathname === "/index.html") {
          targetFile = safeResolveUnder(path.join(runtimeContext.runtimeDir, "widget"), ["index.html"]);
        } else if (pathname === "/settings.html") {
          targetFile = safeResolveUnder(runtimeContext.runtimeDir, ["sidecar-panel.html"]);
        } else if (pathname.startsWith("/widget/")) {
          const rest = pathname.slice("/widget/".length).split("/").filter(Boolean);
          targetFile = safeResolveUnder(path.join(runtimeContext.runtimeDir, "widget"), rest);
        } else if (pathname.startsWith("/vendor/")) {
          const rest = pathname.slice("/vendor/".length).split("/").filter(Boolean);
          targetFile = safeResolveUnder(path.join(runtimeContext.runtimeDir, "vendor"), rest);
        } else if (pathname.startsWith("/assets/")) {
          const rest = pathname.slice("/assets/".length).split("/").filter(Boolean);
          targetFile = safeResolveUnder(runtimeContext.assetsDir, rest);
        } else if (pathname.startsWith("/expressions/")) {
          const rest = pathname.slice("/expressions/".length).split("/").filter(Boolean);
          targetFile = safeResolveUnder(expressionsBaseDir, rest);
        }

        if (!targetFile || !fs.existsSync(targetFile) || !fs.statSync(targetFile).isFile()) {
          res.writeHead(404);
          res.end("Not found");
          return;
        }

        const ext = path.extname(targetFile).toLowerCase();
        const mime = MIME_MAP[ext] || "application/octet-stream";
        const headers = {
          "Content-Type": mime,
          "Cache-Control": "no-store",
        };
        if (qTok === assetToken && !hasCookie) {
          headers["Set-Cookie"] = `shittim_w_tok=${assetToken}; Path=/; HttpOnly; SameSite=Strict`;
        }
        const data = fs.readFileSync(targetFile);
        headers["Content-Length"] = String(data.length);
        res.writeHead(200, headers);
        res.end(req.method === "HEAD" ? undefined : data);
      })().catch(() => {
        try {
          res.writeHead(500);
          res.end("Internal error");
        } catch (_) {}
      });
    });

    assetServer.on("error", reject);
    assetServer.listen(0, "127.0.0.1", () => {
      const addr = assetServer.address();
      assetServerPort = addr && typeof addr === "object" ? addr.port : 0;
      resolve(assetServerPort);
    });
  });
}

// ==================== 主题仲裁、角色与窗口几何 ====================
function computeCurrentTheme() {
  const monitorSnap = harnessMonitor ? harnessMonitor.snapshot : {};
  const mode = config?.themeSourceMode || "active_harness";
  const systemIsDark = mode === "system" ? Boolean(nativeTheme && nativeTheme.shouldUseDarkColors) : false;
  return resolveMultiHarnessTheme({
    themeSourceMode: mode,
    runningHarnesses: monitorSnap.running || [],
    foregroundHarness: monitorSnap.debouncedForegroundHarness || null,
    lastFocusedHarness: monitorSnap.lastFocusedHarness || lastActiveHarness,
    systemIsDark,
    userDataDir,
    electronUserData: app.getPath("userData"),
  });
}

function reloadExpressionPacks() {
  expressionsBaseDir = resolveExpressionsBaseDir(userDataDir, config?.expressionPackDir);
  ensureExpressionsScaffold(expressionsBaseDir);
  expressionPacks = loadAllExpressionPacks(expressionsBaseDir, runtimeContext.assetsDir);
}

function getSystemDialogueLang() {
  const sysLocale = app && typeof app.getLocale === "function" ? app.getLocale() : "";
  return resolveSystemDialogueLang(sysLocale);
}

function getEffectiveDialogueLang() {
  const sysLocale = app && typeof app.getLocale === "function" ? app.getLocale() : "";
  return resolveEffectiveDialogueLang(config, sysLocale);
}

const POPOVER_RESERVE_TOP = 280;
const POPOVER_RESERVE_BOTTOM = 280;
const COMPACT_BAR_RESERVE = 34;
const SNAP_THRESHOLD_PX = 24;

function computeWindowDims(scale) {
  const s = Math.round(Math.max(140, Math.min(360, Number(scale) || 210)));
  return {
    width: Math.max(s + 56, 664 - s),
    height: POPOVER_RESERVE_TOP + Math.round(s * 1.42) + COMPACT_BAR_RESERVE + POPOVER_RESERVE_BOTTOM,
  };
}

function defaultAnchorRect(scale, compactBarVisible = true) {
  const s = Math.round(Math.max(140, Math.min(360, Number(scale) || 210)));
  const dim = computeWindowDims(s);
  const stageH = Math.round(s * 1.42);
  const compactH = compactBarVisible ? 32 : 0;
  return {
    x: Math.round((dim.width - s) / 2),
    y: POPOVER_RESERVE_TOP,
    width: s,
    height: stageH + compactH,
  };
}

function resolveEffectiveAnchor(cfg, reported = reportedAnchorRect) {
  const dim = computeWindowDims(cfg.scale);
  if (
    reported &&
    Number.isFinite(reported.x) &&
    Number.isFinite(reported.y) &&
    Number.isFinite(reported.width) &&
    Number.isFinite(reported.height) &&
    reported.width >= 40 &&
    reported.height >= 40 &&
    reported.x >= -1 &&
    reported.y >= -1 &&
    reported.x + reported.width <= dim.width + 2 &&
    reported.y + reported.height <= dim.height + 2
  ) {
    return {
      x: Math.round(Math.max(0, Math.min(dim.width, reported.x))),
      y: Math.round(Math.max(0, Math.min(dim.height, reported.y))),
      width: Math.round(Math.min(dim.width, reported.width)),
      height: Math.round(Math.min(dim.height, reported.height)),
    };
  }
  return defaultAnchorRect(cfg.scale, cfg.compactBarVisible !== false);
}

function clampWindowInBoundsByAnchor(x, y, bounds, anchor) {
  const minX = bounds.x - anchor.x;
  const maxX = Math.max(minX, bounds.x + bounds.width - (anchor.x + anchor.width));
  const minY = bounds.y - anchor.y;
  const maxY = Math.max(minY, bounds.y + bounds.height - (anchor.y + anchor.height));
  return {
    x: Math.round(Math.max(minX, Math.min(maxX, x))),
    y: Math.round(Math.max(minY, Math.min(maxY, y))),
    minX,
    maxX,
    minY,
    maxY,
  };
}

function snapWindowInBoundsByAnchor(x, y, bounds, anchor, snapPx, snapEnabled) {
  const c = clampWindowInBoundsByAnchor(x, y, bounds, anchor);
  let nx = c.x;
  let ny = c.y;
  let dockSide = "";
  if (snapEnabled && snapPx > 0) {
    const distLeft = nx - c.minX;
    const distRight = c.maxX - nx;
    if (distLeft <= snapPx && distLeft <= distRight) {
      nx = c.minX;
      dockSide = "left";
    } else if (distRight <= snapPx) {
      nx = c.maxX;
      dockSide = "right";
    }
    const distTop = ny - c.minY;
    const distBottom = c.maxY - ny;
    if (distTop <= snapPx && distTop <= distBottom) {
      ny = c.minY;
    } else if (distBottom <= snapPx) {
      ny = c.maxY;
    }
  }
  return { x: Math.round(nx), y: Math.round(ny), dockSide };
}

function clampRectToWorkArea(x, y, w, h, anchor = null) {
  const a = anchor || resolveEffectiveAnchor(config || { scale: 210, compactBarVisible: true });
  const probePt =
    Number.isFinite(x) && Number.isFinite(y)
      ? { x: Math.round(x + a.x + a.width / 2), y: Math.round(y + a.y + a.height / 2) }
      : { x: 0, y: 0 };
  const display = screen.getDisplayNearestPoint(probePt);
  const area = display.workArea;
  const rawX = Number.isFinite(x) ? x : area.x + area.width - (a.x + a.width);
  const rawY = Number.isFinite(y) ? y : area.y + area.height - (a.y + a.height);
  const clamped = clampWindowInBoundsByAnchor(rawX, rawY, area, a);
  return { x: clamped.x, y: clamped.y, width: w, height: h, area };
}

/**
 * 按人物可见边界 0px 贴合宿主 Harness 窗口内部（透明弹窗槽允许探出宿主外缘，但受显示器兜底避让）
 */
function computeHostDockedBounds(hostBounds, cfg, anchor = null) {
  const dim = computeWindowDims(cfg.scale);
  const a = anchor || resolveEffectiveAnchor(cfg);
  const offX = Math.round(cfg.offsetX ?? 0);
  const offY = Math.round(cfg.offsetY ?? 0);
  let rawX;
  if (cfg.dockSide === "left") {
    rawX = hostBounds.x - a.x;
  } else if (cfg.dockSide === "right") {
    rawX = hostBounds.x + hostBounds.width - (a.x + a.width);
  } else {
    rawX = hostBounds.x + hostBounds.width - (a.x + a.width) - offX;
  }
  const rawY = hostBounds.y + hostBounds.height - (a.y + a.height) - offY;
  const clamped = clampWindowInBoundsByAnchor(rawX, rawY, hostBounds, a);
  return { x: clamped.x, y: clamped.y, width: dim.width, height: dim.height };
}

function computePlacementMetrics(winRect, anchor) {
  const display = screen.getDisplayNearestPoint({
    x: Math.round(winRect.x + anchor.x + anchor.width / 2),
    y: Math.round(winRect.y + anchor.y + anchor.height / 2),
  });
  const area = display.workArea;
  const anchorTop = winRect.y + anchor.y;
  const anchorBottom = anchorTop + anchor.height;
  const anchorCenterX = winRect.x + anchor.x + anchor.width / 2;
  return {
    spaceTop: Math.max(0, anchorTop - area.y),
    spaceBottom: Math.max(0, area.y + area.height - anchorBottom),
    anchorCenterScreenX: anchorCenterX - area.x,
    workWidth: Math.max(1, area.width),
    windowWidth: Math.max(1, winRect.width),
    anchorLeft: anchor.x,
    anchorTop: anchor.y,
    anchorWidth: anchor.width,
    anchorHeight: anchor.height,
  };
}

function emitPlacementIfChanged(winRect) {
  if (!widgetWin || widgetWin.isDestroyed() || !winRect || !config) return;
  const anchor = resolveEffectiveAnchor(config);
  const next = computePlacementMetrics(winRect, anchor);
  const prev = lastPlacementMetrics;
  const changed =
    !prev ||
    Math.abs(prev.spaceTop - next.spaceTop) > 1 ||
    Math.abs(prev.spaceBottom - next.spaceBottom) > 1 ||
    Math.abs(prev.anchorCenterScreenX - next.anchorCenterScreenX) > 1 ||
    Math.abs(prev.workWidth - next.workWidth) > 1 ||
    Math.abs(prev.windowWidth - next.windowWidth) > 1 ||
    Math.abs(prev.anchorLeft - next.anchorLeft) > 1 ||
    Math.abs(prev.anchorTop - next.anchorTop) > 1 ||
    Math.abs(prev.anchorWidth - next.anchorWidth) > 1 ||
    Math.abs(prev.anchorHeight - next.anchorHeight) > 1;
  if (!changed) return;
  lastPlacementMetrics = next;
  try {
    widgetWin.webContents.send("shittim-widget:placement", next);
  } catch (_) {}
}

function resolveActiveHarness() {
  const monitorSnap = harnessMonitor ? harnessMonitor.snapshot : {};
  const running = monitorSnap.running || [];
  if (monitorSnap.debouncedForegroundHarness && running.includes(monitorSnap.debouncedForegroundHarness)) {
    lastActiveHarness = monitorSnap.debouncedForegroundHarness;
    return lastActiveHarness;
  }
  if (monitorSnap.lastFocusedHarness && running.includes(monitorSnap.lastFocusedHarness)) {
    lastActiveHarness = monitorSnap.lastFocusedHarness;
    return lastActiveHarness;
  }
  if (running.length > 0) {
    lastActiveHarness = running[0];
    return lastActiveHarness;
  }
  return lastActiveHarness || "antigravity";
}

function buildSnapshot() {
  const theme = computeCurrentTheme();
  const charId = resolveActiveCharacter(config, theme.isNight);
  const baseSpec = getCharacterSpec(charId);
  const charPack = expressionPacks ? expressionPacks[charId] : null;
  const mergedSpec = {
    ...baseSpec,
    stateAnimations: {
      ...baseSpec.stateAnimations,
      ...(charPack?.spineOverrides || {}),
    },
  };

  const monitorSnap = harnessMonitor ? harnessMonitor.snapshot : { running: [] };
  const activeHarness = resolveActiveHarness();
  const updateState = runtimeContext.hostBridge?.getState
    ? runtimeContext.hostBridge.getState()
    : { version: runtimeContext.version };

  return {
    version: updateState.version || runtimeContext.version,
    standalone: runtimeContext.standalone,
    assetToken,
    config,
    dialogueLang: getEffectiveDialogueLang(),
    systemDialogueLang: getSystemDialogueLang(),
    theme,
    state: sm.currentState,
    persistentState: sm.persistentState,
    characterSpec: mergedSpec,
    expressionPack: charPack,
    quotaWindows: quotaAdapter.snapshot,
    codexQuota: codexAdapter ? codexAdapter.quotaSnapshot : null,
    harnesses: {
      running: monitorSnap.running || [],
      foreground: monitorSnap.debouncedForegroundHarness || null,
      active: activeHarness,
      hasThemeConflict: Boolean(theme.hasThemeConflict),
    },
    updateState,
    ledger: ledger.getSnapshot(),
    placement: lastPlacementMetrics,
  };
}

function publishSnapshot() {
  if (!widgetWin || widgetWin.isDestroyed()) return;
  try {
    widgetWin.webContents.send("shittim-widget:snapshot", buildSnapshot());
  } catch (_) {}
}

function syncQuotaWarningState() {
  if (!sm) return;
  if (!["idle", "warning"].includes(sm.persistentState)) return;
  const snap = ledger ? ledger.getSnapshot() : {};
  const agyToday = snap?.byHarness?.antigravity?.todayTokens?.total ?? 0;
  const codexToday = snap?.byHarness?.codex?.todayTokens?.total ?? 0;
  const agyBudgetPct = computeBudgetRemainingPercent(agyToday, config.agyDailyTokenBudget);
  const codexBudgetPct = computeBudgetRemainingPercent(codexToday, config.codexDailyTokenBudget);

  const vals = [
    ...(config.manualQuotaEnabled ? [config.manualFiveHour, config.manualWeekly] : []),
    ...(quotaAdapter?.snapshot?.source === "cdp"
      ? [quotaAdapter.snapshot.fiveHour, quotaAdapter.snapshot.weekly]
      : []),
    agyBudgetPct,
    codexAdapter?.quotaSnapshot?.fiveHour ?? null,
    codexAdapter?.quotaSnapshot?.weekly ?? null,
    codexBudgetPct,
  ];
  const low = vals.some((v) => typeof v === "number" && Number.isFinite(v) && v <= 20);
  sm.setPersistentState(low ? "warning" : "idle");
}

function syncWindowPlacement() {
  if (!widgetWin || widgetWin.isDestroyed() || dragState) return;
  if (!config.enabled) {
    if (widgetWin.isVisible()) widgetWin.hide();
    return;
  }

  if (config.displayMode === "host") {
    const mon = harnessMonitor?.snapshot || {};
    const fgHarness = mon.foregroundHarness || null;
    const fb = mon.foregroundBounds || null;
    const ownFocused = Boolean(
      contextMenuOpen ||
        (widgetWin && !widgetWin.isDestroyed() && widgetWin.isFocused()) ||
        (settingsWin && !settingsWin.isDestroyed() && settingsWin.isFocused())
    );

    let hb = null;
    if (fgHarness && fb && !fb.minimized && fb.width >= 320 && fb.height >= 240) {
      lastHostBounds = fb;
      hb = fb;
    } else if (ownFocused && lastHostBounds) {
      hb = lastHostBounds;
    }

    // 窗口跟随开启时，仅当前台为对应 Harness（或挂件自身交互中）时显示；切去浏览器/桌面或最小化时自动隐藏
    if (!hb) {
      if (widgetWin.isVisible()) widgetWin.hide();
      return;
    }

    const target = computeHostDockedBounds(hb, config);
    const old = widgetWin.getBounds();
    if (
      Math.abs(old.x - target.x) > 1 ||
      Math.abs(old.y - target.y) > 1 ||
      Math.abs(old.width - target.width) > 1 ||
      Math.abs(old.height - target.height) > 1
    ) {
      widgetWin.setBounds(target);
    }

    try {
      widgetWin.setAlwaysOnTop(true, "floating");
    } catch (_) {
      widgetWin.setAlwaysOnTop(true);
    }
    if (!widgetWin.isVisible()) widgetWin.showInactive();
    emitPlacementIfChanged(target);
  } else {
    // 关闭窗口跟随（桌面常驻模式）：按人物可见边界 0px 限位恢复已保存坐标
    const dim = computeWindowDims(config.scale);
    const placed = clampRectToWorkArea(config.desktopX, config.desktopY, dim.width, dim.height);
    const old = widgetWin.getBounds();
    if (
      Math.abs(old.x - placed.x) > 1 ||
      Math.abs(old.y - placed.y) > 1 ||
      Math.abs(old.width - placed.width) > 1 ||
      Math.abs(old.height - placed.height) > 1
    ) {
      widgetWin.setBounds({ x: placed.x, y: placed.y, width: placed.width, height: placed.height });
    }
    const shouldTop = Boolean(config.alwaysOnTop);
    try {
      widgetWin.setAlwaysOnTop(shouldTop, "screen-saver");
    } catch (_) {
      widgetWin.setAlwaysOnTop(shouldTop);
    }
    if (!widgetWin.isVisible()) widgetWin.showInactive();
    emitPlacementIfChanged(placed);
  }

  widgetWin.setIgnoreMouseEvents(Boolean(config.clickThrough), { forward: true });
}

function dockWidget(side) {
  if (config.displayMode === "desktop" && widgetWin && !widgetWin.isDestroyed()) {
    const a = resolveEffectiveAnchor(config);
    const cur = widgetWin.getBounds();
    const area = screen.getDisplayNearestPoint({
      x: Math.round(cur.x + a.x + a.width / 2),
      y: Math.round(cur.y + a.y + a.height / 2),
    }).workArea;
    applyConfigUpdate({
      desktopX: side === "left" ? area.x - a.x : area.x + area.width - (a.x + a.width),
      desktopY: area.y + area.height - (a.y + a.height),
    });
  } else {
    // 宿主模式停靠仅更新宿主偏移，绝不覆写桌面原位坐标
    applyConfigUpdate({
      dockSide: side,
      offsetX: 0,
      offsetY: 0,
    });
  }
}

function resetWidgetPosition() {
  applyConfigUpdate({
    dockSide: "right",
    offsetX: 0,
    offsetY: 0,
    desktopX: null,
    desktopY: null,
  });
}

function recallWidgetWindow() {
  if (!config) return;
  applyConfigUpdate({ enabled: true, clickThrough: false });
  if (widgetWin && !widgetWin.isDestroyed()) {
    widgetWin.showInactive();
  }
}

function refreshAllDataSources() {
  if (transcriptAdapter) transcriptAdapter.scan();
  if (codexAdapter) codexAdapter.scan();
  if (deepSeekAdapter) deepSeekAdapter.scan();
}

// ==================== 独立设置窗与系统托盘 ====================
async function openSettingsWindow() {
  if (settingsWin && !settingsWin.isDestroyed()) {
    if (settingsWin.isMinimized()) settingsWin.restore();
    settingsWin.focus();
    return;
  }
  const port = await ensureAssetServer();
  const iconPath = path.join(runtimeContext.assetsDir, "logo.png");
  settingsWin = new BrowserWindow({
    width: 460,
    height: 760,
    minWidth: 380,
    minHeight: 540,
    title: "SHITTIM QUOTA WIDGET // 控制面板",
    icon: fs.existsSync(iconPath) ? iconPath : undefined,
    autoHideMenuBar: true,
    webPreferences: {
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      webSecurity: true,
    },
  });
  settingsWin.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  settingsWin.on("closed", () => {
    settingsWin = null;
  });
  await settingsWin.loadURL(`http://127.0.0.1:${port}/settings.html?t=${encodeURIComponent(assetToken)}`);
}

function ensureSystemTray() {
  if (tray) return;
  try {
    const iconPath = path.join(runtimeContext.assetsDir, "logo.png");
    const icon = fs.existsSync(iconPath)
      ? nativeImage.createFromPath(iconPath).resize({ width: 18, height: 18 })
      : nativeImage.createEmpty();
    tray = new Tray(icon);
    tray.setToolTip(`什亭额度挂件 v${runtimeContext.version}`);
    tray.on("double-click", () => void openSettingsWindow());
    rebuildTrayMenu();
  } catch (err) {
    console.warn("[ShittimQuotaWidget] 创建系统托盘失败:", err);
  }
}

function rebuildTrayMenu() {
  if (!tray) return;
  const menu = Menu.buildFromTemplate([
    { label: `什亭额度挂件 v${runtimeContext.version}`, enabled: false },
    { type: "separator" },
    { label: "打开控制面板", click: () => void openSettingsWindow() },
    { label: "显示挂件", click: () => recallWidgetWindow() },
    {
      label: "立即刷新额度与用量",
      click: () => {
        refreshAllDataSources();
        void quotaAdapter.triggerManualRefresh().then(() => publishSnapshot());
      },
    },
    { type: "separator" },
    {
      label: "检查更新",
      click: async () => {
        if (runtimeContext.hostBridge?.checkForUpdate) {
          await runtimeContext.hostBridge.checkForUpdate(true);
          publishSnapshot();
        }
      },
    },
    {
      label: "打开表情素材目录",
      click: () => {
        reloadExpressionPacks();
        void shell.openPath(expressionsBaseDir);
      },
    },
    { type: "separator" },
    {
      label: "退出",
      click: () => {
        isQuitting = true;
        app.quit();
      },
    },
  ]);
  tray.setContextMenu(menu);
}

function showContextMenu() {
  if (!widgetWin || widgetWin.isDestroyed()) return;
  const menu = Menu.buildFromTemplate([
    { label: "什亭额度挂件", enabled: false },
    { type: "separator" },
    ...(runtimeContext.standalone
      ? [{ label: "打开控制面板", click: () => void openSettingsWindow() }]
      : []),
    {
      label: "角色与主题",
      submenu: [
        {
          label: "跟随日夜自动切换",
          type: "radio",
          checked: config.characterMode === "auto",
          click: () => applyConfigUpdate({ characterMode: "auto" }),
        },
        {
          label: "始终显示阿罗娜",
          type: "radio",
          checked: config.characterMode === "arona",
          click: () => applyConfigUpdate({ characterMode: "arona" }),
        },
        {
          label: "始终显示普拉娜",
          type: "radio",
          checked: config.characterMode === "plana",
          click: () => applyConfigUpdate({ characterMode: "plana" }),
        },
        { type: "separator" },
        {
          label: "主题跟随当前窗口",
          type: "radio",
          checked: config.themeSourceMode === "active_harness",
          click: () => applyConfigUpdate({ themeSourceMode: "active_harness" }),
        },
        {
          label: "主题跟随 Antigravity",
          type: "radio",
          checked: config.themeSourceMode === "antigravity",
          click: () => applyConfigUpdate({ themeSourceMode: "antigravity" }),
        },
        {
          label: "主题跟随 Codex",
          type: "radio",
          checked: config.themeSourceMode === "codex",
          click: () => applyConfigUpdate({ themeSourceMode: "codex" }),
        },
        {
          label: "主题跟随 DeepSeek",
          type: "radio",
          checked: config.themeSourceMode === "deepseek",
          click: () => applyConfigUpdate({ themeSourceMode: "deepseek" }),
        },
        {
          label: "主题跟随系统",
          type: "radio",
          checked: config.themeSourceMode === "system",
          click: () => applyConfigUpdate({ themeSourceMode: "system" }),
        },
      ],
    },
    {
      label: "渲染方式",
      submenu: [
        {
          label: "Spine 动态骨骼",
          type: "radio",
          checked: config.renderMode === "spine",
          click: () => applyConfigUpdate({ renderMode: "spine" }),
        },
        {
          label: "2D 静态差分",
          type: "radio",
          checked: config.renderMode === "sprite2d",
          click: () => applyConfigUpdate({ renderMode: "sprite2d" }),
        },
        { type: "separator" },
        {
          label: "打开表情素材目录",
          click: () => {
            reloadExpressionPacks();
            void shell.openPath(expressionsBaseDir);
          },
        },
      ],
    },
    {
      label: "跟随应用窗口",
      type: "checkbox",
      checked: config.displayMode === "host",
      click: () =>
        applyConfigUpdate({
          displayMode: config.displayMode === "host" ? "desktop" : "host",
        }),
    },
    {
      label: "底部额度条",
      type: "checkbox",
      checked: config.compactBarVisible,
      click: () => applyConfigUpdate({ compactBarVisible: !config.compactBarVisible }),
    },
    {
      label: "台词语言",
      submenu: [
        {
          label: `跟随系统 · ${{ zh: "中文", jp: "日本語", en: "English" }[getSystemDialogueLang()] || "English"}`,
          type: "radio",
          checked: config.dialogueLang === "auto",
          click: () => applyConfigUpdate({ dialogueLang: "auto" }),
        },
        {
          label: "中文",
          type: "radio",
          checked: config.dialogueLang === "zh",
          click: () => applyConfigUpdate({ dialogueLang: "zh" }),
        },
        {
          label: "日本語",
          type: "radio",
          checked: config.dialogueLang === "jp",
          click: () => applyConfigUpdate({ dialogueLang: "jp" }),
        },
        {
          label: "English",
          type: "radio",
          checked: config.dialogueLang === "en",
          click: () => applyConfigUpdate({ dialogueLang: "en" }),
        },
        { type: "separator" },
        {
          label: "待机随机台词",
          type: "checkbox",
          checked: config.idleChatterEnabled !== false,
          click: () => applyConfigUpdate({ idleChatterEnabled: config.idleChatterEnabled === false }),
        },
      ],
    },
    {
      label: "角色语音",
      submenu: [
        {
          label: "开启语音",
          type: "checkbox",
          checked: config.voiceEnabled,
          click: () => applyConfigUpdate({ voiceEnabled: !config.voiceEnabled }),
        },
        { type: "separator" },
        {
          label: "日语配音",
          type: "radio",
          checked: config.voiceLang !== "zh",
          click: () => applyConfigUpdate({ voiceLang: "jp" }),
        },
        {
          label: "中文配音",
          type: "radio",
          checked: config.voiceLang === "zh",
          click: () => applyConfigUpdate({ voiceLang: "zh" }),
        },
      ],
    },
    {
      label: `鼠标穿透 · ${config.unblockShortcut} 恢复`,
      type: "checkbox",
      checked: config.clickThrough,
      click: () => applyConfigUpdate({ clickThrough: !config.clickThrough }),
    },
    { type: "separator" },
    { label: "停靠左下角", click: () => dockWidget("left") },
    { label: "停靠右下角", click: () => dockWidget("right") },
    { label: "重置位置", click: () => resetWidgetPosition() },
    {
      label: "刷新额度与用量",
      click: () => {
        refreshAllDataSources();
        void quotaAdapter.triggerManualRefresh().then(() => publishSnapshot());
      },
    },
    { type: "separator" },
    {
      label: "隐藏挂件",
      click: () => applyConfigUpdate({ enabled: false }),
    },
    ...(runtimeContext.standalone
      ? [
          {
            label: "退出",
            click: () => {
              isQuitting = true;
              app.quit();
            },
          },
        ]
      : []),
  ]);
  contextMenuOpen = true;
  menu.popup({
    window: widgetWin,
    callback: () => {
      contextMenuOpen = false;
      setTimeout(() => syncWindowPlacement(), 120);
    },
  });
}

function registerShortcuts() {
  for (const acc of registeredShortcuts) {
    try {
      globalShortcut.unregister(acc);
    } catch (_) {}
  }
  registeredShortcuts = [];
  if (!app.isReady()) return;

  const recallAcc = (config.recallShortcut || "Ctrl+Alt+S").replace(/^Ctrl\+/i, "CommandOrControl+");
  const unblockAcc = (config.unblockShortcut || "Ctrl+Alt+Shift+S").replace(/^Ctrl\+/i, "CommandOrControl+");

  try {
    if (globalShortcut.register(recallAcc, () => recallWidgetWindow())) {
      registeredShortcuts.push(recallAcc);
    }
  } catch (_) {}

  try {
    if (
      globalShortcut.register(unblockAcc, () => {
        applyConfigUpdate({ enabled: true, clickThrough: false });
      })
    ) {
      registeredShortcuts.push(unblockAcc);
    }
  } catch (_) {}
}

function applyConfigUpdate(partial, persist = true) {
  const prevCdpEnabled = config.cdpQuotaEnabled;
  const prevCdpPort = config.cdpPort;
  const prevPackDir = config.expressionPackDir;
  const prevDisplayMode = config.displayMode;
  const prevScale = config.scale;
  const prevCompact = config.compactBarVisible;
  const prevRenderMode = config.renderMode;
  const nextPartial = partial && typeof partial === "object" ? { ...partial } : {};

  // 从桌面模式切换到窗口跟随前，若尚未记录桌面原位则先记住当前桌面坐标，关闭跟随时精准归位
  if (
    persist &&
    prevDisplayMode === "desktop" &&
    nextPartial.displayMode === "host" &&
    (config.desktopX === null || config.desktopY === null) &&
    widgetWin &&
    !widgetWin.isDestroyed()
  ) {
    const cur = widgetWin.getBounds();
    nextPartial.desktopX = cur.x;
    nextPartial.desktopY = cur.y;
  }

  if (persist) {
    config = writeConfigFile(configPath, nextPartial, true);
    lastConfigSerialized = JSON.stringify(config);
  } else {
    config = readConfigFile(configPath);
    lastConfigSerialized = JSON.stringify(config);
  }

  if (
    config.scale !== prevScale ||
    config.compactBarVisible !== prevCompact ||
    config.renderMode !== prevRenderMode
  ) {
    reportedAnchorRect = null;
  }
  if (config.expressionPackDir !== prevPackDir) {
    reloadExpressionPacks();
  }
  if (config.enabled && (!widgetWin || widgetWin.isDestroyed())) {
    void ensureWidgetWindow();
  }
  syncQuotaWarningState();
  syncWindowPlacement();
  publishSnapshot();

  if (
    (config.cdpQuotaEnabled !== prevCdpEnabled || config.cdpPort !== prevCdpPort) &&
    quotaAdapter
  ) {
    void quotaAdapter.tick();
  }
  return buildSnapshot();
}

async function ensureWidgetWindow() {
  if (!config.enabled) return;
  if (widgetWin && !widgetWin.isDestroyed()) {
    syncWindowPlacement();
    return;
  }

  const port = await ensureAssetServer();
  const dim = computeWindowDims(config.scale);
  const initialPos = clampRectToWorkArea(config.desktopX, config.desktopY, dim.width, dim.height);
  const preloadPath = path.join(runtimeContext.runtimeDir, "widget", "preload.js");

  widgetWin = new BrowserWindow({
    x: initialPos.x,
    y: initialPos.y,
    width: dim.width,
    height: dim.height,
    frame: false,
    transparent: true,
    hasShadow: false,
    resizable: false,
    movable: false,
    skipTaskbar: true,
    focusable: true,
    show: false,
    backgroundColor: "#00000000",
    title: "SHITTIM CHEST // 额度挂件",
    webPreferences: {
      preload: preloadPath,
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      webSecurity: true,
      backgroundThrottling: false,
    },
  });

  widgetWin.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  widgetWin.webContents.on("will-navigate", (e) => e.preventDefault());
  widgetWin.webContents.on("render-process-gone", () => {
    if (!isQuitting && widgetWin && !widgetWin.isDestroyed()) {
      widgetWin.destroy();
    }
  });
  widgetWin.on("closed", () => {
    widgetWin = null;
    if (!isQuitting && config?.enabled) {
      setTimeout(() => {
        void ensureWidgetWindow();
      }, 600);
    }
  });
  widgetWin.once("ready-to-show", () => {
    syncWindowPlacement();
    publishSnapshot();
  });
  widgetWin.on("blur", () => {
    if (config?.displayMode === "host" && !contextMenuOpen && !dragState) {
      setTimeout(() => syncWindowPlacement(), 180);
    }
  });
  widgetWin.webContents.on("did-finish-load", () => publishSnapshot());

  await widgetWin.loadURL(`http://127.0.0.1:${port}/?t=${encodeURIComponent(assetToken)}`);
}

function startCursorTracker() {
  if (cursorTimer) return;
  cursorTimer = setInterval(() => {
    if (
      !widgetWin ||
      widgetWin.isDestroyed() ||
      !widgetWin.isVisible() ||
      !config?.eyeTrackingEnabled ||
      config?.reducedMotion
    ) {
      return;
    }
    try {
      const pt = screen.getCursorScreenPoint();
      const b = widgetWin.getBounds();
      widgetWin.webContents.send("shittim-widget:cursor", {
        x: pt.x - b.x,
        y: pt.y - b.y,
      });
    } catch (_) {}
  }, 55);
  if (typeof cursorTimer.unref === "function") cursorTimer.unref();
}

function startExternalWatchers() {
  // 1. 监听自身 config.json（来自设置窗或什亭之匣的实时热同步）
  try {
    fs.mkdirSync(userDataDir, { recursive: true });
    let cfgDebounce = null;
    const w1 = fs.watch(userDataDir, (_ev, filename) => {
      if (filename && String(filename) !== "config.json") return;
      if (cfgDebounce) clearTimeout(cfgDebounce);
      cfgDebounce = setTimeout(() => {
        const next = readConfigFile(configPath);
        const serialized = JSON.stringify(next);
        if (serialized !== lastConfigSerialized) {
          applyConfigUpdate(next, false);
        }
      }, 50);
    });
    if (typeof w1.unref === "function") w1.unref();
  } catch (_) {}

  // 2. 监听三端主题配置文件与什亭之匣配置热同步
  const watchFile = (dirPath, targetName) => {
    try {
      if (!fs.existsSync(dirPath)) return;
      let t = null;
      const watcher = fs.watch(dirPath, (_ev, filename) => {
        if (filename && String(filename) !== targetName) return;
        if (t) clearTimeout(t);
        t = setTimeout(() => {
          evaluateMultiHarnessReactions();
          publishSnapshot();
        }, 80);
      });
      if (typeof watcher.unref === "function") watcher.unref();
    } catch (_) {}
  };
  watchFile(path.dirname(userDataDir), "shittim-config.json");
  watchFile(getGeminiConfigDir(), "config.json");
  watchFile(path.join(os.homedir(), ".codex"), "config.toml");
  watchFile(path.join(os.homedir(), ".dsh"), "skin-center-active.json");
  watchFile(path.join(os.homedir(), ".dsh", "profiles", "desktop"), "cordis.patch.yml");

  // 3. 监听外部 expressions/ 差分目录，放入图片即刻热重载
  const watchExprSub = (sub) => {
    const dir = path.join(expressionsBaseDir, sub);
    try {
      if (!fs.existsSync(dir)) return;
      let t = null;
      const w = fs.watch(dir, () => {
        if (t) clearTimeout(t);
        t = setTimeout(() => {
          reloadExpressionPacks();
          publishSnapshot();
        }, 180);
      });
      if (typeof w.unref === "function") w.unref();
    } catch (_) {}
  };
  watchExprSub("arona");
  watchExprSub("plana");

  // 4. 监听操作系统深浅色切换
  if (nativeTheme && typeof nativeTheme.on === "function") {
    nativeTheme.on("updated", () => {
      evaluateMultiHarnessReactions();
      publishSnapshot();
    });
  }
}

function evaluateMultiHarnessReactions() {
  if (!harnessMonitor || !easterEgg || !config || !sm) return;
  const running = harnessMonitor.snapshot.running || [];
  const theme = computeCurrentTheme();
  const charId = resolveActiveCharacter(config, theme.isNight);
  const spec = getCharacterSpec(charId);

  const egg = easterEgg.evaluate({
    runningHarnesses: running,
    hasThemeConflict: theme.hasThemeConflict,
    characterSpec: spec,
    dialogueLang: getEffectiveDialogueLang(),
    enabled: config.easterEggEnabled,
    cooldownMs: config.easterEggCooldownMs,
  });

  if (egg) {
    sm.triggerTransient(egg.state, 4200);
    if (widgetWin && !widgetWin.isDestroyed()) {
      widgetWin.webContents.send("shittim-widget:easter-egg", egg);
    }
  }

  // 随三端自启且开启了「全关自动退出」时，若勾选的三端均已关闭，延迟 8 秒退出挂件释放内存
  if (
    runtimeContext.standalone &&
    config.autoStartWithHarnesses &&
    config.autoExitWhenHarnessesClosed &&
    config.displayMode === "host"
  ) {
    const targets = config.autoStartTargets || {};
    const anyTargetRunning = running.some((h) => targets[h] !== false);
    if (anyTargetRunning) {
      hadRunningTargetHarness = true;
      if (autoExitTimer) {
        clearTimeout(autoExitTimer);
        autoExitTimer = null;
      }
    } else if (hadRunningTargetHarness && !autoExitTimer) {
      autoExitTimer = setTimeout(() => {
        autoExitTimer = null;
        const stillRunning = (harnessMonitor?.snapshot?.running || []).some(
          (h) => (config?.autoStartTargets || {})[h] !== false
        );
        if (!stillRunning && config?.autoExitWhenHarnessesClosed && config?.displayMode === "host") {
          isQuitting = true;
          app.quit();
        }
      }, 8000);
    }
  } else if (autoExitTimer) {
    clearTimeout(autoExitTimer);
    autoExitTimer = null;
  }
}

function registerIpcHandlers() {
  const isTrusted = (event) =>
    widgetWin && !widgetWin.isDestroyed() && event.sender === widgetWin.webContents;

  ipcMain.handle("shittim-widget:get", (e) => (isTrusted(e) ? buildSnapshot() : null));
  ipcMain.handle("shittim-widget:config", (e, partial) =>
    isTrusted(e) ? applyConfigUpdate(partial, true) : null
  );
  ipcMain.handle("shittim-widget:refresh-quota", async (e) => {
    if (!isTrusted(e)) return { ok: false, message: "未授权" };
    refreshAllDataSources();
    const res = await quotaAdapter.triggerManualRefresh();
    publishSnapshot();
    return res;
  });
  ipcMain.handle("shittim-widget:refresh-logs", (e) => {
    if (!isTrusted(e)) return { ok: false, message: "未授权" };
    refreshAllDataSources();
    void quotaAdapter.tick();
    publishSnapshot();
    const agyCount = transcriptAdapter ? transcriptAdapter.files().length : 0;
    const codexCount = codexAdapter ? codexAdapter.files().length : 0;
    const dshCount = deepSeekAdapter ? deepSeekAdapter.files().length : 0;
    return {
      ok: true,
      files: agyCount + codexCount + dshCount,
      message: `已同步三端日志（AGY ${agyCount} / Codex ${codexCount} / DSH ${dshCount}）`,
    };
  });
  ipcMain.handle("shittim-widget:pick-easter-egg", (e) => {
    if (!isTrusted(e) || !easterEgg) return null;
    const theme = computeCurrentTheme();
    const charId = resolveActiveCharacter(config, theme.isNight);
    return easterEgg.maybePickManualLine({
      runningHarnesses: harnessMonitor?.snapshot?.running || [],
      hasThemeConflict: theme.hasThemeConflict,
      characterSpec: getCharacterSpec(charId),
      dialogueLang: getEffectiveDialogueLang(),
    });
  });

  ipcMain.on("shittim-widget:hit", (e, interactive) => {
    if (!isTrusted(e) || !widgetWin || widgetWin.isDestroyed() || dragState) return;
    widgetWin.setIgnoreMouseEvents(Boolean(config.clickThrough) || interactive !== true, {
      forward: true,
    });
  });

  ipcMain.on("shittim-widget:anchor", (e, anchor) => {
    if (!isTrusted(e) || !anchor || !config) return;
    const next = resolveEffectiveAnchor(config, anchor);
    const prev = reportedAnchorRect;
    const differs =
      !prev ||
      Math.abs(prev.x - next.x) > 1.5 ||
      Math.abs(prev.y - next.y) > 1.5 ||
      Math.abs(prev.width - next.width) > 1.5 ||
      Math.abs(prev.height - next.height) > 1.5;
    if (differs) {
      reportedAnchorRect = next;
      if (!dragState) {
        syncWindowPlacement();
      }
    }
  });

  ipcMain.on("shittim-widget:command", (e, payload) => {
    if (!isTrusted(e) || !payload) return;
    if (payload.command === "context-menu") {
      showContextMenu();
    } else if (payload.command === "open-settings") {
      void openSettingsWindow();
    } else if (payload.command === "relaunch-update") {
      if (runtimeContext.hostBridge?.triggerRelaunch) {
        runtimeContext.hostBridge.triggerRelaunch();
      }
    } else if (payload.command === "dock-left") {
      dockWidget("left");
    } else if (payload.command === "dock-right") {
      dockWidget("right");
    } else if (payload.command === "reset") {
      resetWidgetPosition();
    }
  });

  ipcMain.handle("shittim-widget:pointer", (e, payload) => {
    if (!isTrusted(e) || !widgetWin || widgetWin.isDestroyed()) return { moved: false };
    const action = payload?.action;
    const pt = payload?.point;

    if (action === "down") {
      widgetWin.setIgnoreMouseEvents(false);
      const start = pt || screen.getCursorScreenPoint();
      dragState = {
        startX: start.x,
        startY: start.y,
        origBounds: widgetWin.getBounds(),
        moved: false,
      };
      sm.handlePointerDown();
      return { moved: false };
    }

    if (action === "move" && dragState && pt) {
      const dx = Math.round(pt.x - dragState.startX);
      const dy = Math.round(pt.y - dragState.startY);
      if (!dragState.moved && Math.hypot(dx, dy) <= 7) return { moved: false };
      if (!dragState.moved) {
        dragState.moved = true;
        sm.handleDragStart();
      }
      let nx = dragState.origBounds.x + dx;
      let ny = dragState.origBounds.y + dy;
      const a = resolveEffectiveAnchor(config);
      // 窗口跟随模式下实时按人物可见边界 0px 贴合宿主窗口内部
      if (config.displayMode === "host" && lastHostBounds) {
        const clamped = clampWindowInBoundsByAnchor(nx, ny, lastHostBounds, a);
        nx = clamped.x;
        ny = clamped.y;
      }
      const nextBounds = {
        x: nx,
        y: ny,
        width: dragState.origBounds.width,
        height: dragState.origBounds.height,
      };
      widgetWin.setBounds(nextBounds);
      emitPlacementIfChanged(nextBounds);
      return { moved: true };
    }

    if (action === "up" || action === "cancel") {
      if (!dragState) return { moved: false };
      const moved = dragState.moved;
      const b = widgetWin.getBounds();
      dragState = null;

      if (moved) {
        const a = resolveEffectiveAnchor(config);
        if (config.displayMode === "host" && lastHostBounds) {
          const hb = lastHostBounds;
          const snapped = snapWindowInBoundsByAnchor(
            b.x,
            b.y,
            hb,
            a,
            SNAP_THRESHOLD_PX,
            Boolean(config.snapToEdge)
          );
          const offsetX = Math.max(0, Math.round(hb.x + hb.width - (snapped.x + a.x + a.width)));
          const offsetY = Math.max(0, Math.round(hb.y + hb.height - (snapped.y + a.y + a.height)));
          // 宿主模式只保存宿主相对坐标，绝不污染 desktopX / desktopY
          applyConfigUpdate({ dockSide: snapped.dockSide, offsetX, offsetY }, true);
        } else {
          const area = screen.getDisplayNearestPoint({
            x: Math.round(b.x + a.x + a.width / 2),
            y: Math.round(b.y + a.y + a.height / 2),
          }).workArea;
          const snapped = snapWindowInBoundsByAnchor(
            b.x,
            b.y,
            area,
            a,
            SNAP_THRESHOLD_PX,
            Boolean(config.snapToEdge)
          );
          applyConfigUpdate({ desktopX: snapped.x, desktopY: snapped.y }, true);
        }
      }
      sm.handlePointerUp();
      syncWindowPlacement();
      return { moved };
    }

    if (action === "pet") {
      sm.handlePetting();
      return { moved: false };
    }

    return { moved: false };
  });
}

function attachShittimQuotaWidget() {
  if (attached) return;
  attached = true;
  if (!app || typeof app.whenReady !== "function") return;

  app
    .whenReady()
    .then(async () => {
      userDataDir = resolveUserDataDir();
      configPath = path.join(userDataDir, "config.json");
      config = readConfigFile(configPath);
      lastConfigSerialized = JSON.stringify(config);
      reloadExpressionPacks();

      ledger = new UsageLedger({
        storagePath: path.join(userDataDir, "usage-ledger.json"),
      });
      sm = new WidgetStateMachine("idle");
      easterEgg = new MultiHarnessEasterEgg();

      transcriptAdapter = new TranscriptAdapter();
      codexAdapter = new CodexAdapter();
      deepSeekAdapter = new DeepSeekAdapter();
      quotaAdapter = new HybridQuotaAdapter({
        isCdpEnabled: () => Boolean(config?.cdpQuotaEnabled),
        getCdpPort: () => Number(config?.cdpPort || 9222),
      });
      harnessMonitor = new HarnessMonitor({ runtimeContext });

      const bindUsageAdapter = (adapter, harnessName) => {
        adapter.on("turnRunning", (ev) => {
          if (!ev.historical) {
            lastActiveHarness = harnessName;
            runningSteps.add(`${harnessName}:${ev.sessionId}:${ev.stepIndex}`);
            sm.setPersistentState("thinking");
          }
        });
        adapter.on("turnIdle", (ev) => {
          runningSteps.delete(`${harnessName}:${ev.sessionId}:${ev.stepIndex}`);
          if (!ev.historical) {
            sm.setPersistentState(runningSteps.size ? "thinking" : "idle");
            syncQuotaWarningState();
          }
        });
        adapter.on("turnError", (ev) => {
          runningSteps.delete(`${harnessName}:${ev.sessionId}:${ev.stepIndex}`);
          if (!ev.historical) sm.setPersistentState("error");
        });
        adapter.on("turnDone", (step) => {
          const rec = ledger.recordStep({ ...step, harness: harnessName });
          runningSteps.delete(`${harnessName}:${step.sessionId}:${step.step_index}`);
          if (!step.historical) {
            lastActiveHarness = harnessName;
            sm.setPersistentState(runningSteps.size ? "thinking" : "idle");
            syncQuotaWarningState();
          }
          if (rec) {
            clearTimeout(ledgerSaveTimer);
            ledgerSaveTimer = setTimeout(() => ledger.save(), 1000);
            if (!step.historical && !rec.updated) {
              sm.handleTurnSuccess();
              if (harnessName === "antigravity" && quotaAdapter) {
                quotaAdapter.scheduleStepRefresh();
              }
              if (widgetWin && !widgetWin.isDestroyed()) {
                widgetWin.webContents.send("shittim-widget:step", rec);
              }
            }
          }
        });
      };

      bindUsageAdapter(transcriptAdapter, "antigravity");
      bindUsageAdapter(codexAdapter, "codex");
      bindUsageAdapter(deepSeekAdapter, "deepseek");

      codexAdapter.on("quota", () => {
        syncQuotaWarningState();
        publishSnapshot();
      });

      sm.subscribe(() => publishSnapshot());
      quotaAdapter.on("change", () => {
        syncQuotaWarningState();
        publishSnapshot();
      });

      harnessMonitor.on("change", () => {
        evaluateMultiHarnessReactions();
        syncWindowPlacement();
        publishSnapshot();
      });

      if (runtimeContext.hostBridge?.onUpdateEvent) {
        runtimeContext.hostBridge.onUpdateEvent((ev) => {
          publishSnapshot();
          if (widgetWin && !widgetWin.isDestroyed() && ev?.version) {
            widgetWin.webContents.send("shittim-widget:update-ready", {
              version: ev.version,
              notes: ev.notes || "新版本已校验就绪，点击重启生效",
            });
          }
        });
      }

      if (powerMonitor && typeof powerMonitor.on === "function") {
        const recover = () => {
          syncWindowPlacement();
          if (widgetWin && !widgetWin.isDestroyed()) {
            widgetWin.webContents.send("shittim-widget:recover-webgl");
          }
        };
        powerMonitor.on("resume", recover);
        powerMonitor.on("unlock-screen", recover);
      }

      app.on("window-all-closed", (e) => {
        if (runtimeContext.standalone && !isQuitting) {
          e.preventDefault();
        }
      });

      app.on("before-quit", () => {
        isQuitting = true;
        for (const acc of registeredShortcuts) {
          try {
            globalShortcut.unregister(acc);
          } catch (_) {}
        }
        if (cursorTimer) clearInterval(cursorTimer);
        if (autoExitTimer) clearTimeout(autoExitTimer);
        if (transcriptAdapter) transcriptAdapter.stop();
        if (codexAdapter) codexAdapter.stop();
        if (deepSeekAdapter) deepSeekAdapter.stop();
        if (quotaAdapter) quotaAdapter.stop();
        if (harnessMonitor) harnessMonitor.stop();
        if (ledger) ledger.save();
        if (assetServer) {
          try {
            assetServer.close();
          } catch (_) {}
        }
      });

      registerIpcHandlers();
      registerShortcuts();
      startExternalWatchers();
      startCursorTracker();
      ensureSystemTray();
      harnessMonitor.start();

      // 优先立即创建并呈现透明挂件窗口，随后错峰启动三端日志与可选 RPC 扫描，避免主线程首帧卡顿
      if (config.enabled) {
        void ensureWidgetWindow();
      }
      setTimeout(() => {
        if (!isQuitting && transcriptAdapter) transcriptAdapter.start();
      }, 350);
      setTimeout(() => {
        if (!isQuitting && codexAdapter) codexAdapter.start();
      }, 650);
      setTimeout(() => {
        if (!isQuitting && deepSeekAdapter) deepSeekAdapter.start();
      }, 950);
      setTimeout(() => {
        if (!isQuitting && quotaAdapter) quotaAdapter.start();
      }, 1200);
    })
    .catch((err) => {
      console.error("[ShittimQuotaWidget] bootstrap failed:", err);
    });
}
