import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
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
  assert.equal(messagesFor('zh-CN')['schema.ui.language.label'], '界面语言');
  assert.equal(messagesFor('en')['schema.ui.language.label'], 'Interface language');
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
  assert.equal(
    t('en', 'ui.pet.downloading_progress', { done: 3, total: 7 }),
    'Downloading pet assets… 3/7',
  );
  assert.equal(
    t('zh-CN', 'ui.pet.downloading_progress', { done: 3, total: 7 }),
    '正在下载桌宠素材… 3/7',
  );
  assert.equal(t('en', 'validation.range', { min: 8, max: 256 }), 'Must be between 8 and 256');
  assert.equal(
    t('en', 'ui.pet.empty.hidden_item', { name: 'pet' }),
    'pet (display = {display})',
  );
  assert.equal(t('en', 'missing.key'), 'missing.key');
  assert.equal(t('fr', 'validation.integer'), '必须是整数');

  const nested = new LocalizedError('host.config.read_failed', {
    error: new LocalizedError('host.download.file_failed', { path: 'x.webm', status: 404 }),
  });
  assert.equal(nested.message, '无法读取配置文件：下载 x.webm 失败（HTTP 404）');
  assert.equal(
    nested.format('en'),
    'Failed to read the config file: Failed to download x.webm (HTTP 404)',
  );
  assert.equal(
    t('en', 'host.config.read_failed', { error: { key: 'host.download.idle_missing' } }),
    'Failed to read the config file: Downloaded config.jsonc is missing animations.idle',
  );

  const error = new LocalizedError('validation.ui_language');
  assert.equal(error.message, '必须是 "zh-CN"、"en" 或 "auto"');
  assert.equal(error.format('en'), 'Must be "zh-CN", "en", or "auto"');
  assert.equal(localizeError('en', error), 'Must be "zh-CN", "en", or "auto"');
  assert.equal(localizeError('en', new Error('boom')), 'boom');
  assert.equal(localizeError('zh-CN', 'plain'), 'plain');
  assert.equal(localizeError('zh-CN', null), '');
  assert.equal(
    localizeError('en', { key: 'validation.fixed', params: { expected: 5 } }),
    'Fixed at 5 and cannot be changed',
  );
});

test('requestLanguages 优先 X-DSH-Glance-Locale，缺失时降级 Accept-Language 并去掉 q 参数', () => {
  assert.deepEqual(
    requestLanguages(
      requestWith({
        'X-DSH-Glance-Locale': 'en-US, zh-CN',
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
  const enHeader = requestWith({ 'X-DSH-Glance-Locale': 'en-US' });
  const zhHeader = requestWith({ 'X-DSH-Glance-Locale': 'zh-CN' });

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
  copy['ui.nav.label'] = 'mutated';
  assert.equal(messagesFor('en')['ui.nav.label'], 'Desktop Companion');
});
