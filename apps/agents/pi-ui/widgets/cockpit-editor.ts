// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * cockpit-editor.ts — EVA angular command frame editor with living phosphor rails.
 *
 * Key invariants:
 *   - Overrides renderTopBorder / renderBottomBorder so autocomplete lists below
 *     the bottom border are never overwritten.
 *   - Never mutates the array returned by super.render(width); copies only when
 *     injecting the empty-state tactical placeholder.
 *   - Memoizes top & bottom borders by (width, railKey) with O(1) renderLivingBorder.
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
import { shortPath } from "../shared/format.ts";
import { EVA_ICONS as IC } from "../shared/icons.ts";
import { driveText, formatDuration, t } from "../shared/i18n.ts";
import { renderLivingBorder, type RailStyle } from "../shared/motion.ts";
import {
  formatSyncDisplay,
  getDriveLabel,
  isBerserkMode,
} from "../shared/telemetry.ts";
import { getPalette, paint, paintBold } from "../shared/theme.ts";
import type { CockpitState } from "../shared/types.ts";

interface PiThemeLike {
  appearance?: "dark" | "light";
  fg: (key: string, text: string) => string;
}

const ENGAGING_SCANNER = ["▸", "▹", "▪", "▫"] as const;
const SHOCKWAVE_DURATION_MS = 360;
const BOOT_DURATION_MS = 1800;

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

  private resolveRailStyle(
    state: CockpitState,
    nowMs: number,
  ): { style: RailStyle; shockProgress: number } {
    if (state.motionMode === "off") {
      return { style: "static", shockProgress: 0 };
    }
    const shockElapsed = nowMs - state.shockwaveStartMs;
    if (
      this.isFlashActive() ||
      (state.shockwaveStartMs > 0 &&
        shockElapsed >= 0 &&
        shockElapsed < SHOCKWAVE_DURATION_MS)
    ) {
      const progress = Math.max(
        0,
        Math.min(1, shockElapsed / SHOCKWAVE_DURATION_MS),
      );
      return { style: "shockwave", shockProgress: progress };
    }
    if (state.workState === "awaiting") {
      return { style: "beacon", shockProgress: 0 };
    }
    if (state.contextPercent !== null && state.contextPercent >= 90) {
      return { style: "hazard", shockProgress: 0 };
    }
    if (
      state.workState === "engaging" ||
      nowMs - state.bootStartMs < BOOT_DURATION_MS
    ) {
      return { style: "energy", shockProgress: 0 };
    }
    return { style: "breath", shockProgress: 0 };
  }

  protected override renderTopBorder(
    width: number,
    hiddenLineCount: number,
  ): string {
    const state = this.getState();
    const appearance = this.resolveAppearance();
    if (state.appearance !== appearance) state.appearance = appearance;
    const pal = getPalette(state.unit, appearance);
    const nowMs = Date.now();
    const { style, shockProgress } = this.resolveRailStyle(state, nowMs);

    const now = new Date(nowMs);
    const clockStr = `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`;

    const phaseKey = style === "static" ? 0 : state.animPhase;
    const shockBucket =
      style === "shockwave" ? Math.round(shockProgress * 12) : 0;
    const elapsedBucket =
      state.workState === "engaging"
        ? Math.floor(Math.max(0, nowMs - state.workStartMs) / 1000)
        : 0;

    const topKey = `${state.version}:${appearance}:${style}:${phaseKey}:${shockBucket}:${hiddenLineCount}:${clockStr}:${elapsedBucket}`;
    if (this.cachedTopWidth === width && this.cachedTopKey === topKey) {
      return this.cachedTopLine;
    }

    const overflowPrefix =
      hiddenLineCount > 0 ? paint(pal.warn, `↑${hiddenLineCount} `) : "";

    let left = "";
    let right = "";

    if (state.workState === "awaiting") {
      left = ` ${overflowPrefix}${paintBold(pal.frameAwaiting, t(state.locale, "editor.awaiting"))} `;
      right = ` ${paint(pal.muted, t(state.locale, "editor.auth"))} `;
    } else if (state.workState === "engaging") {
      const elapsed = formatDuration(Math.max(0, nowMs - state.workStartMs), state.locale);
      const scanGlyph =
        state.motionMode !== "off"
          ? ENGAGING_SCANNER[state.spinnerIndex % ENGAGING_SCANNER.length]!
          : "▸";
      const toolCount = state.activeTools.length;
      const activeTool =
        toolCount > 0 ? state.activeTools[toolCount - 1]!.name : "";
      const toolBadge = activeTool
        ? ` ${paint(pal.secondary, `${IC.tool} ${activeTool}${toolCount > 1 ? `(+${toolCount - 1})` : ""}`)}`
        : "";
      left = ` ${overflowPrefix}${paintBold(pal.accent, `${scanGlyph} ${t(state.locale, "editor.engaging")}`)} ${paint(pal.muted, elapsed)}${toolBadge} `;
      const syncText = formatSyncDisplay(state, state.displayedSync);
      const syncColor = isBerserkMode(state) ? pal.berserk : pal.sync;
      right = ` ${paintBold(syncColor, `${t(state.locale, "hud.sync")} ${syncText}`)} `;
    } else if (state.contextPercent !== null && state.contextPercent >= 90) {
      left = ` ${overflowPrefix}${paintBold(pal.danger, t(state.locale, "editor.pattern"))} ${paint(pal.muted, `${IC.folder} ${shortPath(state.cwd)}`)} `;
      right = ` ${paintBold(pal.danger, `${t(state.locale, "hud.lcl")} ${Math.round(state.contextPercent)}%`)} ${paint(pal.dim, clockStr)} `;
    } else {
      const tag = paintBold(pal.accent, pal.unitTag);
      const pathPart = paint(pal.primary, `${IC.folder} ${shortPath(state.cwd)}`);
      let gitPart = "";
      if (state.git.branch) {
        gitPart = `${paint(pal.dim, IC.sep)}${paint(pal.secondary, `${IC.branch} ${state.git.branch}`)}`;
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
      right = ` ${paint(pal.dim, `${IC.clock} ${clockStr}`)} `;
    }

    const rendered = renderLivingBorder(
      left,
      right,
      width,
      "┏",
      "┓",
      pal,
      style,
      state.animPhase,
      shockProgress,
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
    const nowMs = Date.now();
    const { style, shockProgress } = this.resolveRailStyle(state, nowMs);

    const phaseKey = style === "static" ? 0 : state.animPhase;
    const shockBucket =
      style === "shockwave" ? Math.round(shockProgress * 12) : 0;

    const bottomKey = `${state.version}:${appearance}:${style}:${phaseKey}:${shockBucket}:${hiddenLineCount}`;
    if (
      this.cachedBottomWidth === width &&
      this.cachedBottomKey === bottomKey
    ) {
      return this.cachedBottomLine;
    }

    const rawDrive = getDriveLabel(state.thinkingLevel);
    const drive = driveText(state.locale, rawDrive);
    const driveColor =
      rawDrive === "BERSERK"
        ? pal.berserk
        : rawDrive === "OVERDRIVE" || rawDrive === "HIGH"
          ? pal.warn
          : rawDrive === "OFF"
            ? pal.dim
            : pal.accent;

    const overflowSuffix =
      hiddenLineCount > 0 ? `${paint(pal.warn, ` ↓${hiddenLineCount}`)}` : "";

    const left = ` ${paint(pal.dim, t(state.locale, "editor.drive"))} ${paintBold(driveColor, drive)}${overflowSuffix} `;
    const right = width >= 54 ? ` ${paint(pal.dim, "/eva · Alt+E · Tab")} ` : "";

    // Reverse phase slightly on bottom rail so top & bottom energy comets flow asymmetrically
    const rendered = renderLivingBorder(
      left,
      right,
      width,
      "┗",
      "┛",
      pal,
      style,
      state.animPhase + 5,
      shockProgress,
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

    if (this.getText().length === 0 && !this.isShowingAutocomplete()) {
      const lines = base.slice();
      const rawPh = t(
        this.getState().locale,
        width < 70 ? "editor.hint.short" : "editor.hint.long",
      );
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
