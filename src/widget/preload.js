"use strict";

/**
 * 什亭额度挂件透明渲染窗口安全 Preload 桥接
 * （启用 contextIsolation + sandbox，仅暴露受限白名单 API）
 */

const { contextBridge, ipcRenderer } = require("electron");

function onChannel(channel, listener) {
  if (typeof listener !== "function") return () => {};
  const wrapped = (_event, payload) => listener(payload);
  ipcRenderer.on(channel, wrapped);
  return () => ipcRenderer.removeListener(channel, wrapped);
}

contextBridge.exposeInMainWorld("shittimWidgetApi", {
  getSnapshot: () => ipcRenderer.invoke("shittim-widget:get"),
  updateConfig: (partial) => ipcRenderer.invoke("shittim-widget:config", partial),
  pointer: (payload) => ipcRenderer.invoke("shittim-widget:pointer", payload),
  refreshQuota: () => ipcRenderer.invoke("shittim-widget:refresh-quota"),
  refreshLogs: () => ipcRenderer.invoke("shittim-widget:refresh-logs"),
  pickEasterEgg: () => ipcRenderer.invoke("shittim-widget:pick-easter-egg"),
  setInteractiveHit: (active) =>
    ipcRenderer.send("shittim-widget:hit", Boolean(active)),
  reportAnchorRect: (anchor) =>
    ipcRenderer.send("shittim-widget:anchor", anchor || null),
  sendCommand: (command, arg) =>
    ipcRenderer.send("shittim-widget:command", { command, arg }),
  onSnapshot: (fn) => onChannel("shittim-widget:snapshot", fn),
  onStep: (fn) => onChannel("shittim-widget:step", fn),
  onCursor: (fn) => onChannel("shittim-widget:cursor", fn),
  onRecoverWebgl: (fn) => onChannel("shittim-widget:recover-webgl", fn),
  onEasterEgg: (fn) => onChannel("shittim-widget:easter-egg", fn),
  onUpdateReady: (fn) => onChannel("shittim-widget:update-ready", fn),
  onPlacement: (fn) => onChannel("shittim-widget:placement", fn),
});
