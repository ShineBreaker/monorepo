import test from 'node:test';
import assert from 'node:assert/strict';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from 'node:fs';
import { readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  DEFAULT_LOCALE,
  LocalizedError,
  SUPPORTED_LOCALES,
  localizeError,
  messagesFor,
  normalizeTag,
  requestLanguages,
  resolveRequestLocale,
  t,
} from '../lib/i18n.js';

const dictionaries = {
  'zh-CN': JSON.parse(
    await readFile(new URL('../lib/i18n/zh-CN.json', import.meta.url), 'utf8'),
  ),
  en: JSON.parse(await readFile(new URL('../lib/i18n/en.json', import.meta.url), 'utf8')),
};

function placeholders(template) {
  return [...template.matchAll(/\{([a-z0-9_]+)\}/g)].map(match => match[1]).sort();
}

function requestWith(headers) {
  return { headers: new Headers(headers) };
}

test('字典双语 key 对齐、扁平非空且占位符一致', () => {
  assert.deepEqual([...SUPPORTED_LOCALES], ['zh-CN', 'en']);
  assert.equal(DEFAULT_LOCALE, 'zh-CN');

  for (const locale of SUPPORTED_LOCALES) {
    const dictionary = dictionaries[locale];
    assert.ok(dictionary && typeof dictionary === 'object' && !Array.isArray(dictionary));
    for (const [key, value] of Object.entries(dictionary)) {
      assert.match(key, /^[a-z0-9_]+(\.[a-z0-9_]+)+$/, key);
      assert.equal(typeof value, 'string', key);
      assert.ok(value.trim().length > 0, `${locale}:${key}`);
      for (const placeholder of placeholders(value)) {
        assert.match(placeholder, /^[a-z0-9_]+$/, `${locale}:${key}`);
      }
    }
  }

  const zhKeys = Object.keys(dictionaries['zh-CN']).sort();
  const enKeys = Object.keys(dictionaries.en).sort();
  assert.deepEqual(enKeys, zhKeys);
  for (const key of zhKeys) {
    const zh = dictionaries['zh-CN'][key];
    const en = dictionaries.en[key];
    assert.deepEqual(placeholders(en), placeholders(zh), key);
    assert.equal(typeof zh, 'string', key);
  }
  assert.deepEqual(Object.keys(messagesFor('zh-CN')).sort(), zhKeys);
  assert.equal(messagesFor('zh-CN')['schema.theme.palette.label'], '配色方案');
  assert.equal(messagesFor('en')['schema.theme.palette.label'], 'Color palette');
  assert.equal(messagesFor('fr')['validation.integer'], '必须是整数');
});

test('normalizeTag 归一化语言标签，未知或 C/POSIX 返回 null', () => {
  for (const [tag, expected] of [
    ['zh', 'zh-CN'],
    ['zh-CN', 'zh-CN'],
    ['zh_CN.UTF-8', 'zh-CN'],
    ['zh-Hans-CN', 'zh-CN'],
    ['ZH_CN@euro', 'zh-CN'],
    ['en', 'en'],
    ['en-US', 'en'],
    ['en_US.UTF-8', 'en'],
    ['en@latin', 'en'],
  ]) {
    assert.equal(normalizeTag(tag), expected, tag);
  }
  for (const tag of ['', '   ', 'fr', 'fr_FR.UTF-8', 'C', 'POSIX', 'de', null, 5]) {
    assert.equal(normalizeTag(tag), null, String(tag));
  }
});

