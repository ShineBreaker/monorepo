// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * telemetry.ts — Emotional pilot state machine, Sync Ratio mechanics, and Bridge Comms.
 */

import { shortModel } from "./format.ts";
import { driveText, formatDuration, layoutText, modeText, t } from "./i18n.ts";
import type { CopyKey } from "./i18n.ts";
import type {
  CockpitLocale,
  CockpitState,
  GitStatus,
  HudLayout,
  MotionMode,
  ThemeAppearance,
  UnitPreset,
  VisorMood,
} from "./types.ts";

const INITIAL_SYNC = 42.0;
const MIN_SYNC = 25.0;
const MAX_SYNC = 99.9;

function clampSync(v: number): number {
  return Math.round(Math.max(MIN_SYNC, Math.min(MAX_SYNC, v)) * 10) / 10;
}

function bump(state: CockpitState): void {
  state.version = (state.version + 1) | 0;
}

function setComms(state: CockpitState, text: string, nowMs = Date.now()): void {
  if (state.commsLine !== text) {
    state.commsLine = text;
    state.commsChangedAtMs = nowMs;
  }
}

export function getSortieGreeting(hour: number, locale: CockpitLocale = "en"): string {
  if (hour >= 0 && hour < 5) return t(locale, "greeting.night");
  if (hour >= 5 && hour < 9) return t(locale, "greeting.dawn");
  if (hour >= 9 && hour < 12) return t(locale, "greeting.morning");
  if (hour >= 12 && hour < 18) return t(locale, "greeting.afternoon");
  if (hour >= 18 && hour < 22) return t(locale, "greeting.evening");
  return t(locale, "greeting.late");
}

export function getDriveLabel(thinkingLevel: string): string {
  switch (thinkingLevel.toLowerCase()) {
    case "off":
      return "OFF";
    case "minimal":
      return "MIN";
    case "low":
      return "LOW";
    case "medium":
      return "STD";
    case "high":
      return "HIGH";
    case "xhigh":
      return "OVERDRIVE";
    case "max":
    case "ultra":
    case "extreme":
      return "BERSERK";
    default:
      return thinkingLevel.toUpperCase();
  }
}

export function isBerserkMode(state: CockpitState): boolean {
  const lv = state.thinkingLevel.toLowerCase();
  const isMax = lv === "max" || lv === "ultra" || lv === "extreme";
  return isMax && (state.syncRatio >= 88.0 || state.stats.streak >= 4);
}

export function formatSyncDisplay(
  state: CockpitState,
  value = state.syncRatio,
): string {
  if (isBerserkMode(state)) return `400.0% ${t(state.locale, "drive.berserk")}`;
  return `${value.toFixed(1)}%`;
}

export function createInitialCockpitState(
  cwd: string,
  options: {
    unit?: UnitPreset;
    layout?: HudLayout;
    motionMode?: MotionMode;
    animationsEnabled?: boolean;
    appearance?: ThemeAppearance;
    locale?: CockpitLocale;
    welcomeVisible?: boolean;
    nowMs?: number;
    hour?: number;
  } = {},
): CockpitState {
  const nowMs = options.nowMs ?? Date.now();
  const hour = options.hour ?? new Date(nowMs).getHours();
  const motionMode: MotionMode =
    options.motionMode ?? (options.animationsEnabled === false ? "off" : "rich");
  const locale = options.locale ?? "en";
  const commsLine =
    hour >= 0 && hour < 5
      ? t(locale, "comms.night")
      : t(locale, "comms.idle");

  return {
    version: 1,
    unit: options.unit ?? "nerv",
    layout: options.layout ?? "full",
    motionMode,
    animationsEnabled: motionMode !== "off",
    welcomeVisible: options.welcomeVisible ?? false,
    appearance: options.appearance ?? "dark",
    locale,

    animPhase: 0,
    displayedSync: INITIAL_SYNC,
    bootStartMs: nowMs,
    shockwaveStartMs: 0,
    commsChangedAtMs: nowMs,
    toolBurstUntilMs: 0,

    modelName: "...",
    providerName: "...",
    thinkingLevel: "off",
    cwd,
    sessionStartMs: nowMs,

    git: { branch: null, dirty: 0, staged: 0, ahead: 0, behind: 0 },
    contextPercent: null,
    contextTokens: null,
    contextWindow: 0,

    workState: "idle",
    prevWorkStateBeforePrompt: "idle",
    workStartMs: 0,
    activeTools: [],
    spinnerIndex: 0,

    mood: "standby",
    prevMoodBeforePrompt: "standby",
    syncRatio: INITIAL_SYNC,
    commsLine,
    warnedAt90: false,
    modelFlashActive: false,

    stats: {
      turns: 0,
      toolCalls: 0,
      toolErrors: 0,
      streak: 0,
      peakSync: INITIAL_SYNC,
      totalCost: 0,
      totalInputTokens: 0,
      totalOutputTokens: 0,
    },
  };
}

