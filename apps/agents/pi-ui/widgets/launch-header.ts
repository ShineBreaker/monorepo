// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * launch-header.ts — Instant t=0 NERV launch briefing header with living phosphor craft.
 *
 * Cleared on agent_start to yield full screen space to the conversation.
 * All text information is readable at t=0; motion enhances the emblem, dual-wave
 * harmonic oscilloscope, MAGI ignition LEDs, and traveling frame sheen.
 */

import type { Theme } from "@earendil-works/pi-coding-agent";
import type { Component } from "@earendil-works/pi-tui";
import { truncateToWidth, visibleWidth } from "@earendil-works/pi-tui";
import type {
  AgenoteHealth,
  LoadedCounts,
  RecentSessionInfo,
} from "../data/plugin-bridge.ts";
import {
  fitExactWidth,
  formatBytes,
  makeSignalBar,
  shortModel,
} from "../shared/format.ts";
import { EVA_ICONS as IC } from "../shared/icons.ts";
import {
  renderDualRowOscilloscope,
  renderLivingBorder,
  renderMagiTriadLeds,
  type RailStyle,
} from "../shared/motion.ts";
import { formatTimeAgo, t, type CopyKey } from "../shared/i18n.ts";
import { getSortieGreeting } from "../shared/telemetry.ts";
import {
  BOLD,
  getPalette,
  paint,
  paintBold,
  RESET,
  type EvaPalette,
} from "../shared/theme.ts";
import type { CockpitLocale, CockpitState } from "../shared/types.ts";

export interface LaunchWelcomeData {
  version: number;
  tips: readonly CopyKey[];
  loaded: LoadedCounts;
  recent: readonly RecentSessionInfo[];
  agenote: AgenoteHealth | null;
}

const TIP_KEYS: readonly CopyKey[] = [
  "header.tip.eva",
  "header.tip.commands",
  "header.tip.drive",
  "header.tip.files",
  "header.tip.thinking",
  "header.tip.tools",
  "header.tip.abort",
  "header.tip.compact",
  "header.tip.resume",
];

export function pickWelcomeTips(n = 3): CopyKey[] {
  const pool = [...TIP_KEYS];
  for (let i = pool.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [pool[i], pool[j]] = [pool[j]!, pool[i]!];
  }
  return pool.slice(0, n);
}

const EVA_PI_MARK = [
  "██████████    ",
  "████  ████    ",
  "████  ████    ",
  "████████  ████",
  "████      ████",
  "████      ████",
] as const;

const EMPTY_LINES: readonly string[] = Object.freeze([]);

function centerLine(text: string, width: number): string {
  const vw = visibleWidth(text);
  if (vw >= width) return truncateToWidth(text, width, "");
  const left = Math.floor((width - vw) / 2);
  const right = width - vw - left;
  return " ".repeat(left) + text + " ".repeat(right);
}

/** Paint EVA_PI_MARK with a smooth diagonal phosphor sheen wave when animated. */
function renderSheenMark(
  state: CockpitState,
  pal: EvaPalette,
  width: number,
): string[] {
  const staticMode = state.motionMode === "off";
  const sweep = staticMode ? -999 : (state.animPhase * 2) % 28;
  const ramp = pal.waveGradient;

  return EVA_PI_MARK.map((row, rIdx) => {
    if (staticMode) {
      const baseColor = rIdx < 2 ? pal.accent : rIdx < 4 ? pal.secondary : pal.primary;
      return centerLine(paintBold(baseColor, row), width);
    }

    let styled = "";
    let curColor = "";
    let buf = "";

    for (let c = 0; c < row.length; c++) {
      const ch = row[c]!;
      let color = "";
      if (ch !== " ") {
        const diag = c + rIdx * 2;
        const dist = Math.abs(diag - sweep);
        if (dist <= 1) {
          color = pal.frameFlash;
        } else if (dist <= 3) {
          color = pal.accent;
        } else {
          const gIdx = Math.min(ramp.length - 1, Math.floor((rIdx / 6) * ramp.length));
          color = ramp[gIdx]!;
        }
      }
      if (color !== curColor) {
        if (buf) styled += curColor ? `${BOLD}${curColor}${buf}${RESET}` : buf;
        curColor = color;
        buf = ch;
      } else {
        buf += ch;
      }
    }
    if (buf) styled += curColor ? `${BOLD}${curColor}${buf}${RESET}` : buf;
    return centerLine(styled, width);
  });
}

