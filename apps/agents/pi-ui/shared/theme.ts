// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * theme.ts — Precomputed 24-bit ANSI LUT palettes & color ramps for all EVA Unit presets.
 *
 * All 8 combinations (4 presets × 2 appearances) and their multi-stop phosphor ramps
 * are compiled once at module load. Zero RGB math occurs during render().
 */

import type { MotionMode, ThemeAppearance, UnitPreset } from "./types.ts";

export const RESET = "\x1b[0m";
export const BOLD = "\x1b[1m";
export const DIM = "\x1b[2m";

type Rgb = readonly [number, number, number];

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

  /** Precomputed living motion ramps (startup-only compilation). */
  readonly railBreath: readonly string[];
  readonly energyTrail: readonly string[];
  readonly waveGradient: readonly string[];
  readonly lclGradient: readonly string[];
  readonly visorShell: string;
  readonly visorGlow: readonly string[];
  readonly hazardBright: string;
  readonly hazardDim: string;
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

function rgb(c: Rgb): string {
  return `\x1b[38;2;${c[0]};${c[1]};${c[2]}m`;
}

function lerpRgb(a: Rgb, b: Rgb, t: number): Rgb {
  const k = Math.max(0, Math.min(1, t));
  return [
    Math.round(a[0] + (b[0] - a[0]) * k),
    Math.round(a[1] + (b[1] - a[1]) * k),
    Math.round(a[2] + (b[2] - a[2]) * k),
  ];
}

function buildRamp(stops: readonly Rgb[], steps: number): readonly string[] {
  if (steps <= 1) return Object.freeze([rgb(stops[0]!)]);
  const out: string[] = [];
  const segs = stops.length - 1;
  for (let i = 0; i < steps; i++) {
    const pos = (i / (steps - 1)) * segs;
    const idx = Math.min(segs - 1, Math.floor(pos));
    const localT = pos - idx;
    out.push(rgb(lerpRgb(stops[idx]!, stops[idx + 1]!, localT)));
  }
  return Object.freeze(out);
}

interface PresetRgbSpec {
  readonly unitTag: string;
  readonly unitName: string;
  readonly accent: Rgb;
  readonly secondary: Rgb;
  readonly flash: Rgb;
  readonly visorShell: Rgb;
}

