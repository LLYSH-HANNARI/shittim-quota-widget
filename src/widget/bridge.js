"use strict";

/**
 * 什亭额度挂件 Tauri v2 前端桥接层
 *
 * 封装 window.shittimWidgetApi，并实时向 Rust 上报可见交互区域矩形表，
 * 配合 Rust 端 30ms GetCursorPos 轮询实现零全局钩子的精准透明穿透与移回恢复。
 */
(() => {
  if (window.shittimWidgetApi) return;

  const tauri = window.__TAURI__;
  const invoke = tauri?.core?.invoke;
  const listen = tauri?.event?.listen;
  if (typeof invoke !== "function" || typeof listen !== "function") {
    return;
  }

  function onChannel(channel, listener) {
    if (typeof listener !== "function") return () => {};
    let disposed = false;
    let unlistenFn = null;
    listen(channel, (event) => {
      if (!disposed) {
        listener(event?.payload);
      }
    })
      .then((unlisten) => {
        if (disposed) {
          unlisten();
        } else {
          unlistenFn = unlisten;
        }
      })
      .catch(() => {});

    return () => {
      disposed = true;
      if (typeof unlistenFn === "function") {
        unlistenFn();
        unlistenFn = null;
      }
    };
  }

  window.shittimWidgetApi = {
    getSnapshot: () => invoke("get_snapshot"),
    updateConfig: (partial) => invoke("update_config", { partial }),
    pointer: (payload) => invoke("pointer_event", { payload }),
    refreshQuota: () => invoke("refresh_quota"),
    refreshLogs: () => invoke("refresh_logs"),
    pickEasterEgg: () => invoke("pick_easter_egg"),
    // Tauri v2 穿透由下方动态交互矩形表 + Rust 30ms GetCursorPos 统一裁决
    isTauriBridge: true,
    setInteractiveHit: () => {},
    sendCommand: (command, arg) => {
      void invoke("send_command", { command, arg: arg ?? null });
    },
    onSnapshot: (fn) => onChannel("shittim-widget:snapshot", fn),
    onStep: (fn) => onChannel("shittim-widget:step", fn),
    onCursor: (fn) => onChannel("shittim-widget:cursor", fn),
    onRecoverWebgl: (fn) => onChannel("shittim-widget:recover-webgl", fn),
    onEasterEgg: (fn) => onChannel("shittim-widget:easter-egg", fn),
    onUpdateReady: (fn) => onChannel("shittim-widget:update-ready", fn),
    onPlacement: (fn) => onChannel("shittim-widget:placement", fn),
    reportAnchorRect: () => schedulePushHitRects(),
  };

  // ==================== 动态交互矩形表同步（驱动 Windows 无钩子透明穿透） ====================
  let lastSerialized = "";
  let syncRaf = 0;
  let cachedInteractiveNodes = [];
  let cachedStageEl = null;
  let cachedCompactEl = null;

  function collectHitAndAnchorSinglePass() {
    const rects = [];
    let stageRect = null;
    let compactRect = null;

    for (let i = 0; i < cachedInteractiveNodes.length; i += 1) {
      const el = cachedInteractiveNodes[i];
      if (!el || el.hidden) continue;
      const cs = window.getComputedStyle(el);
      const isOpeningPopover = el.dataset.open === "true";
      if (
        cs.display === "none" ||
        cs.visibility === "hidden" ||
        cs.pointerEvents === "none" ||
        (!isOpeningPopover && parseFloat(cs.opacity || "1") <= 0.05)
      ) {
        continue;
      }
      const r = el.getBoundingClientRect();
      if (r.width <= 1 || r.height <= 1) continue;
      rects.push({
        x: Math.round(r.x),
        y: Math.round(r.y),
        width: Math.round(r.width),
        height: Math.round(r.height),
      });
      if (el === cachedStageEl) stageRect = r;
      else if (el === cachedCompactEl) compactRect = r;
    }

    if (!stageRect && cachedStageEl && !cachedStageEl.hidden) {
      const sr = cachedStageEl.getBoundingClientRect();
      if (sr.width > 1 && sr.height > 1) stageRect = sr;
    }

    let anchor = null;
    if (stageRect) {
      let left = stageRect.left;
      let top = stageRect.top;
      let right = stageRect.right;
      let bottom = stageRect.bottom;
      if (compactRect) {
        left = Math.min(left, compactRect.left);
        top = Math.min(top, compactRect.top);
        right = Math.max(right, compactRect.right);
        bottom = Math.max(bottom, compactRect.bottom);
      }
      anchor = {
        x: Math.round(left),
        y: Math.round(top),
        width: Math.round(right - left),
        height: Math.round(bottom - top),
      };
    }

    return { rects, anchor };
  }

  function pushHitRectsNow() {
    syncRaf = 0;
    const { rects, anchor } = collectHitAndAnchorSinglePass();
    const key = JSON.stringify({ rects, anchor });
    if (key === lastSerialized) return;
    lastSerialized = key;
    void invoke("update_hit_rects", { rects, anchor }).catch(() => {});
  }

  function schedulePushHitRects() {
    if (syncRaf) return;
    syncRaf = window.requestAnimationFrame(pushHitRectsNow);
  }

  function installRectObservers() {
    const root = document.getElementById("widgetRoot") || document.body;
    if (!root) return;

    cachedInteractiveNodes = Array.from(document.querySelectorAll(".interactive"));
    cachedStageEl = document.getElementById("stageWrap");
    cachedCompactEl = document.getElementById("compactBar");

    // 仅观察根节点与可见交互元素自身属性，禁止 subtree 监听 #spineContainer 内部高频 DOM 变更
    const mo = new MutationObserver(schedulePushHitRects);
    const attrOpts = {
      attributes: true,
      attributeFilter: ["class", "style", "hidden", "data-popover-side", "data-open"],
    };
    mo.observe(root, attrOpts);

    cachedInteractiveNodes.forEach((el) => {
      mo.observe(el, attrOpts);
      el.addEventListener("transitionend", schedulePushHitRects);
      el.addEventListener("transitioncancel", schedulePushHitRects);
    });

    if (typeof ResizeObserver === "function") {
      const ro = new ResizeObserver(schedulePushHitRects);
      ro.observe(root);
      cachedInteractiveNodes.forEach((el) => ro.observe(el));
    }

    window.addEventListener("resize", schedulePushHitRects);
    window.addEventListener("shittim-layout-changed", schedulePushHitRects);
    // 保留 15s 低频兜底同步，防范极端 DPI/字体切换竞态
    setInterval(() => {
      if (!document.hidden) pushHitRectsNow();
    }, 15000);
    schedulePushHitRects();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", installRectObservers, { once: true });
  } else {
    installRectObservers();
  }
})();
