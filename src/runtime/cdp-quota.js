"use strict";

/**
 * 零依赖本机 CDP（Chrome DevTools Protocol）只读额度适配器
 *
 * 安全边界：
 * 1. 严格锁定 127.0.0.1 / localhost 本机回环连接，绝不发外网请求；
 * 2. 绝不触碰 OAuth Token / Cookie / 凭据文件，绝不读取或保存聊天正文；
 * 3. 后台轮询严格只读页内原生 Gemini Models 额度缓存（5H / 1W 剩余比例）；
 * 4. 仅在用户主动触发手动刷新且页内无缓存时，尝试打开宿主 Settings -> Models 预热一次缓存；
 * 5. 当宿主未带 --remote-debugging-port 启动时静默降级，不报错、不阻塞挂件运行。
 */

const fs = require("fs");
const path = require("path");
const os = require("os");
const http = require("http");

function isLoopbackWsUrl(url) {
  return typeof url === "string" && /^ws:\/\/(127\.0\.0\.1|localhost):\d+\//i.test(url);
}

function getDefaultActivePortFiles() {
  const files = [];
  if (process.env.APPDATA) {
    files.push(
      path.join(process.env.APPDATA, "Antigravity IDE", "DevToolsActivePort"),
      path.join(process.env.APPDATA, "Antigravity", "DevToolsActivePort")
    );
  }
  files.push(
    path.join(os.homedir(), "AppData", "Roaming", "Antigravity IDE", "DevToolsActivePort"),
    path.join(os.homedir(), "AppData", "Roaming", "Antigravity", "DevToolsActivePort"),
    path.join(os.homedir(), "Library", "Application Support", "Antigravity", "DevToolsActivePort"),
    path.join(os.homedir(), ".config", "Antigravity", "DevToolsActivePort")
  );
  return [...new Set(files)];
}

function fetchLoopbackJson(port, resource, timeoutMs = 1600) {
  return new Promise((resolve, reject) => {
    const req = http.get(
      {
        hostname: "127.0.0.1",
        port,
        path: resource,
        timeout: timeoutMs,
      },
      (res) => {
        if (res.statusCode && res.statusCode >= 400) {
          res.resume();
          reject(new Error(`HTTP ${res.statusCode}`));
          return;
        }
        let raw = "";
        res.on("data", (chunk) => {
          raw += chunk;
          if (raw.length > 1024 * 1024) {
            req.destroy(new Error("响应体过大"));
          }
        });
        res.on("end", () => {
          try {
            resolve(JSON.parse(raw));
          } catch (err) {
            reject(err);
          }
        });
      }
    );
    req.on("timeout", () => req.destroy(new Error("CDP 端口探测超时")));
    req.on("error", reject);
  });
}

