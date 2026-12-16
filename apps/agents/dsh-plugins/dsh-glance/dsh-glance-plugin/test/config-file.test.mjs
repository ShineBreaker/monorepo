import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import {
  access,
  chmod,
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
  loadConfigFile,
  resolveConfigPath,
  saveConfigFile,
} from '../lib/config-file.js';
import { parseToml } from '../lib/toml.js';
import { defaultConfig } from '../lib/schema.js';

const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'dsh-glance-plugin-'));
  directories.push(directory);
  return directory;
}

after(async () => {
  for (const directory of directories) {
    await rm(directory, { recursive: true, force: true });
  }
});

test('配置路径解析：绝对 XDG_CONFIG_HOME 优先，其次绝对 HOME/.config，否则报错', () => {
  assert.deepEqual(
    resolveConfigPath({ XDG_CONFIG_HOME: '/xdg', HOME: '/home/user' }),
    { ok: true, path: '/xdg/dsh-glance/config.toml' },
  );
  assert.deepEqual(
    resolveConfigPath({ XDG_CONFIG_HOME: 'relative', HOME: '/home/user' }),
    { ok: true, path: '/home/user/.config/dsh-glance/config.toml' },
  );
  assert.deepEqual(
    resolveConfigPath({ XDG_CONFIG_HOME: '', HOME: '/home/user' }),
    { ok: true, path: '/home/user/.config/dsh-glance/config.toml' },
  );
  assert.deepEqual(resolveConfigPath({ HOME: '/home/user' }), {
    ok: true,
    path: '/home/user/.config/dsh-glance/config.toml',
  });

  for (const env of [
    {},
    { XDG_CONFIG_HOME: '', HOME: '' },
    { XDG_CONFIG_HOME: 'relative', HOME: 'relative' },
    { XDG_CONFIG_HOME: '', HOME: 'relative' },
    { HOME: '' },
  ]) {
    const result = resolveConfigPath(env);
    assert.equal(result.ok, false, JSON.stringify(env));
    assert.equal(typeof result.message, 'string');
    assert.ok(result.message.length > 0);
  }
});

test('缺失配置文件返回默认配置，且不创建目录或文件', async () => {
  const base = await makeTempDir();
  const path = join(base, 'missing', 'dsh-glance', 'config.toml');
  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  assert.deepEqual(loaded.config, defaultConfig());
  await assert.rejects(access(join(base, 'missing')));
});

test('保存时创建 0700 目录与 0600 文件，浮点字段写成 1.0 / 0.0', async () => {
  const base = await makeTempDir();
  const path = join(base, 'xdg', 'dsh-glance', 'config.toml');
  const config = defaultConfig();
  config.main_window.opacity = 1;
  config.widget.opacity = 0;
  config.widget.size = 128;

  await saveConfigFile(path, {}, config);

  assert.equal((await stat(path)).mode & 0o777, 0o600);
  assert.equal((await stat(join(base, 'xdg', 'dsh-glance'))).mode & 0o777, 0o700);

  const text = await readFile(path, 'utf8');
  assert.match(text, /\[main_window\][\s\S]*opacity = 1\.0\n/);
  assert.match(text, /\[widget\][\s\S]*opacity = 0\.0\n/);
  assert.match(text, /size = 128\n/);
  assert.ok(text.indexOf('[dsh]') < text.indexOf('[main_window]'));
  assert.ok(text.indexOf('[main_window]') < text.indexOf('[widget]'));

  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  assert.deepEqual(loaded.config, config);
  assert.deepEqual(await readdir(join(base, 'xdg', 'dsh-glance')), ['config.toml']);
});

test('保存保留手写的未知键与未知表，并把已有文件权限收口为 0600', async () => {
  const base = await makeTempDir();
  const path = join(base, 'config.toml');
  await writeFile(
    path,
    `# 手写注释
top = "root"

[dsh]
url = "http://127.0.0.1:3080"
custom = "keep me"

[extra]
foo = [1, 2]

[widget]
size = 10
pos_x = 5
handwritten = true
`,
  );
  await chmod(path, 0o644);

  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  assert.equal(loaded.config.widget.size, 10);

  const updated = loaded.config;
  updated.widget.size = 64;
  await saveConfigFile(path, loaded.document, updated);

  assert.equal((await stat(path)).mode & 0o777, 0o600);
  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.top, 'root');
  // 读出时规范化为带尾斜杠的基址，写回后文件与 Rust 运行时形态一致。
  assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080/');
  assert.equal(parsed.dsh.custom, 'keep me');
  assert.equal(parsed.widget.handwritten, true);
  assert.equal(parsed.widget.pos_x, 5);
  assert.equal(parsed.widget.size, 64);
  assert.deepEqual(parsed.extra.foo, [1, 2]);
  assert.match(text, /\[main_window\][\s\S]*opacity = 0\.9\n/);
  assert.match(text, /\[widget\][\s\S]*opacity = 0\.92\n/);
  assert.deepEqual(await readdir(base), ['config.toml']);
});

