import test from 'node:test';
import assert from 'node:assert/strict';
import {
  configFromDocument,
  defaultConfig,
  mergeSubmittedConfig,
  normalizeDshUrl,
  schemaEntries,
  validateConfig,
} from '../lib/schema.js';
import { messagesFor } from '../lib/i18n.js';

const EXPECTED_KEYS = [
  'dsh.url',
  'dsh.home',
  'dsh.retry_max_attempts',
  'dsh.retry_step_secs',
  'main_window.width',
  'main_window.height',
  'main_window.opacity',
  'main_window.blur',
  'main_window.blur_radius',
  'main_window.inject_transparent_css',
  'main_window.open_on_startup',
  'main_window.idle_destroy_enabled',
  'main_window.idle_destroy_secs',
  'widget.layer',
  'widget.size',
  'widget.opacity',
  'widget.long_press_ms',
  'widget.pos_x',
  'widget.pos_y',
  'widget.icon_path',
  'widget.done_toast_secs',
  'pet.enabled',
  'pet.selected',
  'pet.assets_dir',
  'pet.layer',
  'pet.default_cwd',
  'pet.auto_new_session_secs',
  'pet.ds_bot_enabled',
  'pet.ds_bot_id',
  'pet.ds_bot_endpoint',
  'pet.ds_bot_token',
  'theme.palette',
  'theme.variant',
  'theme.custom_colors',
  'ui.language',
];

const DICTIONARIES = {
  'zh-CN': messagesFor('zh-CN'),
  en: messagesFor('en'),
};

function withField(key, value) {
  const config = defaultConfig();
  const [section, name] = key.split('.');
  config[section][name] = value;
  return config;
}

function errorsFor(key, value, options) {
  return validateConfig(withField(key, value), options);
}

test('schema 覆盖全部 35 个字段，默认值通过校验', () => {
  const entries = schemaEntries();
  assert.equal(entries.length, 35);
  assert.deepEqual(
    entries.map(entry => entry.key),
    EXPECTED_KEYS,
  );
  assert.deepEqual(validateConfig(defaultConfig()), []);

  const byKey = Object.fromEntries(entries.map(entry => [entry.key, entry]));

  assert.equal(byKey['widget.layer'].kind, 'enum');
  assert.deepEqual(byKey['widget.layer'].options, ['top', 'overlay']);

  assert.equal(byKey['dsh.retry_max_attempts'].readOnly, true);
  assert.equal(byKey['dsh.retry_step_secs'].readOnly, true);
  assert.equal(byKey['dsh.retry_max_attempts'].kind, 'int');
  assert.equal(byKey['widget.size'].readOnly, undefined);

  const hotKeys = entries.filter(entry => entry.hot).map(entry => entry.key);
  assert.deepEqual(hotKeys, [
    'main_window.opacity',
    'main_window.blur_radius',
    'widget.size',
    'widget.opacity',
    'widget.long_press_ms',
    'widget.pos_x',
    'widget.pos_y',
    'widget.icon_path',
    'widget.done_toast_secs',
    'pet.default_cwd',
    'pet.auto_new_session_secs',
    'pet.ds_bot_enabled',
    'pet.ds_bot_id',
    'pet.ds_bot_endpoint',
    'pet.ds_bot_token',
    'theme.palette',
    'theme.variant',
    'theme.custom_colors',
  ]);

  for (const entry of entries) {
    assert.equal(entry.label, undefined, `${entry.key} 不再携带展示文案`);
    assert.equal(entry.note, undefined, `${entry.key} 不再携带展示文案`);
    assert.equal(typeof entry.labelKey, 'string');
    assert.ok(entry.labelKey.length > 0);
    assert.equal(typeof entry.hot, 'boolean');
    assert.ok(['dsh', 'main_window', 'widget', 'pet', 'theme', 'ui'].includes(entry.section));
    assert.ok(['int', 'float', 'bool', 'string', 'enum'].includes(entry.kind));
  }
});