function pickAntigravityPageTarget(targets) {
  if (!Array.isArray(targets)) return null;
  const pages = targets.filter(
    (t) =>
      t &&
      t.type === "page" &&
      isLoopbackWsUrl(t.webSocketDebuggerUrl) &&
      !/shittim-quota-widget|SHITTIM CHEST|SHITTIM QUOTA WIDGET/i.test(String(t.title || ""))
  );
  if (!pages.length) return null;
  return (
    pages.find((t) => /^https?:\/\/(127\.0\.0\.1|localhost):\d+\//i.test(String(t.url || ""))) ||
    pages.find((t) => !/^devtools:\/\//i.test(String(t.url || ""))) ||
    pages[0]
  );
}

/**
 * 发现本机 Antigravity CDP 调试目标（优先 DevToolsActivePort，其次回退配置端口如 9222）
 */
async function discoverCdpTarget(options = {}) {
  const portCandidates = [];
  const files = options.activePortFiles || getDefaultActivePortFiles();
  for (const file of files) {
    try {
      if (!fs.existsSync(file)) continue;
      const firstLine = fs.readFileSync(file, "utf8").split(/\r?\n/)[0].trim();
      const port = Number(firstLine);
      if (Number.isInteger(port) && port >= 1 && port <= 65535 && !portCandidates.includes(port)) {
        portCandidates.push(port);
      }
    } catch (_) {}
  }

  const fallbackPort = Number(options.fallbackPort);
  if (
    Number.isInteger(fallbackPort) &&
    fallbackPort >= 1 &&
    fallbackPort <= 65535 &&
    !portCandidates.includes(fallbackPort)
  ) {
    portCandidates.push(fallbackPort);
  }

  const getJson = options.fetchJson || fetchLoopbackJson;
  for (const port of portCandidates) {
    try {
      const targets = await getJson(port, "/json/list");
      const target = pickAntigravityPageTarget(targets);
      if (target) {
        return { port, target };
      }
    } catch (_) {
      // Try next port candidate
    }
  }
  return null;
}

/**
 * 页内只读额度提取函数（在 Antigravity 渲染器上下文内执行，仅提取纯数值剩余比例）
 */
async function readHostModelsQuotaInPage() {
  const extractGroup = (groups) => {
    const group = Array.isArray(groups)
      ? groups.find((g) => g && g.displayName === "Gemini Models")
      : null;
    if (!group) return null;
    const out = { fiveHour: null, weekly: null, fetchedAt: Date.now(), cacheAvailable: true };
    for (const b of group.buckets || []) {
      const key =
        b?.bucketId === "gemini-5h"
          ? "fiveHour"
          : b?.bucketId === "gemini-weekly"
            ? "weekly"
            : null;
      const value =
        b?.remaining?.case === "remainingFraction"
          ? b.remaining.value
          : typeof b?.remainingFraction === "number"
            ? b.remainingFraction
            : null;
      if (
        key &&
        !b.disabled &&
        typeof value === "number" &&
        Number.isFinite(value) &&
        value >= 0 &&
        value <= 1
      ) {
        out[key] = Math.round(value * 1000) / 10;
      }
    }
    return out;
  };

  // 1. 优先免弹窗调用宿主已登录的 cloudCodeService.retrieveUserQuotaSummary
  const trySvc = async (svc) => {
    const payload = await svc.retrieveUserQuotaSummary(undefined, false);
    return extractGroup(payload?.response?.groups ?? payload?.groups);
  };
  try {
    if (
      typeof window !== "undefined" &&
      typeof window.__shittimQuotaSvc?.retrieveUserQuotaSummary === "function"
    ) {
      const hit = await trySvc(window.__shittimQuotaSvc);
      if (hit && (hit.fiveHour !== null || hit.weekly !== null)) return hit;
    }
  } catch (_) {
    if (typeof window !== "undefined") window.__shittimQuotaSvc = null;
  }
  try {
    if (typeof document !== "undefined") {
      const seenSvc = new Set();
      let scanned = 0;
      for (const el of document.querySelectorAll("body *")) {
        scanned += 1;
        if (scanned > 500) break;
        const fk = Object.keys(el).find((k) => k.startsWith("__reactFiber$"));
        if (!fk) continue;
        for (let fiber = el[fk], i = 0; fiber && i < 60 && !seenSvc.has(fiber); fiber = fiber.return, i += 1) {
          seenSvc.add(fiber);
          const svc = fiber.memoizedProps?.value?.core?.cloudCodeService;
          if (typeof svc?.retrieveUserQuotaSummary !== "function") continue;
          if (typeof window !== "undefined") window.__shittimQuotaSvc = svc;
          try {
            const hit = await trySvc(svc);
            if (hit && (hit.fiveHour !== null || hit.weekly !== null)) return hit;
          } catch (_) {
            if (typeof window !== "undefined" && window.__shittimQuotaSvc === svc) {
              window.__shittimQuotaSvc = null;
            }
          }
          break;
        }
      }
    }
  } catch (_) {}

  // 2. 回退读取页内原生缓存（兼容新版 nY/mFb 与旧版 pY/jFb）
  const empty = { fiveHour: null, weekly: null, fetchedAt: null, cacheAvailable: false };
  let group = null;
  try {
    const groups =
      typeof nY !== "undefined" && Array.isArray(nY)
        ? nY
        : typeof pY !== "undefined" && Array.isArray(pY)
          ? pY
          : [];
    group = groups.find((g) => g && g.displayName === "Gemini Models") || null;
  } catch (_) {}

  if (!group && typeof document !== "undefined") {
    const seen = new Set();
    const nodes = document.querySelectorAll("[role=dialog] *, #root *, body > div *");
    let scanned = 0;
    for (const el of nodes) {
      scanned += 1;
      if (scanned > 400) break;
      const fiberKey = Object.keys(el).find((k) => k.startsWith("__reactFiber$"));
      if (!fiberKey) continue;
      let fiber = el[fiberKey];
      for (let i = 0; fiber && i < 40; fiber = fiber.return, i += 1) {
        if (seen.has(fiber)) break;
        seen.add(fiber);
        for (let state = fiber.memoizedState, j = 0; state && j < 80; state = state.next, j += 1) {
          if (Array.isArray(state.memoizedState)) {
            const hit = state.memoizedState.find((g) => g && g.displayName === "Gemini Models");
            if (hit) {
              group = hit;
              break;
            }
          }
        }
        if (group) break;
      }
      if (group) break;
    }
  }

  const parsed = extractGroup(group ? [group] : []);
  if (!parsed) return empty;
  try {
    const ts =
      typeof nY !== "undefined" && Array.isArray(nY) && typeof mFb === "number"
        ? mFb
        : typeof jFb === "number"
          ? jFb
          : null;
    if (typeof ts === "number" && Number.isFinite(ts) && ts > 0 && ts <= Date.now() + 60000) {
      parsed.fetchedAt = ts;
    }
  } catch (_) {}
  return parsed;
}

/**
 * 基于 Node 24 / Electron 45 原生 WebSocket 的轻量 CDP 长连接客户端
 */
class NativeCdpClient {
  constructor(url, options = {}) {
    if (!isLoopbackWsUrl(url)) {
      throw new Error("仅允许连接本机 127.0.0.1 / localhost CDP 端点");
    }
    const WsCtor = options.WebSocket || globalThis.WebSocket;
    if (typeof WsCtor !== "function") {
      throw new Error("当前运行环境不支持原生 WebSocket");
    }
    this.url = url;
    this.rpcTimeoutMs = options.rpcTimeoutMs || 6000;
    this.id = 0;
    this.closed = false;
    this.pending = new Map();
    this.ws = new WsCtor(url);

    this.ready = new Promise((resolve, reject) => {
      const handshakeMs = Number.isFinite(options.handshakeTimeoutMs)
        ? Math.max(200, Math.min(10000, options.handshakeTimeoutMs))
        : 3500;
      const timer = setTimeout(() => {
        this.close();
        reject(new Error("CDP 握手超时"));
      }, handshakeMs);

      const onOpen = () => {
        clearTimeout(timer);
        resolve();
      };
      const onError = () => {
        clearTimeout(timer);
        reject(new Error("CDP 连接失败"));
      };

      this.ws.addEventListener("open", onOpen, { once: true });
      this.ws.addEventListener("error", onError, { once: true });
    });

    this.ws.addEventListener("message", (event) => {
      let msg;
      try {
        msg = JSON.parse(String(event.data || ""));
      } catch (_) {
        return;
      }
      if (!msg || typeof msg.id !== "number") return;
      const entry = this.pending.get(msg.id);
      if (!entry) return;
      this.pending.delete(msg.id);
      clearTimeout(entry.timer);
      if (msg.error) {
        entry.reject(new Error(msg.error.message || "CDP 执行错误"));
      } else {
        entry.resolve(msg.result);
      }
    });

    const handleDisconnect = () => {
      this.closed = true;
      for (const [, entry] of this.pending) {
        clearTimeout(entry.timer);
        entry.reject(new Error("CDP 连接已断开"));
      }
      this.pending.clear();
    };
    this.ws.addEventListener("close", handleDisconnect);
    this.ws.addEventListener("error", handleDisconnect);
  }

  get isOpen() {
    return !this.closed && this.ws && this.ws.readyState === 1;
  }

  async send(method, params = {}) {
    await this.ready;
    if (this.closed || !this.ws || this.ws.readyState !== 1) {
      throw new Error("CDP 连接不可用");
    }
    const callId = ++this.id;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(callId);
        reject(new Error(`CDP 调用超时: ${method}`));
      }, this.rpcTimeoutMs);
      this.pending.set(callId, { resolve, reject, timer });
      try {
        this.ws.send(JSON.stringify({ id: callId, method, params }));
      } catch (err) {
        this.pending.delete(callId);
        clearTimeout(timer);
        reject(err);
      }
    });
  }

  async evaluate(expression) {
    const out = await this.send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (out?.exceptionDetails) {
      throw new Error(
        out.exceptionDetails.exception?.description ||
          out.exceptionDetails.text ||
          "CDP 页面求值异常"
      );
    }
    return out?.result?.value;
  }

  close() {
    this.closed = true;
    for (const [, entry] of this.pending) {
      clearTimeout(entry.timer);
      entry.reject(new Error("CDP 客户端已关闭"));
    }
    this.pending.clear();
    try {
      if (this.ws && this.ws.readyState <= 1) {
        this.ws.close();
      }
    } catch (_) {}
  }
}

