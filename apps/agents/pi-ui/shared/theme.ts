// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * theme.ts — Precomputed 24-bit ANSI LUT palettes for all EVA Unit presets.
 *
 * All 8 combinations (4 presets × 2 appearances) are compiled once at module load.
 * Zero RGB conversion or string-building overhead occurs during render().
 */

import type { ThemeAppearance, UnitPreset } from "./types.ts";

export const RESET = "\x1b[0m";
export const BOLD = "\x1b[1m";
export const DIM = "\x1b[2m";

export interface EvaPalette {
  readonly preset: UnitPreset;
  readonly appearance: ThemeAppearance;
  readonly unitTag: string;
  readonly unitName: string;

  readonly primary: string;
  readonly secondary: string;
  readonly accent: string;
  readonly ok: string;
  readonly warn: string;
  readonly danger: string;
  readonly muted: string;
  readonly dim: string;

  readonly frameIdle: string;
  readonly frameActive: string;
  readonly frameFlash: string;
  readonly frameWarn: string;
  readonly frameDanger: string;
  readonly frameAwaiting: string;

  readonly visor: string;
  readonly sync: string;
  readonly berserk: string;
}

export interface UnitPresetMeta {
  readonly id: UnitPreset;
  readonly tag: string;
  readonly name: string;
}

export const UNIT_PRESETS: readonly UnitPresetMeta[] = [
  { id: "nerv", tag: "NERV-HQ", name: "NERV Command Amber" },
  { id: "01", tag: "UNIT-01", name: "Eva-01 Test Type" },
  { id: "02", tag: "UNIT-02", name: "Eva-02 Production" },
  { id: "00", tag: "UNIT-00", name: "Eva-00 Proto Type" },
] as const;

function rgb(r: number, g: number, b: number): string {
  return `\x1b[38;2;${r};${g};${b}m`;
}

function buildPalette(preset: UnitPreset, appearance: ThemeAppearance): EvaPalette {
  const isDark = appearance === "dark";

  // Shared semantic status hues calibrated per terminal appearance
  const ok = isDark ? rgb(56, 232, 126) : rgb(14, 138, 70);
  const warn = isDark ? rgb(255, 214, 10) : rgb(180, 118, 0);
  const danger = isDark ? rgb(255, 69, 58) : rgb(204, 34, 28);
  const primary = isDark ? rgb(230, 237, 243) : rgb(24, 30, 41);
  const muted = isDark ? rgb(139, 151, 168) : rgb(86, 98, 117);
  const dim = isDark ? rgb(92, 105, 124) : rgb(134, 144, 161);
  const frameIdle = isDark ? rgb(70, 84, 106) : rgb(156, 166, 181);
  const frameAwaiting = isDark ? rgb(56, 189, 248) : rgb(2, 132, 199);
  const berserk = isDark ? rgb(255, 45, 85) : rgb(196, 18, 56);

  switch (preset) {
    case "01": {
      const accent = isDark ? rgb(185, 131, 255) : rgb(124, 58, 237);
      const secondary = isDark ? rgb(57, 255, 136) : rgb(16, 150, 72);
      return Object.freeze({
        preset,
        appearance,
        unitTag: "UNIT-01",
        unitName: "Eva-01 Test Type",
        primary,
        secondary,
        accent,
        ok,
        warn,
        danger,
        muted,
        dim,
        frameIdle,
        frameActive: accent,
        frameFlash: isDark ? rgb(232, 205, 255) : rgb(88, 28, 135),
        frameWarn: warn,
        frameDanger: danger,
        frameAwaiting,
        visor: accent,
        sync: secondary,
        berserk,
      });
    }
    case "02": {
      const accent = isDark ? rgb(255, 77, 58) : rgb(212, 43, 28);
      const secondary = isDark ? rgb(255, 184, 0) : rgb(191, 120, 0);
      return Object.freeze({
        preset,
        appearance,
        unitTag: "UNIT-02",
        unitName: "Eva-02 Production",
        primary,
        secondary,
        accent,
        ok,
        warn,
        danger,
        muted,
        dim,
        frameIdle,
        frameActive: accent,
        frameFlash: isDark ? rgb(255, 210, 140) : rgb(154, 52, 18),
        frameWarn: warn,
        frameDanger: danger,
        frameAwaiting,
        visor: accent,
        sync: secondary,
        berserk,
      });
    }
    case "00": {
      const accent = isDark ? rgb(56, 189, 248) : rgb(2, 132, 199);
      const secondary = isDark ? rgb(226, 232, 240) : rgb(30, 41, 59);
      return Object.freeze({
        preset,
        appearance,
        unitTag: "UNIT-00",
        unitName: "Eva-00 Proto Type",
        primary,
        secondary,
        accent,
        ok,
        warn,
        danger,
        muted,
        dim,
        frameIdle,
        frameActive: accent,
        frameFlash: isDark ? rgb(205, 244, 255) : rgb(12, 74, 110),
        frameWarn: warn,
        frameDanger: danger,
        frameAwaiting,
        visor: accent,
        sync: accent,
        berserk,
      });
    }
    case "nerv":
    default: {
      const accent = isDark ? rgb(255, 149, 0) : rgb(204, 102, 0);
      const secondary = isDark ? rgb(56, 232, 126) : rgb(14, 138, 70);
      return Object.freeze({
        preset: "nerv",
        appearance,
        unitTag: "NERV-HQ",
        unitName: "NERV Command Amber",
        primary,
        secondary,
        accent,
        ok,
        warn,
        danger,
        muted,
        dim,
        frameIdle,
        frameActive: accent,
        frameFlash: isDark ? rgb(255, 232, 153) : rgb(161, 74, 0),
        frameWarn: warn,
        frameDanger: danger,
        frameAwaiting,
        visor: accent,
        sync: secondary,
        berserk,
      });
    }
  }
}

