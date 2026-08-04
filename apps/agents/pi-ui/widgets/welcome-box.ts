// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * welcome-box.ts — WelcomeHeader 组件（启动时 header 区）
 *
 * v2 改进（垂直居中全屏 + 现代化打磨）：
 *   - 启动时 welcome 在屏幕**垂直居中**，留白撑满屏幕把输入框压到底部
 *   - Tips 用树形 ├─└─ 前缀
 *   - Loaded 压缩为 1-2 行（密度更高）
 *   - Agenote metrics 加 mini 进度条
 *   - Tips 轮换池：每次启动随机抽 3 条
 *   - Recent 行内对齐：序号 + 名称 + age + /resume 提示
 *
 * 渲染两阶段：
 *   1. 启动时（agent_start 前）：全屏，上下补空白行
 *   2. agent_start 后：welcome 收起（由 index.ts setHeader 空工厂）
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
  fg,
  LOGO_COLOR_SPEED,
  LOGO_GRADIENT,
  MODEL_FLASH_COLORS,
  RESET,
  STATUS_BASE,
  type AnimationState,
} from "../shared/animations.ts";
import { formatBytes, makeMiniBar } from "../shared/format.ts";
import {
  WELCOME_ICONS,
  STATUS_ICONS,
  WEATHER_ICONS,
} from "../shared/icons.ts";

const ICON = { ...WELCOME_ICONS, ...STATUS_ICONS };

// ═══════════════════════════════════════════════════════════════════════════
// Tips 轮换池
// ═══════════════════════════════════════════════════════════════════════════

/** 内置 tips 池，每次启动随机抽 3 条，制造新鲜感 */
const TIPS_POOL: readonly string[] = [
  "/ for commands",
  "! to run bash",
  "Tab cycle thinking",
  "@ to mention files",
  "# to memorize facts",
  "Ctrl+R verbose mode",
  "Shift+Tab toggle tools",
  "Esc to interrupt",
  "/resume to continue",
  "/compact when context full",
];

/** Fisher-Yates 随机抽 n 条 */
function pickTips(n: number): string[] {
  const pool = [...TIPS_POOL];
  for (let i = pool.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [pool[i], pool[j]] = [pool[j]!, pool[i]!];
  }
  return pool.slice(0, n);
}

// ═══════════════════════════════════════════════════════════════════════════
// Pi logo
// ═══════════════════════════════════════════════════════════════════════════

const PI_LOGO = [
  "██████████    ",
  "████  ████    ",
  "████  ████    ",
  "████████  ████",
  "████      ████",
  "████      ████",
] as const;

function gradientLine(line: string, phase: number, modelFlash: number): string {
  const step = Math.max(1, Math.floor(line.length / LOGO_GRADIENT.length));
  let result = "";
  let stopIdx = 0;
  const flashHue = modelFlash > 0 ? 60 : 0;
  for (let i = 0; i < line.length; i++) {
    if (i > 0 && i % step === 0 && stopIdx < LOGO_GRADIENT.length - 1)
      stopIdx++;
    const char = line[i]!;
    if (char === " ") {
      result += char;
    } else {
      const stop = LOGO_GRADIENT[stopIdx]!;
      const h = stop.h + phase * LOGO_COLOR_SPEED + flashHue;
      result += fg(h, stop.s, stop.l) + char + RESET;
    }
  }
  return result;
}

// ═══════════════════════════════════════════════════════════════════════════
// 数据类型
// ═══════════════════════════════════════════════════════════════════════════

export interface WelcomeData {
  modelName: string;
  providerName: string;
  /** 启动提示列表（随机抽取 3 条） */
  tips: readonly string[];
  loaded: LoadedCounts;
  recent: readonly RecentSessionInfo[];
  /** Agenote 记事本健康度 */
  agenote: AgenoteHealth | null;
}

// ═══════════════════════════════════════════════════════════════════════════
// 渲染辅助
// ═══════════════════════════════════════════════════════════════════════════

function centerText(text: string, width: number): string {
  const vis = visibleWidth(text);
  if (vis >= width) return truncateToWidth(text, width, "");
  const left = Math.floor((width - vis) / 2);
  const right = width - vis - left;
  return " ".repeat(left) + text + " ".repeat(right);
}

