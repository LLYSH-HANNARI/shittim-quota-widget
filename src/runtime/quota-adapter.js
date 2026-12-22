"use strict";

/**
 * 混合额度状态适配器（本机 CDP 只读长连接 + 纯本地预算降级）
 *
 * 严格遵守红线：
 * 1. 绝不触碰任何 OAuth Token / Cookie / auth.json / .credentials.yaml；
 * 2. 绝不向外部云端服务器发请求，绝不保存聊天正文；
 * 3. 当用户启用 cdpQuotaEnabled 且 Antigravity 开放了本机 CDP 端口时，通过 127.0.0.1 长连接
 *    只读提取原生 Gemini Models 剩余百分比（5H / 1W）；
 * 4. 当 CDP 不可用或被关闭时，静默平滑降级为纯本地日志 + 可选日预算/手动校准模式。
 */

const { EventEmitter } = require("events");
const { CdpQuotaReader } = require("./cdp-quota");

/**
 * 根据今日已用 Token 与自定义日预算计算剩余百分比（0.0 - 100.0）
 * @param {number} usedTokens
 * @param {number} dailyBudget
 * @returns {number|null}
 */
function computeBudgetRemainingPercent(usedTokens, dailyBudget) {
  const budget = Number(dailyBudget);
  if (!Number.isFinite(budget) || budget <= 0) return null;
  const used = Math.max(0, Number(usedTokens) || 0);
  const pct = Math.max(0, Math.min(100, (1 - used / budget) * 100));
  return Math.round(pct * 10) / 10;
}

class HybridQuotaAdapter extends EventEmitter {
  /**
   * @param {object} [options]
   * @param {() => boolean} [options.isCdpEnabled]
   * @param {() => number} [options.getCdpPort]
   * @param {CdpQuotaReader} [options.cdpReader]
   */
  constructor(options = {}) {
    super();
    this.isCdpEnabled = options.isCdpEnabled || (() => false);
    this.getCdpPort = options.getCdpPort || (() => 9222);
    this.cdpReader =
      options.cdpReader ||
      new CdpQuotaReader({
        getFallbackPort: () => this.getCdpPort(),
      });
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
      sourceName: "纯本地只读日志",
      model1Label: "5 小时",
      model2Label: "1 周",
      models: [],
    };
    this.sampleAt = null;
    this.active = false;
    this.busy = false;
    this.timer = null;
    this.stepRefreshTimer = null;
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
    if (this.stepRefreshTimer) {
      clearTimeout(this.stepRefreshTimer);
      this.stepRefreshTimer = null;
    }
    if (this.cdpReader && typeof this.cdpReader.close === "function") {
      this.cdpReader.close();
    }
  }

  /**
   * 模型步骤完成后防抖 1.2 秒静默刷新一次 CDP 额度缓存
   */
  scheduleStepRefresh() {
    if (!this.active || !this.isCdpEnabled()) return;
    clearTimeout(this.stepRefreshTimer);
    this.stepRefreshTimer = setTimeout(() => {
      this.stepRefreshTimer = null;
      void this.tick();
    }, 1200);
    if (typeof this.stepRefreshTimer.unref === "function") this.stepRefreshTimer.unref();
  }

  _applyCdpResult(res) {
    if (!res || !res.connected) {
      this.snapshot = {
        ...this.snapshot,
        online: false,
        cached: this.sampleAt !== null,
        stale: this.sampleAt !== null && this.now() - this.sampleAt >= 300000,
        source: this.sampleAt !== null ? "cdp" : "readonly",
        sourceName: this.sampleAt !== null ? "Antigravity CDP（缓存）" : "纯本地只读日志",
      };
      return;
    }

    if (res.cacheAvailable && (res.fiveHour !== null || res.weekly !== null)) {
      this.sampleAt = this.now();
      this.snapshot = {
        fiveHour: res.fiveHour,
        weekly: res.weekly,
        fetchedAt: res.fetchedAt || this.sampleAt,
        observedAt: this.sampleAt,
        online: true,
        cached: false,
        stale: false,
        source: "cdp",
        sourceName: "Antigravity CDP",
        model1Label: "5 小时",
        model2Label: "1 周",
        models: [],
      };
      return;
    }

    // CDP 已连上但页内 Models 面板尚未预热：保留上次缓存或维持在线待预热状态
    this.snapshot = {
      ...this.snapshot,
      online: true,
      cached: this.sampleAt !== null,
      stale: this.sampleAt !== null && this.now() - this.sampleAt >= 300000,
      source: "cdp",
      sourceName: "Antigravity CDP（待刷新 Models）",
    };
  }

  async tick() {
    if (this.busy || !this.active) return;
    this.busy = true;
    try {
      if (!this.isCdpEnabled()) {
        this.cdpReader.close();
        this.snapshot = {
          ...this.snapshot,
          fiveHour: null,
          weekly: null,
          online: false,
          cached: false,
          stale: false,
          observedAt: this.now(),
          source: "readonly",
          sourceName: "纯本地只读日志",
        };
        this.sampleAt = null;
        return;
      }

      const res = await this.cdpReader.readQuota();
      if (this.active) {
        this._applyCdpResult(res);
      }
    } catch (_) {
      if (this.active) {
        this.snapshot = {
          ...this.snapshot,
          online: false,
          cached: this.sampleAt !== null,
          stale: this.sampleAt !== null,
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
    if (!this.isCdpEnabled()) {
      await this.tick();
      return {
        ok: true,
        source: "readonly",
        message: "已同步三端本地日志（CDP 额度同步已在面板关闭）",
      };
    }

    const res = await this.cdpReader.warmModelsCacheAndRead();
    this._applyCdpResult(res);
    this.emit("change", this.snapshot);

    if (res.connected && res.cacheAvailable && (res.fiveHour !== null || res.weekly !== null)) {
      return {
        ok: true,
        source: "cdp",
        message: `已通过本机 CDP 同步额度（5H: ${res.fiveHour ?? "—"}%, 1W: ${res.weekly ?? "—"}%）`,
      };
    }

    if (res.connected) {
      return {
        ok: true,
        source: "cdp",
        message: "已连上 Antigravity CDP，请在宿主内点开一次 Settings → Models 刷新缓存",
      };
    }

    return {
      ok: true,
      source: "readonly",
      message: "已同步三端日志（未检测到 CDP 端口，需以 --remote-debugging-port=9222 启动 AGY）",
    };
  }
}

module.exports = {
  HybridQuotaAdapter,
  computeBudgetRemainingPercent,
};
