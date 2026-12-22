"use strict";

/**
 * 什亭额度挂件状态机（与视觉渲染完全解耦，纯确定性事件仲裁）
 */

const VALID_PERSISTENT_STATES = new Set([
  "idle",
  "thinking",
  "warning",
  "error",
  "offline",
]);
const VALID_TRANSIENT_STATES = new Set([
  "pressed",
  "dragged",
  "release",
  "petting",
  "success",
  "multi_harness",
  "theme_conflict",
]);

class WidgetStateMachine {
  constructor(initialState = "idle") {
    this.persistentState = VALID_PERSISTENT_STATES.has(initialState)
      ? initialState
      : "idle";
    this.transientState = null;
    this.transientTimer = null;
    this.listeners = new Set();
    this.lastPettingTime = 0;
    this.pettingCooldownMs = 10000;
  }

  get currentState() {
    return this.transientState || this.persistentState;
  }

  get isTransient() {
    return this.transientState !== null;
  }

  subscribe(listener) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  _notify() {
    const state = this.currentState;
    for (const listener of this.listeners) {
      try {
        listener(state, {
          persistent: this.persistentState,
          transient: this.transientState,
        });
      } catch (err) {
        console.error("[ShittimWidgetSM] Listener error:", err);
      }
    }
  }

  setPersistentState(state) {
    if (!VALID_PERSISTENT_STATES.has(state)) return;
    if (this.persistentState === state) return;
    this.persistentState = state;
    if (!this.transientState) {
      this._notify();
    }
  }

  triggerTransient(state, durationMs = 0) {
    if (!VALID_TRANSIENT_STATES.has(state)) return;
    if (this.transientTimer) {
      clearTimeout(this.transientTimer);
      this.transientTimer = null;
    }
    this.transientState = state;
    this._notify();

    if (durationMs > 0) {
      this.transientTimer = setTimeout(() => {
        this.clearTransient();
      }, durationMs);
    }
  }

  clearTransient() {
    if (this.transientTimer) {
      clearTimeout(this.transientTimer);
      this.transientTimer = null;
    }
    if (this.transientState) {
      this.transientState = null;
      this._notify();
    }
  }

  handlePointerDown() {
    this.triggerTransient("pressed");
  }

  handleDragStart() {
    this.triggerTransient("dragged");
  }

  handlePointerUp() {
    this.triggerTransient("release", 460);
  }

  handlePetting() {
    const now = Date.now();
    if (now - this.lastPettingTime < this.pettingCooldownMs) {
      return false;
    }
    this.lastPettingTime = now;
    this.triggerTransient("petting", 1600);
    return true;
  }

  handleTurnSuccess() {
    if (
      this.persistentState === "thinking" ||
      this.transientState === "pressed" ||
      this.transientState === "dragged"
    ) {
      return;
    }
    this.triggerTransient("success", 900);
  }

  destroy() {
    if (this.transientTimer) {
      clearTimeout(this.transientTimer);
      this.transientTimer = null;
    }
    this.listeners.clear();
  }
}

module.exports = {
  WidgetStateMachine,
  VALID_PERSISTENT_STATES,
  VALID_TRANSIENT_STATES,
};
