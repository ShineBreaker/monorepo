// bot-glance 的 DSH 插件宿主入口：在共享 /api 通道上注册配置读写路由。
// 该路由经 Connection 的 Host/Origin 栅栏与浏览器会话 cookie 鉴权，只放行 owner peer。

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
import {
  configFromDocument,
  mergeSubmittedConfig,
  schemaEntries,
} from './schema.js';
import { discoverPetReport } from './pets.js';
import { createPetAssetsManager } from './pet-download.js';
import { createLaunchUrlSync } from './launch-url.js';
import { dsBotErrorKey, loadDsBotBots } from './ds-bot-api.js';

export const name = 'bot-glance-dsh-plugin';
export const inject = ['connection'];

const ROUTE_PATH = '/api/bot-glance/config';
const DS_BOT_BOTS_ROUTE = '/api/bot-glance/ds-bot/bots';
const PET_ASSETS_ROUTE = '/api/bot-glance/pet-assets';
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

// DS-Bot 是否装在当前 profile：以 dsh-plugin-manager 的 profile 清单为准。该服务不在（精简 profile）、
// 清单读不出来都按未安装处理，只是不显示绑定开关，不影响其余配置。
async function dsBotInstalled(ctx) {
  const manager = typeof ctx.get === 'function' ? ctx.get('pluginManager') : undefined;
  if (!manager || typeof manager.listBundles !== 'function') return false;
  try {
    const [bundle] = await manager.listBundles({ names: ['ds-bot'] });
    return Boolean(bundle && bundle.installed);
  } catch (error) {
    ctx.logger?.warn?.(`bot-glance: could not tell whether ds-bot is installed (${error?.message ?? error})`);
    return false;
  }
}

function methodNotAllowedBody(method, locale) {
  const message = localizeError(
    locale,
    new LocalizedError('host.route.method_not_allowed', { method }),
  );
  return errorBody([{ field: '', message }]);
}

function submittedLanguage(body) {
  if (!isPlainObject(body) || !isPlainObject(body.config)) return null;
  const ui = body.config.ui;
  if (!isPlainObject(ui)) return null;
  return ui.language === 'zh-CN' || ui.language === 'en' || ui.language === 'auto'
    ? ui.language
    : null;
}

/**
 * 构造路由处理函数。options.configPath 直接指定配置文件（测试用）；
 * options.env 用于按与 Rust 相同的规则解析配置路径（默认 process.env）；
 * options.dsBot 返回 DS-Bot 是否装在当前 profile（缺省按未安装）。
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
        dsBot: { installed: options.dsBot ? await options.dsBot() : false },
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
    const locale = resolveRequestLocale(env, request, submittedLanguage(body) ?? baseLanguage);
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

/** 桌宠素材下载路由：GET 查询进度/就绪，POST 启动后台下载。 */
export function createPetAssetsHandler(options = {}) {
  const env = options.env ?? process.env;
  const explicitPath = options.configPath;
  const manager = options.manager ?? createPetAssetsManager(env, options);
  return async function handle(request) {
    const method = (request.method ?? 'GET').toUpperCase();
    const preliminary = resolveTarget(env, explicitPath);
    const configLanguage = await configuredLanguage(preliminary);
    const locale = resolveRequestLocale(env, request, configLanguage);
    if (method !== 'GET' && method !== 'POST') {
      return jsonResponse(methodNotAllowedBody(method, locale), 405, { allow: 'GET, POST' });
    }
    if (method === 'POST') {
      return jsonResponse({ ok: true, ...manager.start(locale) });
    }
    return jsonResponse({ ok: true, ...(await manager.snapshot(locale)) });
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

/** DS-Bot bot 列表路由：读取配置里的端点/token 后调用本地 API，供设置页下拉选择。 */
export function createDsBotBotsHandler(options = {}) {
  const env = options.env ?? process.env;
  const explicitPath = options.configPath;
  const fetchImpl = options.fetch ?? globalThis.fetch;
  const homeDirectory = options.homeDirectory;
  const timeoutMs = options.timeoutMs;
  return async function handle(request) {
    const method = (request.method ?? 'GET').toUpperCase();
    const preliminary = resolveTarget(env, explicitPath);
    const baseLanguage = await configuredLanguage(preliminary);
    const locale = resolveRequestLocale(env, request, baseLanguage);
    if (method !== 'GET') {
      return jsonResponse(methodNotAllowedBody(method, locale), 405, { allow: 'GET' });
    }
    const target = preliminary.ok ? preliminary : resolveConfigPath(env, { locale });
    if (!target.ok) {
      return jsonResponse({ ok: false, code: 'config_unreadable', error: target.message });
    }
    const loaded = await loadConfigFile(target.path, { locale });
    if (!loaded.ok) {
      return jsonResponse({
        ok: false,
        code: 'config_invalid',
        error: loaded.errors.map(error => error.message).filter(Boolean).join('; '),
        errors: loaded.errors,
      });
    }
    const result = await loadDsBotBots(loaded.config, {
      env,
      fetch: fetchImpl,
      homeDirectory,
      timeoutMs,
    });
    if (!result.ok) {
      const params = result.status !== undefined ? { status: result.status } : {};
      const error = localizeError(locale, new LocalizedError(dsBotErrorKey(result.code), params));
      return jsonResponse({
        ok: false,
        code: result.code,
        ...(result.status !== undefined ? { status: result.status } : {}),
        error,
      });
    }
    return jsonResponse({ ok: true, bots: result.bots });
  };
}


export function apply(ctx) {
  ctx.effect(
    () =>
      ctx.connection.fetch.register({
        path: ROUTE_PATH,
        methods: ['GET', 'POST'],
        requestBody: 'buffered',
        fetch: createConfigHandler({ dsBot: () => dsBotInstalled(ctx) }),
      }),
    'bot-glance: config route',
  );
  ctx.effect(
    () =>
      ctx.connection.fetch.register({
        path: PET_ASSETS_ROUTE,
        methods: ['GET', 'POST'],
        requestBody: 'buffered',
        fetch: createPetAssetsHandler(),
      }),
    'bot-glance: pet assets route',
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
  ctx.effect(
    () =>
      ctx.connection.fetch.register({
        path: DS_BOT_BOTS_ROUTE,
        methods: ['GET'],
        requestBody: 'buffered',
        fetch: createDsBotBotsHandler(),
      }),
    'bot-glance: ds-bot bots route',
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
