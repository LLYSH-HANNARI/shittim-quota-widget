"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

const zlib = require("node:zlib");
const {
  normalizeConfig,
  resolveSystemDialogueLang,
  resolveEffectiveDialogueLang,
  resolveActiveCharacter,
} = require("../src/runtime/config");
const { WidgetStateMachine } = require("../src/runtime/state-machine");
const { UsageLedger, calculateEstimatedCost, calculateCacheHitRate } = require("../src/runtime/ledger");
const { HybridQuotaAdapter, computeBudgetRemainingPercent } = require("../src/runtime/quota-adapter");
const {
  isLoopbackWsUrl,
  pickAntigravityPageTarget,
  discoverCdpTarget,
  CdpQuotaReader,
} = require("../src/runtime/cdp-quota");
const { CodexAdapter, parseCodexRateLimits } = require("../src/runtime/adapters/codex");
const { DeepSeekAdapter } = require("../src/runtime/adapters/deepseek");
const {
  resolveMultiHarnessTheme,
  readDeepSeekTheme,
  parseDshUiThemePreference,
} = require("../src/runtime/theme-resolver");
const { MultiHarnessEasterEgg } = require("../src/runtime/easter-egg");
const {
  CHARACTER_SPECS,
  getCharacterSpec,
  resolveLocalizedText,
  resolveVoiceAudioUrl,
  pickSceneEntry,
} = require("../src/runtime/dialogue");
const {
  ensureExpressionsScaffold,
  loadCharacterExpressionPack,
} = require("../src/runtime/expression-pack");

const REPO_ROOT = path.resolve(__dirname, "..");

test("所有 Spine、语音与图标素材均完全内聚在当前项目目录内且无外部项目路径引用", () => {
  const requiredAssets = [
    "assets/logo.png",
    "assets/plana-avatar.png",
    "assets/schale-mark.png",
    "assets/spine/arona/arona_spr.skel",
    "assets/spine/arona/arona_spr.atlas",
    "assets/spine/arona/arona_spr.png",
    "assets/spine/arona/audio/jp/arona_01.ogg",
    "assets/spine/arona/audio/zh/arona_01.ogg",
    "assets/spine/plana/plana_spr.skel",
    "assets/spine/plana/plana_spr.atlas",
    "assets/spine/plana/plana_spr.png",
    "assets/spine/plana/audio/jp/plana_01.ogg",
    "assets/spine/plana/audio/zh/plana_01.ogg",
    "src/vendor/spine-player.js",
    "src/vendor/spine-player.css",
  ];
  for (const rel of requiredAssets) {
    assert.equal(fs.existsSync(path.join(REPO_ROOT, rel)), true, `缺少内聚资源: ${rel}`);
  }

  // 确认源码中没有写死指向 Desktop\BlueArchive 或 Antigravity-Star-Suite 的路径
  const checkFiles = [
    "app/main.js",
    "src/shittimQuotaWidget.patch.js",
    "src/runtime/config.js",
    "src/runtime/dialogue.js",
    "src/runtime/cdp-quota.js",
    "src/runtime/quota-adapter.js",
    "src/widget/renderer.js",
    "scripts/package-runtime.mjs",
  ];
  for (const rel of checkFiles) {
    const content = fs.readFileSync(path.join(REPO_ROOT, rel), "utf8");
    assert.equal(/Desktop[\\/]+BlueArchive/i.test(content), false, `${rel} 不得引用外部 BlueArchive 路径`);
    assert.equal(/Antigravity-Star-Suite/i.test(content), false, `${rel} 不得引用外部 Star-Suite 路径`);
  }
});

