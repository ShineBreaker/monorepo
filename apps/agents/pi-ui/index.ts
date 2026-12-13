// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * pi-ui v3.5 — EVA Tactical Cockpit TUI Extension ("Living Cockpit").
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
import { readSettings, resolveAmbientIntervalMs } from "./data/settings.ts";
import { resolveLocale, t } from "./shared/i18n.ts";
import { stepTweens } from "./shared/motion.ts";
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
  setCockpitLocale,
  setMotionMode,
  setUnitPreset,
} from "./shared/telemetry.ts";
import { resolveMotionMode } from "./shared/theme.ts";
import type {
  CockpitState,
  CockpitLocale,
  LanguagePreference,
  HudLayout,
  MotionMode,
  UnitPreset,
} from "./shared/types.ts";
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
const MOTION_IDS: readonly MotionMode[] = ["rich", "eco", "off"];
const LOCALE_IDS: readonly CockpitLocale[] = ["en", "zh", "ja"];

export function createCockpitExtension(pi: ExtensionAPI): void {
  let state: CockpitState | null = null;
  let welcome: LaunchWelcomeData | null = null;
  let scheduler: UiScheduler | null = null;
  let gitPoller: GitStatusPoller | null = null;
  let tuiRef: TUI | null = null;
  let overlayOpen = false;
  let celebrationThresholdMs = 15_000;
  let runFailed = false;
  let disposed = false;
  let exitListener: (() => void) | null = null;
  let currentLocale: CockpitLocale = resolveLocale(undefined);

  const requestRender = (): void => {
    if (!disposed) {
      tuiRef?.requestRender();
    }
  };

  const syncTweenLoop = (): void => {
    if (!state || !scheduler) return;
    scheduler.setTweening(state.displayedSync !== state.syncRatio);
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

  const syncContextUsage = (
    ctx: ExtensionContext,
    modelOverride?: { contextWindow?: number },
  ): boolean => {
    if (!state) return false;
    const usage = ctx.getContextUsage?.();
    const model = modelOverride ?? ctx.model;
    const contextWindow = usage?.contextWindow ?? model?.contextWindow ?? 0;
    const tokens = usage?.tokens ?? null;
    const percent =
      usage?.percent ??
      (tokens !== null && contextWindow > 0
        ? (tokens / contextWindow) * 100
        : null);
    const res = onContextUsage(state, percent, tokens, contextWindow);
    if (res.crossed90) {
      try {
        ctx.ui.notify(
          t(state.locale, "alert.context", {
            percent: Math.round(state.contextPercent ?? 90),
          }),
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
    overlayOpen = false;
  };

  // ── session_start ───────────────────────────────────────────────────────
  pi.on("session_start", async (event, ctx) => {
    if (ctx.mode !== "tui" || !ctx.hasUI) return;

    disposed = false;
    const settings = readSettings();
    const uiCfg = settings.piUi ?? {};
    const ambientIntervalMs = resolveAmbientIntervalMs(uiCfg);
    currentLocale = resolveLocale(uiCfg.language);
    celebrationThresholdMs = uiCfg.celebrationThresholdMs ?? 15_000;
    const motionMode = resolveMotionMode(uiCfg.motion, uiCfg.animations);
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
      motionMode,
      appearance,
      locale: currentLocale,
      welcomeVisible: isStartup,
    });
    runFailed = false;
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
        if (reason === "active" || reason === "ambient") {
          state.animPhase = (state.animPhase + 1) & 0x7fffffff;
          if (reason === "active") {
            state.spinnerIndex = (state.spinnerIndex + 1) & 0xffff;
          }
          const stillTweening = stepTweens(state);
          scheduler?.setTweening(stillTweening);
        }
        requestRender();
      },
      {
        motionMode,
        richBurstMs: 60,
        richAmbientMs: ambientIntervalMs,
        ecoBurstMs: 100,
      },
    );
    scheduler.startIdleServices();
    if (isStartup && motionMode !== "off") {
      scheduler.triggerBoot(1800);
    }

    if (exitListener) process.off("exit", exitListener);
    exitListener = cleanup;
    process.on("exit", exitListener);

    try {
      ctx.ui.setWorkingVisible?.(false);
    } catch {}
    try {
      ctx.ui.setHiddenThinkingLabel?.(t(currentLocale, "thinking.label"));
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
        () =>
          ctx.ui.theme as unknown as {
            appearance?: "dark" | "light";
            fg: (k: string, s: string) => string;
          },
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
    scheduler?.triggerShockwave(360);
    syncTweenLoop();
    requestRender();
  });

  pi.on("agent_start", async (_event, ctx) => {
    if (disposed || !state) return;
    runFailed = false;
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
    syncTweenLoop();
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
    syncTweenLoop();
    syncContextUsage(ctx);
    gitPoller?.triggerSoon(650);
    requestRender();
  });

  pi.on("agent_before_settle", async (event, _ctx) => {
    if (disposed) return;
    runFailed = event.outcome === "error";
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

    const aborted = Boolean(event.aborted);
    const failed = runFailed;
    runFailed = false;
    const debrief = onAgentSettled(
      state,
      aborted,
      celebrationThresholdMs,
      Date.now(),
      failed,
    );
    if (!aborted && !failed) {
      scheduler?.triggerVictoryBurst(2500);
    }
    syncTweenLoop();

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

  pi.on("model_select", async (event, ctx) => {
    if (disposed || !state) return;
    const nextModel = event.model ?? ctx.model;
    onModelSelect(
      state,
      nextModel?.name ?? nextModel?.id ?? "no model",
      nextModel?.provider ?? "unknown",
    );
    try {
      const level = pi.getThinkingLevel();
      if (level && level !== state.thinkingLevel) {
        state.thinkingLevel = level;
        bumpState(state);
      }
    } catch {}
    syncContextUsage(ctx, nextModel);
    scheduler?.triggerModelFlash(450, () => {
      if (!state) return;
      state.modelFlashActive = false;
      bumpState(state);
    });
    requestRender();
  });

  pi.on("thinking_level_select", async (event, ctx) => {
    if (disposed || !state) return;
    try {
      onThinkingSelect(state, event.level ?? pi.getThinkingLevel());
    } catch {
      onThinkingSelect(state, "off");
    }
    syncContextUsage(ctx);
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
    state.commsLine = t(state.locale, "comms.compact");
    state.commsChangedAtMs = Date.now();
    bumpState(state);
    requestRender();
  });

  pi.on("session_tree", async (_event, ctx) => {
    if (disposed || !state) return;
    syncContextUsage(ctx);
    state.commsLine = t(state.locale, "comms.timeline");
    state.commsChangedAtMs = Date.now();
    bumpState(state);
    requestRender();
  });

  pi.on("session_shutdown", async (_event, _ctx) => {
    cleanup();
  });

  // ── /eva command & MAGI overlay ─────────────────────────────────────────

  const evaSubcommands = (locale: CockpitLocale): readonly AutocompleteItem[] => [
    { value: "nerv", label: "nerv", description: t(locale, "command.unit") },
    { value: "01", label: "01", description: t(locale, "command.unit") },
    { value: "02", label: "02", description: t(locale, "command.unit") },
    { value: "00", label: "00", description: t(locale, "command.unit") },
    { value: "full", label: "full", description: t(locale, "command.layout") },
    { value: "compact", label: "compact", description: t(locale, "command.layout") },
    { value: "minimal", label: "minimal", description: t(locale, "command.layout") },
    { value: "rich", label: "rich", description: t(locale, "command.motion") },
    { value: "eco", label: "eco", description: t(locale, "command.motion") },
    { value: "off", label: "off", description: t(locale, "command.motion") },
    { value: "anim", label: "anim", description: t(locale, "command.animation") },
    { value: "lang", label: "lang", description: t(locale, "command.language") },
    { value: "header", label: "header", description: t(locale, "command.header") },
    { value: "reset", label: "reset", description: t(locale, "command.reset") },
  ];

  const applyMotion = (mode: MotionMode): MotionMode => {
    if (!state) return mode;
    setMotionMode(state, mode);
    scheduler?.setMotionMode(mode);
    requestRender();
    return mode;
  };

  const applyLocale = (
    locale: CockpitLocale,
    ctx?: ExtensionContext,
  ): CockpitLocale => {
    if (!state) return locale;
    currentLocale = locale;
    if (state.locale === locale) return locale;
    setCockpitLocale(state, locale);
    try {
      ctx?.ui.setHiddenThinkingLabel?.(t(locale, "thinking.label"));
    } catch {}
    requestRender();
    return locale;
  };

  const cycleLayout = (): HudLayout => {
    if (!state) return "full";
    const idx = LAYOUT_IDS.indexOf(state.layout);
    const next = LAYOUT_IDS[(idx + 1) % LAYOUT_IDS.length]!;
    setHudLayout(state, next);
    requestRender();
    return next;
  };

  const cycleMotion = (): MotionMode => {
    const current = state?.motionMode ?? "rich";
    const idx = MOTION_IDS.indexOf(current);
    return applyMotion(MOTION_IDS[(idx + 1) % MOTION_IDS.length]!);
  };

  const cycleLocale = (ctx?: ExtensionContext): CockpitLocale => {
    const current = state?.locale ?? currentLocale;
    const idx = LOCALE_IDS.indexOf(current);
    return applyLocale(LOCALE_IDS[(idx + 1) % LOCALE_IDS.length]!, ctx);
  };

  const toggleHeader = (ctx: ExtensionContext): boolean => {
    if (!state) return false;
    const next = !state.welcomeVisible;
    applyHeaderVisibility(ctx, next);
    requestRender();
    return next;
  };

  const openCockpitOverlay = async (ctx: ExtensionContext): Promise<void> => {
    if (ctx.mode !== "tui" || !ctx.hasUI || !state) {
      ctx.ui.notify(t(currentLocale, "command.mode"), "warning");
      return;
    }
    try {
      overlayOpen = true;
      scheduler?.setOverlayOpen(true);
      await openMagiOverlay(ctx, () => state!, {
        setUnit: (unit) => {
          setUnitPreset(state!, unit);
          requestRender();
        },
        cycleLayout,
        cycleMotion,
        cycleLocale: () => cycleLocale(ctx),
        toggleHeader: () => toggleHeader(ctx),
      });
    } finally {
      scheduler?.setOverlayOpen(false);
      overlayOpen = false;
    }
  };

  const handleEvaCommand = async (
    args: string,
    ctx: ExtensionCommandContext,
  ): Promise<void> => {
    if (ctx.mode !== "tui" || !ctx.hasUI || !state) {
      ctx.ui.notify(t(currentLocale, "command.mode"), "warning");
      return;
    }

    const trimmed = args.trim().toLowerCase();
    if (!trimmed) {
      await openCockpitOverlay(ctx);
      return;
    }

    const tokens = trimmed.split(/\s+/);
    const cmd = tokens[0]!;
    const sub = tokens[1];

    if (cmd === "lang" || cmd === "language") {
      if (!sub) {
        ctx.ui.notify(`${t(state.locale, "lang.options")} · ${t(state.locale, "lang.name")}`, "info");
        return;
      }
      if (sub === "auto" || LOCALE_IDS.includes(sub as CockpitLocale)) {
        applyLocale(resolveLocale(sub as LanguagePreference), ctx);
        return;
      }
      ctx.ui.notify(t(state.locale, "command.usage"), "info");
      return;
    }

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
    if (MOTION_IDS.includes(cmd as MotionMode)) {
      applyMotion(cmd as MotionMode);
      return;
    }
    if (cmd === "motion" && sub && MOTION_IDS.includes(sub as MotionMode)) {
      applyMotion(sub as MotionMode);
      return;
    }
    if (cmd === "anim") {
      if (sub === "on" || sub === "1") {
        applyMotion("rich");
      } else if (sub === "off" || sub === "0") {
        applyMotion("off");
      } else {
        applyMotion(state.motionMode === "off" ? "rich" : "off");
      }
      return;
    }
    if (cmd === "header") {
      toggleHeader(ctx);
      return;
    }
    if (cmd === "reset") {
      setUnitPreset(state, "nerv");
      setHudLayout(state, "full");
      applyMotion(resolveMotionMode(undefined, undefined));
      return;
    }

    ctx.ui.notify(
      t(state.locale, "command.usage"),
      "info",
    );
  };

  pi.registerCommand("eva", {
    description: t(currentLocale, "command.description"),
    getArgumentCompletions: (prefix: string) => {
      const p = prefix.trim().toLowerCase();
      const locale = state?.locale ?? currentLocale;
      if (p.startsWith("lang ")) {
        const languagePrefix = p.slice("lang ".length);
        const choices: AutocompleteItem[] = [
          ...LOCALE_IDS.map((id) => ({
            value: id,
            label: id,
            description: t(id, "lang.name"),
          })),
          { value: "auto", label: "auto", description: t(locale, "lang.auto") },
        ];
        const matchedLanguages = choices.filter((item) =>
          item.value.startsWith(languagePrefix),
        );
        return matchedLanguages.length > 0 ? matchedLanguages : null;
      }
      const matched = evaSubcommands(locale).filter((item) =>
        item.value.startsWith(p),
      );
      return matched.length > 0 ? [...matched] : null;
    },
    handler: handleEvaCommand,
  });

  pi.registerShortcut("alt+e", {
    description: t(currentLocale, "command.shortcut"),
    handler: openCockpitOverlay,
  });
}

export default function piUiExtension(pi: ExtensionAPI): void {
  createCockpitExtension(pi);
}
