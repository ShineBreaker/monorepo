// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * status-bar.ts — git 状态后台轮询器 + （可选）独立 status bar widget。
 *
 * v2 架构变化：
 *   - 原本 status bar 是 aboveEditor 的独立 widget，每帧同步 fork git。
 *   - 现在 status 信息**融入 editor 上边框**（见 editor.ts），省一行屏幕空间。
 *   - 本文件保留为 **GitStatusPoller**：后台 5s 轮询 git dirty/ahead-behind，
 *     editor.ts 通过回调读取缓存值，**render 零阻塞、零 fork**。
 *   - 同时保留 createStatusBarWidget（aboveEditor）作为兼容回退，
 *     万一 editor 定制被禁用（如 setEditorComponent 冲突），仍可用独立 widget。
 *
 * 性能改进：
 *   - git 查询从 execSync（阻塞 render）改为 spawn（后台轮询）
 *   - 三个查询合并到一次 poll，共享 TTL
 */

import { homedir } from "node:os";
import { basename, join } from "node:path";
import { existsSync } from "node:fs";
import { execSync } from "node:child_process";
import type { Theme } from "@earendil-works/pi-coding-agent";
import type { Component } from "@earendil-works/pi-tui";
import { truncateToWidth, visibleWidth } from "@earendil-works/pi-tui";
import {
  createKeyedTtlCache,
  createTtlCache,
  iconText,
} from "../shared/format.ts";
import type { FooterState } from "../shared/types.ts";
import { BAR_ICONS as IC, LANG_PROBES } from "../shared/icons.ts";

// FooterState re-export：历史调用方仍可从本模块导入
export type { FooterState };

// ═══════════════════════════════════════════════════════════════════════════
// GitStatusPoller — 后台轮询 git 状态，render 零阻塞
// ═══════════════════════════════════════════════════════════════════════════

export interface GitStatus {
  dirty: number;
  aheadBehind: string; // 如 "↑1 ↓2"，空串表示无差异或无 upstream
}

/**
 * 后台轮询 git 状态。
 *
 * 用法：
 *   const poller = new GitStatusPoller(() => requestRender);
 *   poller.start();                   // session_start 时
 *   poller.stop();                    // session_shutdown 时
 *   const status = poller.read();     // render 时读缓存（同步，零 fork）
 *
 * 轮询周期 5s（git 状态秒级变化足够），用 execSync 在 setTimeout 内跑
 * （不阻塞 render 主路径，因为是在 tick 回调里）。
 */
export class GitStatusPoller {
  private timer: ReturnType<typeof setInterval> | null = null;
  private cached: GitStatus = { dirty: 0, aheadBehind: "" };
  private hasBranch = false;

  constructor(private readonly requestRender: () => void) {}

  /** 标记当前是否在 git 分支（影响是否轮询）。无分支时轮询空跑。 */
  setHasBranch(v: boolean): void {
    this.hasBranch = v;
  }

  start(intervalMs = 5000): void {
    if (this.timer) return;
    // 立即跑一次
    this.poll();
    this.timer = setInterval(() => this.poll(), intervalMs);
  }

