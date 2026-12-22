"use strict";

/**
 * 什亭额度挂件 v2.0 — 独立 Electron 极简引导壳
 *
 * 职责：
 * 1. 单实例互斥锁（app.requestSingleInstanceLock）+ .app.lock PID 文件，彻底防止多 Harness 并发拉起重复实例；
 * 2. Crash Guard 级联加载热更新运行时：
 *    --dev 本地仓库 -> %LOCALAPPDATA%/ShittimQuotaWidget/runtime -> backup -> resources/runtime -> 仓库 src/；
 * 3. 提供独立双层热更新桥（每 12h 后台静默检查下载 SHA256 校验，重启秒级生效）。
 */

const { app, Notification } = require("electron");
const fs = require("fs");
const path = require("path");
const os = require("os");
const { execFile, spawn } = require("child_process");

const SHELL_VERSION = 1;
const ONE_HOUR_MS = 60 * 60 * 1000;
const INITIAL_UPDATE_CHECK_DELAY_MS = 12000;

// 1. 最高优先级：Electron 单实例互斥锁，绝不重复启动
const gotSingleInstanceLock = app.requestSingleInstanceLock();
if (!gotSingleInstanceLock) {
  app.quit();
  process.exit(0);
}

const isDevFlag = process.argv.includes("--dev") || !app.isPackaged;
const launchedFromWatcher = process.argv.includes("--from-watcher");
const repoRoot = path.resolve(__dirname, "..");

function resolveStandaloneAppRoot() {
  if (process.env.AG_SHITTIM_WIDGET_APP_ROOT) {
    return process.env.AG_SHITTIM_WIDGET_APP_ROOT.trim();
  }
  if (process.platform === "win32" && process.env.LOCALAPPDATA) {
    return path.join(process.env.LOCALAPPDATA, "ShittimQuotaWidget");
  }
  return path.join(os.homedir(), ".shittim-quota-widget-app");
}

function resolveUserDataDirForLock() {
  if (process.env.AG_SHITTIM_WIDGET_USER_DATA_DIR) {
    return process.env.AG_SHITTIM_WIDGET_USER_DATA_DIR.trim();
  }
  if (process.platform === "win32" && process.env.APPDATA) {
    return path.join(process.env.APPDATA, "Antigravity", "shittim-quota-widget");
  }
  return path.join(app.getPath("userData"), "shittim-quota-widget");
}

function resolveEngineBin() {
  const binName =
    process.platform === "win32"
      ? "ag-shittim-quota-widget.exe"
      : "ag-shittim-quota-widget";
  const candidates = [
    process.env.AG_SHITTIM_WIDGET_ENGINE_BIN,
    process.resourcesPath ? path.join(process.resourcesPath, "bin", binName) : null,
    path.join(repoRoot, "installer", "target", "release", binName),
    path.join(repoRoot, "installer", "target", "debug", binName),
  ];
  for (const c of candidates) {
    if (c && fs.existsSync(c)) return c;
  }
  return null;
}

const appRoot = resolveStandaloneAppRoot();
const lockFilePath = path.join(resolveUserDataDirForLock(), ".app.lock");
const engineBin = resolveEngineBin();

function writeAppLock() {
  try {
    fs.mkdirSync(path.dirname(lockFilePath), { recursive: true });
    fs.writeFileSync(
      lockFilePath,
      JSON.stringify({ pid: process.pid, startedAt: Date.now() }),
      "utf8"
    );
  } catch (_) {}
}

function clearAppLock() {
  try {
    if (fs.existsSync(lockFilePath)) {
      const parsed = JSON.parse(fs.readFileSync(lockFilePath, "utf8"));
      if (parsed?.pid === process.pid) {
        fs.unlinkSync(lockFilePath);
      }
    }
  } catch (_) {}
}

