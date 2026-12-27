// 把 DSH 的启动入口 URL 自动同步到 dsh-glance 的 launch-url 凭据文件。

import { join } from 'node:path';
import { atomicWrite, resolveConfigDirectory } from './config-file.js';

const BASE64URL = /^[A-Za-z0-9_-]+$/;

/** 凭据文件与 config.toml 同目录：`launch-url`。 */
export function resolveLaunchUrlPath(env = process.env, options = {}) {
  const directory = resolveConfigDirectory(env, options);
  if (!directory.ok) return directory;
  return { ok: true, path: join(directory.directory, 'launch-url') };
}

/**
 * 从 `webserver/entry-url` 收集到的入口里挑出 DSH 的登录入口：origin 与路径必须和
 * 服务的基址一致，查询参数只能有恰好一个非空 token（与 Rust 的 parse_launch_url 同规则），
 * 没有 userinfo 或 fragment。挑不出来时返回 undefined，不写任何东西。
 */
export function selectLaunchUrl(baseUrl, entries) {
  if (typeof baseUrl !== 'string' || !Array.isArray(entries)) return undefined;
  let root;
  try {
    root = new URL(baseUrl);
  } catch {
    return undefined;
  }
  for (const entry of entries) {
    if (entry === null || typeof entry !== 'object' || typeof entry.url !== 'string') continue;
    let url;
    try {
      url = new URL(entry.url);
    } catch {
      continue;
    }
    if (url.origin !== root.origin || url.pathname !== root.pathname) continue;
    if (url.username !== '' || url.password !== '' || url.hash !== '') continue;
    const keys = [...url.searchParams.keys()];
    if (keys.length !== 1 || keys[0] !== 'token') continue;
    const token = url.searchParams.get('token');
    if (!token || !BASE64URL.test(token)) continue;
    return url.href;
  }
  return undefined;
}

/**
 * 写入 0600 的 launch-url（同目录临时文件 + rename）。文件里只有 URL 与换行，
 * 与 Rust 的 save_launch_url_to_path 格式一致。
 */
export async function syncLaunchUrl(baseUrl, entries, options = {}) {
  const url = selectLaunchUrl(baseUrl, entries);
  if (url === undefined) return { ok: false, reason: 'no-entry' };
  const env = options.env ?? process.env;
  const target = resolveLaunchUrlPath(env, { locale: options.locale });
  if (!target.ok) return { ok: false, reason: 'no-config-dir', message: target.message };
  await atomicWrite(target.path, `${url}\n`);
  return { ok: true, path: target.path };
}

/**
 * `webserver/entry-url` 的同步监听器。其他插件（例如认证提供者）可能在我们之后才把
 * 带 token 的入口追加进 entries，所以等这一轮同步回调全部结束后的微任务里再挑选和写盘。
 */
export function createLaunchUrlSync(options = {}) {
  const env = options.env ?? process.env;
  return (baseUrl, entries) => {
    queueMicrotask(() => {
      void syncLaunchUrl(baseUrl, entries, { env }).catch((error) => {
        options.onError?.(error);
      });
    });
  };
}
