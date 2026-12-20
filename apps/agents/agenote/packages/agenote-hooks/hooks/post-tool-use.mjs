#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// agenote-hooks PostToolUse hook — 给本轮的「有工作」计数器 +1
//
// Stop hook 的 stdin 没有「本轮调了几次工具」，而「本轮有工具调用」是触发 review
// 提示的共同门槛（纯问答轮不触发）。所以每个工具调用结束时往会话状态文件累加，
// stop.mjs 读它裁决，裁决后清零；新一轮用户消息（user-prompt-submit.mjs）也清零。
//
// 本 hook 对宿主完全透明：不输出任何内容，退出 0。

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOST, dataDir } from "./lib.mjs";

const DATA_DIR = dataDir();

let raw = "";
process.stdin.setEncoding("utf8");
for await (const chunk of process.stdin) raw += chunk;

let input = {};
try {
  input = raw.trim() ? JSON.parse(raw) : {};
} catch {
  process.exit(0);
}

const sessionId = input.session_id ?? input.sessionId ?? "";
const safe = String(sessionId || "").replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64) || "nosession";
const path = join(DATA_DIR, `turn-${HOST}-${safe}.json`);

let toolUses = 0;
try {
  toolUses = Number(JSON.parse(readFileSync(path, "utf-8")).toolUses) || 0;
} catch {
  // 首次：零
}
try {
  mkdirSync(DATA_DIR, { recursive: true });
  writeFileSync(path, JSON.stringify({ toolUses: toolUses + 1 }));
} catch {
  // 写失败只影响门槛判定
}
process.exit(0);
