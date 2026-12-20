#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// agenote-hooks UserPromptSubmit hook — 任务完成信号检测（claude / codex / zcode 共用）
//
// 用户主动说「搞定」「完成」是最可靠的完成信号，所以它走快路径：在
// UserPromptSubmit 就给出 review 提示，不等 Stop（Stop 是空闲兜底的锚点，
// 见 stop.mjs）。两层过滤：
// - hooks.json 的 matcher 对 prompt 做正则粗筛（命中才起本进程）；
// - 本脚本再做精确匹配 + 「非提问」判定 + 防抖。
//
// 完成信号清单的真相源是 monorepo 根的 spec/injection.toml，本文件的
// COMPLETION_SIGNALS 是**生成块**——改 spec 后跑 tools/codegen/generate.py。
//
// 「非提问」判定：用户消息若本身是疑问 / 请求确认（「完成了吗？」「这样算完成？」），
// 或在描述「完成」这件事而不是宣布完成，不算信号。词表永远追不上话语多样性，
// 这一条能挡掉最常见的自指误报（讨论完成信号的需求文本里含「完成」）。
//
// 手动冒烟测试：
//   printf '%s\n' '{"hook_event_name":"UserPromptSubmit","session_id":"manual","prompt":"搞定了"}' \
//     | AGENOTE_HOST=claude node hooks/prompt-submit.mjs

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOST, dataDir } from "./lib.mjs";

/** 显式完成信号。行为规范的散文版在 agenote-review skill 的 references/triggers.md。 */
// ─── BEGIN GENERATED: signals.completion ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
const COMPLETION_SIGNALS = [
  // 中文显式完成
  "可以用了",
  "一切正常",
  "都没问题",
  "都正常",
  "搞定",
  "完成",
  "做完了",
  "测试通过",
  "就这些",
  "先这样",
  "暂时够了",
  "就这样",
  "没了",
  // 英文显式完成
  "done.",
  "done!",
  "looks good",
  "ship it",
];
// ─── END GENERATED: signals.completion ───

/** 防抖冷却期：同一冷却期内不重复注入评估提示 */
// ─── BEGIN GENERATED: timing.debounce ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
const DEBOUNCE_MS = 300000;
// ─── END GENERATED: timing.debounce ───

/** 本 hook 注入的评估提示标识符——含此标记的 prompt 是自注入回声，跳过检测 */
const HOOK_MARKER = "<agenote-hook>";

const DATA_DIR = dataDir();

let raw = "";
process.stdin.setEncoding("utf8");
for await (const chunk of process.stdin) raw += chunk;

let input = {};
try {
  input = raw.trim() ? JSON.parse(raw) : {};
} catch (err) {
  process.stderr.write(`[agenote-hooks] invalid UserPromptSubmit stdin: ${err}\n`);
  process.exit(1);
}

// prompt 字段名防御式解析（claude / codex 协议均为 prompt）
const prompt =
  input.prompt ?? input.user_prompt ?? input.userPrompt ?? "";
if (!prompt || prompt.includes(HOOK_MARKER)) process.exit(0);

// 精确匹配（matcher 粗筛已过，这里再确认一次，两处信号集保持同步）
const lower = String(prompt).toLowerCase();
const hasCompletion = COMPLETION_SIGNALS.some((s) => lower.includes(s.toLowerCase()));
if (!hasCompletion) process.exit(0);

// 用户在问 / 在请求确认 / 在描述而不是宣布 → 不算完成
const tail = String(prompt).trim().slice(-120);
const isAsking =
  /[？?]\s*$/.test(tail) ||
  /(了吗|算不算|是不是|要不要|需要吗|行不行|可以吗|对不对|如何|怎么|为什么|什么)[^。！!？?]{0,8}$/.test(tail) ||
  /\b(?:is|are|does|do|should|could|would|how|why|what|whether)\b[^.!?]{0,40}[?]?$/i.test(tail);
if (isAsking) process.exit(0);

// 上一轮必须真的干过活：用户消息发出时本轮工作还没发生，能用的只有上一轮留下的
// 工具计数（stop.mjs 不清它，就是为了这里）。「搞定」是对刚结束那段工作的确认，
// 不是开一个含「完成」二字的新话题——后者是实测过的自指误报。
const safeSid = String(input.session_id ?? input.sessionId ?? "").replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64) || "nosession";
let prevState = {};
try {
  prevState = JSON.parse(readFileSync(join(DATA_DIR, `turn-${HOST}-${safeSid}.json`), "utf-8")) || {};
} catch {
  // 没有上一轮记录：按零处理
}
if ((Number(prevState.toolUses) || 0) < 1) process.exit(0);
// 上一轮 agent 以提问收尾 → 这句是回答，不是宣告完成（Stop 已把这个事实写进状态）
if (prevState.askingUser === true) process.exit(0);

// 防抖：冷却期内不重复触发（读失败按无状态处理；写失败宁可重复也不漏报）
const stampFile = join(DATA_DIR, `last-review-trigger-${HOST}`);
let last = 0;
try {
  last = Number(readFileSync(stampFile, "utf-8").trim()) || 0;
} catch {
  // 首次运行尚无状态文件
}
if (Date.now() - last < DEBOUNCE_MS) process.exit(0);
try {
  mkdirSync(DATA_DIR, { recursive: true });
  writeFileSync(stampFile, String(Date.now()));
} catch (err) {
  process.stderr.write(`[agenote-hooks] debounce state write failed: ${err}\n`);
}

const reviewPrompt = [
  `${HOOK_MARKER}检测到任务完成信号，请按 agenote-review skill 流程评估本次对话：`,
  "（注意：这有可能是误报，如果当前任务没有完成的话，请忽略）",
  "1. 是否有可记录的经验信号（bug/踩坑/更优方案/用户纠正/项目决策）？",
  `2. 如有 → 通过 agenote CLI 写入（AGENOTE_AGENT=${HOST} agenote add / agenote memory --add）`,
  `3. 本轮用到的资料留痕：已有卡片 AGENOTE_AGENT=${HOST} agenote touch，联网新知识 agenote add --type note`,
  `4. 如无 → 明确回复"本次无可记录经验"</agenote-hook>`,
].join("\n");

process.stdout.write(
  JSON.stringify({
    hookSpecificOutput: {
      hookEventName: "UserPromptSubmit",
      additionalContext: reviewPrompt,
    },
  }),
);
