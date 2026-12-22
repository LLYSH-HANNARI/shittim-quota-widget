"use strict";

/**
 * DeepSeek Harness (dsh / @deepseek-ai/dsh-desktop) 本地只读增量适配器
 *
 * 安全红线（严格遵守 README.md 第 5-10 行）：
 * 1. 仅只读扫描 ~/.dsh/sessions/<workspace>/<sessionId>/session.v4.jsonl.zstd；
 * 2. 绝不读取 ~/.dsh/.credentials.yaml 或任何凭据；
 * 3. 绝不保留或解析聊天正文，仅增量解压新增 zstd 帧并提取 assistant/message.data.usage 纯数值字段与轮次状态。
 */

const fs = require("fs");
const path = require("path");
const os = require("os");
const zlib = require("zlib");
const { EventEmitter } = require("events");

let fzstdMod = null;
function loadFzstdFallback() {
  if (fzstdMod !== null) return fzstdMod;
  try {
    fzstdMod = require("../../vendor/fzstd.cjs");
  } catch (_) {
    try {
      fzstdMod = require("fzstd");
    } catch (_e2) {
      fzstdMod = false;
    }
  }
  return fzstdMod;
}

/**
 * 确定性单帧 zstd 解压（优先 Node 内置 zlib.zstdDecompressSync，兜底内嵌纯 JS fzstd）
 */
function decompressZstdFrame(frameBuf) {
  if (typeof zlib.zstdDecompressSync === "function") {
    return zlib.zstdDecompressSync(frameBuf);
  }
  const fz = loadFzstdFallback();
  if (fz && typeof fz.decompress === "function") {
    return Buffer.from(fz.decompress(new Uint8Array(frameBuf.buffer, frameBuf.byteOffset, frameBuf.byteLength)));
  }
  throw new Error("当前运行时缺少 zstd 解压支持");
}

/**
 * 扫描 Buffer 中所有 zstd 帧魔数偏移（28 B5 2F FD）
 */
function findZstdFrameOffsets(buf) {
  const offsets = [];
  for (let i = 0; i <= buf.length - 4; i += 1) {
    if (
      buf[i] === 0x28 &&
      buf[i + 1] === 0xb5 &&
      buf[i + 2] === 0x2f &&
      buf[i + 3] === 0xfd
    ) {
      offsets.push(i);
    }
  }
  return offsets;
}

function toSafeNonNegInt(v) {
  return Number.isSafeInteger(v) && v >= 0 ? v : null;
}

class DeepSeekAdapter extends EventEmitter {
  constructor(options = {}) {
    super();
    this.dshDir = options.dshDir || path.join(os.homedir(), ".dsh");
    this.filePath = options.filePath || null;
    this.pollMs = options.pollMs || 3500;
    this.cursors = new Map();
    this.timer = null;
  }

