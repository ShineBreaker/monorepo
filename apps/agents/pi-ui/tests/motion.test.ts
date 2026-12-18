import { describe, expect, test } from "bun:test";
import { visibleWidth } from "@earendil-works/pi-tui";
import {
  formatCommsReveal,
  renderBrailleWave,
  renderDualRowOscilloscope,
  renderLivingBorder,
  renderMagiTriadLeds,
  renderThermalLclBar,
  sinLut,
  stepTweens,
  type RailStyle,
  type WaveMode,
} from "../shared/motion.ts";
import { createInitialCockpitState, onPilotInput } from "../shared/telemetry.ts";
import { getPalette } from "../shared/theme.ts";

describe("shared/motion", () => {
  test("sinLut wraps cleanly and returns values in [-1, 1]", () => {
    for (let i = -32; i < 300; i++) {
      const v = sinLut(i);
      expect(v).toBeGreaterThanOrEqual(-1.0001);
      expect(v).toBeLessThanOrEqual(1.0001);
    }
  });

  test("renderBrailleWave matches exact column width across all wave modes", () => {
    const pal = getPalette("01", "dark");
    const modes: WaveMode[] = ["calm", "harmonic", "pulse", "erratic", "berserk", "victory"];
    for (const mode of modes) {
      for (const cols of [0, 1, 6, 14, 24]) {
        const wave = renderBrailleWave(cols, 13, mode, 85.4, pal, false);
        expect(visibleWidth(wave)).toBe(cols);
        const staticWave = renderBrailleWave(cols, 13, mode, 85.4, pal, true);
        expect(visibleWidth(staticWave)).toBe(cols);
      }
    }
  });

  test("renderDualRowOscilloscope returns 2 lines of exact column width", () => {
    const pal = getPalette("nerv", "dark");
    for (const cols of [0, 8, 22, 32]) {
      const [top, bot] = renderDualRowOscilloscope(cols, 9, 76.5, pal, false);
      expect(visibleWidth(top)).toBe(cols);
      expect(visibleWidth(bot)).toBe(cols);
    }
  });

  test("renderLivingBorder fits exact width across all rail styles", () => {
    const pal = getPalette("02", "light");
    const styles: RailStyle[] = ["static", "breath", "energy", "shockwave", "hazard", "beacon"];
    for (const style of styles) {
      for (const width of [0, 1, 2, 5, 16, 44, 80, 120]) {
        const line = renderLivingBorder(
          " UNIT-02 // pi-ui ",
          " 02:45 ",
          width,
          "┏",
          "┓",
          pal,
          style,
          17,
          0.5,
        );
        expect(visibleWidth(line)).toBe(width);
      }
    }
  });

  test("renderMagiTriadLeds, renderThermalLclBar, formatCommsReveal, and stepTweens", () => {
    const pal = getPalette("00", "dark");
    const leds = renderMagiTriadLeds(5, "engaging", 500, pal, false);
    expect(visibleWidth(leds)).toBeGreaterThanOrEqual(8);

    const bar = renderThermalLclBar(64, 10, 8, pal, false);
    expect(visibleWidth(bar)).toBe(10);

    const partialComms = formatCommsReveal("Neural pathways synchronized.", 60, pal, true);
    const fullComms = formatCommsReveal("Neural pathways synchronized.", 220, pal, true);
    expect(visibleWidth(partialComms)).toBeLessThan(visibleWidth(fullComms));

    const state = createInitialCockpitState("/repo");
    onPilotInput(state); // syncRatio = 45.5, displayedSync = 42.0
    expect(state.displayedSync).toBe(42.0);
    let steps = 0;
    while (stepTweens(state) && steps < 20) steps++;
    expect(state.displayedSync).toBe(45.5);
    expect(steps).toBeGreaterThan(1);
  });
});