test('schema 元数据 key 遵循规范并存在于双语字典', () => {
  const entries = schemaEntries();
  const byKey = Object.fromEntries(entries.map(entry => [entry.key, entry]));
  for (const entry of entries) {
    assert.match(
      entry.labelKey,
      /^schema\.[a-z0-9_]+\.[a-z0-9_]+\.label$/,
      `${entry.key} labelKey`,
    );
    for (const locale of ['zh-CN', 'en']) {
      const dictionary = DICTIONARIES[locale];
      assert.equal(typeof dictionary[entry.labelKey], 'string', entry.labelKey);
      assert.ok(dictionary[entry.labelKey].length > 0, `${locale}:${entry.labelKey}`);
    }
    if (entry.noteKey !== undefined) {
      assert.match(
        entry.noteKey,
        /^schema\.[a-z0-9_]+\.[a-z0-9_]+\.note$/,
        `${entry.key} noteKey`,
      );
      for (const dictionary of Object.values(DICTIONARIES)) {
        assert.equal(typeof dictionary[entry.noteKey], 'string', entry.noteKey);
      }
    }
    if (entry.placeholderKey !== undefined) {
      assert.match(
        entry.placeholderKey,
        /^schema\.[a-z0-9_]+\.[a-z0-9_]+\.placeholder$/,
        `${entry.key} placeholderKey`,
      );
      for (const dictionary of Object.values(DICTIONARIES)) {
        assert.equal(typeof dictionary[entry.placeholderKey], 'string', entry.placeholderKey);
      }
    }
    if (entry.optionKeys !== undefined) {
      assert.deepEqual(Object.keys(entry.optionKeys), entry.options);
      for (const option of entry.options) {
        const optionKey = entry.optionKeys[option];
        assert.match(
          optionKey,
          /^schema\.[a-z0-9_]+\.[a-z0-9_]+\.option\.[a-z0-9_]+$/,
          optionKey,
        );
        for (const dictionary of Object.values(DICTIONARIES)) {
          assert.equal(typeof dictionary[optionKey], 'string', optionKey);
        }
      }
    }
  }

  assert.equal(byKey['ui.language'].labelKey, 'schema.ui.language.label');
  assert.equal(byKey['ui.language'].noteKey, 'schema.ui.language.note');
  assert.deepEqual(byKey['ui.language'].optionKeys, {
    'zh-CN': 'schema.ui.language.option.zh_cn',
    en: 'schema.ui.language.option.en',
    auto: 'schema.ui.language.option.auto',
  });
  assert.deepEqual(byKey['widget.layer'].optionKeys, {
    top: 'schema.widget.layer.option.top',
    overlay: 'schema.widget.layer.option.overlay',
  });
  assert.deepEqual(byKey['pet.layer'].optionKeys, {
    overlay: 'schema.pet.layer.option.overlay',
    top: 'schema.pet.layer.option.top',
  });
  assert.equal(byKey['pet.assets_dir'].placeholderKey, 'schema.pet.assets_dir.placeholder');
  assert.equal(byKey['widget.icon_path'].placeholderKey, 'schema.widget.icon_path.placeholder');
  assert.equal(byKey['main_window.width'].labelKey, 'schema.main_window.width.label');
  assert.equal(byKey['widget.size'].noteKey, undefined);
});

test('数值字段的范围边界与类型校验', () => {
  const ranges = [
    ['main_window.width', 320, 7680, 'int'],
    ['main_window.height', 240, 4320, 'int'],
    ['main_window.opacity', 0, 1, 'float'],
    ['main_window.blur_radius', 0, 128, 'int'],
    ['main_window.idle_destroy_secs', 1, 86400, 'int'],
    ['widget.size', 8, 256, 'int'],
    ['widget.opacity', 0, 1, 'float'],
    ['widget.long_press_ms', 50, 2000, 'int'],
    ['widget.pos_x', -1, 32768, 'int'],
    ['widget.pos_y', -1, 32768, 'int'],
    ['widget.done_toast_secs', 0, 60, 'int'],
  ];

  for (const [key, min, max, kind] of ranges) {
    assert.deepEqual(errorsFor(key, min), [], `${key} 最小值应通过`);
    assert.deepEqual(errorsFor(key, max), [], `${key} 最大值应通过`);

    const below = kind === 'float' ? min - 0.1 : min - 1;
    const above = kind === 'float' ? max + 1.1 : max + 1;
    const belowErrors = errorsFor(key, below);
    assert.equal(belowErrors.length, 1);
    assert.equal(belowErrors[0].field, key);
    assert.match(belowErrors[0].message, /必须在 .* 到 .* 之间/);
    assert.equal(errorsFor(key, above)[0].field, key);

    const typeError = errorsFor(key, kind === 'float' ? '0.5' : '52');
    assert.equal(typeError.length, 1);
    assert.equal(typeError[0].field, key);
    assert.equal(typeError[0].message, kind === 'float' ? '必须是数字' : '必须是整数');

    if (kind === 'int') {
      assert.deepEqual(errorsFor(key, 52.5), [
        { field: key, message: '必须是整数' },
      ]);
    }
  }
});

