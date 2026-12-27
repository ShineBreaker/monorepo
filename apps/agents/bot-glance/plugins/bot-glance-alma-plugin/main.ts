// bot-glance Desktop Pet Bridge —— Alma 插件（零第三方依赖，仅使用 Node/Bun 标准库）。
//
// 职责：
// 1. 向 Alma Bot 暴露两个 AI Tool：`pet_notify`、`pet_express`，经本地 Unix Socket 把
//    宠物指令发给 bot-glance daemon；
// 2. 订阅 Alma 聊天/工具/线程生命周期事件并转发精简、脱敏的状态事件（不发送正文、参数或凭据）；
// 3. 注册聊天栏工具栏按钮与状态查询命令，供用户查看桥接连通状态。
//
// 连接采用非阻塞按需/自动退避重连：桌宠未启动时只记录状态与退避重试，绝不抛未捕获异常。

import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

export const PLUGIN_ID = 'bot-glance';
export const SOCKET_ENV = 'BOT_GLANCE_ALMA_SOCKET';
export const SOCKET_NAME = 'bot-glance-alma.sock';
export const MAX_MESSAGE_LENGTH = 200;
const RECONNECT_BASE_MS = 250;
const RECONNECT_MAX_MS = 5000;

export const TOOLBAR_ICON =
  '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><circle cx="6" cy="7" r="1.6"/><circle cx="12" cy="5" r="1.6"/><circle cx="18" cy="7" r="1.6"/><path d="M7 16.5c1.2-2.3 3-3.5 5-3.5s3.8 1.2 5 3.5"/></svg>';

export const HOOK_EVENTS = Object.freeze([
  'chat.message.willSend',
  'chat.message.didReceive',
  'tool.didExecute',
  'tool.onError',
  'thread.activated',
  'chat.subagent.didComplete',
  'app.willQuit',
]);

export const PET_NOTIFY_MOODS = Object.freeze(['info', 'success', 'warning', 'celebrate']);
export const PET_EXPRESS_REACTIONS = Object.freeze(['happy', 'sleepy', 'curious', 'alert', 'celebrate']);

/** 统一解析本地桥接 Socket 路径：环境变量覆盖 > $XDG_RUNTIME_DIR > 系统临时目录。 */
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

function safeError(error) {
  if (error && typeof error === 'object') {
    if (typeof error.code === 'string' && error.code !== '') return error.code;
    if (typeof error.message === 'string' && error.message !== '') {
      return truncateText(error.message, 160);
    }
  }
  return 'socket error';
}

function cleanIdentifier(value, maxLength = 128) {
  if (typeof value !== 'string') return undefined;
  const trimmed = value.trim();
  if (trimmed === '') return undefined;
  const cleaned = trimmed.replace(/[\u0000-\u001f\u007f]/g, '');
  const bounded = truncateText(cleaned, maxLength).trim();
  return bounded === '' ? undefined : bounded;
}

/** 只提取白名单里的安全标识字段，绝不转发正文、提示词、工具参数或凭据。 */
export function sanitizeHookData(input) {
  const data = {};
  if (input === null || typeof input !== 'object') return data;
  const threadId =
    cleanIdentifier(input.threadId) ||
    cleanIdentifier(input.thread?.id) ||
    cleanIdentifier(input.context?.threadId) ||
    cleanIdentifier(input.payload?.threadId);
  if (threadId) data.threadId = threadId;
  const botId = cleanIdentifier(input.botId) || cleanIdentifier(input.bot?.id);
  if (botId) data.botId = botId;
  const rawTool = input.toolName ?? input.tool ?? input.toolCall?.name;
  const toolName =
    typeof rawTool === 'string'
      ? cleanIdentifier(rawTool, 64)
      : rawTool && typeof rawTool === 'object'
        ? cleanIdentifier(rawTool.name, 64)
        : undefined;
  if (toolName) data.toolName = toolName;
  const subagentId =
    cleanIdentifier(input.context?.taskId, 64) || cleanIdentifier(input.taskId, 64);
  if (subagentId) data.subagentId = subagentId;
  return data;
}

