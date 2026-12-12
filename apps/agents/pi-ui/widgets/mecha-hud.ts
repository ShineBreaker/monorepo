// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * mecha-hud.ts — Below-editor EVA telemetry HUD + 10x4 pure-ASCII mecha visor.
 *
 * Strictly 1-column printable ASCII inside VISOR_FRAMES (zero ambiguous-width chars).
 * Supports three layouts: "full" (4 lines), "compact" (1 line), "minimal" (hidden).
 */

import type { ExtensionUIContext } from "@earendil-works/pi-coding-agent";
import { truncateToWidth, visibleWidth } from "@earendil-works/pi-tui";
import {
  fitExactWidth,
  fmtDuration,
  fmtTokens,
  makeFineBar,
  shortModel,
} from "../shared/format.ts";
import { EVA_ICONS as IC } from "../shared/icons.ts";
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

/**
 * Pure 10-col x 4-row 1-cell ASCII EVA visor frames.
 * Every string MUST remain exactly 10 printable ASCII characters.
 */
export const VISOR_FRAMES: Record<VisorMood, readonly [string, string, string, string]> = {
  standby: [
    "  /|==|\\  ",
    " [ o==o ] ",
    " |\\____/| ",
    "  \\====/  ",
  ],
  locked: [
    "  /|==|\\  ",
    " [ >==< ] ",
    " |\\____/| ",
    "  \\=++=/  ",
  ],
  engaging: [
    "  /|/\\|\\  ",
    " [ *==* ] ",
    " |\\====/| ",
    "  \\>>>>/  ",
  ],
  victory: [
    "  /|==|\\  ",
    " [ ^==^ ] ",
    " |\\____/| ",
    "  \\*OK*/  ",
  ],
  caution: [
    "  /|!!|\\  ",
    " [ !--! ] ",
    " |\\____/| ",
    "  \\WARN/  ",
  ],
  critical: [
    " !/|==|\\! ",
    " [ X==X ] ",
    " |\\/\\/\\/| ",
    "  \\RED!/  ",
  ],
  awaiting: [
    "  /|??|\\  ",
    " [ ?==? ] ",
    " |\\____/| ",
    "  \\AUTH/  ",
  ],
};

export const VISOR_BLINK_FRAME: readonly [string, string, string, string] = [
  "  /|==|\\  ",
  " [ -==- ] ",
  " |\\____/| ",
  "  \\====/  ",
];

export const VISOR_ENGAGING_ALT: readonly [string, string, string, string] = [
  "  /|\\/|\\  ",
  " [ o**o ] ",
  " |\\====/| ",
  "  \\<<<<</ ".slice(0, 10),
] as const;

function colorForMood(mood: VisorMood, pal: EvaPalette, berserk: boolean): string {
  if (berserk && mood === "engaging") return pal.berserk;
  switch (mood) {
    case "critical":
      return pal.danger;
    case "caution":
      return pal.warn;
    case "awaiting":
      return pal.frameAwaiting;
    case "victory":
      return pal.ok;
    case "locked":
      return pal.frameFlash;
    case "engaging":
      return pal.visor;
    case "standby":
    default:
      return pal.muted;
  }
}

