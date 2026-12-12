// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * settings.ts — XDG-compatible settings.json reader with silent fallback.
 */

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { getAgentDir } from "@earendil-works/pi-coding-agent";
import type { HudLayout, MotionMode, UnitPreset } from "../shared/types.ts";

export interface PiUiSettings {
  readonly unit?: UnitPreset;
  readonly layout?: HudLayout;
  readonly motion?: MotionMode;
  readonly animations?: boolean;
  readonly celebrationThresholdMs?: number;
}

export interface Settings {
  readonly quietStartup?: boolean;
  readonly piUi?: PiUiSettings;
  readonly globalContext?: {
    enabled?: boolean;
    contextDir?: string;
    files?: readonly string[];
    extraFiles?: readonly string[];
    maxFiles?: number;
    maxBytesPerFile?: number;
    maxTotalBytes?: number;
  };
  readonly [key: string]: unknown;
}

export function resolveSettingsPath(): string {
  return join(getAgentDir(), "settings.json");
}

export function readSettings(): Settings {
  const path = resolveSettingsPath();
  try {
    const raw = readFileSync(path, "utf8");
    const parsed: unknown = JSON.parse(raw);
    if (
      parsed === null ||
      typeof parsed !== "object" ||
      Array.isArray(parsed)
    ) {
      return {};
    }
    return parsed as Settings;
  } catch {
    return {};
  }
}

export function expandEnvPath(input: string): string {
  const home = process.env.HOME ?? "";
  let expanded = input;
  if (expanded === "~") expanded = home;
  else if (expanded.startsWith("~/")) expanded = home + expanded.slice(1);
  expanded = expanded.replace(
    /\$([A-Z_][A-Z0-9_]*)|\$\{([A-Z_][A-Z0-9_]*)\}/g,
    (_match, bare, braced) => {
      const key: string = bare ?? braced ?? "";
      const value = process.env[key];
      if (value !== undefined) return value;
      switch (key) {
        case "HOME":
          return home;
        case "XDG_CONFIG_HOME":
          return home + "/.config";
        case "XDG_DATA_HOME":
          return home + "/.local/share";
        case "XDG_CACHE_HOME":
          return home + "/.cache";
        default:
          return "";
      }
    },
  );
  return expanded;
}
