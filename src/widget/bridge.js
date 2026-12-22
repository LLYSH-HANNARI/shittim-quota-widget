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
      if (
        cs.display === "none" ||
        cs.visibility === "hidden" ||
        cs.pointerEvents === "none" ||
        parseFloat(cs.opacity || "1") <= 0.05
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

  function pushHitRectsNow() {
    syncRaf = 0;
    const rects = collectVisibleInteractiveRects();
    const key = JSON.stringify(rects);
    if (key === lastSerialized) return;
    lastSerialized = key;
    void invoke("update_hit_rects", { rects }).catch(() => {});
  }

  function schedulePushHitRects() {
    if (syncRaf) return;
    syncRaf = window.requestAnimationFrame(pushHitRectsNow);
  }

  function installRectObservers() {
    const root = document.getElementById("widgetRoot") || document.body;
    if (!root) return;

    const mo = new MutationObserver(schedulePushHitRects);
    mo.observe(root, {
      attributes: true,
      subtree: true,
      attributeFilter: ["class", "style", "hidden"],
    });

    if (typeof ResizeObserver === "function") {
      const ro = new ResizeObserver(schedulePushHitRects);
      ro.observe(root);
      document.querySelectorAll(".interactive").forEach((el) => ro.observe(el));
    }

    window.addEventListener("resize", schedulePushHitRects);
    setInterval(pushHitRectsNow, 450);
    schedulePushHitRects();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", installRectObservers, { once: true });
  } else {
    installRectObservers();
  }
})();