/**
 * 长连接复用式 CDP 额度采样器
 */
class CdpQuotaReader {
  constructor(options = {}) {
    this.discover = options.discover || discoverCdpTarget;
    this.ClientCtor = options.ClientCtor || NativeCdpClient;
    this.getFallbackPort = options.getFallbackPort || (() => 9222);
    this.client = null;
    this.connectedUrl = "";
  }

  async _ensureClient() {
    if (this.client && this.client.isOpen) {
      return this.client;
    }
    this.close();
    const found = await this.discover({ fallbackPort: this.getFallbackPort() });
    const wsUrl = found?.target?.webSocketDebuggerUrl;
    if (!wsUrl || !isLoopbackWsUrl(wsUrl)) {
      return null;
    }
    const client = new this.ClientCtor(wsUrl);
    try {
      await client.ready;
      this.client = client;
      this.connectedUrl = wsUrl;
      return client;
    } catch (_) {
      client.close();
      return null;
    }
  }

  /**
   * 后台只读采样：绝不点击或修改宿主 UI
   */
  async readQuota() {
    const client = await this._ensureClient();
    if (!client) {
      return { connected: false, cacheAvailable: false, fiveHour: null, weekly: null, fetchedAt: null };
    }
    try {
      const sample = await client.evaluate(`(${readHostModelsQuotaInPage.toString()})()`);
      if (!sample || typeof sample !== "object") {
        return { connected: true, cacheAvailable: false, fiveHour: null, weekly: null, fetchedAt: null };
      }
      const normalizePct = (v) =>
        typeof v === "number" && Number.isFinite(v) && v >= 0 && v <= 100
          ? Math.round(v * 10) / 10
          : null;
      return {
        connected: true,
        cacheAvailable: Boolean(sample.cacheAvailable),
        fiveHour: normalizePct(sample.fiveHour),
        weekly: normalizePct(sample.weekly),
        fetchedAt: typeof sample.fetchedAt === "number" ? sample.fetchedAt : null,
      };
    } catch (_) {
      this.close();
      return { connected: false, cacheAvailable: false, fiveHour: null, weekly: null, fetchedAt: null };
    }
  }

