// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * mecha-hud.ts — Below-editor EVA telemetry HUD + two-tone multi-frame ASCII visor.
 *
 * Strictly 1-column printable ASCII inside VISOR_SEQUENCES (zero ambiguous-width chars).
 * Supports three layouts: "full" (4 lines), "compact" (1 line), "minimal" (hidden).
 */

import type { ExtensionUIContext } from "@earendil-works/pi-coding-agent";
import { truncateToWidth, visibleWidth } from "@earendil-works/pi-tui";
import {
  fitExactWidth,
  fmtTokens,
  shortModel,
} from "../shared/format.ts";
import { EVA_ICONS as IC } from "../shared/icons.ts";
import { driveText, formatDuration, t } from "../shared/i18n.ts";
import {
  formatCommsReveal,
  renderBrailleWave,
  renderMagiTriadLeds,
  renderThermalLclBar,
  type WaveMode,
} from "../shared/motion.ts";
import {
  formatSyncDisplay,
  getDriveLabel,
  isBerserkMode,
} from "../shared/telemetry.ts";
import {
  getPalette,
  paint,
  paintBold,
  RESET,
  type EvaPalette,
} from "../shared/theme.ts";
import type { CockpitState, VisorMood } from "../shared/types.ts";

export const VISOR_WIDTH = 10;
const EMPTY_LINES: readonly string[] = Object.freeze([]);

export type VisorFrame = readonly [string, string, string, string];

/**
 * Multi-frame 10-col x 4-row pure 1-cell ASCII EVA visor animation sequences.
 * Every single string MUST remain exactly 10 printable ASCII characters (0x20..0x7E).
 */
export const VISOR_SEQUENCES: Record<VisorMood, readonly VisorFrame[]> = {
  standby: [
    ["  /|==|\\  ", " [ o==o ] ", " |\\____/| ", "  \\====/  "],
    ["  /|==|\\  ", " [ o==o ] ", " |\\____/| ", "  \\====/  "],
    ["  /|==|\\  ", " [ o=o  ] ", " |\\____/| ", "  \\====/  "],
    ["  /|==|\\  ", " [  o=o ] ", " |\\____/| ", "  \\====/  "],
    ["  /|==|\\  ", " [ -==- ] ", " |\\____/| ", "  \\====/  "],
    ["  /|==|\\  ", " [ .==. ] ", " |\\____/| ", "  \\====/  "],
  ],
  locked: [
    ["  /|==|\\  ", " [ >==< ] ", " |\\____/| ", "  \\=++=/  "],
    ["  /|++|\\  ", " [ *==* ] ", " |\\____/| ", "  \\====/  "],
    ["  /|==|\\  ", " [ >==< ] ", " |\\____/| ", "  \\=++=/  "],
  ],
  engaging: [
    ["  /|/\\|\\  ", " [ *... ] ", " |\\====/| ", "  \\>>>>/  "],
    ["  /|\\/\\|  ", " [ .*.. ] ", " |\\----/| ", "  \\>>>>/  "],
    ["  /|/\\|\\  ", " [ ..*. ] ", " |\\====/| ", "  \\>>>>/  "],
    ["  /|\\/\\|  ", " [ ...* ] ", " |\\----/| ", "  \\<<<</  "],
    ["  /|/\\|\\  ", " [ ..*. ] ", " |\\====/| ", "  \\<<<</  "],
    ["  /|\\/\\|  ", " [ .*.. ] ", " |\\----/| ", "  \\<<<</  "],
    ["  /|/\\|\\  ", " [ o==o ] ", " |\\++++/| ", "  \\>>>>/  "],
    ["  /|\\/\\|  ", " [ *==* ] ", " |\\====/| ", "  \\<<<</  "],
  ],
  victory: [
    ["  /|==|\\  ", " [ ^==^ ] ", " |\\____/| ", "  \\*OK*/  "],
    [" *|!==|!* ", " [ ^++^ ] ", " |\\____/| ", "  \\+OK+/  "],
    ["  /|==|\\  ", " [ ^**^ ] ", " |\\====/| ", "  \\*OK*/  "],
    [" +|!==|!+ ", " [ ^==^ ] ", " |\\____/| ", "  \\*OK*/  "],
    ["  /|==|\\  ", " [ ^_^  ] ", " |\\____/| ", "  \\+OK+/  "],
    ["  /|==|\\  ", " [  ^_^ ] ", " |\\____/| ", "  \\*OK*/  "],
  ],
  caution: [
    ["  /|!!|\\  ", " [ !--! ] ", " |\\____/| ", "  \\WARN/  "],
    [" !/|!!|\\! ", " [ !..! ] ", " |\\----/| ", "  \\WARN/  "],
    ["  /|!!|\\  ", " [ !--! ] ", " |\\____/| ", "  \\----/  "],
    [" !/|==|\\! ", " [ !**! ] ", " |\\____/| ", "  \\WARN/  "],
  ],
  critical: [
    [" !/|==|\\! ", " [ X==X ] ", " |\\/\\/\\/| ", "  \\RED!/  "],
    [" #/|!!|\\# ", " [ X++X ] ", " |/\\/\\/\\| ", "  \\!RED/  "],
    [" !/|==|\\! ", " [ *XX* ] ", " |\\/\\/\\/| ", "  \\RED!/  "],
    [" #/|!!|\\# ", " [ X--X ] ", " |/\\/\\/\\| ", "  \\!!!!/  "],
  ],
  awaiting: [
    ["  /|??|\\  ", " [ ?==? ] ", " |\\____/| ", "  \\AUTH/  "],
    ["  /|??|\\  ", " [ ?..  ] ", " |\\____/| ", "  \\AUTH/  "],
    ["  /|??|\\  ", " [  ..? ] ", " |\\____/| ", "  \\..../  "],
    ["  /|??|\\  ", " [ ?**? ] ", " |\\____/| ", "  \\AUTH/  "],
  ],
};

