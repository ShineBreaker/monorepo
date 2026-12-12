// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

/**
 * plugin-bridge.ts — Asynchronous resource discovery, recent sessions, and agenote probe.
 *
 * All filesystem and subprocess operations here are strictly non-blocking so
 * session_start completes synchronously in <5ms.
 */

import { spawn } from "node:child_process";
import { access, readdir, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { getAgentDir, SessionManager } from "@earendil-works/pi-coding-agent";
import { formatTimeAgo } from "../shared/format.ts";
import { expandEnvPath, type Settings } from "./settings.ts";

export interface ContextFileSummary {
  resolved: string;
  size: number;
  readable: boolean;
}

export interface LoadedCounts {
  contextFiles: ContextFileSummary[];
  tools: number;
  commands: number;
  skills: number;
  extensions: number;
  templates: number;
}

export interface RecentSessionInfo {
  name: string;
  age: string | null;
}

export type MetricStatus = "ok" | "warn" | "error";

export interface AgenoteMetric {
  name: string;
  value: string;
  threshold: string;
  direction: "lt" | "gt" | "le" | "ge";
  thresholdNum: number;
  status: MetricStatus;
}

export interface AgenoteCardStats {
  total: number;
  done: number;
  stable: number;
  stale: number;
  archived: number;
}

export interface AgenoteHealth {
  available: boolean;
  cards: AgenoteCardStats;
  metrics: AgenoteMetric[];
  feedback: { total: number; stale: number };
  projectCount: number;
  error?: string;
}

const EMPTY_AGENOTE: AgenoteHealth = {
  available: false,
  cards: { total: 0, done: 0, stable: 0, stale: 0, archived: 0 },
  metrics: [],
  feedback: { total: 0, stale: 0 },
  projectCount: 0,
};

async function fileExists(path: string): Promise<boolean> {
  try {
    await access(path);
    return true;
  } catch {
    return false;
  }
}

/** Async discovery of local extensions under <agentDir>/extensions. */
export async function discoverLocalExtensionsAsync(
  agentDir = getAgentDir(),
): Promise<number> {
  const dir = join(agentDir, "extensions");
  try {
    const entries = await readdir(dir);
    let count = 0;
    await Promise.all(
      entries.map(async (entry) => {
        if (entry.startsWith(".")) return;
        const full = join(dir, entry);
        try {
          const st = await stat(full);
          if (st.isFile() && (entry.endsWith(".ts") || entry.endsWith(".js"))) {
            count++;
            return;
          }
          if (st.isDirectory()) {
            const hasEntry =
              (await fileExists(join(full, "index.ts"))) ||
              (await fileExists(join(full, "index.js"))) ||
              (await fileExists(join(full, "package.json")));
            if (hasEntry) count++;
          }
        } catch {
          // ignore unreadable entry
        }
      }),
    );
    return count;
  } catch {
    return 0;
  }
}

/** Async discovery of prompt templates under <agentDir>/prompts & commands. */
export async function discoverLocalTemplatesAsync(
  agentDir = getAgentDir(),
): Promise<number> {
  const candidates = [join(agentDir, "prompts"), join(agentDir, "commands")];
  const seen = new Set<string>();
  await Promise.all(
    candidates.map(async (dir) => {
      try {
        const entries = await readdir(dir);
        for (const entry of entries) {
          if (entry.endsWith(".md")) {
            seen.add(entry.slice(0, -3));
          }
        }
      } catch {
        // skip missing dir
      }
    }),
  );
  return seen.size;
}

/** Async discovery of configured globalContext files. */
export async function discoverContextFilesAsync(
  settings: Settings,
): Promise<ContextFileSummary[]> {
  const config = settings.globalContext;
  if (!config) return [];

  const maxFiles = config.maxFiles ?? 8;
  const candidatePaths: string[] = [];

  if (config.contextDir) {
    const dirRaw = expandEnvPath(config.contextDir);
    const contextDir = resolve(
      dirRaw.startsWith("~") ? dirRaw.replace(/^~/, homedir()) : dirRaw,
    );

    if (config.files && config.files.length > 0) {
      for (const f of config.files) {
        candidatePaths.push(
          f.startsWith("/") || f.startsWith("~") || f.includes("$")
            ? expandEnvPath(f)
            : join(contextDir, f),
        );
      }
    } else {
      try {
        const entries = (await readdir(contextDir)).sort();
        for (const f of entries) {
          if (f.endsWith(".md")) {
            candidatePaths.push(join(contextDir, f));
          }
        }
      } catch {
        // skip unreadable contextDir
      }
    }
  }

  const primarySlice = candidatePaths.slice(0, maxFiles);
  if (config.extraFiles && config.extraFiles.length > 0) {
    const remaining = Math.max(0, maxFiles - primarySlice.length);
    for (const raw of config.extraFiles.slice(0, remaining)) {
      primarySlice.push(resolve(expandEnvPath(raw)));
    }
  }

  return Promise.all(
    primarySlice.map(async (filePath): Promise<ContextFileSummary> => {
      try {
        const st = await stat(filePath);
        if (st.isFile()) {
          return { resolved: filePath, size: st.size, readable: true };
        }
      } catch {
        // unreadable
      }
      return { resolved: filePath, size: 0, readable: false };
    }),
  );
}

/** List recent sessions for cwd via SessionManager.list (async). */
export async function collectRecentSessions(
  cwd: string,
  limit = 3,
): Promise<RecentSessionInfo[]> {
  try {
    const sessions = await SessionManager.list(cwd);
    const sorted = sessions
      .filter((s) => s.modified instanceof Date)
      .sort((a, b) => b.modified.getTime() - a.modified.getTime())
      .slice(0, limit);
    return sorted.map((s) => ({
      name: pickSessionName(s),
      age: formatTimeAgo(s.modified.getTime()),
    }));
  } catch {
    return [];
  }
}

function pickSessionName(s: {
  name?: string;
  firstMessage: string;
  id: string;
}): string {
  if (s.name && s.name.trim()) return s.name.trim();
  const firstLine = s.firstMessage.split("\n")[0]?.trim() ?? "";
  if (firstLine) {
    return firstLine.length > 40 ? `${firstLine.slice(0, 37)}...` : firstLine;
  }
  return s.id;
}

const KB_SCRIPT = join(homedir(), ".local", "bin", "agenote_cli.py");

/** Non-blocking stub kept only until legacy index.ts is replaced in Step 6. */
export function runAgenoteHealth(): AgenoteHealth {
  return EMPTY_AGENOTE;
}

export function discoverContextFiles(_settings: Settings): ContextFileSummary[] {
  return [];
}

export function discoverLocalExtensions(): number {
  return 0;
}

export function discoverLocalTemplates(): number {
  return 0;
}

/** Async agenote health check with bounded timeout and guaranteed cleanup. */
export async function runAgenoteHealthAsync(
  timeoutMs = 8000,
): Promise<AgenoteHealth> {
  if (!(await fileExists(KB_SCRIPT))) {
    return EMPTY_AGENOTE;
  }

  return new Promise((resolvePromise) => {
    let settled = false;
    const finish = (val: AgenoteHealth) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolvePromise(val);
    };

    const child = spawn("python3", [KB_SCRIPT, "health"], {
      stdio: ["ignore", "pipe", "ignore"],
    });

    const timer = setTimeout(() => {
      try {
        child.kill("SIGKILL");
      } catch {}
      finish(EMPTY_AGENOTE);
    }, timeoutMs);

    let stdout = "";
    child.stdout.on("data", (chunk) => {
      stdout += String(chunk);
    });
    child.on("error", () => finish(EMPTY_AGENOTE));
    child.on("close", (code) => {
      if (code !== 0) {
        finish(EMPTY_AGENOTE);
        return;
      }
      finish(parseAgenoteHealth(stdout));
    });
  });
}

