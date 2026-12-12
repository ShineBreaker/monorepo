import { describe, expect, test } from "bun:test";
import {
  KeybindingsManager,
  TUI_KEYBINDINGS,
  visibleWidth,
  type EditorTheme,
  type TUI,
} from "@earendil-works/pi-tui";
import {
  createInitialCockpitState,
  onAgentStart,
  onPilotInput,
  onToolStart,
  setMotionMode,
} from "../shared/telemetry.ts";
import { CockpitEditor } from "../widgets/cockpit-editor.ts";
import { createLaunchHeader, type LaunchWelcomeData } from "../widgets/launch-header.ts";
import { createMagiOverlayComponent } from "../widgets/magi-overlay.ts";
import {
  renderMechaHudLines,
  VISOR_BLINK_FRAME,
  VISOR_SEQUENCES,
  VISOR_WIDTH,
} from "../widgets/mecha-hud.ts";

const MOCK_THEME = {
  appearance: "dark" as const,
  fg: (_k: string, s: string) => s,
};

const MOCK_TUI = {
  terminal: { columns: 100, rows: 30 },
  requestRender: () => {},
} as unknown as TUI;

const MOCK_EDITOR_THEME: EditorTheme = {
  borderColor: (s: string) => s,
  selectList: {
    selectedPrefix: (s: string) => s,
    selectedText: (s: string) => s,
    description: (s: string) => s,
    scrollInfo: (s: string) => s,
    noMatch: (s: string) => s,
  },
};

