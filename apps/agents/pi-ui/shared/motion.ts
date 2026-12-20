// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * motion.ts — Allocation-conscious demoscene animation primitives for EVA HUD.
 *
 * Uses precomputed 256-entry SIN_LUT and EvaPalette color ramps with ANSI
 * run-length grouping so rich 16.6 FPS effects stay well under 0.08ms/frame.
 */

import { truncateToWidth, visibleWidth } from "@earendil-works/pi-tui";
import { makeFineBar } from "./format.ts";
import { BOLD, paint, paintBold, RESET, type EvaPalette } from "./theme.ts";
import type { CockpitState, CockpitWorkState } from "./types.ts";

// ═══════════════════════════════════════════════════════════════════════════
// Precomputed 256-entry Sine LUT (0..2π)
// ═══════════════════════════════════════════════════════════════════════════

const LUT_SIZE = 256;
const SIN_LUT = new Float32Array(LUT_SIZE);
for (let i = 0; i < LUT_SIZE; i++) {
  SIN_LUT[i] = Math.sin((i / LUT_SIZE) * Math.PI * 2);
}

/** Fast LUT lookup with bitmask wrap. */
export function sinLut(idx: number): number {
  return SIN_LUT[(idx | 0) & 255]!;
}

// Unicode Braille dot bits: 2 columns x 4 rows per character cell
const BRAILLE_LEFT = [0x01, 0x02, 0x04, 0x40] as const;
const BRAILLE_RIGHT = [0x08, 0x10, 0x20, 0x80] as const;

export type WaveMode =
  | "calm"
  | "harmonic"
  | "pulse"
  | "erratic"
  | "berserk"
  | "victory";

export type RailStyle =
  | "static"
  | "breath"
  | "energy"
  | "shockwave"
  | "hazard"
  | "beacon";

/** Emit contiguous runs of identically-colored characters with minimal ANSI escapes. */
function flushRun(out: string[], color: string, chars: string): void {
  if (!chars) return;
  out.push(color ? `${color}${chars}${RESET}` : chars);
}

// ═══════════════════════════════════════════════════════════════════════════
// Sub-Pixel Braille Harmonic Oscilloscopes
// ═══════════════════════════════════════════════════════════════════════════

function waveSampleRow(
  subCol: number,
  phase: number,
  mode: WaveMode,
  syncRatio: number,
): number {
  const p = phase * 10;
  switch (mode) {
    case "berserk": {
      const v =
        sinLut(p * 2 + subCol * 22) * 0.65 +
        sinLut(p * 3 + subCol * 43) * 0.35;
      return Math.max(0, Math.min(3, Math.round((v + 1) * 1.5)));
    }
    case "erratic": {
      const v =
        sinLut(p * 2 + subCol * 31) * 0.6 +
        sinLut(p * 5 + subCol * 53) * 0.4;
      return Math.max(0, Math.min(3, Math.round((v + 1) * 1.5)));
    }
    case "pulse": {
      const v =
        sinLut(p + subCol * 18) * 0.75 + sinLut(p * 2 + subCol * 36) * 0.25;
      return Math.max(0, Math.min(3, Math.round((v + 1) * 1.5)));
    }
    case "victory": {
      const v = sinLut(p + subCol * 11) * 0.85;
      return Math.max(0, Math.min(3, Math.round((v + 1) * 1.5)));
    }
    case "harmonic": {
      const tightness = Math.round(((100 - Math.min(99.9, syncRatio)) / 60) * 18);
      const v1 = sinLut(p + subCol * 12);
      const v2 = sinLut(p + subCol * 12 + tightness);
      return Math.max(0, Math.min(3, Math.round(((v1 + v2) * 0.5 + 1) * 1.5)));
    }
    case "calm":
    default: {
      const v = sinLut((phase * 4) + subCol * 10) * 0.75;
      return Math.max(0, Math.min(3, Math.round((v + 1) * 1.5)));
    }
  }
}

function waveCellColor(
  col: number,
  cols: number,
  phase: number,
  mode: WaveMode,
  pal: EvaPalette,
  staticMode: boolean,
): string {
  if (mode === "berserk") return pal.berserk;
  if (mode === "erratic") return col % 3 === (staticMode ? 0 : phase % 3) ? pal.danger : pal.warn;
  if (mode === "victory") return pal.ok;
  const ramp = pal.waveGradient;
  const shift = staticMode ? 0 : Math.floor(phase / 2);
  const idx = (Math.floor((col / Math.max(1, cols)) * ramp.length) + shift) % ramp.length;
  return ramp[idx]!;
}

/**
 * Single-row 2x4 sub-pixel Braille oscilloscope.
 * Strictly `visibleWidth(result) === cols` for `cols >= 0`.
 */