function buildPalette(preset: UnitPreset, appearance: ThemeAppearance): EvaPalette {
  const isDark = appearance === "dark";

  const okRgb: Rgb = isDark ? [56, 232, 126] : [14, 138, 70];
  const warnRgb: Rgb = isDark ? [255, 214, 10] : [180, 118, 0];
  const dangerRgb: Rgb = isDark ? [255, 69, 58] : [204, 34, 28];
  const primaryRgb: Rgb = isDark ? [230, 237, 243] : [24, 30, 41];
  const mutedRgb: Rgb = isDark ? [139, 151, 168] : [86, 98, 117];
  const dimRgb: Rgb = isDark ? [92, 105, 124] : [134, 144, 161];
  const frameIdleRgb: Rgb = isDark ? [70, 84, 106] : [156, 166, 181];
  const awaitingRgb: Rgb = isDark ? [56, 189, 248] : [2, 132, 199];
  const berserkRgb: Rgb = isDark ? [255, 45, 85] : [196, 18, 56];

  let spec: PresetRgbSpec;
  switch (preset) {
    case "01":
      spec = {
        unitTag: "UNIT-01",
        unitName: "Eva-01 Test Type",
        accent: isDark ? [185, 131, 255] : [124, 58, 237],
        secondary: isDark ? [57, 255, 136] : [16, 150, 72],
        flash: isDark ? [236, 214, 255] : [88, 28, 135],
        visorShell: isDark ? [136, 114, 178] : [98, 74, 148],
      };
      break;
    case "02":
      spec = {
        unitTag: "UNIT-02",
        unitName: "Eva-02 Production",
        accent: isDark ? [255, 77, 58] : [212, 43, 28],
        secondary: isDark ? [255, 184, 0] : [191, 120, 0],
        flash: isDark ? [255, 222, 165] : [154, 52, 18],
        visorShell: isDark ? [178, 92, 84] : [148, 56, 48],
      };
      break;
    case "00":
      spec = {
        unitTag: "UNIT-00",
        unitName: "Eva-00 Proto Type",
        accent: isDark ? [56, 189, 248] : [2, 132, 199],
        secondary: isDark ? [226, 232, 240] : [30, 41, 59],
        flash: isDark ? [214, 246, 255] : [12, 74, 110],
        visorShell: isDark ? [116, 152, 182] : [68, 102, 134],
      };
      break;
    case "nerv":
    default:
      spec = {
        unitTag: "NERV-HQ",
        unitName: "NERV Command Amber",
        accent: isDark ? [255, 149, 0] : [204, 102, 0],
        secondary: isDark ? [56, 232, 126] : [14, 138, 70],
        flash: isDark ? [255, 234, 165] : [161, 74, 0],
        visorShell: isDark ? [158, 136, 110] : [124, 98, 68],
      };
      break;
  }

  const railBreath = buildRamp(
    [frameIdleRgb, lerpRgb(frameIdleRgb, spec.accent, 0.52)],
    8,
  );
  const energyTrail = buildRamp(
    [spec.flash, spec.accent, lerpRgb(frameIdleRgb, spec.accent, 0.35), frameIdleRgb],
    6,
  );
  const waveGradient = buildRamp(
    [spec.secondary, spec.accent, spec.secondary],
    8,
  );
  const lclGradient = buildRamp(
    [okRgb, isDark ? [132, 240, 88] : [70, 146, 40], warnRgb, dangerRgb],
    8,
  );
  const visorGlow = buildRamp(
    [lerpRgb(spec.visorShell, spec.accent, 0.45), spec.accent, spec.flash],
    4,
  );

  return Object.freeze({
    preset: preset === "01" || preset === "02" || preset === "00" ? preset : "nerv",
    appearance,
    unitTag: spec.unitTag,
    unitName: spec.unitName,

    primary: rgb(primaryRgb),
    secondary: rgb(spec.secondary),
    accent: rgb(spec.accent),
    ok: rgb(okRgb),
    warn: rgb(warnRgb),
    danger: rgb(dangerRgb),
    muted: rgb(mutedRgb),
    dim: rgb(dimRgb),

    frameIdle: rgb(frameIdleRgb),
    frameActive: rgb(spec.accent),
    frameFlash: rgb(spec.flash),
    frameWarn: rgb(warnRgb),
    frameDanger: rgb(dangerRgb),
    frameAwaiting: rgb(awaitingRgb),

    visor: rgb(spec.accent),
    sync: rgb(spec.secondary),
    berserk: rgb(berserkRgb),

    railBreath,
    energyTrail,
    waveGradient,
    lclGradient,
    visorShell: rgb(spec.visorShell),
    visorGlow,
    hazardBright: rgb(dangerRgb),
    hazardDim: rgb(lerpRgb(frameIdleRgb, warnRgb, 0.55)),
  });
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
 * Resolve effective motion fidelity tier.
 * Priority: PI_UI_ANIMATIONS env -> explicit user mode/pref -> SSH/CI/non-TTY disable -> "rich".
 */
export function resolveMotionMode(
  userMotion?: MotionMode,
  legacyAnim?: boolean,
): MotionMode {
  const override = process.env.PI_UI_ANIMATIONS?.toLowerCase();
  if (override === "0" || override === "false") return "off";
  if (override === "1" || override === "true") {
    return userMotion === "eco" ? "eco" : "rich";
  }

  if (userMotion === "off" || legacyAnim === false) return "off";

  if (process.env.SSH_CONNECTION || process.env.SSH_TTY) return "off";
  if (
    process.env.CI ||
    process.env.GITHUB_ACTIONS ||
    process.env.GITLAB_CI ||
    process.env.CIRCLECI ||
    process.env.BUILDKITE
  ) {
    return "off";
  }
  if (!process.stdin.isTTY) return "off";

  return userMotion ?? "rich";
}

export function shouldAnimate(userPref?: boolean): boolean {
  return resolveMotionMode(undefined, userPref) !== "off";
}
