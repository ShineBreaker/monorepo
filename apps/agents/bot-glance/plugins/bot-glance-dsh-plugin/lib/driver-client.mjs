// 统一的 BOT Glance 驱动协议 v1 客户端（Node / Bun，零第三方依赖）。
//
// 这是本仓库里唯一的协议客户端实现：`plugins/bot-glance-alma-plugin/driver-client.mjs` 与
// `plugins/bot-glance-dsh-plugin/lib/driver-client.mjs` 是它的逐字节副本（两个插件的安装位置
// 互不可见，无法跨包引用）；`scripts/check-driver-client.mjs` 在 `just code-arch` 里强制三份
// 文件一致，改动请改这一份再复制。
//
// 传输：`$XDG_RUNTIME_DIR/bot-glance.sock`（`0600`）上的 NDJSON v1，一行一个 JSON 对象。
// 连接策略：按需连接 + 失败退避重连，任何方法都不会抛未捕获异常，也不阻塞调用方进程退出。

import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

export const PROTOCOL_VERSION = 1;
export const SOCKET_ENV = 'BOT_GLANCE_SOCKET';
export const SOCKET_NAME = 'bot-glance.sock';
/** 单帧上限：与服务端 `MAX_FRAME_BYTES` 保持一致。 */
export const MAX_FRAME_BYTES = 8192;
/** 单条请求等待响应的默认超时。 */
export const REQUEST_TIMEOUT_MS = 2000;
const RECONNECT_BASE_MS = 250;
const RECONNECT_MAX_MS = 5000;
const MAX_PENDING = 32;

const OFFLINE = 'offline';

/** 解析驱动 socket 路径：环境变量覆盖 > `$XDG_RUNTIME_DIR` > 系统临时目录。 */
export function resolveSocketPath(env = process.env) {
  const override = env && env[SOCKET_ENV];
  if (typeof override === 'string' && override.trim() !== '') return override.trim();
  const runtime = env && env.XDG_RUNTIME_DIR;
  const base = typeof runtime === 'string' && runtime.trim() !== '' ? runtime.trim() : os.tmpdir();
  return path.join(base, SOCKET_NAME);
}

/** 按 code point 截断文本，避免切断 UTF-16 代理对。 */
export function truncateText(value, maxLength) {
  const characters = Array.from(String(value ?? ''));
  if (characters.length <= maxLength) return characters.join('');
  return characters.slice(0, maxLength).join('');
}

function offlineError(message, code = OFFLINE) {
  return { ok: false, error: { code, message } };
}

function prune(payload) {
  const out = {};
  for (const [key, value] of Object.entries(payload)) {
    if (value !== undefined) out[key] = value;
  }
  return out;
}

function safeError(error) {
  if (error && typeof error === 'object') {
    if (typeof error.code === 'string' && error.code !== '') return error.code;
    if (typeof error.message === 'string' && error.message !== '') {
      return truncateText(error.message, 160);
    }
  }
  return 'socket error';
}

/** 驱动协议客户端：请求/响应 + 事件订阅，按需连接并自动退避重连。 */
export class DriverClient {
  constructor(socketPath = resolveSocketPath(), options = {}) {
    this.socketPath = socketPath;
    this.logger = options.logger ?? null;
    this.timeoutMs = Number.isFinite(options.timeoutMs) ? options.timeoutMs : REQUEST_TIMEOUT_MS;
    this.socket = null;
    this.connected = false;
    this.disposed = false;
    this.wantConnection = false;
    this.reconnectTimer = null;
    this.backoffMs = RECONNECT_BASE_MS;
    this.reconnectAttempts = 0;
    this.lastError = '';
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.buffer = '';
    this.requestsSent = 0;
    this.responsesReceived = 0;
    this.eventsReceived = 0;
    this.hello = null;
    this.state = null;
  }