test("配置规范化与安全默认值校验（默认静音、默认纯净只读、支持可选日预算）", () => {
  const cfg = normalizeConfig({
    scale: 999,
    voiceVolume: 2.5,
    characterMode: "invalid",
    displayMode: "unknown",
    bubblePage: "talk",
    dialogueLang: "invalid",
    agyDailyTokenBudget: 5_000_000,
    codexDailyTokenBudget: -100,
    manualFiveHour: 120,
  });
  assert.equal(cfg.enabled, true);
  assert.equal(cfg.voiceEnabled, false);
  assert.equal(cfg.cdpQuotaEnabled, true);
  assert.equal(cfg.cdpPort, 9222);
  assert.equal(cfg.localRpcEnabled, false);
  assert.equal(cfg.agyDailyTokenBudget, 5_000_000);
  assert.equal(cfg.codexDailyTokenBudget, 0);
  assert.equal(cfg.scale, 360);
  assert.equal(cfg.voiceVolume, 1);
  assert.equal(cfg.characterMode, "auto");
  assert.equal(cfg.displayMode, "host");
  assert.equal(cfg.bubblePage, "quota");
  assert.equal(cfg.dialogueLang, "auto");
  assert.equal(cfg.idleChatterEnabled, true);
  assert.equal(cfg.manualFiveHour, 100);
  assert.equal(cfg.offsetX, 0);
  assert.equal(cfg.offsetY, 0);

  assert.equal(resolveSystemDialogueLang("zh-CN"), "zh");
  assert.equal(resolveSystemDialogueLang("zh-TW"), "zh");
  assert.equal(resolveSystemDialogueLang("ja-JP"), "jp");
  assert.equal(resolveSystemDialogueLang("en-US"), "en");
  assert.equal(resolveSystemDialogueLang("fr-FR"), "en");
  assert.equal(resolveEffectiveDialogueLang({ dialogueLang: "auto" }, "ja-JP"), "jp");
  assert.equal(resolveEffectiveDialogueLang({ dialogueLang: "en" }, "zh-CN"), "en");
  assert.equal(resolveEffectiveDialogueLang({ dialogueLang: "zh" }, "en-US"), "zh");

  assert.equal(resolveActiveCharacter(cfg, false), "arona");
  assert.equal(resolveActiveCharacter(cfg, true), "plana");
  assert.equal(resolveActiveCharacter({ ...cfg, characterMode: "arona" }, true), "arona");
  assert.equal(resolveActiveCharacter({ ...cfg, characterMode: "plana" }, false), "plana");
});

test("状态机瞬态覆盖与恢复", () => {
  const sm = new WidgetStateMachine("idle");
  sm.setPersistentState("thinking");
  assert.equal(sm.currentState, "thinking");
  sm.handlePointerDown();
  assert.equal(sm.currentState, "pressed");
  sm.clearTransient();
  assert.equal(sm.currentState, "thinking");
  sm.destroy();
});

test("本机用量账本去重、汇总与缓存命中率计算", () => {
  const tmpFile = path.join(os.tmpdir(), `shittim_ledger_${process.pid}.json`);
  try {
    const fixedNow = new Date("2026-11-30T11:00:00.000Z");
    const ledger = new UsageLedger({ storagePath: tmpFile, now: () => fixedNow });
    const r1 = ledger.recordStep({
      sessionId: "sess-1",
      step_index: 1,
      status: "DONE",
      created_at: "2026-11-30T10:30:00.000Z",
      input_tokens: 1000,
      cache_read_tokens: 3000,
      output_tokens: 500,
    });
    assert.ok(r1);
    // 相同数据去重
    assert.equal(
      ledger.recordStep({
        sessionId: "sess-1",
        step_index: 1,
        status: "DONE",
        created_at: "2026-11-30T10:30:00.000Z",
        input_tokens: 1000,
        cache_read_tokens: 3000,
        output_tokens: 500,
      }),
      null
    );
    const snap = ledger.getSnapshot();
    assert.equal(snap.todaySteps, 1);
    assert.equal(snap.todayTokens.total, 4500);
    assert.equal(calculateCacheHitRate(snap.todayTokens), 75);
    assert.ok(calculateEstimatedCost(snap.todayTokens) > 0);
  } finally {
    if (fs.existsSync(tmpFile)) fs.unlinkSync(tmpFile);
  }
});