test('t 插值、回退、缺参原样与嵌套 LocalizedError 渲染', () => {
  assert.equal(t('en', 'validation.range', { min: 8, max: 256 }), 'Must be between 8 and 256');
  assert.equal(t('zh-CN', 'validation.range', { min: 8, max: 256 }), '必须在 8 到 256 之间');
  assert.equal(t('en', 'ui.blur.preview_on', { radius: 20 }), 'Blur preview · 20px');
  assert.equal(t('zh-CN', 'ui.blur.preview_on', { radius: 20 }), '模糊预览 · 20px');
  assert.equal(t('en', 'ui.theme.palette_note'), "Adapts to DSH's light / dark mode automatically; previewed and saved as you pick, with every change written back to the config file.");
  assert.equal(t('en', 'missing.key'), 'missing.key');
  assert.equal(t('fr', 'validation.integer'), '必须是整数');

  const nested = new LocalizedError('host.config.read_failed', {
    error: new LocalizedError('host.config.toml_parse_failed', { detail: 'line 1' }),
  });
  assert.equal(nested.message, '无法读取配置文件：TOML 解析失败：line 1');
  assert.equal(
    nested.format('en'),
    'Failed to read config file: Failed to parse TOML: line 1',
  );
  assert.equal(
    t('en', 'host.config.read_failed', { error: { key: 'host.config.no_config_dir' } }),
    'Failed to read config file: No usable XDG_CONFIG_HOME or HOME set; cannot locate config directory',
  );

  const error = new LocalizedError('validation.theme_palette');
  assert.equal(error.message, '必须是受支持的配色方案');
  assert.equal(error.format('en'), 'Must be a supported color palette');
  assert.equal(localizeError('en', error), 'Must be a supported color palette');
  assert.equal(localizeError('en', new Error('boom')), 'boom');
  assert.equal(localizeError('zh-CN', 'plain'), 'plain');
  assert.equal(localizeError('zh-CN', null), '');
  assert.equal(
    localizeError('en', { key: 'validation.range', params: { min: 0, max: 1 } }),
    'Must be between 0 and 1',
  );
});

test('requestLanguages 优先 X-Dsh-Glance-Locale，缺失时降级 Accept-Language 并去掉 q 参数', () => {
  assert.deepEqual(
    requestLanguages(
      requestWith({
        'X-Dsh-Glance-Locale': 'en-US, zh-CN',
        'Accept-Language': 'zh-CN',
      }),
    ),
    ['en-US', 'zh-CN'],
  );
  assert.deepEqual(
    requestLanguages(requestWith({ 'Accept-Language': 'en-US,en;q=0.9,zh;q=0.8' })),
    ['en-US', 'en', 'zh'],
  );
  assert.deepEqual(requestLanguages(requestWith({})), []);
  assert.deepEqual(requestLanguages(null), []);
  assert.deepEqual(requestLanguages({ headers: { 'x-dsh-glance-locale': 'en' } }), ['en']);
});

