// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * cockpit-editor.ts — EVA angular command frame editor (CustomEditor subclass).
 *
 * Key invariants:
 *   - Overrides renderTopBorder / renderBottomBorder so autocomplete lists below
 *     the bottom border are never overwritten.
 *   - Never mutates the array returned by super.render(width); copies only when
 *     injecting the empty-state tactical placeholder.
 *   - Memoizes top & bottom borders by (width, railKey) with O(1) fitAngularBorder.
 */

import { CustomEditor } from "@earendil-works/pi-coding-agent";
import {
  CURSOR_MARKER,
  renderFakeCursor,
  truncateToWidth,
  type EditorComponent,
  type EditorTheme,
  type TUI,
} from "@earendil-works/pi-tui";
import { fitAngularBorder, fmtDuration, shortPath } from "../shared/format.ts";
import { EVA_ICONS as IC } from "../shared/icons.ts";
import { formatSyncDisplay, getDriveLabel, isBerserkMode } from "../shared/telemetry.ts";
import {
  BOLD,
  getPalette,
  paint,
  paintBold,
  RESET,
  type EvaPalette,
} from "../shared/theme.ts";
import type { CockpitState } from "../shared/types.ts";

interface PiThemeLike {
  appearance?: "dark" | "light";
  fg: (key: string, text: string) => string;
}

const ENGAGING_SCANNER = ["▸", "▹", "▪", "▸"] as const;

export function createCockpitEditorFactory(
  getState: () => CockpitState,
  getTheme: () => PiThemeLike,
  isFlashActive: () => boolean,
): (tui: TUI, theme: EditorTheme, keybindings: unknown) => EditorComponent {
  return (tui, editorTheme, keybindings) =>
    new CockpitEditor(tui, editorTheme, keybindings, getState, getTheme, isFlashActive);
}

export class CockpitEditor extends CustomEditor {
  private cachedTopWidth = -1;
  private cachedTopKey = "";
  private cachedTopLine = "";

  private cachedBottomWidth = -1;
  private cachedBottomKey = "";
  private cachedBottomLine = "";

  constructor(
    tui: TUI,
    editorTheme: EditorTheme,
    keybindings: unknown,
    private readonly getState: () => CockpitState,
    private readonly getTheme: () => PiThemeLike,
    private readonly isFlashActive: () => boolean,
  ) {
    super(tui, editorTheme, keybindings as never, { paddingX: 0 });
  }

  override invalidate(): void {
    this.cachedTopWidth = -1;
    this.cachedTopKey = "";
    this.cachedBottomWidth = -1;
    this.cachedBottomKey = "";
    super.invalidate();
  }

  private resolveAppearance(): "dark" | "light" {
    return this.getTheme().appearance === "light" ? "light" : "dark";
  }

  private resolveBorderPainter(
    state: CockpitState,
    pal: EvaPalette,
  ): { key: string; fn: (s: string) => string } {
    if (this.isFlashActive()) {
      return { key: "flash", fn: (s) => `${BOLD}${pal.frameFlash}${s}${RESET}` };
    }
    if (state.workState === "awaiting") {
      return { key: "await", fn: (s) => `${pal.frameAwaiting}${s}${RESET}` };
    }
    if (state.contextPercent !== null && state.contextPercent >= 90) {
      return { key: "danger", fn: (s) => `${pal.frameDanger}${s}${RESET}` };
    }
    if (state.workState === "engaging") {
      return { key: "active", fn: (s) => `${pal.frameActive}${s}${RESET}` };
    }
    if (state.contextPercent !== null && state.contextPercent >= 70) {
      return { key: "warn", fn: (s) => `${pal.frameWarn}${s}${RESET}` };
    }
    if (this.getText().length > 0 || this.focused) {
      return { key: "focused", fn: (s) => `${pal.frameActive}${s}${RESET}` };
    }
    return { key: "idle", fn: (s) => `${pal.frameIdle}${s}${RESET}` };
  }

