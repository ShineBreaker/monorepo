import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  candidateHomes,
  dsBotErrorKey,
  fetchDsBotBots,
  resolveDsBotConnection,
} from '../lib/ds-bot-api.js';
import { createDsBotBotsHandler } from '../lib/index.js';

async function makeTempDir(t) {
  const dir = await mkdtemp(join(tmpdir(), 'dsh-glance-dsbot-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  return dir;
}

async function writeEndpoint(home, baseUrl) {
  await mkdir(join(home, 'bot'), { recursive: true });
  await writeFile(join(home, 'bot', 'api-endpoint.json'), JSON.stringify({ baseUrl }));
}

const request = (method = 'GET', headers = {}) =>
  new Request('http://example.test/api/dsh-glance/ds-bot/bots', { method, headers });

test('resolveDsBotConnection: 端点与 token 的优先级、候选文件与错误码', async t => {
  const home = await makeTempDir(t);
  await writeEndpoint(home, 'http://127.0.0.1:17831/');
  const config = { dsh: { home }, pet: { ds_bot_endpoint: '', ds_bot_token: '' } };

  // 显式配置优先于环境变量。
  assert.deepEqual(
    resolveDsBotConnection(
      { dsh: { home }, pet: { ds_bot_endpoint: 'http://127.0.0.1:9000/', ds_bot_token: 'tok' } },
      { DS_BOT_API_ENDPOINT: 'http://127.0.0.1:9001', DS_BOT_API_TOKEN: 'envtok' },
      { homeDirectory: '/home/tester' },
    ),
    { ok: true, baseUrl: 'http://127.0.0.1:9000', token: 'tok' },
  );
  // 环境变量端点优先于 api-endpoint.json。
  assert.deepEqual(
    resolveDsBotConnection(
      config,
      { DS_BOT_API_ENDPOINT: 'http://127.0.0.1:9001/', DS_BOT_API_TOKEN: 'envtok' },
      { homeDirectory: '/home/tester' },
    ),
    { ok: true, baseUrl: 'http://127.0.0.1:9001', token: 'envtok' },
  );
  // 候选文件 + 环境变量 token。
  assert.deepEqual(
    resolveDsBotConnection(config, { DS_BOT_API_TOKEN: 'envtok' }, { homeDirectory: '/home/tester' }),
    { ok: true, baseUrl: 'http://127.0.0.1:17831', token: 'envtok' },
  );
  // 配置 token 优先于环境变量 token。
  assert.equal(
    resolveDsBotConnection(
      { dsh: { home }, pet: { ds_bot_endpoint: '', ds_bot_token: 'cfgtok' } },
      { DS_BOT_API_TOKEN: 'envtok' },
      { homeDirectory: '/home/tester' },
    ).token,
    'cfgtok',
  );
  assert.deepEqual(
    resolveDsBotConnection(
      { dsh: { home }, pet: { ds_bot_endpoint: 'http://example.com', ds_bot_token: 'tok' } },
      {},
      { homeDirectory: '/home/tester' },
    ),
    { ok: false, code: 'endpoint_invalid' },
  );
  assert.deepEqual(
    resolveDsBotConnection(
      config,
      { DS_BOT_API_ENDPOINT: 'http://example.com', DS_BOT_API_TOKEN: 'tok' },
      { homeDirectory: '/home/tester' },
    ),
    { ok: false, code: 'endpoint_invalid' },
  );
  assert.deepEqual(
    resolveDsBotConnection(
      { dsh: { home }, pet: { ds_bot_endpoint: 'http://127.0.0.1:9000', ds_bot_token: '' } },
      {},
      { homeDirectory: '/home/tester' },
    ),
    { ok: false, code: 'token_missing' },
  );
  assert.deepEqual(
    resolveDsBotConnection(
      { dsh: { home: join(home, 'missing') }, pet: {} },
      {},
      { homeDirectory: '/home/tester' },
    ),
    { ok: false, code: 'endpoint_missing' },
  );
  const badHome = await makeTempDir(t);
  await writeEndpoint(badHome, 'http://example.com');
  assert.deepEqual(
    resolveDsBotConnection({ dsh: { home: badHome }, pet: {} }, {}, { homeDirectory: '/home/tester' }),
    { ok: false, code: 'endpoint_invalid' },
  );
});

test('candidateHomes 按顺序去重并展开 ~', () => {
  assert.deepEqual(
    candidateHomes({ dsh: { home: '~/dsh' } }, { DSH_HOME: '/home/tester/dsh' }, '/home/tester'),
    ['/home/tester/dsh', '/home/tester/.local/share/dsh', '/home/tester/.dsh', '/home/tester/.ds-bot'],
  );
  assert.deepEqual(candidateHomes({ dsh: { home: '/tmp/a' } }, {}, null), ['/tmp/a']);
});

test('fetchDsBotBots 请求 /v1/bots、只返回 bot 摘要并区分失败类型', async () => {
  const requests = [];
  const fetchStub = async (url, init) => {
    requests.push({ url, init });
    return {
      ok: true,
      status: 200,
      json: async () => ({
        bots: [
          { id: 'bot_1', name: '瑞树', role: 'main', busy: true, isMain: true, capabilities: ['x'] },
          { id: '' },
          null,
        ],
      }),
    };
  };
  const result = await fetchDsBotBots({ baseUrl: 'http://127.0.0.1:17830', token: 'tok' }, fetchStub);
  assert.deepEqual(result, {
    ok: true,
    bots: [{ id: 'bot_1', name: '瑞树', role: 'main', busy: true, isMain: true }],
  });
  assert.equal(requests[0].url, 'http://127.0.0.1:17830/v1/bots');
  assert.equal(requests[0].init.headers.authorization, 'Bearer tok');

  assert.deepEqual(
    await fetchDsBotBots({ baseUrl: 'http://127.0.0.1:17830', token: 'tok' }, async () => ({
      ok: false,
      status: 401,
    })),
    { ok: false, code: 'http_status', status: 401 },
  );
  assert.deepEqual(
    await fetchDsBotBots({ baseUrl: 'http://127.0.0.1:17830', token: 'tok' }, async () => {
      throw new Error('offline');
    }),
    { ok: false, code: 'network' },
  );
  assert.deepEqual(
    await fetchDsBotBots(
      { baseUrl: 'http://127.0.0.1:17830', token: 'tok' },
      async () => ({ ok: true, status: 200, json: async () => ({}) }),
    ),
    { ok: false, code: 'invalid_response' },
  );
  assert.deepEqual(
    await fetchDsBotBots({ baseUrl: 'http://127.0.0.1:17830', token: 'tok' }, null),
    { ok: false, code: 'fetch_unavailable' },
  );
});

test('createDsBotBotsHandler 返回 bot 列表且不泄露 token，错误按请求语言本地化', async t => {
  const dir = await makeTempDir(t);
  const configDir = join(dir, 'dsh-glance');
  await mkdir(configDir, { recursive: true });
  const configPath = join(configDir, 'config.toml');
  await writeFile(
    configPath,
    '[pet]\nds_bot_endpoint = "http://127.0.0.1:17830"\nds_bot_token = "secret-token"\n',
  );
  let seenAuth = '';
  const handler = createDsBotBotsHandler({
    env: { XDG_CONFIG_HOME: dir },
    configPath,
    homeDirectory: dir,
    fetch: async (url, init) => {
      seenAuth = init.headers.authorization;
      return { ok: true, status: 200, json: async () => ({ bots: [{ id: 'bot_1', name: '瑞树' }] }) };
    },
  });
  const response = await handler(request('GET'));
  assert.equal(response.status, 200);
  const text = await response.text();
  assert.equal(seenAuth, 'Bearer secret-token');
  assert.ok(!text.includes('secret-token'), '响应不能带出 token');
  assert.deepEqual(JSON.parse(text), {
    ok: true,
    bots: [{ id: 'bot_1', name: '瑞树', role: '', busy: false, isMain: false }],
  });

  const denied = createDsBotBotsHandler({
    env: { XDG_CONFIG_HOME: dir },
    configPath,
    homeDirectory: dir,
    fetch: async () => ({ ok: false, status: 401 }),
  });
  const deniedBody = await (await denied(request('GET'))).json();
  assert.equal(deniedBody.ok, false);
  assert.equal(deniedBody.code, 'http_status');
  assert.equal(deniedBody.status, 401);
  assert.match(deniedBody.error, /401/);

  const english = createDsBotBotsHandler({
    env: { XDG_CONFIG_HOME: dir, DSH_GLANCE_LANG: 'en' },
    configPath,
    homeDirectory: dir,
    fetch: async () => ({ ok: false, status: 401 }),
  });
  const englishBody = await (await english(request('GET'))).json();
  assert.match(englishBody.error, /returned HTTP 401/);

  const post = await handler(request('POST'));
  assert.equal(post.status, 405);
  assert.equal(post.headers.get('allow'), 'GET');

  const noTokenPath = join(configDir, 'config-no-token.toml');
  await writeFile(noTokenPath, '[pet]\nds_bot_endpoint = "http://127.0.0.1:17830"\n');
  const noToken = createDsBotBotsHandler({
    env: { XDG_CONFIG_HOME: dir },
    configPath: noTokenPath,
    homeDirectory: dir,
    fetch: async () => {
      throw new Error('must not fetch');
    },
  });
  const noTokenBody = await (await noToken(request('GET'))).json();
  assert.equal(noTokenBody.ok, false);
  assert.equal(noTokenBody.code, 'token_missing');
  assert.match(noTokenBody.error, /token/);
  assert.equal(dsBotErrorKey('token_missing'), 'host.dsbot.token_missing');
});
