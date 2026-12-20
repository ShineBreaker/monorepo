// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * types.ts — Unified domain types for the v3.5 EVA Tactical Cockpit.
 */

export type UnitPreset = "nerv" | "01" | "02" | "00";

export type HudLayout = "full" | "compact" | "minimal";

export type MotionMode = "rich" | "eco" | "off";

export type VisorMood =
  | "standby"
  | "locked"
  | "engaging"
  | "victory"
  | "caution"
  | "critical"
  | "awaiting";

export type CockpitWorkState = "idle" | "engaging" | "awaiting";

export type ThemeAppearance = "dark" | "light";

export type CockpitLocale = "en" | "zh" | "ja";

export type LanguagePreference = CockpitLocale | "auto";

export interface ActiveToolInfo {
  readonly id: string;
  readonly name: string;
  readonly startedAt: number;
}

export interface GitStatus {
  readonly branch: string | null;
  readonly dirty: number;
  readonly staged: number;
  readonly ahead: number;
  readonly behind: number;
}

export interface SortieStats {
  turns: number;
  toolCalls: number;
  toolErrors: number;
  streak: number;
  peakSync: number;
  totalCost: number;
  totalInputTokens: number;
  totalOutputTokens: number;
}

export interface CockpitState {
  /** Monotonic state revision bumped on any visual/telemetry mutation. */
  version: number;
  unit: UnitPreset;
  layout: HudLayout;
  motionMode: MotionMode;
  animationsEnabled: boolean;
  welcomeVisible: boolean;
  appearance: ThemeAppearance;
  locale: CockpitLocale;

  /** Monotonic frame counter advanced by UiScheduler. */
  animPhase: number;
  /** Smoothly tweened Sync Ratio displayed in gauges. */
  displayedSync: number;
  bootStartMs: number;
  shockwaveStartMs: number;
  commsChangedAtMs: number;
  toolBurstUntilMs: number;

  modelName: string;
  providerName: string;
  thinkingLevel: string;
  sessionName?: string;
  cwd: string;
  sessionStartMs: number;

  git: GitStatus;
  contextPercent: number | null;
  contextTokens: number | null;
  contextWindow: number;

  workState: CockpitWorkState;
  prevWorkStateBeforePrompt: CockpitWorkState;
  workStartMs: number;
  activeTools: ActiveToolInfo[];
  spinnerIndex: number;

  mood: VisorMood;
  prevMoodBeforePrompt: VisorMood;
  syncRatio: number;
  commsLine: string;
  warnedAt90: boolean;
  modelFlashActive: boolean;

  stats: SortieStats;
}
