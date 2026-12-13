import { describe, expect, test } from "bun:test";
import { resolveAmbientIntervalMs } from "../data/settings.ts";

describe("resolveAmbientIntervalMs", () => {
  test("defaults to 60ms", () => {
    expect(resolveAmbientIntervalMs()).toBe(60);
    expect(resolveAmbientIntervalMs({})).toBe(60);
  });

  test("rounds configured values within the supported range", () => {
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: 100 })).toBe(100);
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: 60.4 })).toBe(60);
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: 16 })).toBe(16);
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: 1000 })).toBe(1000);
  });

  test("falls back for invalid or out-of-range values", () => {
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: 15 })).toBe(60);
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: 1001 })).toBe(60);
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: Number.NaN })).toBe(60);
    expect(resolveAmbientIntervalMs({ ambientIntervalMs: Number.POSITIVE_INFINITY })).toBe(60);
    expect(
      resolveAmbientIntervalMs({ ambientIntervalMs: "60" as unknown as number }),
    ).toBe(60);
  });
});
