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
import { apply, createConfigHandler, inject, name } from '../lib/index.js';
import { parseToml } from '../lib/toml.js';
import {
  SECTION_ORDER,
  defaultConfig,
  schemaEntries,
} from '../lib/schema.js';

const URL = 'http://127.0.0.1/api/dsh-glance/config';
const CONFIG_PATH = '/api/dsh-glance/config';
const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'dsh-glance-plugin-http-'));
  directories.push(directory);
  return directory;
}

after(async () => {
  for (const directory of directories) {
    await rm(directory, { recursive: true, force: true });
  }
});

function makeRequest(method, body) {
  const init = { method };
  if (body !== undefined) {
    init.headers = { 'content-type': 'application/json' };
    init.body = typeof body === 'string' ? body : JSON.stringify(body);
  }
  return new Request(URL, init);
}

function makeHandler(dir) {
  return createConfigHandler({ env: { XDG_CONFIG_HOME: dir } });
}

test('宿主插件导出与 apply 注册的精确 Fetch 路由形状正确', () => {
  assert.equal(name, 'dsh-glance-plugin');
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

  assert.equal(effects.length, 3);
  assert.equal(effects[0].label, 'dsh-glance: config route');
  assert.equal(typeof effects[0].disposer, 'function');
  assert.equal(effects[1].label, 'dsh-glance: pet assets route');
  assert.equal(typeof effects[1].disposer, 'function');
  assert.equal(effects[2].label, 'dsh-glance: launch URL sync');
  assert.equal(typeof effects[2].disposer, 'function');
  assert.equal(listeners.length, 1);
  assert.equal(listeners[0].name, 'webserver/entry-url');
  assert.equal(typeof listeners[0].listener, 'function');
  assert.equal(routes.length, 2);
  assert.equal(routes[0].path, CONFIG_PATH);
  assert.deepEqual(routes[0].methods, ['GET', 'POST']);
  assert.equal(routes[0].requestBody, 'buffered');
  assert.equal(typeof routes[0].fetch, 'function');
  assert.equal(routes[1].path, '/api/dsh-glance/pet-assets');
  assert.deepEqual(routes[1].methods, ['GET', 'POST']);
  assert.equal(routes[1].requestBody, 'buffered');
  assert.equal(typeof routes[1].fetch, 'function');
});

test('GET 缺失文件返回默认配置、路径与 schema，不创建目录', async () => {
  const dir = await makeTempDir();
  const handler = makeHandler(dir);

  const response = await handler(makeRequest('GET'));
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('content-type'), 'application/json; charset=utf-8');
  const body = await response.json();

  assert.equal(body.ok, true);
  assert.equal(body.path, join(dir, 'dsh-glance', 'config.toml'));
  assert.deepEqual(body.config, defaultConfig());
  assert.deepEqual(body.schema, schemaEntries());
  assert.equal(body.schema.length, 25);
  assert.deepEqual(body.pets, []);
  assert.deepEqual(body.hiddenPets, []);
  assert.equal(body.managedAssets, false);
  await assert.rejects(access(join(dir, 'dsh-glance')));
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
  const path = join(dir, 'dsh-glance', 'config.toml');
  await mkdir(join(dir, 'dsh-glance'));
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
  const path = join(dir, 'dsh-glance', 'config.toml');
  await mkdir(join(dir, 'dsh-glance'));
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

  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.widget.size, 64);
  assert.equal(parsed.widget.tag, 'keep');
  assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080/');
  assert.equal(parsed.dsh.handwritten, 'keep');
  assert.equal(parsed.custom.flag, true);
  assert.match(text, /\[main_window\][\s\S]*opacity = 0\.9\n/);
  assert.match(text, /\[widget\][\s\S]*opacity = 0\.92\n/);
  assert.equal((await stat(path)).mode & 0o777, 0o600);
  assert.deepEqual(await readdir(join(dir, 'dsh-glance')), ['config.toml']);
});

test('POST 校验失败返回 HTTP 200 的 ok:false，逐字段报错且不写盘', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'dsh-glance', 'config.toml');
  await mkdir(join(dir, 'dsh-glance'));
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
  assert.deepEqual(await readdir(join(dir, 'dsh-glance')), ['config.toml']);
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
  await assert.rejects(access(join(dir, 'dsh-glance')));

  const badJson = await handler(makeRequest('POST', '{'));
  assert.equal(badJson.status, 400);
  assert.equal(badJson.headers.get('content-type'), 'application/json; charset=utf-8');
  const badJsonBody = await badJson.json();
  assert.equal(badJsonBody.ok, false);
  assert.equal(badJsonBody.errors[0].field, '');
});

test('POST 允许修复旧文件里的越界值，但旧文件解析失败时安全失败', async () => {
  const dir = await makeTempDir();
  const path = join(dir, 'dsh-glance', 'config.toml');
  await mkdir(join(dir, 'dsh-glance'));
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
  const path = join(dir, 'dsh-glance', 'config.toml');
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
  }
});

test('schema 与保存输出的键顺序一致（25 个字段全部来自 schema）', () => {
  const keys = schemaEntries().map(entry => entry.key);
  assert.equal(keys.length, 25);
  assert.deepEqual(
    [...new Set(keys.map(key => key.split('.')[0]))],
    SECTION_ORDER,
  );
});
