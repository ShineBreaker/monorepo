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
  readConfigDocument,
  readConfigLanguage,
  resolveConfigDirectory,
  resolveConfigPath,
  saveConfigFile,
} from '../lib/config-file.js';
import { LocalizedError, messagesFor } from '../lib/i18n.js';
import { parseToml } from '../lib/toml.js';
import { defaultConfig } from '../lib/schema.js';

const directories = [];

async function makeTempDir() {
  const directory = await mkdtemp(join(tmpdir(), 'bot-glance-dsh-plugin-'));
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
    { ok: true, path: '/xdg/bot-glance/config.toml' },
  );
  assert.deepEqual(
    resolveConfigPath({ XDG_CONFIG_HOME: 'relative', HOME: '/home/user' }),
    { ok: true, path: '/home/user/.config/bot-glance/config.toml' },
  );
  assert.deepEqual(
    resolveConfigPath({ XDG_CONFIG_HOME: '', HOME: '/home/user' }),
    { ok: true, path: '/home/user/.config/bot-glance/config.toml' },
  );
  assert.deepEqual(resolveConfigPath({ HOME: '/home/user' }), {
    ok: true,
    path: '/home/user/.config/bot-glance/config.toml',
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
    assert.equal(result.key, 'host.config.no_config_dir');
    assert.equal(typeof result.message, 'string');
    assert.ok(result.message.length > 0);
    assert.equal(result.message, messagesFor('zh-CN')['host.config.no_config_dir']);
    const english = resolveConfigPath(env, { locale: 'en' });
    assert.equal(english.key, 'host.config.no_config_dir');
    assert.equal(english.message, messagesFor('en')['host.config.no_config_dir']);
  }
  const direct = resolveConfigDirectory({}, { locale: 'en' });
  assert.equal(direct.ok, false);
  assert.equal(direct.key, 'host.config.no_config_dir');
  assert.equal(typeof direct.message, 'string');
});

test('缺失配置文件返回默认配置，且不创建目录或文件', async () => {
  const base = await makeTempDir();
  const path = join(base, 'missing', 'bot-glance', 'config.toml');
  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  assert.deepEqual(loaded.config, defaultConfig());
  await assert.rejects(access(join(base, 'missing')));
});