function buildLeftColumn(
  state: CockpitState,
  pal: EvaPalette,
  width: number,
  nowMs: number,
): string[] {
  const staticMode = state.motionMode === "off";
  const greeting = getSortieGreeting(new Date(nowMs).getHours(), state.locale);
  const markLines = renderSheenMark(state, pal, width);
  const [waveTop, waveBot] = renderDualRowOscilloscope(
    Math.min(20, Math.max(8, width - 4)),
    state.animPhase,
    state.displayedSync,
    pal,
    staticMode,
  );

  const modelBadge = state.modelFlashActive
    ? paintBold(pal.frameFlash, shortModel(state.modelName))
    : paintBold(pal.accent, shortModel(state.modelName));

  const bootElapsed = nowMs - state.bootStartMs;
  const magiLeds = renderMagiTriadLeds(
    state.animPhase,
    state.workState,
    bootElapsed,
    pal,
    staticMode,
  );
  const magiStatus =
    !staticMode && bootElapsed < 700
      ? paint(pal.accent, t(state.locale, "header.magi.boot"))
      : paint(pal.ok, t(state.locale, "header.magi.online"));

  return [
    centerLine(paintBold(pal.accent, `[ ${pal.unitTag} ]`), width),
    centerLine(paint(pal.muted, greeting), width),
    "",
    ...markLines,
    "",
    centerLine(waveTop, width),
    centerLine(waveBot, width),
    centerLine(modelBadge, width),
    centerLine(paint(pal.dim, state.providerName), width),
    centerLine(`${magiLeds} ${paint(pal.dim, "·")} ${magiStatus}`, width),
  ];
}

function buildRightColumn(
  locale: CockpitLocale,
  welcome: LaunchWelcomeData,
  pal: EvaPalette,
  width: number,
  nowMs: number,
): string[] {
  const rule = ` ${paint(pal.dim, "─".repeat(Math.max(0, width - 2)))}`;
  const lines: string[] = [];

  const section = (label: CopyKey) =>
    ` ${paintBold(pal.accent, `// ${t(locale, label)}`)}`;

  // SYS.MODULES
  lines.push(section("header.modules"));
  const ctxCount = welcome.loaded.contextFiles.length;
  const ctxReadable = welcome.loaded.contextFiles.filter((f) => f.readable).length;
  const ctxBytes = welcome.loaded.contextFiles
    .filter((f) => f.readable)
    .reduce((sum, f) => sum + f.size, 0);
  const ctxStr =
    ctxCount === 0
      ? t(locale, "header.ctx.empty")
      : ctxReadable === ctxCount
      ? t(locale, "header.ctx", { count: ctxCount, bytes: formatBytes(ctxBytes) })
      : t(locale, "header.ctx.partial", { readable: ctxReadable, count: ctxCount });

  lines.push(
    ` ${paint(pal.primary, `${IC.ctxFile} ${ctxStr}`)}${paint(pal.dim, " · ")}${paint(pal.muted, `${IC.tool} ${t(locale, "header.tools", { count: welcome.loaded.tools })}`)}`,
  );
  const modParts = [
    `${IC.skill} ${t(locale, "header.skills", { count: welcome.loaded.skills })}`,
  ];
  if (welcome.loaded.extensions > 0) {
    modParts.push(`${IC.ext} ${t(locale, "header.extensions", { count: welcome.loaded.extensions })}`);
  }
  if (welcome.loaded.templates > 0) {
    modParts.push(`${IC.template} ${t(locale, "header.templates", { count: welcome.loaded.templates })}`);
  }
  lines.push(` ${paint(pal.muted, modParts.join(" · "))}`);
  lines.push(rule);

  // MAGI.KB (async agenote)
  if (welcome.agenote && welcome.agenote.available) {
    const a = welcome.agenote;
    lines.push(section("header.knowledge"));
    lines.push(
      ` ${paint(pal.muted, `${IC.agenote} ${t(locale, "header.kb.cards", {
        total: a.cards.total,
        done: a.cards.done,
        stable: a.cards.stable,
      })}`)}`,
    );
    for (const m of a.metrics.slice(0, 3)) {
      const mColor =
        m.status === "ok" ? pal.ok : m.status === "warn" ? pal.warn : pal.danger;
      const numMatch = m.value.match(/(\d+(?:\.\d+)?)/);
      const pct = numMatch ? parseFloat(numMatch[1]!) : 0;
      const bar = makeSignalBar(pct, 8);
      lines.push(
        ` ${paint(pal.dim, "▸")} ${paint(pal.muted, m.name)} ${paint(mColor, bar)} ${paint(mColor, m.value)}`,
      );
    }
    lines.push(rule);
  }

  // SORTIE.LOG (recent sessions)
  lines.push(section("header.sessions"));
  if (welcome.recent.length === 0) {
    lines.push(` ${paint(pal.dim, t(locale, "header.no.sessions"))}`);
  } else {
    welcome.recent.slice(0, 3).forEach((session, idx) => {
      const age = paint(
        pal.dim,
        ` (${formatTimeAgo(session.modifiedAt, nowMs, locale)})`,
      );
      lines.push(
        ` ${paint(pal.accent, `${idx + 1}.`)} ${paint(pal.primary, session.name)}${age}`,
      );
    });
  }
  lines.push(rule);

  // BRIEFING
  lines.push(section("header.briefing"));
  welcome.tips.forEach((tip, i) => {
    const branch = i === welcome.tips.length - 1 ? "└─" : "├─";
    lines.push(` ${paint(pal.dim, branch)} ${paint(pal.muted, t(locale, tip))}`);
  });

  return lines;
}

