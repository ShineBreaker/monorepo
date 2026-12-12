// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * pi-ui v3 — EVA Tactical Cockpit TUI Extension.
 *
 * Design specification: DESIGN.md
 * Engineering contract: AGENTS.md
 */

import { basename } from "node:path";
import type {
  ExtensionAPI,
  ExtensionCommandContext,
  ExtensionContext,
} from "@earendil-works/pi-coding-agent";
import type { AutocompleteItem, TUI } from "@earendil-works/pi-tui";
import { GitStatusPoller } from "./data/git-poller.ts";
import {
  collectLoaded,
  collectRecentSessions,
  discoverContextFilesAsync,
  discoverLocalExtensionsAsync,
  discoverLocalTemplatesAsync,
  runAgenoteHealthAsync,
} from "./data/plugin-bridge.ts";
import { readSettings } from "./data/settings.ts";
import { UiScheduler } from "./shared/scheduler.ts";
import {
  addMessageUsage,
  bumpState,
  createInitialCockpitState,
  deriveRestingMood,
  onAgentSettled,
  onAgentStart,
  onContextUsage,
  onGitUpdate,
  onModelSelect,
  onPilotInput,
  onThinkingSelect,
  onToolEnd,
  onToolStart,
  onTurnStart,
  onUiPromptEnd,
  onUiPromptStart,
  setHudLayout,
  setUnitPreset,
} from "./shared/telemetry.ts";
import { shouldAnimate } from "./shared/theme.ts";
import type { CockpitState, HudLayout, UnitPreset } from "./shared/types.ts";
import { createCockpitEditorFactory } from "./widgets/cockpit-editor.ts";
import { createEmptyFooter } from "./widgets/empty-footer.ts";
import {
  createLaunchHeader,
  pickWelcomeTips,
  type LaunchWelcomeData,
} from "./widgets/launch-header.ts";
import { openMagiOverlay } from "./widgets/magi-overlay.ts";
import { createMechaHudWidget } from "./widgets/mecha-hud.ts";

const UNIT_IDS: readonly UnitPreset[] = ["nerv", "01", "02", "00"];
const LAYOUT_IDS: readonly HudLayout[] = ["full", "compact", "minimal"];

