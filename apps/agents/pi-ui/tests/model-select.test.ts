import { describe, expect, test } from "bun:test";
import type {
  ExtensionAPI,
  ExtensionContext,
  ModelSelectEvent,
  ThinkingLevelSelectEvent,
} from "@earendil-works/pi-coding-agent";
import { KeybindingsManager, TUI_KEYBINDINGS, type Component, type EditorTheme, type TUI } from "@earendil-works/pi-tui";
import piUiExtension from "../index.ts";

function stripAnsi(s: string): string {
  return s.replace(/\x1b\[[0-9;]*m/g, "");
}

function setupHarness(initialModel: {
  id: string;
  name: string;
  provider: string;
  contextWindow: number;
}) {
  const handlers = new Map<string, (event: any, ctx: any) => Promise<void> | void>();
  let currentModel = { ...initialModel };
  let thinkingLevel = "max";
  let tokensUsed: number | null = 184_000;
  let useUndefinedUsage = false;
  let renderRequests = 0;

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
    registerCommand() {},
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
      notify() {},
    },
  } as unknown as ExtensionContext;

  return {
    start: () => handlers.get("session_start")!({ reason: "new" }, mockCtx),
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
    renderHud: () => hudComp!.render(100).map(stripAnsi),
    renderEditor: () => editorComp!.render(100).map(stripAnsi),
  };
}

describe("index model_select context synchronization", () => {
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
});
