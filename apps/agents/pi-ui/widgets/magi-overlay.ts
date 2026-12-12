// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * magi-overlay.ts — Interactive /eva MAGI diagnostic & cockpit configuration overlay.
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
  fitAngularBorder,
  fitExactWidth,
  fmtDuration,
  fmtTokens,
  makeSignalBar,
  shortModel,
} from "../shared/format.ts";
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
} from "../shared/theme.ts";
import type { CockpitState, HudLayout, UnitPreset } from "../shared/types.ts";

export interface MagiOverlayActions {
  setUnit: (unit: UnitPreset) => void;
  cycleLayout: () => HudLayout;
  toggleAnimations: () => boolean;
  toggleHeader: () => boolean;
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
    const key = `${state.version}:${state.appearance}:${state.welcomeVisible}`;
    if (cachedWidth === width && cachedKey === key) {
      return cachedLines;
    }

    const pal = getPalette(state.unit, state.appearance);
    const borderC = (s: string) => paint(pal.frameActive, s);
    const v = borderC("┃");
    const boxW = Math.max(24, width);
    const innerW = Math.max(1, boxW - 2);
    const elapsed = fmtDuration(Math.max(0, Date.now() - state.sessionStartMs));

    const top = fitAngularBorder(
      ` ${paintBold(pal.accent, "MAGI SYSTEM // COCKPIT DIAGNOSTIC")} `,
      ` ${paint(pal.ok, "ALL GREEN")} `,
      boxW,
      borderC,
      "┏",
      "┓",
    );
    const bottom = fitAngularBorder(
      ` ${paint(pal.dim, "[1-4] Unit  [c] Layout  [a] Anim  [h] Header")} `,
      ` ${paint(pal.dim, "[Esc/q] Close")} `,
      boxW,
      borderC,
      "┗",
      "┛",
    );

    const triad = ` ${paintBold(pal.secondary, "MELCHIOR-1")}${paint(pal.dim, ":OK  ")}${paintBold(pal.accent, "BALTHASAR-2")}${paint(pal.dim, ":OK  ")}${paintBold(pal.ok, "CASPER-3")}${paint(pal.dim, ":OK")}`;
    const divider = borderC(`┣${"━".repeat(innerW)}┫`);

    const unitBadges = UNIT_PRESETS.map((p, idx) => {
      const num = idx + 1;
      const active = p.id === state.unit;
      return active
        ? paintBold(pal.accent, `[${num}:${p.tag}]`)
        : paint(pal.muted, ` ${num}:${p.tag} `);
    }).join(" ");

    const pct = state.contextPercent ?? 0;
    const lclBar = makeSignalBar(pct, 12);
    const lclColor = pct >= 90 ? pal.danger : pct >= 70 ? pal.warn : pal.ok;
    const syncColor = isBerserkMode(state) ? pal.berserk : pal.sync;

    const body = [
      triad,
      ` ${paint(pal.dim, "UNIT PRESET")}  ${unitBadges}`,
      ` ${paint(pal.dim, "HUD LAYOUT ")}  ${paintBold(pal.primary, state.layout.toUpperCase())}   ${paint(pal.dim, "ANIM")} ${paint(state.animationsEnabled ? pal.ok : pal.muted, state.animationsEnabled ? "ON" : "OFF")}   ${paint(pal.dim, "BRIEFING")} ${paint(state.welcomeVisible ? pal.ok : pal.muted, state.welcomeVisible ? "SHOWN" : "COLLAPSED")}`,
      "",
      ` ${paint(pal.dim, "CORE MODEL ")}  ${paintBold(pal.primary, shortModel(state.modelName))} ${paint(pal.dim, `(${state.providerName})`)} · ${paintBold(pal.accent, getDriveLabel(state.thinkingLevel))}`,
      ` ${paint(pal.dim, "SYNC RATIO ")}  ${paintBold(syncColor, formatSyncDisplay(state))}   ${paint(pal.dim, `PEAK ${state.stats.peakSync.toFixed(1)}%`)}   ${paint(pal.dim, `STREAK ${state.stats.streak}`)}`,
      ` ${paint(pal.dim, "LCL / CTX  ")}  ${paint(lclColor, lclBar)} ${paintBold(lclColor, `${Math.round(pct)}%`)} ${paint(pal.dim, `(${fmtTokens(state.contextTokens ?? 0)} / ${fmtTokens(state.contextWindow)})`)}`,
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
      else if (key === "a") actions.toggleAnimations();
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
