// DS-Bot 本地 API 的端点/token 发现与 bot 列表读取：与 Rust 侧 ds_bot.rs 保持同一套顺序。
// 仅由宿主路由使用；token 不离开服务端，返回给浏览器的只有 bot 摘要或错误码。

import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

export const ENDPOINT_ENV = 'DS_BOT_API_ENDPOINT';
export const TOKEN_ENV = 'DS_BOT_API_TOKEN';
const DEFAULT_TIMEOUT_MS = 4000;

function isLocalHttp(value) {
  try {
    const url = new URL(value);
    const host = url.hostname;
    return (
      url.protocol === 'http:' &&
      (host === '127.0.0.1' || host === 'localhost' || host === '[::1]' || host === '::1')
    );
  } catch {
    return false;
  }
}

function normalizeLocalHttp(value) {
  const trimmed = String(value ?? '').trim().replace(/\/+$/, '');
  return trimmed !== '' && isLocalHttp(trimmed) ? trimmed : null;
}

function expandHome(value, homeDirectory) {
  const text = String(value ?? '').trim();
  if (text === '~') return homeDirectory || text;
  if (text.startsWith('~/') && homeDirectory) return join(homeDirectory, text.slice(2));
  return text;
}

export function candidateHomes(config, env = process.env, homeDirectory = homedir()) {
  const homes = [];
  const push = value => {
    if (typeof value !== 'string' || value.trim() === '') return;
    const path = expandHome(value, homeDirectory);
    if (path !== '' && !homes.includes(path)) homes.push(path);
  };
  push(config?.dsh?.home);
  push(env?.DSH_HOME);
  if (homeDirectory) {
    push(join(homeDirectory, '.local', 'share', 'dsh'));
    push(join(homeDirectory, '.dsh'));
    push(join(homeDirectory, '.ds-bot'));
  }
  return homes;
}

function discoverEndpointFile(homes) {
  let invalid = false;
  for (const home of homes) {
    let parsed;
    try {
      parsed = JSON.parse(readFileSync(join(home, 'bot', 'api-endpoint.json'), 'utf8'));
    } catch {
      continue;
    }
    if (!parsed || typeof parsed.baseUrl !== 'string') continue;
    const baseUrl = normalizeLocalHttp(parsed.baseUrl);
    if (baseUrl !== null) return { ok: true, baseUrl };
    invalid = true;
  }
  return { ok: false, code: invalid ? 'endpoint_invalid' : 'endpoint_missing' };
}

/** 按 配置 → DS_BOT_API_ENDPOINT → 候选 api-endpoint.json 解析端点，再解析 token。 */
export function resolveDsBotConnection(config, env = process.env, options = {}) {
  const configuredEndpoint = String(config?.pet?.ds_bot_endpoint ?? '').trim();
  const envEndpoint = String(env?.[ENDPOINT_ENV] ?? '').trim();
  let baseUrl;
  if (configuredEndpoint !== '') {
    baseUrl = normalizeLocalHttp(configuredEndpoint);
    if (baseUrl === null) return { ok: false, code: 'endpoint_invalid' };
  } else if (envEndpoint !== '') {
    baseUrl = normalizeLocalHttp(envEndpoint);
    if (baseUrl === null) return { ok: false, code: 'endpoint_invalid' };
  } else {
    const discovered = discoverEndpointFile(
      candidateHomes(config, env, options.homeDirectory ?? homedir()),
    );
    if (!discovered.ok) return discovered;
    baseUrl = discovered.baseUrl;
  }

  const configuredToken = String(config?.pet?.ds_bot_token ?? '').trim();
  const envToken = String(env?.[TOKEN_ENV] ?? '').trim();
  const token = configuredToken !== '' ? configuredToken : envToken;
  if (token === '') return { ok: false, code: 'token_missing' };
  return { ok: true, baseUrl, token };
}

/** 读取 `GET /v1/bots`；只返回 bot 摘要，不把 token 交给浏览器。 */
export async function fetchDsBotBots(connection, fetchImpl = globalThis.fetch, options = {}) {
  if (typeof fetchImpl !== 'function') return { ok: false, code: 'fetch_unavailable' };
  const timeoutMs =
    Number.isFinite(options.timeoutMs) && options.timeoutMs > 0
      ? options.timeoutMs
      : DEFAULT_TIMEOUT_MS;
  const signal =
    typeof AbortSignal?.timeout === 'function' ? AbortSignal.timeout(timeoutMs) : undefined;
  let response;
  try {
    response = await fetchImpl(`${connection.baseUrl}/v1/bots`, {
      method: 'GET',
      headers: { authorization: `Bearer ${connection.token}`, accept: 'application/json' },
      signal,
    });
  } catch {
    return { ok: false, code: 'network' };
  }
  if (!response || response.ok !== true) {
    return {
      ok: false,
      code: 'http_status',
      status: response && Number.isInteger(response.status) ? response.status : 0,
    };
  }
  let data;
  try {
    data = await response.json();
  } catch {
    return { ok: false, code: 'invalid_response' };
  }
  if (!data || !Array.isArray(data.bots)) return { ok: false, code: 'invalid_response' };
  const bots = data.bots
    .filter(bot => bot && typeof bot.id === 'string' && bot.id !== '')
    .map(bot => ({
      id: bot.id,
      name: typeof bot.name === 'string' ? bot.name : '',
      role: typeof bot.role === 'string' ? bot.role : '',
      busy: bot.busy === true,
      isMain: bot.isMain === true,
    }));
  return { ok: true, bots };
}

export async function loadDsBotBots(config, options = {}) {
  const connection = resolveDsBotConnection(config, options.env ?? process.env, options);
  if (!connection.ok) return connection;
  return fetchDsBotBots(connection, options.fetch ?? globalThis.fetch, options);
}

export function dsBotErrorKey(code) {
  return `host.dsbot.${code}`;
}
