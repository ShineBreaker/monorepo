import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { access, mkdir, mkdtemp, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import * as plugin from '../lib/index.js';
import { createConfigHandler, createI18nHandler, apply, inject, name } from '../lib/index.js';
import { defaultConfig, schemaEntries } from '../lib/schema.js';
import { messagesFor } from '../lib/i18n.js';
import { parseToml } from '../lib/toml.js';

const URL = 'http://127.0.0.1/api/bot-glance/config';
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

test('宿主插件导出与 apply 注册的 Fetch 路由形状正确（只保留外观配置与字典）', () => {
  assert.equal(name, 'bot-glance-dsh-plugin');
  assert.deepEqual(inject, ['connection']);
  // 桌宠素材下载与 DS-Bot bot 列表路由已随瘦身移除。
  assert.equal(plugin.createPetAssetsHandler, undefined);
  assert.equal(plugin.createDsBotBotsHandler, undefined);

  const effects = [];
  const routes = [];
  const listeners = [];
  const ctx = {
    effect(fn, label) {
      const disposer = fn();
      effects.push({ label, disposer });
      return disposer;
    },
    on(eventName, listener) {
      listeners.push({ name: eventName, listener });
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

  assert.deepEqual(
    routes.map(route => ({ path: route.path, methods: route.methods })),
    [
      { path: '/api/bot-glance/config', methods: ['GET', 'POST'] },
      { path: '/api/bot-glance/i18n', methods: ['GET'] },
    ],
  );
  assert.ok(routes.every(route => route.requestBody === 'buffered'));
  assert.deepEqual(listeners.map(listener => listener.name), ['webserver/entry-url']);
  assert.equal(effects.length, 3);
  for (const effect of effects) {
    assert.equal(typeof effect.disposer, 'function');
    effect.disposer();
  }
});

test('GET 缺失文件返回默认外观配置、路径与 7 项 schema，不创建目录', async () => {
  const dir = await makeTempDir();
  const handler = makeHandler(dir);

  const response = await handler(makeRequest('GET'));
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
  const body = await response.json();

  assert.equal(body.ok, true);
  assert.equal(body.path, join(dir, 'bot-glance', 'config.toml'));
  assert.deepEqual(body.config, defaultConfig());
  assert.deepEqual(body.schema, schemaEntries());
  assert.equal(body.schema.length, 7);
  assert.equal(body.pets, undefined);
  assert.equal(body.hiddenPets, undefined);
  assert.equal(body.managedAssets, undefined);
  assert.equal(body.dsBot, undefined);
  assert.equal(body.config.ui, undefined);
  await assert.rejects(access(join(dir, 'bot-glance')));
});

test('GET 在无配置目录、解析失败或外观值越界时返回 HTTP 200 的 ok:false', async () => {
  const noEnv = createConfigHandler({ env: {} });
  const noEnvResponse = await noEnv(makeRequest('GET'));
  assert.equal(noEnvResponse.status, 200);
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

  await writeFile(path, '[main_window]\nopacity = 2.0\n');
  const rangeResponse = await handler(makeRequest('GET'));
  assert.equal(rangeResponse.status, 200);
  const rangeBody = await rangeResponse.json();
  assert.equal(rangeBody.ok, false);
  assert.deepEqual(rangeBody.errors, [
    { field: 'main_window.opacity', message: '必须在 0 到 1 之间' },
  ]);
});

test('POST 成功写盘，只更新提交的外观字段并保留未知节与 0600 权限', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  await writeFile(
    path,
    `[backends]
default_backend = "alma"

[backends.alma]
enabled = true
url = "http://127.0.0.1:23001/"

[dsh]
url = "http://127.0.0.1:3080/"
handwritten = "keep"

[pet]
enabled = true
ds_bot_enabled = true
ds_bot_id = "helper"

[widget]
size = 52
tag = "keep"

[ui]
language = "en"
custom_ui_key = "keep"

[custom]
flag = true
`,
  );
  const handler = makeHandler(dir);

  const response = await handler(
    makeRequest('POST', {
      config: {
        main_window: { opacity: 0.65, blur: false, blur_radius: 32 },
        theme: { palette: 'nord', variant: 'base16' },
      },
    }),
  );
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
  const body = await response.json();

  assert.equal(body.ok, true);
  assert.deepEqual(body.config, {
    main_window: {
      opacity: 0.65,
      blur: false,
      blur_radius: 32,
      inject_transparent_css: true,
    },
    theme: {
      palette: 'nord',
      variant: 'base16',
      custom_colors: '',
    },
  });

  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.main_window.opacity, 0.65);
  assert.equal(parsed.main_window.blur, false);
  assert.equal(parsed.main_window.blur_radius, 32);
  assert.equal(parsed.theme.palette, 'nord');
  assert.equal(parsed.theme.variant, 'base16');
  // 其它模块（原生设置中心）写入的节原样保留。
  assert.deepEqual(parsed.backends, {
    default_backend: 'alma',
    alma: { enabled: true, url: 'http://127.0.0.1:23001/' },
  });
  assert.equal(parsed.dsh.handwritten, 'keep');
  assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080/');
  assert.equal(parsed.pet.ds_bot_enabled, true);
  assert.equal(parsed.pet.ds_bot_id, 'helper');
  assert.equal(parsed.widget.size, 52);
  assert.equal(parsed.widget.tag, 'keep');
  assert.equal(parsed.ui.language, 'en');
  assert.equal(parsed.ui.custom_ui_key, 'keep');
  assert.equal(parsed.custom.flag, true);
  assert.equal((await stat(path)).mode & 0o777, 0o600);
  assert.deepEqual(await readdir(join(dir, 'bot-glance')), ['config.toml']);
});

test('POST 校验失败返回 HTTP 200 的 ok:false，逐字段报错且不写盘', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  const original = '[widget]\nsize = 52\n';
  await writeFile(path, original);
  const handler = makeHandler(dir);

  const response = await handler(
    makeRequest('POST', {
      config: {
        main_window: { opacity: 2, blur: 'maybe', blur_radius: -1 },
        theme: { palette: 'unknown', variant: 'base32', custom_colors: 'bad' },
      },
    }),
  );
  assert.equal(response.status, 200);
  const body = await response.json();
  assert.equal(body.ok, false);
  assert.deepEqual(body.errors.map(error => error.field), [
    'main_window.opacity',
    'main_window.blur',
    'main_window.blur_radius',
    'theme.palette',
    'theme.variant',
    'theme.custom_colors',
  ]);
  assert.deepEqual(body.errors[0], {
    field: 'main_window.opacity',
    message: '必须在 0 到 1 之间',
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
    const body = await response.json();
    assert.equal(body.ok, false);
    assert.deepEqual(body.errors, [{ field: '', message: 'config 必须是对象' }]);
  }
  await assert.rejects(access(join(dir, 'bot-glance')));

  const badJson = await handler(makeRequest('POST', '{'));
  assert.equal(badJson.status, 400);
  const badJsonBody = await badJson.json();
  assert.equal(badJsonBody.ok, false);
  assert.equal(badJsonBody.errors[0].field, '');
});

test('POST 允许修复旧文件里的越界外观值，但旧文件解析失败时安全失败', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  await mkdir(join(dir, 'bot-glance'));
  await writeFile(path, '[main_window]\nopacity = 2.0\nkeep = "yes"\n');
  const handler = makeHandler(dir);

  const fixed = await handler(
    makeRequest('POST', { config: { main_window: { opacity: 0.8 } } }),
  );
  assert.equal(fixed.status, 200);
  const fixedBody = await fixed.json();
  assert.equal(fixedBody.ok, true);
  assert.equal(fixedBody.config.main_window.opacity, 0.8);
  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.equal(parsed.main_window.opacity, 0.8);
  assert.equal(parsed.main_window.keep, 'yes');
  assert.equal(parsed.theme.palette, 'dsh');

  const broken = 'x = { nope = true }\n';
  await writeFile(path, broken);
  const failed = await handler(
    makeRequest('POST', { config: { main_window: { opacity: 0.5 } } }),
  );
  assert.equal(failed.status, 200);
  const failedBody = await failed.json();
  assert.equal(failedBody.ok, false);
  assert.match(failedBody.errors[0].message, /TOML 解析失败/);
  assert.equal(await readFile(path, 'utf8'), broken);
});

