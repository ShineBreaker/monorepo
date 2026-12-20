// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * magi-overlay.ts — Interactive /eva MAGI diagnostic & live cockpit control overlay.
 */

import type { ExtensionContext } from "@earendil-works/pi-coding-agent";
import {
  decodeKittyPrintable,
  matchesKey,
  truncateToWidth,
  visibleWidth,
  type Component,
  type KeybindingsManager,
  type TUI,
  type TuiMouseEvent,
} from "@earendil-works/pi-tui";
import {
  fitExactWidth,
  fmtTokens,
  makeSignalBar,
  shortModel,
} from "../shared/format.ts";
import { driveText, formatDuration, layoutText, modeText, t } from "../shared/i18n.ts";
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
  CockpitLocale,
  HudLayout,
  MotionMode,
  UnitPreset,
} from "../shared/types.ts";
import { renderAnimatedVisor } from "./mecha-hud.ts";

export interface MagiOverlayActions {
  setUnit: (unit: UnitPreset) => void;
  cycleLayout: () => HudLayout;
  cycleMotion: () => MotionMode;
  cycleLocale: () => CockpitLocale;
  toggleHeader: () => boolean;
}

const UNIT_ROW_Y = 3;
const CONTROL_ROW_Y = 4;

function unitBadgeLabel(index: number, active: boolean): string {
  const preset = UNIT_PRESETS[index]!;
  const number = index + 1;
  return active ? `[${number}:${preset.tag}]` : ` ${number}:${preset.tag} `;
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
  let unitRowStartX = 1 + visibleWidth(` ${t(getState().locale, "overlay.unit")}  `);
  let controlTargets: { start: number; end: number; action: "layout" | "motion" | "header" | "locale" }[] = [];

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
    const elapsed = formatDuration(Math.max(0, Date.now() - state.sessionStartMs), state.locale);

    const statusKey =
      state.contextPercent !== null && state.contextPercent >= 90
        ? "overlay.status.pattern"
        : state.workState === "awaiting"
          ? "overlay.status.awaiting"
          : state.mood === "caution"
            ? "overlay.status.caution"
            : state.workState === "engaging"
              ? "overlay.status.active"
              : "overlay.status.nominal";

    const top = renderLivingBorder(
      ` ${paintBold(pal.accent, t(state.locale, "header.overlay.title"))} `,
      ` ${paint(
        state.contextPercent !== null && state.contextPercent >= 90
          ? pal.danger
          : state.workState === "awaiting"
            ? pal.frameAwaiting
            : state.mood === "caution"
              ? pal.warn
              : pal.ok,
        t(state.locale, statusKey),
      )} `,
      boxW,
      "┏",
      "┓",
      pal,
      railStyle,
      state.animPhase,
    );
    const bottom = renderLivingBorder(
      ` ${paint(pal.dim, t(state.locale, "header.overlay.reopen"))} `,
      ` ${paint(pal.dim, t(state.locale, "header.overlay.close"))} `,
      boxW,
      "┗",
      "┛",
      pal,
      railStyle,
      state.animPhase + 7,
    );

    const triad = ` ${renderMagiNodeMeter(t(state.locale, "overlay.triad.melchior"), 0, state.animPhase, pal, staticMode)}  ${renderMagiNodeMeter(t(state.locale, "overlay.triad.balthasar"), 1, state.animPhase, pal, staticMode)}  ${renderMagiNodeMeter(t(state.locale, "overlay.triad.casper"), 2, state.animPhase, pal, staticMode)}`;
    const divider = paint(pal.frameIdle, `┣${"━".repeat(innerW)}┫`);

    const unitBadges = UNIT_PRESETS.map((p, idx) => {
      const active = p.id === state.unit;
      return active
        ? paintBold(pal.accent, unitBadgeLabel(idx, true))
        : paint(pal.muted, unitBadgeLabel(idx, false));
    }).join(" ");
    unitRowStartX = 1 + visibleWidth(` ${t(state.locale, "overlay.unit")}  `);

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

    const controlCells = [
      {
        action: "layout" as const,
        label: `${t(state.locale, "overlay.layout")} [${layoutText(state.locale, state.layout)}]`,
        color: pal.primary,
      },
      {
        action: "motion" as const,
        label: `${t(state.locale, "overlay.motion")} [${modeText(state.locale, state.motionMode)}]`,
        color: motionColor,
      },
      {
        action: "header" as const,
        label: `${t(state.locale, "overlay.briefing")} [${t(state.locale, state.welcomeVisible ? "overlay.shown" : "overlay.hidden")}]`,
        color: state.welcomeVisible ? pal.ok : pal.muted,
      },
      {
        action: "locale" as const,
        label: `${t(state.locale, "overlay.language")} [${t(state.locale, "lang.name")}]`,
        color: pal.accent,
      },
    ];
    let controlX = 2;
    controlTargets = controlCells.map((control) => {
      const start = controlX;
      const end = start + visibleWidth(control.label);
      controlX = end + 3;
      return { start, end, action: control.action };
    });
    const controlLine = ` ${controlCells.map((control) =>
      paint(control.color, control.label),
    ).join("   ")}`;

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
      ` ${paint(pal.dim, fitExactWidth(t(state.locale, "overlay.wave"), 11))} ${waveTop}   ${visor[0]!}`,
      ` ${paintBold(syncColor, fitExactWidth(formatSyncDisplay(state, state.displayedSync), 11))} ${waveBot}   ${visor[1]!}`,
      ` ${paint(pal.dim, fitExactWidth(t(state.locale, "overlay.peak", {
        sync: state.stats.peakSync.toFixed(1),
        streak: state.stats.streak,
      }), 11 + 1 + waveCols))}   ${visor[2]!}`,
      ` ${paint(pal.dim, fitExactWidth(t(state.locale, "overlay.drive", {
        drive: driveText(state.locale, getDriveLabel(state.thinkingLevel)),
      }), 11 + 1 + waveCols))}   ${visor[3]!}`,
    ];

    const body = [
      triad,
      ` ${paint(pal.dim, t(state.locale, "overlay.unit"))}  ${unitBadges}`,
      controlLine,
      "",
      ...visualRows,
      "",
      ` ${paint(pal.dim, t(state.locale, "overlay.model"))}  ${paintBold(pal.primary, shortModel(state.modelName))} ${paint(pal.dim, `(${state.providerName})`)}`,
      ` ${paint(pal.dim, t(state.locale, "overlay.context"))}  ${lclBar} ${paintBold(lclColor, `${Math.round(pct)}%`)} ${paint(pal.dim, `(${fmtTokens(state.contextTokens ?? 0)} / ${fmtTokens(state.contextWindow)})`)}`,
      ` ${paint(pal.dim, t(state.locale, "overlay.ops"))}  ${paint(pal.primary, t(state.locale, "overlay.ops.value", {
        turns: state.stats.turns,
        tools: state.stats.toolCalls,
        errors: state.stats.toolErrors,
      }))}   ${paint(pal.dim, `T+${elapsed}`)}`,
      ` ${paint(pal.dim, t(state.locale, "overlay.usage"))}  ${paint(pal.muted, t(state.locale, "overlay.usage.value", {
        input: fmtTokens(state.stats.totalInputTokens),
        output: fmtTokens(state.stats.totalOutputTokens),
        cost: state.stats.totalCost.toFixed(4),
      }))}`,
      ` ${paint(pal.dim, t(state.locale, "overlay.comms"))}  ${paint(pal.muted, state.commsLine)}`,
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
    handleMouse(event: TuiMouseEvent): { handled: true; render: true } | undefined {
      if (event.type !== "click" || event.button !== "left") return undefined;

      if (event.y === UNIT_ROW_Y) {
        let start = unitRowStartX;
        for (let index = 0; index < UNIT_PRESETS.length; index++) {
          const label = unitBadgeLabel(index, UNIT_PRESETS[index]!.id === getState().unit);
          const labelWidth = visibleWidth(label);
          if (event.x >= start && event.x < start + labelWidth) {
            actions.setUnit(UNIT_PRESETS[index]!.id);
            invalidate();
            tui.requestRender();
            return { handled: true, render: true };
          }
          start += labelWidth + 1;
        }
        return undefined;
      }

      if (event.y === CONTROL_ROW_Y) {
        const target = controlTargets.find(
          (control) => event.x >= control.start && event.x < control.end,
        );
        if (!target) return undefined;
        if (target.action === "layout") actions.cycleLayout();
        else if (target.action === "motion") actions.cycleMotion();
        else if (target.action === "header") actions.toggleHeader();
        else actions.cycleLocale();
        invalidate();
        tui.requestRender();
        return { handled: true, render: true };
      }

      return undefined;
    },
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
      else if (key === "m" || key === "a") actions.cycleMotion();
      else if (key === "h") actions.toggleHeader();
      else if (key === "l") actions.cycleLocale();
      else return;

      invalidate();
      tui.requestRender();
    },
  };
}

export async function openMagiOverlay(
  ctx: Pick<ExtensionContext, "ui">,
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
      blocked: {
        kind: "question",
        message: t(getState().locale, "overlay.blocked"),
      },
      overlayOptions: {
        anchor: "center",
        width: "78%",
        minWidth: 44,
        maxHeight: "90%",
      },
    },
  );
}
