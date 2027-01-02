import { spine } from "/vendor/spine-player.js";

(async () => {
  const api = window.shittimWidgetApi;
  if (!api) return;

  const $ = (id) => document.getElementById(id);
  const rootEl = $("widgetRoot");
  const bubbleEl = $("hudBubble");
  const speechBubbleEl = $("speechBubble");
  const speechTextEl = $("speechText");
  const stageWrap = $("stageWrap");
  const spineContainer = $("spineContainer");
  const compactBar = $("compactBar");

  const i18n = window.ShittimI18n;
  const t = (key, vars) => (i18n ? i18n.t(key, vars) : key);

  const PAGES = ["quota", "usage", "latest"];
  const USAGE_PERIODS = ["today", "week", "month"];
  function getHarnessLabel(id) {
    if (id === "all") return t("harness.all");
    if (id === "antigravity") return "Antigravity";
    if (id === "codex") return "Codex";
    if (id === "deepseek") return "DeepSeek";
    return id || t("harness.local");
  }
  function localizeWindowLabel(raw, fallbackKey) {
    const s = String(raw || "").trim();
    if (!s || s === "5 小时" || s === "5 小时窗口" || s.toLowerCase() === "5h") {
      return fallbackKey === "hud.window1w" ? t("hud.window1w") : t("hud.window5h");
    }
    if (s === "1 周" || s === "1 周窗口" || s.toLowerCase() === "1w") {
      return t("hud.window1w");
    }
    return s;
  }

  // 自动状态事件防抖冷却（毫秒），避免模型高频步骤触发语音刷屏
  const EVENT_SPEECH_COOLDOWN_MS = {
    thinking: 25_000,
    success: 15_000,
    warning: 90_000,
    error: 15_000,
  };
  const IDLE_CHATTER_MIN_MS = 180_000; // 3 分钟
  const IDLE_CHATTER_MAX_MS = 360_000; // 6 分钟

  let snapshot = null;
  let selectedPage = "quota";
  let selectedHarness = "all";
  let bubbleClosed = true;
  let lastBubbleOpen = null;
  let usagePeriod = "today";
  let toastData = null;
  let toastAction = null;
  let toastTimer = null;
  let autoHideTimer = null;
  let hideAnimTimer = null;

  // 独立蔚蓝档案风格横向头顶台词气泡状态
  let speechOpen = false;
  let speechHovering = false;
  let speechTextObj = null;
  let speechHideTimer = null;
  let speechAnimTimer = null;
  let speechRemainMs = 0;
  let speechArmedAt = 0;
  let idleChatterTimer = null;
  let startupGreetTimer = null;
  let hasGreetedStartup = false;
  let startupGreetPending = false;
  const lastSceneEntryId = new Map();
  const lastEventSpeechAt = new Map();

  // Spine 实例状态
  let activeCharacterId = "";
  let spinePlayer = null;
  let spineSkeleton = null;
  let spineAnimState = null;
  let boneRig = null;
  let blinkTimer = null;
  let expressionTimer = null;
  let eyeControlDisabled = false;
  let webglRecoveryPending = false;
  let spineMountSeq = 0;
  let spineResizeHandler = null;
  let spineRafId = 0;
  let spineResumeLoop = null;
  let lastCursorRel = null;
  let cachedSpineRect = null;
  let cachedEyeOffset = null;
  let cachedEyeKey = "";
  let lastStageHeightStyle = null;
  let lastThemeAttr = null;
  let lastCharWidthCss = null;
  let lastStateAttr = null;
  let lastReducedMotionAttr = null;
  let dragMoveRaf = 0;
  let pendingDragPoint = null;

  // 拖拽 / 抚摸 / 穿透命中 / 靠边弹窗避让
  let pointerState = null;
  let hoverCount = 0;
  let hoverTime = 0;
  let lastPetAt = 0;
  let lastHit = null;
  let placementMetrics = null;
  let lastReportedAnchorKey = "";
  let lastAvoidanceStyleKey = "";
  let popoverLayoutRaf = 0;

  // WebAudio 双语语音播放管理器（带 playSeq 异步代次取消锁、16 条 LRU 封顶与 8s 空闲挂起防 100Hz WASAPI 唤醒）
  const VOICE_BUFFER_MAX_ENTRIES = 16;
  const VOICE_IDLE_SUSPEND_MS = 8000;
  const VoiceAudio = {
    ctx: null,
    gain: null,
    buffers: new Map(),
    currentSource: null,
    playSeq: 0,
    suspendTimer: null,

    clearSuspendTimer() {
      if (this.suspendTimer) {
        clearTimeout(this.suspendTimer);
        this.suspendTimer = null;
      }
    },

    scheduleIdleSuspend(seq) {
      this.clearSuspendTimer();
      this.suspendTimer = setTimeout(() => {
        this.suspendTimer = null;
        if (seq === this.playSeq && !this.currentSource && this.ctx && this.ctx.state === "running") {
          void this.ctx.suspend().catch(() => {});
        }
      }, VOICE_IDLE_SUSPEND_MS);
    },

    getCachedBuffer(url) {
      const buf = this.buffers.get(url);
      if (buf) {
        // LRU 续热：命中后移到末尾
        this.buffers.delete(url);
        this.buffers.set(url, buf);
      }
      return buf;
    },

    putCachedBuffer(url, buf) {
      this.buffers.delete(url);
      this.buffers.set(url, buf);
      while (this.buffers.size > VOICE_BUFFER_MAX_ENTRIES) {
        const oldestKey = this.buffers.keys().next().value;
        if (oldestKey === undefined) break;
        this.buffers.delete(oldestKey);
      }
    },

    ensureInit(volume) {
      if (!this.ctx) {
        const AudioCtx = window.AudioContext || window.webkitAudioContext;
        if (!AudioCtx) return false;
        this.ctx = new AudioCtx();
        this.gain = this.ctx.createGain();
        this.gain.connect(this.ctx.destination);
      }
      if (this.gain) {
        this.gain.gain.value = Math.max(0, Math.min(1, Number(volume) || 0));
      }
      return true;
    },

    stopSourceOnly() {
      if (this.currentSource) {
        try {
          this.currentSource.onended = null;
          this.currentSource.stop();
        } catch (_) {}
        this.currentSource = null;
      }
    },

    stop() {
      this.clearSuspendTimer();
      this.playSeq += 1;
      this.stopSourceOnly();
      if (this.ctx && this.ctx.state === "running") {
        this.scheduleIdleSuspend(this.playSeq);
      }
    },

    suspendAndClear() {
      this.clearSuspendTimer();
      this.playSeq += 1;
      this.stopSourceOnly();
      this.buffers.clear();
      if (this.ctx && this.ctx.state === "running") {
        void this.ctx.suspend().catch(() => {});
      }
    },

    async play(url, volume) {
      this.clearSuspendTimer();
      if (!url || !this.ensureInit(volume)) return { played: false, durationMs: 0 };
      const seq = ++this.playSeq;
      this.stopSourceOnly();
      try {
        let buffer = this.getCachedBuffer(url);
        if (!buffer) {
          const resp = await fetch(url);
          if (!resp.ok || seq !== this.playSeq) return { played: false, durationMs: 0 };
          const arr = await resp.arrayBuffer();
          if (seq !== this.playSeq) return { played: false, durationMs: 0 };
          buffer = await this.ctx.decodeAudioData(arr);
          this.putCachedBuffer(url, buffer);
        }
        if (seq !== this.playSeq) return { played: false, durationMs: 0 };
        if (this.ctx.state === "suspended") {
          await this.ctx.resume();
          if (seq !== this.playSeq) return { played: false, durationMs: 0 };
        }
        this.stopSourceOnly();
        const src = this.ctx.createBufferSource();
        src.buffer = buffer;
        src.connect(this.gain);
        src.onended = () => {
          if (this.currentSource === src) {
            this.currentSource = null;
            this.scheduleIdleSuspend(seq);
          }
        };
        this.currentSource = src;
        src.start();
        return {
          played: true,
          durationMs: Math.round((buffer.duration || 0) * 1000),
        };
      } catch (_) {
        if (seq === this.playSeq && !this.currentSource && this.ctx && this.ctx.state === "running") {
          this.scheduleIdleSuspend(seq);
        }
        return { played: false, durationMs: 0 };
      }
    },
  };

  function fmtNum(v) {
    return typeof v === "number" && Number.isFinite(v) ? v.toLocaleString() : "—";
  }

  function fmtCompactTok(v) {
    if (typeof v !== "number" || !Number.isFinite(v)) return "—";
    if (v >= 1_000_000) return (v / 1_000_000).toFixed(1) + "M";
    if (v >= 1_000) return (v / 1_000).toFixed(1) + "K";
    return String(v);
  }

  function fmtCost(v) {
    if (typeof v !== "number" || !Number.isFinite(v) || v < 0) return "—";
    if (v === 0) return "$0.00";
    if (v < 0.0001) return "< $0.0001";
    if (v < 0.00995) return "$" + v.toFixed(4);
    return "$" + v.toFixed(2);
  }

  function fmtHit(v) {
    return typeof v === "number" && Number.isFinite(v) ? v.toFixed(1) + "%" : "—";
  }

  function fmtShortModel(label, fallback) {
    const raw = String(label || fallback || "").trim();
    if (!raw) return fallback || "—";
    return raw.replace(/^Gemini\s+/i, "").replace(/\s*\(.*?\)/g, "").slice(0, 10);
  }

  function levelOf(val) {
    if (typeof val !== "number" || !Number.isFinite(val)) return "unknown";
    if (val <= 10) return "critical";
    if (val <= 30) return "low";
    return "normal";
  }

  function resolveDialogueText(entry, lang) {
    if (!entry) return "";
    if (typeof entry === "string") return entry;
    const key = lang || snapshot?.dialogueLang || "zh";
    return entry[key] || entry.zh || entry.jp || entry.en || "";
  }

  function resolveVoiceUrl(spec, clip, voiceLang) {
    if (!spec || !clip) return "";
    const file = voiceLang === "zh" && clip.zhFile ? clip.zhFile : clip.jpFile || clip.zhFile || "";
    if (!file) return "";
    const token = snapshot?.assetToken ? `?t=${encodeURIComponent(snapshot.assetToken)}` : "";
    return `/assets/spine/${spec.id}/audio/${file}${token}`;
  }

  function pickSceneEntry(spec, scene) {
    const scenes = spec?.scenes || {};
    const pool =
      Array.isArray(scenes[scene]) && scenes[scene].length
        ? scenes[scene]
        : scenes.click || scenes.idle || [];
    if (!pool.length) return null;
    if (pool.length === 1) return pool[0];
    const cacheKey = `${spec.id}:${scene}`;
    const prevId = lastSceneEntryId.get(cacheKey) || "";
    let picked = pool[Math.floor(Math.random() * pool.length)];
    for (let i = 0; i < 4 && picked.id === prevId; i += 1) {
      picked = pool[Math.floor(Math.random() * pool.length)];
    }
    lastSceneEntryId.set(cacheKey, picked.id);
    return picked;
  }

  function estimateSpeechDurationMs(text) {
    const len = String(text || "").length;
    return Math.max(4200, Math.min(7600, 3200 + len * 95));
  }

  // ==================== 独立蓝档横向头顶台词气泡控制 ====================
  function armSpeechHide(durationMs) {
    clearTimeout(speechHideTimer);
    speechHideTimer = null;
    speechRemainMs = Math.max(1200, Number(durationMs) || 4500);
    speechArmedAt = Date.now();
    if (speechHovering) return;
    speechHideTimer = setTimeout(() => {
      hideSpeechBubble();
    }, speechRemainMs);
  }

  function hideSpeechBubble(immediate = false) {
    clearTimeout(speechHideTimer);
    speechHideTimer = null;
    if (!speechOpen) return;
    speechOpen = false;
    speechBubbleEl.setAttribute("aria-hidden", "true");
    speechBubbleEl.dataset.open = "false";
    clearTimeout(speechAnimTimer);
    const waitMs = immediate || snapshot?.config?.reducedMotion ? 0 : 180;
    if (waitMs === 0) {
      speechBubbleEl.hidden = true;
      speechTextObj = null;
    } else {
      speechAnimTimer = setTimeout(() => {
        if (!speechOpen) {
          speechBubbleEl.hidden = true;
          speechTextObj = null;
        }
      }, waitMs);
    }
  }

  /**
   * 展示头顶横向台词气泡：
   * - interruptHud=true（手动点击/摸头）时自动收起详细 HUD 面板，绝不叠罗汉；
   * - interruptHud=false（后台自动事件/闲聊）时若详细面板正展开则让位不打断用户阅读。
   */
  function showSpeechBubble(textOrObj, { durationMs = 0, interruptHud = false } = {}) {
    const rendered = resolveDialogueText(textOrObj, snapshot?.dialogueLang);
    if (!rendered) return false;
    if (!bubbleClosed) {
      if (!interruptHud) {
        return false;
      }
      clearTimeout(autoHideTimer);
      clearTimeout(toastTimer);
      toastData = null;
      toastAction = null;
      bubbleClosed = true;
      setBubbleVisible(false, true);
    }

    speechTextObj =
      typeof textOrObj === "object" ? textOrObj : { zh: rendered, jp: rendered, en: rendered };
    speechTextEl.textContent = rendered;
    clearTimeout(speechAnimTimer);
    const wasOpen = speechOpen;
    speechOpen = true;
    speechBubbleEl.setAttribute("aria-hidden", "false");
    speechBubbleEl.hidden = false;
    updatePopoverAvoidance();
    if (!wasOpen) {
      void speechBubbleEl.offsetWidth;
      requestAnimationFrame(() => {
        if (speechOpen) {
          speechBubbleEl.dataset.open = "true";
          updatePopoverAvoidance();
        }
      });
    } else {
      speechBubbleEl.dataset.open = "true";
    }
    armSpeechHide(durationMs || estimateSpeechDurationMs(rendered));
    return true;
  }

  function refreshOpenSpeechLanguage() {
    if (!speechOpen || !speechTextObj) return;
    const updated = resolveDialogueText(speechTextObj, snapshot?.dialogueLang);
    if (updated) {
      speechTextEl.textContent = updated;
      schedulePopoverAvoidance();
    }
  }

  // ==================== Spine 骨骼精细表情触发 ====================
  function playCharacterExpression(exprCode, fallbackState = "idle", durationMs = 3000) {
    if (!snapshot?.characterSpec) return;
    const spec = snapshot.characterSpec;
    const code = exprCode ? String(exprCode) : spec.stateAnimations?.[fallbackState] || null;

    // 校验动画是否存在后再播放，缺省平滑回退
    if (!spineAnimState || !spineSkeleton?.data || !code) return;
    const targetAnim = spineSkeleton.data.findAnimation(code)
      ? code
      : spec.stateAnimations?.[fallbackState] &&
          spineSkeleton.data.findAnimation(String(spec.stateAnimations[fallbackState]))
        ? String(spec.stateAnimations[fallbackState])
        : null;
    if (targetAnim) {
      playSpineExpression(targetAnim, durationMs);
    }
  }

  async function speakEntry(entry, { scene = "click", playAudio = true, interruptHud = false } = {}) {
    if (!snapshot?.characterSpec || !entry) return;
    const spec = snapshot.characterSpec;
    const cfg = snapshot.config || {};

    playCharacterExpression(entry.animation, scene, 3200);

    const renderedText = resolveDialogueText(entry.text || entry.line, snapshot.dialogueLang);
    const baseDuration = estimateSpeechDurationMs(renderedText);
    const shown = showSpeechBubble(entry.text || entry.line, {
      durationMs: baseDuration,
      interruptHud,
    });

    if (playAudio && cfg.voiceEnabled && cfg.voiceVolume > 0 && (entry.jpFile || entry.zhFile)) {
      const url = resolveVoiceUrl(spec, entry, cfg.voiceLang === "zh" ? "zh" : "jp");
      const res = await VoiceAudio.play(url, cfg.voiceVolume);
      if (shown && res.played && res.durationMs > 0 && speechOpen && speechTextObj === (entry.text || entry.line)) {
        armSpeechHide(Math.max(baseDuration, res.durationMs + 1200));
      }
    }
  }

  async function speakScene(scene, { playAudio = true, respectCooldown = false, interruptHud = false } = {}) {
    if (!snapshot?.characterSpec) return;
    if (respectCooldown && EVENT_SPEECH_COOLDOWN_MS[scene]) {
      const now = Date.now();
      const lastAt = lastEventSpeechAt.get(scene) || 0;
      if (now - lastAt < EVENT_SPEECH_COOLDOWN_MS[scene]) return;
      lastEventSpeechAt.set(scene, now);
    }

    const entry = pickSceneEntry(snapshot.characterSpec, scene);
    if (!entry) return;
    await speakEntry(entry, { scene, playAudio, interruptHud });
  }

  function scheduleIdleChatter() {
    clearTimeout(idleChatterTimer);
    idleChatterTimer = null;
    if (!snapshot?.config?.idleChatterEnabled) return;
    const delay =
      IDLE_CHATTER_MIN_MS +
      Math.floor(Math.random() * (IDLE_CHATTER_MAX_MS - IDLE_CHATTER_MIN_MS));
    idleChatterTimer = setTimeout(() => {
      idleChatterTimer = null;
      if (
        snapshot &&
        snapshot.config?.idleChatterEnabled &&
        snapshot.state === "idle" &&
        bubbleClosed &&
        !speechOpen &&
        !pointerState
      ) {
        // 定时待机自言自语：仅出头顶横向气泡，静音不打扰
        void speakScene("idle", { playAudio: false, interruptHud: false });
      }
      scheduleIdleChatter();
    }, delay);
  }

  // ==================== 顶部 3 页 HUD 面板显隐 ====================
  function armBubbleAutoHide() {
    clearTimeout(autoHideTimer);
    if (bubbleClosed) return;
    const ms = snapshot?.config?.bubbleAutoHideMs;
    if (ms === 0) return;
    const delay = typeof ms === "number" && ms > 0 ? ms : 6500;
    autoHideTimer = setTimeout(() => {
      bubbleClosed = true;
      renderHud();
    }, delay);
  }

  function setBubbleVisible(open, immediate = false) {
    if (lastBubbleOpen === open) return;
    lastBubbleOpen = open;
    clearTimeout(hideAnimTimer);
    bubbleEl.setAttribute("aria-hidden", String(!open));
    if (open) {
      // 详细面板展开时自动收起台词气泡，保持单层清爽
      hideSpeechBubble(true);
      bubbleEl.hidden = false;
      updatePopoverAvoidance();
      void bubbleEl.offsetWidth;
      requestAnimationFrame(() => {
        if (lastBubbleOpen) {
          bubbleEl.dataset.open = "true";
          updatePopoverAvoidance();
        }
      });
    } else {
      bubbleEl.dataset.open = "false";
      const waitMs = immediate || snapshot?.config?.reducedMotion ? 0 : 180;
      if (waitMs === 0) {
        bubbleEl.hidden = true;
        window.dispatchEvent(new CustomEvent("shittim-layout-changed"));
      } else {
        hideAnimTimer = setTimeout(() => {
          if (!lastBubbleOpen) {
            bubbleEl.hidden = true;
            window.dispatchEvent(new CustomEvent("shittim-layout-changed"));
          }
        }, waitMs);
      }
    }
  }

  // ==================== 人物可见锚定框、2D 留白收紧与靠边弹窗智能避让 ====================
  function measureAnchorRect() {
    if (!stageWrap || stageWrap.hidden) return null;
    const sr = stageWrap.getBoundingClientRect();
    if (sr.width <= 1 || sr.height <= 1) return null;
    let left = sr.left;
    let top = sr.top;
    let right = sr.right;
    let bottom = sr.bottom;

    if (compactBar && !compactBar.hidden) {
      const cr = compactBar.getBoundingClientRect();
      if (cr.width > 1 && cr.height > 1) {
        left = Math.min(left, cr.left);
        top = Math.min(top, cr.top);
        right = Math.max(right, cr.right);
        bottom = Math.max(bottom, cr.bottom);
      }
    }

    return {
      x: Math.round(left),
      y: Math.round(top),
      width: Math.round(right - left),
      height: Math.round(bottom - top),
    };
  }

  function syncStageDimensions(force = false) {
    if (force || lastStageHeightStyle !== "") {
      lastStageHeightStyle = "";
      cachedSpineRect = null;
      cachedEyeKey = "";
      stageWrap.style.height = "";
      schedulePopoverAvoidance();
    }
  }

  function updatePopoverAvoidance() {
    popoverLayoutRaf = 0;
    cachedSpineRect = null;
    const anchor = measureAnchorRect();
    let anchorTopVal = "";
    let anchorBottomVal = "";
    if (anchor) {
      anchorTopVal = `${anchor.y}px`;
      anchorBottomVal = `${anchor.y + anchor.height}px`;
      const anchorKey = `${anchor.x},${anchor.y},${anchor.width},${anchor.height}`;
      if (anchorKey !== lastReportedAnchorKey) {
        lastReportedAnchorKey = anchorKey;
        if (typeof api.reportAnchorRect === "function") {
          api.reportAnchorRect(anchor);
        }
      }
    }

    const activePop =
      !bubbleEl.hidden ? bubbleEl : !speechBubbleEl.hidden ? speechBubbleEl : null;
    const isHud = activePop === bubbleEl;
    const popW = activePop
      ? Math.max(activePop.offsetWidth || 0, isHud ? 302 : 96)
      : 302;
    const popH = activePop
      ? Math.max(activePop.offsetHeight || 0, isHud ? 210 : 54)
      : 210;

    const spaceTop =
      typeof placementMetrics?.spaceTop === "number" ? placementMetrics.spaceTop : 280;
    const spaceBottom =
      typeof placementMetrics?.spaceBottom === "number" ? placementMetrics.spaceBottom : 280;
    const needed = popH + 10;
    const side = spaceTop < needed && spaceBottom > spaceTop ? "bottom" : "top";

    const availVert = side === "bottom" ? Math.min(spaceBottom, 274) : Math.min(spaceTop, 274);
    const hudBodyMax = Math.round(Math.max(108, Math.min(204, availVert - 82)));

    const winW = Math.max(window.innerWidth || 0, placementMetrics?.windowWidth || 418);
    const workW = placementMetrics?.workWidth || winW;
    const centerScreenX =
      typeof placementMetrics?.anchorCenterScreenX === "number"
        ? placementMetrics.anchorCenterScreenX
        : workW / 2;

    const edgePad = 6;
    const desiredLeft = centerScreenX - popW / 2;
    const desiredRight = centerScreenX + popW / 2;
    let shiftX = 0;
    if (desiredLeft < edgePad) {
      shiftX = edgePad - desiredLeft;
    } else if (desiredRight > workW - edgePad) {
      shiftX = workW - edgePad - desiredRight;
    }
    const maxWindowShift = Math.max(0, (winW - popW) / 2 - 18);
    shiftX = Math.max(-maxWindowShift, Math.min(maxWindowShift, shiftX));
    const roundedShift = Math.round(shiftX);

    const sbW = !speechBubbleEl.hidden ? speechBubbleEl.offsetWidth || popW : popW;
    const maxTail = Math.max(0, sbW / 2 - 22);
    const tailShift = Math.round(Math.max(-maxTail, Math.min(maxTail, -roundedShift)));

    const styleKey = `${anchorTopVal}|${anchorBottomVal}|${side}|${hudBodyMax}|${roundedShift}|${tailShift}`;
    if (styleKey === lastAvoidanceStyleKey) {
      return;
    }
    lastAvoidanceStyleKey = styleKey;

    if (anchor) {
      rootEl.style.setProperty("--anchor-top", anchorTopVal);
      rootEl.style.setProperty("--anchor-bottom", anchorBottomVal);
    }
    rootEl.dataset.popoverSide = side;
    rootEl.style.setProperty("--hud-body-max-h", `${hudBodyMax}px`);
    rootEl.style.setProperty("--popover-shift-x", `${roundedShift}px`);
    rootEl.style.setProperty("--tail-shift-x", `${tailShift}px`);

    window.dispatchEvent(new CustomEvent("shittim-layout-changed"));
  }

  function schedulePopoverAvoidance() {
    if (popoverLayoutRaf) return;
    popoverLayoutRaf = window.requestAnimationFrame(updatePopoverAvoidance);
  }

  // ==================== Spine 骨骼初始化、眼神追踪与表情 ====================
  function disposeSpine() {
    // 递增代次号，使所有历史实例的异步回调与 webglcontextlost 监听器立即失活，杜绝主动释放时触发重挂载死循环
    spineMountSeq += 1;
    if (spineRafId) {
      cancelAnimationFrame(spineRafId);
      spineRafId = 0;
    }
    spineResumeLoop = null;
    clearTimeout(blinkTimer);
    clearTimeout(expressionTimer);
    blinkTimer = null;
    expressionTimer = null;
    spineSkeleton = null;
    spineAnimState = null;
    boneRig = null;
    cachedSpineRect = null;
    cachedEyeOffset = null;
    cachedEyeKey = "";
    webglRecoveryPending = false;

    const oldPlayer = spinePlayer;
    spinePlayer = null;
    if (oldPlayer) {
      try {
        if (oldPlayer.cancelId) clearTimeout(oldPlayer.cancelId);
      } catch (_) {}
      try {
        oldPlayer._resizeObserver?.disconnect?.();
      } catch (_) {}
      try {
        if (typeof oldPlayer.stopRendering === "function") {
          oldPlayer.stopRendering();
        } else {
          oldPlayer.stopRequestAnimationFrame = true;
        }
      } catch (_) {}
      if (spineResizeHandler && window.onresize === spineResizeHandler) {
        window.onresize = null;
      }
      spineResizeHandler = null;
      try {
        oldPlayer.loadingScreen?.logo?.dispose?.();
        oldPlayer.loadingScreen?.spinner?.dispose?.();
      } catch (_) {}
      try {
        oldPlayer.sceneRenderer?.dispose?.();
      } catch (_) {}
      try {
        oldPlayer.assetManager?.dispose?.();
      } catch (_) {}
      try {
        if (Array.isArray(oldPlayer.context?.restorables)) {
          oldPlayer.context.restorables.length = 0;
        }
      } catch (_) {}
      try {
        const gl = oldPlayer.context?.gl;
        gl?.getExtension?.("WEBGL_lose_context")?.loseContext?.();
      } catch (_) {}
      try {
        const canvas = oldPlayer.canvas || spineContainer.querySelector("canvas");
        if (canvas) {
          canvas.width = 0;
          canvas.height = 0;
        }
      } catch (_) {}
      try {
        oldPlayer.skeleton = null;
        oldPlayer.animationState = null;
        oldPlayer.sceneRenderer = null;
        oldPlayer.dom = null;
      } catch (_) {}
    } else if (spineResizeHandler && window.onresize === spineResizeHandler) {
      window.onresize = null;
      spineResizeHandler = null;
    }
    spineContainer.innerHTML = "";
  }

  function resetEyeBones() {
    if (!boneRig || !spineSkeleton) return;
    const { rightEye, leftEye, frontHead, backHead, base } = boneRig;
    if (rightEye) {
      rightEye.x = base.rx;
      rightEye.y = base.ry;
    }
    if (leftEye) {
      leftEye.x = base.lx;
      leftEye.y = base.ly;
    }
    if (frontHead) {
      frontHead.x = base.fhx;
      frontHead.y = base.fhy;
    }
    if (backHead) {
      backHead.x = base.bhx;
      backHead.y = base.bhy;
    }
    spineSkeleton.updateWorldTransform();
  }

  function getCachedSpineRect() {
    if (cachedSpineRect) return cachedSpineRect;
    const r = spineContainer.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) {
      cachedSpineRect = r;
    }
    return r;
  }

  function applyEyeBonesFromCursor(relX, relY) {
    if (
      !boneRig ||
      !spineSkeleton ||
      eyeControlDisabled ||
      !snapshot?.config?.eyeTrackingEnabled ||
      snapshot?.config?.reducedMotion
    ) {
      return;
    }
    const { rightEye, leftEye, frontHead, backHead, base, cosNegRot, sinNegRot } = boneRig;
    const rect = getCachedSpineRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const key = `${relX}|${relY}|${rect.left}|${rect.top}|${rect.width}|${rect.height}`;
    let off = cachedEyeOffset;
    if (!off || key !== cachedEyeKey) {
      const anchorX = rect.left + rect.width / 2;
      const anchorY = rect.top + rect.height * 0.22;
      const mx = relX - anchorX;
      const my = relY - anchorY;
      const ox = mx * cosNegRot - my * sinNegRot;
      const oy = mx * sinNegRot + my * cosNegRot;
      const dist = Math.hypot(ox, oy);
      let ca = 1;
      let sa = 0;
      if (dist > 1e-6) {
        ca = ox / dist;
        sa = oy / dist;
      }
      const maxEye = Math.min(dist * 0.08, 15);
      const fhD = Math.min(dist * 0.015, 2);
      const bhD = Math.min(dist * 0.008, 1);
      off = {
        dx: -maxEye * ca,
        dy: maxEye * sa,
        fhDx: -fhD * ca,
        fhDy: fhD * sa,
        bhDx: bhD * ca,
        bhDy: -bhD * sa,
      };
      cachedEyeOffset = off;
      cachedEyeKey = key;
    }

    // 每帧 animationState.apply 后必须写回 4 根骨骼坐标，防止眼球回弹居中
    if (rightEye) {
      rightEye.x = base.rx + off.dx;
      rightEye.y = base.ry + off.dy;
    }
    if (leftEye) {
      leftEye.x = base.lx + off.dx;
      leftEye.y = base.ly + off.dy;
    }
    if (frontHead) {
      frontHead.x = base.fhx + off.fhDx;
      frontHead.y = base.fhy + off.fhDy;
    }
    if (backHead) {
      backHead.x = base.bhx + off.bhDx;
      backHead.y = base.bhy + off.bhDy;
    }
  }

  function updateEyeLookAt(relX, relY) {
    lastCursorRel = { x: relX, y: relY };
  }

  function playSpineExpression(animName, durationMs = 2800) {
    if (!spineAnimState || !animName) return;
    clearTimeout(expressionTimer);
    eyeControlDisabled = true;
    resetEyeBones();
    try {
      spineAnimState.setAnimation(2, String(animName), false);
    } catch (_) {
      eyeControlDisabled = false;
      return;
    }
    expressionTimer = setTimeout(() => {
      try {
        spineAnimState?.setEmptyAnimation(2, 0.2);
      } catch (_) {}
      eyeControlDisabled = false;
    }, durationMs);
  }

  function mountSpineCharacter(spec) {
    if (!spec) return;
    disposeSpine();
    const mountSeq = spineMountSeq;
    activeCharacterId = spec.id;
    const token = snapshot?.assetToken || "";
    const qs = token ? `?t=${encodeURIComponent(token)}` : "";
    const skelFullUrl = spec.skelUrl + qs;
    const atlasFullUrl = spec.atlasUrl + qs;

    try {
      spinePlayer = new spine.SpinePlayer(spineContainer, {
        skelUrl: skelFullUrl,
        atlasUrl: atlasFullUrl,
        animation: spec.idleAnimationName,
        premultipliedAlpha: true,
        backgroundColor: "#00000000",
        alpha: true,
        showControls: false,
        preserveDrawingBuffer: false,
        // 收紧 SpinePlayer 默认 10% viewport padding，减少人物四周透明内边距
        viewport: {
          padLeft: "2%",
          padRight: "2%",
          padTop: "2%",
          padBottom: "2%",
        },
        success: (instance) => {
          if (mountSeq !== spineMountSeq) {
            return;
          }
          const curTrack = instance.animationState?.getCurrent?.(0);
          if (!curTrack || curTrack.animation?.name !== spec.idleAnimationName) {
            instance.setAnimation(spec.idleAnimationName, true);
          }
          spineSkeleton = instance.skeleton;
          spineAnimState = instance.animationState;

          // 释放已上传 GPU 纹理滞留 CPU 的 5-11MB 解码 PNG 与已解析完的原始 .skel 缓冲（严禁调用 assetManager.remove() 留 null，严禁删除 atlas）
          try {
            if (Array.isArray(instance.context?.restorables)) {
              instance.context.restorables.length = 0;
            }
            const atlasAsset = instance.assetManager?.assets?.[atlasFullUrl];
            if (atlasAsset && Array.isArray(atlasAsset.pages)) {
              for (const page of atlasAsset.pages) {
                const tex = page?.texture;
                const img = tex?._image;
                if (tex && img && typeof img.naturalWidth === "number") {
                  const w = img.naturalWidth || img.width || 0;
                  const h = img.naturalHeight || img.height || 0;
                  tex._image = { width: w, height: h };
                  try {
                    img.src = "";
                  } catch (_) {}
                }
              }
            }
            if (instance.assetManager?.assets) {
              delete instance.assetManager.assets[skelFullUrl];
            }
          } catch (_) {}

          const rightEye = spineSkeleton.findBone(spec.rightEyeBone);
          const leftEye = spineSkeleton.findBone(spec.leftEyeBone);
          const frontHead = spineSkeleton.findBone(spec.frontHeadBone);
          const backHead = spineSkeleton.findBone(spec.backHeadBone);
          const eyeRotationRad = (spec.eyeRotationAngle * Math.PI) / 180;

          boneRig = {
            rightEye,
            leftEye,
            frontHead,
            backHead,
            cosNegRot: Math.cos(-eyeRotationRad),
            sinNegRot: Math.sin(-eyeRotationRad),
            base: {
              rx: rightEye ? rightEye.data.x : 0,
              ry: rightEye ? rightEye.data.y : 0,
              lx: leftEye ? leftEye.data.x : 0,
              ly: leftEye ? leftEye.data.y : 0,
              fhx: frontHead ? frontHead.data.x : 0,
              fhy: frontHead ? frontHead.data.y : 0,
              bhx: backHead ? backHead.data.x : 0,
              bhy: backHead ? backHead.data.y : 0,
            },
          };
          cachedEyeKey = "";

          // 在 animationState.apply 后、updateWorldTransform 前注入缓存眼神坐标，既省掉额外矩阵计算又防止静止停止光标 IPC 后眼球回弹
          const origApply = spineAnimState.apply.bind(spineAnimState);
          spineAnimState.apply = (skeleton) => {
            const res = origApply(skeleton);
            if (skeleton === spineSkeleton && lastCursorRel) {
              applyEyeBonesFromCursor(lastCursorRel.x, lastCursorRel.y);
            }
            return res;
          };

          const canvas = spineContainer.querySelector("canvas");
          if (canvas) {
            canvas.addEventListener("webglcontextlost", (e) => {
              if (mountSeq !== spineMountSeq) {
                return;
              }
              e.preventDefault();
              if (!webglRecoveryPending) {
                webglRecoveryPending = true;
                setTimeout(() => {
                  webglRecoveryPending = false;
                  if (mountSeq !== spineMountSeq) {
                    return;
                  }
                  if (snapshot?.characterSpec) {
                    mountSpineCharacter(snapshot.characterSpec);
                  }
                }, 450);
              }
            });
          }

          const scheduleBlink = () => {
            const waitSec = Math.random() * 3 + 3.2;
            blinkTimer = setTimeout(() => {
              if (mountSeq !== spineMountSeq || !spineAnimState) return;
              if (!document.hidden && snapshot?.config?.enabled !== false && !snapshot?.config?.reducedMotion) {
                try {
                  spineAnimState.setAnimation(1, spec.eyeCloseAnimationName, false);
                  if (Math.random() > 0.52) {
                    spineAnimState.addAnimation(1, spec.eyeCloseAnimationName, false, 0.12);
                  }
                } catch (_) {}
              }
              scheduleBlink();
            }, waitSec * 1000);
          };
          scheduleBlink();
        },
        error: (_inst, reason) => {
          if (mountSeq !== spineMountSeq) return;
          console.error("[ShittimWidget] Spine 加载失败:", reason);
        },
      });

      // 彻底置空 SpinePlayer.setupInput，根治全局 document 匿名 mousemove/touchmove 永久泄漏（每次切角色防泄漏 5-12MB）
      spinePlayer.setupInput = () => {
        spinePlayer.selectedBones = [];
      };

      // 记录 SpinePlayer 挂载的全局 onresize 便于销毁时清理，防闭包泄漏
      spineResizeHandler = window.onresize;

      // showControls=false 时停用隐藏进度条每帧写 style.width，彻底消除 144Hz 强制重排与 DOM 变更风暴
      if (spinePlayer?.timelineSlider) {
        spinePlayer.timelineSlider.setValue = (p) => p;
      }

      // 高刷屏（120Hz/144Hz/240Hz）稳控 60–72 FPS 偶分频 + 隐藏/禁用态真正 0Hz 挂起（单 rafId 锁防双链加速）
      if (spinePlayer && typeof spinePlayer.drawFrame === "function") {
        const playerRef = spinePlayer;
        const origDrawFrame = playerRef.drawFrame.bind(playerRef);
        let lastDrawAt = 0;
        const MIN_FRAME_INTERVAL_MS = 12.5;
        const rafTick = () => {
          spineRafId = 0;
          if (mountSeq !== spineMountSeq || playerRef.stopRequestAnimationFrame) return;
          playerRef.drawFrame(true);
        };
        const isRenderSuspended = () =>
          playerRef.loaded && (document.hidden || snapshot?.config?.enabled === false);

        spineResumeLoop = () => {
          if (mountSeq !== spineMountSeq || playerRef.stopRequestAnimationFrame) return;
          if (isRenderSuspended() || spineRafId) return;
          lastDrawAt = 0;
          if (playerRef.time) {
            playerRef.time.lastTime = Date.now() / 1000;
          }
          spineRafId = requestAnimationFrame(rafTick);
        };

        playerRef.drawFrame = function (requestNextFrame) {
          if (requestNextFrame === void 0) {
            requestNextFrame = true;
          }
          if (mountSeq !== spineMountSeq || this.stopRequestAnimationFrame) {
            return;
          }
          if (isRenderSuspended()) {
            return;
          }
          if (requestNextFrame && !spineRafId) {
            spineRafId = requestAnimationFrame(rafTick);
          }
          if (!this.loaded || requestNextFrame === false) {
            lastDrawAt = performance.now();
            return origDrawFrame(false);
          }
          const now = performance.now();
          if (lastDrawAt > 0 && now - lastDrawAt < MIN_FRAME_INTERVAL_MS) {
            return;
          }
          lastDrawAt = now;
          return origDrawFrame(false);
        };
      }
    } catch (err) {
      console.error("[ShittimWidget] 初始化 SpinePlayer 异常:", err);
    }
  }

  function syncCharacterVisual(forceMount = false) {
    if (!snapshot?.characterSpec) return;
    const spec = snapshot.characterSpec;
    spineContainer.hidden = false;
    if (forceMount || spec.id !== activeCharacterId || !spinePlayer) {
      mountSpineCharacter(spec);
    }
  }

  async function handleCharacterSpeakClick() {
    if (!snapshot?.characterSpec) return;

    // 多开 Harness 时点击角色按概率触发多开专属语音与彩蛋台词（含普拉娜 065/067/066/068）
    if ((snapshot.harnesses?.running?.length || 0) >= 2) {
      try {
        const egg = await api.pickEasterEgg();
        if (egg && (egg.text || egg.line)) {
          await speakEntry(egg, {
            scene: egg.state || "multi_harness",
            playAudio: true,
            interruptHud: true,
          });
          return;
        }
      } catch (_) {}
    }

    await speakScene("click", { playAudio: true, interruptHud: true });
  }

  // ==================== HUD 渲染（严格零重复 3 页） ====================
  function showToast(title, main, detail, meta, ms = 4200, action = null) {
    clearTimeout(toastTimer);
    toastData = { title, main, detail, meta };
    toastAction = action;
    bubbleClosed = false;
    renderHud();
    if (ms > 0) {
      toastTimer = setTimeout(() => {
        toastData = null;
        toastAction = null;
        renderHud();
        armBubbleAutoHide();
      }, ms);
    }
  }

  function getActiveLedgerBucket(filterKey) {
    const l = snapshot?.ledger || {};
    if (filterKey && filterKey !== "all" && l.byHarness && l.byHarness[filterKey]) {
      return l.byHarness[filterKey];
    }
    return l;
  }

  function computeBudgetPct(usedTokens, dailyBudget) {
    const budget = Number(dailyBudget);
    if (!Number.isFinite(budget) || budget <= 0) return null;
    const used = Math.max(0, Number(usedTokens) || 0);
    return Math.round(Math.max(0, Math.min(100, (1 - used / budget) * 100)) * 10) / 10;
  }

  function getAgyQuotaInfo() {
    const cfg = snapshot?.config || {};
    const agyQ = snapshot?.quotaWindows || {};
    const bucket = getActiveLedgerBucket("antigravity");
    const todayTok = bucket.todayTokens?.total ?? 0;
    const weekTok = bucket.weekTokens?.total ?? 0;
    const todaySteps = bucket.todaySteps ?? 0;

    if (cfg.manualQuotaEnabled) {
      return {
        mode: "percent",
        v1: cfg.manualFiveHour,
        v2: cfg.manualWeekly,
        hasSecond: true,
        label1: t("hud.window5h"),
        label2: t("hud.window1w"),
        short1: "5H",
        short2: "1W",
        tag: t("hud.tagManual"),
        todayTok,
        weekTok,
        todaySteps,
        caption: t("hud.capManual"),
      };
    }

    const hasCdpPct =
      agyQ.source === "cdp" && (agyQ.fiveHour !== null || agyQ.weekly !== null);
    if (hasCdpPct) {
      return {
        mode: "percent",
        v1: agyQ.fiveHour,
        v2: agyQ.weekly,
        hasSecond: agyQ.weekly !== null,
        label1: localizeWindowLabel(agyQ.model1Label, "hud.window5h"),
        label2: localizeWindowLabel(agyQ.model2Label, "hud.window1w"),
        short1: "5H",
        short2: "1W",
        tag: agyQ.stale ? t("hud.tagCached") : t("hud.tagSynced"),
        todayTok,
        weekTok,
        todaySteps,
        caption: agyQ.stale ? t("hud.capAgyCached") : t("hud.capAgySynced"),
      };
    }

    const budget = Number(cfg.agyDailyTokenBudget || 0);
    const budgetPct = computeBudgetPct(todayTok, budget);
    if (budgetPct !== null) {
      return {
        mode: "percent",
        v1: budgetPct,
        v2: null,
        hasSecond: false,
        label1: t("hud.budgetLabel", { budget: fmtCompactTok(budget) }),
        label2: "",
        short1: "AGY",
        short2: "",
        tag: t("hud.tagBudget"),
        todayTok,
        weekTok,
        todaySteps,
        caption: t("hud.capBudgetUsed", { used: fmtCompactTok(todayTok) }),
      };
    }

    const cdpOnlineNoCache = agyQ.source === "cdp" && agyQ.online;
    return {
      mode: "summary",
      v1: null,
      v2: null,
      hasSecond: false,
      label1: "",
      label2: "",
      short1: "AGY",
      short2: "",
      tag: cdpOnlineNoCache ? t("hud.tagPendingRefresh") : t("hud.tagLocalStats"),
      todayTok,
      weekTok,
      todaySteps,
      caption: cdpOnlineNoCache ? t("hud.capCdpReady") : t("hud.capCdpMissing"),
    };
  }

  function getCodexQuotaInfo() {
    const cfg = snapshot?.config || {};
    const codexQ = snapshot?.codexQuota || {};
    const bucket = getActiveLedgerBucket("codex");
    const todayTok = bucket.todayTokens?.total ?? 0;
    const weekTok = bucket.weekTokens?.total ?? 0;
    const todaySteps = bucket.todaySteps ?? 0;
    const hasLimits = codexQ.fiveHour !== null || codexQ.weekly !== null;

    if (hasLimits) {
      return {
        mode: "percent",
        v1: codexQ.fiveHour ?? null,
        v2: codexQ.weekly ?? null,
        hasSecond: codexQ.weekly !== null,
        label1: localizeWindowLabel(codexQ.model1Label, "hud.window5h"),
        label2: localizeWindowLabel(codexQ.model2Label, "hud.window1w"),
        short1: "5H",
        short2: "1W",
        tag: t("hud.tagSynced"),
        todayTok,
        weekTok,
        todaySteps,
        caption: t("hud.capCodexSynced"),
      };
    }

    const budget = Number(cfg.codexDailyTokenBudget || 0);
    const budgetPct = computeBudgetPct(todayTok, budget);
    if (budgetPct !== null) {
      return {
        mode: "percent",
        v1: budgetPct,
        v2: null,
        hasSecond: false,
        label1: t("hud.budgetLabel", { budget: fmtCompactTok(budget) }),
        label2: "",
        short1: "CDX",
        short2: "",
        tag: t("hud.tagBudget"),
        todayTok,
        weekTok,
        todaySteps,
        caption: t("hud.capBudgetUsed", { used: fmtCompactTok(todayTok) }),
      };
    }

    return {
      mode: "summary",
      v1: null,
      v2: null,
      hasSecond: false,
      label1: "",
      label2: "",
      short1: "CDX",
      short2: "",
      tag: t("hud.tagLocalStats"),
      todayTok,
      weekTok,
      todaySteps,
      caption: t("hud.capCodexLocal"),
    };
  }

  function setProgressVisual(trackId, fillId, pctId, val) {
    const lvl = levelOf(val);
    const known = lvl !== "unknown";
    $(pctId).textContent = known ? `${Math.round(val)}%` : "—";
    $(pctId).dataset.level = lvl;
    $(trackId).dataset.level = lvl;
    $(fillId).style.width = known ? `${val}%` : "100%";
  }

  function renderHud() {
    if (!snapshot) return;
    const cfg = snapshot.config;
    const spec = snapshot.characterSpec;

    const nextTheme = spec?.themeVariant === "night" ? "night" : "day";
    if (nextTheme !== lastThemeAttr) {
      lastThemeAttr = nextTheme;
      document.documentElement.setAttribute("data-theme", nextTheme);
    }
    const nextCharW = `${cfg.scale || 210}px`;
    if (nextCharW !== lastCharWidthCss) {
      lastCharWidthCss = nextCharW;
      rootEl.style.setProperty("--char-width", nextCharW);
    }
    const nextState = snapshot.state || "idle";
    if (nextState !== lastStateAttr) {
      lastStateAttr = nextState;
      rootEl.dataset.state = nextState;
    }
    const nextReduced = String(Boolean(cfg.reducedMotion));
    if (nextReduced !== lastReducedMotionAttr) {
      lastReducedMotionAttr = nextReduced;
      rootEl.dataset.reducedMotion = nextReduced;
    }
    syncStageDimensions();

    const runningList = snapshot.harnesses?.running || [];

    // 状态小徽章
    const dot = $("statusDot");
    if (snapshot.state === "thinking") {
      dot.hidden = false;
      dot.dataset.kind = "thinking";
      dot.textContent = t("hud.statusThinking");
    } else if (snapshot.state === "warning") {
      dot.hidden = false;
      dot.dataset.kind = "warning";
      dot.textContent = t("hud.statusLowQuota");
    } else if (snapshot.state === "error") {
      dot.hidden = false;
      dot.dataset.kind = "error";
      dot.textContent = t("hud.statusError");
    } else if (runningList.length >= 2) {
      dot.hidden = false;
      dot.dataset.kind = "thinking";
      dot.textContent = t("hud.statusParallel", { count: runningList.length });
    } else {
      dot.hidden = true;
    }

    // 底部常驻紧凑条：关闭时跳过隐藏 DOM 写入
    const showCompact = Boolean(cfg.compactBarVisible);
    compactBar.hidden = !showCompact;
    if (showCompact) {
      const activeH =
        selectedHarness !== "all"
          ? selectedHarness
          : snapshot.harnesses?.active || "antigravity";

      if (activeH === "deepseek") {
        $("compactQuotaWrap").hidden = true;
        $("compactTextOnly").hidden = false;
        const dshBucket = getActiveLedgerBucket("deepseek");
        $("compactTextBadge").textContent = "DSH";
        $("compactTextVal").textContent = t("hud.todayShort", {
          today: fmtCompactTok(dshBucket.todayTokens?.total ?? 0),
        });
      } else {
        const qInfo = activeH === "codex" ? getCodexQuotaInfo() : getAgyQuotaInfo();
        if (qInfo.mode === "percent") {
          $("compactQuotaWrap").hidden = false;
          $("compactTextOnly").hidden = true;
          $("compactName1").textContent = qInfo.short1;
          setProgressVisual("compactTrack1", "compactFill1", "compactPct1", qInfo.v1);
          $("compactDivider").hidden = !qInfo.hasSecond;
          $("compactPill2").hidden = !qInfo.hasSecond;
          if (qInfo.hasSecond) {
            $("compactName2").textContent = qInfo.short2;
            setProgressVisual("compactTrack2", "compactFill2", "compactPct2", qInfo.v2);
          }
        } else {
          $("compactQuotaWrap").hidden = true;
          $("compactTextOnly").hidden = false;
          $("compactTextBadge").textContent = activeH === "codex" ? "Codex" : "AGY";
          $("compactTextVal").textContent = t("hud.todayShort", {
            today: fmtCompactTok(qInfo.todayTok),
          });
        }
      }
    }

    // 顶部 3 页 HUD 面板显隐
    setBubbleVisible(!bubbleClosed && Boolean(cfg.bubbleEnabled));
    if (bubbleClosed && !toastData) {
      return;
    }
    // 三端筛选标签高亮与在线绿点（仅在 HUD 展开时更新）
    document.querySelectorAll("#harnessFilterBar .harness-tab").forEach((btn) => {
      const h = btn.dataset.harness;
      btn.classList.toggle("active", h === selectedHarness);
      btn.dataset.running = String(h === "all" ? runningList.length > 0 : runningList.includes(h));
    });
    $("hudBadge").textContent = spec?.englishName || "A.R.O.N.A";
    $("hudPageNum").textContent = `${PAGES.indexOf(selectedPage) + 1}/${PAGES.length}`;

    for (const pid of ["pageQuota", "pageUsage", "pageLatest", "pageToast"]) {
      $(pid).hidden = true;
    }

    if (toastData) {
      $("hudTitle").textContent = toastData.title;
      $("pageToast").hidden = false;
      $("pageToast").classList.toggle("clickable", Boolean(toastAction));
      $("toastMain").textContent = toastData.main || "";
      $("toastDetail").textContent = toastData.detail || "";
      $("toastMeta").textContent = toastData.meta || "";
      schedulePopoverAvoidance();
      return;
    }

    if (selectedPage === "quota") {
      $("pageQuota").hidden = false;
      const agy = getAgyQuotaInfo();
      const codex = getCodexQuotaInfo();

      const renderOverviewGroup = (prefix, info) => {
        $(`${prefix}Src`).textContent = info.tag;
        if (info.mode === "percent") {
          $(`${prefix}Bars`).hidden = false;
          $(`${prefix}Summary`).hidden = true;
          $(`${prefix}L1`).textContent = fmtShortModel(info.short1, t("hud.shortRemain"));
          setProgressVisual(`${prefix}T1`, `${prefix}F1`, `${prefix}P1`, info.v1);
          $(`${prefix}Row2`).hidden = !info.hasSecond;
          if (info.hasSecond) {
            $(`${prefix}L2`).textContent = fmtShortModel(info.short2, "1W");
            setProgressVisual(`${prefix}T2`, `${prefix}F2`, `${prefix}P2`, info.v2);
          }
        } else {
          $(`${prefix}Bars`).hidden = true;
          $(`${prefix}Summary`).hidden = false;
          $(`${prefix}SumLeft`).textContent = t("hud.todayStepsShort", {
            today: fmtCompactTok(info.todayTok),
            steps: info.todaySteps,
          });
          $(`${prefix}SumRight`).textContent = t("hud.weekShort", {
            week: fmtCompactTok(info.weekTok),
          });
        }
      };

      if (selectedHarness === "all") {
        $("hudTitle").textContent = t("hud.titleQuotaOverview");
        $("quotaOverview").hidden = false;
        $("quotaSingle").hidden = true;
        $("quotaNoPlan").hidden = true;

        renderOverviewGroup("ovAgy", agy);
        renderOverviewGroup("ovCodex", codex);

        $("quotaCaption").textContent = t("hud.capOverviewHint");
      } else if (selectedHarness === "deepseek") {
        const dshBucket = getActiveLedgerBucket("deepseek");
        $("hudTitle").textContent = t("hud.titleDshBilling");
        $("quotaOverview").hidden = true;
        $("quotaSingle").hidden = true;
        $("quotaNoPlan").hidden = false;
        $("quotaDshLive").textContent = t("hud.dshLive", {
          today: fmtCompactTok(dshBucket.todayTokens?.total ?? 0),
          steps: dshBucket.todaySteps || 0,
        });
        $("quotaCaption").textContent = "";
      } else {
        const q = selectedHarness === "codex" ? codex : agy;
        $("hudTitle").textContent =
          q.mode === "percent" ? t("hud.titleQuota") : t("hud.titleLiveSummary");
        $("quotaOverview").hidden = true;
        $("quotaSingle").hidden = false;
        $("quotaNoPlan").hidden = true;

        if (q.mode === "percent") {
          $("quotaSingleBars").hidden = false;
          $("quotaSingleSummary").hidden = true;
          $("quotaLabel1").textContent = q.label1;
          setProgressVisual("quotaTrack1", "quotaFill1", "quotaPct1", q.v1);
          $("quotaItem2").hidden = !q.hasSecond;
          if (q.hasSecond) {
            $("quotaLabel2").textContent = q.label2;
            setProgressVisual("quotaTrack2", "quotaFill2", "quotaPct2", q.v2);
          }
        } else {
          $("quotaSingleBars").hidden = true;
          $("quotaSingleSummary").hidden = false;
          $("quotaSingleBig").textContent = `${fmtCompactTok(q.todayTok)} tok`;
          $("quotaSingleSub").textContent = t("hud.singleSub", {
            steps: q.todaySteps,
            week: fmtCompactTok(q.weekTok),
          });
        }
        $("quotaCaption").textContent = q.caption;
      }
    } else if (selectedPage === "usage") {
      const bucket = getActiveLedgerBucket(selectedHarness);
      const tag = getHarnessLabel(selectedHarness);
      const periodMeta = {
        today: {
          title: t("hud.usageToday", { tag }),
          tokens: bucket.todayTokens,
          steps: bucket.todaySteps,
          cost: bucket.todayCost,
          hit: bucket.todayCacheHitRate,
        },
        week: {
          title: t("hud.usageWeek", { tag }),
          tokens: bucket.weekTokens,
          steps: bucket.weekSteps,
          cost: bucket.weekCost,
          hit: bucket.weekCacheHitRate,
        },
        month: {
          title: t("hud.usageMonth", { tag }),
          tokens: bucket.monthTokens,
          steps: bucket.monthSteps,
          cost: bucket.monthCost,
          hit: bucket.monthCacheHitRate,
        },
      }[usagePeriod];

      $("hudTitle").textContent = t("hud.titleUsage");
      $("pageUsage").hidden = false;
      $("usagePeriodLabel").textContent = periodMeta.title;
      $("usageSteps").textContent = t("hud.stepsCount", { steps: periodMeta.steps || 0 });
      $("usageTotal").textContent = `${fmtNum(periodMeta.tokens?.total)} tok`;
      $("usageDetail").textContent = t("hud.usageDetail", {
        cost: fmtCost(periodMeta.cost),
        hit: fmtHit(periodMeta.hit),
      });
      $("usageBreakdown").textContent = t("hud.usageBreakdown", {
        prompt: fmtNum(periodMeta.tokens?.prompt),
        cache: fmtNum(periodMeta.tokens?.cache),
        output: fmtNum(periodMeta.tokens?.output),
      });
    } else {
      const bucket = getActiveLedgerBucket(selectedHarness);
      const r = bucket.latest;
      $("hudTitle").textContent = t("hud.titleRuntime");
      $("pageLatest").hidden = false;
      $("rtAgy").classList.toggle("online", runningList.includes("antigravity"));
      $("rtCodex").classList.toggle("online", runningList.includes("codex"));
      $("rtDsh").classList.toggle("online", runningList.includes("deepseek"));
      $("latestTotal").textContent = r ? `${fmtNum(r.tokens?.total)} tok` : "—";
      $("latestDetail").textContent = r
        ? t("hud.latestDetail", {
            harness: getHarnessLabel(r.harness),
            input: fmtNum(r.tokens?.input),
            output: fmtNum(r.tokens?.output),
          })
        : t("hud.latestEmpty");
      $("latestMeta").textContent = r
        ? t("hud.latestTime", { time: new Date(r.timestamp).toLocaleTimeString() })
        : t("hud.latestPrivacy");
    }
    schedulePopoverAvoidance();
  }

  function switchPage(delta) {
    toastData = null;
    bubbleClosed = false;
    const idx = (PAGES.indexOf(selectedPage) + delta + PAGES.length) % PAGES.length;
    selectedPage = PAGES[idx];
    usagePeriod = "today";
    void api.updateConfig({ bubblePage: selectedPage });
    armBubbleAutoHide();
    renderHud();
    if (next.config?.enabled !== false && !document.hidden && spineResumeLoop) {
      spineResumeLoop();
    }
  }

  function toggleHudPanel() {
    if (!snapshot) return;
    bubbleClosed = !bubbleClosed;
    if (!bubbleClosed) {
      toastData = null;
      if (!snapshot.config.bubbleEnabled) {
        void api.updateConfig({ bubbleEnabled: true });
      }
      armBubbleAutoHide();
    } else {
      clearTimeout(autoHideTimer);
    }
    renderHud();
    if (next.config?.enabled !== false && !document.hidden && spineResumeLoop) {
      spineResumeLoop();
    }
  }

  // ==================== DOM 事件绑定 ====================
  document.querySelectorAll("#harnessFilterBar .harness-tab").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      toastData = null;
      toastAction = null;
      selectedHarness = btn.dataset.harness || "all";
      void api.updateConfig({ activeHarnessFilter: selectedHarness });
      armBubbleAutoHide();
      renderHud();
    });
  });

  $("pageUsage").addEventListener("click", (e) => {
    e.stopPropagation();
    const nextIdx = (USAGE_PERIODS.indexOf(usagePeriod) + 1) % USAGE_PERIODS.length;
    usagePeriod = USAGE_PERIODS[nextIdx];
    armBubbleAutoHide();
    renderHud();
    if (next.config?.enabled !== false && !document.hidden && spineResumeLoop) {
      spineResumeLoop();
    }
  });

  $("pageToast").addEventListener("click", (e) => {
    if (!toastAction) return;
    e.stopPropagation();
    const fn = toastAction;
    toastAction = null;
    fn();
  });

  $("btnPrevPage").addEventListener("click", (e) => {
    e.stopPropagation();
    switchPage(-1);
  });
  $("btnNextPage").addEventListener("click", (e) => {
    e.stopPropagation();
    switchPage(1);
  });
  $("btnCloseBubble").addEventListener("click", (e) => {
    e.stopPropagation();
    clearTimeout(autoHideTimer);
    bubbleClosed = true;
    renderHud();
    if (next.config?.enabled !== false && !document.hidden && spineResumeLoop) {
      spineResumeLoop();
    }
  });
  $("btnRefresh").addEventListener("click", async (e) => {
    e.stopPropagation();
    showToast(
      t("hud.toastRefreshingTitle"),
      t("hud.toastRefreshingMain"),
      t("hud.toastRefreshingDetail"),
      "",
      0
    );
    const [, qRes] = await Promise.all([api.refreshLogs(), api.refreshQuota()]);
    showToast(
      qRes?.ok ? t("hud.toastDoneTitle") : t("hud.toastHintTitle"),
      qRes?.ok ? t("hud.toastSyncedMain") : t("hud.toastUnavailableMain"),
      qRes?.message || "",
      "",
      3200
    );
  });

  compactBar.addEventListener("click", () => {
    const activeH =
      selectedHarness !== "all"
        ? selectedHarness
        : snapshot?.harnesses?.active || "antigravity";
    // DSH 无 Token Plan，点底部条直达第 2 页「Token 用量」；AGY/Codex 直达第 1 页「剩余额度」
    selectedPage = activeH === "deepseek" ? "usage" : "quota";
    toggleHudPanel();
  });

  bubbleEl.addEventListener("pointerenter", () => clearTimeout(autoHideTimer));
  bubbleEl.addEventListener("pointerleave", () => armBubbleAutoHide());

  speechBubbleEl.addEventListener("pointerenter", () => {
    speechHovering = true;
    if (speechHideTimer) {
      clearTimeout(speechHideTimer);
      speechHideTimer = null;
      const elapsed = Date.now() - speechArmedAt;
      speechRemainMs = Math.max(1200, speechRemainMs - elapsed);
    }
  });
  speechBubbleEl.addEventListener("pointerleave", () => {
    speechHovering = false;
    if (speechOpen) {
      armSpeechHide(speechRemainMs);
    }
  });
  speechBubbleEl.addEventListener("click", (e) => {
    e.stopPropagation();
    hideSpeechBubble();
  });

  window.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    api.sendCommand("context-menu");
  });

  // 拖拽 + 单击纯表情/语音反馈（取消点击缩小）+ 双击展开详细面板 + 摸头
  stageWrap.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    pointerState = {
      id: e.pointerId,
      x: e.screenX,
      y: e.screenY,
      moved: false,
    };
    stageWrap.setPointerCapture(e.pointerId);
    void api.pointer({ action: "down", point: { x: e.screenX, y: e.screenY } });
  });

  stageWrap.addEventListener("pointermove", (e) => {
    if (pointerState) {
      if (Math.hypot(e.screenX - pointerState.x, e.screenY - pointerState.y) > 7) {
        pointerState.moved = true;
      }
      pendingDragPoint = { x: e.screenX, y: e.screenY };
      if (!dragMoveRaf) {
        dragMoveRaf = window.requestAnimationFrame(() => {
          dragMoveRaf = 0;
          if (!pointerState || !pendingDragPoint) return;
          const pt = pendingDragPoint;
          pendingDragPoint = null;
          void api.pointer({ action: "move", point: pt });
        });
      }
      return;
    }
    const now = Date.now();
    hoverCount = now - hoverTime < 260 ? hoverCount + 1 : 1;
    hoverTime = now;
    if (hoverCount > 15 && now - lastPetAt > 10000) {
      hoverCount = 0;
      lastPetAt = now;
      void api.pointer({ action: "pet" });
      void speakScene("petting", { playAudio: true, interruptHud: true });
    }
  });

  stageWrap.addEventListener("dblclick", (e) => {
    e.stopPropagation();
    toggleHudPanel();
  });

  async function releasePointer(cancelled = false) {
    if (!pointerState) return;
    if (dragMoveRaf) {
      window.cancelAnimationFrame(dragMoveRaf);
      dragMoveRaf = 0;
    }
    if (!cancelled && pendingDragPoint) {
      const lastPt = pendingDragPoint;
      pendingDragPoint = null;
      await api.pointer({ action: "move", point: lastPt }).catch(() => {});
    } else {
      pendingDragPoint = null;
    }
    const prev = pointerState;
    pointerState = null;
    const res = await api.pointer({ action: cancelled ? "cancel" : "up" });
    if (!cancelled && !prev.moved && !res?.moved) {
      void handleCharacterSpeakClick();
    }
  }

  stageWrap.addEventListener("pointerup", () => {
    void releasePointer(false);
  });
  stageWrap.addEventListener("pointercancel", () => {
    void releasePointer(true);
  });
  stageWrap.addEventListener("lostpointercapture", () => {
    void releasePointer(true);
  });
  window.addEventListener("blur", () => {
    void releasePointer(true);
  });

  stageWrap.addEventListener("keydown", (e) => {
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      void handleCharacterSpeakClick();
    }
  });

  if (typeof ResizeObserver === "function") {
    const layoutObserver = new ResizeObserver(() => schedulePopoverAvoidance());
    layoutObserver.observe(stageWrap);
    layoutObserver.observe(compactBar);
    layoutObserver.observe(bubbleEl);
    layoutObserver.observe(speechBubbleEl);
  }
  window.addEventListener("resize", () => {
    cachedSpineRect = null;
    cachedEyeKey = "";
    schedulePopoverAvoidance();
  });
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && spineResumeLoop) {
      spineResumeLoop();
    }
  });

  // 透明窗口精准穿透命中检测（Tauri 下穿透已由 Rust 端矩形表统一接管，跳过多余 closest 遍历）
  window.addEventListener("mousemove", (e) => {
    if (!api.isTauriBridge) {
      const active = Boolean(e.target && e.target.closest && e.target.closest(".interactive"));
      if (lastHit !== active) {
        lastHit = active;
        api.setInteractiveHit(active);
      }
    }
    updateEyeLookAt(e.clientX, e.clientY);
  });
  if (!api.isTauriBridge) {
    window.addEventListener("mouseleave", () => {
      if (lastHit !== false) {
        lastHit = false;
        api.setInteractiveHit(false);
      }
    });
  }

  // ==================== 主进程推送订阅 ====================
  let lastAppliedUiLang = null;

  function syncUiLanguage(langCode) {
    if (!i18n) return;
    const nextLang = i18n.setLang(langCode || "zh");
    if (nextLang !== lastAppliedUiLang) {
      lastAppliedUiLang = nextLang;
      document.title = t("app.widgetTitle");
      i18n.applyDom(document);
    }
  }

  function applySnapshot(next) {
    if (!next) return;
    const prevCharId = activeCharacterId;
    const prevState = snapshot?.state;
    const prevPersistent = snapshot?.persistentState;
    const prevDialogueLang = snapshot?.dialogueLang;
    const prevIdleChatter = snapshot?.config?.idleChatterEnabled;
    syncUiLanguage(next.uiLang || next.systemUiLang || "zh");

    if (snapshot && (!next.config.voiceEnabled || next.config.voiceVolume === 0)) {
      VoiceAudio.suspendAndClear();
    }
    if (!next.config?.eyeTrackingEnabled || next.config?.reducedMotion) {
      if (lastCursorRel) {
        lastCursorRel = null;
        resetEyeBones();
      }
    }
    snapshot = next;
    if (next.placement) {
      placementMetrics = next.placement;
    }
    if (next.config?.bubblePage && PAGES.includes(next.config.bubblePage)) {
      selectedPage = next.config.bubblePage;
    }
    if (next.config?.activeHarnessFilter) {
      selectedHarness = next.config.activeHarnessFilter;
    }

    const charChanged = Boolean(next.characterSpec && next.characterSpec.id !== prevCharId);
    if (charChanged) {
      // 角色变化时立即掐断旧角色语音与气泡，防止串台
      if (prevCharId) {
        VoiceAudio.stop();
        hideSpeechBubble(true);
      }
      syncCharacterVisual(true);
    } else {
      syncCharacterVisual(false);
      if (next.state && next.state !== prevState) {
        const anim = next.characterSpec?.stateAnimations?.[next.state];
        if (anim) {
          playCharacterExpression(anim, next.state, 2200);
        }
      }
    }

    if (prevDialogueLang && next.dialogueLang !== prevDialogueLang) {
      refreshOpenSpeechLanguage();
    }

    if (prevIdleChatter !== next.config?.idleChatterEnabled || !idleChatterTimer) {
      scheduleIdleChatter();
    }

    if (!hasGreetedStartup) {
      hasGreetedStartup = true;
      startupGreetPending = true;
      clearTimeout(startupGreetTimer);
      startupGreetTimer = setTimeout(() => {
        startupGreetPending = false;
        void speakScene("startup", { playAudio: true, interruptHud: false });
      }, 700);
    } else if (charChanged && prevCharId) {
      // 若首次开机问候尚未触发，顺延改由最新角色完成这唯一一次问候；运行中自动换人则静默无缝切换
      if (startupGreetPending) {
        clearTimeout(startupGreetTimer);
        startupGreetTimer = setTimeout(() => {
          startupGreetPending = false;
          void speakScene("startup", { playAudio: true, interruptHud: false });
        }, 420);
      }
    } else if (prevPersistent && next.persistentState !== prevPersistent) {
      if (
        next.persistentState === "thinking" ||
        next.persistentState === "warning" ||
        next.persistentState === "error"
      ) {
        void speakScene(next.persistentState, {
          playAudio: true,
          respectCooldown: true,
          interruptHud: false,
        });
      }
    }

    renderHud();
    if (next.config?.enabled !== false && !document.hidden && spineResumeLoop) {
      spineResumeLoop();
    }
  }

  api.onSnapshot((data) => applySnapshot(data));
  if (typeof api.onPlacement === "function") {
    api.onPlacement((metrics) => {
      if (!metrics) return;
      placementMetrics = metrics;
      schedulePopoverAvoidance();
    });
  }
  api.onCursor((pos) => {
    if (pos && typeof pos.x === "number" && typeof pos.y === "number") {
      updateEyeLookAt(pos.x, pos.y);
    }
  });
  api.onStep((step) => {
    if (!snapshot?.config?.turnNotifyEnabled || !step) return;
    void speakScene("success", {
      playAudio: true,
      respectCooldown: true,
      interruptHud: false,
    });
    if (!bubbleClosed && snapshot.config.bubbleEnabled) {
      const hName = getHarnessLabel(step.harness);
      showToast(
        t("hud.toastStepDone", { harness: hName }),
        `${fmtNum(step.tokens?.total)} tok`,
        t("hud.toastStepTokens", {
          input: fmtNum(step.tokens?.input),
          output: fmtNum(step.tokens?.output),
        }),
        "",
        snapshot.config.bubbleAutoHideMs || 4500
      );
    }
  });
  api.onEasterEgg((egg) => {
    if (!egg) return;
    void speakEntry(egg, {
      scene: egg.state || "multi_harness",
      playAudio: true,
      interruptHud: false,
    });
  });
  api.onUpdateReady((info) => {
    if (!info?.version) return;
    showToast(
      t("hud.toastUpdateTitle"),
      t("hud.toastUpdateMain", { version: info.version }),
      info.notes || t("hud.toastUpdateDetail"),
      "",
      12000,
      () => api.sendCommand("relaunch-update")
    );
  });
  api.onRecoverWebgl(() => {
    if (snapshot?.characterSpec) {
      mountSpineCharacter(snapshot.characterSpec);
    }
  });

  window.addEventListener("beforeunload", () => {
    VoiceAudio.stop();
    disposeSpine();
    clearTimeout(toastTimer);
    clearTimeout(autoHideTimer);
    clearTimeout(hideAnimTimer);
    clearTimeout(speechHideTimer);
    clearTimeout(speechAnimTimer);
    clearTimeout(idleChatterTimer);
    clearTimeout(startupGreetTimer);
  });

  const initial = await api.getSnapshot();
  applySnapshot(initial);
})();
