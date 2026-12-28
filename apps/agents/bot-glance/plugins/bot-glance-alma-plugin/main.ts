// bot-glance 桌面伴侣桥接 —— Alma 插件（零第三方依赖，仅使用 Node/Bun 标准库）。
//
// 职责：
// 1. 向 Alma Bot 暴露三个 AI Tool：`pet_notify`（桌宠气泡）、`pet_express`（表情 + 可选气泡）、
//    `pet_toast`（提醒条），经统一驱动协议（`docs/bot-glance/DRIVER.md`）发给 bot-glance；
// 2. 订阅 Alma 聊天/工具/线程生命周期事件并转发精简、脱敏的工作态（不发送正文、参数或凭据）；
// 3. 注册聊天栏工具栏按钮与状态查询命令，供用户查看桥接连通状态。
//
// 连接采用非阻塞按需/自动退避重连：桌宠未启动时只记录状态与退避重试，绝不抛未捕获异常。

import { DriverClient, resolveSocketPath, truncateText } from './driver-client.mjs';

export { resolveSocketPath, truncateText };

export const PLUGIN_ID = 'bot-glance';
export const MAX_MESSAGE_LENGTH = 200;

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

/** 协议元数据里的后端标识：协议本身不认识任何后端，这里由插件声明自己是谁。 */
export const DRIVER_BACKEND = 'alma';

function cleanIdentifier(value, maxLength = 128) {
  if (typeof value !== 'string') return undefined;
  const trimmed = value.trim();
  if (trimmed === '') return undefined;
  const cleaned = trimmed.replace(/[\u0000-\u001f\u007f]/g, '');
  const bounded = truncateText(cleaned, maxLength).trim();
  return bounded === '' ? undefined : bounded;
}

/** 认得的清单类工具名（归一后）：`TodoWrite` 与计划更新工具。 */
const PROGRESS_TOOL_NAMES = new Set(['todowrite', 'todo_write', 'update_plan', 'updateplan']);
const PROGRESS_STATUSES = new Set(['pending', 'in_progress', 'completed']);
const MAX_PROGRESS_STEPS = 40;
const MAX_STEP_CONTENT = 80;

function hookToolName(input) {
  const rawTool = input.toolName ?? input.tool ?? input.toolCall?.name;
  return typeof rawTool === 'string'
    ? rawTool
    : rawTool && typeof rawTool === 'object'
      ? rawTool.name
      : undefined;
}

/**
 * 只从清单类工具的参数里取出步骤清单 `[{ content, status }]`。
 *
 * 仅认 `TodoWrite` / `update_plan`：其它工具参数、文件路径、命令、正文与凭据一律不读，
 * 取出的每条也只有步骤文案与状态下发，不带任何额外字段。
 */
export function progressStepsFromHook(input) {
  if (input === null || typeof input !== 'object') return undefined;
  const toolName = hookToolName(input);
  if (typeof toolName !== 'string') return undefined;
  const normalized = toolName.trim().toLowerCase().replace(/[-\s]/g, '_');
  if (!PROGRESS_TOOL_NAMES.has(normalized)) return undefined;
  const args =
    input.input ?? input.arguments ?? input.args ?? input.toolCall?.input ?? input.payload?.input;
  const raw = Array.isArray(args) ? args : args?.todos ?? args?.plan ?? args?.steps ?? args?.items;
  if (!Array.isArray(raw)) return undefined;
  const steps = [];
  for (const item of raw.slice(0, MAX_PROGRESS_STEPS)) {
    if (item === null || typeof item !== 'object') continue;
    const content = cleanIdentifier(
      typeof item.content === 'string' ? item.content : item.step ?? item.title,
      MAX_STEP_CONTENT,
    );
    if (!content) continue;
    const rawStatus =
      typeof item.status === 'string' ? item.status.trim().toLowerCase().replace(/[-\s]/g, '_') : '';
    const status = PROGRESS_STATUSES.has(rawStatus) ? rawStatus : 'pending';
    steps.push({ content, status });
  }
  return raw.length === 0 || steps.length > 0 ? steps : undefined;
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
  const rawTool = hookToolName(input);
  const toolName = typeof rawTool === 'string' ? cleanIdentifier(rawTool, 64) : undefined;
  if (toolName) data.toolName = toolName;
  const subagentId =
    cleanIdentifier(input.context?.taskId, 64) || cleanIdentifier(input.taskId, 64);
  if (subagentId) data.subagentId = subagentId;
  return data;
}

/**
 * Alma 生命周期事件 → 驱动协议 `work_status` 载荷（纯函数）。
 *
 * 不支持的或没有工作态含义的事件返回 `null`。`thread.activated` 与 `app.willQuit`
 * 用 `state: null` 清空外部写入的工作态。
 */