function fitToWidth(text: string, width: number): string {
  const vis = visibleWidth(text);
  if (vis >= width) return truncateToWidth(text, width, "");
  return text + " ".repeat(width - vis);
}

// ═══════════════════════════════════════════════════════════════════════════
// 左栏 + 右栏
// ═══════════════════════════════════════════════════════════════════════════

function buildLeftColumn(
  data: WelcomeData,
  theme: Theme,
  width: number,
  phase: number,
  modelFlash: number,
): string[] {
  const logo = PI_LOGO.map((line) =>
    centerText(gradientLine(line, phase, modelFlash), width),
  );

  let modelText: string;
  if (modelFlash > 0) {
    const idx = (3 - modelFlash) % MODEL_FLASH_COLORS.length;
    const [h, s, l] = MODEL_FLASH_COLORS[idx]!;
    modelText = fg(h, s, l) + data.modelName + RESET;
  } else {
    modelText = theme.fg("accent", data.modelName);
  }

  // 时辰问候
  const hour = new Date().getHours();
  let timeIcon: string = WEATHER_ICONS.sunny;
  let timeLabel = "morning";
  if (hour >= 2 && hour < 5) {
    timeIcon = WEATHER_ICONS.lateNight;
    timeLabel = "late night";
  } else if (hour >= 5 && hour < 12) {
    timeIcon = WEATHER_ICONS.sunny;
    timeLabel = "morning";
  } else if (hour >= 12 && hour < 18) {
    timeIcon = WEATHER_ICONS.afternoon;
    timeLabel = "afternoon";
  } else if (hour >= 18 && hour < 22) {
    timeIcon = WEATHER_ICONS.evening;
    timeLabel = "evening";
  } else {
    timeIcon = WEATHER_ICONS.night;
    timeLabel = "night";
  }
  const greeting = timeIcon
    ? `Welcome back!  ${timeIcon} ${timeLabel}`
    : `Welcome back!  ${timeLabel}`;

  return [
    "",
    centerText(theme.bold(theme.fg("accent", greeting)), width),
    "",
    ...logo,
    "",
    centerText(modelText, width),
    centerText(theme.fg("muted", data.providerName), width),
  ];
}

