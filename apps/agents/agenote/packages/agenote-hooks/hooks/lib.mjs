// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// agenote-hooks 共享库 — `agenote inject` 的薄协议适配层（claude / codex / zcode 三宿主共用）
//
// 注入策略（指纹缓存、recall 门槛、单会话累计预算、状态文件、会话重置）全部在
// CLI 的 `agenote inject` 内（ADR 0005：三件套曾有四份语言副本，现在只有一份）。
// 本文件只负责：把宿主事件转成 CLI 参数、解析 JSON、返回正文。
//
// 宿主名来自环境变量 AGENOTE_HOST（由各宿主的 hooks.json 在 command 里设置：
// `AGENOTE_HOST=claude node "${CLAUDE_PLUGIN_ROOT}/hooks/xxx.mjs"`）。它是
// ①CLI `--host` 的值（决定预算与语义开关）②AGENOTE_AGENT 归因前缀的值。
// 三宿主的 hooks.json 只有变量名不同（CLAUDE_PLUGIN_ROOT / ZCODE_PLUGIN_ROOT），
// 脚本本体完全共用。
//
// 手动冒烟：
//   AGENOTE_HOST=claude node -e 'import("./lib.mjs").then(m => console.log(m.recallTurn("t", process.cwd(), "查询文本足够长")))'

import { spawnSync } from "node:child_process";

/** 当前宿主名：hooks.json 设的 AGENOTE_HOST；缺省 generic（预算/开关走 CLI 的 generic 档）。 */
export const HOST = (process.env.AGENOTE_HOST || "generic").toLowerCase();

/** 单次预算（字符），按宿主取 spec/injection.toml 的档位。
 *  claude 8000/4000；codex 2800/2800（CJK token 折算保守值）；zcode 8000/4000。 */
const BUDGETS = {};
// ─── BEGIN GENERATED: hosts.claude.budgets ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
BUDGETS.claude = { brief: Number(process.env.AGENOTE_INJECTION_BRIEF_BUDGET || 8000), recall: Number(process.env.AGENOTE_INJECTION_RECALL_BUDGET || 4000) };
// ─── END GENERATED: hosts.claude.budgets ───
// ─── BEGIN GENERATED: hosts.codex.budgets ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
BUDGETS.codex = { brief: Number(process.env.AGENOTE_INJECTION_BRIEF_BUDGET || 2800), recall: Number(process.env.AGENOTE_INJECTION_RECALL_BUDGET || 2800) };
// ─── END GENERATED: hosts.codex.budgets ───
// ─── BEGIN GENERATED: hosts.zcode.budgets ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
BUDGETS.zcode = { brief: Number(process.env.AGENOTE_INJECTION_BRIEF_BUDGET || 8000), recall: Number(process.env.AGENOTE_INJECTION_RECALL_BUDGET || 4000) };
// ─── END GENERATED: hosts.zcode.budgets ───
// ─── BEGIN GENERATED: hosts.hooks.cli_timeout ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
const CLI_TIMEOUT_MS = 6000;
// ─── END GENERATED: hosts.hooks.cli_timeout ───
const FALLBACK_BUDGETS = { brief: 8000, recall: 4000 };

export function budgetsFor(host) {
  return BUDGETS[host] || FALLBACK_BUDGETS;
}

/**
 * 调 `agenote inject` 取正文；CLI 缺失/失败/非 inject 态一律空串。
 * cwd 传给 CLI 进程（session 模式的 P 类项目匹配与 query 伪词都靠它）。
 */
function injectContent(host, event, sessionId, prompt = "", cwd = "") {
  const budget = budgetsFor(host);
  const args = [
    "inject",
    "--host",
    host,
    "--session-id",
    String(sessionId || ""),
    "--event",
    event,
    "--format",
    "json",
  ];
  if (event === "prompt") {
    args.push("--prompt", String(prompt || ""), "--budget", String(budget.recall));
  } else {
    args.push("--budget", String(budget.brief));
  }
  try {
    const out = spawnSync("agenote", args, {
      encoding: "utf-8",
      timeout: CLI_TIMEOUT_MS,
      cwd: cwd || undefined,
      env: { ...process.env, AGENOTE_AGENT: host },
    });
    const data = JSON.parse((out.stdout || "") || "{}");
    return data && data.action === "inject" ? data.content || "" : "";
  } catch {
    return "";
  }
}

/** 会话通道（SessionStart/compact）：CLI 侧完成状态重置 + 简报缓存重放。 */
export function sessionBrief(sessionId, cwd) {
  return injectContent(HOST, "session", sessionId, "", cwd);
}

/** 每轮通道（UserPromptSubmit）：CLI 侧完成三件套判定。 */
export function recallTurn(sessionId, cwd, prompt) {
  return injectContent(HOST, "prompt", sessionId, prompt, cwd);
}

/** 防抖状态文件所在目录：优先宿主注入的插件数据目录，缺失时退到 XDG state。 */
export function dataDir() {
  return (
    process.env.ZCODE_PLUGIN_DATA ||
    process.env.CLAUDE_PLUGIN_DATA ||
    process.env.PLUGIN_DATA ||
    `${process.env.HOME}/.local/state/agenote-hooks`
  );
}
