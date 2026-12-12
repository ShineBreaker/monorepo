// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * scheduler.ts — Multi-tier UiScheduler ("rich" | "eco" | "off").
 *
 * - "rich": single 60ms (~16.6 FPS) loop during active/burst/tween/overlay;
 *           single 250ms (4 FPS) ambient breath loop when idle.
 * - "eco":  single 100ms (10 FPS) loop during active/burst;
 *           0 periodic intervals when idle (minute clock + rare blink only).
 * - "off":  0 animation intervals (minute clock only).
 */

import type { MotionMode } from "./types.ts";

export type TickReason =
  | "active"
  | "ambient"
  | "flash"
  | "modelFlash"
  | "blink"
  | "clock"
  | "moodRevert";

export interface SchedulerOptions {
  motionMode?: MotionMode;
  animate?: boolean;
  /** Deprecated alias for ecoBurstMs; removed once index.ts switches to motionMode. */
  activeIntervalMs?: number;
  richBurstMs?: number;
  richAmbientMs?: number;
  ecoBurstMs?: number;
  blinkIntervalMinMs?: number;
  blinkIntervalMaxMs?: number;
  blinkDurationMs?: number;
}

export class UiScheduler {
  private motionMode: MotionMode;
  private readonly richBurstMs: number;
  private readonly richAmbientMs: number;
  private readonly ecoBurstMs: number;
  private readonly blinkMinMs: number;
  private readonly blinkMaxMs: number;
  private readonly blinkDurationMs: number;

  private disposed = false;
  private active = false;
  private overlayOpen = false;
  private bootActive = false;
  private shockwaveActive = false;
  private victoryBurstActive = false;
  private tweenActive = false;
  private flashActive = false;
  private blinking = false;

  private loopTimer: ReturnType<typeof setInterval> | null = null;
  private currentLoopMs = 0;