  /**
   * 手动刷新专用：若页内尚未加载 Models 缓存，尝试打开宿主 Settings -> Models 预热一次
   */
  async warmModelsCacheAndRead() {
    const first = await this.readQuota();
    if (!first.connected) return first;
    if (first.cacheAvailable && (first.fiveHour !== null || first.weekly !== null)) {
      return first;
    }
    const client = await this._ensureClient();
    if (!client) return first;
    try {
      await client.evaluate(
        "(()=>{if(document.querySelector('[role=dialog]'))return;[...document.querySelectorAll('button')].find(b=>b.innerText&&b.innerText.trim()==='Settings')?.click();})()"
      );
      await new Promise((r) => setTimeout(r, 350));
      await client.evaluate(
        "(()=>{[...document.querySelectorAll('[role=dialog] button')].find(b=>b.innerText&&b.innerText.trim()==='Models')?.click();})()"
      );
      await new Promise((r) => setTimeout(r, 1100));
      return await this.readQuota();
    } catch (_) {
      this.close();
      return first;
    }
  }

  close() {
    if (this.client) {
      this.client.close();
      this.client = null;
      this.connectedUrl = "";
    }
  }
}

module.exports = {
  isLoopbackWsUrl,
  pickAntigravityPageTarget,
  discoverCdpTarget,
  readHostModelsQuotaInPage,
  NativeCdpClient,
  CdpQuotaReader,
};
