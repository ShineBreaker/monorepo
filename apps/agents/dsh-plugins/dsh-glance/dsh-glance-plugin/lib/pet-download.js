// 从 npm（经 jsDelivr CDN）直接下载 dsh-pet 的宠物素材到 dsh-glance 自己的数据目录，
// 不安装 dsh-pet 插件，避免 DSH 网页里再出现一只宠物。

import { mkdir, readFile, rename, rm, stat, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { DEFAULT_LOCALE, LocalizedError, localizeError } from './i18n.js';
import { parseJsonc, resolveManagedAssetsDirectory } from './pets.js';

export const DSH_PET_VERSION = '0.4.14';
const INDEX_URL = `https://data.jsdelivr.com/v1/package/npm/dsh-pet@${DSH_PET_VERSION}/flat`;
const CDN_BASE = `https://cdn.jsdelivr.net/npm/dsh-pet@${DSH_PET_VERSION}`;
const CONCURRENCY = 6;
const REQUEST_TIMEOUT_MS = 60_000;

/** 把 jsDelivr `/assets/...` 路径变成安全的相对路径；不合法时返回 null。 */
export function safeAssetRelative(name) {
  const prefix = '/assets/';
  if (typeof name !== 'string' || !name.startsWith(prefix)) return null;
  const rest = name.slice(prefix.length);
  if (rest.length === 0 || rest.includes('\\')) return null;
  const parts = rest.split('/');
  if (parts.some(part => part === '' || part === '.' || part === '..')) return null;
  return parts.join('/');
}

async function isFile(path) {
  try {
    return (await stat(path)).isFile();
  } catch {
    return false;
  }
}

async function isDirectory(path) {
  try {
    return (await stat(path)).isDirectory();
  } catch {
    return false;
  }
}

/** 判断一个素材目录是否已就绪（与 Rust 侧的素材校验口径一致的最低要求）。 */
export async function petAssetsReady(directory) {
  if (typeof directory !== 'string' || directory.length === 0) return false;
  if (!(await isFile(join(directory, 'config.jsonc')))) return false;
  if (!(await isDirectory(join(directory, 'webm')))) return false;
  return true;
}

async function validateStaging(staging) {
  const contents = await readFile(join(staging, 'config.jsonc'), 'utf8');
  const config = parseJsonc(contents);
  if (!config) throw new LocalizedError('host.download.config_unparseable');
  const idle = config?.animations?.idle;
  if (!Array.isArray(idle) || idle.length === 0 || typeof idle[0] !== 'string') {
    throw new LocalizedError('host.download.idle_missing');
  }
  if (!(await isFile(join(staging, 'webm', `${idle[0]}.webm`)))) {
    throw new LocalizedError('host.download.idle_file_missing', { idle: idle[0] });
  }
}

/**
 * 下载并原子替换 dsh-glance 管理的桌宠素材目录。
 * options.fetchImpl / indexUrl / cdnBase 供测试注入；onProgress(done, total)。
 */
export async function downloadPetAssets(env = process.env, options = {}) {
  const fetchImpl = options.fetchImpl ?? globalThis.fetch;
  if (typeof fetchImpl !== 'function') throw new LocalizedError('host.download.fetch_unavailable');
  const indexUrl = options.indexUrl ?? INDEX_URL;
  const cdnBase = (options.cdnBase ?? CDN_BASE).replace(/\/$/, '');
  const resolved = resolveManagedAssetsDirectory(env);
  if (!resolved.ok) throw new LocalizedError(resolved.key ?? 'host.pets.no_data_dir');
  const target = resolved.directory;

  const indexResponse = await fetchImpl(indexUrl, {
    signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
  });
  if (!indexResponse.ok) {
    throw new LocalizedError('host.download.index_failed', { status: indexResponse.status });
  }
  const index = await indexResponse.json();
  const byPath = new Map();
  for (const file of Array.isArray(index?.files) ? index.files : []) {
    const relative = safeAssetRelative(file?.name);
    if (relative === null) continue;
    const size = Number(file?.size);
    byPath.set(relative, { relative, size: Number.isFinite(size) ? size : 0 });
  }
  const entries = [...byPath.values()].sort((a, b) => (a.relative < b.relative ? -1 : 1));
  if (!entries.some(entry => entry.relative === 'config.jsonc')) {
    throw new LocalizedError('host.download.config_entry_missing');
  }

  await mkdir(dirname(target), { recursive: true });
  const suffix = `${process.pid}-${Date.now()}`;
  const staging = `${target}.tmp-${suffix}`;
  const backup = `${target}.old-${suffix}`;
  try {
    await mkdir(staging, { recursive: true });
    const total = entries.length;
    let next = 0;
    let done = 0;
    const worker = async () => {
      for (;;) {
        const index = next;
        next += 1;
        if (index >= entries.length) return;
        const entry = entries[index];
        const url = `${cdnBase}/assets/${entry.relative
          .split('/')
          .map(encodeURIComponent)
          .join('/')}`;
        const response = await fetchImpl(url, {
          signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
        });
        if (!response.ok) {
          throw new LocalizedError('host.download.file_failed', {
            path: entry.relative,
            status: response.status,
          });
        }
        const bytes = Buffer.from(await response.arrayBuffer());
        if (entry.size > 0 && bytes.length !== entry.size) {
          throw new LocalizedError('host.download.file_incomplete', {
            path: entry.relative,
            received: bytes.length,
            expected: entry.size,
          });
        }
        const destination = join(staging, ...entry.relative.split('/'));
        await mkdir(dirname(destination), { recursive: true });
        await writeFile(destination, bytes);
        done += 1;
        options.onProgress?.(done, total);
      }
    };
    await Promise.all(
      Array.from({ length: Math.min(CONCURRENCY, entries.length) }, () => worker()),
    );
    await validateStaging(staging);

    let movedOld = false;
    try {
      await rename(target, backup);
      movedOld = true;
    } catch (error) {
      if (error?.code !== 'ENOENT') throw error;
    }
    try {
      await rename(staging, target);
    } catch (error) {
      if (movedOld) await rename(backup, target).catch(() => {});
      throw error;
    }
    if (movedOld) await rm(backup, { recursive: true, force: true }).catch(() => {});
    return { directory: target, files: total };
  } catch (error) {
    await rm(staging, { recursive: true, force: true }).catch(() => {});
    throw error;
  }
}

function errorMessage(error) {
  return error && error.message ? error.message : String(error);
}

function structuredError(error) {
  if (error instanceof LocalizedError) return error;
  return new LocalizedError('host.download.failed', { error: errorMessage(error) });
}

/** 插件宿主侧的单一下载任务：GET 查询状态，POST 启动（已在下载时返回进行中）。 */
export function createPetAssetsManager(env = process.env, options = {}) {
  let state = { status: 'idle', done: 0, total: 0, error: null };
  let running = null;

  function renderState(locale) {
    return {
      status: state.status,
      done: state.done,
      total: state.total,
      error: state.error === null ? '' : localizeError(locale, state.error),
    };
  }

  function start(locale = DEFAULT_LOCALE) {
    if (!running) {
      state = { status: 'downloading', done: 0, total: 0, error: null };
      running = downloadPetAssets(env, {
        ...options,
        onProgress(done, total) {
          if (state.status === 'downloading') state = { ...state, done, total };
          options.onProgress?.(done, total);
        },
      })
        .then(result => {
          state = { status: 'ready', done: result.files, total: result.files, error: null };
        })
        .catch(error => {
          state = {
            status: 'error',
            done: state.done,
            total: state.total,
            error: structuredError(error),
          };
        })
        .finally(() => {
          running = null;
        });
    }
    return renderState(locale);
  }

  async function snapshot(locale = DEFAULT_LOCALE) {
    const resolved = resolveManagedAssetsDirectory(env);
    const directory = resolved.ok ? resolved.directory : '';
    const ready = resolved.ok && (await petAssetsReady(directory));
    let status = state.status;
    if (running) status = 'downloading';
    else if (ready) status = 'ready';
    else if (state.status === 'ready') status = 'idle';
    const rendered = renderState(locale);
    return {
      status,
      done: rendered.done,
      total: rendered.total,
      error: rendered.error,
      directory,
      ready,
    };
  }

  return { start, snapshot };
}