  connect() {
    if (this.disposed) return;
    this.wantConnection = true;
    if (this.connected || this.socket !== null) return;
    let socket;
    try {
      socket = net.createConnection(this.socketPath);
    } catch (error) {
      this.lastError = safeError(error);
      this.scheduleReconnect();
      return;
    }
    this.socket = socket;
    if (typeof socket.setNoDelay === 'function') socket.setNoDelay(true);
    if (typeof socket.unref === 'function') socket.unref();
    socket.setEncoding('utf8');
    socket.on('connect', () => {
      if (this.socket !== socket) return;
      this.connected = true;
      this.backoffMs = RECONNECT_BASE_MS;
      this.reconnectAttempts = 0;
      this.lastError = '';
      this.buffer = '';
    });
    socket.on('data', (chunk) => {
      if (this.socket !== socket) return;
      this.consume(chunk);
    });
    socket.on('error', (error) => {
      if (this.socket !== socket) return;
      this.connected = false;
      this.lastError = safeError(error);
    });
    socket.on('close', () => {
      if (this.socket === socket) {
        this.socket = null;
        this.connected = false;
        this.buffer = '';
        this.failPending('connection to BOT Glance closed');
      }
      if (!this.disposed && this.wantConnection) this.scheduleReconnect();
    });
  }

  scheduleReconnect() {
    if (this.disposed || this.reconnectTimer !== null) return;
    const delay = this.backoffMs;
    this.backoffMs = Math.min(
      RECONNECT_MAX_MS,
      Math.max(RECONNECT_BASE_MS, this.backoffMs * 2),
    );
    this.reconnectAttempts += 1;
    const timer = setTimeout(() => {
      if (this.reconnectTimer === timer) this.reconnectTimer = null;
      if (!this.disposed && this.wantConnection) this.connect();
    }, delay);
    if (typeof timer.unref === 'function') timer.unref();
    this.reconnectTimer = timer;
  }

  failPending(reason) {
    for (const [id, entry] of this.pending) {
      clearTimeout(entry.timer);
      entry.resolve(offlineError(reason));
      this.pending.delete(id);
    }
  }

  consume(chunk) {
    this.buffer += chunk;
    let index;
    while ((index = this.buffer.indexOf('\n')) >= 0) {
      const line = this.buffer.slice(0, index).trim();
      this.buffer = this.buffer.slice(index + 1);
      if (line === '') continue;
      if (line.length > MAX_FRAME_BYTES) {
        this.lastError = 'frame too large';
        continue;
      }
      let frame;
      try {
        frame = JSON.parse(line);
      } catch {
        this.lastError = 'invalid frame';
        continue;
      }
      this.dispatch(frame);
    }
    if (this.buffer.length > MAX_FRAME_BYTES) {
      // 服务端上限与服务端一致；超长未换行的残帧直接掐断连接，避免无界缓存。
      this.lastError = 'frame too large';
      this.buffer = '';
      try {
        this.socket?.destroy();
      } catch {
        // 已关闭时忽略
      }
    }
  }

  dispatch(frame) {
    if (!frame || typeof frame !== 'object') return;
    if (frame.type === 'response') {
      this.responsesReceived += 1;
      const entry = this.pending.get(frame.id);
      if (!entry) return;
      clearTimeout(entry.timer);
      this.pending.delete(frame.id);
      entry.resolve(
        frame.ok
          ? { ok: true, result: frame.result ?? {} }
          : { ok: false, error: frame.error ?? { code: 'internal', message: 'unknown error' } },
      );
      return;
    }
    this.eventsReceived += 1;
    if (frame.type === 'hello') this.hello = frame;
    if (frame.type === 'state') this.state = frame.state ?? null;
    const handlers = this.listeners.get(frame.type);
    if (handlers) {
      for (const handler of [...handlers]) {
        try {
          handler(frame);
        } catch (error) {
          this.logger?.warn?.(`bot-glance driver handler failed: ${safeError(error)}`);
        }
      }
    }
  }

  /** 订阅事件（`hello` / `state` / `menu_click` / `lock_revoked`），返回取消订阅函数。 */
  on(type, handler) {
    if (typeof handler !== 'function') return () => {};
    const set = this.listeners.get(type) ?? new Set();
    set.add(handler);
    this.listeners.set(type, set);
    return () => {
      const current = this.listeners.get(type);
      if (!current) return;
      current.delete(handler);
      if (current.size === 0) this.listeners.delete(type);
    };
  }