test('提交完整默认配置会落盘 7 个外观字段且节顺序固定', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'bot-glance', 'config.toml');
  const handler = makeHandler(dir);

  const response = await handler(makeRequest('POST', { config: defaultConfig() }));
  assert.equal(response.status, 200);
  const body = await response.json();
  assert.equal(body.ok, true);
  assert.deepEqual(body.config, defaultConfig());

  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.deepEqual(parsed, defaultConfig());
  assert.match(text, /opacity = 0\.9\n/);
  assert.match(text, /blur = true\n/);
  assert.match(text, /palette = "dsh"\n/);
  assert.ok(text.indexOf('[main_window]') < text.indexOf('[theme]'));
  assert.equal((await stat(path)).mode & 0o777, 0o600);
});

test('不支持的方法返回 405 与 JSON 错误体', async () => {
  const dir = await makeTempDir();
  const handler = makeHandler(dir);

  for (const method of ['PUT', 'DELETE', 'PATCH']) {
    const response = await handler(makeRequest(method));
    assert.equal(response.status, 405, method);
    assert.equal(response.headers.get('allow'), 'GET, POST');
    const body = await response.json();
    assert.equal(body.ok, false);
    assert.deepEqual(body.errors.map(error => error.field), ['']);
    assert.equal(body.errors[0].message, `不支持的方法：${method}`);
  }
});

