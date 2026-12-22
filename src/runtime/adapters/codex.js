"use strict";

/**
 * Codex (ChatGPT Desktop / CLI) 本地只读增量适配器
 *
 * 安全红线（严格遵守 README.md 第 5-10 行）：
 * 1. 仅只读扫描 ~/.codex/sessions/<YYYY>/<MM>/<DD>/rollout-*.jsonl；
 * 2. 绝不读取 ~/.codex/auth.json 或任何凭据文件；
 * 3. 绝不保留或解析用户/模型对话正文，仅提取 event_msg:token_count 的纯数值字段与任务启停状态。
 */

const fs = require("fs");
const path = require("path");
const os = require("os");
const { EventEmitter } = require("events");

function toSafeNonNegInt(v) {
  return Number.isSafeInteger(v) && v >= 0 ? v : null;
}

/**
 * 从 Codex rate_limits 结构提取主/次配额剩余百分比（兼容 used_percent 与 remaining_percent）
 */
function parseCodexRateLimits(rateLimits) {
  if (!rateLimits || typeof rateLimits !== "object") return null;
  const extractWindow = (win) => {
    if (!win || typeof win !== "object") return null;
    const remPct =
      typeof win.remaining_percent === "number"
        ? win.remaining_percent
        : typeof win.remainingPercent === "number"
          ? win.remainingPercent
          : null;
    if (remPct !== null && Number.isFinite(remPct)) {
      return Math.round(Math.min(100, Math.max(0, remPct)) * 10) / 10;
    }
    const usedPct =
      typeof win.used_percent === "number"
        ? win.used_percent
        : typeof win.usedPercent === "number"
          ? win.usedPercent
          : null;
    if (usedPct !== null && Number.isFinite(usedPct)) {
      return Math.round(Math.min(100, Math.max(0, 100 - usedPct)) * 10) / 10;
    }
    if (typeof win.remainingFraction === "number" && Number.isFinite(win.remainingFraction)) {
      return Math.round(Math.min(100, Math.max(0, win.remainingFraction * 100)) * 10) / 10;
    }
    return null;
  };
  const primary = extractWindow(rateLimits.primary);
  const secondary = extractWindow(rateLimits.secondary);
  if (primary === null && secondary === null) return null;
  return {
    fiveHour: primary,
    weekly: secondary,
    primaryResetAt: rateLimits.primary?.resets_at ?? rateLimits.primary?.resetsAt ?? null,
    secondaryResetAt: rateLimits.secondary?.resets_at ?? rateLimits.secondary?.resetsAt ?? null,
    planType: typeof rateLimits.plan_type === "string" ? rateLimits.plan_type : null,
  };
}

class CodexAdapter extends EventEmitter {
  constructor(options = {}) {
    super();
    this.codexDir = options.codexDir || path.join(os.homedir(), ".codex");
    this.filePath = options.filePath || null;
    this.pollMs = options.pollMs || 3000;
    this.cursors = new Map();
    this.timer = null;
    this.quotaSnapshot = {
      fiveHour: null,
      weekly: null,
      fetchedAt: null,
      online: false,
      source: "codex-log",
      sourceName: "Codex 本地日志",
      model1Label: "5 小时",
      model2Label: "1 周",
    };
  }

  files() {
    if (this.filePath) {
      return fs.existsSync(this.filePath) ? [this.filePath] : [];
    }
    const sessionsDir = path.join(this.codexDir, "sessions");
    const found = [];
    const walk = (dir, depth) => {
      if (depth > 4) return;
      let entries;
      try {
        entries = fs.readdirSync(dir, { withFileTypes: true });
      } catch (_) {
        return;
      }
      for (const ent of entries) {
        const full = path.join(dir, ent.name);
        if (ent.isDirectory()) {
          walk(full, depth + 1);
        } else if (ent.isFile() && ent.name.endsWith(".jsonl")) {
          try {
            found.push({ p: full, mtime: fs.statSync(full).mtimeMs });
          } catch (_) {}
        }
      }
    };
    walk(sessionsDir, 0);
    return found
      .sort((a, b) => b.mtime - a.mtime)
      .slice(0, 32)
      .map((f) => f.p);
  }