function buildRightColumn(
  data: WelcomeData,
  theme: Theme,
  width: number,
  anim: AnimationState,
): string[] {
  const sep = ` ${theme.fg("dim", "─".repeat(Math.max(0, width - 2)))}`;
  const lines: string[] = [];

  // Tips 区（树形 ├─└─）
  lines.push(sectionHeader(theme, ICON.tips, "Tips"));
  for (let i = 0; i < data.tips.length; i++) {
    const tip = data.tips[i]!;
    const startMs = anim.tipStartMs[i] ?? 0;
    const sinceStart = anim.elapsedMs - startMs;
    let visibleText: string;
    if (anim.active === 0) {
      visibleText = tip;
    } else if (sinceStart < 0) {
      visibleText = "";
    } else {
      const charsRevealed = Math.min(tip.length, Math.floor(sinceStart / 30));
      visibleText = tip.slice(0, charsRevealed);
    }
    if (visibleText.length > 0) {
      const branch = i === data.tips.length - 1 ? "└─" : "├─";
      lines.push(` ${theme.fg("dim", branch)} ${theme.fg("muted", visibleText)}`);
    }
  }
  lines.push(sep);

  // Loaded 区（压缩为 1-2 行）
  lines.push(sectionHeader(theme, ICON.loaded, "Loaded"));
  const ctxCount = data.loaded.contextFiles.length;
  const ctxReadable = data.loaded.contextFiles.filter((f) => f.readable).length;
  const ctxBytes = data.loaded.contextFiles
    .filter((f) => f.readable)
    .reduce((sum, f) => sum + f.size, 0);
  const ctxStr =
    ctxCount === 0
      ? "no context files"
      : ctxReadable === ctxCount
        ? `${ctxCount} ctx file${ctxCount === 1 ? "" : "s"} (${formatBytes(ctxBytes)})`
        : `${ctxReadable}/${ctxCount} ctx files`;
  // 第一行：context + tools
  lines.push(
    ` ${theme.fg("muted", `${ICON.ctxFile} ${ctxStr}`)}${theme.fg("dim", " · ")}${theme.fg("muted", `${ICON.tool} ${data.loaded.tools} tools`)}`,
  );
  // 第二行：skills + extensions + templates
  const parts: string[] = [];
  parts.push(`${ICON.skill} ${data.loaded.skills} skills`);
  if (data.loaded.extensions > 0) parts.push(`${ICON.ext} ${data.loaded.extensions} ext`);
  if (data.loaded.templates > 0) parts.push(`${ICON.template} ${data.loaded.templates} tpl`);
  lines.push(` ${theme.fg("muted", parts.join(theme.fg("dim", " · ")))}`);
  lines.push(sep);

  // Agenote 区（加 mini 进度条）
  if (data.agenote && data.agenote.available) {
    lines.push(sectionHeader(theme, ICON.agenote, "Agenote"));
    const a = data.agenote;
    lines.push(
      ` ${theme.fg("muted", `${ICON.cards} ${a.cards.total} cards (done: ${a.cards.done}, stable: ${a.cards.stable})`)}`,
    );
    for (const m of a.metrics) {
      const baseColor = STATUS_BASE[m.status];
      let l = baseColor.l;
      if (m.status === "warn") {
        const pulse = 0.5 + 0.5 * Math.sin(anim.phase * 0.04);
        l = baseColor.l + (pulse - 0.5) * 0.15;
      } else if (m.status === "error") {
        const pulse = 0.5 + 0.5 * Math.sin(anim.phase * 0.16);
        l = baseColor.l + (pulse - 0.5) * 0.25;
      }
      const statusIcon =
        m.status === "ok"
          ? ICON.ok
          : m.status === "warn"
            ? ICON.warn
            : ICON.error;
      const themeKey =
        baseColor.h < 30 ? "error" : baseColor.h < 100 ? "warning" : "success";

      // 解析数值百分比用于 mini bar
      const numMatch = m.value.match(/(\d+(?:\.\d+)?)/);
      const pct = numMatch ? parseFloat(numMatch[1]!) : 0;
      const bar = makeMiniBar(pct, 10);

      const name = theme.fg("muted", m.name);
      const barColored = fg(baseColor.h, baseColor.s, l) + bar + RESET;
      const value = theme.fg(themeKey, m.value);
      const thr = theme.fg(themeKey, `[${m.threshold}]`);
      const icon = fg(baseColor.h, baseColor.s, l) + statusIcon + RESET;
      lines.push(
        ` ${theme.fg("dim", ICON.metric)} ${name} ${barColored} ${value} ${thr} ${icon}`,
      );
    }
    if (a.feedback.total > 0) {
      lines.push(
        ` ${theme.fg("muted", `${ICON.feedback} feedback: ${a.feedback.total} (stale: ${a.feedback.stale})`)}`,
      );
    }
    lines.push(sep);
  }

  // Recent 区
  lines.push(sectionHeader(theme, ICON.recent, "Recent"));
  if (data.recent.length === 0) {
    lines.push(` ${theme.fg("dim", "no recent sessions")}`);
  } else {
    data.recent.slice(0, 3).forEach((session, i) => {
      const namePart = theme.fg("accent", session.name);
      const agePart =
        session.age !== null ? theme.fg("muted", ` (${session.age})`) : "";
      const resumeHint =
        theme.fg("dim", " → /resume ") + theme.fg("accent", String(i + 1));
      lines.push(
        ` ${theme.fg("muted", `${ICON.dot}`)} ${namePart}${agePart}${resumeHint}`,
      );
    });
  }

  return lines;
}

function sectionHeader(theme: Theme, icon: string, label: string): string {
  const iconPart = icon ? `${icon} ` : "";
  return ` ${theme.bold(theme.fg("accent", `${iconPart}${label}`))}`;
}

// ═══════════════════════════════════════════════════════════════════════════
// 整体渲染（带垂直居中）
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 渲染 welcome 框。
 *
 * @param isActive 是否处于启动屏（welcomeActive）—— 决定是否补白撑满屏幕。
 *                 agent_start 后 index.ts 会 setHeader 空工厂，此函数不再被调用。
 * @param reservedHeight welcome 下方固定组件（editor + pet + footer）占的行数，
 *                       用于精确计算补白量把 editor 推到底部。
 */
