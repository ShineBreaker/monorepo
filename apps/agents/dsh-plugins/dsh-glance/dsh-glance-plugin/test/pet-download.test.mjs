import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { createPetAssetsHandler } from '../lib/index.js';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  DSH_PET_VERSION,
  createPetAssetsManager,
  downloadPetAssets,
  petAssetsReady,
  safeAssetRelative,
} from '../lib/pet-download.js';

const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'dsh-glance-pet-download-'));
  directories.push(directory);
  return directory;
}

after(async () => {
  for (const directory of directories) {
    await rm(directory, { recursive: true, force: true });
  }
});

function makeFetch(files, options = {}) {
  const calls = [];
  const cache = new Map();
  const fetchImpl = async (url, init) => {
    calls.push({ url, method: init?.method ?? 'GET' });
    if (url === 'https://index.test/flat') {
      if (options.indexStatus && options.indexStatus !== 200) {
        return new Response('no', { status: options.indexStatus });
      }
      return new Response(
        JSON.stringify({
          files: Object.entries(files).map(([relative, content]) => ({
            name: `/assets/${relative}`,
            size: Buffer.byteLength(content),
          })),
        }),
        { status: 200 },
      );
    }
    for (const [relative, content] of Object.entries(files)) {
      const suffix = relative
        .split('/')
        .map(encodeURIComponent)
        .join('/');
      if (url === `https://cdn.test/assets/${suffix}`) {
        if (options.failOn === relative) return new Response('nope', { status: 404 });
        if (options.cached) cache.set(url, content);
        return new Response(cache.get(url) ?? content, { status: 200 });
      }
    }
    return new Response('missing', { status: 404 });
  };
  return { fetchImpl, calls };
}

test('safeAssetRelative 只接受 /assets/ 下的安全相对路径', () => {
  assert.equal(safeAssetRelative('/assets/config.jsonc'), 'config.jsonc');
  assert.equal(safeAssetRelative('/assets/webm/待机.webm'), 'webm/待机.webm');
  for (const bad of [
    null,
    '/package/package.json',
    '/assets/',
    '/assets/../secret',
    '/assets/webm/../../x',
    '/assets/webm/./x',
    '/assets/webm\\x',
    '/assets//x',
  ]) {
    assert.equal(safeAssetRelative(bad), null, String(bad));
  }
});

test('downloadPetAssets 下载素材、校验 config 并原子替换旧目录', async () => {
  const base = await makeTempDir();
  const env = { XDG_DATA_HOME: base };
  const target = join(base, 'dsh-glance', 'pet-assets');
  await mkdir(target, { recursive: true });
  await writeFile(join(target, 'config.jsonc'), 'old');

  const files = {
    'config.jsonc': '{"animations":{"idle":["待机呼吸"]}}',
    'webm/待机呼吸.webm': Buffer.from('fake-webm-bytes'),
    'fonts/font.ttf': Buffer.from('font'),
  };
  const { fetchImpl, calls } = makeFetch(files);
  const progress = [];
  const result = await downloadPetAssets(env, {
    fetchImpl,
    indexUrl: 'https://index.test/flat',
    cdnBase: 'https://cdn.test',
    onProgress: (done, total) => progress.push([done, total]),
  });

  assert.equal(result.directory, target);
  assert.equal(result.files, 3);
  assert.equal(progress.at(-1)[0], 3);
  assert.equal(progress.at(-1)[1], 3);
  assert.equal(
    await readFile(join(target, 'config.jsonc'), 'utf8'),
    files['config.jsonc'],
  );
  assert.deepEqual(
    await readFile(join(target, 'webm', '待机呼吸.webm')),
    files['webm/待机呼吸.webm'],
  );
  assert.equal(await petAssetsReady(target), true);
  assert.equal(calls.filter(call => call.url === 'https://index.test/flat').length, 1);
  const leftovers = (await readdir(join(base, 'dsh-glance'))).filter(name =>
    name.startsWith('.'),
  );
  assert.deepEqual(leftovers, []);
  assert.deepEqual(
    (await readdir(join(base, 'dsh-glance'))).sort(),
    ['pet-assets'],
  );
});

