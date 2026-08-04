// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

import type { PetMood } from "./types.ts";

/**
 * 动画原语集合
 *
 * pi TUI 是事件驱动 + 差分渲染，动画通过：
 *   1. 组件内 setInterval 更新内部 state（相位 / 帧号）
 *   2. 调 tui.requestRender() 触发重绘
 *   3. render() 方法用当前 state 输出 ANSI 转义
 *
 * 历史问题（本次重构修复）：
 *   - triggerModelFlash 每次切换模型都 new 一个 setInterval，快速切换会叠加泄漏
 *   - inputFlash 字段赋了值但全代码无人消费（死代码）
 *
 * 重构后所有时间驱动集中到 **单例 tick 循环**：
 *   - 启动屏彩虹 logo / tips 打字机（5s 后冻结）
 *   - model 切换闪烁（600ms 内完成，可重新触发，不叠加）
 *   - pet 眨眼（idle 时每 ~6s 一次）
 *   - 提交闪烁（回车后 400ms 渐隐）
 *   - 工作计时（agent 思考期间每秒更新，复用 tick）
 *
 * 模块导出：
 *   - hslToRgb() / fg() — HSL→24-bit ANSI 前景色
 *   - AnimationState / makeAnimState() — 全局动画状态
 *   - startAnimation() — 启动 5s 启动动画 + 长驻 1s tick
 *   - triggerModelFlash() / triggerSubmitFlash() — 触发瞬态效果
 */

// ═══════════════════════════════════════════════════════════════════════════
// 类型
// ═══════════════════════════════════════════════════════════════════════════

/** 24-bit ANSI 前景色转义码（不含 reset） */
export type FgAnsi = string;

/** 调色板入口：每行 logo 一个 HSL 起点 */
export interface GradientStop {
  /** 色相 0-360（动画时为基准相位，加上 phase*speed 循环） */
  h: number;
  s: number;
  l: number;
}

/** 全局动画状态（被 welcome-box / pet / editor factory 引用） */
export interface AnimationState {
  /** 启动后累计帧（每 50ms +1，5s 后停止递增） */
  phase: number;
  /** 启动后累计毫秒数（用于 tips 打字机；动画结束后冻结在 activeMs） */
  elapsedMs: number;
  /** 1=动画活跃, 0=已停止（停止后 freeze 在最后帧） */
  active: number;
  /** model_select 闪烁剩余次数（0=不闪） */
  modelFlash: number;
  /** tips 索引 → 已展开字符数（typewriter 进度） */
  tipRevealed: number[];
  /** tips 启动时间偏移（ms）—— staggered 出现 */
  tipStartMs: number[];
  petMood: PetMood;
  petMoodStartMs: number;
  /** 提交闪烁剩余帧（>0 时 editor 边框高亮，每 tick -1） */
  inputFlash: number;
  /** 眨眼计时：下次眨眼的 epoch ms。由 makeAnimState 初始化为 ~5-9s 后 */
  nextBlinkMs: number;
  /** 当前是否处于"闭眼"中（0=睁, >0=闭眼剩余 tick） */
  blinkClosing: number;
}

