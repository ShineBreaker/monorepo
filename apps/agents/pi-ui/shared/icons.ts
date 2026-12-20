// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * icons.ts — Single source of truth for Nerd Font & tactical ASCII icons.
 *
 * Icons carry no trailing space; callers join with a single space.
 */

import { NERD_FONTS } from "./nerd-font.ts";

export const EVA_ICONS = {
  unit: NERD_FONTS ? "󰚩" : "",
  core: NERD_FONTS ? "" : "CORE",
  provider: NERD_FONTS ? "󰅟" : "SYS",
  drive: NERD_FONTS ? "" : "DRV",
  lcl: NERD_FONTS ? "󰭹" : "LCL",
  sync: NERD_FONTS ? "󱐋" : "SYN",
  clock: NERD_FONTS ? "" : "T+",
  folder: NERD_FONTS ? "" : "DIR",
  branch: NERD_FONTS ? "" : "GIT",
  tool: NERD_FONTS ? "" : "OPS",
  ctxFile: NERD_FONTS ? "" : "CTX",
  skill: NERD_FONTS ? "" : "SKL",
  ext: NERD_FONTS ? "" : "EXT",
  template: NERD_FONTS ? "" : "TPL",
  agenote: NERD_FONTS ? "󰎚" : "KB",
  ok: NERD_FONTS ? "" : "OK",
  warn: NERD_FONTS ? "" : "!",
  error: NERD_FONTS ? "󰅚" : "X",
  sep: " // ",
} as const;