function renderLclMeter(
  state: CockpitState,
  pal: EvaPalette,
  compact: boolean,
): string {
  const pct = state.contextPercent ?? 0;
  const pctNum = Math.round(pct);
  const pattern =
    pct >= 90 ? "RED" : pct >= 70 ? "AMBER" : "BLUE";
  const c = pct >= 90 ? pal.danger : pct >= 70 ? pal.warn : pal.ok;

  const cells = compact ? 6 : 8;
  const bar = makeFineBar(pct, cells);
  const filledCount = Math.round((Math.max(0, Math.min(100, pct)) / 100) * cells);
  const barStyled =
    paint(c, bar.slice(0, filledCount)) +
    paint(pal.dim, bar.slice(filledCount));

  if (compact) {
    return `${paint(pal.dim, "LCL")} ${barStyled} ${paint(c, `${pctNum}%`)}`;
  }

  const winText = state.contextWindow > 0 ? ` / ${fmtTokens(state.contextWindow)}` : "";
  return `${paint(pal.dim, `${IC.lcl} `)}${barStyled} ${paintBold(c, `${pctNum}%`)}${paint(pal.dim, winText)} ${paint(c, pattern)}`;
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
  const elapsed = fmtDuration(Math.max(0, nowMs - state.sessionStartMs));
  const syncText = formatSyncDisplay(state);
  const syncColor = berserk ? pal.berserk : pal.sync;
  const drive = getDriveLabel(state.thinkingLevel);

  if (state.layout === "compact") {
    const model = shortModel(state.modelName);
    const lcl = renderLclMeter(state, pal, true);
    const barPrefix = paintBold(pal.accent, "▌");
    const unitPart = paintBold(pal.accent, pal.unitTag);
    const corePart = `${paint(pal.primary, model)} ${paint(pal.dim, "·")} ${paint(berserk ? pal.berserk : pal.muted, drive)}`;
    const syncPart = paintBold(syncColor, `SYNC ${syncText}`);
    const timePart = paint(pal.dim, `${IC.clock}${elapsed}`);
    const sep = paint(pal.dim, " │ ");

    let line = `${barPrefix} ${unitPart}${sep}${corePart}${sep}${lcl}${sep}${syncPart}${sep}${timePart}`;
    if (width >= 96 && state.commsLine) {
      line += `${sep}${paint(pal.muted, state.commsLine)}`;
    }
    return [truncateToWidth(line, width, "")];
  }

  // Full 4-line cockpit HUD
  const rawVisor =
    state.mood === "standby" && blinking
      ? VISOR_BLINK_FRAME
      : state.mood === "engaging" && state.animationsEnabled && state.spinnerIndex % 4 >= 2
        ? VISOR_ENGAGING_ALT
        : VISOR_FRAMES[state.mood] ?? VISOR_FRAMES.standby;

  const visorColor = colorForMood(state.mood, pal, berserk);
  const visorLines = rawVisor.map((row) => `${visorColor}${row}${RESET}`);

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
    drive === "BERSERK"
      ? pal.berserk
      : drive === "OVERDRIVE" || drive === "HIGH"
        ? pal.warn
        : drive === "OFF"
          ? pal.dim
          : pal.secondary;

  const line1 = `${paint(pal.dim, "CORE ")} ${modelPart} ${providerPart} ${paint(pal.dim, "·")} ${paintBold(driveColor, drive)}`;
  const line2 = `${paint(pal.dim, "LCL  ")} ${renderLclMeter(state, pal, false)}`;
  const statsPart = paint(
    pal.dim,
    ` · T+${elapsed} · ${state.stats.turns}T/${state.stats.toolCalls}ops`,
  );
  const line3 = `${paint(pal.dim, "SYNC ")} ${paintBold(syncColor, syncText)}${statsPart}`;
  const line4 = `${paintBold(pal.accent, "COMMS")} ${paint(pal.muted, `▸ ${state.commsLine}`)}`;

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

          const blink = isBlinking() ? 1 : 0;
          const visorParity =
            state.mood === "engaging" && state.animationsEnabled
              ? state.spinnerIndex % 4 >= 2
                ? 1
                : 0
              : 0;
          const minuteBucket = Math.floor((Date.now() - state.sessionStartMs) / 60_000);
          const secBucket =
            state.workState === "engaging"
              ? Math.floor((Date.now() - state.sessionStartMs) / 1000)
              : minuteBucket;

          const key = `${state.version}:${appearance}:${blink}:${visorParity}:${secBucket}`;
          if (cachedWidth === width && cachedKey === key) {
            return cachedLines;
          }
          cachedWidth = width;
          cachedKey = key;
          cachedLines = renderMechaHudLines(state, width, blink === 1);
          return cachedLines;
        },
      };
    },
    { placement: "belowEditor" },
  );
}