export function renderBrailleWave(
  cols: number,
  phase: number,
  mode: WaveMode,
  syncRatio: number,
  pal: EvaPalette,
  staticMode = false,
): string {
  if (cols <= 0) return "";
  const effectivePhase = staticMode ? 0 : phase;

  const chunks: string[] = [];
  let curColor = "";
  let buf = "";

  for (let c = 0; c < cols; c++) {
    const y0 = waveSampleRow(c * 2, effectivePhase, mode, syncRatio);
    const y1 = waveSampleRow(c * 2 + 1, effectivePhase, mode, syncRatio);
    let mask = BRAILLE_LEFT[y0]! | BRAILLE_RIGHT[y1]!;
    if (mode === "berserk" || mode === "pulse") {
      // Thicken energetic peak
      if (y0 < 3) mask |= BRAILLE_LEFT[y0 + 1]!;
      if (y1 < 3) mask |= BRAILLE_RIGHT[y1 + 1]!;
    }
    const ch = String.fromCharCode(0x2800 | mask);
    const color = waveCellColor(c, cols, effectivePhase, mode, pal, staticMode);

    if (color !== curColor) {
      flushRun(chunks, curColor, buf);
      curColor = color;
      buf = ch;
    } else {
      buf += ch;
    }
  }
  flushRun(chunks, curColor, buf);
  return chunks.join("");
}

/**
 * Dual-row (2*cols x 8 sub-pixels) twin-wave oscilloscope showing Pilot + Core resonance.
 * Strictly returns 2 strings, each with `visibleWidth === cols`.
 */
export function renderDualRowOscilloscope(
  cols: number,
  phase: number,
  syncRatio: number,
  pal: EvaPalette,
  staticMode = false,
): readonly [string, string] {
  if (cols <= 0) return ["", ""];
  const p = staticMode ? 0 : phase * 7;
  // As sync approaches 100%, phase lag shrinks toward 0 (twin waves lock together)
  const lag = Math.max(0, Math.round(((100 - Math.min(99.9, syncRatio)) / 65) * 44));

  const topChunks: string[] = [];
  const botChunks: string[] = [];
  let topColor = "";
  let botColor = "";
  let topBuf = "";
  let botBuf = "";

  const ramp = pal.waveGradient;

  for (let c = 0; c < cols; c++) {
    let topMask = 0;
    let botMask = 0;

    for (let sub = 0; sub < 2; sub++) {
      const sc = c * 2 + sub;
      const yPilot = Math.max(
        0,
        Math.min(7, Math.round((sinLut(p + sc * 9) * 0.85 + 1) * 3.5)),
      );
      const yCore = Math.max(
        0,
        Math.min(7, Math.round((sinLut(p + sc * 9 + lag) * 0.85 + 1) * 3.5)),
      );
      const bits = sub === 0 ? BRAILLE_LEFT : BRAILLE_RIGHT;

      if (yPilot < 4) topMask |= bits[yPilot]!;
      else botMask |= bits[yPilot - 4]!;

      if (yCore < 4) topMask |= bits[yCore]!;
      else botMask |= bits[yCore - 4]!;
    }

    const color =
      ramp[(Math.floor((c / Math.max(1, cols)) * ramp.length) + (staticMode ? 0 : Math.floor(phase / 3))) % ramp.length]!;

    const tc = String.fromCharCode(0x2800 | topMask);
    const bc = String.fromCharCode(0x2800 | botMask);

    if (color !== topColor) {
      flushRun(topChunks, topColor, topBuf);
      topColor = color;
      topBuf = tc;
    } else {
      topBuf += tc;
    }

    if (color !== botColor) {
      flushRun(botChunks, botColor, botBuf);
      botColor = color;
      botBuf = bc;
    } else {
      botBuf += bc;
    }
  }

  flushRun(topChunks, topColor, topBuf);
  flushRun(botChunks, botColor, botBuf);
  return [topChunks.join(""), botChunks.join("")];
}

// ═══════════════════════════════════════════════════════════════════════════
// Living Phosphor Rails & Ignition Shockwave
// ═══════════════════════════════════════════════════════════════════════════

