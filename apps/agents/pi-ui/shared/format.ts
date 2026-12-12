// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * format.ts — Pure formatting & O(1) terminal width utilities.
 */

import { truncateToWidth, visibleWidth } from "@earendil-works/pi-tui";

/** Format milliseconds into compact duration: "1h2m" / "3m4s" / "45s". */
export function fmtDuration(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(s / 60);
  const h = Math.floor(m / 60);
  if (h > 0) return `${h}h${m % 60}m`;
  if (m > 0) return `${m}m${s % 60}s`;
  return `${s}s`;
}

/** Format byte size into human-readable string. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** Strip common redundant vendor prefix for compact display. */
export function shortModel(name: string): string {
  return name.startsWith("Claude ") ? name.slice(7) : name;
}

/** Format token counts: "850" / "1.2k" / "45k" / "1.3M". */
export function fmtTokens(n: number): string {
  if (n < 1000) return String(n);
  if (n < 10000) return `${(n / 1000).toFixed(1)}k`;
  if (n < 1000000) return `${Math.round(n / 1000)}k`;
  return `${(n / 1000000).toFixed(1)}M`;
}

/** Shorten filesystem path to last 2 segments with ~ for HOME. */
export function shortPath(cwd: string, home = process.env.HOME ?? ""): string {
  let pathStr = cwd || ".";
  if (home && pathStr.startsWith(home)) {
    const rest = pathStr.slice(home.length);
    pathStr = rest === "" || rest.startsWith("/") ? `~${rest}` : pathStr;
  }
  const segs = pathStr.split("/").filter(Boolean);
  if (pathStr.startsWith("~/")) {
    return segs.length > 2 ? `~/${segs.slice(-2).join("/")}` : pathStr;
  }
  return segs.length > 2 ? segs.slice(-2).join("/") : pathStr;
}

const SUB_BLOCKS = [
  "",
  "\u258F",
  "\u258E",
  "\u258D",
  "\u258C",
  "\u258B",
  "\u258A",
  "\u2589",
] as const;

/** High-precision 1/8 sub-block progress bar (plain text; caller colors segments). */
export function makeFineBar(pct: number, cells = 8): string {
  const clamped = Math.max(0, Math.min(100, pct));
  const totalEighths = Math.round((clamped / 100) * cells * 8);
  const fullCells = Math.floor(totalEighths / 8);
  const remainder = totalEighths % 8;
  const emptyCells = Math.max(0, cells - fullCells - (remainder > 0 ? 1 : 0));
  return (
    "\u2588".repeat(fullCells) +
    (remainder > 0 ? SUB_BLOCKS[remainder]! : "") +
    "\u2591".repeat(emptyCells)
  );
}

/** Sharp industrial signal bar (`█` / `░`) for compact meters. */
export function makeSignalBar(pct: number, cells = 10): string {
  const clamped = Math.max(0, Math.min(100, pct));
  const filled = Math.round((clamped / 100) * cells);
  return "\u2588".repeat(filled) + "\u2591".repeat(cells - filled);
}

/** Compact mini bar (`▓` / `▒`). */
export function makeMiniBar(pct: number, cells = 10): string {
  const clamped = Math.max(0, Math.min(100, pct));
  const filled = Math.round((clamped / 100) * cells);
  return "\u2593".repeat(filled) + "\u2592".repeat(cells - filled);
}

/** Combine optional icon + text cleanly. */
export function iconText(icon: string, text: string): string {
  if (!text) return "";
  if (!icon) return text;
  return `${icon} ${text}`;
}

/** Convert epoch ms to relative age string. */
export function formatTimeAgo(ms: number, nowMs = Date.now()): string {
  const seconds = Math.max(0, Math.floor((nowMs - ms) / 1000));
  if (seconds < 60) return "just now";
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days}d ago`;
  if (days < 30) return `${Math.floor(days / 7)}w ago`;
  return `${Math.floor(days / 30)}mo ago`;
}

/**
 * O(1) horizontal border builder: fits `open + left + fill + right + close`
 * strictly within `width` without iterative character-by-character truncation.
 */
export function fitAngularBorder(
  left: string,
  right: string,
  width: number,
  borderC: (s: string) => string,
  openChar: string,
  closeChar: string,
  fillChar = "━",
): string {
  if (width <= 0) return "";
  if (width === 1) return truncateToWidth(borderC(openChar), 1, "");
  if (width === 2) return borderC(`${openChar}${closeChar}`);

  const innerBudget = width - 2; // space between openChar and closeChar
  const minGap = innerBudget >= 3 ? 1 : 0;

  let L = left;
  let R = right;
  let lw = visibleWidth(L);
  let rw = visibleWidth(R);

  if (lw + rw + minGap > innerBudget) {
    const targetR = Math.max(0, innerBudget - minGap - lw);
    if (rw > targetR) {
      R = targetR === 0 ? "" : truncateToWidth(R, targetR, "");
      rw = R === "" ? 0 : visibleWidth(R);
    }
  }

  if (lw + rw + minGap > innerBudget) {
    const targetL = Math.max(0, innerBudget - rw - minGap);
    if (lw > targetL) {
      L = targetL === 0 ? "" : truncateToWidth(L, targetL, "");
      lw = L === "" ? 0 : visibleWidth(L);
    }
  }

  const gap = Math.max(0, innerBudget - lw - rw);
  return `${borderC(openChar)}${L}${gap > 0 ? borderC(fillChar.repeat(gap)) : ""}${R}${borderC(closeChar)}`;
}

/** Pad or truncate a styled line to an exact visible width. */
export function fitExactWidth(text: string, width: number): string {
  if (width <= 0) return "";
  const vis = visibleWidth(text);
  if (vis > width) return truncateToWidth(text, width, "");
  if (vis < width) return text + " ".repeat(width - vis);
  return text;
}

// Temporary v2 compatibility caches removed in Step 6 with status-bar.ts.
export function createTtlCache<T>(ttlMs: number): { get: (fetch: () => T) => T } {
  let value: T | undefined;
  let fetchedAt = 0;
  let hasValue = false;
  return {
    get(fetch: () => T): T {
      const now = Date.now();
      if (hasValue && now - fetchedAt < ttlMs) return value as T;
      value = fetch();
      fetchedAt = now;
      hasValue = true;
      return value;
    },
  };
}

export function createKeyedTtlCache<T>(ttlMs: number): {
  get: (key: string, fetch: () => T) => T;
} {
  const map = new Map<string, { value: T; fetchedAt: number }>();
  return {
    get(key: string, fetch: () => T): T {
      const now = Date.now();
      const hit = map.get(key);
      if (hit && now - hit.fetchedAt < ttlMs) return hit.value;
      const value = fetch();
      map.set(key, { value, fetchedAt: now });
      return value;
    },
  };
}
