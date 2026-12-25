"use strict";

/**
 * 什亭额度挂件双运行时桥接层（Electron 原样透传 / Tauri v2 自动适配）
 *
 * - Electron 环境下 window.shittimWidgetApi 已由 preload.js 注入，本脚本直接静默退出；
 * - Tauri v2 环境下自动封装同名 shittimWidgetApi，并实时向 Rust 上报可见交互区域矩形表
 *   （配合 Rust 端 30ms GetCursorPos 轮询实现零全局钩子的精准透明穿透与移回恢复）。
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

  function collectVisibleInteractiveRects() {
    const nodes = document.querySelectorAll(".interactive");
    const rects = [];
    for (const el of nodes) {
      if (el.hidden) continue;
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
    }
    return rects;
  }

  function collectAnchorRect() {
    const stage = document.getElementById("stageWrap");
    if (!stage || stage.hidden) return null;
    const sr = stage.getBoundingClientRect();
    if (sr.width <= 1 || sr.height <= 1) return null;
    let left = sr.left;
    let top = sr.top;
    let right = sr.right;
    let bottom = sr.bottom;

    const compact = document.getElementById("compactBar");
    if (compact && !compact.hidden) {
      const cs = window.getComputedStyle(compact);
      if (cs.display !== "none" && cs.visibility !== "hidden") {
        const cr = compact.getBoundingClientRect();
        if (cr.width > 1 && cr.height > 1) {
          left = Math.min(left, cr.left);
          top = Math.min(top, cr.top);
          right = Math.max(right, cr.right);
          bottom = Math.max(bottom, cr.bottom);
        }
      }
    }

    return {
      x: Math.round(left),
      y: Math.round(top),
      width: Math.round(right - left),
      height: Math.round(bottom - top),
    };
  }

  function pushHitRectsNow() {
    syncRaf = 0;
    const rects = collectVisibleInteractiveRects();
    const anchor = collectAnchorRect();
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

    // 仅观察根节点与可见交互元素自身属性，禁止 subtree 监听 #spineContainer 内部高频 DOM 变更
    const mo = new MutationObserver(schedulePushHitRects);
    const attrOpts = {
      attributes: true,
      attributeFilter: ["class", "style", "hidden", "data-popover-side", "data-open"],
    };
    mo.observe(root, attrOpts);

    const interactiveNodes = document.querySelectorAll(".interactive");
    interactiveNodes.forEach((el) => {
      mo.observe(el, attrOpts);
      el.addEventListener("transitionend", schedulePushHitRects);
      el.addEventListener("transitioncancel", schedulePushHitRects);
    });

    if (typeof ResizeObserver === "function") {
      const ro = new ResizeObserver(schedulePushHitRects);
      ro.observe(root);
      interactiveNodes.forEach((el) => ro.observe(el));
    }

    window.addEventListener("resize", schedulePushHitRects);
    window.addEventListener("shittim-layout-changed", schedulePushHitRects);
    setInterval(() => {
      if (!document.hidden) pushHitRectsNow();
    }, 2000);
    schedulePushHitRects();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", installRectObservers, { once: true });
  } else {
    installRectObservers();
  }
})();
