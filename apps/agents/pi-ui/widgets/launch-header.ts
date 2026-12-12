// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * launch-header.ts — Instant t=0 NERV launch briefing header.
 *
 * Cleared on agent_start to yield full screen space to the conversation.
 * Strictly caches render output by (width, state.version, welcome.version, appearance).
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
  fitAngularBorder,
  fitExactWidth,
  formatBytes,
  makeSignalBar,
  shortModel,
} from "../shared/format.ts";
import { EVA_ICONS as IC } from "../shared/icons.ts";
import { getSortieGreeting } from "../shared/telemetry.ts";
import {
  BOLD,
  getPalette,
  paint,
  paintBold,
  RESET,
  type EvaPalette,
} from "../shared/theme.ts";
import type { CockpitState } from "../shared/types.ts";

export interface LaunchWelcomeData {
  version: number;
  tips: readonly string[];
  loaded: LoadedCounts;
  recent: readonly RecentSessionInfo[];
  agenote: AgenoteHealth | null;
}

const TIPS_POOL: readonly string[] = [
  "/eva          open MAGI HUD & unit presets",
  "/             slash commands · ! bash shell",
  "Tab           cycle Drive (thinking level)",
  "@             mention workspace files",
  "Ctrl+T        toggle collapsed thinking",
  "Ctrl+O        expand tool output telemetry",
  "Esc           emergency plug eject (abort)",
  "/compact      stabilize Pattern Red context",
  "/resume       re-enter prior sortie log",
];

