// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * perf.bench.ts — Microbenchmark & latency budget verification for pi-ui v3.5.
 *
 * Run via: bun run bench
 */

import assert from "node:assert/strict";
import type {
  ExtensionAPI,
  ExtensionContext,
  ExtensionUIContext,
} from "@earendil-works/pi-coding-agent";
import {
  KeybindingsManager,
  TUI_KEYBINDINGS,
  type Component,
  type EditorTheme,
  type TUI,
} from "@earendil-works/pi-tui";
import piUiExtension from "../index.ts";
import { fitAngularBorder } from "../shared/format.ts";
import {
  renderBrailleWave,
  renderDualRowOscilloscope,
  renderLivingBorder,
} from "../shared/motion.ts";
import {
  createInitialCockpitState,
  onAgentStart,
  onToolStart,
} from "../shared/telemetry.ts";
import { getPalette, paint } from "../shared/theme.ts";
import { CockpitEditor } from "../widgets/cockpit-editor.ts";
import {
  createLaunchHeader,
  pickWelcomeTips,
  type LaunchWelcomeData,
} from "../widgets/launch-header.ts";
import { createMechaHudWidget } from "../widgets/mecha-hud.ts";

const ITERS = 5000;

function bench(name: string, fn: () => void, iters = ITERS): number {
  for (let i = 0; i < 200; i++) fn();
  const start = performance.now();
  for (let i = 0; i < iters; i++) fn();
  const elapsedMs = performance.now() - start;
  const avgMs = elapsedMs / iters;
  console.log(
    `${name.padEnd(40)} total=${elapsedMs.toFixed(2)}ms  avg=${avgMs.toFixed(5)}ms`,
  );
  return avgMs;
}

const mockTheme = {
  appearance: "dark" as const,
  fg: (_k: string, s: string) => s,
};

const mockTui = {
  terminal: { columns: 120, rows: 36 },
  requestRender: () => {},
} as unknown as TUI;

const mockEditorTheme: EditorTheme = {
  borderColor: (s: string) => s,
  selectList: {
    selectedPrefix: (s: string) => s,
    selectedText: (s: string) => s,
    description: (s: string) => s,
    scrollInfo: (s: string) => s,
    noMatch: (s: string) => s,
  },
};

const state = createInitialCockpitState("/home/brokenshine/Projects/agents/projects/pi-ui");
state.modelName = "deepseek-v4.1-flash";
state.providerName = "magpie";
state.thinkingLevel = "max";
state.syncRatio = 92.4;
state.displayedSync = 92.4;
state.contextPercent = 48;
state.contextWindow = 128_000;
state.git = { branch: "main", dirty: 3, staged: 1, ahead: 2, behind: 0 };

const pal = getPalette("nerv", "dark");
const borderFn = (s: string) => paint(pal.frameActive, s);

const borderAvg = bench("fitAngularBorder(width=100)", () => {
  fitAngularBorder(" UNIT-01 // pi-ui ", " main ●3 ↑2 · 02:22 ", 100, borderFn, "┏", "┓");
});

let phase = 0;
const waveAvg = bench("renderBrailleWave(14)", () => {
  phase = (phase + 1) & 255;
  renderBrailleWave(14, phase, "harmonic", 92.4, pal, false);
});

const dualWaveAvg = bench("renderDualRowOscilloscope(24)", () => {
  phase = (phase + 1) & 255;
  renderDualRowOscilloscope(24, phase, 92.4, pal, false);
});

const livingBorderAvg = bench("renderLivingBorder(energy, width=100)", () => {
  phase = (phase + 1) & 255;
  renderLivingBorder(
    " ▸ ENGAGING 12s ",
    " SYNC 92.4% ",
    100,
    "┏",
    "┓",
    pal,
    "energy",
    phase,
  );
});

let hudComp: Component | null = null;
const mockUi = {
  setWidget(_k: string, factory: (tui: TUI, theme: unknown) => Component) {
    hudComp = factory(mockTui, mockTheme);
  },
} as unknown as ExtensionUIContext;
createMechaHudWidget(mockUi, () => state, () => false);

const hudCachedAvg = bench("MechaHud.render(100) [cached]", () => {
  hudComp!.render(100);
});

const hudColdAvg = bench("MechaHud.render(100) [animated cold]", () => {
  state.animPhase = (state.animPhase + 1) & 0x7fffffff;
  hudComp!.render(100);
});