function buildRailFill(
  gap: number,
  pal: EvaPalette,
  style: RailStyle,
  phase: number,
  shockwaveProgress: number,
  fillChar = "━",
): string {
  if (gap <= 0) return "";
  if (style === "static") {
    return paint(pal.frameIdle, fillChar.repeat(gap));
  }

  const chunks: string[] = [];
  let curColor = "";
  let buf = "";

  if (style === "hazard") {
    const shift = phase & 3;
    for (let i = 0; i < gap; i++) {
      const idx = (i + shift) & 3;
      const isStripe = idx < 2;
      const ch = isStripe ? "▞" : fillChar;
      const color = isStripe ? pal.hazardBright : pal.hazardDim;
      if (color !== curColor) {
        flushRun(chunks, curColor, buf);
        curColor = color;
        buf = ch;
      } else {
        buf += ch;
      }
    }
    flushRun(chunks, curColor, buf);
    return chunks.join("");
  }

  if (style === "beacon") {
    const breathIdx = Math.abs((phase % 14) - 7);
    const color = breathIdx >= 4 ? pal.frameAwaiting : pal.railBreath[breathIdx]!;
    return paint(color, fillChar.repeat(gap));
  }

  if (style === "shockwave") {
    const center = (gap - 1) * 0.5;
    const radius = shockwaveProgress * (center + 3);
    const trail = pal.energyTrail;
    const lastTrail = trail.length - 1;
    for (let i = 0; i < gap; i++) {
      const dist = Math.abs(Math.abs(i - center) - radius);
      const tIdx = Math.min(lastTrail, Math.floor(dist));
      const color = trail[tIdx]!;
      if (color !== curColor) {
        flushRun(chunks, curColor, buf);
        curColor = color;
        buf = fillChar;
      } else {
        buf += fillChar;
      }
    }
    flushRun(chunks, curColor, buf);
    return chunks.join("");
  }

  if (style === "energy") {
    const trail = pal.energyTrail;
    const period = Math.max(12, gap + trail.length);
    const head = (phase * 2) % period;
    const lastTrail = trail.length - 1;
    for (let i = 0; i < gap; i++) {
      const d = head - i;
      const color =
        d >= 0 && d < trail.length ? trail[d]! : trail[lastTrail]!;
      if (color !== curColor) {
        flushRun(chunks, curColor, buf);
        curColor = color;
        buf = fillChar;
      } else {
        buf += fillChar;
      }
    }
    flushRun(chunks, curColor, buf);
    return chunks.join("");
  }

  // "breath": calm ambient pulse + slow 3-cell specular glint
  const breathRamp = pal.railBreath;
  const breathCycle = (breathRamp.length - 1) * 2;
  const rawStep = Math.floor(phase / 2) % breathCycle;
  const breathIdx =
    rawStep < breathRamp.length ? rawStep : breathCycle - rawStep;
  const baseColor = breathRamp[breathIdx]!;
  const glintPeriod = Math.max(24, gap + 10);
  const glintPos = phase % glintPeriod;
  const glintColor = breathRamp[breathRamp.length - 1]!;

  for (let i = 0; i < gap; i++) {
    const isGlint = i >= glintPos && i < glintPos + 3;
    const color = isGlint ? glintColor : baseColor;
    if (color !== curColor) {
      flushRun(chunks, curColor, buf);
      curColor = color;
      buf = fillChar;
    } else {
      buf += fillChar;
    }
  }
  flushRun(chunks, curColor, buf);
  return chunks.join("");
}

function cornerColorForRail(
  pal: EvaPalette,
  style: RailStyle,
  phase: number,
): string {
  switch (style) {
    case "shockwave":
      return pal.frameFlash;
    case "energy":
      return pal.frameActive;
    case "hazard":
      return (phase & 2) === 0 ? pal.hazardBright : pal.hazardDim;
    case "beacon":
      return pal.frameAwaiting;
    case "breath":
      return pal.railBreath[1]!;
    case "static":
    default:
      return pal.frameIdle;
  }
}

/**
 * O(1) living border composer preserving strict `visibleWidth(out) === width`.
 */
export function renderLivingBorder(
  left: string,
  right: string,
  width: number,
  openChar: string,
  closeChar: string,
  pal: EvaPalette,
  style: RailStyle,
  phase: number,
  shockwaveProgress = 0,
  fillChar = "━",
): string {
  if (width <= 0) return "";
  const cornerAnsi = cornerColorForRail(pal, style, phase);
  if (width === 1) return truncateToWidth(paint(cornerAnsi, openChar), 1, "");
  if (width === 2) return paint(cornerAnsi, `${openChar}${closeChar}`);

  const innerBudget = width - 2;
  const minGap = innerBudget >= 3 ? 1 : 0;

  let L = left;
  let R = right;
  let lw = visibleWidth(L);
  let rw = visibleWidth(R);

  if (lw + rw + minGap > innerBudget) {
    const targetR = Math.max(0, innerBudget - minGap - lw);
    if (rw > targetR) {
      R = targetR === 0 ? "" : truncateToWidth(R, targetR, "");
      rw = R === "" ? 0 : visibleWidth(R);
    }
  }

  if (lw + rw + minGap > innerBudget) {
    const targetL = Math.max(0, innerBudget - rw - minGap);
    if (lw > targetL) {
      L = targetL === 0 ? "" : truncateToWidth(L, targetL, "");
      lw = L === "" ? 0 : visibleWidth(L);
    }
  }

  const gap = Math.max(0, innerBudget - lw - rw);
  const fill = buildRailFill(
    gap,
    pal,
    style,
    phase,
    shockwaveProgress,
    fillChar,
  );
  return `${paint(cornerAnsi, openChar)}${L}${fill}${R}${paint(cornerAnsi, closeChar)}`;
}

