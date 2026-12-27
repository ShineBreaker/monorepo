import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import {
  HOOK_EVENTS,
  MAX_MESSAGE_LENGTH,
  PET_EXPRESS_REACTIONS,
  PET_NOTIFY_MOODS,
  TOOLBAR_ICON,
  activate,
  resolveSocketPath,
  sanitizeHookData,
  truncateText,
} from '../main.ts';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PLUGIN_DIR = path.resolve(HERE, '..');
const MANIFEST = JSON.parse(readFileSync(path.join(PLUGIN_DIR, 'manifest.json'), 'utf8'));
const MAIN_SOURCE = readFileSync(path.join(PLUGIN_DIR, 'main.ts'), 'utf8');
// 版本跟着 workspace 走：写死成某个版本号会在发版时让整条 release 流水线失败。
const WORKSPACE_CARGO = readFileSync(path.join(PLUGIN_DIR, '..', '..', 'Cargo.toml'), 'utf8');
const WORKSPACE_VERSION = WORKSPACE_CARGO.match(
  /\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m,
)?.[1];

function createMockContext() {
  const tools = new Map();
  const commands = new Map();
  const listeners = new Map();
  const notifications = [];
  const buttons = [];
  const disposables = [];
  const disposable = (fn) => {
    const entry = {
      closed: false,
      dispose() {
        if (entry.closed) return;
        entry.closed = true;
        fn();
      },
    };
    disposables.push(entry);
    return entry;
  };
  const context = {
    id: 'bot-glance',
    logger: { info() {}, warn() {}, error() {}, debug() {} },
    tools: {
      register(id, definition) {
        const key = `bot-glance.${id}`;
        tools.set(key, definition);
        return disposable(() => tools.delete(key));
      },
    },
    commands: {
      register(id, definition) {
        const key = `bot-glance.${id}`;
        commands.set(key, definition);
        return disposable(() => commands.delete(key));
      },
    },
    events: {
      on(name, handler) {
        const set = listeners.get(name) ?? new Set();
        set.add(handler);
        listeners.set(name, set);
        return disposable(() => {
          const current = listeners.get(name);
          if (!current) return;
          current.delete(handler);
          if (current.size === 0) listeners.delete(name);
        });
      },
    },
    ui: {
      createToolbarButton(options) {
        const button = {
          ...options,
          disposed: false,
          dispose() {
            this.disposed = true;
          },
        };
        buttons.push(button);
        return button;
      },
      showNotification(message, options) {
        notifications.push({ message, options });
      },
    },
  };
  return { context, tools, commands, listeners, notifications, buttons, disposables };
}