  /** 发一条请求并等待同 `id` 的响应；未连接时立刻返回 `offline` 错误对象。 */
  request(type, payload = {}, options = {}) {
    if (this.disposed) return Promise.resolve(offlineError('driver client is disposed'));
    if (!this.connected || this.socket === null || !this.socket.writable) {
      this.connect();
      return Promise.resolve(offlineError('BOT Glance desktop pet is not connected'));
    }
    if (this.pending.size >= MAX_PENDING) {
      return Promise.resolve(offlineError('too many pending requests', 'busy'));
    }
    const id = `r${this.nextId}`;
    this.nextId += 1;
    const line = `${JSON.stringify({ v: PROTOCOL_VERSION, id, type, ...prune(payload) })}\n`;
    if (line.length > MAX_FRAME_BYTES) {
      return Promise.resolve(offlineError('frame exceeds the protocol limit', 'invalid_field'));
    }
    const timeoutMs = Number.isFinite(options.timeoutMs) ? options.timeoutMs : this.timeoutMs;
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        if (!this.pending.delete(id)) return;
        resolve(offlineError('BOT Glance did not answer in time', 'timeout'));
      }, timeoutMs);
      if (typeof timer.unref === 'function') timer.unref();
      this.pending.set(id, { resolve, timer });
      try {
        this.socket.write(line);
        this.requestsSent += 1;
      } catch (error) {
        clearTimeout(timer);
        this.pending.delete(id);
        this.lastError = safeError(error);
        resolve(offlineError('could not write to the BOT Glance socket'));
      }
    });
  }

  say(text, options = {}) {
    return this.request('say', {
      text,
      image: options.image,
      duration_ms: options.durationMs,
      anim: options.anim,
      lock: options.lock,
    });
  }

  /** 提醒条 Toast（不是系统通知）：`level` 取值 `info|success|warning|error`。 */
  notify(title, text, options = {}) {
    return this.request('notify', { title, text, level: options.level });
  }

  express(reaction) {
    return this.request('express', { reaction });
  }

  anim(name, options = {}) {
    return this.request('anim', { name, once: options.once, lock: options.lock });
  }

  sleep(options = {}) {
    return this.request('sleep', { lock: options.lock });
  }

  wake() {
    return this.request('wake');
  }

  position(x, y) {
    return this.request('position', { x, y });
  }

  throw(vx, vy) {
    return this.request('throw', { vx, vy });
  }

  /**
   * 外部写入桌宠工作态；`state: null` 清空。
   * `state` 取值 `thinking|working|result|waiting|success|error`。
   */
  workStatus(options = {}) {
    const state = Object.prototype.hasOwnProperty.call(options, 'state') ? options.state : null;
    return this.request('work_status', {
      state,
      task: options.task,
      title: options.title,
      backend: options.backend,
      bot_id: options.botId,
      conversation_id: options.conversationId,
      steps: options.steps,
    });
  }

  /** 注册（或清空，`items` 为空）本 owner 的第三方菜单项。 */
  menu(owner, items = []) {
    return this.request('menu', { owner, items });
  }

  lock(options = {}) {
    return this.request('lock', { label: options.label, ttl_ms: options.ttlMs });
  }

  lockRelease() {
    return this.request('lock_release');
  }

  stateSnapshot() {
    return this.request('state');
  }

  status() {
    return {
      connected: this.connected,
      socketPath: this.socketPath,
      requestsSent: this.requestsSent,
      responsesReceived: this.responsesReceived,
      eventsReceived: this.eventsReceived,
      reconnectAttempts: this.reconnectAttempts,
      lastError: this.lastError,
      protocol: this.hello?.protocol ?? null,
      lock: this.state?.lock ?? null,
    };
  }

  dispose() {
    this.disposed = true;
    this.wantConnection = false;
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    const socket = this.socket;
    this.socket = null;
    this.connected = false;
    this.failPending('driver client disposed');
    if (socket) {
      try {
        socket.removeAllListeners();
        socket.destroy();
      } catch {
        // 已关闭或已销毁时忽略
      }
    }
  }
}