test('布尔、字符串、枚举与图标路径字段校验', () => {
  for (const key of [
    'main_window.blur',
    'main_window.inject_transparent_css',
    'main_window.open_on_startup',
    'main_window.idle_destroy_enabled',
    'pet.enabled',
  ]) {
    assert.deepEqual(errorsFor(key, true), []);
    assert.deepEqual(errorsFor(key, false), []);
    assert.deepEqual(errorsFor(key, 1), [{ field: key, message: '必须是布尔值' }]);
    assert.deepEqual(errorsFor(key, 'true'), [{ field: key, message: '必须是布尔值' }]);
  }

  assert.deepEqual(errorsFor('widget.icon_path', ''), []);
  assert.deepEqual(errorsFor('widget.icon_path', '~/pics/pet.png'), []);
  assert.deepEqual(errorsFor('widget.icon_path', 5), [
    { field: 'widget.icon_path', message: '必须是字符串' },
  ]);

  assert.deepEqual(errorsFor('widget.layer', 'top'), []);
  assert.deepEqual(errorsFor('widget.layer', 'overlay'), []);
  assert.deepEqual(errorsFor('widget.layer', 'bottom'), [
    { field: 'widget.layer', message: '必须是 "top" 或 "overlay"' },
  ]);
  assert.deepEqual(errorsFor('widget.layer', 1), [
    { field: 'widget.layer', message: '必须是字符串' },
  ]);

  assert.deepEqual(errorsFor('pet.selected', ''), []);
  assert.deepEqual(errorsFor('pet.selected', 'main'), []);
  assert.deepEqual(errorsFor('pet.selected', '蓝毛小女仆'), []);
  for (const invalid of ['.', '..', 'a/b', 'a\\b', 'a:b', 'a\u0007b', 'x'.repeat(65), 5]) {
    assert.equal(errorsFor('pet.selected', invalid).length, 1, String(invalid));
    assert.equal(errorsFor('pet.selected', invalid)[0].field, 'pet.selected');
  }
  assert.match(errorsFor('pet.selected', 'a/b')[0].message, /不是有效的宠物 ID/);
  assert.deepEqual(errorsFor('pet.assets_dir', ''), []);
  assert.deepEqual(errorsFor('pet.assets_dir', '/tmp/dsh-pet-assets'), []);
  assert.deepEqual(errorsFor('pet.assets_dir', '~'), []);
  assert.deepEqual(errorsFor('pet.assets_dir', '~/pets'), []);
  assert.deepEqual(errorsFor('pet.assets_dir', 'pets/assets'), [
    { field: 'pet.assets_dir', message: '必须是绝对路径或以 ~ 开头' },
  ]);
  assert.deepEqual(errorsFor('pet.assets_dir', './pets'), [
    { field: 'pet.assets_dir', message: '必须是绝对路径或以 ~ 开头' },
  ]);
  assert.deepEqual(errorsFor('pet.assets_dir', 5), [
    { field: 'pet.assets_dir', message: '必须是字符串' },
  ]);
  assert.deepEqual(errorsFor('pet.layer', 'overlay'), []);
  assert.deepEqual(errorsFor('pet.layer', 'top'), []);
  assert.deepEqual(errorsFor('pet.layer', 'bottom'), [
    { field: 'pet.layer', message: '必须是 "overlay" 或 "top"' },
  ]);
  assert.deepEqual(errorsFor('pet.layer', 1), [
    { field: 'pet.layer', message: '必须是字符串' },
  ]);
});

