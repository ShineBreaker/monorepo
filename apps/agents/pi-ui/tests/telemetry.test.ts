import { describe, expect, test } from "bun:test";
import {
  createInitialCockpitState,
  deriveRestingMood,
  formatSyncDisplay,
  getDriveLabel,
  getSortieGreeting,
  isBerserkMode,
  onAgentSettled,
  onAgentStart,
  onContextUsage,
  onModelSelect,
  onPilotInput,
  onThinkingSelect,
  onToolEnd,
  onToolStart,
  onTurnStart,
  onUiPromptEnd,
  onUiPromptStart,
} from "../shared/telemetry.ts";

describe("shared/telemetry", () => {
  test("sync ratio climbs on clean operations and resets streak on error", () => {
    const s = createInitialCockpitState("/repo", { hour: 10 });
    expect(s.syncRatio).toBe(42.0);
    expect(s.mood).toBe("standby");

    onPilotInput(s);
    expect(s.mood).toBe("locked");
    expect(s.syncRatio).toBe(45.5);

    onAgentStart(s, 1000);
    expect(s.workState).toBe("engaging");
    expect(s.mood).toBe("engaging");

    onTurnStart(s);
    onToolStart(s, "tc-1", "bash", 1100);
    expect(s.activeTools.length).toBe(1);
    expect(s.commsLine).toContain("bash");

    onToolEnd(s, "tc-1", "bash", false);
    expect(s.activeTools.length).toBe(0);
    expect(s.stats.streak).toBe(1);
    expect(s.syncRatio).toBe(49.2);

    onToolStart(s, "tc-2", "edit", 1200);
    onToolEnd(s, "tc-2", "edit", true);
    expect(s.stats.toolErrors).toBe(1);
    expect(s.stats.streak).toBe(0);
    expect(s.syncRatio).toBe(40.7);
  });

  test("context usage hysteresis transitions and recovers cleanly", () => {
    const s = createInitialCockpitState("/repo", { hour: 14 });
    onContextUsage(s, 75, 75_000, 100_000);
    expect(s.mood).toBe("caution");

    const res = onContextUsage(s, 92, 92_000, 100_000);
    expect(res.crossed90).toBe(true);
    expect(s.mood).toBe("critical");

    onContextUsage(s, 30, 30_000, 100_000);
    expect(s.mood).toBe("standby");
    expect(s.warnedAt90).toBe(false);
    expect(deriveRestingMood(s)).toBe("standby");
  });

  test("ui_prompt preserves and restores prior workState and mood", () => {
    const s = createInitialCockpitState("/repo", { hour: 14 });
    onAgentStart(s, 1000);
    onUiPromptStart(s, "Confirm rm -rf");
    expect(s.workState).toBe("awaiting");
    expect(s.mood).toBe("awaiting");

    onUiPromptEnd(s);
    expect(s.workState).toBe("engaging");
    expect(s.mood).toBe("engaging");
  });

  test("berserk mode activates on max drive + high sync or streak", () => {
    const s = createInitialCockpitState("/repo", { hour: 14 });
    onThinkingSelect(s, "max");
    expect(getDriveLabel("max")).toBe("BERSERK");
    expect(isBerserkMode(s)).toBe(false);

    s.syncRatio = 90.0;
    expect(isBerserkMode(s)).toBe(true);
    expect(formatSyncDisplay(s)).toBe("400.0% BERSERK");
  });

  test("agent_settled handles abort vs normal debrief", () => {
    const s = createInitialCockpitState("/repo", { hour: 2 });
    expect(getSortieGreeting(2)).toBe("NIGHT WATCH");

    onAgentStart(s, 1000);
    const abortDebrief = onAgentSettled(s, true, 15_000, 6000);
    expect(abortDebrief.notifyLevel).toBe("warning");
    expect(s.mood).toBe("caution");

    onAgentStart(s, 10_000);
    onModelSelect(s, "Claude Sonnet 5", "anthropic");
    const okDebrief = onAgentSettled(s, false, 15_000, 30_000);
    expect(okDebrief.notifyLevel).toBe("info");
    expect(okDebrief.notifyMessage).toContain("Sortie complete");
    expect(s.mood).toBe("victory");
  });

  test("agent error debrief avoids false victory and protects pilot tone", () => {
    const s = createInitialCockpitState("/repo", { hour: 14 });
    onAgentStart(s, 1000);
    const beforeFailure = s.syncRatio;

    const debrief = onAgentSettled(s, false, 15_000, 6000, true);

    expect(debrief.notifyLevel).toBe("error");
    expect(debrief.notifyMessage).toContain("Sortie fault");
    expect(s.syncRatio).toBeLessThan(beforeFailure);
    expect(s.mood).toBe("caution");
    expect(s.commsLine).toContain("cockpit is safe");
  });
});
