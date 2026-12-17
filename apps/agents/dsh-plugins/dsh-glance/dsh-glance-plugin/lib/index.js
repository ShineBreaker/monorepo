// dsh-glance 的 DSH 插件宿主入口：在共享 /api 通道上注册配置读写路由。
// 该路由经 Connection 的 Host/Origin 栅栏与浏览器会话 cookie 鉴权，只放行 owner peer。

import {
  loadConfigFile,
  readConfigDocument,
  resolveConfigPath,
  saveConfigFile,
} from './config-file.js';
import {
  configFromDocument,
  mergeSubmittedConfig,
  schemaEntries,
} from './schema.js';
import { discoverPetReport } from './pets.js';
import { createPetAssetsManager } from './pet-download.js';
import { createLaunchUrlSync } from './launch-url.js';

export const name = 'dsh-glance-plugin';
export const inject = ['connection'];

const ROUTE_PATH = '/api/dsh-glance/config';
const PET_ASSETS_ROUTE = '/api/dsh-glance/pet-assets';

function jsonResponse(body, status = 200, extraHeaders = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      'content-type': 'application/json; charset=utf-8',
      ...extraHeaders,
    },
  });
}

function errorBody(errors) {
  return { ok: false, errors };
}

function isPlainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/**
 * 构造路由处理函数。options.configPath 直接指定配置文件（测试用）；
 * options.env 用于按与 Rust 相同的规则解析配置路径（默认 process.env）。
 */
export function createConfigHandler(options = {}) {
  const env = options.env ?? process.env;
  const explicitPath = options.configPath;

  function resolveTarget() {
    if (typeof explicitPath === 'string' && explicitPath.length > 0) {
      return { ok: true, path: explicitPath };
    }
    return resolveConfigPath(env);
  }

  return async function handle(request) {
    const method = (request.method ?? 'GET').toUpperCase();
    if (method !== 'GET' && method !== 'POST') {
      return jsonResponse(
        errorBody([{ field: '', message: `不支持的方法：${method}` }]),
        405,
        { allow: 'GET, POST' },
      );
    }

    const target = resolveTarget();
    if (!target.ok) {
      return jsonResponse(errorBody([{ field: '', message: target.message }]));
    }

    if (method === 'GET') {
      const loaded = await loadConfigFile(target.path);
      if (!loaded.ok) return jsonResponse(errorBody(loaded.errors));
      let pets = [];
      let hiddenPets = [];
      let managedAssets = false;
      try {
        const report = await discoverPetReport(loaded.config, env);
        pets = report.pets;
        hiddenPets = report.hiddenPets;
        managedAssets = report.managed;
      } catch {
        pets = [];
        hiddenPets = [];
        managedAssets = false;
      }
      return jsonResponse({
        ok: true,
        path: target.path,
        config: loaded.config,
        schema: schemaEntries(),
        pets,
        hiddenPets,
        managedAssets,
      });
    }

    let body;
    try {
      body = await request.json();
    } catch {
      return jsonResponse(
        errorBody([{ field: '', message: '请求体不是合法的 JSON' }]),
        400,
      );
    }

    const submitted = isPlainObject(body) ? body.config : undefined;

    const read = await readConfigDocument(target.path);
    if (!read.ok) return jsonResponse(errorBody(read.errors));
    const existing = configFromDocument(read.document);
    if (existing.errors.length > 0) {
      return jsonResponse(errorBody(existing.errors));
    }

    const merged = mergeSubmittedConfig(existing.config, submitted);
    if (merged.errors.length > 0) return jsonResponse(errorBody(merged.errors));

    try {
      await saveConfigFile(target.path, read.document, merged.config);
    } catch (error) {
      return jsonResponse(
        errorBody([{ field: '', message: `无法写入配置文件：${error?.message ?? String(error)}` }]),
        500,
      );
    }

    return jsonResponse({ ok: true, config: merged.config });
  };
}

/** 桌宠素材下载路由：GET 查询进度/就绪，POST 启动后台下载。 */
export function createPetAssetsHandler(options = {}) {
  const env = options.env ?? process.env;
  const manager = options.manager ?? createPetAssetsManager(env, options);
  return async function handle(request) {
    const method = (request.method ?? 'GET').toUpperCase();
    if (method !== 'GET' && method !== 'POST') {
      return jsonResponse(
        errorBody([{ field: '', message: `不支持的方法：${method}` }]),
        405,
        { allow: 'GET, POST' },
      );
    }
    if (method === 'POST') {
      return jsonResponse({ ok: true, ...manager.start() });
    }
    return jsonResponse({ ok: true, ...(await manager.snapshot()) });
  };
}

export function apply(ctx) {
  ctx.effect(
    () =>
      ctx.connection.fetch.register({
        path: ROUTE_PATH,
        methods: ['GET', 'POST'],
        requestBody: 'buffered',
        fetch: createConfigHandler(),
      }),
    'dsh-glance: config route',
  );
  ctx.effect(
    () =>
      ctx.connection.fetch.register({
        path: PET_ASSETS_ROUTE,
        methods: ['GET', 'POST'],
        requestBody: 'buffered',
        fetch: createPetAssetsHandler(),
      }),
    'dsh-glance: pet assets route',
  );
  // DSH 启动时通过 webserver/entry-url 发布带进程 launch token 的入口。
  // 插件监听这个事件并把它写进 dsh-glance 的 launch-url，用户就不用再手工复制启动行。
  ctx.effect(
    () =>
      ctx.on(
        'webserver/entry-url',
        createLaunchUrlSync({
          onError(error) {
            ctx.logger?.warn?.(
              `dsh-glance: could not sync the DSH launch URL (${error?.code ?? 'write error'})`,
            );
          },
        }),
      ),
    'dsh-glance: launch URL sync',
  );
}
