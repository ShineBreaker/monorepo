import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_CONFIG,
  SECTION_ORDER,
  THEME_PALETTES,
  THEME_VARIANTS,
  configFromDocument,
  defaultConfig,
  mergeSubmittedConfig,
  schemaEntries,
  validateConfig,
} from '../lib/schema.js';

const APPEARANCE_KEYS = [
  'main_window.opacity',
  'main_window.blur',
  'main_window.blur_radius',
  'main_window.inject_transparent_css',
  'theme.palette',
  'theme.variant',
  'theme.custom_colors',
];

const COLORS_16 = JSON.stringify(Array.from({ length: 16 }, (_, i) => `#${(i + 1).toString(16).padStart(6, '0')}`));
const COLORS_24 = JSON.stringify(Array.from({ length: 24 }, (_, i) => `#${(i + 1).toString(16).padStart(6, '0')}`));

test('默认配置只包含 7 个外观字段，返回副本且可修改', () => {
  assert.deepEqual(SECTION_ORDER, ['main_window', 'theme']);
  assert.deepEqual(DEFAULT_CONFIG, {
    main_window: {
      opacity: 0.9,
      blur: true,
      blur_radius: 20,
      inject_transparent_css: true,
    },
    theme: {
      palette: 'dsh',
      variant: 'base24',
      custom_colors: '',
    },
  });
  assert.ok(Object.isFrozen(DEFAULT_CONFIG));
  assert.ok(Object.isFrozen(DEFAULT_CONFIG.main_window));
  assert.ok(Object.isFrozen(DEFAULT_CONFIG.theme));

  const copy = defaultConfig();
  assert.deepEqual(copy, DEFAULT_CONFIG);
  assert.notEqual(copy, DEFAULT_CONFIG);
  copy.main_window.opacity = 0.5;
  assert.equal(DEFAULT_CONFIG.main_window.opacity, 0.9);
  assert.equal(copy.main_window.opacity, 0.5);
});

test('schemaEntries 精确暴露 7 个外观字段及元数据', () => {
  const entries = schemaEntries();
  assert.deepEqual(entries.map(entry => entry.key), APPEARANCE_KEYS);
  assert.equal(entries.length, 7);
  for (const entry of entries) {
    const [section, name] = entry.key.split('.');
    assert.equal(entry.section, section);
    assert.equal(entry.labelKey, `schema.${section}.${name}.label`);
  }
  const byKey = new Map(entries.map(entry => [entry.key, entry]));
  assert.equal(byKey.get('main_window.opacity').kind, 'float');
  assert.equal(byKey.get('main_window.opacity').min, 0);
  assert.equal(byKey.get('main_window.opacity').max, 1);
  assert.equal(byKey.get('main_window.opacity').hot, true);
  assert.equal(byKey.get('main_window.blur').kind, 'bool');
  assert.equal(byKey.get('main_window.blur').hot, false);
  assert.equal(byKey.get('main_window.blur_radius').kind, 'int');
  assert.equal(byKey.get('main_window.blur_radius').min, 0);
  assert.equal(byKey.get('main_window.blur_radius').max, 128);
  assert.equal(byKey.get('main_window.blur_radius').hot, true);
  assert.equal(byKey.get('main_window.inject_transparent_css').kind, 'bool');
  assert.equal(byKey.get('main_window.inject_transparent_css').hot, false);
  assert.equal(
    byKey.get('main_window.inject_transparent_css').noteKey,
    'schema.main_window.inject_transparent_css.note',
  );
  assert.equal(byKey.get('theme.palette').kind, 'enum');
  assert.deepEqual(byKey.get('theme.palette').options, THEME_PALETTES);
  assert.equal(byKey.get('theme.palette').hot, true);
  assert.equal(byKey.get('theme.palette').optionKeys.custom, 'schema.theme.palette.option.custom');
  assert.equal(byKey.get('theme.variant').kind, 'enum');
  assert.deepEqual(byKey.get('theme.variant').options, THEME_VARIANTS);
  assert.equal(byKey.get('theme.variant').hot, true);
  assert.equal(byKey.get('theme.custom_colors').kind, 'string');
  assert.equal(byKey.get('theme.custom_colors').hot, true);
  assert.equal(byKey.get('theme.custom_colors').placeholderKey, 'schema.theme.custom_colors.placeholder');
  // 不再包含桌宠、徽章、DS-Bot、语言或 dsh 字段。
  for (const forbidden of ['ui.language', 'dsh.url', 'pet.enabled', 'widget.size', 'main_window.width']) {
    assert.equal(byKey.has(forbidden), false, forbidden);
  }
});