test('dsh.url 与 Rust parse_base_url 同规则', () => {
  for (const url of [
    'http://127.0.0.1:3080',
    'http://127.0.0.1:3080/',
    'https://example.test/prefix',
    'http://[::1]:3080/',
  ]) {
    assert.deepEqual(errorsFor('dsh.url', url), [], url);
  }
  for (const url of [
    '',
    'not a url',
    'ftp://example.test',
    'file:///tmp',
    'http://user@example.test',
    'http://user:pw@example.test',
    'http://:pw@example.test',
    'http://example.test/#frag',
    'http://example.test/#',
  ]) {
    const errors = errorsFor('dsh.url', url);
    assert.equal(errors.length, 1, url);
    assert.equal(errors[0].field, 'dsh.url');
  }
  assert.deepEqual(errorsFor('dsh.url', 42), [
    { field: 'dsh.url', message: '必须是字符串' },
  ]);
});

test('dsh.url 读出与提交时都规范化为带尾斜杠的基址', () => {
  assert.equal(normalizeDshUrl('http://10.0.0.7:8080/ui'), 'http://10.0.0.7:8080/ui/');
  assert.equal(normalizeDshUrl('http://127.0.0.1:3080/'), 'http://127.0.0.1:3080/');
  assert.equal(
    normalizeDshUrl('https://example.test/prefix?mode=1'),
    'https://example.test/prefix/?mode=1',
  );
  // 解析不了或类型不对的值原样返回，交给 validateDshUrl 报错。
  assert.equal(normalizeDshUrl('not a url'), 'not a url');
  assert.equal(normalizeDshUrl(42), 42);

  const loaded = configFromDocument({ dsh: { url: 'http://10.0.0.7:8080/ui' } });
  assert.equal(loaded.config.dsh.url, 'http://10.0.0.7:8080/ui/');
  const merged = mergeSubmittedConfig(defaultConfig(), {
    dsh: { url: 'http://10.0.0.7:8080/ui' },
  });
  assert.deepEqual(merged.errors, []);
  assert.equal(merged.config.dsh.url, 'http://10.0.0.7:8080/ui/');
});

test('dsh.home 必须是非空字符串，只读重试字段固定为 5', () => {
  assert.deepEqual(errorsFor('dsh.home', '~/.dsh'), []);
  assert.deepEqual(errorsFor('dsh.home', '/var/lib/dsh'), []);
  for (const value of ['', '   ']) {
    assert.deepEqual(errorsFor('dsh.home', value), [
      { field: 'dsh.home', message: '不能为空' },
    ]);
  }
  assert.deepEqual(errorsFor('dsh.home', 7), [
    { field: 'dsh.home', message: '必须是字符串' },
  ]);

  for (const key of ['dsh.retry_max_attempts', 'dsh.retry_step_secs']) {
    assert.deepEqual(errorsFor(key, 5), []);
    assert.deepEqual(errorsFor(key, 4), [
      { field: key, message: '固定为 5，不可修改' },
    ]);
    assert.deepEqual(errorsFor(key, '5'), [
      { field: key, message: '固定为 5，不可修改' },
    ]);
  }
});

test('mergeSubmittedConfig 覆盖已知键、忽略未知键、补齐缺失键并校验只读字段', () => {
  const base = defaultConfig();
  const merged = mergeSubmittedConfig(base, {
    widget: { size: 88, unknown: 'ignored' },
    dsh: { unknown: 'ignored' },
    unknown_section: { x: 1 },
  });
  assert.deepEqual(merged.errors, []);
  assert.equal(merged.config.widget.size, 88);
  assert.equal(merged.config.widget.opacity, 0.92);
  assert.equal(merged.config.dsh.url, base.dsh.url);
  assert.equal(merged.config.main_window.width, 1100);
  assert.equal('unknown' in merged.config.widget, false);
  assert.equal('unknown' in merged.config.dsh, false);
  assert.equal('unknown_section' in merged.config, false);
  assert.deepEqual(Object.keys(merged.config), [
    'dsh',
    'main_window',
    'widget',
    'pet',
    'theme',
    'ui',
  ]);

  const readonlyOk = mergeSubmittedConfig(base, {
    dsh: { retry_max_attempts: 5, retry_step_secs: 5 },
  });
  assert.deepEqual(readonlyOk.errors, []);
  assert.equal(readonlyOk.config.dsh.retry_max_attempts, 5);

  const readonlyChanged = mergeSubmittedConfig(base, {
    dsh: { retry_max_attempts: 4 },
  });
  assert.deepEqual(readonlyChanged.errors, [
    { field: 'dsh.retry_max_attempts', message: '固定为 5，不可修改' },
  ]);

  const stepChanged = mergeSubmittedConfig(base, { dsh: { retry_step_secs: 10 } });
  assert.deepEqual(stepChanged.errors, [
    { field: 'dsh.retry_step_secs', message: '固定为 5，不可修改' },
  ]);

  for (const submitted of [undefined, null, [], 'x', 5]) {
    assert.deepEqual(mergeSubmittedConfig(base, submitted).errors, [
      { field: '', message: 'config 必须是对象' },
    ]);
  }

  assert.deepEqual(mergeSubmittedConfig(base, { widget: [] }).errors, [
    { field: 'widget', message: '必须是表对象' },
  ]);
  assert.deepEqual(mergeSubmittedConfig(base, { widget: 'x' }).errors, [
    { field: 'widget', message: '必须是表对象' },
  ]);

  const invalidFields = mergeSubmittedConfig(base, {
    widget: { size: 1, opacity: 2 },
  });
  assert.deepEqual(invalidFields.errors, [
    { field: 'widget.size', message: '必须在 8 到 256 之间' },
    { field: 'widget.opacity', message: '必须在 0 到 1 之间' },
  ]);
});