  protected override renderTopBorder(
    width: number,
    hiddenLineCount: number,
  ): string {
    const state = this.getState();
    const appearance = this.resolveAppearance();
    if (state.appearance !== appearance) state.appearance = appearance;
    const pal = getPalette(state.unit, appearance);
    const border = this.resolveBorderPainter(state, pal);

    const now = new Date();
    const hh = String(now.getHours()).padStart(2, "0");
    const mm = String(now.getMinutes()).padStart(2, "0");
    const clockStr = `${hh}:${mm}`;

    let modeBucket = "";
    if (state.workState === "engaging") {
      const elapsedSec = Math.floor(
        Math.max(0, Date.now() - state.workStartMs) / 1000,
      );
      const scanIdx = state.animationsEnabled
        ? state.spinnerIndex % ENGAGING_SCANNER.length
        : 0;
      modeBucket = `eng:${elapsedSec}:${scanIdx}:${state.activeTools.length}`;
    }

    const topKey = `${state.version}:${border.key}:${hiddenLineCount}:${clockStr}:${modeBucket}`;
    if (this.cachedTopWidth === width && this.cachedTopKey === topKey) {
      return this.cachedTopLine;
    }

    const overflowPrefix =
      hiddenLineCount > 0 ? paint(pal.warn, `↑${hiddenLineCount} `) : "";

    let left = "";
    let right = "";

    if (state.workState === "awaiting") {
      left = ` ${overflowPrefix}${paintBold(pal.frameAwaiting, "! AWAITING PILOT")} `;
      right = ` ${paint(pal.muted, "AUTH REQ")} `;
    } else if (state.workState === "engaging") {
      const elapsed = fmtDuration(Math.max(0, Date.now() - state.workStartMs));
      const scanGlyph = state.animationsEnabled
        ? ENGAGING_SCANNER[state.spinnerIndex % ENGAGING_SCANNER.length]!
        : "▸";
      const toolCount = state.activeTools.length;
      const activeTool = toolCount > 0 ? state.activeTools[toolCount - 1]!.name : "";
      const toolBadge = activeTool
        ? ` ${paint(pal.secondary, `${IC.tool}${activeTool}${toolCount > 1 ? `(+${toolCount - 1})` : ""}`)}`
        : "";
      left = ` ${overflowPrefix}${paintBold(pal.accent, `${scanGlyph} ENGAGING`)} ${paint(pal.muted, elapsed)}${toolBadge} `;
      const syncText = formatSyncDisplay(state);
      const syncColor = isBerserkMode(state) ? pal.berserk : pal.sync;
      right = ` ${paintBold(syncColor, `SYNC ${syncText}`)} `;
    } else if (state.contextPercent !== null && state.contextPercent >= 90) {
      left = ` ${overflowPrefix}${paintBold(pal.danger, "PATTERN RED")} ${paint(pal.muted, `${IC.folder} ${shortPath(state.cwd)}`)} `;
      right = ` ${paintBold(pal.danger, `LCL ${Math.round(state.contextPercent)}%`)} ${paint(pal.dim, clockStr)} `;
    } else {
      const tag = paintBold(pal.accent, pal.unitTag);
      const pathPart = paint(pal.primary, `${IC.folder} ${shortPath(state.cwd)}`);
      let gitPart = "";
      if (state.git.branch) {
        gitPart = `${paint(pal.dim, IC.sep)}${paint(pal.secondary, `${IC.branch}${state.git.branch}`)}`;
        if (state.git.dirty > 0) {
          gitPart += ` ${paint(pal.warn, `●${state.git.dirty}`)}`;
        }
        if (state.git.ahead > 0 || state.git.behind > 0) {
          const ab: string[] = [];
          if (state.git.ahead > 0) ab.push(`↑${state.git.ahead}`);
          if (state.git.behind > 0) ab.push(`↓${state.git.behind}`);
          gitPart += ` ${paint(pal.muted, ab.join(""))}`;
        }
      }
      left = ` ${overflowPrefix}${tag} ${paint(pal.dim, "::")} ${pathPart}${gitPart} `;
      right = ` ${paint(pal.dim, `${IC.clock}${clockStr}`)} `;
    }

    const rendered = fitAngularBorder(
      left,
      right,
      width,
      border.fn,
      "┏",
      "┓",
      "━",
    );
    this.cachedTopWidth = width;
    this.cachedTopKey = topKey;
    this.cachedTopLine = rendered;
    return rendered;
  }

  protected override renderBottomBorder(
    width: number,
    hiddenLineCount: number,
  ): string {
    const state = this.getState();
    const appearance = this.resolveAppearance();
    const pal = getPalette(state.unit, appearance);
    const border = this.resolveBorderPainter(state, pal);

    const bottomKey = `${state.version}:${border.key}:${hiddenLineCount}`;
    if (
      this.cachedBottomWidth === width &&
      this.cachedBottomKey === bottomKey
    ) {
      return this.cachedBottomLine;
    }

    const drive = getDriveLabel(state.thinkingLevel);
    const driveColor =
      drive === "BERSERK"
        ? pal.berserk
        : drive === "OVERDRIVE" || drive === "HIGH"
          ? pal.warn
          : drive === "OFF"
            ? pal.dim
            : pal.accent;

    const overflowSuffix =
      hiddenLineCount > 0 ? `${paint(pal.warn, ` ↓${hiddenLineCount}`)}` : "";

    const left = ` ${paint(pal.dim, "DRIVE:")} ${paintBold(driveColor, drive)}${overflowSuffix} `;
    const right = width >= 54 ? ` ${paint(pal.dim, "/eva · Tab")} ` : "";

    const rendered = fitAngularBorder(
      left,
      right,
      width,
      border.fn,
      "┗",
      "┛",
      "━",
    );
    this.cachedBottomWidth = width;
    this.cachedBottomKey = bottomKey;
    this.cachedBottomLine = rendered;
    return rendered;
  }

  override render(width: number): string[] {
    const base = super.render(width);
    if (base.length < 2) return base;

    // Only copy when injecting placeholder on empty editor without autocomplete
    if (this.getText().length === 0 && !this.isShowingAutocomplete()) {
      const lines = base.slice();
      const rawPh =
        width < 70
          ? "▸ DIRECTIVE  ( / · ! · Tab · /eva )"
          : "▸ ENTER DIRECTIVE  ( / cmd · ! shell · Tab drive · /eva hud )";
      const trimmed = truncateToWidth(rawPh, Math.max(0, width - 2), "");
      const theme = this.getTheme();
      const cursorPrefix = this.focused
        ? `${CURSOR_MARKER}${renderFakeCursor(" ")}`
        : " ";
      lines[1] = truncateToWidth(
        `${cursorPrefix}${theme.fg("dim", trimmed)}`,
        width,
        "",
      );
      return lines;
    }

    return base;
  }
}