test('validateConfig 接受合法外观值并一次报出全部越界字段', () => {
  assert.deepEqual(validateConfig(defaultConfig()), []);

  for (const opacity of [0, 0.5, 1]) {
    const config = defaultConfig();
    config.main_window.opacity = opacity;
    assert.deepEqual(validateConfig(config), [], String(opacity));
  }
  for (const radius of [0, 64, 128]) {
    const config = defaultConfig();
    config.main_window.blur_radius = radius;
    assert.deepEqual(validateConfig(config), [], String(radius));
  }
  for (const blur of [true, false]) {
    const config = defaultConfig();
    config.main_window.blur = blur;
    assert.deepEqual(validateConfig(config), []);
  }
  for (const palette of THEME_PALETTES) {
    const config = defaultConfig();
    config.theme.palette = palette;
    config.theme.custom_colors = palette === 'custom' ? COLORS_16 : '';
    assert.deepEqual(validateConfig(config), [], palette);
  }
  for (const variant of THEME_VARIANTS) {
    const config = defaultConfig();
    config.theme.variant = variant;
    assert.deepEqual(validateConfig(config), [], variant);
  }
  for (const colors of ['', COLORS_16, COLORS_24]) {
    const config = defaultConfig();
    config.theme.custom_colors = colors;
    assert.deepEqual(validateConfig(config), []);
  }

  const low = defaultConfig();
  low.main_window.opacity = -0.01;
  low.main_window.blur_radius = -1;
  assert.deepEqual(
    validateConfig(low).map(error => error.field),
    ['main_window.opacity', 'main_window.blur_radius'],
  );
  const high = defaultConfig();
  high.main_window.opacity = 1.01;
  high.main_window.blur_radius = 129;
  assert.deepEqual(
    validateConfig(high).map(error => error.field),
    ['main_window.opacity', 'main_window.blur_radius'],
  );

  for (const [field, value] of [
    ['main_window.opacity', '0.5'],
    ['main_window.opacity', Number.NaN],
    ['main_window.blur', 'yes'],
    ['main_window.blur_radius', 1.5],
    ['main_window.inject_transparent_css', 1],
    ['theme.palette', 'solarized'],
    ['theme.variant', 'base32'],
    ['theme.custom_colors', 'not json'],
    ['theme.custom_colors', JSON.stringify(Array.from({ length: 15 }, () => '#fff'))],
    ['theme.custom_colors', JSON.stringify([...Array.from({ length: 15 }, () => '#fff'), '  '])],
  ]) {
    const config = defaultConfig();
    const [section, name] = field.split('.');
    config[section][name] = value;
    assert.deepEqual(
      validateConfig(config).map(error => error.field),
      [field],
      `${field}=${String(value)}`,
    );
  }

  assert.deepEqual(
    validateConfig(null).map(error => error.field),
    [''],
  );
  const missingSection = defaultConfig();
  delete missingSection.theme;
  assert.deepEqual(
    validateConfig(missingSection).map(error => error.field),
    ['theme'],
  );
  const missingField = defaultConfig();
  delete missingField.main_window.blur;
  assert.deepEqual(
    validateConfig(missingField).map(error => error.field),
    ['main_window.blur'],
  );
  const badTable = defaultConfig();
  badTable.theme = [];
  assert.deepEqual(
    validateConfig(badTable).map(error => error.field),
    ['theme'],
  );
});