test('保存时创建 0700 目录与 0600 文件，浮点字段写成 1.0 / 0.0', async () => {
  const base = await makeTempDir();
  const path = join(base, 'xdg', 'bot-glance', 'config.toml');
  const config = defaultConfig();
  config.main_window.opacity = 1;

  await saveConfigFile(path, {}, config);

  assert.equal((await stat(path)).mode & 0o777, 0o600);
  assert.equal((await stat(join(base, 'xdg', 'bot-glance'))).mode & 0o777, 0o700);

  let text = await readFile(path, 'utf8');
  assert.match(text, /\[main_window\][\s\S]*opacity = 1\.0\n/);
  assert.match(text, /\[theme\][\s\S]*palette = "dsh"\n/);
  assert.ok(text.indexOf('[main_window]') < text.indexOf('[theme]'));

  const loaded = await loadConfigFile(path);
  assert.equal(loaded.ok, true);
  assert.deepEqual(loaded.config, config);
  assert.deepEqual(await readdir(join(base, 'xdg', 'bot-glance')), ['config.toml']);

  // 0 也按浮点写回（0.0），避免被误读为整数。
  const zero = defaultConfig();
  zero.main_window.opacity = 0;
  await saveConfigFile(path, loaded.document, zero);
  text = await readFile(path, 'utf8');
  assert.match(text, /\[main_window\][\s\S]*opacity = 0\.0\n/);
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
  assert.equal(loaded.config.main_window.opacity, 0.9);

  const updated = loaded.config;
  updated.main_window.opacity = 0.5;
  await saveConfigFile(path, loaded.document, updated);

  assert.equal((await stat(path)).mode & 0o777, 0o600);
  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.top, 'root');
  // 未知节保持原样（不再被外观设置改写或规范化）。
  assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080');
  assert.equal(parsed.dsh.custom, 'keep me');
  assert.equal(parsed.widget.handwritten, true);
  assert.equal(parsed.widget.pos_x, 5);
  assert.equal(parsed.widget.size, 10);
  assert.deepEqual(parsed.extra.foo, [1, 2]);
  assert.match(text, /\[main_window\][\s\S]*opacity = 0\.5\n/);
  assert.match(text, /\[theme\][\s\S]*palette = "dsh"\n/);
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
  updated.theme.palette = 'nord';
  await saveConfigFile(path, loaded.document, updated);

  const text = await readFile(path, 'utf8');
  assert.match(text, /ratio = 1\.0\n/);
  assert.match(text, /list = \[2\.0, 3\]/);
  assert.match(text, /\[empty\]/);
  const parsed = parseToml(text);
  assert.equal(parsed.extra.ratio, 1);
  assert.deepEqual(parsed.extra.list, [2, 3]);
  assert.equal(parsed.theme.palette, 'nord');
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
  await writeFile(outOfRange, '[main_window]\nopacity = 2.0\n');
  const rangeFailed = await loadConfigFile(outOfRange);
  assert.equal(rangeFailed.ok, false);
  assert.deepEqual(rangeFailed.errors, [
    { field: 'main_window.opacity', message: '必须在 0 到 1 之间' },
  ]);

  const wrongSection = join(base, 'section.toml');
  await writeFile(wrongSection, 'theme = 5\n');
  const sectionFailed = await loadConfigFile(wrongSection);
  assert.equal(sectionFailed.ok, false);
  assert.deepEqual(sectionFailed.errors, [
    { field: 'theme', message: '必须是表对象' },
  ]);
});

