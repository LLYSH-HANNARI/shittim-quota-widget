"use strict";

/**
 * 本机用量账本（仅记录纯数值 Token 元数据，绝不存储聊天正文）
 * 持久化路径：%APPDATA%/Antigravity/shittim-quota-widget/usage-ledger.json
 * 保留策略：滚动保留最近 90 天，按 sessionId + stepIndex 去重
 */

const fs = require("fs");
const path = require("path");

function validCount(value) {
  return Number.isSafeInteger(value) && value >= 0 ? value : null;
}

function localDate(date = new Date()) {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  ].join("-");
}

function readJsonSafe(filePath, fallback) {
  try {
    if (!filePath || !fs.existsSync(filePath)) return fallback;
    return JSON.parse(fs.readFileSync(filePath, "utf8"));
  } catch (_) {
    return fallback;
  }
}

function writeJsonAtomic(filePath, data) {
  if (!filePath) return;
  try {
    const dir = path.dirname(filePath);
    if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
    const text = JSON.stringify(data, null, 2);
    const tmp = `${filePath}.tmp`;
    fs.writeFileSync(tmp, text, "utf8");
    try {
      fs.renameSync(tmp, filePath);
    } catch (_) {
      fs.writeFileSync(filePath, text, "utf8");
      try {
        fs.unlinkSync(tmp);
      } catch (_) {}
    }
  } catch (_) {
    // Ignore disk write failure
  }
}

const VALID_HARNESSES = ["antigravity", "codex", "deepseek"];

function normalizeHarness(h) {
  return VALID_HARNESSES.includes(h) ? h : "antigravity";
}

function makeRecord(step, sessionId, previous) {
  if (!Number.isSafeInteger(step?.step_index) || step.step_index < 0 || step.status !== "DONE") {
    return null;
  }
  if (typeof sessionId !== "string" || !sessionId || sessionId.length > 256) {
    return null;
  }
  if (typeof step.created_at !== "string" || !step.created_at.trim()) {
    return null;
  }
  const date = new Date(step.created_at);
  if (!Number.isFinite(date.getTime())) return null;

  const tokens = {
    input: previous?.tokens.input ?? validCount(step.input_tokens),
    cache: previous?.tokens.cache ?? validCount(step.cache_read_tokens),
    output: previous?.tokens.output ?? validCount(step.output_tokens),
  };
  if (Object.values(tokens).every((v) => v === null)) return null;
  tokens.total = Object.values(tokens).every((v) => v !== null)
    ? tokens.input + tokens.cache + tokens.output
    : null;
  if (!Number.isSafeInteger(tokens.total)) tokens.total = null;

  const harness = normalizeHarness(step.harness || previous?.harness);
  const ts = previous?.timestamp || date.toISOString();
  return {
    id: `${sessionId}:${step.step_index}`,
    harness,
    sessionId,
    stepIndex: step.step_index,
    timestamp: ts,
    date: localDate(new Date(ts)),
    tokens,
    status: "DONE",
    kind: "model-step",
    quality: "observed",
  };
}

/**
 * 估算参考费用（仅作本机可视化参考，非云端真实账单）
 * 基准：未命中输入 $15 / 1M，缓存读取 $1.5 / 1M，输出 $75 / 1M
 */
function calculateEstimatedCost(tokens) {
  if (!tokens || typeof tokens !== "object") return null;
  const prompt = tokens.prompt;
  const cache = tokens.cache ?? 0;
  const output = tokens.output;
  if (
    typeof prompt !== "number" ||
    typeof output !== "number" ||
    typeof cache !== "number"
  ) {
    return null;
  }
  const raw = (prompt * 15 + cache * 1.5 + output * 75) / 1_000_000;
  return Number.isFinite(raw) && raw >= 0 ? raw : null;
}

/**
 * 计算提示词缓存命中率：cache / (prompt + cache) * 100%
 */
function calculateCacheHitRate(tokens) {
  if (!tokens || typeof tokens !== "object") return null;
  const prompt = tokens.prompt;
  const cache = tokens.cache;
  if (typeof prompt !== "number" || typeof cache !== "number") return null;
  const totalPrompt = prompt + cache;
  if (totalPrompt <= 0) return 0;
  const rate = (cache / totalPrompt) * 100;
  return Number.isFinite(rate) ? rate : null;
}