test('configFromDocument 只提取 7 个外观字段并保留其它节给调用方', () => {
  const document = {
    dsh: { url: 'http://127.0.0.1:3080/', home: '~/.dsh', retry_max_attempts: 5, retry_step_secs: 5 },
    main_window: {
      width: 1100,
      height: 760,
      opacity: 0.75,
      blur: false,
      blur_radius: 32,
      inject_transparent_css: false,
      open_on_startup: true,
      idle_destroy_enabled: true,
      idle_destroy_secs: 600,
    },
    widget: { size: 52 },
    pet: { enabled: true, ds_bot_enabled: true },
    theme: { palette: 'nord', variant: 'base16', custom_colors: COLORS_16 },
    ui: { language: 'en' },
    backends: { default_backend: 'alma', alma: { enabled: true, url: 'http://127.0.0.1:23001/' } },
  };
  const extracted = configFromDocument(document);
  assert.deepEqual(extracted.errors, []);
  assert.deepEqual(extracted.config, {
    main_window: {
      opacity: 0.75,
      blur: false,
      blur_radius: 32,
      inject_transparent_css: false,
    },
    theme: {
      palette: 'nord',
      variant: 'base16',
      custom_colors: COLORS_16,
    },
  });
  assert.equal(extracted.config.dsh, undefined);
  assert.equal(extracted.config.pet, undefined);
  assert.equal(extracted.config.backends, undefined);

  // 空文档与缺字段文档用默认值补齐。
  assert.deepEqual(configFromDocument({}), { config: defaultConfig(), errors: [] });
  const partial = configFromDocument({ main_window: { opacity: 0.5 }, theme: { palette: 'custom' } });
  assert.deepEqual(partial.errors, []);
  assert.equal(partial.config.main_window.opacity, 0.5);
  assert.equal(partial.config.main_window.blur, true);
  assert.equal(partial.config.theme.palette, 'custom');
  assert.equal(partial.config.theme.variant, 'base24');

  // 旧文件里的越界值不在提取阶段拒绝，交由 POST 修复或 loadConfigFile 报告。
  const stale = configFromDocument({ main_window: { opacity: 9 } });
  assert.deepEqual(stale.errors, []);
  assert.equal(stale.config.main_window.opacity, 9);

  assert.deepEqual(
    configFromDocument(null).errors.map(error => error.field),
    [''],
  );
  assert.deepEqual(
    configFromDocument({ theme: 'bad' }).errors.map(error => error.field),
    ['theme'],
  );
});

test('mergeSubmittedConfig 只覆盖提交的外观字段并校验', () => {
  const base = configFromDocument({
    main_window: { opacity: 0.5, blur: false, blur_radius: 8, inject_transparent_css: false },
    theme: { palette: 'nord', variant: 'base16', custom_colors: '' },
  }).config;
  const merged = mergeSubmittedConfig(base, {
    main_window: { opacity: 0.8, unknown_field: 'ignored' },
    theme: { palette: 'gruvbox-dark' },
    pet: { enabled: false },
    backends: { default_backend: 'alma' },
  });
  assert.deepEqual(merged.errors, []);
  assert.deepEqual(merged.config, {
    main_window: {
      opacity: 0.8,
      blur: false,
      blur_radius: 8,
      inject_transparent_css: false,
    },
    theme: {
      palette: 'gruvbox-dark',
      variant: 'base16',
      custom_colors: '',
    },
  });

  const bad = mergeSubmittedConfig(base, { main_window: { opacity: 2 } });
  assert.ok(bad.config === null);
  assert.deepEqual(bad.errors.map(error => error.field), ['main_window.opacity']);

  assert.deepEqual(
    mergeSubmittedConfig(base, null).errors.map(error => error.field),
    [''],
  );
  assert.deepEqual(
    mergeSubmittedConfig(base, { theme: 'bad' }).errors.map(error => error.field),
    ['theme'],
  );
  const badPalette = mergeSubmittedConfig(base, { theme: { palette: 'missing' } });
  assert.deepEqual(badPalette.errors.map(error => error.field), ['theme.palette']);
});