test('保存时缺少某节会补上表，未知空目录不会被意外创建', async () => {
  const base = await makeTempDir();
  const path = join(base, 'nested', 'config.toml');
  await mkdir(join(base, 'nested'));
  await saveConfigFile(path, { only: { value: 1 } }, defaultConfig());
  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.equal(parsed.only.value, 1);
  assert.equal(parsed.main_window.opacity, 0.9);
  assert.equal(parsed.main_window.blur_radius, 20);
  assert.equal(parsed.theme.palette, 'dsh');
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
  updated.theme.palette = 'nord';
  await saveConfigFile(path, loaded.document, updated);

  const text = await readFile(path, 'utf8');
  const parsed = parseToml(text);
  assert.equal(parsed.pet.layer, 'top');
  assert.equal(parsed.theme.palette, 'nord');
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

test('readConfigLanguage 只读解析 ui.language，缺失/损坏/非法值按 zh-CN', async () => {
  const base = await makeTempDir();
  const missing = join(base, 'missing.toml');
  assert.equal(await readConfigLanguage(missing), 'zh-CN');
  await assert.rejects(access(missing));

  for (const [contents, expected] of [
    ['[widget]\nsize = 64\n', 'zh-CN'],
    ['[ui]\nlanguage = "zh-CN"\n', 'zh-CN'],
    ['[ui]\nlanguage = "en"\n', 'en'],
    ['[ui]\nlanguage = "auto"\n', 'auto'],
    ['[ui]\nlanguage = "fr"\n', 'zh-CN'],
    ['[ui]\nlanguage = 1\n', 'zh-CN'],
    ['x = { a = 1 }\n', 'zh-CN'],
  ]) {
    const path = join(base, `case-${Math.random().toString(36).slice(2)}.toml`);
    await writeFile(path, contents);
    assert.equal(await readConfigLanguage(path), expected, contents);
  }
});

test('读取与 TOML 解析失败支持英文 locale 且保留底层 detail', async () => {
  const base = await makeTempDir();
  const broken = join(base, 'broken.toml');
  await writeFile(broken, 'x = { a = 1 }\n');
  const zhParse = await readConfigDocument(broken);
  assert.equal(zhParse.ok, false);
  assert.match(zhParse.errors[0].message, /^TOML 解析失败：line 1, column \d+: /);
  const enParse = await readConfigDocument(broken, { locale: 'en' });
  assert.equal(enParse.ok, false);
  assert.equal(enParse.errors[0].field, '');
  assert.match(
    enParse.errors[0].message,
    /^Failed to parse TOML: line 1, column \d+: inline tables are not supported$/,
  );

  // 把目录当文件读会触发非 ENOENT 的读取失败，外层按 locale 包装并嵌套底层原因。
  const asDirectory = join(base, 'directory.toml');
  await mkdir(asDirectory);
  const zhRead = await readConfigDocument(asDirectory);
  assert.equal(zhRead.ok, false);
  assert.match(zhRead.errors[0].message, /^无法读取配置文件：/);
  const enRead = await readConfigDocument(asDirectory, { locale: 'en' });
  assert.equal(enRead.ok, false);
  assert.match(enRead.errors[0].message, /^Failed to read config file: /);
});

test('loadConfigFile 的错误消息支持英文 locale', async () => {
  const base = await makeTempDir();
  const broken = join(base, 'broken.toml');
  await writeFile(broken, 'x = { a = 1 }\n');
  const parseFailed = await loadConfigFile(broken, { locale: 'en' });
  assert.equal(parseFailed.ok, false);
  assert.match(parseFailed.errors[0].message, /^Failed to parse TOML: line 1, column \d+:/);

  const outOfRange = join(base, 'range.toml');
  await writeFile(outOfRange, '[main_window]\nopacity = 2.0\n');
  const rangeFailed = await loadConfigFile(outOfRange, { locale: 'en' });
  assert.deepEqual(rangeFailed.errors, [
    { field: 'main_window.opacity', message: 'Must be between 0 and 1' },
  ]);

  const wrongSection = join(base, 'section.toml');
  await writeFile(wrongSection, 'theme = 5\n');
  const sectionFailed = await loadConfigFile(wrongSection, { locale: 'en' });
  assert.deepEqual(sectionFailed.errors, [
    { field: 'theme', message: 'Must be a table object' },
  ]);
});

test('saveConfigFile 抛结构化 LocalizedError 且写盘失败支持双语', async () => {
  const base = await makeTempDir();
  const path = join(base, 'config.toml');
  await assert.rejects(
    () => saveConfigFile(path, null, defaultConfig()),
    error => {
      assert.ok(error instanceof LocalizedError);
      assert.equal(error.key, 'host.config.document_not_table');
      assert.equal(error.message, '配置文件顶层必须是表');
      assert.equal(error.format('en'), 'Config document root must be a table');
      return true;
    },
  );

  const blockingFile = join(base, 'not-a-directory');
  await writeFile(blockingFile, 'x');
  const badPath = join(blockingFile, 'config.toml');
  await assert.rejects(
    () => saveConfigFile(badPath, {}, defaultConfig()),
    error => {
      assert.ok(error instanceof LocalizedError);
      assert.equal(error.key, 'host.config.write_failed');
      assert.match(error.message, /^无法写入配置文件：/);
      assert.match(error.format('en'), /^Failed to write config file: /);
      return true;
    },
  );
});

test('保存不改写未知的 [ui] 节与 language 字段', async () => {
  const base = await makeTempDir();
  const path = join(base, 'config.toml');
  await writeFile(
    path,
    `[ui]
language = "en"
custom_ui_key = "keep me"
`,
  );
  const loaded = await loadConfigFile(path, { locale: 'en' });
  assert.equal(loaded.ok, true);
  assert.equal(loaded.config.ui, undefined);
  assert.equal(await readConfigLanguage(path), 'en');
  await saveConfigFile(path, loaded.document, loaded.config);
  const parsed = parseToml(await readFile(path, 'utf8'));
  assert.equal(parsed.ui.language, 'en');
  assert.equal(parsed.ui.custom_ui_key, 'keep me');
});