const welcome: LaunchWelcomeData = {
  version: 1,
  tips: pickWelcomeTips(3),
  loaded: {
    contextFiles: [{ resolved: "/tmp/a.md", size: 2048, readable: true }],
    tools: 12,
    commands: 16,
    skills: 8,
    extensions: 4,
    templates: 3,
  },
  recent: [{ name: "eva-cockpit-v3", modifiedAt: Date.now() - 5 * 60_000 }],
  agenote: null,
};
const headerComp = createLaunchHeader(() => state, () => welcome)(mockTui, mockTheme as never);

const headerCachedAvg = bench("LaunchHeader.render(100) [cached]", () => {
  headerComp.render(100);
});

const headerColdAvg = bench("LaunchHeader.render(100) [animated cold]", () => {
  state.animPhase = (state.animPhase + 1) & 0x7fffffff;
  headerComp.render(100);
});

onAgentStart(state, Date.now());
onToolStart(state, "t-1", "edit");
const editor = new CockpitEditor(
  mockTui,
  mockEditorTheme,
  new KeybindingsManager(TUI_KEYBINDINGS),
  () => state,
  () => mockTheme,
  () => false,
);
editor.setText("Refactor the renderer to eliminate per-frame allocations");

let toggle = false;
const editorKeystrokeAvg = bench("CockpitEditor.render(100) [keystroke]", () => {
  toggle = !toggle;
  editor.setText(
    toggle
      ? "Refactor the renderer to eliminate per-frame allocations."
      : "Refactor the renderer to eliminate per-frame allocations",
  );
  editor.render(100);
});

const handlers = new Map<string, (e: unknown, ctx: ExtensionContext) => unknown>();
const mockPi = {
  on(name: string, fn: (e: unknown, ctx: ExtensionContext) => unknown) {
    handlers.set(name, fn);
  },
  registerCommand() {},
  registerShortcut() {},
  getThinkingLevel: () => "max",
  getSessionName: () => "bench",
  getAllTools: () => [],
  getCommands: () => [],
} as unknown as ExtensionAPI;

piUiExtension(mockPi);
const startHandler = handlers.get("session_start")!;
const shutdownHandler = handlers.get("session_shutdown")!;
const mockCtx = {
  mode: "tui",
  hasUI: true,
  cwd: process.cwd(),
  model: { id: "deepseek-v4.1-flash", name: "deepseek-v4.1-flash", provider: "magpie" },
  getContextUsage: () => ({ percent: 25, tokens: 32000, contextWindow: 128000 }),
  ui: {
    theme: mockTheme,
    setWorkingVisible() {},
    setHiddenThinkingLabel() {},
    setFooter() {},
    setEditorComponent() {},
    setWidget() {},
    setHeader() {},
    setTitle() {},
    notify() {},
  },
} as unknown as ExtensionContext;

const t0 = performance.now();
await startHandler({ reason: "startup" }, mockCtx);
const sessionStartColdMs = performance.now() - t0;
await shutdownHandler({ reason: "quit" }, mockCtx);

const t1 = performance.now();
await startHandler({ reason: "startup" }, mockCtx);
const sessionStartWarmMs = performance.now() - t1;
await shutdownHandler({ reason: "quit" }, mockCtx);

console.log(
  `session_start(startup)                   cold=${sessionStartColdMs.toFixed(2)}ms  warm=${sessionStartWarmMs.toFixed(2)}ms`,
);

assert(borderAvg < 0.05, `fitAngularBorder exceeded budget: ${borderAvg}ms`);
assert(waveAvg < 0.03, `renderBrailleWave exceeded budget: ${waveAvg}ms`);
assert(dualWaveAvg < 0.05, `renderDualRowOscilloscope exceeded budget: ${dualWaveAvg}ms`);
assert(livingBorderAvg < 0.05, `renderLivingBorder exceeded budget: ${livingBorderAvg}ms`);
assert(hudCachedAvg < 0.01, `MechaHud cached exceeded budget: ${hudCachedAvg}ms`);
assert(hudColdAvg < 0.12, `MechaHud animated cold exceeded budget: ${hudColdAvg}ms`);
assert(headerCachedAvg < 0.01, `LaunchHeader cached exceeded budget: ${headerCachedAvg}ms`);
assert(headerColdAvg < 0.25, `LaunchHeader animated cold exceeded budget: ${headerColdAvg}ms`);
assert(editorKeystrokeAvg < 0.15, `CockpitEditor keystroke exceeded budget: ${editorKeystrokeAvg}ms`);
assert(sessionStartWarmMs < 5.0, `session_start(warm) exceeded 5ms budget: ${sessionStartWarmMs}ms`);
assert(sessionStartColdMs < 20.0, `session_start(cold) exceeded 20ms budget: ${sessionStartColdMs}ms`);

console.log("ALL PERFORMANCE BUDGETS PASSED.");