test("本机 CDP 额度适配器：严格回环校验、长连接复用、手动预热与离线降级", async () => {
  assert.equal(isLoopbackWsUrl("ws://127.0.0.1:9222/devtools/page/1"), true);
  assert.equal(isLoopbackWsUrl("ws://localhost:9222/devtools/page/1"), true);
  assert.equal(isLoopbackWsUrl("ws://example.com:9222/devtools/page/1"), false);
  assert.equal(isLoopbackWsUrl("wss://127.0.0.1:9222/devtools/page/1"), false);

  // 目标筛选应排除挂件自身窗口
  const picked = pickAntigravityPageTarget([
    { type: "page", title: "SHITTIM CHEST // 额度挂件", url: "http://127.0.0.1:5000/", webSocketDebuggerUrl: "ws://127.0.0.1:9222/devtools/page/self" },
    { type: "page", title: "Antigravity", url: "http://127.0.0.1:18080/app", webSocketDebuggerUrl: "ws://127.0.0.1:9222/devtools/page/host" },
  ]);
  assert.equal(picked?.webSocketDebuggerUrl, "ws://127.0.0.1:9222/devtools/page/host");

  // 验证 DevToolsActivePort 发现逻辑
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "shittim_cdp_"));
  const portFile = path.join(tmpDir, "DevToolsActivePort");
  try {
    fs.writeFileSync(portFile, "19222\n/devtools/browser/abc\n", "utf8");
    const found = await discoverCdpTarget({
      activePortFiles: [portFile],
      fallbackPort: 9222,
      fetchJson: async (port) => {
        if (port !== 19222) throw new Error("not open");
        return [{ type: "page", title: "Antigravity", url: "http://127.0.0.1:3000/", webSocketDebuggerUrl: "ws://127.0.0.1:19222/devtools/page/1" }];
      },
    });
    assert.equal(found?.port, 19222);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }

  // 验证长连接复用 + HybridQuotaAdapter 启用/关闭降级
  let clientCreated = 0;
  class MockCdpClient {
    constructor(url) {
      clientCreated += 1;
      this.url = url;
      this.isOpen = true;
      this.ready = Promise.resolve();
    }
    async evaluate() {
      return { cacheAvailable: true, fiveHour: 72.5, weekly: 88, fetchedAt: 1700000000000 };
    }
    close() {
      this.isOpen = false;
    }
  }

  const reader = new CdpQuotaReader({
    discover: async () => ({
      port: 9222,
      target: { webSocketDebuggerUrl: "ws://127.0.0.1:9222/devtools/page/mock" },
    }),
    ClientCtor: MockCdpClient,
  });

  let cdpOn = true;
  const adapter = new HybridQuotaAdapter({
    isCdpEnabled: () => cdpOn,
    cdpReader: reader,
  });
  adapter.active = true;

  await adapter.tick();
  assert.equal(adapter.snapshot.source, "cdp");
  assert.equal(adapter.snapshot.fiveHour, 72.5);
  assert.equal(adapter.snapshot.weekly, 88);
  assert.equal(clientCreated, 1);

  // 第二次采样应复用同一长连接，不重复新建客户端
  await adapter.tick();
  assert.equal(clientCreated, 1);

  // 关闭 CDP 后平滑退回纯净只读模式
  cdpOn = false;
  await adapter.tick();
  assert.equal(adapter.snapshot.source, "readonly");
  assert.equal(adapter.snapshot.fiveHour, null);
  adapter.stop();

  assert.equal(computeBudgetRemainingPercent(0, 0), null);
  assert.equal(computeBudgetRemainingPercent(250_000, 1_000_000), 75);
  assert.equal(computeBudgetRemainingPercent(1_500_000, 1_000_000), 0);
});

