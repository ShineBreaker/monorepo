import test from 'node:test';
import assert from 'node:assert/strict';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { mkdtempSync, rmSync } from 'node:fs';

import * as host from '../lib/index.js';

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
          socket.write(
            `${JSON.stringify({ v: 1, type: 'response', id: frame.id, ok: true, result: { delivered: true } })}\n`,
          );
        }
      }
    });
    socket.on('error', () => {});
    socket.write(`${JSON.stringify({ v: 1, type: 'hello', protocol: 1 })}\n`);
    socket.write(
      `${JSON.stringify({ v: 1, type: 'state', state: { companion: 'pet', pets: [], lock: null } })}\n`,
    );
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
      throw new Error(`timed out waiting for socket frame; received=${JSON.stringify(received)}`);
    },
    async close() {
      for (const socket of sockets) socket.destroy();
      await new Promise((resolve) => server.close(() => resolve()));
    },
  };
}

async function waitConnected(timeoutMs = 2000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const client = host.driverClient();
    if (client?.connected) return client;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error('timed out waiting for the DSH host driver client');
}

async function withSocketEnv(socketPath, fn) {
  const previous = process.env.BOT_GLANCE_SOCKET;
  process.env.BOT_GLANCE_SOCKET = socketPath;
  try {
    return await fn();
  } finally {
    if (previous === undefined) delete process.env.BOT_GLANCE_SOCKET;
    else process.env.BOT_GLANCE_SOCKET = previous;
    host.disposeDriver();
  }
}

test('宿主插件导出名称与统一驱动客户端入口', () => {
  assert.equal(host.name, 'bot-glance-dsh-plugin');
  assert.equal(host.DRIVER_BACKEND, 'dsh');
  for (const exportName of ['apply', 'say', 'notify', 'express', 'workStatus', 'on', 'driverClient', 'disposeDriver']) {
    assert.equal(typeof host[exportName], 'function', `missing export ${exportName}`);
  }
  assert.equal(typeof host.DriverClient, 'function');
  assert.equal(typeof host.resolveSocketPath, 'function');
});

test('宿主半侧经真实 socket 发送 say/notify/express/work_status', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-dsh-host-'));
  const socketPath = path.join(dir, 'bot-glance.sock');
  const server = await startDriverServer(socketPath);
  try {
    await withSocketEnv(socketPath, async () => {
      const disposables = [];
      const ctx = {
        logger: { warn() {}, info() {} },
        effect(factory, label) {
          assert.equal(label, 'bot-glance: driver client');
          disposables.push(factory());
        },
      };
      host.apply(ctx);
      assert.equal(disposables.length, 1);
      const client = await waitConnected();
      assert.equal(client.socketPath, socketPath);
      assert.equal(client.status().protocol, 1);

      const said = await host.say('来自 DSH 的问候', { image: 'cat-happy' });
      assert.equal(said.ok, true);
      const sayFrame = await server.waitFor((frame) => frame.type === 'say');
      assert.equal(sayFrame.text, '来自 DSH 的问候');
      assert.equal(sayFrame.image, 'cat-happy');

      const notified = await host.notify('DSH', '会话跑完了', { level: 'success' });
      assert.equal(notified.ok, true);
      const notifyFrame = await server.waitFor((frame) => frame.type === 'notify');
      assert.equal(notifyFrame.title, 'DSH');
      assert.equal(notifyFrame.text, '会话跑完了');
      assert.equal(notifyFrame.level, 'success');

      const expressed = await host.express('happy');
      assert.equal(expressed.ok, true);
      const expressFrame = await server.waitFor((frame) => frame.type === 'express');
      assert.equal(expressFrame.reaction, 'happy');

      const working = await host.workStatus({ state: 'working', task: '翻翻 README' });
      assert.equal(working.ok, true);
      const workFrame = await server.waitFor((frame) => frame.type === 'work_status');
      assert.equal(workFrame.state, 'working');
      assert.equal(workFrame.task, '翻翻 README');
      assert.equal(workFrame.backend, 'dsh');

      const cleared = await host.workStatus({ state: null });
      assert.equal(cleared.ok, true);
      const clearFrame = await server.waitFor(
        (frame) => frame.type === 'work_status' && frame.state === null,
      );
      assert.equal(clearFrame.backend, 'dsh');

      // 事件订阅走同一连接，卸载时一并断开。
      const received = [];
      const off = host.on('lock_revoked', (frame) => received.push(frame));
      assert.equal(typeof off, 'function');
      off();
      disposables[0]();
      assert.equal(host.driverClient(), null);
    });
  } finally {
    await server.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('驱动服务未启动时宿主半侧返回 offline 错误而不抛异常', async () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'bot-glance-dsh-host-offline-'));
  const socketPath = path.join(dir, 'missing.sock');
  try {
    await withSocketEnv(socketPath, async () => {
      const result = await host.say('没人听我说话');
      assert.equal(result.ok, false);
      assert.equal(result.error.code, 'offline');
      const toast = await host.notify('DSH', '会话跑完了');
      assert.equal(toast.ok, false);
      const express = await host.express('happy');
      assert.equal(express.ok, false);
      // 连不上时 apply 依旧不抛错。
      const disposables = [];
      host.apply({
        effect(factory) {
          disposables.push(factory());
        },
      });
      assert.equal(disposables.length, 1);
      assert.doesNotThrow(() => disposables[0]());
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