/** Derive resting mood from context fill ratio with clean hysteresis. */
export function deriveRestingMood(state: CockpitState): VisorMood {
  const pct = state.contextPercent;
  if (pct !== null && pct >= 90) return "critical";
  if (pct !== null && pct >= 70) return "caution";
  return "standby";
}

export function onPilotInput(state: CockpitState, nowMs = Date.now()): void {
  state.syncRatio = clampSync(state.syncRatio + 3.5);
  if (state.motionMode === "off") {
    state.displayedSync = state.syncRatio;
  }
  if (state.syncRatio > state.stats.peakSync) {
    state.stats.peakSync = state.syncRatio;
  }
  if (state.workState === "idle") {
    state.mood = "locked";
  }
  state.shockwaveStartMs = nowMs;
  const line = t(
    state.locale,
    `comms.directive.${state.stats.turns % 3}` as CopyKey,
  );
  setComms(state, line, nowMs);
  bump(state);
}

const ENGAGING_LINES = [
  "comms.engage.0",
  "comms.engage.1",
  "comms.engage.2",
  "comms.engage.3",
] as const satisfies readonly CopyKey[];

export function onAgentStart(state: CockpitState, nowMs = Date.now()): void {
  state.workState = "engaging";
  state.workStartMs = nowMs;
  state.mood = "engaging";
  state.activeTools = [];
  state.spinnerIndex = 0;
  const idx = state.stats.turns % ENGAGING_LINES.length;
  setComms(state, t(state.locale, ENGAGING_LINES[idx]!), nowMs);
  bump(state);
}

export function onTurnStart(state: CockpitState, nowMs = Date.now()): void {
  state.stats.turns += 1;
  state.syncRatio = clampSync(state.syncRatio + 1.5);
  if (state.motionMode === "off") {
    state.displayedSync = state.syncRatio;
  }
  if (state.syncRatio > state.stats.peakSync) {
    state.stats.peakSync = state.syncRatio;
  }
  const lines = ["comms.turn.0", "comms.turn.1", "comms.turn.2"] as const;
  setComms(state, t(state.locale, lines[state.stats.turns % lines.length]!), nowMs);
  bump(state);
}

export function onToolStart(
  state: CockpitState,
  toolCallId: string,
  toolName: string,
  nowMs = Date.now(),
): void {
  if (!state.activeTools.some((t) => t.id === toolCallId)) {
    state.activeTools.push({ id: toolCallId, name: toolName, startedAt: nowMs });
  }
  state.toolBurstUntilMs = nowMs + 500;
  const lower = toolName.toLowerCase();
  if (lower === "bash" || lower === "powershell") {
    setComms(state, t(state.locale, "comms.tool.shell", { tool: toolName }), nowMs);
  } else if (lower === "edit" || lower === "write") {
    setComms(state, t(state.locale, "comms.tool.patch", { tool: toolName }), nowMs);
  } else if (lower === "read" || lower === "grep" || lower === "find" || lower === "ls") {
    setComms(state, t(state.locale, "comms.tool.recon", { tool: toolName }), nowMs);
  } else {
    setComms(state, t(state.locale, "comms.tool.module", { tool: toolName }), nowMs);
  }
  bump(state);
}

