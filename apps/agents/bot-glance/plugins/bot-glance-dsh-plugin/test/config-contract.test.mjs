import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseToml } from '../lib/toml.js';
import {
  DEFAULT_CONFIG,
  THEME_PALETTES,
  THEME_VARIANTS,
  configFromDocument,
  mergeSubmittedConfig,
  schemaEntries,
} from '../lib/schema.js';
import {
  loadConfigFile,
  readConfigDocument,
  saveConfigFile,
} from '../lib/config-file.js';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
const RUST_CONFIG = resolve(ROOT, 'crates/bot-glance-core/src/config.rs');
const RUST_SOURCE = readFileSync(RUST_CONFIG, 'utf8');

const APPEARANCE_KEYS = [
  'main_window.opacity',
  'main_window.blur',
  'main_window.blur_radius',
  'main_window.inject_transparent_css',
  'theme.palette',
  'theme.variant',
  'theme.custom_colors',
];

function rustDefaultConfig() {
  const match = RUST_SOURCE.match(/const DEFAULT_CONFIG: &str = r#"([\s\S]*?)"#;/);
  assert.ok(match, 'crates/bot-glance-core/src/config.rs 缺少 DEFAULT_CONFIG');
  return parseToml(match[1]);
}

function assertRangeMatches(field, min, max) {
  const escaped = field.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = RUST_SOURCE.match(
    new RegExp(`check_range\\(\\s*"${escaped}",\\s*[^,]+,\\s*([-\\d.]+),\\s*([-\\d.]+),?\\s*\\)\\?`),
  );
  assert.ok(match, `Rust validate() 中缺少 ${field} 的 check_range 边界`);
  assert.equal(min, Number(match[1]), `${field} min 与 Rust 不一致`);
  assert.equal(max, Number(match[2]), `${field} max 与 Rust 不一致`);
}

test('schema 精确包含 7 个外观字段，且没有桌宠/徽章/DS-Bot/语言/dsh 字段', () => {
  const entries = schemaEntries();
  assert.deepEqual(entries.map(entry => entry.key), APPEARANCE_KEYS);
  assert.equal(entries.length, 7);
  const allowed = new Set(APPEARANCE_KEYS);
  for (const entry of entries) {
    assert.ok(allowed.has(entry.key), entry.key);
    assert.ok(['main_window', 'theme'].includes(entry.section), entry.section);
  }
  assert.equal(DEFAULT_CONFIG.dsh, undefined);
  assert.equal(DEFAULT_CONFIG.pet, undefined);
  assert.equal(DEFAULT_CONFIG.widget, undefined);
  assert.equal(DEFAULT_CONFIG.ui, undefined);
  assert.equal(DEFAULT_CONFIG.backends, undefined);
});

test('7 个外观字段的默认值与 Rust DEFAULT_CONFIG 逐字段一致', () => {
  const rust = rustDefaultConfig();
  for (const key of APPEARANCE_KEYS) {
    const [section, name] = key.split('.');
    assert.ok(rust[section], `Rust DEFAULT_CONFIG 缺少 [${section}]`);
    assert.ok(
      Object.prototype.hasOwnProperty.call(rust[section], name),
      `Rust DEFAULT_CONFIG 缺少 ${key}`,
    );
    assert.deepEqual(
      DEFAULT_CONFIG[section][name],
      rust[section][name],
      `${key} 默认值与 Rust 不一致`,
    );
  }
});

test('7 个外观字段的取值集合与边界与 Rust config.rs 完全一致', () => {
  const byKey = new Map(schemaEntries().map(entry => [entry.key, entry]));

  assertRangeMatches(
    'main_window.opacity',
    byKey.get('main_window.opacity').min,
    byKey.get('main_window.opacity').max,
  );
  assertRangeMatches(
    'main_window.blur_radius',
    byKey.get('main_window.blur_radius').min,
    byKey.get('main_window.blur_radius').max,
  );

  const paletteBlock = RUST_SOURCE.match(
    /matches!\(\s*self\.theme\.palette\.as_str\(\),\s*([\s\S]*?)\s*\)\s*\{/,
  );
  assert.ok(paletteBlock, 'Rust validate() 缺少 theme.palette 允许集合');
  const rustPalettes = [...paletteBlock[1].matchAll(/"([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual([...THEME_PALETTES].sort(), rustPalettes.sort());
  assert.deepEqual(byKey.get('theme.palette').options, THEME_PALETTES);

  const variantBlock = RUST_SOURCE.match(
    /matches!\(\s*self\.theme\.variant\.as_str\(\),\s*([\s\S]*?)\s*\)\s*\{/,
  );
  assert.ok(variantBlock, 'Rust validate() 缺少 theme.variant 允许集合');
  const rustVariants = [...variantBlock[1].matchAll(/"([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual([...THEME_VARIANTS].sort(), rustVariants.sort());
  assert.deepEqual(byKey.get('theme.variant').options, THEME_VARIANTS);

  // custom_colors 规则：空串或 16/24 个非空字符串组成的 JSON 数组。
  assert.match(
    RUST_SOURCE,
    /matches!\(\s*colors\.len\(\),\s*16\s*\|\s*24\s*\)/,
    'Rust 对 theme.custom_colors 的长度规则应为 16 或 24',
  );
});

test('保存外观配置时保留未知的 [backends]/[pet]/[widget]/[ui]/[dsh] 节与未知键', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'bot-glance-dsh-contract-'));
  const configPath = join(dir, 'config.toml');
  const original = `[backends]
default_backend = "alma"
default_bot_id = "helper"

[backends.alma]
enabled = true
url = "http://127.0.0.1:23001/"

[backends.dsh]
enabled = false

[dsh]
url = "http://127.0.0.1:3080/"
home = "~/.dsh"
retry_max_attempts = 5
retry_step_secs = 5
custom_dsh_key = "keep"

[main_window]
width = 1100
height = 760
opacity = 0.90
blur = true
blur_radius = 20
inject_transparent_css = true
open_on_startup = true
idle_destroy_enabled = true
idle_destroy_secs = 600

[widget]
layer = "top"
size = 52
opacity = 0.92
long_press_ms = 280
pos_x = -1
pos_y = -1
icon_path = ""
done_toast_secs = 6

[pet]
enabled = true
selected = ""
assets_dir = ""
layer = "overlay"
default_cwd = ""
auto_new_session_secs = 3600
ds_bot_enabled = true
ds_bot_id = "helper"
ds_bot_endpoint = ""
ds_bot_token = ""

[pet.positions.main]
x = 11
y = 22

[theme]
palette = "dsh"
variant = "base24"
custom_colors = ""
custom_theme_key = "keep"

[ui]
language = "en"
custom_ui_key = "keep"
`;
  try {
    const before = parseToml(original);
    writeFileSync(configPath, original);
    const loaded = await loadConfigFile(configPath);
    assert.equal(loaded.ok, true, JSON.stringify(loaded.errors));
    // GET 只返回外观配置，不暴露其它节。
    assert.deepEqual(Object.keys(loaded.config).sort(), ['main_window', 'theme']);
    assert.equal(loaded.config.main_window.opacity, 0.9);
    assert.equal(loaded.config.theme.palette, 'dsh');

    const merged = mergeSubmittedConfig(
      loaded.config,
      {
        main_window: { opacity: 0.65, blur: false, blur_radius: 48, inject_transparent_css: false },
        theme: { palette: 'nord', variant: 'base16', custom_colors: '' },
      },
    );
    assert.deepEqual(merged.errors, []);
    await saveConfigFile(configPath, loaded.document, merged.config);

    const saved = readFileSync(configPath, 'utf8');
    const parsed = parseToml(saved);
    // 7 个外观字段已更新。
    assert.equal(parsed.main_window.opacity, 0.65);
    assert.equal(parsed.main_window.blur, false);
    assert.equal(parsed.main_window.blur_radius, 48);
    assert.equal(parsed.main_window.inject_transparent_css, false);
    assert.equal(parsed.theme.palette, 'nord');
    assert.equal(parsed.theme.variant, 'base16');
    assert.equal(parsed.theme.custom_colors, '');
    // 原生设置中心与其它模块写入的节完整保留。
    assert.deepEqual(parsed.backends, {
      default_backend: 'alma',
      default_bot_id: 'helper',
      alma: { enabled: true, url: 'http://127.0.0.1:23001/' },
      dsh: { enabled: false },
    });
    // 未知节（含 [backends]、[backends.alma]、[backends.dsh]）保存前后原封不动。
    for (const section of ['backends', 'dsh', 'pet', 'widget', 'ui']) {
      assert.deepEqual(
        parsed[section],
        before[section],
        `[${section}] 保存前后应保持不变`,
      );
    }
    assert.deepEqual(parsed.backends.alma, before.backends.alma, '[backends.alma] 保存前后应保持不变');
    assert.deepEqual(parsed.backends.dsh, before.backends.dsh, '[backends.dsh] 保存前后应保持不变');
    assert.equal(parsed.dsh.custom_dsh_key, 'keep');
    assert.equal(parsed.dsh.url, 'http://127.0.0.1:3080/');
    assert.equal(parsed.main_window.width, 1100);
    assert.equal(parsed.main_window.open_on_startup, true);
    assert.equal(parsed.pet.enabled, true);
    assert.equal(parsed.pet.ds_bot_enabled, true);
    assert.equal(parsed.pet.ds_bot_id, 'helper');
    assert.equal(parsed.pet.positions.main.x, 11);
    assert.equal(parsed.pet.positions.main.y, 22);
    assert.equal(parsed.widget.size, 52);
    assert.equal(parsed.ui.language, 'en');
    assert.equal(parsed.ui.custom_ui_key, 'keep');
    assert.equal(parsed.theme.custom_theme_key, 'keep');

    // 重新读取仍然只看到外观配置，且最新值生效。
    const reloaded = await readConfigDocument(configPath);
    assert.equal(reloaded.ok, true);
    const extracted = configFromDocument(reloaded.document);
    assert.deepEqual(extracted.errors, []);
    assert.equal(extracted.config.main_window.opacity, 0.65);
    assert.equal(extracted.config.theme.palette, 'nord');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