/** 创建初始动画状态（nextBlinkMs 初始化为启动后 5.5–8.8s 随机） */
export function makeAnimState(): AnimationState {
  return {
    phase: 0,
    elapsedMs: 0,
    active: 1,
    modelFlash: 0,
    tipRevealed: [0, 0, 0],
    tipStartMs: [200, 600, 1000],
    petMood: "idle",
    petMoodStartMs: 0,
    inputFlash: 0,
    nextBlinkMs: Date.now() + 5500 + Math.floor(Math.random() * 3300),
    blinkClosing: 0,
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 颜色
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 是否启用动画。
 *
 * 决策顺序（前者覆盖后者）：
 *   1. 显式覆盖：PI_UI_ANIMATIONS=0/false → 关；=1/true → 开
 *   2. 自动检测：SSH / CI / 非交互终端 → 关
 *   3. 默认：开
 */
export function shouldAnimate(): boolean {
  const override = process.env.PI_UI_ANIMATIONS?.toLowerCase();
  if (override === "0" || override === "false") return false;
  if (override === "1" || override === "true") return true;

  if (process.env.SSH_CONNECTION || process.env.SSH_TTY) return false;
  if (
    process.env.CI ||
    process.env.GITHUB_ACTIONS ||
    process.env.GITLAB_CI ||
    process.env.CIRCLECI ||
    process.env.BUILDKITE
  ) {
    return false;
  }
  if (!process.stdin.isTTY) return false;

  return true;
}

/** HSL → RGB（0-255） */
export function hslToRgb(
  h: number,
  s: number,
  l: number,
): [number, number, number] {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const hp = (((h % 360) + 360) % 360) / 60;
  const x = c * (1 - Math.abs((hp % 2) - 1));
  let r1 = 0;
  let g1 = 0;
  let b1 = 0;
  if (hp < 1) {
    r1 = c;
    g1 = x;
  } else if (hp < 2) {
    r1 = x;
    g1 = c;
  } else if (hp < 3) {
    g1 = c;
    b1 = x;
  } else if (hp < 4) {
    g1 = x;
    b1 = c;
  } else if (hp < 5) {
    r1 = x;
    b1 = c;
  } else {
    r1 = c;
    b1 = x;
  }
  const m = l - c / 2;
  return [
    Math.round((r1 + m) * 255),
    Math.round((g1 + m) * 255),
    Math.round((b1 + m) * 255),
  ];
}

/** HSL → 24-bit ANSI 前景色转义码（不含 reset） */
export function fg(h: number, s: number, l: number): FgAnsi {
  const [r, g, b] = hslToRgb(h, s, l);
  return `\x1b[38;2;${r};${g};${b}m`;
}

/** ANSI reset */
export const RESET = "\x1b[0m";

// ═══════════════════════════════════════════════════════════════════════════
// 调色板
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 6 段彩虹渐变（PI Logo 自上而下）。
 * 动画时每段 h + phase*speed，整体效果是颜色循环滚动。
 */
export const LOGO_GRADIENT: readonly GradientStop[] = [
  { h: 200, s: 0.85, l: 0.6 }, // 蓝
  { h: 220, s: 0.85, l: 0.6 }, // 蓝紫
  { h: 260, s: 0.75, l: 0.65 }, // 紫
  { h: 300, s: 0.75, l: 0.65 }, // 品红
  { h: 320, s: 0.75, l: 0.65 }, // 粉
  { h: 340, s: 0.75, l: 0.65 }, // 暖红
];

/** 每段色相循环速度（度数 / 帧 @50ms），越大越快 */
export const LOGO_COLOR_SPEED = 6;

/** Agenote 状态图标的脉冲基色（HSL） */
export const STATUS_BASE = {
  ok: { h: 140, s: 0.6, l: 0.55 },
  warn: { h: 45, s: 0.85, l: 0.55 },
  error: { h: 0, s: 0.85, l: 0.6 },
} as const;

/** Model flash 时的循环色（蓝→品红→青） */
export const MODEL_FLASH_COLORS: readonly [number, number, number][] = [
  [200, 0.85, 0.65],
  [320, 0.85, 0.65],
  [180, 0.85, 0.65],
];

// ═══════════════════════════════════════════════════════════════════════════
// 眨眼节奏常量
// ═══════════════════════════════════════════════════════════════════════════

/** idle 状态下两次眨眼之间的基准间隔（ms），实际取 [interval, interval*1.6] 随机 */
const BLINK_INTERVAL_MS = 5500;
/** 一次闭眼持续多少毫秒（人类眨眼约 100-400ms，取 200ms 自然） */
const BLINK_DURATION_MS = 200;

// ═══════════════════════════════════════════════════════════════════════════
// 动画驱动（单例 tick 循环）
// ═══════════════════════════════════════════════════════════════════════════

interface TickHandle {
  /** 停止所有动画（启动动画 + 长驻 tick） */
  stop: () => void;
  /** 重排下一次眨眼时间（mood 切换时调用） */
  scheduleBlink: () => void;
}

/**
 * 启动动画循环。返回 TickHandle。
 *
 * 两个阶段：
 *   1. 0–activeMs：50ms 高频 tick（彩虹 logo / 打字机），结束后冻结
 *   2. 之后：降为 1s 低频长驻 tick（眨眼 / 提交闪烁 / 工作计时）
 *
 * 这样启动后 5s 屏幕稳定下来，但 pet 眨眼、editor 提交闪烁等
 * 仍能持续工作，且只有**一个** setInterval 存在。
 *
 * 不启用动画（shouldAnimate()=false）时：state.active=0，不启动 tick，
 * 渲染全部走静态分支。
 */
export function startAnimation(
  state: AnimationState,
  requestRender: () => void,
  activeMs: number = 5000,
): TickHandle {
  // 关闭动画：静态渲染，不启动任何 tick
  if (!shouldAnimate()) {
    state.active = 0;
    state.elapsedMs = activeMs;
    return { stop: () => {}, scheduleBlink: () => {} };
  }

  let fastTimer: ReturnType<typeof setInterval> | null = null;
  let slowTimer: ReturnType<typeof setInterval> | null = null;

  // 阶段 1：高频启动动画
  const startMs = Date.now();
  fastTimer = setInterval(() => {
    const elapsed = Date.now() - startMs;
    state.elapsedMs = elapsed;
    state.phase += 1;

    if (elapsed >= activeMs) {
      state.active = 0;
      if (fastTimer) {
        clearInterval(fastTimer);
        fastTimer = null;
      }
      // 切换到低频长驻 tick（眨眼/提交闪烁/工作计时）
      startSlowTick();
    }

    requestRender();
  }, 50);

  function startSlowTick(): void {
    if (slowTimer) return;
    slowTimer = setInterval(() => {
      // 提交闪烁递减
      if (state.inputFlash > 0) state.inputFlash -= 1;
      // 眨眼：到点了就闭眼，BLINK_DURATION_MS 后睁眼
      const now = Date.now();
      if (state.blinkClosing === 0 && now >= state.nextBlinkMs) {
        state.blinkClosing = 1;
        // 闭眼 200ms 后恢复睁眼 + 排下一次眨眼
        setTimeout(() => {
          state.blinkClosing = 0;
          state.nextBlinkMs = Date.now() + randomBlinkGap();
          requestRender();
        }, BLINK_DURATION_MS);
      }
      requestRender();
    }, 1000);
  }

  // 若 activeMs=0（例如 /new 后只要长驻 tick），直接进慢速
  if (activeMs <= 0) {
    if (fastTimer) {
      clearInterval(fastTimer);
      fastTimer = null;
    }
    startSlowTick();
  }

  return {
    stop(): void {
      if (fastTimer) {
        clearInterval(fastTimer);
        fastTimer = null;
      }
      if (slowTimer) {
        clearInterval(slowTimer);
        slowTimer = null;
      }
    },
    scheduleBlink(): void {
      state.nextBlinkMs = Date.now() + randomBlinkGap();
      state.blinkClosing = 0;
    },
  };
}

function randomBlinkGap(): number {
  // 5500–8800ms 随机间隔，避免机械感
  return BLINK_INTERVAL_MS + Math.floor(Math.random() * 3300);
}

/**
 * 触发 model_select 闪烁。可重复触发，不叠加：每次调用重置 modelFlash=3。
 * 渲染层在 startAnimation 的 tick 中递减，无需自己开定时器。
 */
export function triggerModelFlash(state: AnimationState): void {
  if (!shouldAnimate()) return;
  state.modelFlash = 3;
}

/** 触发提交闪烁（回车提交瞬间）。inputFlash 在 tick 中递减。 */
export function triggerSubmitFlash(state: AnimationState): void {
  if (!shouldAnimate()) return;
  state.inputFlash = 3; // 3 tick @1s = 渐隐 3 帧
}

/**
 * 判断当前帧猫猫是否应该闭眼（供 pet.ts 选择 idle 眨眼帧）。
 * 仅在 idle mood + blinkClosing>0 时返回 true。
 */
export function isBlinking(state: AnimationState): boolean {
  return state.petMood === "idle" && state.blinkClosing > 0;
}
