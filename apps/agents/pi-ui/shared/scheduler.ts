// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * scheduler.ts — Demand-driven UiScheduler.
 *
 * Zero periodic intervals run while the agent is idle:
 *   - Active (`engaging`): single 125ms interval drives spinner/scanner/elapsed time.
 *   - Idle: only one-shot minute-boundary clock timer + one-shot random visor blink.
 *   - Transients: tracked single timeouts for submit flash, model flash, mood revert.
 *   - dispose(): clears every interval and timeout idempotently.
 */

export type TickReason =
  | "active"
  | "flash"
  | "modelFlash"
  | "blink"
  | "clock"
  | "moodRevert";

export interface SchedulerOptions {
  animate?: boolean;
  activeIntervalMs?: number;
  blinkIntervalMinMs?: number;
  blinkIntervalMaxMs?: number;
  blinkDurationMs?: number;
}

export class UiScheduler {
  private animate: boolean;
  private readonly activeIntervalMs: number;
  private readonly blinkMinMs: number;
  private readonly blinkMaxMs: number;
  private readonly blinkDurationMs: number;

  private disposed = false;
  private active = false;
  private flashActive = false;
  private blinking = false;

  private activeTimer: ReturnType<typeof setInterval> | null = null;
  private flashTimer: ReturnType<typeof setTimeout> | null = null;
  private modelFlashTimer: ReturnType<typeof setTimeout> | null = null;
  private moodRevertTimer: ReturnType<typeof setTimeout> | null = null;
  private blinkWaitTimer: ReturnType<typeof setTimeout> | null = null;
  private blinkOpenTimer: ReturnType<typeof setTimeout> | null = null;
  private clockTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly onTick: (reason: TickReason) => void,
    options: SchedulerOptions = {},
  ) {
    this.animate = options.animate ?? true;
    this.activeIntervalMs = options.activeIntervalMs ?? 125;
    this.blinkMinMs = options.blinkIntervalMinMs ?? 6000;
    this.blinkMaxMs = options.blinkIntervalMaxMs ?? 10500;
    this.blinkDurationMs = options.blinkDurationMs ?? 180;
  }

  isFlashActive(): boolean {
    return this.flashActive;
  }

  isBlinking(): boolean {
    return this.blinking;
  }

  isAnimateEnabled(): boolean {
    return this.animate;
  }

  /** Start one-shot idle timers (minute clock + rare blink). Safe to call once at session_start. */
  startIdleServices(): void {
    if (this.disposed) return;
    this.scheduleNextClockTick();
    if (this.animate && !this.active) {
      this.scheduleNextBlink();
    }
  }

  setAnimate(enabled: boolean): void {
    if (this.disposed || this.animate === enabled) return;
    this.animate = enabled;
    if (!enabled) {
      this.clearActiveTimer();
      this.clearBlinkTimers();
      this.blinking = false;
      this.flashActive = false;
      this.clearTimeoutRef("flashTimer");
    } else {
      if (this.active) {
        this.ensureActiveTimer();
      } else {
        this.scheduleNextBlink();
      }
    }
  }

  setActive(nextActive: boolean): void {
    if (this.disposed) return;
    this.active = nextActive;
    if (nextActive) {
      this.clearBlinkTimers();
      this.blinking = false;
      if (this.animate) {
        this.ensureActiveTimer();
      }
    } else {
      this.clearActiveTimer();
      if (this.animate) {
        this.scheduleNextBlink();
      }
    }
  }

  triggerFlash(durationMs = 260): void {
    if (this.disposed || !this.animate) return;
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
    if (this.disposed || !this.animate) return;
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

  /** Total live timers currently registered (used to prove zero leaks in tests). */
  getActiveTimerCount(): number {
    let count = 0;
    if (this.activeTimer !== null) count++;
    if (this.flashTimer !== null) count++;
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
    this.clearActiveTimer();
    this.clearBlinkTimers();
    this.clearTimeoutRef("flashTimer");
    this.clearTimeoutRef("modelFlashTimer");
    this.clearTimeoutRef("moodRevertTimer");
    this.clearTimeoutRef("clockTimer");
    this.flashActive = false;
    this.blinking = false;
  }

  private ensureActiveTimer(): void {
    if (this.activeTimer || this.disposed || !this.animate) return;
    this.activeTimer = setInterval(() => {
      if (this.disposed) return;
      this.onTick("active");
    }, this.activeIntervalMs);
  }

  private clearActiveTimer(): void {
    if (this.activeTimer) {
      clearInterval(this.activeTimer);
      this.activeTimer = null;
    }
  }

  private scheduleNextBlink(): void {
    if (this.disposed || !this.animate || this.active) return;
    this.clearBlinkTimers();
    const span = Math.max(0, this.blinkMaxMs - this.blinkMinMs);
    const delay = this.blinkMinMs + Math.floor(Math.random() * span);
    this.blinkWaitTimer = setTimeout(() => {
      this.blinkWaitTimer = null;
      if (this.disposed || !this.animate || this.active) return;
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