function readUpdateState() {
  const fallback = {
    version: "2.1.0",
    shellVersion: SHELL_VERSION,
    autoUpdate: true,
    checkIntervalHours: 12,
    mirrorPrefix: "",
    lastCheckAt: 0,
    pendingUpdateVersion: null,
    pendingUpdateNotes: null,
    pendingShellUpgrade: false,
    isDevMode: isDevFlag,
    standalone: true,
    canRelaunch: true,
  };
  try {
    const stPath = path.join(appRoot, "state.json");
    if (!fs.existsSync(stPath)) return fallback;
    const parsed = JSON.parse(fs.readFileSync(stPath, "utf8"));
    return {
      ...fallback,
      version: typeof parsed.version === "string" && parsed.version ? parsed.version : "2.1.0",
      autoUpdate: parsed.autoUpdate !== false,
      checkIntervalHours: Number(parsed.checkIntervalHours || 12),
      mirrorPrefix: typeof parsed.mirrorPrefix === "string" ? parsed.mirrorPrefix : "",
      lastCheckAt: Number(parsed.lastCheckAt || 0),
      pendingUpdateVersion: parsed.pendingUpdateVersion || null,
      pendingUpdateNotes: parsed.pendingUpdateNotes || null,
      pendingShellUpgrade: Boolean(parsed.pendingShellUpgrade || parsed.pendingLoaderUpgrade),
      isDevMode: isDevFlag,
    };
  } catch (_) {
    return fallback;
  }
}

function runEngine(args) {
  return new Promise((resolve) => {
    if (!engineBin || !fs.existsSync(engineBin)) {
      resolve({ ok: false, error: "未找到更新引擎" });
      return;
    }
    execFile(engineBin, args, { windowsHide: true, timeout: 120000 }, (err, stdout, stderr) => {
      const text = String(stdout || "").trim();
      if (text) {
        try {
          resolve(JSON.parse(text));
          return;
        } catch (_) {}
      }
      resolve({
        ok: false,
        error: String(stderr || "").trim() || (err ? err.message : "引擎无返回"),
      });
    });
  });
}

const updateListeners = new Set();
let checkInFlight = null;

function emitUpdateEvent(payload) {
  for (const fn of updateListeners) {
    try {
      fn(payload);
    } catch (_) {}
  }
}

function showUpdateNotification(version) {
  try {
    if (!Notification.isSupported()) return;
    const notif = new Notification({
      title: `什亭额度挂件已下载 v${version}`,
      body: "新版本已校验就绪，点击立即重启挂件生效。",
    });
    notif.on("click", () => triggerRelaunch());
    notif.show();
  } catch (_) {}
}

function triggerRelaunch() {
  try {
    // 清理 pending 标记，避免重启后仍提示更新
    const stPath = path.join(appRoot, "state.json");
    if (fs.existsSync(stPath)) {
      try {
        const parsed = JSON.parse(fs.readFileSync(stPath, "utf8"));
        parsed.pendingUpdateVersion = null;
        parsed.pendingUpdateNotes = null;
        parsed.pendingShellUpgrade = false;
        delete parsed.pendingLoaderUpgrade;
        fs.writeFileSync(stPath, JSON.stringify(parsed, null, 2), "utf8");
      } catch (_) {}
    }

    // 若存在 L2 壳升级安装器，优先拉起安装器
    const shellDir = path.join(appRoot, "shell-staging");
    if (fs.existsSync(shellDir)) {
      const files = fs.readdirSync(shellDir).filter((f) => /\.exe$/i.test(f));
      if (files.length > 0) {
        const instPath = path.join(shellDir, files[0]);
        const child = spawn(instPath, [], {
          detached: true,
          stdio: "ignore",
          windowsHide: false,
        });
        child.unref();
        clearAppLock();
        app.exit(0);
        return;
      }
    }

    clearAppLock();
    app.relaunch();
    app.exit(0);
  } catch (err) {
    console.error("[ShittimStandaloneShell] triggerRelaunch failed:", err);
  }
}

async function checkForUpdate(force = false) {
  if (checkInFlight) return checkInFlight;
  checkInFlight = (async () => {
    const args = ["update", "--standalone", force ? "--force" : "--background", "--json"];
    const res = await runEngine(args);
    const state = readUpdateState();
    const enriched = Object.assign({}, res || {}, { state });
    if (res && (res.status === "updated" || res.status === "updated_shell") && res.version) {
      showUpdateNotification(res.version);
      emitUpdateEvent(enriched);
    }
    return enriched;
  })();
  try {
    return await checkInFlight;
  } finally {
    checkInFlight = null;
  }
}

async function saveUpdateConfig(cfg) {
  const args = ["config", "--standalone", "--json"];
  if (cfg && typeof cfg.autoUpdate === "boolean") {
    args.push("--auto-update", cfg.autoUpdate ? "true" : "false");
  }
  if (cfg && typeof cfg.mirrorPrefix === "string") {
    args.push("--mirror", cfg.mirrorPrefix);
  }
  await runEngine(args);
  return readUpdateState();
}