function parseAgenoteHealth(raw: string): AgenoteHealth {
  const result: AgenoteHealth = {
    available: true,
    cards: { total: 0, done: 0, stable: 0, stale: 0, archived: 0 },
    metrics: [],
    feedback: { total: 0, stale: 0 },
    projectCount: 0,
  };

  for (const line of raw.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed) continue;

    if (trimmed.startsWith("总卡片:")) {
      for (const card of trimmed.split("|").map((s) => s.trim())) {
        const m = card.match(/^(.+?):\s*(\d+)/);
        if (!m) continue;
        const key = m[1]!.trim();
        const val = Number(m[2]);
        if (key === "总卡片") result.cards.total = val;
        else if (key === "done") result.cards.done = val;
        else if (key === "stable") result.cards.stable = val;
        else if (key === "stale") result.cards.stale = val;
        else if (key === "archived") result.cards.archived = val;
      }
      continue;
    }

    const metricMatch = trimmed.match(
      /^(.+?):\s*(.+?)\s*\[阈值\s*(.+?)\]\s*([\u2705\u26A0\u274C]\uFE0F?)$/,
    );
    if (metricMatch) {
      const name = metricMatch[1]!.trim();
      const value = metricMatch[2]!.trim();
      const threshold = metricMatch[3]!.trim();
      const icon = metricMatch[4]!.replace(/\uFE0F$/, "");

      const directionMatch = threshold.match(/^([<>≤≥]=?)\s*(.+)$/);
      let direction: AgenoteMetric["direction"] = "lt";
      let thresholdNum = 0;
      if (directionMatch) {
        const op = directionMatch[1];
        thresholdNum = Number(directionMatch[2]!.replace("%", ""));
        if (op === "≥") direction = "ge";
      }

      let status: MetricStatus = "ok";
      if (icon === "\u26A0") status = "warn";
      else if (icon === "\u274C") status = "error";

      result.metrics.push({
        name,
        value,
        threshold,
        direction,
        thresholdNum,
        status,
      });
      continue;
    }

    const feedbackMatch = trimmed.match(
      /^feedback:\s*(\d+)\s*\(stale:\s*(\d+)\)/,
    );
    if (feedbackMatch) {
      result.feedback = {
        total: Number(feedbackMatch[1]),
        stale: Number(feedbackMatch[2]),
      };
      continue;
    }

    const projectMatch = trimmed.match(/^project:\s*(\d+)/);
    if (projectMatch) {
      result.projectCount = Number(projectMatch[1]);
    }
  }

  return result;
}

/** Collect loaded tools/commands/skills counts from pi ExtensionAPI. */
export function collectLoaded(
  pi: ExtensionAPI,
): Pick<LoadedCounts, "tools" | "commands" | "skills"> {
  const tools = pi.getAllTools();
  const commands = pi.getCommands();
  const skills = commands.filter((c) => c.source === "skill").length;

  return {
    tools: tools.length,
    commands: commands.length,
    skills,
  };
}