export const VISOR_BLINK_FRAME: VisorFrame = VISOR_SEQUENCES.standby[4]!;

function opticColorForMood(
  mood: VisorMood,
  phase: number,
  pal: EvaPalette,
  berserk: boolean,
  staticMode: boolean,
): string {
  if (berserk && mood === "engaging") return pal.berserk;
  switch (mood) {
    case "critical":
      return (phase & 1) === 0 || staticMode ? pal.danger : pal.warn;
    case "caution":
      return pal.warn;
    case "awaiting":
      return pal.frameAwaiting;
    case "victory":
      return pal.ok;
    case "locked":
      return pal.frameFlash;
    case "engaging":
    case "standby":
    default: {
      if (staticMode) return pal.visor;
      const glow = pal.visorGlow;
      const cycle = (glow.length - 1) * 2;
      const step = Math.floor(phase / 2) % cycle;
      const idx = step < glow.length ? step : cycle - step;
      return glow[idx]!;
    }
  }
}

function isOpticGlyph(ch: string): boolean {
  return (
    ch !== " " &&
    ch !== "/" &&
    ch !== "\\" &&
    ch !== "[" &&
    ch !== "]" &&
    ch !== "|" &&
    ch !== "_" &&
    ch !== "=" &&
    ch !== "-"
  );
}

/** Paint a 10-col visor row with metallic shell + breathing luminous optics. */
function paintTwoToneVisorRow(
  row: string,
  shellAnsi: string,
  opticAnsi: string,
): string {
  let out = "";
  let curColor = "";
  let buf = "";

  for (let i = 0; i < row.length; i++) {
    const ch = row[i]!;
    const color = ch === " " ? "" : isOpticGlyph(ch) ? opticAnsi : shellAnsi;
    if (color !== curColor) {
      if (buf) out += curColor ? `${curColor}${buf}${RESET}` : buf;
      curColor = color;
      buf = ch;
    } else {
      buf += ch;
    }
  }
  if (buf) out += curColor ? `${curColor}${buf}${RESET}` : buf;
  return out;
}

export function selectVisorFrame(
  state: CockpitState,
  blinking: boolean,
): VisorFrame {
  if (state.mood === "standby" && blinking) {
    return VISOR_BLINK_FRAME;
  }
  const seq = VISOR_SEQUENCES[state.mood] ?? VISOR_SEQUENCES.standby;
  if (state.motionMode === "off" || seq.length === 1) {
    return seq[0]!;
  }
  if (state.mood === "standby") {
    // Organic standby cycle: mostly calm 0, occasional glance 2/3, rare blink 4
    const slot = Math.floor(state.animPhase / 3) % 24;
    if (slot === 7 || slot === 8) return seq[2]!;
    if (slot === 15 || slot === 16) return seq[3]!;
    if (slot === 21) return seq[4]!;
    if (slot === 23) return seq[5]!;
    return seq[0]!;
  }
  const divisor = state.mood === "engaging" ? 1 : 2;
  const idx = Math.floor(state.animPhase / divisor) % seq.length;
  return seq[idx]!;
}