export function renderLaunchBriefing(
  state: CockpitState,
  welcome: LaunchWelcomeData,
  width: number,
  nowMs = Date.now(),
): readonly string[] {
  if (width < 44) return EMPTY_LINES;

  const pal = getPalette(state.unit, state.appearance);
  const staticMode = state.motionMode === "off";
  const bootElapsed = nowMs - state.bootStartMs;
  const railStyle: RailStyle = staticMode
    ? "static"
    : bootElapsed < 1800
      ? "energy"
      : "breath";
  const v = paint(
    railStyle === "energy" ? pal.frameActive : pal.railBreath[1]!,
    "┃",
  );

  // Compact single-column tactical card for 44..75 columns
  if (width < 76) {
    const boxW = Math.max(44, width);
    const innerW = boxW - 2;
    const top = renderLivingBorder(
      ` ${BOLD}${pal.accent}${pal.unitTag}${RESET} ${paint(pal.muted, t(state.locale, "header.launch"))} `,
      ` ${paint(pal.ok, t(state.locale, "header.magi.online"))} `,
      boxW,
      "┏",
      "┓",
      pal,
      railStyle,
      state.animPhase,
    );
    const bottom = renderLivingBorder(
      "",
      ` ${paint(pal.dim, "/eva")} `,
      boxW,
      "┗",
      "┛",
      pal,
      railStyle,
      state.animPhase + 4,
    );
    const [waveRow] = renderDualRowOscilloscope(
      Math.min(20, Math.max(8, innerW - 4)),
      state.animPhase,
      state.displayedSync,
      pal,
      staticMode,
    );
    const rows = [
      ` ${paintBold(pal.accent, shortModel(state.modelName))} ${paint(pal.dim, `(${state.providerName})`)}`,
      ` ${waveRow}`,
      ` ${paint(pal.muted, t(state.locale, "header.compact.resources", {
        tools: welcome.loaded.tools,
        skills: welcome.loaded.skills,
        ctx: welcome.loaded.contextFiles.length,
      }))}`,
      ...welcome.tips.slice(0, 2).map((tip) => ` ${paint(pal.dim, "▸")} ${paint(pal.muted, t(state.locale, tip))}`),
    ];
    return [
      top,
      ...rows.map((r) => `${v}${fitExactWidth(r, innerW)}${v}`),
      bottom,
    ];
  }

  // Dual-column NERV briefing panel for >= 76 columns
  const boxW = Math.min(width, 96);
  const leftCol = 26;
  const rightCol = Math.max(20, boxW - leftCol - 3);

  const leftLines = buildLeftColumn(state, pal, leftCol, nowMs);
  const rightLines = buildRightColumn(state.locale, welcome, pal, rightCol, nowMs);

  const top = renderLivingBorder(
    ` ${BOLD}${pal.accent}NERV${RESET} ${paint(pal.muted, "// PI-COCKPIT")} `,
    ` ${paint(pal.dim, pal.unitTag)} `,
    boxW,
    "┏",
    "┓",
    pal,
    railStyle,
    state.animPhase,
  );
  const bottom = renderLivingBorder(
    ` ${paint(pal.dim, t(state.locale, "header.sync.ready"))} `,
    ` ${paint(pal.dim, "/eva · /resume")} `,
    boxW,
    "┗",
    "┛",
    pal,
    railStyle,
    state.animPhase + 6,
  );

  const maxRows = Math.max(leftLines.length, rightLines.length);
  const out: string[] = [top];
  for (let i = 0; i < maxRows; i++) {
    const l = fitExactWidth(leftLines[i] ?? "", leftCol);
    const r = fitExactWidth(rightLines[i] ?? "", rightCol);
    out.push(`${v}${l}${v}${r}${v}`);
  }
  out.push(bottom);
  return out;
}

export function createLaunchHeader(
  getState: () => CockpitState,
  getWelcome: () => LaunchWelcomeData,
): (_tui: unknown, theme: Theme) => Component {
  return (_tui, theme) => {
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
        const welcome = getWelcome();
        const appearance = theme.appearance === "light" ? "light" : "dark";
        if (state.appearance !== appearance) {
          state.appearance = appearance;
        }
        const phaseKey = state.motionMode === "off" ? 0 : state.animPhase;
        const key = `${state.version}:${welcome.version}:${appearance}:${state.motionMode}:${phaseKey}`;
        if (cachedWidth === width && cachedKey === key) {
          return cachedLines;
        }
        cachedWidth = width;
        cachedKey = key;
        cachedLines = renderLaunchBriefing(state, welcome, width);
        return cachedLines;
      },
    };
  };
}
