import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { createPetAssetsHandler } from '../lib/index.js';
import { LocalizedError } from '../lib/i18n.js';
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
  const handler = createPetAssetsHandler({ manager, env: {} });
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

test('下载错误为 LocalizedError，默认 zh-CN 且支持英文 locale', async () => {
  const base = await makeTempDir();
  const env = { XDG_DATA_HOME: base };
  const files = {
    'config.jsonc': '{"animations":{"idle":["待机"]}}',
    'webm/待机.webm': Buffer.from('video'),
  };
  {
    const { fetchImpl } = makeFetch(files, { failOn: 'webm/待机.webm' });
    await assert.rejects(
      () =>
        downloadPetAssets(env, {
          fetchImpl,
          indexUrl: 'https://index.test/flat',
          cdnBase: 'https://cdn.test',
        }),
      error => {
        assert.ok(error instanceof LocalizedError);
        assert.equal(error.key, 'host.download.file_failed');
        assert.equal(error.message, '下载 webm/待机.webm 失败（HTTP 404）');
        assert.equal(error.format('en'), 'Failed to download webm/待机.webm (HTTP 404)');
        return true;
      },
    );
  }
  {
    const missingIdleFiles = {
      'config.jsonc': '{"animations":{"idle":["不存在"]}}',
      'webm/待机.webm': Buffer.from('video'),
    };
    const { fetchImpl } = makeFetch(missingIdleFiles);
    await assert.rejects(
      () =>
        downloadPetAssets(env, {
          fetchImpl,
          indexUrl: 'https://index.test/flat',
          cdnBase: 'https://cdn.test',
        }),
      error => {
        assert.ok(error instanceof LocalizedError);
        assert.equal(error.key, 'host.download.idle_file_missing');
        assert.equal(error.message, '下载到的素材缺少待机动画 不存在.webm');
        assert.equal(
          error.format('en'),
          'Downloaded assets are missing the idle animation 不存在.webm',
        );
        return true;
      },
    );
  }
  {
    const { fetchImpl } = makeFetch(files, { indexStatus: 502 });
    await assert.rejects(
      () =>
        downloadPetAssets(env, {
          fetchImpl,
          indexUrl: 'https://index.test/flat',
          cdnBase: 'https://cdn.test',
        }),
      error => {
        assert.equal(error.key, 'host.download.index_failed');
        assert.equal(error.format('zh-CN'), '获取素材列表失败（HTTP 502）');
        assert.equal(error.format('en'), 'Failed to fetch the asset list (HTTP 502)');
        return true;
      },
    );
  }
  {
    const noConfigList = { fetchImpl: async () => ({
      ok: true,
      status: 200,
      json: async () => ({ files: [{ name: '/assets/webm/a.webm', size: 1 }] }),
    }) };
    await assert.rejects(
      () =>
        downloadPetAssets(env, {
          fetchImpl: noConfigList.fetchImpl,
          indexUrl: 'https://index.test/flat',
          cdnBase: 'https://cdn.test',
        }),
      error => {
        assert.equal(error.key, 'host.download.config_entry_missing');
        assert.equal(error.format('en'), 'The asset list does not include config.jsonc');
        return true;
      },
    );
  }
  {
    const unreachable = {};
    await assert.rejects(
      () => downloadPetAssets(unreachable, { fetchImpl: async () => ({}) }),
      error => {
        assert.ok(error instanceof LocalizedError);
        assert.equal(error.key, 'host.pets.no_data_dir');
        assert.equal(error.message, '未设置可用的 XDG_DATA_HOME 或 HOME，无法定位桌宠素材目录');
        assert.match(error.format('en'), /^No usable absolute XDG_DATA_HOME or HOME is set/);
        return true;
      },
    );
  }
});

test('素材管理器保存结构化错误并按 snapshot(locale) 渲染', async () => {
  const base = await makeTempDir();
  const env = { XDG_DATA_HOME: base };
  const files = {
    'config.jsonc': '{"animations":{"idle":["待机"]}}',
    'webm/待机.webm': Buffer.from('video'),
  };
  const { fetchImpl } = makeFetch(files, { indexStatus: 500 });
  const manager = createPetAssetsManager(env, {
    fetchImpl,
    indexUrl: 'https://index.test/flat',
    cdnBase: 'https://cdn.test',
  });
  assert.equal(manager.start().status, 'downloading');
  let final = null;
  for (let attempt = 0; attempt < 200; attempt += 1) {
    const snapshot = await manager.snapshot();
    if (snapshot.status === 'error') {
      final = snapshot;
      break;
    }
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  assert.ok(final, '下载失败后应进入 error 状态');
  assert.equal(final.error, '获取素材列表失败（HTTP 500）');
  const english = await manager.snapshot('en');
  assert.equal(english.status, 'error');
  assert.equal(english.error, 'Failed to fetch the asset list (HTTP 500)');
  assert.equal(english.directory, join(base, 'dsh-glance', 'pet-assets'));
  assert.equal(english.ready, false);

  // 非 LocalizedError 的底层异常包装为 host.download.failed，也按 locale 渲染。
  const failingManager = createPetAssetsManager(env, {
    fetchImpl: async () => {
      throw new Error('boom');
    },
    indexUrl: 'https://index.test/flat',
    cdnBase: 'https://cdn.test',
  });
  failingManager.start();
  let wrapped = null;
  for (let attempt = 0; attempt < 200; attempt += 1) {
    const snapshot = await failingManager.snapshot('en');
    if (snapshot.status === 'error') {
      wrapped = snapshot;
      break;
    }
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  assert.ok(wrapped);
  assert.equal(wrapped.error, 'Download failed: boom');
  const zhWrapped = await failingManager.snapshot('zh-CN');
  assert.equal(zhWrapped.error, '下载失败：boom');
});
