import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import {
  access,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  stat,
  writeFile,
} from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  apply,
  createConfigHandler,
  createI18nHandler,
  createPetAssetsHandler,
  inject,
  name,
} from '../lib/index.js';
import {
  SECTION_ORDER,
  defaultConfig,
  schemaEntries,
} from '../lib/schema.js';
import { LocalizedError, localizeError, messagesFor } from '../lib/i18n.js';
import { parseToml } from '../lib/toml.js';

const URL = 'http://127.0.0.1/api/bot-glance/config';
const CONFIG_PATH = '/api/bot-glance/config';
const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'bot-glance-dsh-plugin-http-'));
  directories.push(directory);
  return directory;
}

after(async () => {
  for (const directory of directories) {
    await rm(directory, { recursive: true, force: true });
  }
});

function makeRequest(method, body, headers = {}) {
  const init = { method, headers: { ...headers } };
  if (body !== undefined) {
    init.headers['content-type'] = 'application/json';
    init.body = typeof body === 'string' ? body : JSON.stringify(body);
  }
  return new Request(URL, init);
}

function makeHandler(dir) {
  return createConfigHandler({ env: { XDG_CONFIG_HOME: dir } });
}

async function writeConfig(dir, contents) {
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'), { recursive: true });
  await writeFile(path, contents);
  return path;
}

test('宿主插件导出与 apply 注册的精确 Fetch 路由形状正确', () => {
  assert.equal(name, 'bot-glance-dsh-plugin');
  assert.deepEqual(inject, ['connection']);

  const effects = [];
  const routes = [];
  const listeners = [];
  const ctx = {
    effect(fn, label) {
      const disposer = fn();
      effects.push({ label, disposer });
      return disposer;
    },
    on(name, listener) {
      listeners.push({ name, listener });
      return async () => {};
    },
    connection: {
      fetch: {
        register(route) {
          routes.push(route);
          return async () => {};
        },
      },
    },
  };

  apply(ctx);

  assert.equal(effects.length, 5);
  assert.equal(effects[0].label, 'bot-glance: config route');
  assert.equal(typeof effects[0].disposer, 'function');
  assert.equal(effects[1].label, 'bot-glance: pet assets route');
  assert.equal(typeof effects[1].disposer, 'function');
  assert.equal(effects[2].label, 'bot-glance: i18n route');
  assert.equal(typeof effects[2].disposer, 'function');
  assert.equal(effects[3].label, 'bot-glance: ds-bot bots route');
  assert.equal(typeof effects[3].disposer, 'function');
  assert.equal(effects[4].label, 'bot-glance: launch URL sync');
  assert.equal(typeof effects[4].disposer, 'function');
  assert.equal(listeners.length, 1);
  assert.equal(listeners[0].name, 'webserver/entry-url');
  assert.equal(typeof listeners[0].listener, 'function');
  assert.equal(routes.length, 4);
  assert.equal(routes[0].path, CONFIG_PATH);
  assert.deepEqual(routes[0].methods, ['GET', 'POST']);
  assert.equal(routes[0].requestBody, 'buffered');
  assert.equal(typeof routes[0].fetch, 'function');
  assert.equal(routes[1].path, '/api/bot-glance/pet-assets');
  assert.deepEqual(routes[1].methods, ['GET', 'POST']);
  assert.equal(routes[1].requestBody, 'buffered');
  assert.equal(typeof routes[1].fetch, 'function');
  assert.equal(routes[2].path, '/api/bot-glance/i18n');
  assert.deepEqual(routes[2].methods, ['GET']);
  assert.equal(routes[2].requestBody, 'buffered');
  assert.equal(typeof routes[2].fetch, 'function');
  assert.equal(routes[3].path, '/api/bot-glance/ds-bot/bots');
  assert.deepEqual(routes[3].methods, ['GET']);
  assert.equal(routes[3].requestBody, 'buffered');
  assert.equal(typeof routes[3].fetch, 'function');
});