  files() {
    if (this.filePath) {
      return fs.existsSync(this.filePath) ? [this.filePath] : [];
    }
    const sessionsDir = path.join(this.dshDir, "sessions");
    const found = [];
    const walk = (dir, depth) => {
      if (depth > 3) return;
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
        } else if (ent.isFile() && ent.name.endsWith(".jsonl.zstd")) {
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

  _processDecompressedText(text, file, stat, cursor, historical) {
    const lines = text.split(/\r?\n/);
    const sessionFolder = path.basename(path.dirname(file));
    const sessionId = `deepseek:${sessionFolder}`;

    for (const rawStr of lines) {
      if (!rawStr) continue;
      if (
        !rawStr.includes('"assistant/message"') &&
        !rawStr.includes('"turn/start"') &&
        !rawStr.includes('"turn/end"') &&
        !rawStr.includes('"step/start"') &&
        !rawStr.includes('"step/end"')
      ) {
        continue;
      }

      let obj;
      try {
        obj = JSON.parse(rawStr);
      } catch (_) {
        continue;
      }

      const evType = obj.type;
      if (evType === "turn/start" || evType === "step/start") {
        if (!historical) {
          this.emit("turnRunning", { harness: "deepseek", sessionId, stepIndex: cursor.stepSeq, historical });
        }
        continue;
      }
      if (evType === "turn/end" || evType === "step/end") {
        if (!historical) {
          this.emit("turnIdle", { harness: "deepseek", sessionId, stepIndex: cursor.stepSeq, historical });
        }
        continue;
      }

      if (evType === "assistant/message") {
        const usage = obj.data?.usage || obj.usage;
        if (!usage || typeof usage !== "object") continue;

        const input = toSafeNonNegInt(usage.inputTokens) ?? 0;
        const cacheRead = toSafeNonNegInt(usage.cacheReadTokens) ?? 0;
        const output = toSafeNonNegInt(usage.outputTokens) ?? 0;
        if (input === 0 && cacheRead === 0 && output === 0) continue;

        const tsVal = obj.timestamp || obj.createdAt || obj.data?.createdAt || stat.mtimeMs;
        const tsIso =
          typeof tsVal === "number"
            ? new Date(tsVal).toISOString()
            : typeof tsVal === "string"
              ? tsVal
              : new Date(stat.mtimeMs).toISOString();

        const stepIndex = cursor.stepSeq;
        cursor.stepSeq += 1;

        const ev = {
          harness: "deepseek",
          sessionId,
          step_index: stepIndex,
          created_at: tsIso,
          status: "DONE",
          source: "MODEL",
          type: "DSH_ASSISTANT_USAGE",
          input_tokens: input,
          cache_read_tokens: cacheRead,
          output_tokens: output,
          historical,
        };
        this.emit("step", ev);
        this.emit("turnDone", ev);
      }
    }
  }

  scan() {
    const files = this.files();
    let newest = 0;
    let readable = 0;
    const active = new Set(files);
    for (const file of this.cursors.keys()) {
      if (!active.has(file)) this.cursors.delete(file);
    }

    for (const file of files) {
      try {
        const stat = fs.statSync(file);
        if (!stat.isFile()) continue;

        let cursor = this.cursors.get(file);
        if (!cursor || stat.size < cursor.offset) {
          cursor = {
            offset: 0,
            baselineSize: stat.size,
            stepSeq: 0,
          };
        }

        if (stat.size > cursor.offset) {
          // 单次扫描限制单文件读取字节预算，避免大体积历史会话同步解压阻塞主线程
          const maxReadBytes = 4 * 1024 * 1024;
          const readLen = Math.min(stat.size - cursor.offset, maxReadBytes);
          const buf = Buffer.alloc(readLen);
          const fd = fs.openSync(file, "r");
          let bytesRead = 0;
          try {
            bytesRead = fs.readSync(fd, buf, 0, readLen, cursor.offset);
          } finally {
            fs.closeSync(fd);
          }

          if (bytesRead > 0) {
            const slice = buf.subarray(0, bytesRead);
            const offsets = findZstdFrameOffsets(slice);
            let consumed = 0;

            for (let i = 0; i < offsets.length; i += 1) {
              const start = offsets[i];
              const end = i + 1 < offsets.length ? offsets[i + 1] : slice.length;
              const frame = slice.subarray(start, end);
              try {
                const decoded = decompressZstdFrame(frame).toString("utf8");
                const absEnd = cursor.offset + end;
                const historical = absEnd <= cursor.baselineSize;
                this._processDecompressedText(decoded, file, stat, cursor, historical);
                consumed = end;
              } catch (_) {
                // 最后一帧可能跨预算边界或正在写入未落盘完成，留在下次轮询补读
                if (i === offsets.length - 1) {
                  break;
                }
              }
            }

            // 极端情况下单帧超过 4MB 预算，跳过避免死循环
            if (consumed === 0 && readLen >= maxReadBytes && offsets.length <= 1) {
              consumed = bytesRead;
            }

            cursor.offset += consumed;
          }
        }

        this.cursors.set(file, cursor);
        readable += 1;
        newest = Math.max(newest, stat.mtimeMs);
      } catch (_) {
        // Ignore transient lock/IO error
      }
    }

    this.emit("status", {
      harness: "deepseek",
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
  DeepSeekAdapter,
  decompressZstdFrame,
  findZstdFrameOffsets,
};