class UsageLedger {
  constructor(options = {}) {
    this.storagePath = options.storagePath || null;
    this.now = options.now || (() => new Date());
    this.records = new Map();
    if (this.storagePath) {
      const stored = readJsonSafe(this.storagePath, { records: [] });
      for (const row of Array.isArray(stored.records) ? stored.records : []) {
        if (!row || typeof row !== "object") continue;
        const rec = makeRecord(
          {
            harness: row.harness,
            step_index: row.stepIndex,
            status: row.status,
            created_at: row.timestamp,
            input_tokens: row.tokens?.input,
            cache_read_tokens: row.tokens?.cache,
            output_tokens: row.tokens?.output,
          },
          row.sessionId
        );
        if (rec && rec.id === row.id) {
          this.records.set(rec.id, rec);
        }
      }
    }
  }

  recordStep(step, sessionId = step?.sessionId || "local") {
    const previous = this.records.get(`${sessionId}:${step?.step_index}`);
    const record = makeRecord(step, sessionId, previous);
    if (!record) return null;
    if (previous && JSON.stringify(previous.tokens) === JSON.stringify(record.tokens)) {
      return null;
    }
    this.records.set(record.id, record);
    return previous ? { ...record, updated: true } : record;
  }

  save() {
    if (!this.storagePath) return;
    const cutoff = this.now().getTime() - 90 * 86400000;
    const rows = [...this.records.values()].filter(
      (row) => new Date(row.timestamp).getTime() >= cutoff
    );
    writeJsonAtomic(this.storagePath, {
      schemaVersion: 3,
      records: rows,
    });
  }

  _buildBucketSummary(allRows, date, weekStart, monthStart) {
    const todayRows = allRows.filter((row) => row.date === date);
    const weekRows = allRows.filter((row) => new Date(row.timestamp).getTime() >= weekStart);
    const monthRows = allRows.filter((row) => new Date(row.timestamp).getTime() >= monthStart);

    const aggregateTokens = (rows) => {
      const sum = (key) => {
        if (!rows.length || rows.some((row) => row.tokens[key] === null)) return null;
        const val = rows.reduce((total, row) => total + row.tokens[key], 0);
        return Number.isSafeInteger(val) ? val : null;
      };
      return {
        prompt: sum("input"),
        cache: sum("cache"),
        output: sum("output"),
        total: sum("total"),
      };
    };

    const latest =
      [...allRows].sort((a, b) => b.timestamp.localeCompare(a.timestamp))[0] || null;
    const todayTokens = aggregateTokens(todayRows);
    const weekTokens = aggregateTokens(weekRows);
    const monthTokens = aggregateTokens(monthRows);

    return {
      date,
      todayTokens,
      todaySteps: todayRows.length,
      todayCost: calculateEstimatedCost(todayTokens),
      todayCacheHitRate: calculateCacheHitRate(todayTokens),
      weekTokens,
      weekSteps: weekRows.length,
      weekCost: calculateEstimatedCost(weekTokens),
      weekCacheHitRate: calculateCacheHitRate(weekTokens),
      monthTokens,
      monthSteps: monthRows.length,
      monthCost: calculateEstimatedCost(monthTokens),
      monthCacheHitRate: calculateCacheHitRate(monthTokens),
      latest,
    };
  }

  getSnapshot() {
    const now = this.now();
    const date = localDate(now);

    // 自然周（周一 00:00:00 起）
    const dayOfWeek = (now.getDay() + 6) % 7;
    const weekStart = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() - dayOfWeek,
      0,
      0,
      0,
      0
    ).getTime();

    // 自然月（当月 1 日 00:00:00 起）
    const monthStart = new Date(
      now.getFullYear(),
      now.getMonth(),
      1,
      0,
      0,
      0,
      0
    ).getTime();

    const allRows = [...this.records.values()];
    const totalSummary = this._buildBucketSummary(allRows, date, weekStart, monthStart);
    const byHarness = {};
    for (const h of VALID_HARNESSES) {
      const hRows = allRows.filter((row) => normalizeHarness(row.harness) === h);
      byHarness[h] = this._buildBucketSummary(hRows, date, weekStart, monthStart);
    }

    return {
      ...totalSummary,
      byHarness,
    };
  }
}

module.exports = {
  UsageLedger,
  localDate,
  validCount,
  calculateEstimatedCost,
  calculateCacheHitRate,
};
