"use strict";

/**
 * 本机 Antigravity 会话日志只读增量扫描器
 *
 * 仅扫描 ~/.gemini/antigravity/brain/<convId>/.system_generated/logs/transcript_full.jsonl
 * 只提取 MODEL / PLANNER_RESPONSE 步骤的状态与纯数值 token 字段，绝不保留聊天文本。
 */

const fs = require("fs");
const path = require("path");
const os = require("os");
const { EventEmitter } = require("events");

class TranscriptAdapter extends EventEmitter {
  constructor(options = {}) {
    super();
    this.appDataDir =
      options.appDataDir || path.join(os.homedir(), ".gemini", "antigravity");
    this.filePath = options.filePath || null;
    this.cursors = new Map();
    this.timer = null;
    this.pollMs = options.pollMs || 2500;
  }

  files() {
    if (this.filePath) {
      return fs.existsSync(this.filePath) ? [this.filePath] : [];
    }
    const brain = path.join(this.appDataDir, "brain");
    const list = [];
    try {
      for (const d of fs.readdirSync(brain, { withFileTypes: true })) {
        if (!d.isDirectory()) continue;
        const p = path.join(
          brain,
          d.name,
          ".system_generated",
          "logs",
          "transcript_full.jsonl"
        );
        try {
          list.push({ p, mtime: fs.statSync(p).mtimeMs });
        } catch (_) {
          // Ignore missing transcript
        }
      }
    } catch (_) {
      // Ignore missing brain dir
    }
    return list
      .sort((a, b) => b.mtime - a.mtime)
      .slice(0, 64)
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

    for (const file of files) {
      try {
        const stat = fs.statSync(file);
        if (!stat.isFile()) continue;
        let cursor = this.cursors.get(file);
        if (!cursor || stat.size < cursor.offset) {
          cursor = {
            offset: 0,
            pending: Buffer.alloc(0),
            seen: new Map(),
            baselineSize: stat.size,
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
              const line = cursor.pending.subarray(0, end);
              cursor.pending = cursor.pending.subarray(end + 1);
              if (cursor.discarding) {
                cursor.discarding = false;
                continue;
              }
              if (line.length > 4194304) continue;
              let s;
              try {
                s = JSON.parse(line.toString("utf8"));
              } catch (_) {
                continue;
              }
              if (
                !Number.isSafeInteger(s.step_index) ||
                s.source !== "MODEL" ||
                s.type !== "PLANNER_RESPONSE"
              ) {
                continue;
              }
              const signature = [
                s.status,
                s.input_tokens,
                s.cache_read_tokens,
                s.output_tokens,
              ].join("|");
              if (cursor.seen.get(s.step_index) === signature) continue;
              cursor.seen.set(s.step_index, signature);
              if (cursor.seen.size > 10000) {
                cursor.seen.delete(cursor.seen.keys().next().value);
              }

              const sessionId = path.basename(path.resolve(file, "..", "..", ".."));
              const event = {
                harness: "antigravity",
                sessionId,
                step_index: s.step_index,
                created_at: s.created_at,
                status: s.status,
                source: s.source,
                type: s.type,
                input_tokens: s.input_tokens ?? null,
                cache_read_tokens: s.cache_read_tokens ?? null,
                output_tokens: s.output_tokens ?? null,
                historical:
                  cursor.offset - cursor.pending.length <= cursor.baselineSize,
              };
              this.emit("step", event);
              if (s.status === "DONE") {
                this.emit("turnDone", event);
              } else if (s.status === "ERROR") {
                this.emit("turnError", {
                  sessionId,
                  stepIndex: s.step_index,
                  historical: event.historical,
                });
              } else if (s.status === "RUNNING") {
                this.emit("turnRunning", {
                  sessionId,
                  stepIndex: s.step_index,
                  historical: event.historical,
                });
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
        // Ignore transient file errors
      }
    }

    this.emit("status", {
      online: readable > 0,
      source: "本机 Antigravity 日志",
      coverage: "最近 64 份会话 · 纯数值步骤",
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

module.exports = { TranscriptAdapter };
