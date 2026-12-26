import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';
import { parseToml } from '../lib/toml.js';
import { DEFAULT_CONFIG, schemaEntries } from '../lib/schema.js';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
const RUST_CONFIG = resolve(ROOT, 'crates/bot-glance-core/src/config.rs');

function rustConstant(name) {
  const source = readFileSync(RUST_CONFIG, 'utf8');
  const match = source.match(
    new RegExp(`const ${name}: &str = r#"([\\s\\S]*?)"#;`),
  );
  assert.ok(match, `${name} missing from crates/bot-glance-core/src/config.rs`);
  return parseToml(match[1]);
}

test('JS 默认配置与 Rust DEFAULT_CONFIG 逐字段一致', () => {
  const rust = rustConstant('DEFAULT_CONFIG');
  assert.deepEqual(rust, structuredClone(DEFAULT_CONFIG));
  assert.equal(rust.ui.language, 'zh-CN');
  assert.equal(DEFAULT_CONFIG.ui.language, 'zh-CN');
});

test('schema 的 35 个字段都具备默认值、合法值与越界校验', async () => {
  const { defaultConfig, schemaEntries, validateConfig } = await import('../lib/schema.js');
  const entries = schemaEntries();
  assert.equal(entries.length, 35);

  const config = defaultConfig();
  assert.deepEqual(validateConfig(config), []);

  for (const entry of entries) {
    const name = entry.key.split('.')[1];
    assert.ok(Object.hasOwn(config[entry.section], name), entry.key);
    if (entry.min === undefined || entry.kind === 'string') continue;
    const low = structuredClone(config);
    low[entry.section][name] = entry.readOnly ? entry.min + 1 : entry.min - 1;
    const high = structuredClone(config);
    high[entry.section][name] = entry.max + 1;
    assert.deepEqual(
      validateConfig(low).map(error => error.field),
      [entry.key],
      `${entry.key} lower bound`,
    );
    assert.deepEqual(
      validateConfig(high).map(error => error.field),
      [entry.key],
      `${entry.key} upper bound`,
    );
  }

  const stringCases = [
    ['dsh.home', ''],
    ['pet.selected', 'bad/id'],
    ['pet.assets_dir', 'relative/path'],
    ['pet.default_cwd', 'relative/path'],
  ];
  for (const [key, invalid] of stringCases) {
    const config = defaultConfig();
    const [section, name] = key.split('.');
    config[section][name] = invalid;
    assert.deepEqual(validateConfig(config).map(error => error.field), [key], key);
  }
});

test('ui.language 的默认值、合法值与非法值集合与 Rust 契约一致', async () => {
  const { defaultConfig, schemaEntries, validateConfig } = await import('../lib/schema.js');
  const entry = schemaEntries().find(candidate => candidate.key === 'ui.language');
  assert.ok(entry);
  assert.equal(entry.section, 'ui');
  assert.equal(entry.kind, 'enum');
  assert.equal(entry.hot, false);
  assert.deepEqual(entry.options, ['zh-CN', 'en', 'auto']);
  assert.equal(defaultConfig().ui.language, 'zh-CN');

  const allowed = new Set(['zh-CN', 'en', 'auto']);
  for (const option of entry.options) {
    assert.ok(allowed.has(option), option);
    const config = defaultConfig();
    config.ui.language = option;
    assert.deepEqual(validateConfig(config), [], option);
  }
  for (const invalid of ['fr', 'zh-cn', 'EN', '', 'english', 'auto ']) {
    const config = defaultConfig();
    config.ui.language = invalid;
    assert.deepEqual(validateConfig(config).map(error => error.field), ['ui.language']);
  }
});
