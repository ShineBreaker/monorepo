#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// agenote-hooks Interrupt hook — codex 专有：用户打断主线程时清掉本轮证据
//
// codex 文档：Interrupt "runs when you interrupt an active turn on the main thread...
// doesn't run for idle threads or subagents"。被打断的轮次不算「成功完成」：
// 这里把本轮工具计数清零，即便 Stop 事件随后仍到达，stop.mjs 也会因零工具而静默。
// 超时上限 3 秒、输出只能是 systemMessage——本 hook 什么都不输出。
//
// claude 不需要这一条：它的 Stop 在打断时根本不触发（文档明写）。

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOST, dataDir } from "./lib.mjs";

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
try {
  writeFileSync(join(dataDir(), `turn-${HOST}-${safe}.json`), JSON.stringify({ toolUses: 0 }));
} catch {
  // 清零失败不影响宿主
}
process.exit(0);