test('GET 缺失文件返回默认配置、路径与 schema，不创建目录', async () => {
  const dir = await makeTempDir();
  const handler = makeHandler(dir);

  const response = await handler(makeRequest('GET'));
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
  const body = await response.json();

  assert.equal(body.ok, true);
  assert.equal(body.path, join(dir, 'bot-glance', 'config.toml'));
  assert.deepEqual(body.config, defaultConfig());
  assert.equal(body.config.ui.language, 'zh-CN');
  assert.deepEqual(body.schema, schemaEntries());
  assert.equal(body.schema.length, 35);
  assert.deepEqual(body.pets, []);
  assert.deepEqual(body.hiddenPets, []);
  assert.equal(body.managedAssets, false);
  assert.deepEqual(body.dsBot, { installed: false });
  await assert.rejects(access(join(dir, 'bot-glance')));
});

test('DS-Bot 是否已装由 pluginManager 的 profile 清单判定，读不到按未安装', async () => {
  function wire(pluginManager) {
    const routes = [];
    const warnings = [];
    apply({
      effect(fn) {
        return fn();
      },
      on() {
        return async () => {};
      },
      logger: { warn(message) { warnings.push(message); } },
      get(serviceName) {
        return serviceName === 'pluginManager' ? pluginManager : undefined;
      },
      connection: {
        fetch: {
          register(route) {
            routes.push(route);
            return async () => {};
          },
        },
      },
    });
    return { fetch: routes[0].fetch, warnings };
  }
  const installed = await wire({
    async listBundles(options) {
      assert.deepEqual(options, { names: ['ds-bot'] });
      return [{ name: 'ds-bot', installed: true, enabled: true }];
    },
  }).fetch(makeRequest('GET'));
  assert.deepEqual((await installed.json()).dsBot, { installed: true });

  const notListed = await wire({ listBundles: async () => [] }).fetch(makeRequest('GET'));
  assert.deepEqual((await notListed.json()).dsBot, { installed: false });

  const noService = await wire(undefined).fetch(makeRequest('GET'));
  assert.deepEqual((await noService.json()).dsBot, { installed: false });

  const broken = wire({
    listBundles: async () => {
      throw new Error('profile read failed');
    },
  });
  const failed = await broken.fetch(makeRequest('GET'));
  assert.equal((await failed.json()).dsBot.installed, false);
  assert.match(broken.warnings[0], /profile read failed/);
});

test('GET 在无配置目录、解析失败或越界时返回 HTTP 200 的 ok:false', async () => {
  const noEnv = createConfigHandler({ env: {} });
  const noEnvResponse = await noEnv(makeRequest('GET'));
  assert.equal(noEnvResponse.status, 200);
  assert.equal(noEnvResponse.headers.get('content-type'), 'application/json; charset=utf-8');
  const noEnvBody = await noEnvResponse.json();
  assert.equal(noEnvBody.ok, false);
  assert.equal(noEnvBody.errors[0].field, '');

  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  const handler = makeHandler(dir);

  await writeFile(path, 'x = { a = 1 }\n');
  const parseResponse = await handler(makeRequest('GET'));
  assert.equal(parseResponse.status, 200);
  const parseBody = await parseResponse.json();
  assert.equal(parseBody.ok, false);
  assert.equal(parseBody.errors.length, 1);
  assert.equal(parseBody.errors[0].field, '');
  assert.match(parseBody.errors[0].message, /TOML 解析失败/);

  await writeFile(path, '[widget]\nsize = 1\n');
  const rangeResponse = await handler(makeRequest('GET'));
  assert.equal(rangeResponse.status, 200);
  const rangeBody = await rangeResponse.json();
  assert.equal(rangeBody.ok, false);
  assert.deepEqual(rangeBody.errors, [
    { field: 'widget.size', message: '必须在 8 到 256 之间' },
  ]);
});

