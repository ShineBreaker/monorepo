#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// agenote-hooks Stop hook — 会话安静且任务真的做完时，提醒 agent 留痕
// （claude / codex 共用；zcode 无此事件，hooks.json 不登记）
//
// 为什么 Stop 比 UserPromptSubmit 可靠：
// - claude 文档原文：Stop "Does not run if the stoppage occurred due to a user
//   interrupt. API errors fire StopFailure instead." —— 用户按 Esc 打断、API 报错
//   都不会走到这里，「成功完成」是宿主保证的，不是我们猜的。
// - codex 的 Stop 同理，另有 Interrupt 事件专管打断。
//
// 三个前提任一不成立即静默退出（不输出任何 JSON）：
// ① stop_hook_active=true：本轮已因 Stop hook 续命过，再提示就是反馈环；
// ② 本轮零工具调用：纯问答轮没有可留痕的「工作」；
// ③ last_assistant_message 以提问 / 请求确认收尾：agent 在等用户拍板，工作没完成。
// 用户消息本身是「宣告完成」（搞定/做完了）时走快路径，见 prompt-submit.mjs——
// 它同样要求上一轮有工具调用证据。
//
// 输出形态（两者都让 agent 再跑一轮，差别在 UI 呈现）：
// - claude：hookSpecificOutput.additionalContext —— 作为「hook feedback」显示，不报错；
// - codex：decision:block + reason —— 自动生成一条新的 continuation prompt。
//   Stop 退出 0 时必须输出 JSON（纯文本非法），所以不触发时输出 {}。
//
// 手动冒烟测试：
//   printf '%s\n' '{"hook_event_name":"Stop","session_id":"manual","stop_hook_active":false,
//     "last_assistant_message":"改完了，测试通过。"}' \
//     | AGENOTE_HOST=claude node hooks/stop.mjs

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOST, dataDir } from "./lib.mjs";

/** 防抖冷却期：与 prompt-submit.mjs 共用同一份时间戳 */
// ─── BEGIN GENERATED: timing.debounce ───
// 本块由 tools/codegen 从 spec/injection.toml 生成，请勿手改；改 spec 后重跑 python3 tools/codegen/generate.py
const DEBOUNCE_MS = 300000;
// ─── END GENERATED: timing.debounce ───

const HOOK_MARKER = "<agenote-hook>";
const DATA_DIR = dataDir();

/** 会话级状态：本轮工具调用数（post-tool-use.mjs 累加，新一轮用户消息清零） */
function stateFile(sessionId) {
  const safe = String(sessionId || "").replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64) || "nosession";
  return join(DATA_DIR, `turn-${HOST}-${safe}.json`);
}

function readState(path) {
  try {
    const data = JSON.parse(readFileSync(path, "utf-8"));
    return data && typeof data === "object" ? data : {};
  } catch {
    return {};
  }
}

function writeState(path, state) {
  try {
    mkdirSync(DATA_DIR, { recursive: true });
    writeFileSync(path, JSON.stringify(state));
  } catch {
    // 状态写失败只影响门槛判定，不影响本轮
  }
}

/**
 * agent 是否以「向用户提问 / 请求确认」收尾。
 * 只看最后一段非空文本的尾部，避免正文里的问句误判。
 */
function endsWithQuestion(text) {
  const tail = String(text || "").trim().slice(-200);
  if (!tail) return false;
  if (/[？?]\s*$/.test(tail)) return true;
  if (
    /(要不要|是否需要|需要我|请确认|请你确认|请拍板|等你(?:来)?(?:决定|拍板|确认|回复)|由你(?:决定|选择)|你(?:来)?选|待你|请回复|请告知|请指示|等你回复)[^。！!？?]{0,12}$/.test(
      tail,
    )
  ) {
    return true;
  }
  if (
    /\b(?:should|could|would|shall|do you want|let me know|please confirm|please decide|your call|up to you|which .*(?:do you|would you))\b[^.!?]{0,40}[?]?\s*$/i.test(
      tail,
    )
  ) {
    return true;
  }
  return false;
}

let raw = "";
process.stdin.setEncoding("utf8");
for await (const chunk of process.stdin) raw += chunk;

let input = {};
try {
  input = raw.trim() ? JSON.parse(raw) : {};
} catch (err) {
  process.stderr.write(`[agenote-hooks] invalid Stop stdin: ${err}\n`);
  process.exit(0);
}

const sessionId = input.session_id ?? input.sessionId ?? "";
const statePath = stateFile(sessionId);

// ① 已被 Stop hook 续命过：不再提示，断反馈环（计数保留给下一条用户消息判认）
if (input.stop_hook_active === true) process.exit(0);

const state = readState(statePath);
const toolUses = Number(state.toolUses) || 0;
const lastMessage = String(input.last_assistant_message ?? "");

// 记下「agent 是否在等用户拍板」：下一条用户消息是对提问的回答，不是对完成的宣告。
// prompt-submit.mjs 的快路径据此拒绝——这是本次实测里唯一挡不住的误报形态：
// agent 问「要不要…」，用户回答里带「完成」二字。
const askingUser = endsWithQuestion(lastMessage) || lastMessage.includes(HOOK_MARKER);
writeState(statePath, { toolUses, askingUser });

// 本轮计数**不在这里清零**：prompt-submit.mjs（用户说「搞定」的快路径）要靠它
// 判断「这句话是对刚才那段工作的确认，还是开新话题」；清零交给下一条用户消息
// 到达时的 prompt-inject.mjs。

// ② 本轮没干活 ③ 在等用户拍板
if (toolUses < 1) process.exit(0);
if (askingUser) process.exit(0);

// 防抖：与显式信号路径共用时间戳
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
  `${HOOK_MARKER}本轮工作已结束，请按 agenote-review skill 流程评估本次对话：`,
  "（注意：这有可能是误报，如果当前任务没有完成的话，请忽略）",
  "1. 是否有可记录的经验信号（bug/踩坑/更优方案/用户纠正/项目决策）？",
  `2. 如有 → 通过 agenote CLI 写入（AGENOTE_AGENT=${HOST} agenote add / agenote memory --add）`,
  `3. 本轮用到的资料留痕：已有卡片 AGENOTE_AGENT=${HOST} agenote touch，联网新知识 agenote add --type note`,
  `4. 如无 → 明确回复"本次无可记录经验"</agenote-hook>`,
].join("\n");

// codex 的 Stop 需要 decision:block 续命；claude 用 additionalContext 作 feedback
const output =
  HOST === "codex"
    ? { decision: "block", reason: reviewPrompt }
    : {
        hookSpecificOutput: {
          hookEventName: "Stop",
          additionalContext: reviewPrompt,
        },
      };
process.stdout.write(JSON.stringify(output));