  stop(): void {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  /** 同步读取最新缓存（render 调用，零 fork） */
  read(): GitStatus {
    return this.cached;
  }

  private poll(): void {
    if (!this.hasBranch) {
      this.cached = { dirty: 0, aheadBehind: "" };
      return;
    }
    let dirty = 0;
    let aheadBehind = "";
    try {
      const out = execSync("git status --porcelain 2>/dev/null", {
        encoding: "utf-8",
        timeout: 1000,
      });
      dirty = out.trim() ? out.trim().split("\n").length : 0;
    } catch {
      dirty = 0;
    }
    try {
      const out = execSync(
        "git rev-list --count --left-right @{u}...HEAD 2>/dev/null",
        { encoding: "utf-8", timeout: 1000 },
      ).trim();
      const [behind, ahead] = out.split(/\s+/).map((n) => parseInt(n, 10) || 0);
      let text = "";
      if (ahead > 0) text += `\u2191${ahead}`;
      if (behind > 0) text += (text ? " " : "") + `\u2193${behind}`;
      aheadBehind = text;
    } catch {
      aheadBehind = "";
    }
    const prev = this.cached;
    this.cached = { dirty, aheadBehind };
    // 只在值变化时触发重绘，避免无谓 requestRender
    if (prev.dirty !== dirty || prev.aheadBehind !== aheadBehind) {
      this.requestRender();
    }
  }
}

// ═══════════════════════════════════════════════════════════════════════════
// 独立 status bar widget（兼容回退，默认不启用）
// ═══════════════════════════════════════════════════════════════════════════

export type WidthTier = "wide" | "medium" | "narrow" | "compact";

export function getTier(width: number): WidthTier {
  if (width >= 120) return "wide";
  if (width >= 100) return "medium";
  if (width >= 80) return "narrow";
  return "compact";
}

// 保留原 TTL 缓存（独立 widget 回退路径用）
const dirtyCache = createTtlCache<number>(5000);
function getGitDirtyCount(): number {
  return dirtyCache.get(() => {
    try {
      const out = execSync("git status --porcelain 2>/dev/null", {
        encoding: "utf-8",
        timeout: 1000,
      });
      return out.trim() ? out.trim().split("\n").length : 0;
    } catch {
      return 0;
    }
  });
}

function segPath(state: FooterState, theme: Theme): string {
  const pwd = basename(state.cwd || homedir()) || "?";
  return theme.fg("accent", iconText(IC.folder, pwd));
}

function segGit(state: FooterState, theme: Theme): string {
  if (!state.gitBranch) return "";
  const dirty = getGitDirtyCount();
  const dirtyMark = dirty > 0 ? ` ${theme.fg("warning", `●${dirty}`)}` : "";
  return theme.fg("accent", iconText(IC.branch, state.gitBranch)) + dirtyMark;
}

const aheadBehindCache = createTtlCache<string>(5000);
function getAheadBehind(): string {
  return aheadBehindCache.get(() => {
    try {
      const out = execSync(
        "git rev-list --count --left-right @{u}...HEAD 2>/dev/null",
        { encoding: "utf-8", timeout: 1000 },
      ).trim();
      const [behind, ahead] = out.split(/\s+/).map((n) => parseInt(n, 10) || 0);
      let text = "";
      if (ahead > 0) text += `\u2191${ahead}`;
      if (behind > 0) text += (text ? " " : "") + `\u2193${behind}`;
      return text;
    } catch {
      return "";
    }
  });
}
function segAheadBehind(state: FooterState, theme: Theme): string {
  if (!state.gitBranch) return "";
  const text = getAheadBehind();
  if (!text) return "";
  return theme.fg("muted", text);
}

const hashCache = createTtlCache<string>(8000);
function getHeadHash(): string {
  return hashCache.get(() => {
    try {
      return execSync("git rev-parse --short HEAD 2>/dev/null", {
        encoding: "utf-8",
        timeout: 1000,
      }).trim();
    } catch {
      return "";
    }
  });
}
function segHash(state: FooterState, theme: Theme): string {
  if (!state.gitBranch) return "";
  const h = getHeadHash();
  if (!h) return "";
  return theme.fg("muted", `${IC.commit}${h}`);
}

const langCache = createKeyedTtlCache<string>(3_600_000);
function detectProjectLang(cwd: string): string {
  return langCache.get(cwd, () => {
    for (const [file, icon, label] of LANG_PROBES) {
      if (existsSync(join(cwd, file))) {
        return `${icon} ${label}`;
      }
    }
    return "";
  });
}
function segLanguage(state: FooterState, theme: Theme): string {
  const text = detectProjectLang(state.cwd || process.cwd());
  if (!text) return "";
  return theme.fg("dim", text);
}

function segTime(_state: FooterState, theme: Theme): string {
  const now = new Date();
  const h = now.getHours().toString().padStart(2, "0");
  const m = now.getMinutes().toString().padStart(2, "0");
  const s = now.getSeconds().toString().padStart(2, "0");
  return theme.fg("dim", iconText(IC.clock, `${h}:${m}:${s}`));
}

interface SegSpec {
  id: string;
  render: () => string;
}

function buildSegments(state: FooterState, theme: Theme, tier: WidthTier): SegSpec[] {
  const all: SegSpec[] = [];
  all.push({ id: "path", render: () => segPath(state, theme) });
  if (tier !== "compact" && state.gitBranch) {
    all.push({ id: "git", render: () => segGit(state, theme) });
    if (tier !== "narrow") {
      const ab = segAheadBehind(state, theme);
      if (ab) all.push({ id: "aheadBehind", render: () => ab });
    }
    if (tier === "wide") {
      const h = segHash(state, theme);
      if (h) all.push({ id: "hash", render: () => h });
    }
  }
  if (tier === "wide" || tier === "medium") {
    const l = segLanguage(state, theme);
    if (l) all.push({ id: "lang", render: () => l });
  }
  if (tier === "wide" || tier === "medium") {
    all.push({ id: "time", render: () => segTime(state, theme) });
  }
  return all;
}

function assembleLine(segs: SegSpec[], sep: string, maxWidth: number): string {
  if (segs.length === 0) return "";
  const order = ["path", "git", "aheadBehind", "hash", "lang", "time"];
  const ordered = order
    .map((id) => segs.find((s) => s.id === id))
    .filter((s): s is SegSpec => !!s);
  let parts = ordered.map((s) => s.render());
  const sepVw = visibleWidth(sep);
  for (let dropCount = 0; dropCount < ordered.length; dropCount++) {
    const toDrop = ordered[ordered.length - 1 - dropCount];
    if (!toDrop) break;
    const totalVw =
      parts.reduce((sum, p) => sum + visibleWidth(p), 0) +
      (parts.length - 1) * sepVw;
    if (totalVw <= maxWidth) break;
    const idx = ordered.indexOf(toDrop);
    if (idx >= 0) parts.splice(idx, 1);
  }
  return parts.join(sep);
}

export function createStatusBarWidget(
  getState: () => FooterState,
  getGitBranch: () => string | null,
): (_tui: unknown, theme: Theme) => Component {
  return (_tui, theme) => {
    const tui = _tui as { requestRender: () => void } | null;
    const interval = setInterval(() => tui?.requestRender?.(), 1000);
    let lastTier: WidthTier = "wide";
    let lastWidth = -1;
    let cached: string[] = [];
    return {
      dispose(): void {
        clearInterval(interval);
      },
      invalidate(): void {},
      render(width: number): string[] {
        const state: FooterState = { ...getState(), gitBranch: getGitBranch() };
        const tier = getTier(width);
        const segs = buildSegments(state, theme, tier);
        let line = assembleLine(segs, theme.fg("muted", IC.sep), width);
        if (visibleWidth(line) > width) line = truncateToWidth(line, width, "");
        const vw = visibleWidth(line);
        const padded = vw < width ? line + " ".repeat(width - vw) : line;
        if (tier !== lastTier || width !== lastWidth || cached[0] !== padded) {
          lastTier = tier;
          lastWidth = width;
          cached = [padded];
        }
        return cached;
      },
    };
  };
}

/** 空 footer 工厂（隐藏内置 footer） */
export function createEmptyFooter(
  onCreated?: (fd: unknown) => void,
): (tui: unknown, theme: Theme, footerData: unknown) => Component {
  return (_tui, _theme, footerData) => {
    onCreated?.(footerData);
    return {
      dispose(): void {},
      invalidate(): void {},
      render(): string[] {
        return [];
      },
    };
  };
}
