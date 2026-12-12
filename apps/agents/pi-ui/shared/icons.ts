// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * icons.ts — Single source of truth for Nerd Font & tactical ASCII icons.
 */

import { NERD_FONTS } from "./nerd-font.ts";

export const EVA_ICONS = {
  unit: NERD_FONTS ? "󰚩 " : "",
  core: NERD_FONTS ? " " : "CORE",
  provider: NERD_FONTS ? "󰅟 " : "SYS",
  drive: NERD_FONTS ? " " : "DRV",
  lcl: NERD_FONTS ? "󰭹 " : "LCL",
  sync: NERD_FONTS ? "󱐋 " : "SYN",
  clock: NERD_FONTS ? " " : "T+",
  folder: NERD_FONTS ? " " : "DIR",
  branch: NERD_FONTS ? " " : "GIT",
  tool: NERD_FONTS ? " " : "OPS",
  ctxFile: NERD_FONTS ? " " : "CTX",
  skill: NERD_FONTS ? " " : "SKL",
  ext: NERD_FONTS ? " " : "EXT",
  template: NERD_FONTS ? " " : "TPL",
  agenote: NERD_FONTS ? "󰎚 " : "KB",
  ok: NERD_FONTS ? " " : "OK",
  warn: NERD_FONTS ? " " : "!",
  error: NERD_FONTS ? "󰅚 " : "X",
  sep: " // ",
} as const;

// Legacy icon tables retained until old v2 widgets are removed in Step 6.
export const WELCOME_ICONS = {
  tips: NERD_FONTS ? " " : "",
  loaded: NERD_FONTS ? " " : "",
  recent: NERD_FONTS ? " " : "",
  agenote: EVA_ICONS.agenote,
  ctxFile: EVA_ICONS.ctxFile,
  tool: EVA_ICONS.tool,
  skill: EVA_ICONS.skill,
  ext: EVA_ICONS.ext,
  template: EVA_ICONS.template,
  dot: NERD_FONTS ? " " : "*",
  cards: NERD_FONTS ? "󰃀 " : "#",
  metric: NERD_FONTS ? " " : "m",
  feedback: NERD_FONTS ? " " : "fb",
} as const;

export const STATUS_ICONS = {
  ok: EVA_ICONS.ok,
  warn: EVA_ICONS.warn,
  error: EVA_ICONS.error,
} as const;

export const WEATHER_ICONS = {
  sunny: NERD_FONTS ? " " : "",
  lateNight: NERD_FONTS ? "󰖔 " : "",
  afternoon: NERD_FONTS ? " " : "",
  evening: NERD_FONTS ? "󰖚 " : "",
  night: NERD_FONTS ? "󰼱 " : "",
} as const;

export const PET_ICONS = {
  model: EVA_ICONS.core,
  provider: EVA_ICONS.provider,
  think: EVA_ICONS.drive,
  ctx: EVA_ICONS.lcl,
  clock: EVA_ICONS.clock,
} as const;

export const BAR_ICONS = {
  folder: EVA_ICONS.folder,
  branch: EVA_ICONS.branch,
  commit: NERD_FONTS ? " " : "@",
  clock: EVA_ICONS.clock,
  sep: " · ",
  ahead: "↑",
  behind: "↓",
} as const;

export const LANG_PROBES: ReadonlyArray<readonly [string, string, string]> = [
  ["package.json", NERD_FONTS ? " " : "node", "Node"],
  ["Cargo.toml", NERD_FONTS ? " " : "rs", "Rust"],
  ["pyproject.toml", NERD_FONTS ? " " : "py", "Python"],
  ["go.mod", NERD_FONTS ? " " : "go", "Go"],
  ["flake.nix", NERD_FONTS ? "󱄅 " : "nix", "Nix"],
  ["channel.scm", NERD_FONTS ? " " : "guix", "Guix"],
  ["manifest.scm", NERD_FONTS ? " " : "guix", "Guix"],
];