export function createCockpitExtension(pi: ExtensionAPI): void {
  let state: CockpitState | null = null;
  let welcome: LaunchWelcomeData | null = null;
  let scheduler: UiScheduler | null = null;
  let gitPoller: GitStatusPoller | null = null;
  let tuiRef: TUI | null = null;
  let celebrationThresholdMs = 15_000;
  let disposed = false;
  let exitListener: (() => void) | null = null;

  const requestRender = (): void => {
    if (!disposed) {
      tuiRef?.requestRender();
    }
  };

  const updateTitle = (ctx: ExtensionContext, cwd: string): void => {
    // Respect Orca titlebar ownership when running inside an Orca pane
    if (process.env.ORCA_PANE_KEY) return;
    if (!state) return;
    const proj = basename(cwd || process.cwd()) || "pi";
    const session = state.sessionName ? ` · ${state.sessionName}` : "";
    const tag = state.workState === "engaging" ? "▸" : "pi";
    try {
      ctx.ui.setTitle(`${tag} · ${proj}${session}`);
    } catch {
      // ignore if terminal does not support title updates
    }
  };

  const syncContextUsage = (ctx: ExtensionContext): boolean => {
    if (!state) return false;
    const usage = ctx.getContextUsage?.();
    const res = onContextUsage(
      state,
      usage?.percent ?? null,
      usage?.tokens ?? null,
      usage?.contextWindow ?? 0,
    );
    if (res.crossed90) {
      try {
        ctx.ui.notify(
          `! PATTERN RED: Context ${Math.round(state.contextPercent ?? 90)}% saturated`,
          "warning",
        );
      } catch {}
    }
    return res.crossed90;
  };

  const applyHeaderVisibility = (
    ctx: ExtensionContext,
    visible: boolean,
  ): void => {
    if (!state) return;
    state.welcomeVisible = visible;
    bumpState(state);
    if (visible && welcome) {
      const factory = createLaunchHeader(
        () => state!,
        () => welcome!,
      );
      ctx.ui.setHeader((tui, theme) => {
        tuiRef = tui;
        return factory(tui, theme);
      });
    } else {
      ctx.ui.setHeader(() => ({
        invalidate() {},
        render(): readonly string[] {
          return [];
        },
      }));
    }
  };

  const cleanup = (): void => {
    if (disposed) return;
    disposed = true;
    scheduler?.dispose();
    scheduler = null;
    gitPoller?.stop();
    gitPoller = null;
    tuiRef = null;
    if (exitListener) {
      process.off("exit", exitListener);
      exitListener = null;
    }
  };

  // ── session_start ───────────────────────────────────────────────────────
  pi.on("session_start", async (event, ctx) => {
    if (ctx.mode !== "tui" || !ctx.hasUI) return;

    // Reset state cleanly on session replacement / startup
    disposed = false;
    const settings = readSettings();
    const uiCfg = settings.piUi ?? {};
    celebrationThresholdMs = uiCfg.celebrationThresholdMs ?? 15_000;
    const animate = shouldAnimate(uiCfg.animations);
    const unit: UnitPreset = UNIT_IDS.includes(uiCfg.unit as UnitPreset)
      ? (uiCfg.unit as UnitPreset)
      : "nerv";
    const layout: HudLayout = LAYOUT_IDS.includes(uiCfg.layout as HudLayout)
      ? (uiCfg.layout as HudLayout)
      : "full";

    const cwd = ctx.cwd ?? process.cwd();
    const appearance = ctx.ui.theme?.appearance === "light" ? "light" : "dark";
    const isStartup = event.reason === "startup";

    state = createInitialCockpitState(cwd, {
      unit,
      layout,
      animationsEnabled: animate,
      appearance,
      welcomeVisible: isStartup,
    });
    state.modelName = ctx.model?.name ?? ctx.model?.id ?? "no model";
    state.providerName = ctx.model?.provider ?? "unknown";
    try {
      state.thinkingLevel = pi.getThinkingLevel();
    } catch {
      state.thinkingLevel = "off";
    }
    try {
      state.sessionName = pi.getSessionName();
    } catch {
      state.sessionName = undefined;
    }
    syncContextUsage(ctx);

    const loadedBase = collectLoaded(pi);
    welcome = {
      version: 1,
      tips: pickWelcomeTips(3),
      loaded: {
        contextFiles: [],
        tools: loadedBase.tools,
        commands: loadedBase.commands,
        skills: loadedBase.skills,
        extensions: 0,
        templates: 0,
      },
      recent: [],
      agenote: null,
    };

    scheduler?.dispose();
    scheduler = new UiScheduler(
      (reason) => {
        if (disposed || !state) return;
        if (reason === "active") {
          state.spinnerIndex = (state.spinnerIndex + 1) & 0xffff;
        }
        requestRender();
      },
      { animate, activeIntervalMs: 125 },
    );
    scheduler.startIdleServices();

    // Register process exit guard cleanly (and remove it in session_shutdown)
    if (exitListener) process.off("exit", exitListener);
    exitListener = cleanup;
    process.on("exit", exitListener);

    // Pi 1.9+ native UI hooks
    try {
      ctx.ui.setWorkingVisible?.(false);
    } catch {}
    try {
      ctx.ui.setHiddenThinkingLabel?.("MAGI // INTERNAL DELIBERATION...");
    } catch {}

    gitPoller?.stop();
    gitPoller = new GitStatusPoller(cwd, (git) => {
      if (disposed || !state) return;
      if (onGitUpdate(state, git)) {
        requestRender();
      }
    });

    ctx.ui.setFooter((tui, theme, footerData) => {
      tuiRef = tui;
      const factory = createEmptyFooter((branch) => {
        gitPoller?.notifyBranchHint(branch);
      });
      return factory(tui, theme, footerData);
    });

    ctx.ui.setEditorComponent(
      createCockpitEditorFactory(
        () => state!,
        () => ctx.ui.theme as unknown as { appearance?: "dark" | "light"; fg: (k: string, s: string) => string },
        () => scheduler?.isFlashActive() ?? false,
      ),
    );

    createMechaHudWidget(
      ctx.ui,
      () => state!,
      () => scheduler?.isBlinking() ?? false,
    );

    if (isStartup) {
      applyHeaderVisibility(ctx, true);
    } else {
      state.welcomeVisible = false;
    }

    updateTitle(ctx, cwd);

    // Launch all non-blocking background discovery tasks
    gitPoller.start();

    void discoverContextFilesAsync(settings).then((files) => {
      if (disposed || !welcome) return;
      welcome.loaded.contextFiles = files;
      welcome.version++;
      requestRender();
    });

    void Promise.all([
      discoverLocalExtensionsAsync(),
      discoverLocalTemplatesAsync(),
    ]).then(([extensions, templates]) => {
      if (disposed || !welcome) return;
      welcome.loaded.extensions = extensions;
      welcome.loaded.templates = templates;
      welcome.version++;
      requestRender();
    });

    if (isStartup) {
      void collectRecentSessions(cwd, 3).then((recent) => {
        if (disposed || !welcome) return;
        welcome.recent = recent;
        welcome.version++;
        requestRender();
      });
      void runAgenoteHealthAsync().then((agenote) => {
        if (disposed || !welcome) return;
        welcome.agenote = agenote;
        welcome.version++;
        requestRender();
      });
    }
  });

  // ── Lifecycle events ────────────────────────────────────────────────────

  pi.on("input", async (_event, _ctx) => {
    if (disposed || !state) return;
    onPilotInput(state);
    scheduler?.triggerFlash(260);
    requestRender();
  });

  pi.on("agent_start", async (_event, ctx) => {
    if (disposed || !state) return;
    scheduler?.cancelMoodRevert();
    onAgentStart(state);
    scheduler?.setActive(true);
    gitPoller?.setActive(true);

    if (state.welcomeVisible) {
      applyHeaderVisibility(ctx, false);
    }
    updateTitle(ctx, state.cwd);
    requestRender();
  });

  pi.on("turn_start", async (_event, _ctx) => {
    if (disposed || !state) return;
    onTurnStart(state);
    requestRender();
  });

  pi.on("tool_execution_start", async (event, _ctx) => {
    if (disposed || !state) return;
    onToolStart(state, event.toolCallId, event.toolName);
    requestRender();
  });

  pi.on("tool_execution_end", async (event, ctx) => {
    if (disposed || !state) return;
    onToolEnd(state, event.toolCallId, event.toolName, event.isError);
    syncContextUsage(ctx);
    gitPoller?.triggerSoon(650);
    requestRender();
  });

  pi.on("message_end", async (event, ctx) => {
    if (disposed || !state) return;
    const msg = event.message as {
      role?: string;
      usage?: { input?: number; output?: number; cost?: { total?: number } };
    };
    if (msg?.role === "assistant" && msg.usage) {
      addMessageUsage(
        state,
        msg.usage.input ?? 0,
        msg.usage.output ?? 0,
        msg.usage.cost?.total ?? 0,
      );
      syncContextUsage(ctx);
      requestRender();
    }
  });

  pi.on("ui_prompt_start", async (event, _ctx) => {
    if (disposed || !state) return;
    onUiPromptStart(state, event.title);
    requestRender();
  });

  pi.on("ui_prompt_end", async (_event, _ctx) => {
    if (disposed || !state) return;
    onUiPromptEnd(state);
    requestRender();
  });

  pi.on("agent_settled", async (event, ctx) => {
    if (disposed || !state) return;
    scheduler?.setActive(false);
    gitPoller?.setActive(false);
    gitPoller?.triggerSoon(250);
    syncContextUsage(ctx);

    const debrief = onAgentSettled(
      state,
      Boolean(event.aborted),
      celebrationThresholdMs,
    );
    try {
      ctx.ui.notify?.(debrief.notifyMessage, debrief.notifyLevel);
    } catch {}

    scheduler?.scheduleMoodRevert(debrief.revertDelayMs, () => {
      if (!state || state.workState !== "idle") return;
      state.mood = deriveRestingMood(state);
      bumpState(state);
    });

    updateTitle(ctx, state.cwd);
    requestRender();
  });

  pi.on("model_select", async (_event, ctx) => {
    if (disposed || !state) return;
    onModelSelect(
      state,
      ctx.model?.name ?? ctx.model?.id ?? "no model",
      ctx.model?.provider ?? "unknown",
    );
    scheduler?.triggerModelFlash(450, () => {
      if (!state) return;
      state.modelFlashActive = false;
      bumpState(state);
    });
    requestRender();
  });

  pi.on("thinking_level_select", async (_event, _ctx) => {
    if (disposed || !state) return;
    try {
      onThinkingSelect(state, pi.getThinkingLevel());
    } catch {
      onThinkingSelect(state, "off");
    }
    requestRender();
  });

  pi.on("session_info_changed", async (event, ctx) => {
    if (disposed || !state) return;
    state.sessionName = event.name;
    bumpState(state);
    updateTitle(ctx, state.cwd);
    requestRender();
  });

  pi.on("session_compact", async (_event, ctx) => {
    if (disposed || !state) return;
    syncContextUsage(ctx);
    state.commsLine = "LCL filtered — compaction complete.";
    bumpState(state);
    requestRender();
  });

  pi.on("session_tree", async (_event, ctx) => {
    if (disposed || !state) return;
    syncContextUsage(ctx);
    state.commsLine = "Timeline branch shifted.";
    bumpState(state);
    requestRender();
  });

  pi.on("session_shutdown", async (_event, _ctx) => {
    cleanup();
  });

  // ── /eva command & MAGI overlay ─────────────────────────────────────────

  const evaSubcommands: readonly AutocompleteItem[] = [
    { value: "nerv", label: "nerv", description: "Switch to NERV-HQ Command Amber" },
    { value: "01", label: "01", description: "Switch to UNIT-01 Violet/Bio-Green" },
    { value: "02", label: "02", description: "Switch to UNIT-02 Vermilion/Gold" },
    { value: "00", label: "00", description: "Switch to UNIT-00 Cobalt/Ice" },
    { value: "full", label: "full", description: "Full 4-line mecha HUD" },
    { value: "compact", label: "compact", description: "Single-line tactical strip" },
    { value: "minimal", label: "minimal", description: "Hide below-editor HUD" },
    { value: "anim", label: "anim", description: "Toggle cockpit animations" },
    { value: "header", label: "header", description: "Toggle launch briefing header" },
    { value: "reset", label: "reset", description: "Restore default NERV / full HUD" },
  ];

  const handleEvaCommand = async (
    args: string,
    ctx: ExtensionCommandContext,
  ): Promise<void> => {
    if (ctx.mode !== "tui" || !ctx.hasUI || !state) {
      ctx.ui.notify("/eva requires interactive TUI mode", "warning");
      return;
    }

    const cycleLayout = (): HudLayout => {
      const idx = LAYOUT_IDS.indexOf(state!.layout);
      const next = LAYOUT_IDS[(idx + 1) % LAYOUT_IDS.length]!;
      setHudLayout(state!, next);
      requestRender();
      return next;
    };

    const toggleAnimations = (): boolean => {
      const next = !state!.animationsEnabled;
      state!.animationsEnabled = next;
      scheduler?.setAnimate(next);
      state!.commsLine = `Cockpit animations -> ${next ? "ON" : "OFF"}.`;
      bumpState(state!);
      requestRender();
      return next;
    };

    const toggleHeader = (): boolean => {
      const next = !state!.welcomeVisible;
      applyHeaderVisibility(ctx, next);
      requestRender();
      return next;
    };

    const trimmed = args.trim().toLowerCase();
    if (!trimmed) {
      await openMagiOverlay(ctx, () => state!, {
        setUnit: (u) => {
          setUnitPreset(state!, u);
          requestRender();
        },
        cycleLayout,
        toggleAnimations,
        toggleHeader,
      });
      return;
    }

    const tokens = trimmed.split(/\s+/);
    const cmd = tokens[0]!;
    const sub = tokens[1];

    if (UNIT_IDS.includes(cmd as UnitPreset)) {
      setUnitPreset(state, cmd as UnitPreset);
      requestRender();
      return;
    }
    if (cmd === "unit" && sub && UNIT_IDS.includes(sub as UnitPreset)) {
      setUnitPreset(state, sub as UnitPreset);
      requestRender();
      return;
    }
    if (LAYOUT_IDS.includes(cmd as HudLayout)) {
      setHudLayout(state, cmd as HudLayout);
      requestRender();
      return;
    }
    if (cmd === "anim") {
      if (sub === "on" || sub === "1") {
        state.animationsEnabled = true;
        scheduler?.setAnimate(true);
      } else if (sub === "off" || sub === "0") {
        state.animationsEnabled = false;
        scheduler?.setAnimate(false);
      } else {
        toggleAnimations();
        return;
      }
      bumpState(state);
      requestRender();
      return;
    }
    if (cmd === "header") {
      toggleHeader();
      return;
    }
    if (cmd === "reset") {
      setUnitPreset(state, "nerv");
      setHudLayout(state, "full");
      const animDefault = shouldAnimate(undefined);
      state.animationsEnabled = animDefault;
      scheduler?.setAnimate(animDefault);
      bumpState(state);
      requestRender();
      return;
    }

    ctx.ui.notify(
      "Usage: /eva [nerv|01|02|00|full|compact|minimal|anim|header|reset]",
      "info",
    );
  };

  pi.registerCommand("eva", {
    description: "Open EVA MAGI Cockpit HUD or switch unit/layout",
    getArgumentCompletions: (prefix: string) => {
      const p = prefix.trim().toLowerCase();
      const matched = evaSubcommands.filter((item) => item.value.startsWith(p));
      return matched.length > 0 ? [...matched] : null;
    },
    handler: handleEvaCommand,
  });
}

export default function piUiExtension(pi: ExtensionAPI): void {
  createCockpitExtension(pi);
}