test('POST 成功写盘，只更新提交的字段并保留手写的未知键与未知表', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  await writeFile(
    path,
    `[dsh]
url = "http://127.0.0.1:3080"
handwritten = "keep"

[custom]
flag = true

[widget]
size = 52
tag = "keep"
`,
  );
  const handler = makeHandler(dir);

  const response = await handler(
    makeRequest('POST', { config: { widget: { size: 64 } } }),
  );
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
  const body = await response.json();

  assert.equal(body.ok, true);
  assert.equal(body.config.widget.size, 64);
  assert.equal(body.config.widget.opacity, 0.92);
  assert.equal(body.config.main_window.width, 1100);
  assert.equal(body.config.dsh.home, '~/.dsh');
  assert.equal(body.config.dsh.url, 'http://127.0.0.1:3080/');
  assert.equal(body.config.ui.language, 'zh-CN');

  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.widget.size, 64);
  assert.equal(parsed.widget.tag, 'keep');
  assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080/');
  assert.equal(parsed.dsh.handwritten, 'keep');
  assert.equal(parsed.custom.flag, true);
  assert.equal(parsed.ui.language, 'zh-CN');
  assert.match(text, /\[main_window\][\s\S]*opacity = 0\.9\n/);
  assert.match(text, /\[widget\][\s\S]*opacity = 0\.92\n/);
  assert.match(text, /\[ui\]\nlanguage = "zh-CN"/);
  assert.equal((await stat(path)).mode & 0o777, 0o600);
  assert.deepEqual(await readdir(join(dir, 'bot-glance')), ['config.toml']);
});

test('POST 校验失败返回 HTTP 200 的 ok:false，逐字段报错且不写盘', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  const original = `[widget]\nsize = 52\n`;
  await writeFile(path, original);
  const handler = makeHandler(dir);

  const response = await handler(
    makeRequest('POST', {
      config: {
        widget: { size: 1, opacity: 2 },
        dsh: { retry_max_attempts: 4, url: 'ftp://example.test' },
        main_window: { width: 'wide' },
      },
    }),
  );
  assert.equal(response.status, 200);
  const body = await response.json();
  assert.equal(body.ok, false);
  const fields = body.errors.map(error => error.field);
  assert.deepEqual(fields, [
    'dsh.url',
    'dsh.retry_max_attempts',
    'main_window.width',
    'widget.size',
    'widget.opacity',
  ]);
  assert.deepEqual(body.errors[1], {
    field: 'dsh.retry_max_attempts',
    message: '固定为 5，不可修改',
  });
  assert.deepEqual(body.errors[3], {
    field: 'widget.size',
    message: '必须在 8 到 256 之间',
  });
  assert.equal(await readFile(path, 'utf8'), original);
  assert.deepEqual(await readdir(join(dir, 'bot-glance')), ['config.toml']);
});

test('POST 缺省/非对象 config 返回字段为空的错误，非法 JSON 返回 400', async () => {
  const dir = await makeTempDir();
  const handler = makeHandler(dir);

  for (const payload of [{ config: [] }, { config: 'x' }, {}, null]) {
    const response = await handler(makeRequest('POST', payload));
    assert.equal(response.status, 200, JSON.stringify(payload));
    assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
    const body = await response.json();
    assert.equal(body.ok, false);
    assert.deepEqual(body.errors, [{ field: '', message: 'config 必须是对象' }]);
  }
  await assert.rejects(access(join(dir, 'bot-glance')));

  const badJson = await handler(makeRequest('POST', '{'));
  assert.equal(badJson.status, 400);
  assert.equal(badJson.headers.get('content-type'), 'application/json; charset=utf-8');
  const badJsonBody = await badJson.json();
  assert.equal(badJsonBody.ok, false);
  assert.equal(badJsonBody.errors[0].field, '');
});

test('POST 允许修复旧文件里的越界值，但旧文件解析失败时安全失败', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  await writeFile(path, '[widget]\nsize = 1\nkeep = "yes"\n');
  const handler = makeHandler(dir);

  const fixed = await handler(makeRequest('POST', { config: { widget: { size: 52 } } }));
  assert.equal(fixed.status, 200);
  const fixedBody = await fixed.json();
  assert.equal(fixedBody.ok, true);
  assert.equal(fixedBody.config.widget.size, 52);
  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.equal(parsed.widget.size, 52);
  assert.equal(parsed.widget.keep, 'yes');

  const broken = `x = { nope = true }\n`;
  await writeFile(path, broken);
  const failed = await handler(makeRequest('POST', { config: { widget: { size: 64 } } }));
  assert.equal(failed.status, 200);
  const failedBody = await failed.json();
  assert.equal(failedBody.ok, false);
  assert.match(failedBody.errors[0].message, /TOML 解析失败/);
  assert.equal(await readFile(path, 'utf8'), broken);
});

