import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { access, mkdtemp, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  createLaunchUrlSync,
  resolveLaunchUrlPath,
  selectLaunchUrl,
  syncLaunchUrl,
} from '../lib/launch-url.js';

const BASE = 'http://127.0.0.1:3080/';
const TOKEN = 'AbC_123-xyz';
const LOGIN_URL = `${BASE}?token=${TOKEN}`;
const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'dsh-glance-launch-url-'));
  directories.push(directory);
  return directory;
}

after(async () => {
  for (const directory of directories) {
    await rm(directory, { recursive: true, force: true });
  }
});

test('launch-url 路径与配置目录同规则：绝对 XDG_CONFIG_HOME 优先，其次绝对 HOME/.config', () => {
  assert.deepEqual(
    resolveLaunchUrlPath({ XDG_CONFIG_HOME: '/xdg', HOME: '/home/user' }),
    { ok: true, path: '/xdg/dsh-glance/launch-url' },
  );
  assert.deepEqual(
    resolveLaunchUrlPath({ XDG_CONFIG_HOME: 'relative', HOME: '/home/user' }),
    { ok: true, path: '/home/user/.config/dsh-glance/launch-url' },
  );
  const missing = resolveLaunchUrlPath({ XDG_CONFIG_HOME: '', HOME: 'relative' });
  assert.equal(missing.ok, false);
  assert.equal(missing.key, 'host.config.no_config_dir');
  assert.equal(typeof missing.message, 'string');
  const missingEn = resolveLaunchUrlPath(
    { XDG_CONFIG_HOME: '', HOME: 'relative' },
    { locale: 'en' },
  );
  assert.equal(missingEn.ok, false);
  assert.equal(missingEn.key, 'host.config.no_config_dir');
  assert.match(missingEn.message, /^No usable absolute XDG_CONFIG_HOME or HOME is set/);
});

test('只从与基址同源同路径、且仅携带一个合法 token 参数的入口里取 URL', () => {
  assert.equal(selectLaunchUrl(BASE, [{ label: 'dsh web', url: LOGIN_URL }]), LOGIN_URL);
  assert.equal(
    selectLaunchUrl(
      'http://127.0.0.1:3080/ui/',
      [
        { label: 'qr', url: 'http://127.0.0.1:3080/ui/?qr=abc' },
        { label: 'dsh web', url: `http://127.0.0.1:3080/ui/?token=${TOKEN}` },
      ],
    ),
    `http://127.0.0.1:3080/ui/?token=${TOKEN}`,
  );

  for (const [base, entries] of [
    [BASE, [{ label: 'other', url: 'http://127.0.0.1:3081/?token=abc' }]],
    [BASE, [{ label: 'other', url: 'http://localhost:3080/?token=abc' }]],
    ['http://127.0.0.1:3080/ui/', [{ label: 'other', url: 'http://127.0.0.1:3080/?token=abc' }]],
    [BASE, [{ label: 'other', url: 'http://127.0.0.1:3080/?mode=extra&token=abc' }]],
    [BASE, [{ label: 'other', url: 'http://127.0.0.1:3080/?token=abc&token=def' }]],
    [BASE, [{ label: 'other', url: 'http://127.0.0.1:3080/?token=' }]],
    [BASE, [{ label: 'other', url: 'http://127.0.0.1:3080/?token=bad.token' }]],
    [BASE, [{ label: 'other', url: 'http://127.0.0.1:3080/?token=abc#frag' }]],
    [BASE, [{ label: 'other', url: 'http://user@127.0.0.1:3080/?token=abc' }]],
    [BASE, [{ label: 'other', url: 'not a url' }]],
    [BASE, []],
    ['not a url', []],
  ]) {
    assert.equal(selectLaunchUrl(base, entries), undefined, JSON.stringify({ base, entries }));
  }
});

test('同步 launch-url：写入 0600 文件、保留同目录文件、不匹配的入口不创建文件', async () => {
  const base = await makeTempDir();
  const env = { XDG_CONFIG_HOME: base };
  const target = join(base, 'dsh-glance', 'launch-url');

  const skipped = await syncLaunchUrl(BASE, [{ label: 'other', url: `${BASE}?qr=1` }], { env });
  assert.equal(skipped.ok, false);
  assert.equal(skipped.reason, 'no-entry');
  await assert.rejects(access(join(base, 'dsh-glance')));

  const saved = await syncLaunchUrl(BASE, [{ label: 'dsh web', url: LOGIN_URL }], { env });
  assert.equal(saved.ok, true);
  assert.equal(saved.path, target);
  assert.equal(await readFile(target, 'utf8'), `${LOGIN_URL}\n`);
  assert.equal((await stat(target)).mode & 0o777, 0o600);
  assert.equal((await stat(join(base, 'dsh-glance'))).mode & 0o777, 0o700);

  await writeFile(join(base, 'dsh-glance', 'config.toml'), '[dsh]\n');
  const replacement = `${BASE}?token=NewToken123`;
  const updated = await syncLaunchUrl(BASE, [{ url: replacement }], { env });
  assert.equal(updated.ok, true);
  assert.equal(await readFile(target, 'utf8'), `${replacement}\n`);
  assert.deepEqual((await readdir(join(base, 'dsh-glance'))).sort(), ['config.toml', 'launch-url']);
});

test('同步监听器等事件的其他监听器追加完入口后再写盘', async () => {
  const base = await makeTempDir();
  const env = { XDG_CONFIG_HOME: base };
  const entries = [];
  const listener = createLaunchUrlSync({ env });
  listener(BASE, entries);
  // 认证提供者通常在本插件之后才追加带 token 的入口。
  entries.push({ label: 'dsh web', url: LOGIN_URL });
  const target = join(base, 'dsh-glance', 'launch-url');
  for (let attempt = 0; attempt < 50; attempt += 1) {
    try {
      if ((await readFile(target, 'utf8')) === `${LOGIN_URL}\n`) break;
    } catch {
      // 还没写完，稍等下一轮
    }
    await new Promise(resolve => setTimeout(resolve, 10));
  }
  assert.equal(await readFile(target, 'utf8'), `${LOGIN_URL}\n`);
});

test('同步 launch-url 的配置目录错误遵循 locale 选项（默认 zh-CN）', async () => {
  const zh = await syncLaunchUrl(BASE, [{ label: 'dsh web', url: LOGIN_URL }], { env: {} });
  assert.equal(zh.ok, false);
  assert.equal(zh.reason, 'no-config-dir');
  assert.equal(
    zh.message,
    '未设置可用的 XDG_CONFIG_HOME 或 HOME（需要绝对路径），无法定位 dsh-glance 配置目录',
  );
  const en = await syncLaunchUrl(BASE, [{ label: 'dsh web', url: LOGIN_URL }], {
    env: {},
    locale: 'en',
  });
  assert.equal(en.ok, false);
  assert.equal(en.reason, 'no-config-dir');
  assert.match(en.message, /^No usable absolute XDG_CONFIG_HOME or HOME is set/);
});
