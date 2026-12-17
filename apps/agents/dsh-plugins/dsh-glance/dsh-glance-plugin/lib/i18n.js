// 插件宿主与浏览器设置页共用的多语言支持：字典按语言分文件单源存放，
// 浏览器端经 GET /api/dsh-glance/i18n 取得当前语言的完整消息表。

import { readFileSync } from 'node:fs';

const DICTIONARIES = {
  'zh-CN': JSON.parse(readFileSync(new URL('./i18n/zh-CN.json', import.meta.url), 'utf8')),
  en: JSON.parse(readFileSync(new URL('./i18n/en.json', import.meta.url), 'utf8')),
};

export const SUPPORTED_LOCALES = Object.freeze(['zh-CN', 'en']);
export const DEFAULT_LOCALE = 'zh-CN';

/** 把任意语言标签归一化为受支持的 locale：zh* -> zh-CN，en* -> en，其余返回 null。 */
export function normalizeTag(tag) {
  if (typeof tag !== 'string') return null;
  let value = tag.trim();
  if (value === '') return null;
  const suffix = value.search(/[.@]/);
  if (suffix !== -1) value = value.slice(0, suffix);
  value = value.replace(/_/g, '-').toLowerCase();
  const primary = value.split('-')[0];
  if (primary === 'zh') return 'zh-CN';
  if (primary === 'en') return 'en';
  return null;
}

function supportedLocale(locale) {
  return SUPPORTED_LOCALES.includes(locale) ? locale : DEFAULT_LOCALE;
}

function lookup(locale, key) {
  if (typeof key !== 'string') return undefined;
  const dictionary = DICTIONARIES[locale];
  if (!dictionary || !Object.prototype.hasOwnProperty.call(dictionary, key)) return undefined;
  return dictionary[key];
}

function renderParam(locale, value) {
  if (value instanceof LocalizedError) return value.format(locale);
  if (value !== null && typeof value === 'object' && typeof value.key === 'string') {
    return t(locale, value.key, value.params);
  }
  return String(value);
}

/** 按 locale 取文案并做 {name} 插值；嵌套 LocalizedError/描述对象递归渲染，缺参保持原样。 */
export function t(locale, key, params) {
  const resolved = supportedLocale(locale);
  const template = lookup(resolved, key) ?? lookup(DEFAULT_LOCALE, key) ?? key;
  if (typeof template !== 'string') return String(key);
  if (params === null || typeof params !== 'object') return template;
  return template.replace(/\{([a-z0-9_]+)\}/g, (match, name) => {
    if (!Object.prototype.hasOwnProperty.call(params, name)) return match;
    const value = params[name];
    if (value === undefined) return match;
    return renderParam(resolved, value);
  });
}

/** 返回指定语言的完整扁平字典副本；未知 locale 回退 zh-CN。 */
export function messagesFor(locale = DEFAULT_LOCALE) {
  return { ...DICTIONARIES[supportedLocale(locale)] };
}

/** 结构化本地化错误：message 默认按 zh-CN 渲染以兼容直接调用者，format(locale) 按指定语言渲染。 */
export class LocalizedError extends Error {
  constructor(key, params = {}, options = {}) {
    super(t(DEFAULT_LOCALE, key, params));
    this.name = 'LocalizedError';
    this.key = key;
    this.params = params ?? {};
    if (options && options.cause !== undefined) this.cause = options.cause;
  }

  format(locale = DEFAULT_LOCALE) {
    return t(locale, this.key, this.params);
  }
}

/** HTTP 边界统一出口：把 LocalizedError/{key,params}/Error/字符串渲染为请求语言的字符串。 */
export function localizeError(locale = DEFAULT_LOCALE, value) {
  if (value === undefined) {
    value = locale;
    locale = DEFAULT_LOCALE;
  }
  const resolved = supportedLocale(locale);
  if (value === null || value === undefined) return '';
  if (value instanceof LocalizedError) return value.format(resolved);
  if (typeof value === 'object' && typeof value.key === 'string') {
    return t(resolved, value.key, value.params);
  }
  if (value instanceof Error) return value.message;
  return String(value);
}

function headerValue(request, name) {
  const headers = request && request.headers;
  if (!headers) return null;
  if (typeof headers.get === 'function') {
    const value = headers.get(name);
    if (typeof value === 'string') return value;
    const lower = headers.get(name.toLowerCase());
    return typeof lower === 'string' ? lower : null;
  }
  if (typeof headers === 'object') {
    for (const key of Object.keys(headers)) {
      if (key.toLowerCase() === name.toLowerCase() && typeof headers[key] === 'string') {
        return headers[key];
      }
    }
  }
  return null;
}

/** 从请求头取语言标签列表：优先 X-DSH-Glance-Locale，缺失时降级 Accept-Language。 */
export function requestLanguages(request) {
  const explicit = headerValue(request, 'X-DSH-Glance-Locale');
  const source =
    explicit !== null && explicit.trim() !== ''
      ? explicit
      : headerValue(request, 'Accept-Language');
  if (typeof source !== 'string') return [];
  return source
    .split(',')
    .map(part => part.split(';')[0].trim())
    .filter(tag => tag !== '');
}

function localeFromEnv(env) {
  for (const name of ['LC_ALL', 'LC_MESSAGES', 'LANG']) {
    const value = env && env[name];
    if (typeof value === 'string' && value.trim() !== '') {
      return normalizeTag(value) ?? DEFAULT_LOCALE;
    }
  }
  const list = env && env.LANGUAGE;
  if (typeof list === 'string' && list.trim() !== '') {
    for (const entry of list.split(':')) {
      const locale = normalizeTag(entry);
      if (locale) return locale;
    }
  }
  return DEFAULT_LOCALE;
}

function autoLocale(env, request) {
  for (const tag of requestLanguages(request)) {
    const locale = normalizeTag(tag);
    if (locale) return locale;
  }
  return localeFromEnv(env);
}

/**
 * 解析请求语言：DSH_GLANCE_LANG > 配置 ui.language（zh-CN/en 直接生效，仅 auto 探测
 * 请求头与宿主环境）> zh-CN。无法识别的 DSH_GLANCE_LANG 忽略并继续下一层。
 */
export function resolveRequestLocale(env = {}, request, configLanguage = DEFAULT_LOCALE) {
  const override = env && env.DSH_GLANCE_LANG;
  if (typeof override === 'string' && override.trim() !== '') {
    const value = override.trim();
    if (value.toLowerCase() === 'auto') return autoLocale(env, request);
    const locale = normalizeTag(value);
    if (locale) return locale;
    if (typeof console !== 'undefined' && typeof console.warn === 'function') {
      console.warn('DSH_GLANCE_LANG', value);
    }
  }
  if (configLanguage === 'auto') return autoLocale(env, request);
  if (configLanguage === 'zh-CN' || configLanguage === 'en') return configLanguage;
  return DEFAULT_LOCALE;
}
