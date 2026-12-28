// BOT Glance 的 DSH 插件宿主入口。
//
// 宿主半侧（Node）接在 bot-glance 的统一驱动协议上（`docs/bot-glance/DRIVER.md`）：
// `say` / `notify` / `express` / `workStatus` 直接驱动桌面伴侣，`on('menu_click')` 与
// `on('lock_revoked')` 订阅事件。浏览器端的外观与设置壳适配仍在 lib/client.js 里，两者互不依赖。

import { DriverClient, resolveSocketPath } from './driver-client.mjs';

export const name = 'bot-glance-dsh-plugin';
export { DriverClient, resolveSocketPath };

/** 协议元数据里的后端标识；协议本身不认识任何后端。 */
export const DRIVER_BACKEND = 'dsh';

let active = null;

function clientFor(logger = null) {
  if (active === null) {
    active = new DriverClient(resolveSocketPath(process.env), { logger });
    active.connect();
  }
  return active;
}

/** 当前宿主驱动客户端；还没用过时为 `null`。 */
export function driverClient() {
  return active;
}

/** 关闭当前宿主驱动客户端（插件卸载与测试收尾共用）。 */
export function disposeDriver() {
  if (active === null) return;
  active.dispose();
  active = null;
}

/** 在桌宠气泡里说话（可选本地表情包名）。 */
export function say(text, options = {}) {
  return clientFor().say(text, options);
}

/** 在提醒条里发一条提示（不是系统通知）：`level` 取值 `info|success|warning|error`。 */
export function notify(title, text, options = {}) {
  return clientFor().notify(title, text, options);
}

/** 触发一次桌宠表情/动作：`happy|sleepy|curious|alert|celebrate`。 */
export function express(reaction) {
  return clientFor().express(reaction);
}

/** 写入桌宠工作态；`state: null` 清空，`steps` 为可选的只读任务清单。 */
export function workStatus(options = {}) {
  return clientFor().workStatus({
    state: Object.prototype.hasOwnProperty.call(options, 'state') ? options.state : null,
    task: options.task,
    title: options.title,
    backend: options.backend ?? DRIVER_BACKEND,
    botId: options.botId,
    conversationId: options.conversationId,
    steps: options.steps,
  });
}

/** 订阅驱动事件（`state` / `menu_click` / `lock_revoked`），返回取消订阅函数。 */
export function on(type, handler) {
  return clientFor().on(type, handler);
}

export function apply(ctx) {
  const logger = ctx?.logger ?? null;
  const start = () => {
    const client = clientFor(logger);
    client.connect();
    return () => {
      if (active !== client) return;
      client.dispose();
      active = null;
    };
  };
  if (typeof ctx?.effect === 'function') {
    ctx.effect(start, 'bot-glance: driver client');
  } else {
    start();
  }
}