export function onToolEnd(
  state: CockpitState,
  toolCallId: string,
  toolName: string,
  isError: boolean,
  nowMs = Date.now(),
): void {
  state.activeTools = state.activeTools.filter((t) => t.id !== toolCallId);
  state.stats.toolCalls += 1;

  if (isError) {
    state.stats.toolErrors += 1;
    state.stats.streak = 0;
    state.syncRatio = clampSync(state.syncRatio - 8.5);
    setComms(
      state,
      t(state.locale, "comms.tool.error", { tool: toolName }),
      nowMs,
    );
    if (state.workState === "idle") {
      state.mood = "caution";
    }
  } else {
    state.stats.streak += 1;
    const streakBonus = state.stats.streak >= 5 ? 0.6 : 0;
    state.syncRatio = clampSync(state.syncRatio + 2.2 + streakBonus);
    if (state.stats.streak < 5) {
      const cleanLines = ["comms.tool.clean.0", "comms.tool.clean.1", "comms.tool.clean.2"] as const;
      setComms(state, t(state.locale, cleanLines[(state.stats.toolCalls - 1) % cleanLines.length]!), nowMs);
    }
    if (state.syncRatio > state.stats.peakSync) {
      state.stats.peakSync = state.syncRatio;
    }
    if (state.stats.streak === 5) {
      setComms(state, t(state.locale, "comms.tool.streak5"), nowMs);
    } else if (state.stats.streak === 10) {
      setComms(state, t(state.locale, "comms.tool.streak10"), nowMs);
    }
  }
  if (state.motionMode === "off") {
    state.displayedSync = state.syncRatio;
  }
  bump(state);
}

export function onContextUsage(
  state: CockpitState,
  percent: number | null,
  tokens: number | null,
  contextWindow: number,
  nowMs = Date.now(),
): { crossed90: boolean } {
  const changed =
    state.contextPercent !== percent ||
    state.contextTokens !== tokens ||
    state.contextWindow !== contextWindow;

  state.contextPercent = percent;
  state.contextTokens = tokens;
  state.contextWindow = contextWindow;

  let crossed90 = false;
  if (percent !== null && percent >= 90 && !state.warnedAt90) {
    state.warnedAt90 = true;
    crossed90 = true;
    setComms(
      state,
      t(state.locale, "comms.context.red"),
      nowMs,
    );
  } else if (percent !== null && percent < 70) {
    state.warnedAt90 = false;
  }

  if (state.workState === "idle") {
    const nextResting = deriveRestingMood(state);
    if (
      nextResting !== state.mood &&
      (state.mood === "standby" ||
        state.mood === "caution" ||
        state.mood === "critical")
    ) {
      state.mood = nextResting;
    }
  }

  if (changed) bump(state);
  return { crossed90 };
}

export function onUiPromptStart(
  state: CockpitState,
  title?: string,
  nowMs = Date.now(),
): void {
  if (state.workState !== "awaiting") {
    state.prevWorkStateBeforePrompt = state.workState;
    state.prevMoodBeforePrompt = state.mood;
  }
  state.workState = "awaiting";
  state.mood = "awaiting";
  setComms(
    state,
    title
      ? t(state.locale, "comms.prompt.named", { title })
      : t(state.locale, "comms.prompt"),
    nowMs,
  );
  bump(state);
}

export function onUiPromptEnd(state: CockpitState, nowMs = Date.now()): void {
  if (state.workState !== "awaiting") return;
  state.workState = state.prevWorkStateBeforePrompt;
  state.mood = state.prevMoodBeforePrompt;
  setComms(
    state,
    state.workState === "engaging"
      ? t(state.locale, "comms.prompt.resume")
      : t(state.locale, "comms.prompt.idle"),
    nowMs,
  );
  bump(state);
}

export interface SettledDebrief {
  readonly notifyMessage: string;
  readonly notifyLevel: "info" | "warning" | "error";
  readonly revertDelayMs: number;
}

