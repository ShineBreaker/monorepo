import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import {
  DRIVER_BACKEND,
  HOOK_EVENTS,
  MAX_MESSAGE_LENGTH,
  PET_EXPRESS_REACTIONS,
  PET_NOTIFY_MOODS,
  TOOLBAR_ICON,
  activate,
  hookWorkStatus,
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
  const disposable = (fn) => {
    const entry = {
      closed: false,
      dispose() {
        if (entry.closed) return;
        entry.closed = true;
        fn();
      },
    };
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
  return { context, tools, commands, listeners, notifications, buttons };
}

/** 假的 bot-glance 驱动服务端：记录收到的帧并回同 id 的成功响应。 */
async function startDriverServer(socketPath) {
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
        if (line === '') continue;
        const frame = JSON.parse(line);
        received.push(frame);
        if (typeof frame.id === 'string') {
          const result =
            frame.type === 'state' ? { companion: 'pet', pets: [] } : { delivered: true };
          socket.write(`${JSON.stringify({ v: 1, type: 'response', id: frame.id, ok: true, result })}\n`);
        }
      }
    });
    socket.on('error', () => {});
    // 握手帧：让客户端立刻拿到协议与快照。
    socket.write(`${JSON.stringify({ v: 1, type: 'hello', protocol: 1 })}\n`);
    socket.write(`${JSON.stringify({ v: 1, type: 'state', state: { companion: 'pet', pets: [] } })}\n`);
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(socketPath, () => resolve());
  });
  return {
    server,
    received,
    requests(type) {
      return received.filter((frame) => frame.type === type);
    },
    async waitFor(predicate, timeoutMs = 2000) {
      const deadline = Date.now() + timeoutMs;
      while (Date.now() < deadline) {
        const found = received.find(predicate);
        if (found) return found;
        await new Promise((resolve) => setTimeout(resolve, 10));
      }
      throw new Error(`timed out waiting for socket frame; received=${JSON.stringify(received)}`);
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
  throw new Error('timed out waiting for driver connection');
}

async function withSocketEnv(socketPath, fn) {
  const previousSocket = process.env.BOT_GLANCE_SOCKET;
  process.env.BOT_GLANCE_SOCKET = socketPath;
  try {
    return await fn();
  } finally {
    if (previousSocket === undefined) delete process.env.BOT_GLANCE_SOCKET;
    else process.env.BOT_GLANCE_SOCKET = previousSocket;
  }
}

test('manifest.json 符合 Alma 插件 schema 并声明工具、命令与权限', () => {
  assert.equal(MANIFEST.id, 'bot-glance');
  assert.equal(MANIFEST.name, 'BOT Glance Desktop Pet Bridge');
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
  assert.deepEqual(toolIds, ['pet_notify', 'pet_express', 'pet_toast']);
  for (const tool of MANIFEST.contributes.tools) {
    assert.ok(tool.id.length > 0 && tool.name.length > 0 && tool.description.length > 0);
  }
  const commandIds = MANIFEST.contributes.commands.map((command) => command.id);
  assert.deepEqual(commandIds, ['ping', 'status']);
  for (const command of MANIFEST.contributes.commands) {
    assert.ok(command.id.length > 0 && command.title.length > 0);
  }
});

test('插件只使用 node: 内置模块与本地统一驱动客户端', () => {
  const pluginImports = [...MAIN_SOURCE.matchAll(/^import\s+.*?from\s+['"]([^'"]+)['"]/gm)].map(
    (match) => match[1],
  );
  assert.ok(pluginImports.length > 0, 'expected imports');
  for (const specifier of pluginImports) {
    assert.ok(
      specifier.startsWith('node:') || specifier === './driver-client.mjs',
      `unexpected import: ${specifier}`,
    );
  }
  // 统一客户端本身同样零第三方依赖。
  const clientSource = readFileSync(path.join(PLUGIN_DIR, 'driver-client.mjs'), 'utf8');
  const clientImports = [...clientSource.matchAll(/^import\s+.*?from\s+['"]([^'"]+)['"]/gm)].map(
    (match) => match[1],
  );
  assert.deepEqual(clientImports.sort(), ['node:net', 'node:os', 'node:path']);
});

test('resolveSocketPath 优先 BOT_GLANCE_SOCKET 与 XDG_RUNTIME_DIR', () => {
  assert.equal(
    resolveSocketPath({ BOT_GLANCE_SOCKET: '/tmp/custom.sock', XDG_RUNTIME_DIR: '/run/user/1' }),
    '/tmp/custom.sock',
  );
  assert.equal(
    resolveSocketPath({ XDG_RUNTIME_DIR: '/run/user/1' }),
    '/run/user/1/bot-glance.sock',
  );
  assert.equal(resolveSocketPath({}), path.join(os.tmpdir(), 'bot-glance.sock'));
  assert.equal(
    resolveSocketPath({ BOT_GLANCE_SOCKET: '   ', XDG_RUNTIME_DIR: '' }),
    path.join(os.tmpdir(), 'bot-glance.sock'),
  );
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

test('hookWorkStatus 把 Alma 生命周期事件映射成统一协议工作态且不泄露正文', () => {
  const cases = [
    ['chat.message.willSend', 'working'],
    ['chat.message.didReceive', 'success'],
    ['tool.didExecute', 'working'],
    ['tool.onError', 'error'],
    ['chat.subagent.didComplete', 'result'],
    ['thread.activated', null],
    ['app.willQuit', null],
  ];
  for (const [eventName, expected] of cases) {
    const payload = hookWorkStatus(eventName, {
      threadId: 'thread-7',
      botId: 'helper',
      text: 'SECRET_BODY',
      token: 'SECRET_TOKEN',
      tool: { name: 'read_file', args: { path: '/home/private' } },
    });
    assert.equal(payload.state, expected, eventName);
    assert.equal(payload.backend, DRIVER_BACKEND);
    assert.equal(payload.botId, 'helper');
    assert.equal(payload.conversationId, 'thread-7');
    const serialized = JSON.stringify(payload);
    assert.ok(!serialized.includes('SECRET_BODY'), `${eventName} leaked body`);
    assert.ok(!serialized.includes('SECRET_TOKEN'), `${eventName} leaked token`);
    assert.ok(!serialized.includes('/home/private'), `${eventName} leaked tool args`);
  }
  assert.equal(hookWorkStatus('not.a.real.event', { threadId: 'thread-7' }), null);
  // 没有 botId 时用线程 id 顶到 bot_id，缺线程 id 时退回 alma。
  assert.equal(hookWorkStatus('tool.didExecute', { threadId: 'thread-9' }).botId, 'thread-9');
  assert.equal(hookWorkStatus('tool.didExecute', {}).botId, 'alma');
  assert.equal(hookWorkStatus('tool.didExecute', {}).conversationId, undefined);
});

test('activate 经统一协议发 say/express/notify 与事件，并在 dispose 时清理', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-alma-plugin-'));
  const socketPath = path.join(dir, 'bot-glance.sock');
  const server = await startDriverServer(socketPath);
  try {
    const { context, tools, commands, listeners, notifications, buttons } = createMockContext();
    const plugin = await withSocketEnv(socketPath, () => activate(context));
    try {
      assert.deepEqual([...tools.keys()].sort(), [
        'bot-glance.pet_express',
        'bot-glance.pet_notify',
        'bot-glance.pet_toast',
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

      const toast = tools.get('bot-glance.pet_toast');
      assert.deepEqual(toast.parameters.required, ['title', 'text']);

      const connectedStatus = await waitConnected(commands);
      assert.equal(connectedStatus.connected, true);
      assert.equal(connectedStatus.socketPath, socketPath);
      assert.equal(connectedStatus.protocol, 1);

      const ping = await commands.get('bot-glance.ping').handler();
      assert.equal(ping.ok, true);
      assert.equal(ping.connected, true);

      const notifyResult = await notify.execute({ message: '任务完成', mood: 'success' });
      assert.equal(notifyResult.delivered, true);
      const sayFrame = await server.waitFor((frame) => frame.type === 'say');
      assert.deepEqual(sayFrame, { v: 1, id: sayFrame.id, type: 'say', text: '任务完成' });

      const longResult = await notify.execute({ message: '好'.repeat(250) });
      assert.equal(longResult.delivered, true);
      assert.match(longResult.note, /truncated/);
      const longFrame = await server.waitFor(
        (frame) => frame.type === 'say' && frame.id !== sayFrame.id,
      );
      assert.equal(Array.from(longFrame.text).length, 200);

      const emptyResult = await notify.execute({ message: '   ' });
      assert.equal(emptyResult.delivered, false);
      assert.match(emptyResult.note, /required/);

      const expressResult = await express.execute({ reaction: 'celebrate', text: '好耶' });
      assert.equal(expressResult.delivered, true);
      const captionFrame = await server.waitFor((frame) => frame.type === 'say' && frame.text === '好耶');
      assert.ok(captionFrame.id);
      const expressFrame = await server.waitFor((frame) => frame.type === 'express');
      assert.deepEqual(
        { type: expressFrame.type, reaction: expressFrame.reaction },
        { type: 'express', reaction: 'celebrate' },
      );

      const invalidReaction = await express.execute({ reaction: 'angry' });
      assert.equal(invalidReaction.delivered, false);
      assert.match(invalidReaction.note, /reaction must be one of/);

      const toastResult = await toast.execute({
        title: '线程 A',
        text: '跑完了',
        level: 'celebrate',
      });
      assert.equal(toastResult.delivered, true);
      const toastFrame = await server.waitFor((frame) => frame.type === 'notify');
      assert.equal(toastFrame.title, '线程 A');
      assert.equal(toastFrame.text, '跑完了');
      assert.equal(toastFrame.level, 'success');

      const emptyToast = await toast.execute({ title: '', text: '' });
      assert.equal(emptyToast.delivered, false);
      assert.match(emptyToast.note, /required/);

      // 事件转发：每个 Alma 事件变成一条 work_status，且只带脱敏白名单信息。
      const before = server.received.length;
      for (const eventName of HOOK_EVENTS) {
        const handler = [...listeners.get(eventName)][0];
        handler({ threadId: 'thread-7', text: 'SECRET_BODY', token: 'SECRET_TOKEN' });
      }
      await server.waitFor(
        (frame, index) => frame.type === 'work_status' && index >= before,
      );
      const workFrames = server.received
        .slice(before)
        .filter((frame) => frame.type === 'work_status');
      assert.equal(workFrames.length, HOOK_EVENTS.length);
      const serialized = JSON.stringify(workFrames);
      assert.ok(!serialized.includes('SECRET_BODY'));
      assert.ok(!serialized.includes('SECRET_TOKEN'));
      for (const frame of workFrames) {
        assert.equal(frame.backend, 'alma');
        assert.equal(frame.bot_id, 'thread-7');
        assert.equal(frame.conversation_id, 'thread-7');
        assert.ok('state' in frame);
      }
      const states = workFrames.map((frame) => frame.state);
      assert.deepEqual(states, ['working', 'success', 'working', 'error', null, 'result', null]);

      const finalStatus = await commands.get('bot-glance.status').handler();
      assert.equal(finalStatus.eventsReceived > 0, true);
      assert.equal(finalStatus.requestsSent > 0, true);

      // 工具栏按钮点击后刷新连接状态并发出通知。
      buttons[0].onClick();
      assert.equal(notifications.length, 1);
      assert.match(notifications[0].message, /BOT Glance desktop pet connected/);
    } finally {
      plugin.dispose();
    }
    // dispose 清理全部注册。
    assert.equal(tools.size, 0);
    assert.equal(commands.size, 0);
    assert.equal(listeners.size, 0);
    assert.equal(buttons[0].disposed, true);
    plugin.dispose();
  } finally {
    await server.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('socket 不存在时降级返回 delivered=false 且不崩溃', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-alma-plugin-offline-'));
  const socketPath = path.join(dir, 'missing.sock');
  try {
    const { context, tools, commands, listeners, buttons } = createMockContext();
    const plugin = await withSocketEnv(socketPath, () => activate(context));
    try {
      const result = await tools.get('bot-glance.pet_notify').execute({ message: 'ping' });
      assert.equal(result.delivered, false);
      assert.equal(result.code, 'offline');
      assert.match(result.note, /not connected/);

      const express = await tools
        .get('bot-glance.pet_express')
        .execute({ reaction: 'happy' });
      assert.equal(express.delivered, false);

      const toast = await tools
        .get('bot-glance.pet_toast')
        .execute({ title: '标题', text: '正文' });
      assert.equal(toast.delivered, false);

      // 断开状态下触发所有事件与按钮点击都不得抛错。
      for (const eventName of HOOK_EVENTS) {
        const handler = [...listeners.get(eventName)][0];
        assert.doesNotThrow(() => handler({ threadId: 'thread-1', text: 'secret' }));
      }
      assert.doesNotThrow(() => buttons[0].onClick());
      const status = await commands.get('bot-glance.status').handler();
      assert.equal(status.connected, false);
      const ping = await commands.get('bot-glance.ping').handler();
      assert.equal(ping.ok, false);
    } finally {
      plugin.dispose();
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('服务端关闭后自动降级并在 dispose 后停止重连', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-alma-plugin-drop-'));
  const socketPath = path.join(dir, 'bot.sock');
  const server = await startDriverServer(socketPath);
  const { context, tools, commands } = createMockContext();
  const plugin = await withSocketEnv(socketPath, () => activate(context));
  try {
    await waitConnected(commands);
    await server.close();
    await new Promise((resolve) => setTimeout(resolve, 50));
    const result = await tools.get('bot-glance.pet_notify').execute({ message: 'after close' });
    assert.equal(result.delivered, false);
    assert.match(result.note, /not connected/);
  } finally {
    plugin.dispose();
    rmSync(dir, { recursive: true, force: true });
  }
});