test('configFromDocument 从 TOML 文档提取已知字段并报告表结构错误', () => {
  const extracted = configFromDocument({
    dsh: { url: 'https://example.test', custom: 'keep in document only' },
    unknown: 1,
    widget: { size: 64, extra: true },
  });
  assert.deepEqual(extracted.errors, []);
  assert.equal(extracted.config.dsh.url, 'https://example.test/');
  assert.equal(extracted.config.dsh.home, '~/.dsh');
  assert.equal(extracted.config.widget.size, 64);
  assert.equal(extracted.config.main_window.width, 1100);
  assert.equal(extracted.config.ui.language, 'zh-CN');
  assert.equal('custom' in extracted.config.dsh, false);
  assert.equal('extra' in extracted.config.widget, false);
  assert.equal('unknown' in extracted.config, false);

  const withLanguage = configFromDocument({
    ui: { language: 'en', futureKey: 'kept in document only' },
  });
  assert.deepEqual(withLanguage.errors, []);
  assert.equal(withLanguage.config.ui.language, 'en');
  assert.equal('futureKey' in withLanguage.config.ui, false);

  assert.deepEqual(configFromDocument({ dsh: 5 }).errors, [
    { field: 'dsh', message: '必须是表对象' },
  ]);
  assert.deepEqual(configFromDocument(null).errors, [
    { field: '', message: '配置文件顶层必须是表' },
  ]);
});

test('ui.language 默认值、合法值与非法值校验（双语）', () => {
  assert.equal(defaultConfig().ui.language, 'zh-CN');
  assert.deepEqual(configFromDocument({}).config.ui, { language: 'zh-CN' });
  assert.deepEqual(mergeSubmittedConfig(defaultConfig(), {}).config.ui, { language: 'zh-CN' });
  assert.deepEqual(
    mergeSubmittedConfig(
      { ...defaultConfig(), ui: { language: 'en' } },
      { widget: { size: 64 } },
    ).config.ui,
    { language: 'en' },
  );
  assert.deepEqual(
    mergeSubmittedConfig(defaultConfig(), { ui: { language: 'auto' } }).config.ui,
    { language: 'auto' },
  );
  assert.deepEqual(
    mergeSubmittedConfig(defaultConfig(), { ui: { other: 'ignored' } }).config.ui,
    { language: 'zh-CN' },
  );

  for (const language of ['zh-CN', 'en', 'auto']) {
    assert.deepEqual(errorsFor('ui.language', language), [], language);
  }
  for (const invalid of ['fr', 'zh-cn', 'EN', '', 'english', 'auto ', 1]) {
    const zhErrors = errorsFor('ui.language', invalid);
    assert.deepEqual(zhErrors, [
      { field: 'ui.language', message: '必须是 "zh-CN"、"en" 或 "auto"' },
    ]);
    const enErrors = errorsFor('ui.language', invalid, { locale: 'en' });
    assert.deepEqual(enErrors, [
      { field: 'ui.language', message: 'Must be "zh-CN", "en", or "auto"' },
    ]);
  }
});

