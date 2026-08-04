// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * editor.ts — 自定义输入框（替换 pi 默认 editor）。
 *
 * 参考 pi 官方 examples：
 *   - rainbow-editor.ts   （CustomEditor 子类 + render 重写）
 *   - border-status-editor.ts （边框内嵌状态信息）
 *
 * 增量功能（相对默认 editor）：
 *   1. 圆角边框（╭─╮╰─╯）替代默认方角
 *   2. 边框颜色随状态呼吸：idle=dim / typing=accent / working=脉冲 accent
 *   3. 提交瞬间高亮（inputFlash 接线，原本死代码）
 *   4. 空输入时显示占位符 "Ask pi anything… ( / commands · ! bash )"
 *   5. **status bar 融入上边框**：path·git·time 嵌入 ╭─...─╮ 这一行
 *      —— 替代原本独立的 aboveEditor status-bar widget，省一行屏幕空间
 *   6. 工作态：上边框左侧显示 spinner + 已用时
 *
 * 实现约束：
 *   - Editor 基类的 `theme` / `isEditorEmpty` 是 private，子类无法访问。
 *     用 `this.getText() === ""` 判空；theme 信息从工厂参数传入并保存。
 *   - pi-coding-agent 的 KeybindingsManager 继承自 pi-tui 的同名类，
 *     但两者 d.ts 各自定义，导致类型冲突。工厂签名用结构类型 + 断言兼容。
 */

import { CustomEditor } from "@earendil-works/pi-coding-agent";
import type { Component, EditorComponent, EditorTheme, TUI } from "@earendil-works/pi-tui";
import { visibleWidth, truncateToWidth } from "@earendil-works/pi-tui";
import { fg, RESET, type AnimationState } from "../shared/animations.ts";
import type { FooterState, WorkState } from "../shared/types.ts";
import { fmtDuration } from "../shared/format.ts";
import { BAR_ICONS as IC } from "../shared/icons.ts";

/** editor 渲染所需的实时状态回调 */
export interface EditorStatusInfo {
  workState: WorkState;
  workStartMs: number;
  spinnerIndex: number;
  gitBranch: string | null;
  gitDirty: number;
  gitAheadBehind: string;
}

/**
 * pi 的 Theme 接口（从 @earendil-works/pi-coding-agent 导出的 Theme）。
 * 这里用结构类型而非 import，避免和 EditorTheme（仅 borderColor）混淆。
 */
interface PiTheme {
  fg: (key: string, text: string) => string;
  bold?: (text: string) => string;
}

const SPINNER_FRAMES = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

function fitRoundedTopBorder(
  left: string,
  right: string,
  width: number,
  borderC: (s: string) => string,
  corner: "╭" | "╰",
): string {
  if (width <= 0) return "";
  if (width === 1) return borderC(corner);
  const fixedWidth = 2;
  const minimumGap = 1;
  let L = left;
  let R = right;
  while (
    fixedWidth + visibleWidth(L) + visibleWidth(R) + minimumGap > width &&
    visibleWidth(R) > 0
  ) {
    R = truncateToWidth(R, Math.max(0, visibleWidth(R) - 1), "");
  }
  while (
    fixedWidth + visibleWidth(L) + visibleWidth(R) + minimumGap > width &&
    visibleWidth(L) > 0
  ) {
    L = truncateToWidth(L, Math.max(0, visibleWidth(L) - 1), "");
  }
  const gap = Math.max(
    0,
    width - fixedWidth - visibleWidth(L) - visibleWidth(R),
  );
  const close = corner === "╭" ? "╮" : "╯";
  return `${borderC(corner)}${L}${borderC("─".repeat(gap))}${R}${borderC(close)}`;
}

/**
 * 工厂：返回 setEditorComponent 需要的 EditorFactory。
 *
 * @param getState   读 footer 状态（cwd / model / context / sessionStartMs）
 * @param getAnim    读动画状态（inputFlash / phase）
 * @param getStatus  读工作状态（workState / spinner / git 信息）
 * @param getTheme   读 pi Theme（fg/bold 着色），由 index.ts 注入（因为 EditorTheme 只有 borderColor）
 */
export function createPiEditorFactory(
  getState: () => FooterState,
  getAnim: () => AnimationState,
  getStatus: () => EditorStatusInfo,
  getTheme: () => PiTheme,
): // keybindings 用 unknown：它在 pi-tui / pi-coding-agent 两个包的类型互不兼容，
// 我们只透传给 super()，不直接使用，用 unknown + 断言最干净。
(tui: TUI, theme: EditorTheme, keybindings: unknown) => EditorComponent {
  return (tui, theme, keybindings) =>
    new PiEditor(
      tui,
      theme,
      keybindings,
      getState,
      getAnim,
      getStatus,
      getTheme,
    );
}