export function pickWelcomeTips(n = 3): string[] {
  const pool = [...TIPS_POOL];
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

function buildLeftColumn(
  state: CockpitState,
  pal: EvaPalette,
  width: number,
): string[] {
  const greeting = getSortieGreeting(new Date().getHours());
  const markLines = EVA_PI_MARK.map((row, idx) => {
    const color = idx < 2 ? pal.accent : idx < 4 ? pal.secondary : pal.primary;
    return centerLine(paintBold(color, row), width);
  });

  const modelBadge = state.modelFlashActive
    ? paintBold(pal.frameFlash, shortModel(state.modelName))
    : paintBold(pal.accent, shortModel(state.modelName));

  return [
    "",
    centerLine(paintBold(pal.accent, `[ ${pal.unitTag} ]`), width),
    centerLine(paint(pal.muted, greeting), width),
    "",
    ...markLines,
    "",
    centerLine(modelBadge, width),
    centerLine(paint(pal.dim, state.providerName), width),
    centerLine(paint(pal.ok, "MAGI :: ONLINE"), width),
  ];
}

function buildRightColumn(
  welcome: LaunchWelcomeData,
  pal: EvaPalette,
  width: number,
): string[] {
  const rule = ` ${paint(pal.dim, "─".repeat(Math.max(0, width - 2)))}`;
  const lines: string[] = [];

  const section = (label: string) => ` ${paintBold(pal.accent, `// ${label}`)}`;

  // SYS.MODULES
  lines.push(section("SYS.MODULES"));
  const ctxCount = welcome.loaded.contextFiles.length;
  const ctxReadable = welcome.loaded.contextFiles.filter((f) => f.readable).length;
  const ctxBytes = welcome.loaded.contextFiles
    .filter((f) => f.readable)
    .reduce((sum, f) => sum + f.size, 0);
  const ctxStr =
    ctxCount === 0
      ? "0 ctx"
      : ctxReadable === ctxCount
        ? `${ctxCount} ctx (${formatBytes(ctxBytes)})`
        : `${ctxReadable}/${ctxCount} ctx`;

  lines.push(
    ` ${paint(pal.primary, `${IC.ctxFile} ${ctxStr}`)}${paint(pal.dim, " · ")}${paint(pal.muted, `${IC.tool} ${welcome.loaded.tools} tools`)}`,
  );
  const modParts = [`${IC.skill} ${welcome.loaded.skills} skills`];
  if (welcome.loaded.extensions > 0) modParts.push(`${IC.ext} ${welcome.loaded.extensions} ext`);
  if (welcome.loaded.templates > 0) modParts.push(`${IC.template} ${welcome.loaded.templates} tpl`);
  lines.push(` ${paint(pal.muted, modParts.join(" · "))}`);
  lines.push(rule);

  // MAGI.KB (async agenote)
  if (welcome.agenote && welcome.agenote.available) {
    const a = welcome.agenote;
    lines.push(section("MAGI.KB"));
    lines.push(
      ` ${paint(pal.muted, `${IC.agenote} ${a.cards.total} cards (done ${a.cards.done} · stable ${a.cards.stable})`)}`,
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
  lines.push(section("SORTIE.LOG"));
  if (welcome.recent.length === 0) {
    lines.push(` ${paint(pal.dim, "no prior sorties in sector")}`);
  } else {
    welcome.recent.slice(0, 3).forEach((session, idx) => {
      const age = session.age ? paint(pal.dim, ` (${session.age})`) : "";
      lines.push(
        ` ${paint(pal.accent, `${idx + 1}.`)} ${paint(pal.primary, session.name)}${age}`,
      );
    });
  }
  lines.push(rule);

  // BRIEFING
  lines.push(section("BRIEFING"));
  welcome.tips.forEach((tip, i) => {
    const branch = i === welcome.tips.length - 1 ? "└─" : "├─";
    lines.push(` ${paint(pal.dim, branch)} ${paint(pal.muted, tip)}`);
  });

  return lines;
}

export function renderLaunchBriefing(
  state: CockpitState,
  welcome: LaunchWelcomeData,
  width: number,
): readonly string[] {
  if (width < 44) return EMPTY_LINES;

  const pal = getPalette(state.unit, state.appearance);
  const borderC = (s: string) => paint(pal.frameIdle, s);
  const v = borderC("┃");

  // Compact single-column tactical card for 44..75 columns
  if (width < 76) {
    const boxW = Math.max(44, width);
    const innerW = boxW - 2;
    const top = fitAngularBorder(
      ` ${BOLD}${pal.accent}${pal.unitTag}${RESET} ${paint(pal.muted, "// LAUNCH")} `,
      ` ${paint(pal.ok, "MAGI:ON")} `,
      boxW,
      borderC,
      "┏",
      "┓",
    );
    const bottom = fitAngularBorder("", ` ${paint(pal.dim, "/eva")} `, boxW, borderC, "┗", "┛");
    const rows = [
      ` ${paintBold(pal.accent, shortModel(state.modelName))} ${paint(pal.dim, `(${state.providerName})`)}`,
      ` ${paint(pal.muted, `${welcome.loaded.tools} tools · ${welcome.loaded.skills} skills · ${welcome.loaded.contextFiles.length} ctx`)}`,
      ...welcome.tips.slice(0, 2).map((t) => ` ${paint(pal.dim, "▸")} ${paint(pal.muted, t)}`),
    ];
    return [
      top,
      ...rows.map((r) => `${v}${fitExactWidth(r, innerW)}${v}`),
      bottom,
    ];
  }

  // Dual-column NERV briefing panel for >= 76 columns
  const boxW = Math.min(width, 96);
  const leftCol = 25;
  const rightCol = Math.max(20, boxW - leftCol - 3);

  const leftLines = buildLeftColumn(state, pal, leftCol);
  const rightLines = buildRightColumn(welcome, pal, rightCol);

  const top = fitAngularBorder(
    ` ${BOLD}${pal.accent}NERV${RESET} ${paint(pal.muted, "// PI-COCKPIT")} `,
    ` ${paint(pal.dim, pal.unitTag)} `,
    boxW,
    borderC,
    "┏",
    "┓",
  );
  const bottom = fitAngularBorder(
    ` ${paint(pal.dim, "SYNC READY")} `,
    ` ${paint(pal.dim, "/eva · /resume")} `,
    boxW,
    borderC,
    "┗",
    "┛",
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
        const key = `${state.version}:${welcome.version}:${appearance}`;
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