test('只读字段提交相同值可以通过，提交完整默认配置也会落盘全部字段', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  const handler = makeHandler(dir);

  const response = await handler(makeRequest('POST', { config: defaultConfig() }));
  assert.equal(response.status, 200);
  const body = await response.json();
  assert.equal(body.ok, true);
  assert.deepEqual(body.config, defaultConfig());

  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.deepEqual(parsed, defaultConfig());
  const text = await readFile(path, 'utf8');
  assert.match(text, /opacity = 0\.9\n/);
  assert.match(text, /opacity = 0\.92\n/);
  assert.ok(text.indexOf('[dsh]') < text.indexOf('[main_window]'));
  assert.ok(text.indexOf('[main_window]') < text.indexOf('[widget]'));
  assert.ok(text.indexOf('[widget]') < text.indexOf('[pet]'));
  assert.ok(text.indexOf('[pet]') < text.indexOf('[ui]'));
  assert.match(text, /\[ui\]\nlanguage = "zh-CN"/);
  assert.equal((await stat(path)).mode & 0o777, 0o600);
});

test('不支持的方法返回 405 与 JSON 错误体', async () => {
  const dir = await makeTempDir();
  const handler = makeHandler(dir);

  for (const method of ['PUT', 'DELETE', 'PATCH']) {
    const response = await handler(makeRequest(method));
    assert.equal(response.status, 405, method);
    assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
    const body = await response.json();
    assert.equal(body.ok, false);
    assert.deepEqual(body.errors.map(error => error.field), ['']);
    assert.equal(body.errors[0].message, `不支持的方法：${method}`);
  }
});

test('schema 与保存输出的键顺序一致（35 个字段全部来自 schema）', () => {
  const keys = schemaEntries().map(entry => entry.key);
  assert.equal(keys.length, 35);
  assert.deepEqual(
    [...new Set(keys.map(key => key.split('.')[0]))],
    SECTION_ORDER,
  );
});

test('/i18n 与 /config 按 locale 矩阵解析语言（缺失/旧配置/显式/auto/非法/env 覆盖）', async () => {
  // 无配置文件：GET /config 返回默认 ui.language="zh-CN"，GET /i18n 为 zh-CN，请求头 en-US 不生效。
  let dir = await makeTempDir();
  let i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  let response = await i18nHandler(
    makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }),
  );
  assert.equal(response.status, 200);
  let body = await response.json();
  assert.equal(body.ok, true);
  assert.equal(body.locale, 'zh-CN');
  assert.deepEqual(body.messages, messagesFor('zh-CN'));
  let configBody = await (
    await makeHandler(dir)(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(configBody.ok, true);
  assert.equal(configBody.config.ui.language, 'zh-CN');
  assert.equal(configBody.schema.length, 35);

  // 旧配置缺 [ui]：仍按 zh-CN。
  dir = await makeTempDir();
  await writeConfig(dir, '[widget]\nsize = 64\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.locale, 'zh-CN');
  configBody = await makeHandler(dir)(makeRequest('GET'));
  assert.equal((await configBody.json()).config.ui.language, 'zh-CN');

  // 显式 zh-CN：请求头不覆盖。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "zh-CN"\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.locale, 'zh-CN');

  // 显式 en：zh-CN 请求头不覆盖；错误消息为英文。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "en"\n[widget]\nsize = 1\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  response = await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }));
  body = await response.json();
  assert.equal(body.locale, 'en');
  assert.equal(body.messages['schema.widget.size.label'], 'Badge size');
  assert.equal(body.messages['ui.nav.label'], 'Desktop Companion');
  configBody = await (
    await makeHandler(dir)(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }))
  ).json();
  assert.equal(configBody.ok, false);
  assert.deepEqual(configBody.errors, [
    { field: 'widget.size', message: 'Must be between 8 and 256' },
  ]);

  // language="auto"：请求头 -> 宿主环境 -> zh-CN。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "auto"\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.locale, 'en');
  const autoLangHandler = createI18nHandler({
    env: { XDG_CONFIG_HOME: dir, LANG: 'en_US.UTF-8' },
  });
  body = await (await autoLangHandler(makeRequest('GET'))).json();
  assert.equal(body.locale, 'en');
  const autoZhHandler = createI18nHandler({
    env: { XDG_CONFIG_HOME: dir, LANG: 'zh_CN.UTF-8' },
  });
  body = await (await autoZhHandler(makeRequest('GET'))).json();
  assert.equal(body.locale, 'zh-CN');

  // 非法 ui.language：GET /i18n 与 GET /config 错误都按 zh-CN 解析（不得当作 auto）。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "fr"\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.locale, 'zh-CN');
  configBody = await (
    await makeHandler(dir)(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(configBody.ok, false);
  assert.deepEqual(configBody.errors, [
    { field: 'ui.language', message: '必须是 "zh-CN"、"en" 或 "auto"' },
  ]);

  // BOT_GLANCE_LANG 覆盖配置与请求头；非法值忽略并继续下一层。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "zh-CN"\n[widget]\nsize = 1\n');
  i18nHandler = createI18nHandler({
    env: { XDG_CONFIG_HOME: dir, BOT_GLANCE_LANG: 'en' },
  });
  body = await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }));
  assert.equal((await body.json()).locale, 'en');
  configBody = await (
    await createConfigHandler({
      env: { XDG_CONFIG_HOME: dir, BOT_GLANCE_LANG: 'en' },
    })(makeRequest('GET'))
  ).json();
  assert.deepEqual(configBody.errors, [
    { field: 'widget.size', message: 'Must be between 8 and 256' },
  ]);

  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "en"\n');
  i18nHandler = createI18nHandler({
    env: { XDG_CONFIG_HOME: dir, BOT_GLANCE_LANG: 'fr' },
  });
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    body = await (await i18nHandler(makeRequest('GET'))).json();
  } finally {
    console.warn = originalWarn;
  }
  assert.equal(body.locale, 'en');
});