test('resolveRequestLocale 遵循优先级与缺失/非法配置语义', () => {
  const enHeader = requestWith({ 'X-Dsh-Glance-Locale': 'en-US' });
  const zhHeader = requestWith({ 'X-Dsh-Glance-Locale': 'zh-CN' });

  // 缺失配置/旧配置缺 [ui]/显式 zh-CN 一律 zh-CN，请求头不覆盖。
  assert.equal(resolveRequestLocale({}, enHeader, undefined), 'zh-CN');
  assert.equal(resolveRequestLocale({}, enHeader, 'zh-CN'), 'zh-CN');
  // 显式 en 不被 zh-CN 请求头覆盖。
  assert.equal(resolveRequestLocale({}, zhHeader, 'en'), 'en');
  // 仅 auto 才探测请求头，随后宿主环境，最后 zh-CN。
  assert.equal(resolveRequestLocale({}, enHeader, 'auto'), 'en');
  assert.equal(
    resolveRequestLocale({ LANG: 'en_US.UTF-8' }, requestWith({}), 'auto'),
    'en',
  );
  assert.equal(
    resolveRequestLocale(
      { LC_ALL: 'zh_CN.UTF-8', LANG: 'en_US.UTF-8' },
      requestWith({}),
      'auto',
    ),
    'zh-CN',
  );
  assert.equal(
    resolveRequestLocale(
      { LC_ALL: 'C', LANG: 'en_US.UTF-8' },
      requestWith({}),
      'auto',
    ),
    'zh-CN',
  );
  assert.equal(
    resolveRequestLocale(
      { LC_ALL: '', LC_MESSAGES: '', LANG: '', LANGUAGE: 'en:fr' },
      requestWith({}),
      'auto',
    ),
    'en',
  );
  assert.equal(
    resolveRequestLocale(
      {},
      requestWith({ 'Accept-Language': 'en-US,en;q=0.9' }),
      'auto',
    ),
    'en',
  );
  // 非法配置值回退 zh-CN，不得当成 auto。
  assert.equal(resolveRequestLocale({}, enHeader, 'fr'), 'zh-CN');
  assert.equal(resolveRequestLocale({}, enHeader, 'EN'), 'zh-CN');

  // DSH_GLANCE_LANG 覆盖配置与请求头；auto 走探测；无法识别忽略并继续下一层。
  assert.equal(resolveRequestLocale({ DSH_GLANCE_LANG: 'en' }, zhHeader, 'zh-CN'), 'en');
  assert.equal(resolveRequestLocale({ DSH_GLANCE_LANG: 'zh-CN' }, zhHeader, 'en'), 'zh-CN');
  assert.equal(resolveRequestLocale({ DSH_GLANCE_LANG: 'auto' }, enHeader, 'zh-CN'), 'en');
  assert.equal(
    resolveRequestLocale({ DSH_GLANCE_LANG: 'auto', LANG: 'en_US.UTF-8' }, requestWith({}), 'zh-CN'),
    'en',
  );
  // 环境变量 auto 与 Rust 一致按 ASCII 大小写不敏感处理；配置值仍精确匹配。
  assert.equal(resolveRequestLocale({ DSH_GLANCE_LANG: 'AUTO' }, enHeader, 'zh-CN'), 'en');
  assert.equal(
    resolveRequestLocale({ DSH_GLANCE_LANG: 'Auto', LANG: 'en_US.UTF-8' }, requestWith({}), 'zh-CN'),
    'en',
  );
  assert.equal(resolveRequestLocale({}, enHeader, 'AUTO'), 'zh-CN');

  const originalWarn = console.warn;
  let warned = null;
  console.warn = (...args) => {
    warned = args;
  };
  try {
    assert.equal(resolveRequestLocale({ DSH_GLANCE_LANG: 'fr' }, zhHeader, 'en'), 'en');
  } finally {
    console.warn = originalWarn;
  }
  assert.equal(warned[0], 'DSH_GLANCE_LANG');
  assert.equal(warned[1], 'fr');
});

test('messagesFor 返回字典副本且隔离修改', () => {
  const copy = messagesFor('en');
  copy['ui.style.title'] = 'mutated';
  assert.equal(messagesFor('en')['ui.style.title'], 'Interface style');
});