const hostBridge = {
  standalone: true,
  launchedFromWatcher,
  engineBin,
  appExePath: app.isPackaged ? process.execPath : process.execPath,
  devRepoRoot: isDevFlag ? repoRoot : "",
  getState: readUpdateState,
  checkForUpdate,
  saveUpdateConfig,
  triggerRelaunch,
  onUpdateEvent(fn) {
    if (typeof fn === "function") updateListeners.add(fn);
    return () => updateListeners.delete(fn);
  },
};

function loadRuntimeWithCrashGuard() {
  const candidates = [];

  if (isDevFlag) {
    candidates.push({
      entry: path.join(repoRoot, "src", "shittimQuotaWidget.patch.js"),
      runtimeDir: path.join(repoRoot, "src"),
      assetsDir: path.join(repoRoot, "assets"),
      isDevMode: true,
    });
  }

  candidates.push(
    {
      entry: path.join(appRoot, "runtime", "shittimQuotaWidget.js"),
      runtimeDir: path.join(appRoot, "runtime"),
      assetsDir: path.join(appRoot, "runtime", "assets"),
      isDevMode: false,
    },
    {
      entry: path.join(appRoot, "backup", "shittimQuotaWidget.js"),
      runtimeDir: path.join(appRoot, "backup"),
      assetsDir: path.join(appRoot, "backup", "assets"),
      isDevMode: false,
    }
  );

  if (process.resourcesPath) {
    candidates.push({
      entry: path.join(process.resourcesPath, "runtime", "shittimQuotaWidget.patch.js"),
      runtimeDir: path.join(process.resourcesPath, "runtime"),
      assetsDir: path.join(process.resourcesPath, "runtime", "assets"),
      isDevMode: false,
    });
  }

  // 兜底仓库源码
  candidates.push({
    entry: path.join(repoRoot, "src", "shittimQuotaWidget.patch.js"),
    runtimeDir: path.join(repoRoot, "src"),
    assetsDir: path.join(repoRoot, "assets"),
    isDevMode: isDevFlag,
  });

  for (const cand of candidates) {
    if (!fs.existsSync(cand.entry)) continue;
    try {
      const mod = require(cand.entry);
      if (mod && typeof mod.attachShittimQuotaWidget === "function") {
        if (typeof mod.initShittimQuotaWidgetRuntime === "function") {
          const st = readUpdateState();
          mod.initShittimQuotaWidgetRuntime({
            standalone: true,
            pluginRoot: appRoot,
            runtimeDir: cand.runtimeDir,
            assetsDir: cand.assetsDir,
            isDevMode: cand.isDevMode,
            devRepoRoot: cand.isDevMode ? repoRoot : "",
            engineBinPath: engineBin,
            version: st.version,
            hostBridge,
          });
        }
        return mod;
      }
    } catch (err) {
      console.error("[ShittimStandaloneShell] Failed loading runtime:", cand.entry, err);
    }
  }
  return null;
}

writeAppLock();
app.on("before-quit", () => clearAppLock());
process.on("exit", () => clearAppLock());

const runtimeMod = loadRuntimeWithCrashGuard();
if (!runtimeMod) {
  console.error("[ShittimStandaloneShell] 未能加载任何可用运行时，退出。");
  clearAppLock();
  app.quit();
} else {
  runtimeMod.attachShittimQuotaWidget();

  app.on("second-instance", () => {
    if (typeof runtimeMod.recallWidgetWindow === "function") {
      runtimeMod.recallWidgetWindow();
    }
  });

  app.whenReady().then(() => {
    const runIfDue = async () => {
      const st = readUpdateState();
      if (!st.autoUpdate || st.isDevMode) return;
      const intervalMs = Math.max(1, Number(st.checkIntervalHours || 12)) * ONE_HOUR_MS;
      if (st.lastCheckAt > 0 && Date.now() - st.lastCheckAt < intervalMs) return;
      await checkForUpdate(false);
    };
    setTimeout(() => void runIfDue(), INITIAL_UPDATE_CHECK_DELAY_MS);
    const timer = setInterval(() => void runIfDue(), ONE_HOUR_MS);
    if (typeof timer.unref === "function") timer.unref();
  });
}