// ═══════════════════════════════════════════════════════════════════════════
// MAGI Triad LEDs, Thermal LCL Gauge, Comms Decode, & Smooth Tweens
// ═══════════════════════════════════════════════════════════════════════════

export function renderMagiTriadLeds(
  phase: number,
  workState: CockpitWorkState,
  bootElapsedMs: number,
  pal: EvaPalette,
  staticMode = false,
): string {
  const nodes = [
    { label: "M", thresholdMs: 0, offset: 0 },
    { label: "B", thresholdMs: 220, offset: 3 },
    { label: "C", thresholdMs: 440, offset: 6 },
  ] as const;

  const parts: string[] = [];
  for (const node of nodes) {
    if (!staticMode && bootElapsedMs < node.thresholdMs) {
      parts.push(paint(pal.dim, `${node.label}▫`));
      continue;
    }

    if (!staticMode && workState === "engaging") {
      const pulse = (phase + node.offset) % 9;
      if (pulse < 3) {
        parts.push(paintBold(pal.accent, `${node.label}▪`));
      } else if (pulse < 6) {
        parts.push(paintBold(pal.ok, `${node.label}▪`));
      } else {
        parts.push(paint(pal.secondary, `${node.label}▫`));
      }
      continue;
    }

    if (!staticMode && workState === "awaiting") {
      const on = ((phase + node.offset) & 3) < 2;
      parts.push(paint(on ? pal.frameAwaiting : pal.dim, `${node.label}▪`));
      continue;
    }

    // Standby calm glow
    const breathOn = staticMode || ((phase + node.offset) % 16) !== 0;
    parts.push(paint(breathOn ? pal.ok : pal.muted, `${node.label}▪`));
  }

  return parts.join(" ");
}

/** Thermal-gradient 1/8 sub-block LCL bar with subtle meniscus shimmer. */
export function renderThermalLclBar(
  pct: number,
  cells: number,
  phase: number,
  pal: EvaPalette,
  staticMode = false,
): string {
  const bar = makeFineBar(pct, cells);
  const clamped = Math.max(0, Math.min(100, pct));
  const filled = Math.round((clamped / 100) * cells);
  const grad = pal.lclGradient;

  const chunks: string[] = [];
  let curColor = "";
  let buf = "";

  for (let i = 0; i < cells; i++) {
    const ch = bar[i]!;
    let color: string;
    if (i >= filled) {
      color = pal.dim;
    } else {
      const baseIdx = Math.min(
        grad.length - 1,
        Math.floor((i / Math.max(1, cells)) * grad.length),
      );
      const isMeniscus = !staticMode && i === filled - 1 && (phase & 3) === 0;
      color = isMeniscus ? pal.frameFlash : grad[baseIdx]!;
    }
    if (color !== curColor) {
      flushRun(chunks, curColor, buf);
      curColor = color;
      buf = ch;
    } else {
      buf += ch;
    }
  }
  flushRun(chunks, curColor, buf);
  return chunks.join("");
}

/** Snappy 180ms comms decode reveal for fresh bridge radio updates. */
export function formatCommsReveal(
  text: string,
  elapsedMs: number,
  pal: EvaPalette,
  animate: boolean,
): string {
  if (!text) return "";
  if (!animate || elapsedMs >= 180 || elapsedMs < 0) {
    return paint(pal.muted, text);
  }
  const ratio = Math.max(0.1, elapsedMs / 180);
  const shown = Math.max(1, Math.min(text.length, Math.ceil(text.length * ratio)));
  const revealed = text.slice(0, shown);
  const cursor = shown < text.length ? `${BOLD}${pal.accent}▓${RESET}${paint(pal.dim, "░")}` : "";
  return `${paint(pal.primary, revealed)}${cursor}`;
}

/** Ease `displayedSync` smoothly toward `syncRatio`. Returns true while still moving. */
export function stepTweens(state: CockpitState): boolean {
  const diff = state.syncRatio - state.displayedSync;
  if (Math.abs(diff) <= 0.11) {
    if (state.displayedSync !== state.syncRatio) {
      state.displayedSync = state.syncRatio;
      return true;
    }
    return false;
  }
  const next = Math.round((state.displayedSync + diff * 0.35) * 10) / 10;
  state.displayedSync =
    next === state.displayedSync
      ? Math.round((state.displayedSync + (diff > 0 ? 0.1 : -0.1)) * 10) / 10
      : next;
  return true;
}