test('下载失败时保留旧素材并清理临时目录，已下载版本固定为 0.4.14 的说明可读', async () => {
  assert.equal(DSH_PET_VERSION, '0.4.14');
  const base = await makeTempDir();
  const env = { XDG_DATA_HOME: base };
  const target = join(base, 'dsh-glance', 'pet-assets');
  await mkdir(target, { recursive: true });
  await writeFile(join(target, 'config.jsonc'), '{"old":true}');
  const files = {
    'config.jsonc': '{"animations":{"idle":["待机"]}}',
    'webm/待机.webm': Buffer.from('video'),
  };
  const { fetchImpl } = makeFetch(files, { failOn: 'webm/待机.webm' });
  await assert.rejects(
    () =>
      downloadPetAssets(env, {
        fetchImpl,
        indexUrl: 'https://index.test/flat',
        cdnBase: 'https://cdn.test',
      }),
    /下载 webm\/待机\.webm 失败/,
  );
  assert.equal(await readFile(join(target, 'config.jsonc'), 'utf8'), '{"old":true}');
  const names = await readdir(join(base, 'dsh-glance'));
  assert.deepEqual(names, ['pet-assets']);
});

test('下载到的 config 缺少待机动画文件时判失败', async () => {
  const base = await makeTempDir();
  const env = { XDG_DATA_HOME: base };
  const target = join(base, 'dsh-glance', 'pet-assets');
  const files = {
    'config.jsonc': '{"animations":{"idle":["不存在"]}}',
    'webm/待机.webm': Buffer.from('video'),
  };
  const { fetchImpl } = makeFetch(files);
  await assert.rejects(
    () =>
      downloadPetAssets(env, {
        fetchImpl,
        indexUrl: 'https://index.test/flat',
        cdnBase: 'https://cdn.test',
      }),
    /缺少待机动画/,
  );
  await assert.rejects(readdir(target));
});

test('pet-assets 路由支持 GET 状态、POST 启动与 405 拒绝', async () => {
  let starts = 0;
  const manager = {
    start() {
      starts += 1;
      return { status: 'downloading', done: 1, total: 5, error: '' };
    },
    async snapshot() {
      return { status: 'ready', done: 5, total: 5, error: '', directory: '/x', ready: true };
    },
  };
  const handler = createPetAssetsHandler({ manager });
  const url = 'http://127.0.0.1/api/dsh-glance/pet-assets';
  const get = await handler(new Request(url));
  assert.equal(get.status, 200);
  const snapshot = await get.json();
  assert.equal(snapshot.ok, true);
  assert.equal(snapshot.status, 'ready');

  const post = await handler(new Request(url, { method: 'POST' }));
  assert.equal(post.status, 200);
  const started = await post.json();
  assert.equal(started.ok, true);
  assert.equal(started.status, 'downloading');
  assert.equal(starts, 1);

  const rejected = await handler(new Request(url, { method: 'DELETE' }));
  assert.equal(rejected.status, 405);
  assert.equal(rejected.headers.get('allow'), 'GET, POST');
});

test('素材下载管理器把状态从下载中推进到 ready', async () => {
  const base = await makeTempDir();
  const env = { XDG_DATA_HOME: base };
  const files = {
    'config.jsonc': '{"animations":{"idle":["待机"]}}',
    'webm/待机.webm': Buffer.from('video'),
  };
  const { fetchImpl } = makeFetch(files);
  const manager = createPetAssetsManager(env, {
    fetchImpl,
    indexUrl: 'https://index.test/flat',
    cdnBase: 'https://cdn.test',
  });
  assert.equal((await manager.snapshot()).status, 'idle');
  assert.equal(manager.start().status, 'downloading');
  for (let attempt = 0; attempt < 200; attempt += 1) {
    const snapshot = await manager.snapshot();
    if (snapshot.status === 'ready' || snapshot.status === 'error') break;
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  const final = await manager.snapshot();
  assert.equal(final.status, 'ready', final.error);
  assert.equal(final.ready, true);
  assert.equal(final.total, 2);
});