async function startSocketServer(socketPath) {
  const received = [];
  const sockets = new Set();
  const server = net.createServer((socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    let buffer = '';
    socket.setEncoding('utf8');
    socket.on('data', (chunk) => {
      buffer += chunk;
      let index;
      while ((index = buffer.indexOf('\n')) >= 0) {
        const line = buffer.slice(0, index).trim();
        buffer = buffer.slice(index + 1);
        if (line !== '') received.push(JSON.parse(line));
      }
    });
    socket.on('error', () => {});
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(socketPath, () => resolve());
  });
  return {
    server,
    received,
    async waitFor(predicate, timeoutMs = 2000) {
      const deadline = Date.now() + timeoutMs;
      while (Date.now() < deadline) {
        const found = received.find(predicate);
        if (found) return found;
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      throw new Error(`timed out waiting for socket message; received=${JSON.stringify(received)}`);
    },
    async close() {
      for (const socket of sockets) socket.destroy();
      await new Promise((resolve) => server.close(() => resolve()));
    },
  };
}

async function waitConnected(commands, timeoutMs = 2000) {
  const statusCommand = commands.get('bot-glance.status');
  assert.ok(statusCommand, 'status command registered');
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const status = await statusCommand.handler();
    if (status.connected) return status;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error('timed out waiting for pet bridge connection');
}

async function withSocketEnv(socketPath, fn) {
  const previousSocket = process.env.BOT_GLANCE_ALMA_SOCKET;
  const previousRuntime = process.env.XDG_RUNTIME_DIR;
  process.env.BOT_GLANCE_ALMA_SOCKET = socketPath;
  try {
    return await fn();
  } finally {
    if (previousSocket === undefined) delete process.env.BOT_GLANCE_ALMA_SOCKET;
    else process.env.BOT_GLANCE_ALMA_SOCKET = previousSocket;
    if (previousRuntime === undefined) delete process.env.XDG_RUNTIME_DIR;
    else process.env.XDG_RUNTIME_DIR = previousRuntime;
  }
}

test('manifest.json 符合 Alma 插件 schema 并声明工具、命令与权限', () => {
  assert.equal(MANIFEST.id, 'bot-glance');
  assert.equal(MANIFEST.name, 'bot-glance Desktop Pet Bridge');
  assert.match(MANIFEST.id, /^[@a-z0-9-_./]+$/i);
  assert.match(MANIFEST.version, /^\d+\.\d+\.\d+/);
  assert.ok(WORKSPACE_VERSION, 'the workspace Cargo.toml carries a version');
  assert.equal(
    MANIFEST.version,
    WORKSPACE_VERSION,
    'manifest version follows the workspace version',
  );
  assert.ok(MANIFEST.description.length > 0);
  assert.ok(
    typeof MANIFEST.author === 'string' ||
      (typeof MANIFEST.author === 'object' && typeof MANIFEST.author.name === 'string'),
  );
  assert.equal(MANIFEST.main, 'main.ts');
  assert.ok(MANIFEST.engines && typeof MANIFEST.engines.alma === 'string');
  assert.match(MANIFEST.engines.alma, /^>=/);
  assert.ok(Array.isArray(MANIFEST.type));
  for (const kind of ['tool', 'ui', 'integration']) {
    assert.ok(MANIFEST.type.includes(kind), `missing type ${kind}`);
  }
  assert.ok(Array.isArray(MANIFEST.permissions));
  for (const permission of ['tools:register', 'chat:read', 'notifications', 'network:localhost']) {
    assert.ok(MANIFEST.permissions.includes(permission), `missing permission ${permission}`);
  }
  assert.ok(MANIFEST.activationEvents.includes('onStartup'));

  const toolIds = MANIFEST.contributes.tools.map((tool) => tool.id);
  assert.deepEqual(toolIds, ['pet_notify', 'pet_express']);
  for (const tool of MANIFEST.contributes.tools) {
    assert.ok(tool.id.length > 0 && tool.name.length > 0 && tool.description.length > 0);
  }
  const commandIds = MANIFEST.contributes.commands.map((command) => command.id);
  assert.deepEqual(commandIds, ['ping', 'status']);
  for (const command of MANIFEST.contributes.commands) {
    assert.ok(command.id.length > 0 && command.title.length > 0);
  }
});

test('main.ts 零第三方依赖，仅使用 node: 内置模块', () => {
  const imports = [...MAIN_SOURCE.matchAll(/^import\s+.*?from\s+['"]([^'"]+)['"]/gm)].map(
    (match) => match[1],
  );
  assert.ok(imports.length > 0, 'expected node builtin imports');
  for (const specifier of imports) {
    assert.ok(specifier.startsWith('node:'), `third-party import is not allowed: ${specifier}`);
  }
  for (const builtin of ['node:net', 'node:os', 'node:path']) {
    assert.ok(imports.includes(builtin), `expected import ${builtin}`);
  }
});

test('resolveSocketPath 优先 BOT_GLANCE_ALMA_SOCKET 与 XDG_RUNTIME_DIR', () => {
  assert.equal(
    resolveSocketPath({ BOT_GLANCE_ALMA_SOCKET: '/tmp/custom.sock', XDG_RUNTIME_DIR: '/run/user/1' }),
    '/tmp/custom.sock',
  );
  assert.equal(
    resolveSocketPath({ XDG_RUNTIME_DIR: '/run/user/1' }),
    '/run/user/1/bot-glance-alma.sock',
  );
  assert.equal(resolveSocketPath({}), path.join(os.tmpdir(), 'bot-glance-alma.sock'));
  assert.equal(resolveSocketPath({ BOT_GLANCE_ALMA_SOCKET: '   ', XDG_RUNTIME_DIR: '' }),
    path.join(os.tmpdir(), 'bot-glance-alma.sock'));
});

test('sanitizeHookData 与 truncateText 只保留脱敏白名单字段', () => {
  const data = sanitizeHookData({
    threadId: 'thread-1',
    botId: 'bot-1',
    text: 'SECRET_BODY',
    prompt: 'SECRET_PROMPT',
    token: 'SECRET_TOKEN',
    args: { secret: 'SECRET_ARG' },
    tool: { name: 'read_file', args: { path: '/secret' } },
    context: { threadId: 'ignored', taskId: 'task-9' },
  });
  assert.deepEqual(data, {
    threadId: 'thread-1',
    botId: 'bot-1',
    toolName: 'read_file',
    subagentId: 'task-9',
  });
  assert.deepEqual(sanitizeHookData(null), {});
  assert.deepEqual(sanitizeHookData({ threadId: '\u0000\u001f' }), {});
  assert.equal(truncateText('abc', 10), 'abc');
  assert.equal(truncateText('😀😀😀', 2), '😀😀');
  assert.equal(Array.from(truncateText('好'.repeat(250), MAX_MESSAGE_LENGTH)).length, 200);
});

test('activate 注册工具/命令/按钮/事件并转发宠物指令与脱敏事件', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-alma-plugin-'));
  const socketPath = path.join(dir, 'bot-glance-alma.sock');
  const server = await startSocketServer(socketPath);
  try {
    const { context, tools, commands, listeners, notifications, buttons } = createMockContext();
    const plugin = await withSocketEnv(socketPath, () => activate(context));
    try {
      assert.deepEqual([...tools.keys()].sort(), [
        'bot-glance.pet_express',
        'bot-glance.pet_notify',
      ]);
      assert.deepEqual([...commands.keys()].sort(), ['bot-glance.ping', 'bot-glance.status']);
      assert.equal(buttons.length, 1);
      assert.match(buttons[0].icon, /^<svg[\s>]/i);
      assert.ok(buttons[0].icon.includes('currentColor'));
      assert.doesNotMatch(buttons[0].icon, /[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{FE0F}]/u);
      assert.deepEqual([...listeners.keys()].sort(), [...HOOK_EVENTS].sort());

      const notify = tools.get('bot-glance.pet_notify');
      assert.deepEqual(notify.parameters.required, ['message']);
      assert.equal(notify.parameters.properties.message.maxLength, 200);
      assert.deepEqual(notify.parameters.properties.mood.enum, [...PET_NOTIFY_MOODS]);

      const express = tools.get('bot-glance.pet_express');
      assert.deepEqual(express.parameters.required, ['reaction']);
      assert.deepEqual(express.parameters.properties.reaction.enum, [...PET_EXPRESS_REACTIONS]);

      const connectedStatus = await waitConnected(commands);
      assert.equal(connectedStatus.connected, true);
      assert.equal(connectedStatus.socketPath, socketPath);

      const ping = await commands.get('bot-glance.ping').handler();
      assert.equal(ping.ok, true);
      assert.equal(ping.connected, true);

      const notifyResult = await notify.execute({ message: '任务完成', mood: 'success' });
      assert.equal(notifyResult.delivered, true);
      const notifyMessage = await server.waitFor((message) => message.action === 'notify');
      assert.deepEqual(notifyMessage, {
        type: 'pet_directive',
        action: 'notify',
        message: '任务完成',
        mood: 'success',
      });

      const longResult = await notify.execute({ message: '好'.repeat(250) });
      assert.equal(longResult.delivered, true);
      assert.match(longResult.note, /truncated/);
      const longMessage = await server.waitFor(
        (message) => message.action === 'notify' && message.message.length === 200,
      );
      assert.equal(Array.from(longMessage.message).length, 200);

      const emptyResult = await notify.execute({ message: '   ' });
      assert.equal(emptyResult.delivered, false);
      assert.match(emptyResult.note, /required/);

      const expressResult = await express.execute({ reaction: 'celebrate', text: '好耶' });
      assert.equal(expressResult.delivered, true);
      const expressMessage = await server.waitFor((message) => message.action === 'express');
      assert.deepEqual(expressMessage, {
        type: 'pet_directive',
        action: 'express',
        reaction: 'celebrate',
        text: '好耶',
      });

      const invalidReaction = await express.execute({ reaction: 'angry' });
      assert.equal(invalidReaction.delivered, false);
      assert.match(invalidReaction.note, /reaction must be one of/);

      // 事件转发：带敏感字段的输入只传出脱敏白名单。
      const receivedBefore = server.received.length;
      const threadActivated = [...listeners.get('thread.activated')][0];
      threadActivated({ threadId: 'thread-7', text: 'SECRET_BODY', token: 'SECRET_TOKEN' });
      const toolExecuted = [...listeners.get('tool.didExecute')][0];
      toolExecuted({
        threadId: 'thread-7',
        tool: 'read_file',
        args: { path: '/home/private' },
        result: 'SECRET_RESULT',
      });
      for (const eventName of HOOK_EVENTS) {
        if (eventName === 'thread.activated' || eventName === 'tool.didExecute') continue;
        const handler = [...listeners.get(eventName)][0];
        handler({ threadId: 'thread-7', text: 'SECRET_BODY', token: 'SECRET_TOKEN' });
      }
      await server.waitFor(
        (message) =>
          message.type === 'hook_event' && message.event === 'tool.didExecute',
      );
      const hookMessages = server.received.slice(receivedBefore);
      assert.equal(hookMessages.length, HOOK_EVENTS.length);
      for (const message of hookMessages) {
        assert.equal(message.type, 'hook_event');
        assert.ok(HOOK_EVENTS.includes(message.event));
        assert.deepEqual(Object.keys(message.data).every((key) =>
          ['threadId', 'botId', 'toolName', 'subagentId'].includes(key)), true);
      }
      const serializedHooks = JSON.stringify(hookMessages);
      assert.ok(!serializedHooks.includes('SECRET_BODY'));
      assert.ok(!serializedHooks.includes('SECRET_PROMPT'));
      assert.ok(!serializedHooks.includes('SECRET_TOKEN'));
      assert.ok(!serializedHooks.includes('SECRET_RESULT'));
      assert.ok(!serializedHooks.includes('/home/private'));
      const toolHook = hookMessages.find((message) => message.event === 'tool.didExecute');
      assert.deepEqual(toolHook.data, { threadId: 'thread-7', toolName: 'read_file' });

      const finalStatus = await commands.get('bot-glance.status').handler();
      assert.equal(finalStatus.eventsForwarded, HOOK_EVENTS.length);

      // 工具栏按钮点击后刷新连接状态并发出通知。
      buttons[0].onClick();
      assert.equal(notifications.length, 1);
      assert.match(notifications[0].message, /bot-glance desktop pet connected/);
    } finally {
      plugin.dispose();
    }
    // dispose 清理全部注册。
    assert.equal(tools.size, 0);
    assert.equal(commands.size, 0);
    assert.equal(listeners.size, 0);
    assert.equal(buttons[0].disposed, true);
    // 重复 dispose 幂等。
    plugin.dispose();
  } finally {
    await server.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('socket 不存在或断开时降级返回 delivered=false 且不崩溃', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-alma-plugin-offline-'));
  const socketPath = path.join(dir, 'missing.sock');
  try {
    const { context, tools, commands, listeners, buttons } = createMockContext();
    const plugin = await withSocketEnv(socketPath, () => activate(context));
    try {
      const notify = tools.get('bot-glance.pet_notify');
      const result = await notify.execute({ message: 'ping' });
      assert.equal(result.delivered, false);
      assert.match(result.note, /not connected/);

      const express = await tools
        .get('bot-glance.pet_express')
        .execute({ reaction: 'happy' });
      assert.equal(express.delivered, false);

      // 断开状态下触发所有事件与按钮点击都不得抛错。
      for (const eventName of HOOK_EVENTS) {
        const handler = [...listeners.get(eventName)][0];
        assert.doesNotThrow(() => handler({ threadId: 'thread-1', text: 'secret' }));
      }
      assert.doesNotThrow(() => buttons[0].onClick());
      const status = await commands.get('bot-glance.status').handler();
      assert.equal(status.connected, false);
      assert.equal(status.eventsForwarded, 0);
      const ping = await commands.get('bot-glance.ping').handler();
      assert.equal(ping.ok, false);
    } finally {
      plugin.dispose();
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('socket 服务端关闭后自动降级并在 dispose 后停止重连', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-alma-plugin-drop-'));
  const socketPath = path.join(dir, 'bot.sock');
  const server = await startSocketServer(socketPath);
  const { context, tools, commands } = createMockContext();
  const plugin = await withSocketEnv(socketPath, () => activate(context));
  try {
    await waitConnected(commands);
    await server.close();
    // 等待 close 事件被客户端收到。
    await new Promise((resolve) => setTimeout(resolve, 50));
    const result = await tools.get('bot-glance.pet_notify').execute({ message: 'after close' });
    assert.equal(result.delivered, false);
    assert.match(result.note, /not connected/);
  } finally {
    plugin.dispose();
    rmSync(dir, { recursive: true, force: true });
  }
});