  private flashTimer: ReturnType<typeof setTimeout> | null = null;
  private bootTimer: ReturnType<typeof setTimeout> | null = null;
  private shockwaveTimer: ReturnType<typeof setTimeout> | null = null;
  private victoryTimer: ReturnType<typeof setTimeout> | null = null;
  private modelFlashTimer: ReturnType<typeof setTimeout> | null = null;
  private moodRevertTimer: ReturnType<typeof setTimeout> | null = null;
  private blinkWaitTimer: ReturnType<typeof setTimeout> | null = null;
  private blinkOpenTimer: ReturnType<typeof setTimeout> | null = null;
  private clockTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly onTick: (reason: TickReason) => void,
    options: SchedulerOptions = {},
  ) {
    this.motionMode =
      options.motionMode ?? (options.animate === false ? "off" : "rich");
    this.richBurstMs = options.richBurstMs ?? 60;
    this.richAmbientMs = options.richAmbientMs ?? 250;
    this.ecoBurstMs = options.ecoBurstMs ?? options.activeIntervalMs ?? 100;
    this.blinkMinMs = options.blinkIntervalMinMs ?? 6000;
    this.blinkMaxMs = options.blinkIntervalMaxMs ?? 10500;
    this.blinkDurationMs = options.blinkDurationMs ?? 180;
  }

  getMotionMode(): MotionMode {
    return this.motionMode;
  }

  isAnimateEnabled(): boolean {
    return this.motionMode !== "off";
  }

  isFlashActive(): boolean {
    return this.flashActive;
  }

  isShockwaveActive(): boolean {
    return this.shockwaveActive;
  }

  isBlinking(): boolean {
    return this.blinking;
  }

  startIdleServices(): void {
    if (this.disposed) return;
    this.scheduleNextClockTick();
    this.reconcileLoop();
  }

  setMotionMode(mode: MotionMode): void {
    if (this.disposed || this.motionMode === mode) return;
    this.motionMode = mode;
    if (mode === "off") {
      this.clearLoop();
      this.clearBlinkTimers();
      this.blinking = false;
      this.flashActive = false;
      this.shockwaveActive = false;
      this.bootActive = false;
      this.victoryBurstActive = false;
      this.tweenActive = false;
      this.clearTimeoutRef("flashTimer");
      this.clearTimeoutRef("bootTimer");
      this.clearTimeoutRef("shockwaveTimer");
      this.clearTimeoutRef("victoryTimer");
    } else {
      this.reconcileLoop();
    }
  }

  setAnimate(enabled: boolean): void {
    this.setMotionMode(enabled ? "rich" : "off");
  }

  setActive(nextActive: boolean): void {
    if (this.disposed) return;
    this.active = nextActive;
    if (nextActive) {
      this.clearBlinkTimers();
      this.blinking = false;
    }
    this.reconcileLoop();
  }

  setOverlayOpen(open: boolean): void {
    if (this.disposed || this.overlayOpen === open) return;
    this.overlayOpen = open;
    this.reconcileLoop();
  }

  setTweening(tweening: boolean): void {
    if (this.disposed || this.tweenActive === tweening) return;
    this.tweenActive = tweening;
    this.reconcileLoop();
  }

  triggerBoot(durationMs = 1800): void {
    if (this.disposed || this.motionMode === "off") return;
    this.clearTimeoutRef("bootTimer");
    this.bootActive = true;
    this.reconcileLoop();
    this.bootTimer = setTimeout(() => {
      this.bootTimer = null;
      if (this.disposed) return;
      this.bootActive = false;
      this.reconcileLoop();
    }, durationMs);
  }

  triggerShockwave(durationMs = 360): void {
    if (this.disposed || this.motionMode === "off") return;
    this.clearTimeoutRef("shockwaveTimer");
    this.shockwaveActive = true;
    this.reconcileLoop();
    this.shockwaveTimer = setTimeout(() => {
      this.shockwaveTimer = null;
      if (this.disposed) return;
      this.shockwaveActive = false;
      this.reconcileLoop();
      this.onTick("flash");
    }, durationMs);
  }

  triggerVictoryBurst(durationMs = 2500): void {
    if (this.disposed || this.motionMode === "off") return;
    this.clearTimeoutRef("victoryTimer");
    this.victoryBurstActive = true;
    this.reconcileLoop();
    this.victoryTimer = setTimeout(() => {
      this.victoryTimer = null;
      if (this.disposed) return;
      this.victoryBurstActive = false;
      this.reconcileLoop();
    }, durationMs);
  }

  triggerFlash(durationMs = 260): void {
    if (this.disposed || this.motionMode === "off") return;
    this.clearTimeoutRef("flashTimer");
    this.flashActive = true;
    this.onTick("flash");
    this.flashTimer = setTimeout(() => {
      this.flashTimer = null;
      if (this.disposed) return;
      this.flashActive = false;
      this.onTick("flash");
    }, durationMs);
  }

  triggerModelFlash(durationMs = 450, onDone?: () => void): void {
    if (this.disposed || this.motionMode === "off") return;
    this.clearTimeoutRef("modelFlashTimer");
    this.modelFlashTimer = setTimeout(() => {
      this.modelFlashTimer = null;
      if (this.disposed) return;
      onDone?.();
      this.onTick("modelFlash");
    }, durationMs);
  }

  scheduleMoodRevert(delayMs: number, fn: () => void): void {
    if (this.disposed) return;
    this.clearTimeoutRef("moodRevertTimer");
    this.moodRevertTimer = setTimeout(() => {
      this.moodRevertTimer = null;
      if (this.disposed) return;
      fn();
      this.onTick("moodRevert");
    }, delayMs);
  }

  cancelMoodRevert(): void {
    this.clearTimeoutRef("moodRevertTimer");
  }

  getActiveTimerCount(): number {
    let count = 0;
    if (this.loopTimer !== null) count++;
    if (this.flashTimer !== null) count++;
    if (this.bootTimer !== null) count++;
    if (this.shockwaveTimer !== null) count++;
    if (this.victoryTimer !== null) count++;
    if (this.modelFlashTimer !== null) count++;
    if (this.moodRevertTimer !== null) count++;
    if (this.blinkWaitTimer !== null) count++;
    if (this.blinkOpenTimer !== null) count++;
    if (this.clockTimer !== null) count++;
    return count;
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.clearLoop();
    this.clearBlinkTimers();
    this.clearTimeoutRef("flashTimer");
    this.clearTimeoutRef("bootTimer");
    this.clearTimeoutRef("shockwaveTimer");
    this.clearTimeoutRef("victoryTimer");
    this.clearTimeoutRef("modelFlashTimer");
    this.clearTimeoutRef("moodRevertTimer");
    this.clearTimeoutRef("clockTimer");
    this.flashActive = false;
    this.shockwaveActive = false;
    this.bootActive = false;
    this.victoryBurstActive = false;
    this.tweenActive = false;
    this.blinking = false;
  }

  private needsBurstLoop(): boolean {
    return (
      this.active ||
      this.overlayOpen ||
      this.bootActive ||
      this.shockwaveActive ||
      this.victoryBurstActive ||
      this.tweenActive
    );
  }

  private reconcileLoop(): void {
    if (this.disposed) return;

    if (this.motionMode === "off") {
      this.clearLoop();
      this.clearBlinkTimers();
      return;
    }

    const burst = this.needsBurstLoop();
    let desiredMs = 0;
    if (burst) {
      desiredMs = this.motionMode === "rich" ? this.richBurstMs : this.ecoBurstMs;
    } else if (this.motionMode === "rich") {
      desiredMs = this.richAmbientMs;
    }

    if (desiredMs === 0) {
      this.clearLoop();
      // In eco idle mode, retain rare one-shot blink timer
      if (!this.active && !this.blinkWaitTimer && !this.blinkOpenTimer) {
        this.scheduleNextBlink();
      }
      return;
    }

    // In rich ambient mode, animPhase handles blinks without a separate timer
    if (this.motionMode === "rich") {
      this.clearBlinkTimers();
    }

    if (this.loopTimer && this.currentLoopMs === desiredMs) return;

    this.clearLoop();
    this.currentLoopMs = desiredMs;
    this.loopTimer = setInterval(() => {
      if (this.disposed) return;
      this.onTick(this.needsBurstLoop() ? "active" : "ambient");
    }, desiredMs);
  }

  private clearLoop(): void {
    if (this.loopTimer) {
      clearInterval(this.loopTimer);
      this.loopTimer = null;
    }
    this.currentLoopMs = 0;
  }

  private scheduleNextBlink(): void {
    if (this.disposed || this.motionMode !== "eco" || this.active) return;
    this.clearBlinkTimers();
    const span = Math.max(0, this.blinkMaxMs - this.blinkMinMs);
    const delay = this.blinkMinMs + Math.floor(Math.random() * span);
    this.blinkWaitTimer = setTimeout(() => {
      this.blinkWaitTimer = null;
      if (this.disposed || this.motionMode !== "eco" || this.active) return;
      this.blinking = true;
      this.onTick("blink");
      this.blinkOpenTimer = setTimeout(() => {
        this.blinkOpenTimer = null;
        if (this.disposed) return;
        this.blinking = false;
        this.onTick("blink");
        this.scheduleNextBlink();
      }, this.blinkDurationMs);
    }, delay);
  }

  private clearBlinkTimers(): void {
    this.clearTimeoutRef("blinkWaitTimer");
    this.clearTimeoutRef("blinkOpenTimer");
  }

  private scheduleNextClockTick(): void {
    if (this.disposed) return;
    this.clearTimeoutRef("clockTimer");
    const now = new Date();
    const msUntilNextMinute =
      (60 - now.getSeconds()) * 1000 - now.getMilliseconds() + 50;
    const delay = Math.max(250, msUntilNextMinute);
    this.clockTimer = setTimeout(() => {
      this.clockTimer = null;
      if (this.disposed) return;
      this.onTick("clock");
      this.scheduleNextClockTick();
    }, delay);
  }

  private clearTimeoutRef(
    key:
      | "flashTimer"
      | "bootTimer"
      | "shockwaveTimer"
      | "victoryTimer"
      | "modelFlashTimer"
      | "moodRevertTimer"
      | "blinkWaitTimer"
      | "blinkOpenTimer"
      | "clockTimer",
  ): void {
    const t = this[key];
    if (t) {
      clearTimeout(t);
      this[key] = null;
    }
  }
}
