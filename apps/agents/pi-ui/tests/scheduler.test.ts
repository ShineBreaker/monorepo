import { describe, expect, test } from "bun:test";
import { UiScheduler, type TickReason } from "../shared/scheduler.ts";

describe("shared/scheduler", () => {
  test("idle scheduler runs zero periodic intervals and disposes cleanly", () => {
    const reasons: TickReason[] = [];
    const scheduler = new UiScheduler((r) => reasons.push(r), {
      animate: true,
      activeIntervalMs: 25,
      blinkIntervalMinMs: 5000,
      blinkIntervalMaxMs: 5000,
    });

    scheduler.startIdleServices();
    // Only 1 clock timeout + 1 one-shot blink timeout = 2 timers, zero setInterval
    expect(scheduler.getActiveTimerCount()).toBe(2);

    scheduler.triggerFlash(20);
    expect(scheduler.isFlashActive()).toBe(true);
    expect(reasons).toContain("flash");

    scheduler.dispose();
    expect(scheduler.getActiveTimerCount()).toBe(0);
    expect(scheduler.isFlashActive()).toBe(false);
  });

  test("setActive starts active tick and stops it when returning idle", async () => {
    let activeTicks = 0;
    const scheduler = new UiScheduler(
      (r) => {
        if (r === "active") activeTicks++;
      },
      {
        animate: true,
        activeIntervalMs: 15,
        blinkIntervalMinMs: 5000,
        blinkIntervalMaxMs: 5000,
      },
    );

    scheduler.setActive(true);
    await new Promise((resolve) => setTimeout(resolve, 65));
    expect(activeTicks).toBeGreaterThanOrEqual(2);

    scheduler.setActive(false);
    const snapshot = activeTicks;
    await new Promise((resolve) => setTimeout(resolve, 45));
    expect(activeTicks).toBe(snapshot);

    scheduler.dispose();
    expect(scheduler.getActiveTimerCount()).toBe(0);
  });

  test("animations disabled spawns no blink or active ticks", () => {
    const scheduler = new UiScheduler(() => {}, { animate: false });
    scheduler.startIdleServices();
    scheduler.setActive(true);
    scheduler.triggerFlash(50);
    // Only the minute clock timer exists
    expect(scheduler.getActiveTimerCount()).toBe(1);
    expect(scheduler.isFlashActive()).toBe(false);
    scheduler.dispose();
    expect(scheduler.getActiveTimerCount()).toBe(0);
  });
});
