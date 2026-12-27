// bot-glance 的 DSH 插件宿主入口：在共享 /api 通道上注册外观配置读写与字典路由。
// 该路由经 Connection 的 Host/Origin 栅栏与浏览器会话 cookie 鉴权，只放行 owner peer。
// 桌宠、素材下载、语言切换与多后端连接已交给 bot-glance 原生设置中心，这里只保留外观配置。

import {
  loadConfigFile,
  readConfigDocument,
  readConfigLanguage,
  resolveConfigPath,
  saveConfigFile,
} from './config-file.js';
import {
  DEFAULT_LOCALE,
  LocalizedError,
  localizeError,
  messagesFor,
  resolveRequestLocale,
} from './i18n.js';
import { configFromDocument, mergeSubmittedConfig, schemaEntries } from './schema.js';
import { createLaunchUrlSync } from './launch-url.js';

export const name = 'bot-glance-dsh-plugin';
export const inject = ['connection'];

const ROUTE_PATH = '/api/bot-glance/config';
const I18N_ROUTE = '/api/bot-glance/i18n';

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

function resolveTarget(env, explicitPath) {
  if (typeof explicitPath === 'string' && explicitPath.length > 0) {
    return { ok: true, path: explicitPath };
  }
  return resolveConfigPath(env);
}

async function configuredLanguage(target) {
  return target.ok ? readConfigLanguage(target.path) : DEFAULT_LOCALE;
}

function methodNotAllowedBody(method, locale) {
  const message = localizeError(
    locale,
    new LocalizedError('host.route.method_not_allowed', { method }),
  );
  return errorBody([{ field: '', message }]);
}

/**
 * 构造外观配置路由处理函数。options.configPath 直接指定配置文件（测试用）；
 * options.env 用于按与 Rust 相同的规则解析配置路径（默认 process.env）。
 */
export function createConfigHandler(options = {}) {
  const env = options.env ?? process.env;
  const explicitPath = options.configPath;

  return async function handle(request) {
    const method = (request.method ?? 'GET').toUpperCase();
    const preliminary = resolveTarget(env, explicitPath);
    const baseLanguage = await configuredLanguage(preliminary);

    if (method !== 'GET' && method !== 'POST') {
      const locale = resolveRequestLocale(env, request, baseLanguage);
      return jsonResponse(methodNotAllowedBody(method, locale), 405, { allow: 'GET, POST' });
    }

    if (method === 'GET') {
      const locale = resolveRequestLocale(env, request, baseLanguage);
      const target = preliminary.ok ? preliminary : resolveConfigPath(env, { locale });
      if (!target.ok) {
        return jsonResponse(errorBody([{ field: '', message: target.message }]));
      }

      const loaded = await loadConfigFile(target.path, { locale });
      if (!loaded.ok) return jsonResponse(errorBody(loaded.errors));
      return jsonResponse({
        ok: true,
        path: target.path,
        config: loaded.config,
        schema: schemaEntries(),
      });
    }

    let body;
    try {
      body = await request.json();
    } catch {
      const locale = resolveRequestLocale(env, request, baseLanguage);
      const message = localizeError(locale, new LocalizedError('host.config.invalid_json'));
      return jsonResponse(errorBody([{ field: '', message }]), 400);
    }

    const submitted = isPlainObject(body) ? body.config : undefined;
    const locale = resolveRequestLocale(env, request, baseLanguage);
    const target = preliminary.ok ? preliminary : resolveConfigPath(env, { locale });
    if (!target.ok) {
      return jsonResponse(errorBody([{ field: '', message: target.message }]));
    }

    const read = await readConfigDocument(target.path, { locale });
    if (!read.ok) return jsonResponse(errorBody(read.errors));
    const existing = configFromDocument(read.document, { locale });
    if (existing.errors.length > 0) {
      return jsonResponse(errorBody(existing.errors));
    }

    const merged = mergeSubmittedConfig(existing.config, submitted, { locale });
    if (merged.errors.length > 0) return jsonResponse(errorBody(merged.errors));

    try {
      await saveConfigFile(target.path, read.document, merged.config);
    } catch (error) {
      const message = localizeError(locale, error);
      return jsonResponse(errorBody([{ field: '', message }]), 500);
    }

    return jsonResponse({ ok: true, config: merged.config });
  };
}

/** 字典下发路由：按当前请求语言返回完整扁平字典，供浏览器设置页渲染。 */
export function createI18nHandler(options = {}) {
  const env = options.env ?? process.env;
  const explicitPath = options.configPath;
  return async function handle(request) {
    const method = (request.method ?? 'GET').toUpperCase();
    const preliminary = resolveTarget(env, explicitPath);
    const configLanguage = await configuredLanguage(preliminary);
    const locale = resolveRequestLocale(env, request, configLanguage);
    if (method !== 'GET') {
      return jsonResponse(methodNotAllowedBody(method, locale), 405, { allow: 'GET' });
    }
    return jsonResponse({ ok: true, locale, messages: messagesFor(locale) });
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
    'bot-glance: config route',
  );
  ctx.effect(
    () =>
      ctx.connection.fetch.register({
        path: I18N_ROUTE,
        methods: ['GET'],
        requestBody: 'buffered',
        fetch: createI18nHandler(),
      }),
    'bot-glance: i18n route',
  );
  // DSH 启动时通过 webserver/entry-url 发布带进程 launch token 的入口。
  // 插件监听这个事件并把它写进 bot-glance 的 launch-url，用户就不用再手工复制启动行。
  ctx.effect(
    () =>
      ctx.on(
        'webserver/entry-url',
        createLaunchUrlSync({
          onError(error) {
            ctx.logger?.warn?.(
              `bot-glance: could not sync the DSH launch URL (${error?.code ?? 'write error'})`,
            );
          },
        }),
      ),
    'bot-glance: launch URL sync',
  );
}
