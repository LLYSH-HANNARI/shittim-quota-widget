"use strict";

/**
 * 独立模式可选本机额度数据源适配器
 *
 * 安全红线：
 * 1. 绝不触碰 Google OAuth Token / Cookie / 账号凭据文件；
 * 2. 绝不向任何外部云端服务器发额度探测请求；
 * 3. 默认模式（localRpcEnabled === false）为纯净只读日志模式，不发任何探测请求；
 * 4. 仅当用户在控制面板显式开启 localRpcEnabled 时，向本机回环 127.0.0.1 的
 *    Antigravity 随行语言服务查询模型剩余比例，不可用时平滑回退为空状态。
 */

const { EventEmitter } = require("events");
const { execFile } = require("child_process");
const http = require("http");

/**
 * 探测本机 Antigravity 随行语言服务端口（仅在用户显式启用 localRpcEnabled 时调用）
 */
function detectLocalService() {
  return new Promise((resolve) => {
    if (process.platform === "win32") {
      execFile(
        "powershell.exe",
        [
          "-NoProfile",
          "-Command",
          "Get-CimInstance Win32_Process -Filter \"name = 'agy.exe' or name = 'language_server.exe' or name = 'language_server_windows.exe'\" | Select-Object ProcessId, CommandLine | ConvertTo-Json",
        ],
        { timeout: 4500, windowsHide: true },
        (err, stdout) => {
          if (err || !stdout) return resolve(null);
          try {
            let list = JSON.parse(stdout);
            if (!Array.isArray(list)) list = [list];
            const agy = list.find(
              (p) => p?.CommandLine && /--hub-port=\d+/.test(p.CommandLine)
            );
            const target =
              agy ||
              list.find(
                (p) =>
                  p?.CommandLine && /--extension_server_port=\d+/.test(p.CommandLine)
              );
            if (!target || !target.CommandLine) return resolve(null);
            const portMatch = target.CommandLine.match(
              /--(?:hub-port|extension_server_port)=(\d+)/
            );
            const tokenMatch = target.CommandLine.match(
              /--csrf_token=([a-f0-9-]+)/i
            );
            if (portMatch && tokenMatch) {
              return resolve({
                pid: target.ProcessId,
                port: Number(portMatch[1]),
                token: tokenMatch[1],
              });
            }
          } catch (_) {
            // Ignore parse error
          }
          resolve(null);
        }
      );
      return;
    }

    // macOS / Linux 兼容探测
    execFile("ps", ["-ax", "-o", "pid=,command="], { timeout: 4000 }, (err, stdout) => {
      if (err || !stdout) return resolve(null);
      const lines = String(stdout).split(/\r?\n/);
      for (const line of lines) {
        if (!/(?:agy|language_server)/.test(line)) continue;
        const portMatch = line.match(/--(?:hub-port|extension_server_port)=(\d+)/);
        const tokenMatch = line.match(/--csrf_token=([a-f0-9-]+)/i);
        if (portMatch && tokenMatch) {
          return resolve({
            pid: Number(line.trim().split(/\s+/)[0]) || 0,
            port: Number(portMatch[1]),
            token: tokenMatch[1],
          });
        }
      }
      resolve(null);
    });
  });
}

function fetchLocalServiceQuota(port, token) {
  return new Promise((resolve, reject) => {
    const postData = JSON.stringify({
      metadata: { ideName: "antigravity", extensionName: "antigravity" },
    });
    const req = http.request(
      {
        hostname: "127.0.0.1",
        port,
        path: "/exa.language_server_pb.LanguageServerService/GetUserStatus",
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "Content-Length": Buffer.byteLength(postData),
          "Connect-Protocol-Version": "1",
          "X-Codeium-Csrf-Token": token,
        },
        timeout: 4000,
      },
      (res) => {
        let raw = "";
        res.on("data", (chunk) => {
          raw += chunk;
        });
        res.on("end", () => {
          try {
            resolve(JSON.parse(raw));
          } catch (e) {
            reject(e);
          }
        });
      }
    );
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("本机随行服务查询超时")));
    req.write(postData);
    req.end();
  });
}

