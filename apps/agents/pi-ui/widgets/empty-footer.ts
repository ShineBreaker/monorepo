// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * empty-footer.ts — Suppresses pi's built-in footer while subscribing to branch updates.
 */

import type { ReadonlyFooterDataProvider, Theme } from "@earendil-works/pi-coding-agent";
import type { Component, TUI } from "@earendil-works/pi-tui";

const EMPTY_LINES: readonly string[] = Object.freeze([]);

export function createEmptyFooter(
  onBranchChange: (branch: string | null) => void,
): (
  tui: TUI,
  theme: Theme,
  footerData: ReadonlyFooterDataProvider,
) => Component & { dispose?: () => void } {
  return (_tui, _theme, footerData) => {
    onBranchChange(footerData.getGitBranch());
    const unsub = footerData.onBranchChange(() => {
      onBranchChange(footerData.getGitBranch());
    });
    return {
      dispose(): void {
        unsub();
      },
      invalidate(): void {},
      render(): readonly string[] {
        return EMPTY_LINES;
      },
    };
  };
}