test('/i18n 与 /config 的 405 错误按请求语言本地化', async () => {
  let dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "en"\n');
  let i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  let response = await i18nHandler(makeRequest('PUT'));
  assert.equal(response.status, 405);
  assert.equal(response.headers.get('allow'), 'GET');
  let body = await response.json();
  assert.deepEqual(body.errors, [{ field: '', message: 'Unsupported method: PUT' }]);

  let handler = createConfigHandler({ env: { XDG_CONFIG_HOME: dir } });
  response = await handler(makeRequest('DELETE'));
  assert.equal(response.status, 405);
  assert.equal(response.headers.get('allow'), 'GET, POST');
  assert.deepEqual((await response.json()).errors, [
    { field: '', message: 'Unsupported method: DELETE' },
  ]);

  dir = await makeTempDir();
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  response = await i18nHandler(makeRequest('POST'));
  assert.equal(response.status, 405);
  assert.deepEqual((await response.json()).errors, [
    { field: '', message: '不支持的方法：POST' },
  ]);
});

test('POST /config 保存 ui.language，并按提交体合法语言与现有配置本地化错误', async () => {
  // 保存 ui.language=en 并写入 [ui]。
  let dir = await makeTempDir();
  let handler = makeHandler(dir);
  const config = defaultConfig();
  config.ui.language = 'en';
  let response = await handler(
    makeRequest('POST', { config }, { 'X-Bot-Glance-Locale': 'zh-CN' }),
  );
  assert.equal(response.status, 200);
  let body = await response.json();
  assert.equal(body.ok, true);
  assert.equal(body.config.ui.language, 'en');
  const savedPath = join(dir, 'bot-glance', 'config.toml');
  const saved = parseToml(await readFile(savedPath, 'utf8'));
  assert.equal(saved.ui.language, 'en');
  const i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }))
  ).json();
  assert.equal(body.locale, 'en');

  // 非法提交 ui.language：不写盘；错误语言沿用现有配置 en。
  dir = await makeTempDir();
  const path = await writeConfig(dir, '[ui]\nlanguage = "en"\n');
  const original = await readFile(path, 'utf8');
  handler = makeHandler(dir);
  const invalid = defaultConfig();
  invalid.ui.language = 'fr';
  response = await handler(makeRequest('POST', { config: invalid }));
  assert.equal(response.status, 200);
  body = await response.json();
  assert.equal(body.ok, false);
  assert.deepEqual(body.errors, [
    { field: 'ui.language', message: 'Must be "zh-CN", "en", or "auto"' },
  ]);
  assert.equal(await readFile(path, 'utf8'), original);

  // 提交体合法 ui.language 优先于现有配置：现有 zh-CN，提交 en 且 widget.size 越界，错误为英文。
  dir = await makeTempDir();
  const zhPath = await writeConfig(dir, '[ui]\nlanguage = "zh-CN"\n');
  const zhOriginal = await readFile(zhPath, 'utf8');
  handler = makeHandler(dir);
  const bad = defaultConfig();
  bad.ui.language = 'en';
  bad.widget.size = 1;
  response = await handler(
    makeRequest('POST', { config: bad }, { 'X-Bot-Glance-Locale': 'zh-CN' }),
  );
  body = await response.json();
  assert.equal(body.ok, false);
  assert.deepEqual(body.errors, [
    { field: 'widget.size', message: 'Must be between 8 and 256' },
  ]);
  assert.equal(await readFile(zhPath, 'utf8'), zhOriginal);

  // 现有配置 auto + 请求头 en-US + 提交体未带 ui.language：错误按 en 渲染。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "auto"\n');
  handler = makeHandler(dir);
  response = await handler(
    makeRequest(
      'POST',
      { config: { widget: { size: 1 } } },
      { 'X-Bot-Glance-Locale': 'en-US' },
    ),
  );
  body = await response.json();
  assert.equal(body.ok, false);
  assert.deepEqual(body.errors, [
    { field: 'widget.size', message: 'Must be between 8 and 256' },
  ]);
});

