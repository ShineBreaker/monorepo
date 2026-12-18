import { describe, expect, test } from "bun:test";
import {
  driveText,
  formatDuration,
  formatTimeAgo,
  layoutText,
  modeText,
  resolveLocale,
  t,
} from "../shared/i18n.ts";
import { createInitialCockpitState, setCockpitLocale } from "../shared/telemetry.ts";

describe("shared/i18n", () => {
  test("resolves explicit preferences and common system locale forms", () => {
    expect(resolveLocale("ja", { LANG: "zh_CN.UTF-8" })).toBe("ja");
    expect(resolveLocale("auto", { LC_ALL: "zh_CN.UTF-8", LANG: "en_US.UTF-8" })).toBe("zh");
    expect(resolveLocale(undefined, { LC_MESSAGES: "ja_JP.UTF-8" })).toBe("ja");
    expect(resolveLocale(undefined, { LANG: "fr_FR.UTF-8" })).toBe("en");
    expect(resolveLocale("invalid" as never, { LANG: "ja_JP.UTF-8" })).toBe("ja");
  });

  test("provides localized cockpit copy, formatting, and safe interpolation", () => {
    expect(t("zh", "editor.awaiting")).toBe("！等待驾驶员确认");
    expect(t("ja", "overlay.language")).toBe("言語");
    expect(t("en", "comms.prompt.named", { title: "Save file?" })).toContain("Save file?");
    expect(formatDuration(65_000, "zh")).toBe("1分5秒");
    expect(formatDuration(3_661_000, "ja")).toBe("1時間1分");
    expect(formatDuration(-1, "en")).toBe("0s");
    expect(formatTimeAgo(0, 120_000, "zh")).toBe("2分钟前");
    expect(formatTimeAgo(0, 120_000, "ja")).toBe("2分前");
  });

  test("localizes drive, layout, and motion labels", () => {
    expect(driveText("zh", "BERSERK")).toBe("暴走");
    expect(layoutText("ja", "compact")).toBe("コンパクト");
    expect(modeText("zh", "rich")).toBe("炫彩");
  });

  test("switches state language and its active comms message", () => {
    const state = createInitialCockpitState("/repo", { hour: 12, locale: "en" });
    setCockpitLocale(state, "zh", 1234);
    expect(state.locale).toBe("zh");
    expect(state.commsLine).toBe(t("zh", "lang.changed"));
    expect(state.commsChangedAtMs).toBe(1234);
  });
});