function parseLocalServiceQuota(response) {
  if (!response?.userStatus) return null;
  const configs =
    response.userStatus.cascadeModelConfigData?.clientModelConfigs || [];
  const quotaConfigs = configs.filter(
    (c) => c?.quotaInfo && typeof c.quotaInfo.remainingFraction === "number"
  );
  if (!quotaConfigs.length) return null;

  const models = quotaConfigs.map((c) => ({
    label: c.label || "Unknown",
    modelId: c.modelOrAlias?.model || "",
    remainingFraction: c.quotaInfo.remainingFraction,
    remainingPercentage: Math.round(c.quotaInfo.remainingFraction * 1000) / 10,
    resetTime: c.quotaInfo.resetTime || null,
  }));

  const primary =
    quotaConfigs.find((c) => /Neon|Argon|Pro|Opus/i.test(c.label || "")) ||
    quotaConfigs[0];
  const secondary =
    quotaConfigs.find((c) => /Flash|Sonnet/i.test(c.label || "") && c !== primary) ||
    quotaConfigs.find((c) => c !== primary) ||
    primary;

  const fiveHour = Math.round(primary.quotaInfo.remainingFraction * 1000) / 10;
  const weekly = Math.round(secondary.quotaInfo.remainingFraction * 1000) / 10;

  return {
    fiveHour,
    weekly,
    fetchedAt: Date.now(),
    online: true,
    cached: false,
    stale: false,
    source: "local-service",
    sourceName: "本机随行服务",
    model1Label: String(primary.label || "主力模型").replace(/\s*\(.*?\)/g, ""),
    model2Label: String(secondary.label || "快速模型").replace(/\s*\(.*?\)/g, ""),
    model1Reset: primary.quotaInfo.resetTime || null,
    model2Reset: secondary.quotaInfo.resetTime || null,
    models,
  };
}

class HybridQuotaAdapter extends EventEmitter {
  /**
   * @param {object} options
   * @param {() => boolean} options.isLocalRpcEnabled
   */
  constructor(options = {}) {
    super();
    this.isLocalRpcEnabled = options.isLocalRpcEnabled || (() => false);
    this.detectService = options.detectService || detectLocalService;
    this.fetchService = options.fetchService || fetchLocalServiceQuota;
    this.parseService = options.parseService || parseLocalServiceQuota;
    this.now = options.now || Date.now;
    this.pollMs = options.pollMs || 30000;
    this.snapshot = {
      fiveHour: null,
      weekly: null,
      fetchedAt: null,
      observedAt: null,
      online: false,
      cached: false,
      stale: false,
      source: "readonly",
      sourceName: "本地只读账本",
      model1Label: "5 小时",
      model2Label: "1 周",
      models: [],
    };
    this.sampleAt = null;
    this.active = false;
    this.busy = false;
    this.timer = null;
  }

  start() {
    if (this.active) return;
    this.active = true;
    void this.tick();
    this.timer = setInterval(() => {
      void this.tick();
    }, this.pollMs);
    if (typeof this.timer.unref === "function") this.timer.unref();
  }

  stop() {
    this.active = false;
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  async tick() {
    if (this.busy || !this.active) return;
    this.busy = true;
    try {
      if (!this.isLocalRpcEnabled()) {
        if (this.active) {
          this.snapshot = {
            ...this.snapshot,
            online: false,
            cached: this.sampleAt !== null,
            stale: this.sampleAt !== null && this.now() - this.sampleAt >= 300000,
            source: "readonly",
            sourceName: "本地只读账本",
          };
        }
        return;
      }

      const svc = await this.detectService();
      if (svc?.port && svc?.token) {
        const raw = await this.fetchService(svc.port, svc.token);
        const parsed = this.parseService(raw);
        if (parsed) {
          this.sampleAt = this.now();
          if (this.active) {
            this.snapshot = {
              ...parsed,
              observedAt: this.sampleAt,
            };
          }
          return;
        }
      }

      if (this.active) {
        this.snapshot = {
          ...this.snapshot,
          online: false,
          cached: this.sampleAt !== null,
          stale: this.sampleAt !== null,
        };
      }
    } catch (_) {
      if (this.active) {
        this.snapshot = {
          ...this.snapshot,
          online: false,
          cached: this.sampleAt !== null,
          stale: true,
        };
      }
    } finally {
      this.busy = false;
      if (this.active) {
        this.emit("change", this.snapshot);
      }
    }
  }

  async triggerManualRefresh() {
    if (!this.isLocalRpcEnabled()) {
      return {
        ok: true,
        source: "readonly",
        message: "已同步三端本地日志（如需查询 Antigravity 各模型剩余比例，可在控制面板开启本机随行服务）",
      };
    }

    await this.tick();
    if (this.snapshot.source === "local-service" && this.snapshot.online) {
      return {
        ok: true,
        source: "local-service",
        message: `已从本机随行服务刷新额度（${this.snapshot.model1Label}: ${this.snapshot.fiveHour ?? "—"}%, ${this.snapshot.model2Label}: ${this.snapshot.weekly ?? "—"}%）`,
      };
    }

    return {
      ok: false,
      source: "local-service",
      message: "未检测到运行中的 Antigravity 本机随行服务，已保留本地日志统计",
    };
  }
}

module.exports = {
  HybridQuotaAdapter,
  detectLocalService,
  fetchLocalServiceQuota,
  parseLocalServiceQuota,
};