test('POST 在提交体声明 en 时返回英文 TOML 解析错误并保留 parser detail', async () => {
  const dir = await makeTempDir();
  const path = await writeConfig(dir, 'x = { a = 1 }\n');
  const original = await readFile(path, 'utf8');
  const handler = makeHandler(dir);
  const config = defaultConfig();
  config.ui.language = 'en';
  const response = await handler(makeRequest('POST', { config }));
  assert.equal(response.status, 200);
  const body = await response.json();
  assert.equal(body.ok, false);
  assert.equal(body.errors[0].field, '');
  assert.match(
    body.errors[0].message,
    /^Failed to parse TOML: line 1, column \d+: inline tables are not supported$/,
  );
  assert.equal(await readFile(path, 'utf8'), original);
});

test('/pet-assets 路由按配置/请求头 locale 渲染快照错误并本地化 405', async () => {
  let dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "en"\n');
  const seen = [];
  const manager = {
    start(locale) {
      seen.push(['start', locale]);
      return { status: 'downloading', done: 0, total: 0, error: '' };
    },
    async snapshot(locale) {
      seen.push(['snapshot', locale]);
      return {
        status: 'error',
        done: 0,
        total: 0,
        error: localizeError(
          locale,
          new LocalizedError('host.download.file_failed', { path: 'a.webm', status: 404 }),
        ),
        directory: '',
        ready: false,
      };
    },
  };
  let handler = createPetAssetsHandler({ env: { XDG_CONFIG_HOME: dir }, manager });
  let response = await handler(makeRequest('GET'));
  assert.equal(response.status, 200);
  let body = await response.json();
  assert.equal(body.ok, true);
  assert.equal(body.status, 'error');
  assert.equal(body.error, 'Failed to download a.webm (HTTP 404)');
  assert.deepEqual(seen.at(-1), ['snapshot', 'en']);

  response = await handler(makeRequest('POST'));
  body = await response.json();
  assert.equal(body.ok, true);
  assert.equal(body.status, 'downloading');
  assert.deepEqual(seen.at(-1), ['start', 'en']);

  response = await handler(makeRequest('DELETE'));
  assert.equal(response.status, 405);
  assert.equal(response.headers.get('allow'), 'GET, POST');
  assert.deepEqual((await response.json()).errors, [
    { field: '', message: 'Unsupported method: DELETE' },
  ]);

  // language="auto"：请求头 en-US -> en；无头无环境变量 -> zh-CN。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "auto"\n');
  handler = createPetAssetsHandler({
    env: { XDG_CONFIG_HOME: dir },
    manager,
  });
  body = await (
    await handler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.error, 'Failed to download a.webm (HTTP 404)');
  body = await (await handler(makeRequest('GET'))).json();
  assert.equal(body.error, '下载 a.webm 失败（HTTP 404）');
});
