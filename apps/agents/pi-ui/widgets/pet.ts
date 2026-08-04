// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * pi-pet widget — 桌面宠物 + 会话信息侧栏
 *
 * v2 改进：
 *   - **眨眼动画**：idle 时每 ~6s 闭眼一瞬（复用全局 tick，零新增定时器）
 *   - **完成庆祝**：长任务（≥15s）结束时 mood=happy 多停留一会 + 可选蹦跳帧
 *   - **精细 context bar**：1/8 子格精度 `██▌░░░░░`，替代粗糙的 `▓▓░░░░░░`
 *   - **ambig-width 修复**：原帧里 `△` `ω` 在 CJK 终端可能被当成双倍宽，
 *     导致 pet 与 info 列错位。全部替换为纯 ASCII 等价物（~ ^）。
 *   - **inputFlash 接线**：listening mood 时猫猫轻微高亮（原本死代码）
 *   - mood 回落修复：context 降回 <70% 时恢复 idle（原 bug 永远卡 worried）
 *
 * Placement: belowEditor（紧贴 editor 之下、footer 之上）。
 */

import type { ExtensionUIContext, Theme } from "@earendil-works/pi-coding-agent";
import { visibleWidth } from "@earendil-works/pi-tui";
import { fg, RESET, isBlinking, type AnimationState } from "../shared/animations.ts";
import type { FooterState, PetMood } from "../shared/types.ts";
import { fmtDuration, fmtTokens, makeFineBar, shortModel } from "../shared/format.ts";
import { PET_ICONS as IC } from "../shared/icons.ts";

// ═══════════════════════════════════════════════════════════════════════════
// 配色
// ═══════════════════════════════════════════════════════════════════════════

const MOOD_HSL: Record<PetMood, [number, number, number]> = {
  idle: [210, 0.22, 0.62],
  listening: [190, 0.7, 0.6],
  thinking: [270, 0.7, 0.65],
  happy: [140, 0.6, 0.62],
  worried: [45, 0.85, 0.6],
  error: [0, 0.85, 0.62],
};

function colorizePet(lines: string[], mood: PetMood): string[] {
  const [h, s, l] = MOOD_HSL[mood] ?? MOOD_HSL.idle;
  const color = fg(h, s, l);
  return lines.map((line) => color + line + RESET);
}

function renderThinking(theme: Theme, level: string, anim: AnimationState): string {
  const text = `${IC.think} ${level}`;
  const lv = level.toLowerCase();
  if (lv === "max" || lv === "ultra" || lv === "extreme") {
    const h = (anim.phase * 12) % 360;
    return fg(h, 0.85, 0.62) + text + RESET;
  }
  if (lv === "off") return theme.fg("dim", text);
  if (lv === "low" || lv === "minimal") return theme.fg("muted", text);
  if (lv === "medium") return theme.fg("success", text);
  if (lv === "high") return theme.fg("warning", text);
  return theme.fg("accent", text);
}

function ctxHue(pct: number): number {
  if (pct >= 90) return 0;
  if (pct >= 70) return 30;
  if (pct >= 50) return 50;
  return 140;
}

function renderContext(
  theme: Theme,
  pct: number,
  pctStr: string,
  windowTokens: number,
  anim: AnimationState,
): string {
  const hue = ctxHue(pct);
  const bar = makeFineBar(pct, 8);
  // 整条着色：已填充部分用语义色，空部分用 dim
  const filled = Math.round((Math.max(0, Math.min(100, pct)) / 100) * 8);
  const filledPart = bar.slice(0, filled);
  const emptyPart = bar.slice(filled);
  const barColored =
    fg(hue, 0.75, 0.55) + filledPart + RESET +
    theme.fg("dim", emptyPart);
  // working 时 context bar 轻微脉冲（呼应 thinking 状态）
  const pulseL =
    anim.petMood === "thinking" ? 0.55 + 0.1 * Math.sin(anim.phase * 0.1) : 0.62;
  const pctColored = fg(hue, 0.8, pulseL) + pctStr + RESET;
  const win = theme.fg("dim", ` / ${fmtTokens(windowTokens)}`);
  return `${theme.fg("dim", IC.ctx)} ${barColored} ${pctColored}${win}`;
}

// ═══════════════════════════════════════════════════════════════════════════
// Pet 帧表（纯 ASCII，避免 ambig-width 字符）
// ═══════════════════════════════════════════════════════════════════════════

