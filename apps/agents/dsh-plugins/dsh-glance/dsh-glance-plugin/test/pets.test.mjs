import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  discoverPetReport,
  discoverPets,
  isValidPetId,
  parseJsonc,
  resolveManagedAssetsDirectory,
} from '../lib/pets.js';
import { messagesFor } from '../lib/i18n.js';

const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'dsh-glance-pets-'));
  directories.push(directory);
  return directory;
}

async function writeFileAt(path, contents) {
  await mkdir(join(path, '..'), { recursive: true });
  await writeFile(path, contents);
}

after(async () => {
  for (const directory of directories) {
    await rm(directory, { recursive: true, force: true });
  }
});

test('JSONC 解析与 pet id 校验', () => {
  const parsed = parseJsonc(`{
    // 行注释
    "pets": [
      {"id": "main", "name": "带 // 的名字"}, /* 块注释 */
    ],
  }`);
  assert.deepEqual(parsed, { pets: [{ id: 'main', name: '带 // 的名字' }] });
  assert.equal(parseJsonc('{ "a": /* 未闭合 '), null);
  assert.equal(parseJsonc('[1,2,3]'), null);
  assert.equal(parseJsonc('{broken'), null);

  for (const id of ['main', '蓝毛小女仆', 'a-b_c', 'x'.repeat(64)]) {
    assert.equal(isValidPetId(id), true, id);
  }
  for (const id of ['', '.', '..', 'a/b', 'a\\b', 'a:b', 'a\u0000b', 'x'.repeat(65), 1]) {
    assert.equal(isValidPetId(id), false, String(id));
  }
});

test('discoverPets 读取显式素材目录、用户主配置与 pet pack，并过滤网页专属宠物', async () => {
  const base = await makeTempDir();
  const assets = join(base, 'assets');
  const userRoot = join(base, 'dsh-pet');
  await mkdir(join(assets, 'webm'), { recursive: true });
  await writeFileAt(
    join(assets, 'config.jsonc'),
    `{
      // 默认素材
      "pets": [
        {"id": "main", "name": "主宠", "display": "both"},
        {"id": "desk", "name": "桌面", "display": "desktop"},
        {"id": "hidden", "name": "网页", "display": "web"}
      ]
    }`,
  );
  const config = {
    dsh: { home: base },
    pet: { assets_dir: assets },
  };
  const env = { HOME: base };

  assert.deepEqual(await discoverPets(config, env), [
    { id: 'main', name: '主宠', display: 'both', source: 'main' },
    { id: 'desk', name: '桌面', display: 'desktop', source: 'main' },
  ]);

  // 用户主配置覆盖主条目 pets（按 dsh-pet 的规则替换列表）
  await writeFileAt(
    join(userRoot, 'main-config.jsonc'),
    `{"pets": [
      {"id": "main", "name": "改名主宠", "display": "both"},
      {"id": "none", "name": "隐藏", "display": "none"}
    ]}`,
  );
  // 扩展包里的桌宠追加在后面；重复 id 跳过，无效 id 跳过
  await writeFileAt(
    join(userRoot, 'pet', 'pack1-config.jsonc'),
    `{"pets": [
      {"id": "extra", "name": "额外", "display": "desktop"},
      {"id": "main", "name": "重复", "display": "desktop"},
      {"id": "bad/id", "name": "坏", "display": "desktop"},
      {"id": "webpack", "name": "网页包宠", "display": "web"}
    ]}`,
  );
  assert.deepEqual(await discoverPets(config, env), [
    { id: 'main', name: '改名主宠', display: 'both', source: 'main' },
    { id: 'extra', name: '额外', display: 'desktop', source: 'pack1' },
  ]);
});

test('resolveManagedAssetsDirectory 遵循 XDG_DATA_HOME / HOME/.local/share 规则', () => {
  assert.deepEqual(resolveManagedAssetsDirectory({ XDG_DATA_HOME: '/data', HOME: '/home/u' }), {
    ok: true,
    directory: '/data/dsh-glance/pet-assets',
  });
  assert.deepEqual(resolveManagedAssetsDirectory({ HOME: '/home/u' }), {
    ok: true,
    directory: '/home/u/.local/share/dsh-glance/pet-assets',
  });
  const failed = resolveManagedAssetsDirectory({ XDG_DATA_HOME: 'relative', HOME: 'relative' });
  assert.equal(failed.ok, false);
  assert.equal(failed.key, 'host.pets.no_data_dir');
  assert.equal(failed.message, messagesFor('zh-CN')['host.pets.no_data_dir']);
  assert.equal(
    failed.message,
    '未设置可用的 XDG_DATA_HOME 或 HOME，无法定位桌宠素材目录',
  );
});

test('discoverPetReport 优先使用 dsh-glance 下载的素材，忽略 dsh-pet 用户层的隐藏配置', async () => {
  const base = await makeTempDir();
  const profileAssets = join(base, 'profiles', 'web', 'node_modules', 'dsh-pet', 'assets');
  await mkdir(join(profileAssets, 'webm'), { recursive: true });
  await writeFileAt(
    join(profileAssets, 'config.jsonc'),
    '{"pets": [{"id": "main", "name": "旧主宠", "display": "both"}]}',
  );
  await writeFileAt(
    join(base, 'dsh-pet', 'main-config.jsonc'),
    '{"pets": [{"id": "main", "name": "旧主宠", "display": "web"}]}',
  );
  const legacyEnv = { HOME: base, XDG_DATA_HOME: join(base, 'empty-data') };
  const config = { dsh: { home: base }, pet: { assets_dir: '' } };
  assert.deepEqual(await discoverPetReport(config, legacyEnv), {
    pets: [],
    hiddenPets: [{ id: 'main', name: '旧主宠', display: 'web', source: 'main' }],
    managed: false,
  });

  const dataDir = join(base, 'xdg-data');
  const managed = join(dataDir, 'dsh-glance', 'pet-assets');
  await mkdir(join(managed, 'webm'), { recursive: true });
  await writeFileAt(
    join(managed, 'config.jsonc'),
    '{"pets": [{"id": "main", "name": "下载主宠", "display": "both"}, {"id": "webonly", "name": "网页", "display": "web"}], "animations": {"idle": ["待机"]}}',
  );
  const env = { HOME: base, XDG_DATA_HOME: dataDir };
  assert.deepEqual(await discoverPetReport(config, env), {
    pets: [{ id: 'main', name: '下载主宠', display: 'both', source: 'main' }],
    hiddenPets: [{ id: 'webonly', name: '网页', display: 'web', source: 'main' }],
    managed: true,
  });
});

test('discoverPets 按 profile 自动查找素材，缺目录或无效显式路径时安全返回空', async () => {
  const base = await makeTempDir();
  const assets = join(base, 'profiles', 'web', 'node_modules', 'dsh-pet', 'assets');
  await mkdir(join(assets, 'webm'), { recursive: true });
  await writeFileAt(
    join(assets, 'config.jsonc'),
    `{"pets": [{"id": "main", "name": "自动发现", "display": "both"}]}`,
  );
  assert.deepEqual(
    await discoverPets({ dsh: { home: base }, pet: { assets_dir: '' } }, { HOME: base }),
    [{ id: 'main', name: '自动发现', display: 'both', source: 'main' }],
  );
  assert.deepEqual(
    await discoverPets({ dsh: { home: base }, pet: { assets_dir: join(base, 'missing') } }, { HOME: base }),
    [],
  );
  assert.deepEqual(await discoverPets({ dsh: { home: '' }, pet: { assets_dir: '' } }, {}), []);
  assert.deepEqual(await discoverPets(null, {}), []);
});