test('/i18n 与 /config 按 locale 矩阵解析语言（只读 ui.language 配置）', async () => {
  // 无配置文件：默认 zh-CN，请求头 en-US 不生效。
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

  // 显式 en：zh-CN 请求头不覆盖；外观越界错误消息为英文。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "en"\n[main_window]\nopacity = 2.0\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  response = await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }));
  body = await response.json();
  assert.equal(body.locale, 'en');
  assert.equal(body.messages['schema.theme.palette.label'], 'Color palette');
  assert.equal(body.messages['ui.nav.label'], 'Desktop Companion');
  const configBody = await (
    await makeHandler(dir)(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }))
  ).json();
  assert.equal(configBody.ok, false);
  assert.deepEqual(configBody.errors, [
    { field: 'main_window.opacity', message: 'Must be between 0 and 1' },
  ]);

  // language="auto"：请求头 -> 宿主环境 -> zh-CN。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "auto"\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.locale, 'en');
  const autoZhHandler = createI18nHandler({
    env: { XDG_CONFIG_HOME: dir, LANG: 'zh_CN.UTF-8' },
  });
  body = await (await autoZhHandler(makeRequest('GET'))).json();
  assert.equal(body.locale, 'zh-CN');

  // 非法 ui.language：按 zh-CN 解析（不得当作 auto）；GET /config 仍成功（语言不在外观 schema 中）。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "fr"\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(body.locale, 'zh-CN');
  const invalidConfig = await (
    await makeHandler(dir)(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'en-US' }))
  ).json();
  assert.equal(invalidConfig.ok, true);
  assert.equal(invalidConfig.config.ui, undefined);

  // BOT_GLANCE_LANG 覆盖配置与请求头；未知值忽略。
  dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "zh-CN"\n');
  i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir, BOT_GLANCE_LANG: 'en' } });
  body = await (
    await i18nHandler(makeRequest('GET', undefined, { 'X-Bot-Glance-Locale': 'zh-CN' }))
  ).json();
  assert.equal(body.locale, 'en');
});

test('/i18n 与 /config 的 405 错误按请求语言本地化', async () => {
  let dir = await makeTempDir();
  await writeConfig(dir, '[ui]\nlanguage = "en"\n');
  let i18nHandler = createI18nHandler({ env: { XDG_CONFIG_HOME: dir } });
  let response = await i18nHandler(makeRequest('PUT'));
  assert.equal(response.status, 405);
  assert.equal(response.headers.get('allow'), 'GET');
  assert.deepEqual((await response.json()).errors, [
    { field: '', message: 'Unsupported method: PUT' },
  ]);

  const handler = createConfigHandler({ env: { XDG_CONFIG_HOME: dir } });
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

test('POST 不再接受或写入 ui.language，错误语言来自现有配置与请求头', async () => {
  const dir = await makeTempDir();
  const path = await writeConfig(dir, '[ui]\nlanguage = "en"\n[widget]\nsize = 1\n');
  const handler = makeHandler(dir);

  const response = await handler(
    makeRequest('POST', {
      config: {
        main_window: { opacity: 2 },
        theme: { palette: 'nord' },
      },
    }),
  );
  assert.equal(response.status, 200);
  assert.deepEqual((await response.json()).errors, [
    { field: 'main_window.opacity', message: 'Must be between 0 and 1' },
  ]);
  // 旧文件中的 [ui] 节与未知键保持原样。
  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.equal(parsed.ui.language, 'en');
  assert.equal(parsed.widget.size, 1);
});
