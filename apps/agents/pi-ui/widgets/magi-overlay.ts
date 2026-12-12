// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * magi-overlay.ts — Interactive /eva MAGI diagnostic & live cockpit control overlay.
 */

import type { ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import {
  decodeKittyPrintable,
  matchesKey,
  truncateToWidth,
  type Component,
  type KeybindingsManager,
  type TUI,
} from "@earendil-works/pi-tui";
import {
  fitExactWidth,
  fmtDuration,
  fmtTokens,
  makeSignalBar,
  shortModel,
} from "../shared/format.ts";
import {
  renderDualRowOscilloscope,
  renderLivingBorder,
  renderThermalLclBar,
  sinLut,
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
  UNIT_PRESETS,
  type EvaPalette,
} from "../shared/theme.ts";
import type {
  CockpitState,
  HudLayout,
  MotionMode,
  UnitPreset,
} from "../shared/types.ts";
import { renderAnimatedVisor } from "./mecha-hud.ts";

export interface MagiOverlayActions {
  setUnit: (unit: UnitPreset) => void;
  cycleLayout: () => HudLayout;
  cycleMotion?: () => MotionMode;
  toggleAnimations?: () => boolean;
  toggleHeader: () => boolean;
}

function renderMagiNodeMeter(
  name: string,
  offset: number,
  phase: number,
  pal: EvaPalette,
  staticMode: boolean,
): string {
  const ratio = staticMode
    ? 85
    : 70 + Math.round((sinLut(phase * 8 + offset * 42) + 1) * 14);
  const bar = makeSignalBar(ratio, 5);
  const color = offset === 0 ? pal.secondary : offset === 1 ? pal.accent : pal.ok;
  return `${paintBold(color, name)} ${paint(color, bar)}`;
}

export function createMagiOverlayComponent(
  getState: () => CockpitState,
  actions: MagiOverlayActions,
  keybindings: KeybindingsManager,
  tui: TUI,
  done: () => void,
): Component {
  let cachedWidth = -1;
  let cachedKey = "";
  let cachedLines: readonly string[] = [];

  const invalidate = () => {
    cachedWidth = -1;
    cachedKey = "";
  };

  const renderOverlay = (width: number): readonly string[] => {
    const state = getState();
    const staticMode = state.motionMode === "off";
    const phaseKey = staticMode ? 0 : state.animPhase;
    const key = `${state.version}:${state.appearance}:${state.motionMode}:${state.welcomeVisible}:${phaseKey}`;
    if (cachedWidth === width && cachedKey === key) {
      return cachedLines;
    }

    const pal = getPalette(state.unit, state.appearance);
    const railStyle = staticMode ? "static" : "energy";
    const v = paint(pal.frameActive, "┃");
    const boxW = Math.max(24, width);
    const innerW = Math.max(1, boxW - 2);
    const elapsed = fmtDuration(Math.max(0, Date.now() - state.sessionStartMs));

    const top = renderLivingBorder(
      ` ${paintBold(pal.accent, "MAGI SYSTEM // COCKPIT DIAGNOSTIC")} `,
      ` ${paint(pal.ok, "ALL GREEN")} `,
      boxW,
      "┏",
      "┓",
      pal,
      railStyle,
      state.animPhase,
    );
    const bottom = renderLivingBorder(
      ` ${paint(pal.dim, "[1-4] Unit  [c] Layout  [m] Motion  [h] Header")} `,
      ` ${paint(pal.dim, "[Esc/q] Close")} `,
      boxW,
      "┗",
      "┛",
      pal,
      railStyle,
      state.animPhase + 7,
    );

    const triad = ` ${renderMagiNodeMeter("MELCHIOR-1", 0, state.animPhase, pal, staticMode)}  ${renderMagiNodeMeter("BALTHASAR-2", 1, state.animPhase, pal, staticMode)}  ${renderMagiNodeMeter("CASPER-3", 2, state.animPhase, pal, staticMode)}`;
    const divider = paint(pal.frameIdle, `┣${"━".repeat(innerW)}┫`);

    const unitBadges = UNIT_PRESETS.map((p, idx) => {
      const num = idx + 1;
      const active = p.id === state.unit;
      return active
        ? paintBold(pal.accent, `[${num}:${p.tag}]`)
        : paint(pal.muted, ` ${num}:${p.tag} `);
    }).join(" ");

    const pct = state.contextPercent ?? 0;
    const lclBar = renderThermalLclBar(pct, 12, state.animPhase, pal, staticMode);
    const lclColor = pct >= 90 ? pal.danger : pct >= 70 ? pal.warn : pal.ok;
    const syncColor = isBerserkMode(state) ? pal.berserk : pal.sync;
    const motionColor =
      state.motionMode === "rich"
        ? pal.ok
        : state.motionMode === "eco"
          ? pal.warn
          : pal.muted;

    const visor = renderAnimatedVisor(state, false, pal);
    const waveCols = Math.max(10, Math.min(34, innerW - 26));
    const [waveTop, waveBot] = renderDualRowOscilloscope(
      waveCols,
      state.animPhase,
      state.displayedSync,
      pal,
      staticMode,
    );

    const visualRows = [
      ` ${paint(pal.dim, "SYNC WAVE  ")} ${waveTop}   ${visor[0]!}`,
      ` ${paintBold(syncColor, formatSyncDisplay(state, state.displayedSync).padEnd(11))} ${waveBot}   ${visor[1]!}`,
      ` ${paint(pal.dim, `PEAK ${state.stats.peakSync.toFixed(1)}% · STREAK ${state.stats.streak}`.padEnd(11 + 1 + waveCols))}   ${visor[2]!}`,
      ` ${paint(pal.dim, `DRIVE ${getDriveLabel(state.thinkingLevel)}`.padEnd(11 + 1 + waveCols))}   ${visor[3]!}`,
    ];

    const body = [
      triad,
      ` ${paint(pal.dim, "UNIT PRESET")}  ${unitBadges}`,
      ` ${paint(pal.dim, "HUD LAYOUT ")}  ${paintBold(pal.primary, state.layout.toUpperCase())}   ${paint(pal.dim, "MOTION")} ${paintBold(motionColor, state.motionMode.toUpperCase())}   ${paint(pal.dim, "BRIEFING")} ${paint(state.welcomeVisible ? pal.ok : pal.muted, state.welcomeVisible ? "SHOWN" : "COLLAPSED")}`,
      "",
      ...visualRows,
      "",
      ` ${paint(pal.dim, "CORE MODEL ")}  ${paintBold(pal.primary, shortModel(state.modelName))} ${paint(pal.dim, `(${state.providerName})`)}`,
      ` ${paint(pal.dim, "LCL / CTX  ")}  ${lclBar} ${paintBold(lclColor, `${Math.round(pct)}%`)} ${paint(pal.dim, `(${fmtTokens(state.contextTokens ?? 0)} / ${fmtTokens(state.contextWindow)})`)}`,
      ` ${paint(pal.dim, "SORTIE OPS ")}  ${paint(pal.primary, `${state.stats.turns} turns · ${state.stats.toolCalls} tools · ${state.stats.toolErrors} err`)}   ${paint(pal.dim, `T+${elapsed}`)}`,
      ` ${paint(pal.dim, "USAGE      ")}  ${paint(pal.muted, `in ${fmtTokens(state.stats.totalInputTokens)} · out ${fmtTokens(state.stats.totalOutputTokens)} · $${state.stats.totalCost.toFixed(4)}`)}`,
      ` ${paint(pal.dim, "COMMS LOG  ")}  ${paint(pal.muted, state.commsLine)}`,
    ];

    const lines = [
      top,
      `${v}${fitExactWidth(body[0]!, innerW)}${v}`,
      divider,
      ...body.slice(1).map((line) => `${v}${fitExactWidth(line, innerW)}${v}`),
      bottom,
    ].map((l) => truncateToWidth(l, width, ""));

    cachedWidth = width;
    cachedKey = key;
    cachedLines = lines;
    return lines;
  };

  return {
    invalidate,
    render: renderOverlay,
    handleInput(data: string): void {
      if (
        keybindings.matches(data, "tui.select.cancel") ||
        keybindings.matches(data, "tui.select.confirm") ||
        matchesKey(data, "escape") ||
        matchesKey(data, "enter")
      ) {
        done();
        return;
      }

      const key = (decodeKittyPrintable(data) ?? data).toLowerCase();
      if (key === "q") {
        done();
        return;
      }
      if (key === "1") actions.setUnit("nerv");
      else if (key === "2") actions.setUnit("01");
      else if (key === "3") actions.setUnit("02");
      else if (key === "4") actions.setUnit("00");
      else if (key === "c") actions.cycleLayout();
      else if (key === "m" || key === "a") {
        if (actions.cycleMotion) actions.cycleMotion();
        else actions.toggleAnimations?.();
      }
      else if (key === "h") actions.toggleHeader();
      else return;

      invalidate();
      tui.requestRender();
    },
  };
}

export async function openMagiOverlay(
  ctx: ExtensionCommandContext,
  getState: () => CockpitState,
  actions: MagiOverlayActions,
): Promise<void> {
  await ctx.ui.custom<void>(
    (tui, _theme, keybindings, done) =>
      createMagiOverlayComponent(
        getState,
        actions,
        keybindings as unknown as KeybindingsManager,
        tui,
        () => done(undefined),
      ),
    {
      overlay: true,
      overlayOptions: {
        anchor: "center",
        width: "78%",
        minWidth: 44,
      },
    },
  );
}