describe("widgets/eva-cockpit", () => {
  test("every visor sequence frame line is strictly 10 ASCII 1-column chars", () => {
    const allFrames = [
      ...Object.values(VISOR_SEQUENCES).flat(),
      VISOR_BLINK_FRAME,
    ];
    expect(allFrames.length).toBeGreaterThan(20);
    for (const frame of allFrames) {
      expect(frame.length).toBe(4);
      for (const row of frame) {
        expect(row.length).toBe(VISOR_WIDTH);
        expect(visibleWidth(row)).toBe(VISOR_WIDTH);
        expect(/^[\x20-\x7E]+$/.test(row)).toBe(true);
      }
    }
  });

  test("MechaHud satisfies visibleWidth <= width across widths, layouts, and phases", () => {
    const state = createInitialCockpitState("/home/user/pi-ui", { hour: 12 });
    state.modelName = "Claude Sonnet 5 Ultra Long Name";
    state.providerName = "anthropic";
    state.contextPercent = 72;
    state.contextWindow = 200_000;

    for (const layout of ["full", "compact", "minimal"] as const) {
      state.layout = layout;
      for (const phase of [0, 7, 15, 31]) {
        state.animPhase = phase;
        for (const width of [10, 14, 24, 34, 48, 80, 120]) {
          const lines = renderMechaHudLines(state, width, false, state.sessionStartMs + 5000);
          for (const line of lines) {
            expect(visibleWidth(line)).toBeLessThanOrEqual(width);
          }
        }
      }
    }
  });

  test("LaunchHeader caches output and keeps visibleWidth <= width across phases", () => {
    const state = createInitialCockpitState("/home/user/pi-ui", { hour: 9 });
    state.modelName = "deepseek-v4.1-flash";
    state.providerName = "magpie";
    const welcome: LaunchWelcomeData = {
      version: 1,
      tips: ["/eva opens HUD", "Tab cycles drive", "Esc aborts"],
      loaded: {
        contextFiles: [{ resolved: "/tmp/a.md", size: 2048, readable: true }],
        tools: 8,
        commands: 12,
        skills: 6,
        extensions: 3,
        templates: 2,
      },
      recent: [{ name: "refactor-tui", age: "2h ago" }],
      agenote: null,
    };

    const factory = createLaunchHeader(() => state, () => welcome);
    const comp = factory(MOCK_TUI, MOCK_THEME as never);

    for (const phase of [0, 9, 23]) {
      state.animPhase = phase;
      for (const width of [30, 44, 60, 76, 100, 140]) {
        const lines = comp.render(width);
        for (const line of lines) {
          expect(visibleWidth(line)).toBeLessThanOrEqual(width);
        }
      }
    }

    const first = comp.render(100);
    const second = comp.render(100);
    expect(first).toBe(second);

    comp.invalidate();
    const afterInvalidate = comp.render(100);
    expect(afterInvalidate).not.toBe(first);
  });

  test("CockpitEditor never mutates super.render output and renders living rails within width", () => {
    const state = createInitialCockpitState("/home/user/pi-ui", { hour: 21 });
    state.git = { branch: "main", dirty: 2, staged: 1, ahead: 1, behind: 0 };
    const keybindings = new KeybindingsManager(TUI_KEYBINDINGS);
    const editor = new CockpitEditor(
      MOCK_TUI,
      MOCK_EDITOR_THEME,
      keybindings,
      () => state,
      () => MOCK_THEME,
      () => false,
    );

    const protoSuperRender = Object.getPrototypeOf(CockpitEditor.prototype).render as (
      w: number,
    ) => string[];

    // Idle breath + submit shockwave + active energy rail
    for (const width of [20, 44, 70, 100]) {
      const lines = editor.render(width);
      for (const line of lines) {
        expect(visibleWidth(line)).toBeLessThanOrEqual(width);
      }
    }

    onPilotInput(state, Date.now());
    const shockLines = editor.render(80);
    for (const line of shockLines) {
      expect(visibleWidth(line)).toBeLessThanOrEqual(80);
    }

    // Verify immutability when empty (placeholder injection)
    const superBefore = protoSuperRender.call(editor, 80);
    const snapshot = superBefore.slice();
    const rendered = editor.render(80);
    expect(rendered).not.toBe(superBefore);
    expect(superBefore).toEqual(snapshot);

    // Engaging state renders cleanly
    onAgentStart(state, Date.now());
    onToolStart(state, "t1", "bash");
    const activeLines = editor.render(80);
    expect(activeLines[0]).toContain("ENGAGING");
    for (const line of activeLines) {
      expect(visibleWidth(line)).toBeLessThanOrEqual(80);
    }
  });

  test("MagiOverlay handles hotkeys including motion mode cycle and closes on q", () => {
    const state = createInitialCockpitState("/repo", { hour: 10 });
    let closed = 0;
    let headerToggled = 0;
    let motionCycled = 0;
    let layoutCycled = 0;

    const comp = createMagiOverlayComponent(
      () => state,
      {
        setUnit: (u) => {
          state.unit = u;
          state.version++;
        },
        cycleLayout: () => {
          layoutCycled++;
          state.layout = "compact";
          state.version++;
          return state.layout;
        },
        cycleMotion: () => {
          motionCycled++;
          setMotionMode(state, "eco");
          return state.motionMode;
        },
        toggleHeader: () => {
          headerToggled++;
          state.welcomeVisible = !state.welcomeVisible;
          state.version++;
          return state.welcomeVisible;
        },
      },
      new KeybindingsManager(TUI_KEYBINDINGS),
      MOCK_TUI,
      () => {
        closed++;
      },
    );

    const initial = comp.render(80);
    expect(initial.length).toBeGreaterThan(10);
    for (const line of initial) {
      expect(visibleWidth(line)).toBeLessThanOrEqual(80);
    }

    comp.handleInput?.("2");
    expect(state.unit).toBe("01");
    comp.handleInput?.("c");
    expect(layoutCycled).toBe(1);
    comp.handleInput?.("m");
    expect(motionCycled).toBe(1);
    expect(state.motionMode).toBe("eco");
    comp.handleInput?.("h");
    expect(headerToggled).toBe(1);
    comp.handleInput?.("q");
    expect(closed).toBe(1);
  });
});