class PiEditor extends CustomEditor {
  /** 缓存最近一次是否为空（render 开始时计算一次，避免重复 getText） */
  private wasEmpty: boolean;

  constructor(
    tui: TUI,
    theme: EditorTheme,
    keybindings: unknown,
    private readonly getState: () => FooterState,
    private readonly getAnim: () => AnimationState,
    private readonly getStatus: () => EditorStatusInfo,
    private readonly getTheme: () => PiTheme,
  ) {
    super(tui, theme, keybindings as never, { paddingX: 0 });
    this.wasEmpty = true;
  }

  private isEmpty(): boolean {
    return this.getText().length === 0;
  }

  private borderPainter(): (s: string) => string {
    const anim = this.getAnim();
    const status = this.getStatus();

    // working：柔和脉冲（亮度 0.4–0.7）
    if (status.workState === "thinking") {
      const pulse = 0.5 + 0.2 * Math.sin(anim.phase * 0.12);
      return (s) => fg(265, 0.6, pulse) + s + RESET;
    }
    // 提交闪烁：亮 accent
    if (anim.inputFlash > 0) {
      return (s) => fg(285, 0.85, 0.7) + s + RESET;
    }
    // 有文本或 focused：用默认 borderColor（accent 系）
    if (!this.wasEmpty || this.focused) {
      return this.borderColor.bind(this);
    }
    // 空：dim（默认 borderColor 在空 editor 时即为 dim 系）
    return this.borderColor.bind(this);
  }

  private buildTopContent(width: number): { left: string; right: string } {
    const state = this.getState();
    const status = this.getStatus();
    const theme = this.getTheme();
    const fgT = (k: string, s: string): string => theme.fg(k, s);

    // 左侧：工作态显示 spinner+用时；否则显示 path·git
    if (status.workState === "thinking") {
      const spinner = SPINNER_FRAMES[status.spinnerIndex % SPINNER_FRAMES.length]!;
      const elapsed = Date.now() - status.workStartMs;
      const left = ` ${fgT("accent", spinner)} ${fgT("muted", fmtDuration(elapsed))} `;
      return { left, right: "" };
    }

    const cwd = state.cwd || process.cwd();
    const home = process.env.HOME ?? "";
    let pathStr = cwd;
    if (home && pathStr.startsWith(home)) {
      pathStr = "~" + pathStr.slice(home.length);
    }
    const segs = pathStr.split("/");
    const shortPath = segs.length > 2 ? segs.slice(-2).join("/") : pathStr;
    let left = ` ${fgT("accent", `${IC.folder} ${shortPath}`)} `;

    if (status.gitBranch) {
      left += `${fgT("muted", IC.sep)}${fgT("accent", `${IC.branch} ${status.gitBranch}`)} `;
      if (status.gitDirty > 0) {
        left += fgT("warning", `●${status.gitDirty}`) + " ";
      }
      if (status.gitAheadBehind) {
        left += fgT("muted", status.gitAheadBehind) + " ";
      }
    }

    const now = new Date();
    const hh = now.getHours().toString().padStart(2, "0");
    const mm = now.getMinutes().toString().padStart(2, "0");
    const right = ` ${fgT("dim", `${IC.clock} ${hh}:${mm}`)} `;

    return { left, right };
  }

  render(width: number): string[] {
    // 在调 super.render 前记录空状态（super.render 不改文本）
    this.wasEmpty = this.isEmpty();
    const lines = super.render(width);
    if (lines.length < 2) return lines;

    const borderC = this.borderPainter();
    const { left, right } = this.buildTopContent(width);

    // 上边框：╭─[status]─...─[time]─╮
    lines[0] = fitRoundedTopBorder(left, right, width, borderC, "╭");
    // 下边框：╰─...─╯
    lines[lines.length - 1] =
      `${borderC("╰")}${borderC("─".repeat(Math.max(0, width - 2)))}${borderC("╯")}`;

    // 占位符：编辑器空且未显示 autocomplete 时注入
    if (this.wasEmpty && !this.isShowingAutocomplete()) {
      const theme = this.getTheme();
      // 完整版（宽终端）和精简版（窄终端 < 70 列）切换
      const fullPh =
        ` Ask pi anything…  ( / commands · ! bash · Tab thinking )`;
      const shortPh = ` Ask pi anything…  ( / · ! · Tab )`;
      const placeholder = width < 70 ? shortPh : fullPh;
      // 防溢出：按 editor 宽度截断（visibleWidth 安全）
      const trimmed = truncateToWidth(placeholder, width, "");
      const ph = theme.fg("dim", trimmed);
      if (lines[1] !== undefined) {
        lines[1] = ph;
      }
    }

    return lines;
  }
}
