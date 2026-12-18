import { describe, expect, test } from "bun:test";
import { UiScheduler, type TickReason } from "../shared/scheduler.ts";

describe("shared/scheduler", () => {
  test("eco idle mode runs zero periodic intervals and disposes cleanly", () => {
    const reasons: TickReason[] = [];
    const scheduler = new UiScheduler((r) => reasons.push(r), {
      motionMode: "eco",
      ecoBurstMs: 25,
      blinkIntervalMinMs: 5000,
      blinkIntervalMaxMs: 5000,
    });

    scheduler.startIdleServices();
    // 1 minute clock timeout + 1 one-shot blink timeout = 2 timers, zero setInterval
    expect(scheduler.getActiveTimerCount()).toBe(2);

    scheduler.triggerFlash(20);
    expect(scheduler.isFlashActive()).toBe(true);
    expect(reasons).toContain("flash");

    scheduler.dispose();
    expect(scheduler.getActiveTimerCount()).toBe(0);
    expect(scheduler.isFlashActive()).toBe(false);
  });

  test("rich mode runs ambient idle ticks and switches to fast burst when active", async () => {
    let ambientTicks = 0;
    let activeTicks = 0;
    const scheduler = new UiScheduler(
      (r) => {
        if (r === "ambient") ambientTicks++;
        if (r === "active") activeTicks++;
      },
      {
        motionMode: "rich",
        richBurstMs: 12,
        richAmbientMs: 30,
      },
    );

    scheduler.startIdleServices();
    await new Promise((resolve) => setTimeout(resolve, 75));
    expect(ambientTicks).toBeGreaterThanOrEqual(1);

    scheduler.setActive(true);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(activeTicks).toBeGreaterThanOrEqual(2);

    scheduler.setActive(false);
    const activeSnapshot = activeTicks;
    await new Promise((resolve) => setTimeout(resolve, 45));
    expect(activeTicks).toBe(activeSnapshot);

    scheduler.dispose();
    expect(scheduler.getActiveTimerCount()).toBe(0);
  });

  test("off mode spawns no blink, ambient, or active ticks", () => {
    const scheduler = new UiScheduler(() => {}, { motionMode: "off" });
    scheduler.startIdleServices();
    scheduler.setActive(true);
    scheduler.triggerFlash(50);
    scheduler.triggerShockwave(50);
    expect(scheduler.getActiveTimerCount()).toBe(1); // minute clock only
    expect(scheduler.isFlashActive()).toBe(false);
    scheduler.dispose();
    expect(scheduler.getActiveTimerCount()).toBe(0);
  });
});