/** Render the animated 10x4 two-tone EVA visor (shared with MagiOverlay). */
export function renderAnimatedVisor(
  state: CockpitState,
  blinking: boolean,
  pal: EvaPalette,
): readonly string[] {
  const staticMode = state.motionMode === "off";
  const frame = selectVisorFrame(state, blinking);
  const berserk = isBerserkMode(state);
  const opticAnsi = opticColorForMood(
    state.mood,
    state.animPhase,
    pal,
    berserk,
    staticMode,
  );
  const shellAnsi =
    state.mood === "critical"
      ? pal.danger
      : state.mood === "caution"
        ? pal.warn
        : pal.visorShell;
  return frame.map((row) => paintTwoToneVisorRow(row, shellAnsi, opticAnsi));
}

function resolveWaveMode(state: CockpitState, nowMs: number): WaveMode {
  if (isBerserkMode(state)) return "berserk";
  if (state.mood === "critical" || state.mood === "caution") return "erratic";
  if (state.mood === "victory") return "victory";
  if (nowMs < state.toolBurstUntilMs) return "pulse";
  if (state.workState === "engaging") return "harmonic";
  return "calm";
}

function renderLclMeter(
  state: CockpitState,
  pal: EvaPalette,
  compact: boolean,
): string {
  const pct = state.contextPercent ?? 0;
  const pctNum = Math.round(pct);
  const c = pct >= 90 ? pal.danger : pct >= 70 ? pal.warn : pal.ok;
  const staticMode = state.motionMode === "off";
  const cells = compact ? 6 : 8;
  const barStyled = renderThermalLclBar(
    pct,
    cells,
    state.animPhase,
    pal,
    staticMode,
  );

  if (compact) {
    return `${paint(pal.dim, t(state.locale, "hud.lcl"))} ${barStyled} ${paint(c, `${pctNum}%`)}`;
  }

  const winText =
    state.contextWindow > 0 ? ` / ${fmtTokens(state.contextWindow)}` : "";
  const patternLabel = t(
    state.locale,
    pct >= 90 ? "hud.pattern.red" : pct >= 70 ? "hud.pattern.amber" : "hud.pattern.blue",
  );
  return `${barStyled} ${paintBold(c, `${pctNum}%`)}${paint(pal.dim, winText)} ${paint(c, patternLabel)}`;
}