export function onAgentSettled(
  state: CockpitState,
  aborted: boolean,
  celebrationThresholdMs = 15_000,
  nowMs = Date.now(),
  failed = false,
): SettledDebrief {
  const elapsedMs = state.workStartMs > 0 ? Math.max(0, nowMs - state.workStartMs) : 0;
  const dur = formatDuration(elapsedMs, state.locale);
  state.workState = "idle";
  state.activeTools = [];

  if (failed && !aborted) {
    state.syncRatio = clampSync(state.syncRatio - 8.5);
    if (state.motionMode === "off") state.displayedSync = state.syncRatio;
    state.mood = deriveRestingMood(state) === "critical" ? "critical" : "caution";
    setComms(state, t(state.locale, "comms.error"), nowMs);
    bump(state);
    return {
      notifyMessage: t(state.locale, "debrief.error", { duration: dur }),
      notifyLevel: "error",
      revertDelayMs: 3500,
    };
  }

  if (aborted) {
    state.syncRatio = clampSync(state.syncRatio - 6.0);
    if (state.motionMode === "off") state.displayedSync = state.syncRatio;
    state.mood = deriveRestingMood(state) === "critical" ? "critical" : "caution";
    setComms(state, t(state.locale, "comms.abort"), nowMs);
    bump(state);
    return {
      notifyMessage: t(state.locale, "debrief.abort", { duration: dur }),
      notifyLevel: "warning",
      revertDelayMs: 2500,
    };
  }

  state.syncRatio = clampSync(state.syncRatio + 4.0);
  if (state.motionMode === "off") state.displayedSync = state.syncRatio;
  if (state.syncRatio > state.stats.peakSync) {
    state.stats.peakSync = state.syncRatio;
  }
  state.mood = "victory";
  setComms(
    state,
    isBerserkMode(state)
      ? t(state.locale, "comms.victory.berserk", { duration: dur })
      : t(state.locale, "comms.victory", {
          duration: dur,
          sync: state.syncRatio.toFixed(1),
        }),
    nowMs,
  );
  bump(state);

  const notifyMessage =
    elapsedMs >= celebrationThresholdMs
      ? t(state.locale, "debrief.long", {
          duration: dur,
          ops: state.stats.toolCalls,
          sync: formatSyncDisplay(state),
        })
      : t(state.locale, "debrief.short", { duration: dur });

  return {
    notifyMessage,
    notifyLevel: "info",
    revertDelayMs: elapsedMs >= celebrationThresholdMs ? 3500 : 2500,
  };
}

export function onModelSelect(
  state: CockpitState,
  modelName: string,
  providerName: string,
  nowMs = Date.now(),
): void {
  state.modelName = modelName;
  state.providerName = providerName;
  state.modelFlashActive = true;
  setComms(
    state,
    t(state.locale, "comms.model", {
      model: shortModel(modelName),
      provider: providerName,
    }),
    nowMs,
  );
  bump(state);
}

export function onThinkingSelect(
  state: CockpitState,
  level: string,
  nowMs = Date.now(),
): void {
  state.thinkingLevel = level;
  const drive = getDriveLabel(level);
  setComms(
    state,
    drive === "BERSERK"
      ? t(state.locale, "comms.drive.berserk")
      : t(state.locale, "comms.drive", { drive: driveText(state.locale, drive) }),
    nowMs,
  );
  bump(state);
}

export function onGitUpdate(state: CockpitState, git: GitStatus): boolean {
  const prev = state.git;
  if (
    prev.branch === git.branch &&
    prev.dirty === git.dirty &&
    prev.staged === git.staged &&
    prev.ahead === git.ahead &&
    prev.behind === git.behind
  ) {
    return false;
  }
  state.git = git;
  bump(state);
  return true;
}

export function addMessageUsage(
  state: CockpitState,
  inputTokens: number,
  outputTokens: number,
  costTotal: number,
): void {
  if (inputTokens === 0 && outputTokens === 0 && costTotal === 0) return;
  state.stats.totalInputTokens += inputTokens;
  state.stats.totalOutputTokens += outputTokens;
  state.stats.totalCost += costTotal;
  bump(state);
}

export function setUnitPreset(
  state: CockpitState,
  unit: UnitPreset,
  nowMs = Date.now(),
): void {
  if (state.unit === unit) return;
  state.unit = unit;
  setComms(state, t(state.locale, "comms.unit", { unit: unit.toUpperCase() }), nowMs);
  bump(state);
}

export function setHudLayout(
  state: CockpitState,
  layout: HudLayout,
  nowMs = Date.now(),
): void {
  if (state.layout === layout) return;
  state.layout = layout;
  setComms(state, t(state.locale, "comms.layout", { layout: layoutText(state.locale, layout) }), nowMs);
  bump(state);
}

export function setMotionMode(
  state: CockpitState,
  mode: MotionMode,
  nowMs = Date.now(),
): void {
  if (state.motionMode === mode) return;
  state.motionMode = mode;
  state.animationsEnabled = mode !== "off";
  if (mode === "off") {
    state.displayedSync = state.syncRatio;
  }
  setComms(state, t(state.locale, "comms.motion", { mode: modeText(state.locale, mode) }), nowMs);
  bump(state);
}

export function setCockpitLocale(
  state: CockpitState,
  locale: CockpitLocale,
  nowMs = Date.now(),
): void {
  if (state.locale === locale) return;
  state.locale = locale;
  setComms(state, t(locale, "lang.changed"), nowMs);
  bump(state);
}

export function bumpState(state: CockpitState): void {
  bump(state);
}