/** 本地 NDJSON 桥接客户端：非阻塞连接、自动退避重连、dispose 彻底清理。 */
export class PetBridge {
  constructor(socketPath, logger = null) {
    this.socketPath = socketPath;
    this.logger = logger;
    this.socket = null;
    this.connected = false;
    this.disposed = false;
    this.wantConnection = false;
    this.reconnectTimer = null;
    this.backoffMs = RECONNECT_BASE_MS;
    this.reconnectAttempts = 0;
    this.eventsForwarded = 0;
    this.lastError = '';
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
    socket.on('connect', () => {
      if (this.socket !== socket) return;
      this.connected = true;
      this.backoffMs = RECONNECT_BASE_MS;
      this.reconnectAttempts = 0;
      this.lastError = '';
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

  send(payload) {
    if (this.disposed) return false;
    if (this.connected && this.socket !== null && this.socket.writable) {
      try {
        const line = `${JSON.stringify(payload)}\n`;
        this.socket.write(line);
        return true;
      } catch (error) {
        this.lastError = safeError(error);
        this.connected = false;
      }
    }
    if (!this.connected) this.connect();
    return false;
  }

  emitHookEvent(eventName, input) {
    if (!HOOK_EVENTS.includes(eventName)) return false;
    const delivered = this.send({
      type: 'hook_event',
      event: eventName,
      data: sanitizeHookData(input),
    });
    if (delivered) this.eventsForwarded += 1;
    return delivered;
  }

  status() {
    return {
      connected: this.connected,
      socketPath: this.socketPath,
      eventsForwarded: this.eventsForwarded,
      reconnectAttempts: this.reconnectAttempts,
      lastError: this.lastError,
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

function buildTools(bridge) {
  return {
    pet_notify: {
      description:
        'Show a short notification bubble (up to 200 characters) on the BOT Glance desktop pet.',
      parameters: {
        type: 'object',
        properties: {
          message: {
            type: 'string',
            minLength: 1,
            maxLength: MAX_MESSAGE_LENGTH,
            description: 'Notification text shown in the desktop pet bubble.',
          },
          mood: {
            type: 'string',
            enum: [...PET_NOTIFY_MOODS],
            description: 'Optional mood for the bubble.',
          },
        },
        required: ['message'],
      },
      execute: async (args) => {
        const raw = typeof args?.message === 'string' ? args.message.trim() : '';
        if (raw === '') {
          return { delivered: false, note: 'message is required' };
        }
        const truncated = Array.from(raw).length > MAX_MESSAGE_LENGTH;
        const message = truncateText(raw, MAX_MESSAGE_LENGTH);
        const mood = PET_NOTIFY_MOODS.includes(args?.mood) ? args.mood : 'info';
        const delivered = bridge.send({
          type: 'pet_directive',
          action: 'notify',
          message,
          mood,
        });
        if (!delivered) {
          return { delivered: false, note: 'BOT Glance desktop pet is not connected' };
        }
        return {
          delivered: true,
          note: truncated ? 'sent (message truncated to 200 characters)' : 'sent',
        };
      },
    },
    pet_express: {
      description:
        'Trigger a BOT Glance desktop pet reaction/expression with an optional caption.',
      parameters: {
        type: 'object',
        properties: {
          reaction: {
            type: 'string',
            enum: [...PET_EXPRESS_REACTIONS],
            description: 'Expression / action for the desktop pet.',
          },
          text: {
            type: 'string',
            maxLength: MAX_MESSAGE_LENGTH,
            description: 'Optional short caption shown with the expression.',
          },
        },
        required: ['reaction'],
      },
      execute: async (args) => {
        const reaction =
          typeof args?.reaction === 'string' ? args.reaction.trim().toLowerCase() : '';
        if (!PET_EXPRESS_REACTIONS.includes(reaction)) {
          return {
            delivered: false,
            note: 'reaction must be one of happy, sleepy, curious, alert, celebrate',
          };
        }
        const payload = { type: 'pet_directive', action: 'express', reaction };
        if (typeof args?.text === 'string' && args.text.trim() !== '') {
          payload.text = truncateText(args.text.trim(), MAX_MESSAGE_LENGTH);
        }
        const delivered = bridge.send(payload);
        return {
          delivered,
          note: delivered ? 'sent' : 'BOT Glance desktop pet is not connected',
        };
      },
    },
  };
}

export async function activate(context) {
  const bridge = new PetBridge(resolveSocketPath(process.env), context?.logger ?? null);
  const disposables = [];
  const track = (disposable) => {
    if (disposable && typeof disposable.dispose === 'function') {
      disposables.push(disposable);
    }
    return disposable;
  };

  bridge.connect();

  const tools = buildTools(bridge);
  for (const [toolId, tool] of Object.entries(tools)) {
    track(context.tools.register(toolId, tool));
  }

  track(
    context.commands.register('ping', {
      title: 'BOT Glance: Ping Pet',
      description: 'Check the local BOT Glance desktop pet bridge connection.',
      handler: async () => {
        if (!bridge.connected) bridge.connect();
        const status = bridge.status();
        return { ok: status.connected, ...status };
      },
    }),
  );

  track(
    context.commands.register('status', {
      title: 'BOT Glance: Pet Bridge Status',
      description: 'Report BOT Glance bridge connection details and forwarded event count.',
      handler: async () => bridge.status(),
    }),
  );

  if (context.ui && typeof context.ui.createToolbarButton === 'function') {
    track(
      context.ui.createToolbarButton({
        id: 'pet-status',
        icon: TOOLBAR_ICON,
        tooltip: 'BOT Glance desktop pet bridge',
        onClick: () => {
          if (!bridge.connected) bridge.connect();
          const status = bridge.status();
          try {
            context.ui.showNotification?.(
              status.connected
                ? 'BOT Glance desktop pet connected'
                : 'BOT Glance desktop pet not connected',
              { type: status.connected ? 'success' : 'info' },
            );
          } catch {
            // 通知失败不影响桥接本身
          }
          return status;
        },
      }),
    );
  }

  for (const eventName of HOOK_EVENTS) {
    track(
      context.events.on(eventName, (input) => {
        try {
          bridge.emitHookEvent(eventName, input);
        } catch {
          // 事件转发失败（例如 socket 断开）绝不影响 Alma 主流程
        }
      }),
    );
  }

  let disposed = false;
  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      for (const disposable of disposables.splice(0).reverse()) {
        try {
          disposable.dispose();
        } catch {
          // 单个清理失败不妨碍其余资源释放
        }
      }
      bridge.dispose();
    },
  };
}