test('校验错误与文档结构错误支持英文 locale', () => {
  assert.deepEqual(validateConfig(withField('widget.size', 1), { locale: 'en' }), [
    { field: 'widget.size', message: 'Must be between 8 and 256' },
  ]);
  assert.deepEqual(validateConfig(withField('widget.size', 52), { locale: 'en' }), []);
  assert.deepEqual(validateConfig(withField('widget.size', '52'), { locale: 'en' }), [
    { field: 'widget.size', message: 'Must be an integer' },
  ]);
  assert.deepEqual(validateConfig(null, { locale: 'en' }), [
    { field: '', message: 'config must be an object' },
  ]);
  assert.deepEqual(
    mergeSubmittedConfig(defaultConfig(), { widget: { size: 1 } }, { locale: 'en' }).errors,
    [{ field: 'widget.size', message: 'Must be between 8 and 256' }],
  );
  assert.deepEqual(
    configFromDocument(null, { locale: 'en' }).errors,
    [{ field: '', message: 'Config root must be a table' }],
  );
  assert.deepEqual(
    configFromDocument({ dsh: 5 }, { locale: 'en' }).errors,
    [{ field: 'dsh', message: 'Must be a table object' }],
  );
  assert.deepEqual(errorsFor('dsh.url', 'ftp://example.test', { locale: 'en' }), [
    { field: 'dsh.url', message: 'Only http and https URLs are supported' },
  ]);
});

test('theme.palette / variant 枚举、custom_colors 16 或 24 色与 pet 新字段校验', () => {
  const palettes = [
    'dsh',
    'onedark',
    'nord',
    'solarized-dark',
    'solarized-light',
    'gruvbox-dark',
    'gruvbox-light',
    'github',
    'default-dark',
    'default-light',
    'custom',
  ];
  for (const palette of palettes) {
    assert.deepEqual(errorsFor('theme.palette', palette), [], palette);
  }
  assert.deepEqual(errorsFor('theme.palette', 'default').map(error => error.field), ['theme.palette']);
  for (const variant of ['base24', 'base16']) {
    assert.deepEqual(errorsFor('theme.variant', variant), [], variant);
  }
  assert.deepEqual(errorsFor('theme.variant', 'base30').map(error => error.field), ['theme.variant']);
  const variantEntry = schemaEntries().find(entry => entry.key === 'theme.variant');
  assert.deepEqual(variantEntry.options, ['base24', 'base16']);
  assert.deepEqual(Object.keys(variantEntry.optionKeys), ['base24', 'base16']);
  const paletteEntry = schemaEntries().find(entry => entry.key === 'theme.palette');
  assert.deepEqual(
    paletteEntry.options.map(option => paletteEntry.optionKeys[option]),
    palettes.map(option => `schema.theme.palette.option.${option.replaceAll('-', '_')}`),
  );

  for (const count of [16, 24]) {
    const colors = JSON.stringify(Array.from({ length: count }, (_, index) => `#00000${index.toString(16)}`));
    assert.deepEqual(errorsFor('theme.custom_colors', ''), []);
    assert.deepEqual(errorsFor('theme.custom_colors', colors), []);
  }
  for (const invalid of [
    'not json',
    JSON.stringify(['#fff']),
    JSON.stringify(Array.from({ length: 16 }, () => '')),
    JSON.stringify(Array.from({ length: 15 }, () => '#000000')),
    JSON.stringify(Array.from({ length: 20 }, () => '#000000')),
  ]) {
    assert.deepEqual(
      errorsFor('theme.custom_colors', invalid).map(error => error.field),
      ['theme.custom_colors'],
      invalid,
    );
  }

  for (const valid of ['', '~', '~/work', '/tmp/work']) {
    assert.deepEqual(errorsFor('pet.default_cwd', valid), [], valid);
  }
  assert.deepEqual(
    errorsFor('pet.default_cwd', 'relative/path').map(error => error.field),
    ['pet.default_cwd'],
  );
  assert.deepEqual(errorsFor('pet.auto_new_session_secs', 3600), []);
  for (const invalid of [0, 86401, 1.5, '3600']) {
    assert.deepEqual(
      errorsFor('pet.auto_new_session_secs', invalid).map(error => error.field),
      ['pet.auto_new_session_secs'],
      String(invalid),
    );
  }
});