  scan() {
    const files = this.files();
    let newest = 0;
    let readable = 0;
    const active = new Set(files);
    for (const file of this.cursors.keys()) {
      if (!active.has(file)) this.cursors.delete(file);
    }

    let quotaUpdated = false;
    let latestQuotaTs = this.quotaSnapshot.fetchedAt || 0;

    for (const file of files) {
      try {
        const stat = fs.statSync(file);
        if (!stat.isFile()) continue;
        let cursor = this.cursors.get(file);
        if (!cursor || stat.size < cursor.offset) {
          cursor = {
            offset: 0,
            pending: Buffer.alloc(0),
            baselineSize: stat.size,
            stepSeq: 0,
            lastTotalTokens: -1,
            discarding: false,
          };
        }

        const fd = fs.openSync(file, "r");
        try {
          let budget = 8 * 1024 * 1024;
          while (cursor.offset < stat.size && budget > 0) {
            const chunkLen = Math.min(262144, stat.size - cursor.offset, budget);
            const buf = Buffer.alloc(chunkLen);
            const n = fs.readSync(fd, buf, 0, chunkLen, cursor.offset);
            if (!n) break;
            cursor.offset += n;
            budget -= n;
            cursor.pending = Buffer.concat([cursor.pending, buf.subarray(0, n)]);

            let end;
            while ((end = cursor.pending.indexOf(10)) >= 0) {
              const lineBuf = cursor.pending.subarray(0, end);
              cursor.pending = cursor.pending.subarray(end + 1);
              if (cursor.discarding) {
                cursor.discarding = false;
                continue;
              }
              if (lineBuf.length === 0 || lineBuf.length > 4194304) continue;
              const rawStr = lineBuf.toString("utf8");
              // 快速过滤：只解析包含 token_count 或任务启停事件的行，彻底跳过对话正文行
              if (
                !rawStr.includes('"token_count"') &&
                !rawStr.includes('"task_started"') &&
                !rawStr.includes('"task_complete"')
              ) {
                continue;
              }

              let obj;
              try {
                obj = JSON.parse(rawStr);
              } catch (_) {
                continue;
              }
              if (obj.type !== "event_msg" || !obj.payload) continue;

              const sessionId = `codex:${path.basename(file, ".jsonl")}`;
              const historical = cursor.offset - cursor.pending.length <= cursor.baselineSize;
              const pType = obj.payload.type;

              if (pType === "task_started") {
                if (!historical) {
                  this.emit("turnRunning", { harness: "codex", sessionId, stepIndex: cursor.stepSeq, historical });
                }
                continue;
              }
              if (pType === "task_complete") {
                if (!historical) {
                  this.emit("turnIdle", { harness: "codex", sessionId, stepIndex: cursor.stepSeq, historical });
                }
                continue;
              }

              if (pType === "token_count") {
                const tsStr = typeof obj.timestamp === "string" ? obj.timestamp : new Date(stat.mtimeMs).toISOString();
                const tsMs = Date.parse(tsStr) || stat.mtimeMs;

                const rl = parseCodexRateLimits(obj.payload.rate_limits || obj.payload.info?.rate_limits);
                if (rl && tsMs >= latestQuotaTs) {
                  latestQuotaTs = tsMs;
                  this.quotaSnapshot = {
                    fiveHour: rl.fiveHour,
                    weekly: rl.weekly,
                    primaryResetAt: rl.primaryResetAt,
                    secondaryResetAt: rl.secondaryResetAt,
                    planType: rl.planType,
                    fetchedAt: tsMs,
                    online: true,
                    source: "codex-log",
                    sourceName: "Codex 本地日志",
                    model1Label: "5 小时窗口",
                    model2Label: "1 周窗口",
                  };
                  quotaUpdated = true;
                }

                const lastUsage = obj.payload.info?.last_token_usage;
                const totalAcc = obj.payload.info?.total_token_usage?.total_tokens;
                if (typeof totalAcc === "number" && totalAcc === cursor.lastTotalTokens) {
                  // Codex 会在同一轮重复落盘相同的累计快照，按累计总量去重避免重复计费
                  continue;
                }
                if (typeof totalAcc === "number") {
                  cursor.lastTotalTokens = totalAcc;
                }

                if (lastUsage && typeof lastUsage === "object") {
                  const rawInput = toSafeNonNegInt(lastUsage.input_tokens) ?? 0;
                  const cached = toSafeNonNegInt(lastUsage.cached_input_tokens) ?? 0;
                  // Codex 的 input_tokens 通常包含 cached_input_tokens，拆分为未命中输入 + 缓存命中
                  const uncachedInput = Math.max(0, rawInput - cached);
                  const output = toSafeNonNegInt(lastUsage.output_tokens) ?? 0;
                  if (uncachedInput === 0 && cached === 0 && output === 0) continue;

                  const stepIndex = Number.isSafeInteger(obj.ordinal) ? obj.ordinal : cursor.stepSeq;
                  cursor.stepSeq += 1;

                  const ev = {
                    harness: "codex",
                    sessionId,
                    step_index: stepIndex,
                    created_at: tsStr,
                    status: "DONE",
                    source: "MODEL",
                    type: "CODEX_TOKEN_COUNT",
                    input_tokens: uncachedInput,
                    cache_read_tokens: cached,
                    output_tokens: output,
                    historical,
                  };
                  this.emit("step", ev);
                  this.emit("turnDone", ev);
                }
              }
            }

            if (cursor.pending.length > 4194304) {
              cursor.pending = Buffer.alloc(0);
              cursor.discarding = true;
            }
          }
        } finally {
          fs.closeSync(fd);
        }

        this.cursors.set(file, cursor);
        readable += 1;
        newest = Math.max(newest, stat.mtimeMs);
      } catch (_) {
        // Ignore transient file lock errors
      }
    }

    if (quotaUpdated) {
      this.emit("quota", this.quotaSnapshot);
    }
    this.emit("status", {
      harness: "codex",
      online: readable > 0,
      files: readable,
      lastUpdated: newest ? new Date(newest).toISOString() : null,
    });
  }

  start() {
    if (this.timer) return;
    this.scan();
    this.timer = setInterval(() => this.scan(), this.pollMs);
    if (typeof this.timer.unref === "function") this.timer.unref();
  }

  stop() {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }
}

module.exports = {
  CodexAdapter,
  parseCodexRateLimits,
};