const PALETTES: Record<ThemeAppearance, Record<UnitPreset, EvaPalette>> = {
  dark: {
    nerv: buildPalette("nerv", "dark"),
    "01": buildPalette("01", "dark"),
    "02": buildPalette("02", "dark"),
    "00": buildPalette("00", "dark"),
  },
  light: {
    nerv: buildPalette("nerv", "light"),
    "01": buildPalette("01", "light"),
    "02": buildPalette("02", "light"),
    "00": buildPalette("00", "light"),
  },
};

/** O(1) lookup for precomputed 24-bit ANSI palette. */
export function getPalette(
  preset: UnitPreset,
  appearance: ThemeAppearance = "dark",
): EvaPalette {
  const table = PALETTES[appearance] ?? PALETTES.dark;
  return table[preset] ?? table.nerv;
}

export function paint(ansi: string, text: string): string {
  if (!text) return "";
  return `${ansi}${text}${RESET}`;
}

export function paintBold(ansi: string, text: string): string {
  if (!text) return "";
  return `${BOLD}${ansi}${text}${RESET}`;
}

/**
 * Resolve whether animations should run.
 * Priority: PI_UI_ANIMATIONS env -> explicit userPref -> SSH/CI/non-TTY disable -> default true.
 */
export function shouldAnimate(userPref?: boolean): boolean {
  const override = process.env.PI_UI_ANIMATIONS?.toLowerCase();
  if (override === "0" || override === "false") return false;
  if (override === "1" || override === "true") return true;

  if (userPref === false) return false;

  if (process.env.SSH_CONNECTION || process.env.SSH_TTY) return false;
  if (
    process.env.CI ||
    process.env.GITHUB_ACTIONS ||
    process.env.GITLAB_CI ||
    process.env.CIRCLECI ||
    process.env.BUILDKITE
  ) {
    return false;
  }
  if (!process.stdin.isTTY) return false;

  return userPref ?? true;
}
