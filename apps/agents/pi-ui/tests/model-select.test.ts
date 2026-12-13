import { describe, expect, test } from "bun:test";
import type {
  ExtensionAPI,
  ExtensionContext,
  ModelSelectEvent,
  ThinkingLevelSelectEvent,
} from "@earendil-works/pi-coding-agent";
import { KeybindingsManager, TUI_KEYBINDINGS, type Component, type EditorTheme, type TUI } from "@earendil-works/pi-tui";
import piUiExtension from "../index.ts";
import type { CockpitLocale } from "../shared/types.ts";

function stripAnsi(s: string): string {
  return s.replace(/\x1b\[[0-9;]*m/g, "");
}

function setupHarness(initialModel: {
  id: string;
  name: string;
  provider: string;
  contextWindow: number;
}, locale: CockpitLocale = "en") {
  const handlers = new Map<string, (event: any, ctx: any) => Promise<void> | void>();
  let currentModel = { ...initialModel };
  let thinkingLevel = "max";
  let tokensUsed: number | null = 184_000;
  let useUndefinedUsage = false;
  let renderRequests = 0;
  let shortcutHandler: ((ctx: ExtensionContext) => Promise<void> | void) | null = null;
  let evaCommandHandler: ((args: string, ctx: any) => Promise<void> | void) | null = null;
  let overlayComp: Component | null = null;
  const notifications: { message: string; level?: string }[] = [];

  let hudComp: Component | null = null;
  let editorComp: Component | null = null;

  const mockTui = {
    terminal: { columns: 100, rows: 30 },
    requestRender: () => {
      renderRequests++;
    },
  } as unknown as TUI;

  const mockTheme = {
    appearance: "dark" as const,
    fg: (_k: string, s: string) => s,
  };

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

  const mockPi = {
    on(name: string, fn: (e: any, ctx: any) => any) {
      handlers.set(name, fn);
    },
    registerCommand(_name: string, options: { handler: (args: string, ctx: any) => Promise<void> | void }) {
      evaCommandHandler = options.handler;
    },
    registerShortcut(_key: string, options: { handler: (ctx: ExtensionContext) => Promise<void> | void }) {
      shortcutHandler = options.handler;
    },
    getThinkingLevel: () => thinkingLevel,
    getSessionName: () => "test",
    getAllTools: () => [],
    getCommands: () => [],
  } as unknown as ExtensionAPI;

  piUiExtension(mockPi);

  const mockCtx = {
    mode: "tui",
    hasUI: true,
    cwd: process.cwd(),
    get model() {
      return currentModel;
    },
    getContextUsage: () => {
      if (useUndefinedUsage) return undefined;
      const cw = currentModel.contextWindow;
      return {
        tokens: tokensUsed,
        contextWindow: cw,
        percent: tokensUsed !== null && cw > 0 ? (tokensUsed / cw) * 100 : null,
      };
    },
    ui: {
      theme: mockTheme,
      setWorkingVisible() {},
      setHiddenThinkingLabel() {},
      setFooter(factory: any) {
        factory(mockTui, mockTheme, {
          getGitBranch: () => null,
          onBranchChange: () => () => {},
        });
      },
      setEditorComponent(factory: any) {
        editorComp = factory(
          mockTui,
          mockEditorTheme,
          new KeybindingsManager(TUI_KEYBINDINGS),
        );
      },
      setWidget(_k: string, factory: any) {
        hudComp = factory(mockTui, mockTheme);
      },
      setHeader() {},
      setTitle() {},
      custom<T>(factory: (tui: TUI, theme: unknown, keybindings: unknown, done: (value: T) => void) => Component) {
        return new Promise<T>((resolve) => {
          overlayComp = factory(
            mockTui,
            mockTheme,
            new KeybindingsManager(TUI_KEYBINDINGS),
            resolve,
          );
        });
      },
      notify(message: string, level?: string) {
        notifications.push({ message, level });
      },
    },
  } as unknown as ExtensionContext;

  return {
    start: async () => {
      await handlers.get("session_start")!({ reason: "new" }, mockCtx);
      // Pin the cockpit locale through the public command: assertions must not
      // depend on the host LANG or the user's settings.json.
      await evaCommandHandler?.(`lang ${locale}`, mockCtx);
    },
    shutdown: () => handlers.get("session_shutdown")!({ reason: "quit" }, mockCtx),
    selectModel: async (next: typeof initialModel, nextThinking?: string) => {
      const prev = currentModel;
      currentModel = { ...next };
      if (nextThinking !== undefined) thinkingLevel = nextThinking;
      const event = {
        type: "model_select",
        model: currentModel,
        previousModel: prev,
        source: "set",
      } as unknown as ModelSelectEvent;
      await handlers.get("model_select")!(event, mockCtx);
    },
    selectThinking: async (level: string) => {
      const prev = thinkingLevel;
      thinkingLevel = level;
      const event = {
        type: "thinking_level_select",
        level,
        previousLevel: prev,
      } as unknown as ThinkingLevelSelectEvent;
      await handlers.get("thinking_level_select")!(event, mockCtx);
    },
    setUndefinedUsage: (v: boolean) => {
      useUndefinedUsage = v;
    },
    getRenderRequests: () => renderRequests,
    pressAltE: async () => shortcutHandler?.(mockCtx),
    runEvaCommand: async (args: string) => evaCommandHandler?.(args, mockCtx),
    getOverlay: () => overlayComp,
    notifications,
    settleError: async () => {
      await handlers.get("agent_start")!({ type: "agent_start" }, mockCtx);
      await handlers.get("agent_before_settle")!({
        type: "agent_before_settle",
        outcome: "error",
      }, mockCtx);
      await handlers.get("agent_settled")!({
        type: "agent_settled",
        aborted: false,
      }, mockCtx);
    },
    renderHud: () => hudComp!.render(100).map(stripAnsi),
    renderEditor: () => editorComp!.render(100).map(stripAnsi),
  };
}

describe("index model_select context synchronization", () => {
  test("switches the live cockpit language with /eva lang", async () => {
    const h = setupHarness({
      id: "reasoning-model",
      name: "reasoning-model",
      provider: "magpie",
      contextWindow: 128_000,
    });

    await h.start();
    try {
      await h.runEvaCommand("lang zh");
      expect(h.renderHud().join("\n")).toContain("核心");
      expect(h.renderEditor().join("\n")).toContain("驱动");

      await h.runEvaCommand("lang ja");
      expect(h.renderHud().join("\n")).toContain("コア");

      await h.runEvaCommand("lang en");
      expect(h.renderHud().join("\n")).toContain("CORE");
    } finally {
      await h.shutdown();
    }
  });

  test("updates contextWindow, contextPercent, PATTERN RED mood, and recovers on switch back", async () => {
    const h = setupHarness({
      id: "deepseek-v4.1-flash",
      name: "deepseek-v4.1-flash",
      provider: "magpie",
      contextWindow: 1_000_000,
    });

    await h.start();
    try {
      const hudInitial = h.renderHud().join("\n");
      expect(hudInitial).toContain("18% / 1.0M BLUE");

      const rendersBefore = h.getRenderRequests();
      await h.selectModel({
        id: "claude-sonnet-4",
        name: "Claude Sonnet 4",
        provider: "anthropic",
        contextWindow: 200_000,
      });

      expect(h.getRenderRequests()).toBeGreaterThan(rendersBefore);
      const hud200k = h.renderHud().join("\n");
      expect(hud200k).toContain("Sonnet 4");
      expect(hud200k).toContain("92% / 200k RED");
      expect(h.renderEditor()[0]).toContain("PATTERN RED");

      // Switch back to 1M model: mood and percent should recover immediately
      await h.selectModel({
        id: "deepseek-v4.1-flash",
        name: "deepseek-v4.1-flash",
        provider: "magpie",
        contextWindow: 1_000_000,
      });
      const hudRecovered = h.renderHud().join("\n");
      expect(hudRecovered).toContain("18% / 1.0M BLUE");
      expect(h.renderEditor()[0]).not.toContain("PATTERN RED");
    } finally {
      await h.shutdown();
    }
  });

  test("falls back to event.model.contextWindow when getContextUsage returns undefined and syncs clamped thinking level", async () => {
    const h = setupHarness({
      id: "reasoning-model",
      name: "reasoning-model",
      provider: "magpie",
      contextWindow: 128_000,
    });
    h.setUndefinedUsage(true);

    await h.start();
    try {
      await h.selectModel(
        {
          id: "non-reasoning-model",
          name: "non-reasoning-model",
          provider: "local",
          contextWindow: 32_000,
        },
        "off",
      );

      const hud = h.renderHud().join("\n");
      expect(hud).toContain("non-reasoning-model");
      expect(hud).toContain("0% / 32k BLUE");
      expect(hud).toContain("OFF");
      expect(h.renderEditor().join("\n")).toContain("DRIVE: OFF");

      await h.selectThinking("high");
      expect(h.renderEditor().join("\n")).toContain("DRIVE: HIGH");
    } finally {
      await h.shutdown();
    }
  });

  test("Alt+E opens MAGI through Pi's registered shortcut", async () => {
    const h = setupHarness({
      id: "test-model",
      name: "test-model",
      provider: "local",
      contextWindow: 128_000,
    });

    await h.start();
    const opening = h.pressAltE();
    await Promise.resolve();
    expect(h.getOverlay()).not.toBeNull();
    h.getOverlay()!.handleInput?.("q");
    await opening;

    await h.shutdown();
  });

  test("failed agent settlement reports recovery instead of victory", async () => {
    const h = setupHarness({
      id: "test-model",
      name: "test-model",
      provider: "local",
      contextWindow: 128_000,
    });
    await h.start();
    try {
      await h.settleError();
      expect(h.notifications.at(-1)?.level).toBe("error");
      expect(h.notifications.at(-1)?.message).toContain("Sortie fault");
      expect(h.renderHud().join("\n")).toContain("cockpit is safe");
      expect(h.renderHud().join("\n")).not.toContain("victory");
    } finally {
      await h.shutdown();
    }
  });
});