test('保存保留未知键的浮点类型与未知空表', async () => {
  const base = await makeTempDir();
  const path = join(base, 'config.toml');
  await writeFile(
    path,
    `[extra]
ratio = 1.0
list = [2.0, 3]

[empty]
`,
  );

  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  const updated = loaded.config;
  updated.widget.size = 60;
  await saveConfigFile(path, loaded.document, updated);

  const text = await readFile(path, 'utf8');
  assert.match(text, /ratio = 1\.0\n/);
  assert.match(text, /list = \[2\.0, 3\]/);
  assert.match(text, /\[empty\]/);
  const parsed = parseToml(text);
  assert.equal(parsed.extra.ratio, 1);
  assert.deepEqual(parsed.extra.list, [2, 3]);
  assert.equal(parsed.widget.size, 60);
});

test('解析失败与越界值在加载时报告，不修改文件', async () => {
  const base = await makeTempDir();
  const broken = join(base, 'broken.toml');
  await writeFile(broken, 'x = { a = 1 }\n');
  const parseFailed = await loadConfigFile(broken);
  assert.equal(parseFailed.ok, false);
  assert.equal(parseFailed.errors.length, 1);
  assert.equal(parseFailed.errors[0].field, '');
  assert.match(parseFailed.errors[0].message, /TOML 解析失败/);

  const outOfRange = join(base, 'range.toml');
  await writeFile(outOfRange, '[widget]\nsize = 1\n');
  const rangeFailed = await loadConfigFile(outOfRange);
  assert.equal(rangeFailed.ok, false);
  assert.deepEqual(rangeFailed.errors, [
    { field: 'widget.size', message: '必须在 8 到 256 之间' },
  ]);

  const wrongSection = join(base, 'section.toml');
  await writeFile(wrongSection, 'dsh = 5\n');
  const sectionFailed = await loadConfigFile(wrongSection);
  assert.equal(sectionFailed.ok, false);
  assert.deepEqual(sectionFailed.errors, [
    { field: 'dsh', message: '必须是表对象' },
  ]);
});

test('保存时缺少某节会补上表，未知空目录不会被意外创建', async () => {
  const base = await makeTempDir();
  const path = join(base, 'nested', 'config.toml');
  await mkdir(join(base, 'nested'));
  await saveConfigFile(path, { only: { value: 1 } }, defaultConfig());
  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.equal(parsed.only.value, 1);
  assert.equal(parsed.dsh.retry_max_attempts, 5);
  assert.equal(parsed.main_window.width, 1100);
  assert.equal(parsed.widget.size, 52);
  assert.deepEqual(await readdir(join(base, 'nested')), ['config.toml']);
});

test('保存保留 [pet.positions.*] 子表、带引号的中文/点号键与其它手写表', async () => {
  const base = await makeTempDir();
  const path = join(base, 'config.toml');
  await writeFile(
    path,
    `[dsh]
custom = "keep"

[pet]
layer = "top"

[pet.positions.main]
x = 10
y = 20

[pet.positions."蓝毛小女仆"]
x = -5
y = 6

[pet.positions."a.b"]
x = 7
y = 8

[extra]
foo = 1
`,
  );
  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  const updated = loaded.config;
  updated.pet.layer = 'overlay';
  await saveConfigFile(path, loaded.document, updated);

  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.pet.layer, 'overlay');
  assert.equal(parsed.pet.positions.main.x, 10);
  assert.equal(parsed.pet.positions.main.y, 20);
  assert.equal(parsed.pet.positions['蓝毛小女仆'].x, -5);
  assert.equal(parsed.pet.positions['蓝毛小女仆'].y, 6);
  assert.equal(parsed.pet.positions['a.b'].x, 7);
  assert.equal(parsed.pet.positions['a.b'].y, 8);
  assert.equal(parsed.dsh.custom, 'keep');
  assert.equal(parsed.extra.foo, 1);
  assert.deepEqual(await readdir(base), ['config.toml']);
});