/** 正常 mood 帧 */
const FRAMES: Record<PetMood, string[]> = {
  idle: [
    "   /\\_/\\  ",
    "  ( o.o ) ",
    "   > ~ <  ",
    "  /|   |\\ ",
    " (_|   |_)",
  ],
  listening: [
    "   /\\_/\\  ",
    "  ( @.@ ) ",
    "   > ~ <  ",
    "  /|   |\\ ",
    " (_|   |_)",
  ],
  thinking: [
    "   /\\_/\\  ",
    "  ( O.O ) ",
    "   > ~ <  ",
    "  /|   |\\ ",
    " (_|   |_)",
  ],
  happy: [
    "   /\\_/\\  ",
    "  ( ^_^ ) ", // ASCII ^ 替代 ω（ambig-width 修复）
    "   > ~ <  ",
    "  /|   |\\ ",
    " (_|   |_)",
  ],
  worried: [
    "   /\\_/\\  ",
    "  ( O.O )!",
    "   > ~ <  ",
    "  /| ~ |\\ ",
    " (_|   |_)",
  ],
  error: [
    "   /\\_/\\  ",
    "  ( X.X )~",
    "   > ~ <! ",
    "  /| ~ |\\ ",
    " (_| ~ |_)",
  ],
};

/** idle 时的眨眼帧（眼睛变 -.-），仅 isBlinking 时用 */
const IDLE_BLINK_FRAME: string[] = [
  "   /\\_/\\  ",
  "  ( -.- ) ",
  "   > ~ <  ",
  "  /|   |\\ ",
  " (_|   |_)",
];

// ═══════════════════════════════════════════════════════════════════════════
// Pet mood helper
// ═══════════════════════════════════════════════════════════════════════════

export function setPetMood(anim: AnimationState, mood: PetMood): void {
  anim.petMood = mood;
  anim.petMoodStartMs = Date.now();
}

// ═══════════════════════════════════════════════════════════════════════════
// Widget 注册
// ═══════════════════════════════════════════════════════════════════════════

const PET_WIDTH = 10; // pet art 每行宽（含末尾空格）
const INFO_LINES = 5;
const MIN_WIDTH_FOR_INFO = 28;

export function createPetWidget(
  ui: ExtensionUIContext,
  getState: () => FooterState,
  getAnim: () => AnimationState,
): void {
  ui.setWidget(
    "pi-pet",
    (_tui, theme) => ({
      invalidate(): void {},
      render(width: number): string[] {
        if (width < PET_WIDTH + 2) return [];

        const state = getState();
        const anim = getAnim();
        const mood = anim.petMood;

        // 眨眼帧选择：仅 idle + blinkClosing>0 时用 idleBlink
        const useBlink = mood === "idle" && isBlinking(anim);
        const frame = useBlink ? IDLE_BLINK_FRAME : (FRAMES[mood] ?? FRAMES.idle);
        const petLines = colorizePet(frame, mood);

        const showInfo = width >= MIN_WIDTH_FOR_INFO;
        const gap = showInfo ? 2 : 0;
        const leftWidth = showInfo ? width - PET_WIDTH - gap : 0;

        const elapsed = Date.now() - state.sessionStartMs;
        const pct = state.contextPercent ?? 0;
        const pctStr = `${Math.round(pct)}%`;
        const thinkingLabel = state.thinkingLevel || "off";
        const provider = state.providerName || "?";

        const infoLines: string[] = showInfo
          ? [
              theme.fg("accent", `${IC.model} ${shortModel(state.modelName || "?")}`),
              theme.fg("muted", `${IC.provider} ${provider}`),
              renderThinking(theme, thinkingLabel, anim),
              renderContext(theme, pct, pctStr, state.contextWindow || 0, anim),
              theme.fg("muted", `${IC.clock} ${fmtDuration(elapsed)}`),
            ]
          : [];

        const out: string[] = [];
        for (let i = 0; i < 5; i++) {
          const raw = i < INFO_LINES ? (infoLines[i] ?? "") : "";
          const vw = visibleWidth(raw);
          const pad = vw < leftWidth ? " ".repeat(leftWidth - vw) : "";
          out.push(raw + pad + (petLines[i] ?? ""));
        }
        return out;
      },
    }),
    { placement: "belowEditor" },
  );
}