export function hookWorkStatus(eventName, input) {
  if (!HOOK_EVENTS.includes(eventName)) return null;
  const data = sanitizeHookData(input);
  const state = (() => {
    switch (eventName) {
      case 'chat.message.willSend':
        return 'working';
      case 'chat.message.didReceive':
        return 'success';
      case 'tool.didExecute':
        return 'working';
      case 'tool.onError':
        return 'error';
      case 'chat.subagent.didComplete':
        return 'result';
      case 'thread.activated':
      case 'app.willQuit':
        return null;
      default:
        return null;
    }
  })();
  const payload = {
    state,
    backend: DRIVER_BACKEND,
    botId: data.botId ?? data.threadId ?? 'alma',
  };
  if (data.threadId) payload.conversationId = data.threadId;
  // 可选：清单类工具只把步骤清单带出来，其它工具参数一个字段都不发。
  const steps = progressStepsFromHook(input);
  if (steps) payload.steps = steps;
  return payload;
}

function delivery(result) {
  if (result.ok) return { delivered: true };
  return { delivered: false, code: result.error?.code ?? 'internal', note: result.error?.message ?? 'failed' };
}

function buildTools(client) {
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
        const result = await client.say(message);
        const report = delivery(result);
        if (!report.delivered) return report;
        return {
          ...report,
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
        const caption =
          typeof args?.text === 'string' && args.text.trim() !== ''
            ? truncateText(args.text.trim(), MAX_MESSAGE_LENGTH)
            : null;
        // 先弹气泡再播表情：气泡是陪伴文案，表情动画随后接上。
        if (caption !== null) {
          const said = await client.say(caption);
          if (!said.ok) return delivery(said);
        }
        const result = await client.express(reaction);
        return delivery(result);
      },
    },
    pet_toast: {
      description:
        'Show a BOT Glance reminder bar (title + short text) for up to 240 characters. This is an in-app toast, not a system notification.',
      parameters: {
        type: 'object',
        properties: {
          title: {
            type: 'string',
            minLength: 1,
            maxLength: 80,
            description: 'Reminder bar title (for example the thread or task name).',
          },
          text: {
            type: 'string',
            minLength: 1,
            maxLength: 200,
            description: 'Reminder bar body text.',
          },
          level: {
            type: 'string',
            enum: [...PET_NOTIFY_MOODS],
            description: 'Optional notice level.',
          },
        },
        required: ['title', 'text'],
      },
      execute: async (args) => {
        const title = typeof args?.title === 'string' ? args.title.trim() : '';
        const text = typeof args?.text === 'string' ? args.text.trim() : '';
        if (title === '' || text === '') {
          return { delivered: false, note: 'title and text are required' };
        }
        const level = PET_NOTIFY_MOODS.includes(args?.level)
          ? args.level === 'celebrate'
            ? 'success'
            : args.level
          : 'info';
        const result = await client.notify(
          truncateText(title, 80),
          truncateText(text, MAX_MESSAGE_LENGTH),
          { level },
        );
        return delivery(result);
      },
    },
  };
}

export async function activate(context) {
  const client = new DriverClient(resolveSocketPath(process.env), {
    logger: context?.logger ?? null,
  });
  const disposables = [];
  const track = (disposable) => {
    if (disposable && typeof disposable.dispose === 'function') {
      disposables.push(disposable);
    }
    return disposable;
  };

  client.connect();

  const tools = buildTools(client);
  for (const [toolId, tool] of Object.entries(tools)) {
    track(context.tools.register(toolId, tool));
  }

  track(
    context.commands.register('ping', {
      title: 'BOT Glance: Ping Pet',
      description: 'Check the local BOT Glance desktop pet bridge connection.',
      handler: async () => {
        if (!client.connected) client.connect();
        const status = client.status();
        return { ok: status.connected, ...status };
      },
    }),
  );

  track(
    context.commands.register('status', {
      title: 'BOT Glance: Pet Bridge Status',
      description: 'Report BOT Glance bridge connection details and forwarded event count.',
      handler: async () => client.status(),
    }),
  );

  if (context.ui && typeof context.ui.createToolbarButton === 'function') {
    track(
      context.ui.createToolbarButton({
        id: 'pet-status',
        icon: TOOLBAR_ICON,
        tooltip: 'BOT Glance desktop pet bridge',
        onClick: () => {
          if (!client.connected) client.connect();
          const status = client.status();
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
          const payload = hookWorkStatus(eventName, input);
          if (payload) void client.workStatus(payload);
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
      client.dispose();
    },
  };
}
