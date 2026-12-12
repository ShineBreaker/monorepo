// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * telemetry.ts — Emotional pilot state machine, Sync Ratio mechanics, and Bridge Comms.
 */

import { fmtDuration, shortModel } from "./format.ts";
import type {
  CockpitState,
  GitStatus,
  HudLayout,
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

export function getSortieGreeting(hour: number): string {
  if (hour >= 0 && hour < 5) return "NIGHT WATCH";
  if (hour >= 5 && hour < 9) return "DAWN SORTIE";
  if (hour >= 9 && hour < 12) return "MORNING OPS";
  if (hour >= 12 && hour < 18) return "AFTERNOON OPS";
  if (hour >= 18 && hour < 22) return "EVENING SHIFT";
  return "LATE-NIGHT SYNC";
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

export function formatSyncDisplay(state: CockpitState): string {
  if (isBerserkMode(state)) return "400.0% BERSERK";
  return `${state.syncRatio.toFixed(1)}%`;
}

export function createInitialCockpitState(
  cwd: string,
  options: {
    unit?: UnitPreset;
    layout?: HudLayout;
    animationsEnabled?: boolean;
    appearance?: ThemeAppearance;
    welcomeVisible?: boolean;
    nowMs?: number;
    hour?: number;
  } = {},
): CockpitState {
  const nowMs = options.nowMs ?? Date.now();
  const hour = options.hour ?? new Date(nowMs).getHours();
  const commsLine =
    hour >= 0 && hour < 5
      ? "Night watch online — pace steady, pilot."
      : "Entry plug seated. Awaiting pilot directive.";

  return {
    version: 1,
    unit: options.unit ?? "nerv",
    layout: options.layout ?? "full",
    animationsEnabled: options.animationsEnabled ?? true,
    welcomeVisible: options.welcomeVisible ?? false,
    appearance: options.appearance ?? "dark",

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

export function onPilotInput(state: CockpitState): void {
  state.syncRatio = clampSync(state.syncRatio + 3.5);
  if (state.syncRatio > state.stats.peakSync) {
    state.stats.peakSync = state.syncRatio;
  }
  if (state.workState === "idle") {
    state.mood = "locked";
  }
  state.commsLine = "Directive locked. Neural link climbing.";
  bump(state);
}

const ENGAGING_LINES: readonly string[] = [
  "Neural pathways synchronized — executing.",
  "MAGI parallel consensus active.",
  "Analyzing target vector. Stand by.",
  "Harmonic waveforms aligned. Advancing.",
];

export function onAgentStart(state: CockpitState, nowMs = Date.now()): void {
  state.workState = "engaging";
  state.workStartMs = nowMs;
  state.mood = "engaging";
  state.activeTools = [];
  state.spinnerIndex = 0;
  const idx = state.stats.turns % ENGAGING_LINES.length;
  state.commsLine = ENGAGING_LINES[idx]!;
  bump(state);
}

export function onTurnStart(state: CockpitState): void {
  state.stats.turns += 1;
  state.syncRatio = clampSync(state.syncRatio + 1.5);
  if (state.syncRatio > state.stats.peakSync) {
    state.stats.peakSync = state.syncRatio;
  }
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
  const lower = toolName.toLowerCase();
  if (lower === "bash" || lower === "powershell") {
    state.commsLine = `Weapon live: ${toolName} — monitoring recoil.`;
  } else if (lower === "edit" || lower === "write") {
    state.commsLine = `Precision armor patch via ${toolName}.`;
  } else if (lower === "read" || lower === "grep" || lower === "find" || lower === "ls") {
    state.commsLine = `MAGI recon sweep: ${toolName}.`;
  } else {
    state.commsLine = `Module engaged: ${toolName}.`;
  }
  bump(state);
}

export function onToolEnd(
  state: CockpitState,
  toolCallId: string,
  toolName: string,
  isError: boolean,
): void {
  state.activeTools = state.activeTools.filter((t) => t.id !== toolCallId);
  state.stats.toolCalls += 1;

  if (isError) {
    state.stats.toolErrors += 1;
    state.stats.streak = 0;
    state.syncRatio = clampSync(state.syncRatio - 8.5);
    state.commsLine = `A.T. Field interference on ${toolName} — recalibrating.`;
    if (state.workState === "idle") {
      state.mood = "caution";
    }
  } else {
    state.stats.streak += 1;
    const streakBonus = state.stats.streak >= 5 ? 0.6 : 0;
    state.syncRatio = clampSync(state.syncRatio + 2.2 + streakBonus);
    if (state.syncRatio > state.stats.peakSync) {
      state.stats.peakSync = state.syncRatio;
    }
    if (state.stats.streak === 5) {
      state.commsLine = "5x clean streak — harmonic resonance nominal.";
    } else if (state.stats.streak === 10) {
      state.commsLine = "10x streak! Synchronicity approaching peak.";
    }
  }
  bump(state);
}

export function onContextUsage(
  state: CockpitState,
  percent: number | null,
  tokens: number | null,
  contextWindow: number,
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
    state.commsLine = "PATTERN RED: LCL saturation >= 90%! /compact advised.";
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

export function onUiPromptStart(state: CockpitState, title?: string): void {
  if (state.workState !== "awaiting") {
    state.prevWorkStateBeforePrompt = state.workState;
    state.prevMoodBeforePrompt = state.mood;
  }
  state.workState = "awaiting";
  state.mood = "awaiting";
  state.commsLine = title
    ? `Bridge auth required: ${title}`
    : "Bridge requests pilot authorization.";
  bump(state);
}

export function onUiPromptEnd(state: CockpitState): void {
  if (state.workState !== "awaiting") return;
  state.workState = state.prevWorkStateBeforePrompt;
  state.mood = state.prevMoodBeforePrompt;
  state.commsLine =
    state.workState === "engaging"
      ? "Authorization logged. Resuming sortie."
      : "Authorization logged. Standing by.";
  bump(state);
}

export interface SettledDebrief {
  readonly notifyMessage: string;
  readonly notifyLevel: "info" | "warning";
  readonly revertDelayMs: number;
}

export function onAgentSettled(
  state: CockpitState,
  aborted: boolean,
  celebrationThresholdMs = 15_000,
  nowMs = Date.now(),
): SettledDebrief {
  const elapsedMs = state.workStartMs > 0 ? Math.max(0, nowMs - state.workStartMs) : 0;
  const dur = fmtDuration(elapsedMs);
  state.workState = "idle";
  state.activeTools = [];

  if (aborted) {
    state.syncRatio = clampSync(state.syncRatio - 6.0);
    state.mood = deriveRestingMood(state) === "critical" ? "critical" : "caution";
    state.commsLine = "Emergency plug ejection confirmed. Standing by.";
    bump(state);
    return {
      notifyMessage: `! Emergency plug ejected (${dur})`,
      notifyLevel: "warning",
      revertDelayMs: 2500,
    };
  }

  state.syncRatio = clampSync(state.syncRatio + 4.0);
  if (state.syncRatio > state.stats.peakSync) {
    state.stats.peakSync = state.syncRatio;
  }
  state.mood = "victory";
  state.commsLine = isBerserkMode(state)
    ? `BERSERK LIMIT EXCEEDED (${dur}) — all targets cleared.`
    : `Sortie complete in ${dur}. Sync ${state.syncRatio.toFixed(1)}%.`;
  bump(state);

  const notifyMessage =
    elapsedMs >= celebrationThresholdMs
      ? `✓ Sortie complete (${dur}, ${state.stats.toolCalls} ops) · Sync ${formatSyncDisplay(state)}`
      : `✓ Target neutralized (${dur})`;

  return {
    notifyMessage,
    notifyLevel: "info",
    revertDelayMs: elapsedMs >= celebrationThresholdMs ? 3500 : 2200,
  };
}

export function onModelSelect(
  state: CockpitState,
  modelName: string,
  providerName: string,
): void {
  state.modelName = modelName;
  state.providerName = providerName;
  state.modelFlashActive = true;
  state.commsLine = `Core swapped -> ${shortModel(modelName)} (${providerName}).`;
  bump(state);
}

export function onThinkingSelect(state: CockpitState, level: string): void {
  state.thinkingLevel = level;
  const drive = getDriveLabel(level);
  state.commsLine =
    drive === "BERSERK"
      ? "S2 Engine overdrive unlocked — Drive: BERSERK."
      : `Drive output adjusted -> ${drive}.`;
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

export function setUnitPreset(state: CockpitState, unit: UnitPreset): void {
  if (state.unit === unit) return;
  state.unit = unit;
  state.commsLine = `Cockpit profile switched -> ${unit.toUpperCase()}.`;
  bump(state);
}

export function setHudLayout(state: CockpitState, layout: HudLayout): void {
  if (state.layout === layout) return;
  state.layout = layout;
  state.commsLine = `HUD layout -> ${layout.toUpperCase()}.`;
  bump(state);
}

export function bumpState(state: CockpitState): void {
  bump(state);
}
