"use strict";

/**
 * 原生 Harness 进程/前台焦点监听器 + Rust 引擎桥接
 *
 * 通过常驻单个极轻 Rust 子进程 `ag-shittim-quota-widget monitor-harnesses` 获取 Win32 进程与前台窗口状态，
 * 避免频繁拉起 PowerShell 带来的 CPU 抖动；同时封装 autostart 与 standalone 热更新命令。
 */

const fs = require("fs");
const path = require("path");
const { EventEmitter } = require("events");
const { spawn, execFile } = require("child_process");

function resolveEngineBinaryPath(runtimeContext = {}) {
  const binName =
    process.platform === "win32"
      ? "ag-shittim-quota-widget.exe"
      : "ag-shittim-quota-widget";

  const candidates = [];
  if (process.env.AG_SHITTIM_WIDGET_ENGINE_BIN) {
    candidates.push(process.env.AG_SHITTIM_WIDGET_ENGINE_BIN);
  }
  if (runtimeContext.engineBinPath) {
    candidates.push(runtimeContext.engineBinPath);
  }
  if (process.resourcesPath) {
    candidates.push(path.join(process.resourcesPath, "bin", binName));
  }
  if (runtimeContext.devRepoRoot) {
    candidates.push(
      path.join(runtimeContext.devRepoRoot, "installer", "target", "release", binName),
      path.join(runtimeContext.devRepoRoot, "installer", "target", "debug", binName)
    );
  }
  // 仓库直接 `npm start` 运行时
  candidates.push(
    path.resolve(__dirname, "..", "..", "installer", "target", "release", binName),
    path.resolve(__dirname, "..", "..", "installer", "target", "debug", binName)
  );
  if (runtimeContext.pluginRoot) {
    candidates.push(path.join(runtimeContext.pluginRoot, "bin", binName));
  }

  for (const cand of candidates) {
    if (cand && fs.existsSync(cand)) {
      return cand;
    }
  }
  return null;
}

function runEngineJson(engineBin, args, timeoutMs = 60000) {
  return new Promise((resolve) => {
    if (!engineBin || !fs.existsSync(engineBin)) {
      resolve({ ok: false, error: "未找到原生 Rust 引擎二进制" });
      return;
    }
    execFile(
      engineBin,
      args,
      { windowsHide: true, timeout: timeoutMs },
      (err, stdout, stderr) => {
        const text = String(stdout || "").trim();
        if (text) {
          try {
            resolve(JSON.parse(text));
            return;
          } catch (_) {}
        }
        resolve({
          ok: false,
          error: String(stderr || "").trim() || (err ? err.message : "引擎无输出"),
        });
      }
    );
  });
}

class HarnessMonitor extends EventEmitter {
  constructor(options = {}) {
    super();
    this.engineBin = options.engineBin || resolveEngineBinaryPath(options.runtimeContext);
    this.intervalMs = options.intervalMs || 600;
    this.focusDebounceMs = options.focusDebounceMs ?? 400;
    this.proc = null;
    this.buffer = "";
    this.stopped = false;
    this.focusTimer = null;
    this.pendingFocus = null;
    this.snapshot = {
      running: [],
      foregroundHarness: null,
      debouncedForegroundHarness: null,
      lastFocusedHarness: null,
      foregroundPid: null,
      foregroundBounds: null,
    };
  }

  start() {
    this.stopped = false;
    if (this.proc || !this.engineBin || !fs.existsSync(this.engineBin)) {
      return;
    }
    try {
      this.proc = spawn(
        this.engineBin,
        ["monitor-harnesses", "--interval-ms", String(this.intervalMs)],
        {
          stdio: ["ignore", "pipe", "ignore"],
          windowsHide: true,
        }
      );
      this.proc.stdout.setEncoding("utf8");
      this.proc.stdout.on("data", (chunk) => {
        this.buffer += chunk;
        let nl;
        while ((nl = this.buffer.indexOf("\n")) >= 0) {
          const line = this.buffer.slice(0, nl).trim();
          this.buffer = this.buffer.slice(nl + 1);
          if (!line) continue;
          try {
            const parsed = JSON.parse(line);
            this._applyProbe(parsed);
          } catch (_) {}
        }
      });
      this.proc.on("exit", () => {
        this.proc = null;
        if (!this.stopped) {
          setTimeout(() => {
            if (!this.stopped) this.start();
          }, 3000);
        }
      });
    } catch (_) {
      this.proc = null;
    }
  }

  _applyProbe(probe) {
    const running = Array.isArray(probe.running) ? probe.running : [];
    const fg = probe.foregroundHarness || null;
    const prevRunningKey = this.snapshot.running.join(",");
    const nextRunningKey = running.join(",");
    const prevFg = this.snapshot.foregroundHarness;
    const prevBoundsKey = JSON.stringify(this.snapshot.foregroundBounds || null);
    const nextBoundsKey = JSON.stringify(probe.foregroundBounds || null);

    this.snapshot.running = running;
    this.snapshot.foregroundHarness = fg;
    this.snapshot.foregroundPid = probe.foregroundPid ?? null;
    this.snapshot.foregroundBounds = probe.foregroundBounds || null;

    // 前台焦点防抖（400ms）：防止 Alt-Tab 快速切窗导致阿罗娜/普拉娜瞬间闪切
    if (fg !== this.pendingFocus) {
      this.pendingFocus = fg;
      if (this.focusTimer) clearTimeout(this.focusTimer);
      if (fg) {
        this.focusTimer = setTimeout(() => {
          this.focusTimer = null;
          this.snapshot.debouncedForegroundHarness = fg;
          this.snapshot.lastFocusedHarness = fg;
          this.emit("change", { ...this.snapshot });
        }, this.focusDebounceMs);
      } else {
        this.snapshot.debouncedForegroundHarness = null;
      }
    }

    if (
      prevRunningKey !== nextRunningKey ||
      prevFg !== fg ||
      prevBoundsKey !== nextBoundsKey
    ) {
      this.emit("change", { ...this.snapshot });
    }
  }

  stop() {
    this.stopped = true;
    if (this.focusTimer) {
      clearTimeout(this.focusTimer);
      this.focusTimer = null;
    }
    if (this.proc) {
      try {
        this.proc.kill();
      } catch (_) {}
      this.proc = null;
    }
  }
}

module.exports = {
  HarnessMonitor,
  resolveEngineBinaryPath,
  runEngineJson,
};