test('字典按 mtime 重读，重读失败沿用上一份有效字典，修复后恢复更新', async () => {
  const directory = mkdtempSync(join(tmpdir(), 'dsh-glance-i18n-'));
  try {
    const copyRoot = join(directory, 'lib');
    const copyI18n = join(copyRoot, 'i18n');
    mkdirSync(copyI18n, { recursive: true });
    copyFileSync(new URL('../lib/i18n.js', import.meta.url), join(copyRoot, 'i18n.js'));
    copyFileSync(new URL('../lib/i18n/zh-CN.json', import.meta.url), join(copyI18n, 'zh-CN.json'));
    copyFileSync(new URL('../lib/i18n/en.json', import.meta.url), join(copyI18n, 'en.json'));

    const zhPath = join(copyI18n, 'zh-CN.json');
    const enPath = join(copyI18n, 'en.json');
    const zhBase = JSON.parse(readFileSync(zhPath, 'utf8'));
    const enBase = JSON.parse(readFileSync(enPath, 'utf8'));

    // 每次拨到递增的未来时间，避免文件系统 mtime 精度不足导致戳不变。
    let tick = Date.now() + 60_000;
    function bumpMtime(path) {
      tick += 10_000;
      const next = new Date(tick);
      utimesSync(path, next, next);
    }

    const loaded = await import(pathToFileURL(join(copyRoot, 'i18n.js')).href + `?v=${Date.now()}`);
    assert.equal(loaded.messagesFor('zh-CN')['ui.style.title'], '界面样式');

    const zhKey = 'ui.reload.probe';
    writeFileSync(zhPath, JSON.stringify({ ...zhBase, [zhKey]: '热更新文案' }, null, 2));
    bumpMtime(zhPath);
    assert.equal(loaded.messagesFor('zh-CN')[zhKey], '热更新文案');
    assert.equal(loaded.t('zh-CN', zhKey), '热更新文案');
    // en 字典不含新键，既有 en 文案不受 zh-CN 变动影响。
    assert.equal(Object.hasOwn(loaded.messagesFor('en'), zhKey), false);
    assert.equal(loaded.messagesFor('en')['ui.style.title'], 'Interface style');
    assert.equal(loaded.t('en', 'ui.style.title'), 'Interface style');

    writeFileSync(enPath, JSON.stringify({ ...enBase, [zhKey]: 'Reloaded copy' }, null, 2));
    bumpMtime(enPath);
    assert.equal(loaded.messagesFor('en')[zhKey], 'Reloaded copy');
    assert.equal(loaded.t('en', zhKey), 'Reloaded copy');
    assert.equal(loaded.t('zh-CN', zhKey), '热更新文案');

    // 坏 JSON 重读失败：不抛错、沿用上一份有效字典，并输出带文件名与错误信息的告警；
    // 缓存戳不前进，所以再次调用仍会尝试重读并告警。
    const zhValidSnapshot = loaded.messagesFor('zh-CN');
    writeFileSync(zhPath, '{ "ui.style.title": ');
    bumpMtime(zhPath);
    const originalWarn = console.warn;
    const warnings = [];
    console.warn = (...args) => {
      warnings.push(args.map(String).join(' '));
    };
    try {
      const fallback = loaded.messagesFor('zh-CN');
      assert.deepEqual(fallback, zhValidSnapshot);
      assert.equal(fallback[zhKey], '热更新文案');
      assert.equal(warnings.length, 1);
      assert.match(warnings[0], /zh-CN\.json/);

      // 每次取字典都重试，失败时各告警一次；字典内容保持上一份有效值。
      assert.equal(loaded.t('zh-CN', 'ui.style.title'), '界面样式');
      assert.equal(loaded.messagesFor('zh-CN')[zhKey], '热更新文案');
      assert.equal(warnings.length, 3);
    } finally {
      console.warn = originalWarn;
    }

    const fixedKey = 'ui.reload.fixed';
    writeFileSync(
      zhPath,
      JSON.stringify({ ...zhBase, [zhKey]: '热更新文案', [fixedKey]: '修复后文案' }, null, 2),
    );
    bumpMtime(zhPath);
    assert.equal(loaded.messagesFor('zh-CN')[fixedKey], '修复后文案');
    assert.equal(loaded.t('zh-CN', fixedKey), '修复后文案');
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test('字典首次读取仍从磁盘发生，模块加载本身不固化', async () => {
  const directory = mkdtempSync(join(tmpdir(), 'dsh-glance-i18n-lazy-'));
  try {
    const copyRoot = join(directory, 'lib');
    mkdirSync(copyRoot, { recursive: true });
    copyFileSync(new URL('../lib/i18n.js', import.meta.url), join(copyRoot, 'i18n.js'));

    const loaded = await import(
      pathToFileURL(join(copyRoot, 'i18n.js')).href + `?v=${Date.now()}`
    );
    assert.throws(() => loaded.messagesFor('zh-CN'), /ENOENT/);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
