"use strict";

/**
 * 多 Harness 同开文本彩蛋控制器（支持中/日/英三语 + 专属原声语音与表情编号）
 *
 * 规则：
 * 1. 状态跃迁触发：运行中 Harness 数量从 <2 跃迁到 2（双开）或从 2 跃迁到 3（三开全启）；
 * 2. 主题冲突触发：同时运行 >=2 个 Harness 且出现一明一暗冲突时，首次触发日夜换班彩蛋；
 * 3. 防刷屏冷却：按运行组合键冷却（默认 30 分钟），避免反复打扰；点击角色时仍可按概率刷到。
 */

const { resolveLocalizedText } = require("./dialogue");

const HARNESS_DISPLAY = {
  antigravity: "Antigravity",
  codex: "Codex",
  deepseek: "DeepSeek Harness",
};

function pickRandom(list, prev) {
  if (!Array.isArray(list) || !list.length) return null;
  if (list.length === 1) return list[0];
  let picked = list[Math.floor(Math.random() * list.length)];
  for (let i = 0; i < 4 && picked === prev; i += 1) {
    picked = list[Math.floor(Math.random() * list.length)];
  }
  return picked;
}

function normalizeEggEntry(entry, dialogueLang) {
  if (!entry) return null;
  const textObj =
    entry && typeof entry === "object" && entry.text && typeof entry.text === "object"
      ? entry.text
      : typeof entry === "object"
        ? entry
        : { zh: String(entry), jp: String(entry), en: String(entry) };
  const line = resolveLocalizedText(textObj, dialogueLang);
  if (!line) return null;
  return {
    id: entry.id || "",
    line,
    text: textObj,
    jpFile: entry.jpFile || null,
    zhFile: entry.zhFile || null,
    animation: entry.animation || null,
  };
}

class MultiHarnessEasterEgg {
  constructor(options = {}) {
    this.now = options.now || Date.now;
    this.lastCount = 0;
    this.lastConflict = false;
    this.cooldownMap = new Map();
    this.lastEntry = null;
  }

  /**
   * 评估当前三端运行状态是否触发主动彩蛋气泡
   */
  evaluate({
    runningHarnesses = [],
    hasThemeConflict = false,
    characterSpec,
    dialogueLang = "zh",
    enabled = true,
    cooldownMs = 1800000,
  }) {
    const sorted = [...new Set(runningHarnesses)].sort();
    const count = sorted.length;
    const prevCount = this.lastCount;
    const prevConflict = this.lastConflict;
    this.lastCount = count;
    this.lastConflict = Boolean(hasThemeConflict && count >= 2);

    if (!enabled || !characterSpec || count < 2) {
      return null;
    }

    const nowTs = this.now();
    let kind = null;

    if (count >= 3 && prevCount < 3) {
      kind = "triple";
    } else if (count === 2 && prevCount < 2) {
      kind = "dual";
    } else if (hasThemeConflict && !prevConflict) {
      kind = "theme_conflict";
    }

    if (!kind) return null;

    const key = `${kind}:${sorted.join("+")}`;
    const lastAt = this.cooldownMap.get(key) || 0;
    if (cooldownMs > 0 && lastAt > 0 && nowTs - lastAt < cooldownMs) {
      return null;
    }
    this.cooldownMap.set(key, nowTs);

    const pools = characterSpec.easterEggs || {};
    const pool =
      kind === "triple"
        ? pools.triple
        : kind === "theme_conflict"
          ? pools.themeConflict
          : pools.dual;
    // 跃迁首次触发优先命中首位标志性台词（如普拉娜 065 三开、067 双开），其余随机避免重复
    const rawEntry = !this.lastEntry && Array.isArray(pool) && pool.length ? pool[0] : pickRandom(pool, this.lastEntry);
    const normalized = normalizeEggEntry(rawEntry, dialogueLang);
    if (!normalized) return null;
    this.lastEntry = rawEntry;

    const names = sorted.map((h) => HARNESS_DISPLAY[h] || h).join(" + ");
    return {
      kind,
      state: kind === "theme_conflict" ? "theme_conflict" : "multi_harness",
      title:
        kind === "triple"
          ? "三端并发 · 总力战模式"
          : kind === "theme_conflict"
            ? "日夜冲突 · 自动换班"
            : "双 Harness 联动彩蛋",
      ...normalized,
      meta: `运行中：${names}`,
      harnesses: sorted,
    };
  }

  /**
   * 手动点击角色切换台词时，若多开中按概率返回彩蛋台词与专属语音
   */
  maybePickManualLine({
    runningHarnesses = [],
    hasThemeConflict = false,
    characterSpec,
    dialogueLang = "zh",
  }) {
    const count = new Set(runningHarnesses).size;
    if (!characterSpec || count < 2) return null;
    if (Math.random() > 0.42) return null;
    const pools = characterSpec.easterEggs || {};
    const pool =
      count >= 3
        ? pools.triple
        : hasThemeConflict && Math.random() > 0.5
          ? pools.themeConflict
          : pools.dual;
    const rawEntry = pickRandom(pool, this.lastEntry);
    const normalized = normalizeEggEntry(rawEntry, dialogueLang);
    if (!normalized) return null;
    this.lastEntry = rawEntry;
    return {
      ...normalized,
      state: hasThemeConflict && count === 2 ? "theme_conflict" : "multi_harness",
    };
  }
}

module.exports = {
  MultiHarnessEasterEgg,
  HARNESS_DISPLAY,
};