export function renderMechaHudLines(
  state: CockpitState,
  width: number,
  blinking: boolean,
  nowMs = Date.now(),
): readonly string[] {
  if (state.layout === "minimal" || width < 14) {
    return EMPTY_LINES;
  }

  const pal = getPalette(state.unit, state.appearance);
  const berserk = isBerserkMode(state);
  const staticMode = state.motionMode === "off";
  const elapsed = formatDuration(Math.max(0, nowMs - state.sessionStartMs), state.locale);
  const syncText = formatSyncDisplay(state, state.displayedSync);
  const syncColor = berserk ? pal.berserk : pal.sync;
  const rawDrive = getDriveLabel(state.thinkingLevel);
  const drive = driveText(state.locale, rawDrive);
  const waveMode = resolveWaveMode(state, nowMs);
  const magiLeds = renderMagiTriadLeds(
    state.animPhase,
    state.workState,
    nowMs - state.bootStartMs,
    pal,
    staticMode,
  );

  if (state.layout === "compact") {
    const model = shortModel(state.modelName);
    const lcl = renderLclMeter(state, pal, true);
    const barPrefix = paintBold(pal.accent, "▌");
    const unitPart = paintBold(pal.accent, pal.unitTag);
    const wave = renderBrailleWave(
      6,
      state.animPhase,
      waveMode,
      state.displayedSync,
      pal,
      staticMode,
    );
    const corePart = `${paint(pal.primary, model)} ${paint(pal.dim, "·")} ${paint(berserk ? pal.berserk : pal.muted, drive)}`;
    const syncPart = `${paintBold(syncColor, `${t(state.locale, "hud.sync")} ${syncText}`)} ${wave}`;
    const timePart = paint(pal.dim, `${IC.clock} ${elapsed}`);
    const sep = paint(pal.dim, " │ ");

    let line = `${barPrefix} ${unitPart} ${magiLeds}${sep}${corePart}${sep}${lcl}${sep}${syncPart}${sep}${timePart}`;
    if (width >= 108 && state.commsLine) {
      line += `${sep}${paint(pal.muted, state.commsLine)}`;
    }
    return [truncateToWidth(line, width, "")];
  }

  // Full 4-line cockpit HUD
  const visorLines = renderAnimatedVisor(state, blinking, pal);
  if (width < 34) {
    return visorLines.map((line) => truncateToWidth(line, width, ""));
  }

  const gap = 2;
  const leftW = width - VISOR_WIDTH - gap;

  const modelPart = state.modelFlashActive
    ? paintBold(pal.frameFlash, shortModel(state.modelName))
    : paintBold(pal.primary, shortModel(state.modelName));
  const providerPart = paint(pal.dim, `(${state.providerName})`);
  const driveColor =
    rawDrive === "BERSERK"
      ? pal.berserk
      : rawDrive === "OVERDRIVE" || rawDrive === "HIGH"
        ? pal.warn
        : rawDrive === "OFF"
          ? pal.dim
          : pal.secondary;

  const line1 = `${paint(pal.dim, `${t(state.locale, "hud.core")} `)} ${modelPart} ${providerPart} ${paint(pal.dim, "·")} ${paintBold(driveColor, drive)}  ${magiLeds}`;
  const lclLabel = IC.lcl === "LCL" ? t(state.locale, "hud.lcl") : IC.lcl;
  const line2 = `${paint(pal.dim, `${lclLabel}  `)} ${renderLclMeter(state, pal, false)}`;

  const waveCols = leftW >= 62 ? 14 : leftW >= 48 ? 8 : 0;
  const wavePart =
    waveCols > 0
      ? ` ${renderBrailleWave(waveCols, state.animPhase, waveMode, state.displayedSync, pal, staticMode)}`
      : "";
  const statsPart = paint(
    pal.dim,
    t(state.locale, "hud.stats", {
      duration: elapsed,
      turns: state.stats.turns,
      ops: state.stats.toolCalls,
    }),
  );
  const line3 = `${paint(pal.dim, `${t(state.locale, "hud.sync")} `)} ${paintBold(syncColor, syncText)}${wavePart}${statsPart}`;

  const commsElapsed = nowMs - state.commsChangedAtMs;
  const commsText = formatCommsReveal(
    state.commsLine,
    commsElapsed,
    pal,
    !staticMode,
  );
  const line4 = `${paintBold(pal.accent, t(state.locale, "hud.comms"))} ${paint(pal.dim, "▸")} ${commsText}`;

  const infoLines = [line1, line2, line3, line4];
  const out: string[] = [];
  for (let i = 0; i < 4; i++) {
    const left = fitExactWidth(infoLines[i]!, leftW);
    out.push(`${left}${" ".repeat(gap)}${visorLines[i]!}`);
  }
  return out;
}

export function createMechaHudWidget(
  ui: ExtensionUIContext,
  getState: () => CockpitState,
  isBlinking: () => boolean,
): void {
  ui.setWidget(
    "pi-eva-hud",
    (_tui, theme) => {
      let cachedWidth = -1;
      let cachedKey = "";
      let cachedLines: readonly string[] = EMPTY_LINES;

      return {
        invalidate(): void {
          cachedWidth = -1;
          cachedKey = "";
        },
        render(width: number): readonly string[] {
          const state = getState();
          const appearance = theme.appearance === "light" ? "light" : "dark";
          if (state.appearance !== appearance) state.appearance = appearance;

          const nowMs = Date.now();
          const blink = isBlinking() ? 1 : 0;
          const phaseKey = state.motionMode === "off" ? 0 : state.animPhase;
          const secBucket =
            state.workState === "engaging"
              ? Math.floor((nowMs - state.sessionStartMs) / 1000)
              : Math.floor((nowMs - state.sessionStartMs) / 60_000);
          const commsRevealing =
            state.motionMode !== "off" && nowMs - state.commsChangedAtMs < 200
              ? Math.floor((nowMs - state.commsChangedAtMs) / 40)
              : -1;

          const key = `${state.version}:${appearance}:${state.motionMode}:${phaseKey}:${blink}:${secBucket}:${commsRevealing}`;
          if (cachedWidth === width && cachedKey === key) {
            return cachedLines;
          }
          cachedWidth = width;
          cachedKey = key;
          cachedLines = renderMechaHudLines(state, width, blink === 1, nowMs);
          return cachedLines;
        },
      };
    },
    { placement: "belowEditor" },
  );
}