function renderWelcomeBox(
  data: WelcomeData,
  theme: Theme,
  termWidth: number,
  termHeight: number,
  anim: AnimationState,
  isActive: boolean,
  reservedHeight: number,
): string[] {
  // 极窄终端跳过
  const minLayoutWidth = 44;
  if (termWidth < minLayoutWidth) return [];

  const minWidth = 76;
  const maxWidth = 96;
  const boxWidth = Math.min(
    termWidth,
    Math.max(minWidth, Math.min(termWidth - 2, maxWidth)),
  );
  const leftCol = 26;
  const rightCol = Math.max(1, boxWidth - leftCol - 3);

  const hChar = "─";
  const v = theme.fg("dim", "│");
  const tl = theme.fg("dim", "╭");
  const tr = theme.fg("dim", "╮");
  const bl = theme.fg("dim", "╰");
  const br = theme.fg("dim", "╯");

  const leftLines = buildLeftColumn(
    data,
    theme,
    leftCol,
    anim.phase,
    anim.modelFlash,
  );
  const rightLines = buildRightColumn(data, theme, rightCol, anim);

  const boxLines: string[] = [];

  // 顶边
  const title = " pi agent ";
  const titleStyled = theme.fg("accent", title);
  const titleVisLen = visibleWidth(title);
  const afterTitle = boxWidth - 2 - titleVisLen;
  const afterText =
    afterTitle > 0 ? theme.fg("dim", hChar.repeat(afterTitle)) : "";
  boxLines.push(tl + titleStyled + afterText + tr);

  // 内容行
  const maxRows = Math.max(leftLines.length, rightLines.length);
  for (let i = 0; i < maxRows; i++) {
    const left = fitToWidth(leftLines[i] ?? "", leftCol);
    const right = fitToWidth(rightLines[i] ?? "", rightCol);
    boxLines.push(v + left + v + right + v);
  }

  // 底边
  const bottomInner = hChar.repeat(Math.max(0, boxWidth - 2));
  boxLines.push(bl + theme.fg("dim", bottomInner) + br);

  // ── 垂直居中：启动屏期间补白撑满屏幕，把 editor+pet 推到底部 ──
  // 补白量 = 终端高度 - welcome 框高度 - 下方固定组件高度（editor+pet+footer）
  // 这样 editor 自然贴底；welcome 收起后（isActive=false 或被 setHeader 空），
  // chat 区从顶部开始填充腾出的空间。
  const result: string[] = [];
  if (isActive && termHeight > 0) {
    const surplus = Math.max(
      0,
      termHeight - boxLines.length - reservedHeight,
    );
    const topPad = Math.floor(surplus / 2);
    for (let i = 0; i < topPad; i++) result.push("");
  }
  result.push(...boxLines);
  return result;
}

// ═══════════════════════════════════════════════════════════════════════════
// Component 工厂
// ═══════════════════════════════════════════════════════════════════════════

/**
 * 创建 welcome header 工厂。
 * @param getData       数据回调
 * @param getAnim       动画状态回调
 * @param getTermSize   返回 { width, height }，height 用于垂直居中计算
 * @param getIsActive   是否处于启动屏（决定是否补白撑满）
 * @param reservedHeight welcome 下方固定组件（editor+pet+footer）占的行数
 */
export function createWelcomeHeader(
  getData: () => WelcomeData,
  getAnim: () => AnimationState,
  getTermSize: () => { width: number; height: number },
  getIsActive: () => boolean,
  reservedHeight: number,
) {
  const welcomeHeaderFactory = (_tui: unknown, theme: Theme): Component => ({
    invalidate(): void {},
    render(width: number): string[] {
      const { width: w, height: h } = getTermSize();
      return renderWelcomeBox(
        getData(),
        theme,
        w,
        h,
        getAnim(),
        getIsActive(),
        reservedHeight,
      );
    },
  });
  return welcomeHeaderFactory;
}

/** 随机抽 n 条 tips（供 index.ts 启动时调用） */
export function pickWelcomeTips(n = 3): string[] {
  return pickTips(n);
}
