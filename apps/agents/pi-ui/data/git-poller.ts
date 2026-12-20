// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

/**
 * git-poller.ts — Asynchronous single-command git porcelain-v2 status poller.
 *
 * Zero execSync calls, zero shell spawning, in-flight deduplication,
 * adaptive cadence (4s active/dirty, 8s clean idle), and clean disposal.
 */

import { execFile } from "node:child_process";
import type { GitStatus } from "../shared/types.ts";

export const EMPTY_GIT_STATUS: GitStatus = Object.freeze({
  branch: null,
  dirty: 0,
  staged: 0,
  ahead: 0,
  behind: 0,
});

/** Parse `git status --porcelain=v2 --branch` output in a single pass. */
export function parsePorcelainV2(stdout: string): GitStatus {
  let branch: string | null = null;
  let headOid = "";
  let ahead = 0;
  let behind = 0;
  let dirty = 0;
  let staged = 0;

  let start = 0;
  const len = stdout.length;
  while (start < len) {
    let end = stdout.indexOf("\n", start);
    if (end === -1) end = len;
    const rawLine = stdout.slice(start, end);
    const line = rawLine.endsWith("\r") ? rawLine.slice(0, -1) : rawLine;
    start = end + 1;

    if (!line) continue;

    if (line.startsWith("# ")) {
      if (line.startsWith("# branch.head ")) {
        const head = line.slice(14).trim();
        if (head && head !== "(detached)") {
          branch = head;
        }
      } else if (line.startsWith("# branch.oid ")) {
        const oid = line.slice(13).trim();
        if (oid && oid !== "(initial)") {
          headOid = oid.slice(0, 7);
        }
      } else if (line.startsWith("# branch.ab ")) {
        const rest = line.slice(12).trim();
        const spaceIdx = rest.indexOf(" ");
        if (spaceIdx > 0) {
          ahead = Math.abs(parseInt(rest.slice(0, spaceIdx), 10) || 0);
          behind = Math.abs(parseInt(rest.slice(spaceIdx + 1), 10) || 0);
        }
      }
      continue;
    }

    const prefix = line[0];
    if (prefix === "1" || prefix === "2") {
      // Format: `1 XY ...` or `2 XY ...`
      const x = line[2] ?? ".";
      const y = line[3] ?? ".";
      if (x !== ".") staged++;
      if (x !== "." || y !== ".") dirty++;
    } else if (prefix === "u") {
      dirty++;
    } else if (prefix === "?") {
      dirty++;
    }
  }

  if (branch === null && headOid) {
    branch = `@${headOid}`;
  }

  return { branch, dirty, staged, ahead, behind };
}

function sameGitStatus(a: GitStatus, b: GitStatus): boolean {
  return (
    a.branch === b.branch &&
    a.dirty === b.dirty &&
    a.staged === b.staged &&
    a.ahead === b.ahead &&
    a.behind === b.behind
  );
}

export class GitStatusPoller {
  private disposed = false;
  private inFlight = false;
  private isRepo = true;
  private active = false;
  private cached: GitStatus = EMPTY_GIT_STATUS;
  private pollTimer: ReturnType<typeof setTimeout> | null = null;
  private soonTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly cwd: string,
    private readonly onUpdate: (status: GitStatus) => void,
    private readonly idleIntervalMs = 8000,
    private readonly activeIntervalMs = 4000,
  ) {}

  read(): GitStatus {
    return this.cached;
  }

  start(): void {
    if (this.disposed) return;
    this.pollNow();
  }

  setActive(active: boolean): void {
    if (this.disposed || this.active === active) return;
    this.active = active;
    if (active && this.isRepo) {
      this.scheduleNext();
    }
  }

  notifyBranchHint(branch: string | null): void {
    if (this.disposed) return;
    if (branch !== null) {
      this.isRepo = true;
    }
    if (branch !== this.cached.branch) {
      this.cached = { ...this.cached, branch };
      this.onUpdate(this.cached);
    }
    if (this.isRepo) {
      this.triggerSoon(150);
    }
  }

  triggerSoon(delayMs = 700): void {
    if (this.disposed) return;
    if (this.soonTimer) {
      clearTimeout(this.soonTimer);
    }
    this.soonTimer = setTimeout(() => {
      this.soonTimer = null;
      if (!this.disposed) {
        this.isRepo = true;
        this.pollNow();
      }
    }, delayMs);
  }

  pollNow(): void {
    if (this.disposed || this.inFlight) return;
    this.clearPollTimer();
    this.inFlight = true;

    execFile(
      "git",
      ["status", "--porcelain=v2", "--branch"],
      {
        cwd: this.cwd,
        encoding: "utf8",
        timeout: 1500,
        maxBuffer: 512 * 1024,
      },
      (err, stdout, stderr) => {
        this.inFlight = false;
        if (this.disposed) return;

        if (err) {
          const msg = (stderr || err.message || "").toLowerCase();
          if (msg.includes("not a git repository")) {
            this.isRepo = false;
            if (!sameGitStatus(this.cached, EMPTY_GIT_STATUS)) {
              this.cached = EMPTY_GIT_STATUS;
              this.onUpdate(this.cached);
            }
            return;
          }
          // Transient error/timeout: keep last known state and retry on normal cadence
          this.scheduleNext();
          return;
        }

        this.isRepo = true;
        const next = parsePorcelainV2(stdout);
        if (!sameGitStatus(this.cached, next)) {
          this.cached = next;
          this.onUpdate(next);
        }
        this.scheduleNext();
      },
    );
  }

  stop(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.clearPollTimer();
    if (this.soonTimer) {
      clearTimeout(this.soonTimer);
      this.soonTimer = null;
    }
  }

  private scheduleNext(): void {
    if (this.disposed || !this.isRepo) return;
    this.clearPollTimer();
    const delay =
      this.active || this.cached.dirty > 0
        ? this.activeIntervalMs
        : this.idleIntervalMs;
    this.pollTimer = setTimeout(() => {
      this.pollTimer = null;
      this.pollNow();
    }, delay);
  }

  private clearPollTimer(): void {
    if (this.pollTimer) {
      clearTimeout(this.pollTimer);
      this.pollTimer = null;
    }
  }
}