test("CodexAdapter 解析纯数值 token_count、rate_limits 并去重重复累计快照", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "shittim_codex_"));
  const logFile = path.join(tmpDir, "rollout-test.jsonl");
  try {
    const lines = [
      JSON.stringify({
        type: "response_item",
        payload: { type: "message", content: "SECRET_SHOULD_NEVER_BE_STORED" },
      }),
      JSON.stringify({
        timestamp: "2026-12-19T01:00:00.000Z",
        ordinal: 10,
        type: "event_msg",
        payload: {
          type: "token_count",
          info: {
            total_token_usage: { total_tokens: 5000 },
            last_token_usage: { input_tokens: 1200, cached_input_tokens: 800, output_tokens: 300 },
          },
          rate_limits: {
            primary: { used_percent: 25.5 },
            secondary: { used_percent: 10 },
          },
        },
      }),
      // 相同 total_tokens 的重复快照应被忽略
      JSON.stringify({
        timestamp: "2026-12-19T01:00:01.000Z",
        ordinal: 11,
        type: "event_msg",
        payload: {
          type: "token_count",
          info: {
            total_token_usage: { total_tokens: 5000 },
            last_token_usage: { input_tokens: 1200, cached_input_tokens: 800, output_tokens: 300 },
          },
        },
      }),
    ];
    fs.writeFileSync(logFile, lines.join("\n") + "\n", "utf8");

    const adapter = new CodexAdapter({ filePath: logFile });
    const steps = [];
    adapter.on("turnDone", (ev) => steps.push(ev));
    adapter.scan();

    assert.equal(steps.length, 1);
    assert.equal(steps[0].harness, "codex");
    assert.equal(steps[0].input_tokens, 400);
    assert.equal(steps[0].cache_read_tokens, 800);
    assert.equal(steps[0].output_tokens, 300);
    assert.equal(adapter.quotaSnapshot.fiveHour, 74.5);
    assert.equal(adapter.quotaSnapshot.weekly, 90);
    assert.deepEqual(parseCodexRateLimits({ primary: { remaining_percent: 60 } }).fiveHour, 60);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("DeepSeekAdapter 多帧 zstd 增量解压提取 data.usage 且忽略聊天正文", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "shittim_dsh_"));
  const zstdFile = path.join(tmpDir, "session.v4.jsonl.zstd");
  try {
    const f1 = zlib.zstdCompressSync(
      Buffer.from(
        JSON.stringify({
          type: "assistant/message",
          timestamp: "2026-12-19T02:00:00.000Z",
          data: {
            content: "PRIVATE_TEXT",
            usage: { inputTokens: 200, cacheReadTokens: 1800, outputTokens: 500 },
          },
        }) + "\n"
      )
    );
    fs.writeFileSync(zstdFile, f1);

    const adapter = new DeepSeekAdapter({ filePath: zstdFile });
    const steps = [];
    adapter.on("turnDone", (ev) => steps.push(ev));
    adapter.scan();
    assert.equal(steps.length, 1);
    assert.equal(steps[0].harness, "deepseek");
    assert.equal(steps[0].input_tokens, 200);
    assert.equal(steps[0].cache_read_tokens, 1800);
    assert.equal(steps[0].output_tokens, 500);

    // 追加第 2 帧，验证增量扫描不会重复读取第 1 帧
    const f2 = zlib.zstdCompressSync(
      Buffer.from(
        JSON.stringify({
          type: "assistant/message",
          timestamp: "2026-12-19T02:05:00.000Z",
          data: {
            usage: { inputTokens: 100, cacheReadTokens: 400, outputTokens: 250 },
          },
        }) + "\n"
      )
    );
    fs.appendFileSync(zstdFile, f2);
    adapter.scan();
    assert.equal(steps.length, 2);
    assert.equal(steps[1].output_tokens, 250);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("三端主题冲突检测与前台焦点窗口仲裁（Antigravity 黑夜 vs Codex 白天）", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "shittim_theme_"));
  const geminiDir = path.join(tmpDir, "gemini");
  const codexDir = path.join(tmpDir, "codex");
  const dshDir = path.join(tmpDir, "dsh");
  fs.mkdirSync(geminiDir, { recursive: true });
  fs.mkdirSync(codexDir, { recursive: true });
  fs.mkdirSync(dshDir, { recursive: true });

  try {
    fs.writeFileSync(
      path.join(geminiDir, "config.json"),
      JSON.stringify({ userSettings: { themeMode: "THEME_MODE_DARK" } }),
      "utf8"
    );
    fs.writeFileSync(
      path.join(codexDir, "config.toml"),
      'model = "gpt-5"\nappearanceTheme = "light"\n',
      "utf8"
    );

    const onAgy = resolveMultiHarnessTheme({
      themeSourceMode: "active_harness",
      runningHarnesses: ["antigravity", "codex"],
      foregroundHarness: "antigravity",
      geminiConfigDir: geminiDir,
      codexDir,
      dshDir,
      userDataDir: path.join(tmpDir, "userdata"),
      systemIsDark: true,
    });
    assert.equal(onAgy.isNight, true);
    assert.equal(onAgy.hasThemeConflict, true);
    assert.equal(onAgy.decidedBy, "antigravity");

    const onCodex = resolveMultiHarnessTheme({
      themeSourceMode: "active_harness",
      runningHarnesses: ["antigravity", "codex"],
      foregroundHarness: "codex",
      geminiConfigDir: geminiDir,
      codexDir,
      dshDir,
      userDataDir: path.join(tmpDir, "userdata"),
      systemIsDark: true,
    });
    assert.equal(onCodex.isNight, false);
    assert.equal(onCodex.hasThemeConflict, true);
    assert.equal(onCodex.decidedBy, "codex");

    // 无运行应用且系统浅色时，默认模式仍按三端本机配置解析（AGY 深色优先），绝不回退 Windows 浅色
    const offline = resolveMultiHarnessTheme({
      themeSourceMode: "active_harness",
      runningHarnesses: [],
      foregroundHarness: null,
      geminiConfigDir: geminiDir,
      codexDir,
      dshDir,
      userDataDir: path.join(tmpDir, "userdata"),
      systemIsDark: false,
    });
    assert.equal(offline.isNight, true);
    assert.equal(offline.decidedBy, "antigravity");
    assert.equal(offline.decidedHarness, "antigravity");

    // 手动选跟随系统时才遵循 systemIsDark
    const sysOnly = resolveMultiHarnessTheme({
      themeSourceMode: "system",
      runningHarnesses: [],
      foregroundHarness: null,
      geminiConfigDir: geminiDir,
      codexDir,
      dshDir,
      userDataDir: path.join(tmpDir, "userdata"),
      systemIsDark: false,
    });
    assert.equal(sysOnly.isNight, false);
    assert.equal(sysOnly.decidedBy, "system");

    // 验证 DSH 优先读取 profiles/desktop/cordis.patch.yml 中的 ui-theme.preference，不被浅色皮肤误判为阿罗娜
    fs.writeFileSync(
      path.join(dshDir, "skin-center-active.json"),
      JSON.stringify({ active: "blue-fantasy" }),
      "utf8"
    );
    const dshDesktopDir = path.join(dshDir, "profiles", "desktop");
    fs.mkdirSync(dshDesktopDir, { recursive: true });
    fs.writeFileSync(
      path.join(dshDesktopDir, "cordis.patch.yml"),
      "- id: ui-theme\n  name: \"@deepseek-ai/dsh-client-ui-theme\"\n  config:\n    preference: dark\n",
      "utf8"
    );
    assert.equal(
      parseDshUiThemePreference("- id: ui-theme\n  config:\n    preference: dark\n"),
      "dark"
    );
    const dshDark = readDeepSeekTheme({ dshDir, systemIsDark: false });
    assert.equal(dshDark.isNight, true);
    assert.equal(dshDark.source, "deepseek");

    fs.writeFileSync(
      path.join(dshDesktopDir, "cordis.patch.yml"),
      "- id: ui-theme\n  config:\n    preference: light\n",
      "utf8"
    );
    const dshLight = readDeepSeekTheme({ dshDir, systemIsDark: true });
    assert.equal(dshLight.isNight, false);
    assert.equal(dshLight.source, "deepseek");
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("多 Harness 同开彩蛋跃迁触发与 10 分钟冷却防刷屏", () => {
  let fakeNow = 1_700_000_000_000;
  const egg = new MultiHarnessEasterEgg({ now: () => fakeNow });
  const arona = getCharacterSpec("arona");

  // 单开不触发
  assert.equal(egg.evaluate({ runningHarnesses: ["antigravity"], characterSpec: arona }), null);

  // 1 -> 2 触发双开彩蛋
  const e2 = egg.evaluate({ runningHarnesses: ["antigravity", "codex"], characterSpec: arona });
  assert.ok(e2);
  assert.equal(e2.kind, "dual");
  assert.equal(e2.state, "multi_harness");

  // 10 分钟冷却期内关闭再双开不刷屏
  fakeNow += 5 * 60 * 1000;
  egg.evaluate({ runningHarnesses: ["antigravity"], characterSpec: arona });
  assert.equal(egg.evaluate({ runningHarnesses: ["antigravity", "codex"], characterSpec: arona }), null);

  // 超过 10 分钟冷却后重新双开可再次触发
  fakeNow += 6 * 60 * 1000;
  egg.evaluate({ runningHarnesses: ["antigravity"], characterSpec: arona });
  const e2Again = egg.evaluate({ runningHarnesses: ["antigravity", "codex"], characterSpec: arona });
  assert.ok(e2Again);

  // 2 -> 3 触发三开总力战彩蛋（支持中/日/英三语切换）
  const e3 = egg.evaluate({
    runningHarnesses: ["antigravity", "codex", "deepseek"],
    characterSpec: arona,
    dialogueLang: "jp",
  });
  assert.ok(e3);
  assert.equal(e3.kind, "triple");
  assert.equal(e3.line, e3.text.jp);
  assert.ok(e3.text.zh && e3.text.jp && e3.text.en);
});

test("阿罗娜与普拉娜全部场景原声台词均存在真实 .ogg 文件且三语完整、配音缺省可回退日语", () => {
  const requiredScenes = ["startup", "click", "petting", "thinking", "success", "warning", "error", "idle"];

  for (const charId of ["arona", "plana"]) {
    const spec = CHARACTER_SPECS[charId];
    assert.ok(spec && spec.scenes, `缺少角色场景表: ${charId}`);

    for (const scene of requiredScenes) {
      const list = spec.scenes[scene];
      assert.ok(Array.isArray(list) && list.length > 0, `${charId} 缺少场景 ${scene}`);
      for (const item of list) {
        assert.ok(item.jpFile, `${charId}.${scene}.${item.id} 缺少 jpFile`);
        const jpAbs = path.join(REPO_ROOT, "assets", "spine", charId, "audio", item.jpFile);
        assert.equal(fs.existsSync(jpAbs), true, `找不到日服语音文件: ${jpAbs}`);

        if (item.zhFile) {
          const zhAbs = path.join(REPO_ROOT, "assets", "spine", charId, "audio", item.zhFile);
          assert.equal(fs.existsSync(zhAbs), true, `找不到国服语音文件: ${zhAbs}`);
          assert.equal(
            resolveVoiceAudioUrl(charId, item, "zh"),
            `/assets/spine/${charId}/audio/${item.zhFile}`
          );
        } else {
          // 无国服音频时自动平滑回退日语原声
          assert.equal(
            resolveVoiceAudioUrl(charId, item, "zh"),
            `/assets/spine/${charId}/audio/${item.jpFile}`
          );
        }

        assert.equal(
          resolveVoiceAudioUrl(charId, item, "jp"),
          `/assets/spine/${charId}/audio/${item.jpFile}`
        );

        assert.ok(item.text?.zh && item.text?.jp && item.text?.en, `${charId}.${item.id} 缺少三语台词`);
        assert.equal(resolveLocalizedText(item.text, "jp"), item.text.jp);
        assert.equal(resolveLocalizedText(item.text, "en"), item.text.en);
      }
    }

    // 校验场景抽取与去重逻辑
    const picked = pickSceneEntry(charId, "startup");
    assert.ok(picked && picked.id);

    // 校验所有多开彩蛋均包含中日英三语且绑定的原声 .ogg 均真实存在
    for (const kind of ["dual", "triple", "themeConflict"]) {
      const eggs = spec.easterEggs[kind];
      assert.ok(Array.isArray(eggs) && eggs.length > 0);
      for (const eggItem of eggs) {
        assert.ok(eggItem.text?.zh && eggItem.text?.jp && eggItem.text?.en, `${charId}.easterEggs.${kind} 缺少三语翻译`);
        if (eggItem.jpFile) {
          const jpAbs = path.join(REPO_ROOT, "assets", "spine", charId, "audio", eggItem.jpFile);
          assert.equal(fs.existsSync(jpAbs), true, `找不到彩蛋日服语音文件: ${jpAbs}`);
        }
        if (eggItem.zhFile) {
          const zhAbs = path.join(REPO_ROOT, "assets", "spine", charId, "audio", eggItem.zhFile);
          assert.equal(fs.existsSync(zhAbs), true, `找不到彩蛋国服语音文件: ${zhAbs}`);
        }
      }
    }
  }

  // 验证用户指定的普拉娜多开专属语音已精确映射
  const planaEggs = CHARACTER_SPECS.plana.easterEggs;
  assert.equal(planaEggs.triple[0].id, "plana_jp_lobby_065");
  assert.equal(planaEggs.dual[0].id, "plana_jp_lobby_067");
  assert.ok(planaEggs.dual.some((e) => e.id === "plana_jp_lobby_066"));
  assert.ok(planaEggs.dual.some((e) => e.id === "plana_jp_lobby_068"));
});

test("v3 账本三端分类汇总与外部 2D 表情差分包零配置自动识别", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "shittim_expr_"));
  try {
    ensureExpressionsScaffold(tmpDir);
    fs.writeFileSync(path.join(tmpDir, "arona", "idle.png"), Buffer.from([137, 80, 78, 71]));
    fs.writeFileSync(path.join(tmpDir, "arona", "multi_harness.webp"), Buffer.from("RIFF"));
    const pack = loadCharacterExpressionPack(tmpDir, "arona");
    assert.equal(pack.available, true);
    assert.equal(pack.count, 2);
    assert.ok(pack.states.idle.startsWith("/expressions/arona/idle.png"));
    assert.ok(pack.states.multi_harness.startsWith("/expressions/arona/multi_harness.webp"));

    // 验证仓库内置 assets/expressions 全量差分包开箱即用（阿罗娜 35 张 + 普拉娜 22 张）且外部目录覆盖优先
    const assetsDir = path.join(REPO_ROOT, "assets");
    const aronaBuiltin = loadCharacterExpressionPack(tmpDir, "arona", assetsDir);
    const planaBuiltin = loadCharacterExpressionPack(tmpDir, "plana", assetsDir);
    assert.equal(aronaBuiltin.available, true);
    assert.equal(aronaBuiltin.source, "merged");
    assert.ok(aronaBuiltin.count >= 35, `阿罗娜内置差分应不少于 35 张，实际 ${aronaBuiltin.count}`);
    assert.ok(aronaBuiltin.byCode["04"] && aronaBuiltin.byCode["21"] && aronaBuiltin.byCode["30"]);
    assert.ok(aronaBuiltin.states.idle.startsWith("/expressions/arona/idle.png"), "外部目录应覆盖内置 idle");
    assert.equal(planaBuiltin.available, true);
    assert.equal(planaBuiltin.source, "builtin");
    assert.ok(planaBuiltin.count >= 22, `普拉娜内置差分应不少于 22 张，实际 ${planaBuiltin.count}`);
    assert.ok(planaBuiltin.byCode["06"] && planaBuiltin.byCode["14"] && planaBuiltin.byCode["17"]);

    const fixedNow = new Date("2026-12-19T04:00:00.000Z");
    const ledger = new UsageLedger({ now: () => fixedNow });
    ledger.recordStep({
      harness: "codex",
      sessionId: "codex:1",
      step_index: 1,
      status: "DONE",
      created_at: "2026-12-19T03:00:00.000Z",
      input_tokens: 100,
      cache_read_tokens: 200,
      output_tokens: 50,
    });
    ledger.recordStep({
      harness: "deepseek",
      sessionId: "deepseek:1",
      step_index: 1,
      status: "DONE",
      created_at: "2026-12-19T03:10:00.000Z",
      input_tokens: 300,
      cache_read_tokens: 700,
      output_tokens: 100,
    });
    const snap = ledger.getSnapshot();
    assert.equal(snap.todayTokens.total, 1450);
    assert.equal(snap.byHarness.codex.todayTokens.total, 350);
    assert.equal(snap.byHarness.deepseek.todayTokens.total, 1100);
    assert.equal(snap.byHarness.antigravity.todaySteps, 0);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
