// bot-glance DSH 设置页的字段元数据、默认值与校验规则：只保留 7 个外观字段。
// 桌宠、素材下载、语言与多后端连接由 bot-glance 原生设置中心管理；这里不再暴露那些字段，
// 保存时由 config-file.js 原样保留 config.toml 中的未知节/键。

import { DEFAULT_LOCALE, localizeError } from './i18n.js';

export const SECTION_ORDER = ['main_window', 'theme'];

function deepFreeze(object) {
  for (const value of Object.values(object)) {
    if (value !== null && typeof value === 'object') deepFreeze(value);
  }
  return Object.freeze(object);
}

export const DEFAULT_CONFIG = deepFreeze({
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

export function defaultConfig() {
  return {
    main_window: { ...DEFAULT_CONFIG.main_window },
    theme: { ...DEFAULT_CONFIG.theme },
  };
}

function isPlainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function hasOwn(object, key) {
  return Object.prototype.hasOwnProperty.call(object, key);
}

function integerValidator(min, max) {
  return value => {
    if (typeof value !== 'number' || !Number.isFinite(value) || !Number.isInteger(value)) {
      return { key: 'validation.integer' };
    }
    if (value < min || value > max) return { key: 'validation.range', params: { min, max } };
    return null;
  };
}

function floatValidator(min, max) {
  return value => {
    if (typeof value !== 'number' || !Number.isFinite(value)) return { key: 'validation.number' };
    if (value < min || value > max) return { key: 'validation.range', params: { min, max } };
    return null;
  };
}

function booleanValidator(value) {
  return typeof value === 'boolean' ? null : { key: 'validation.boolean' };
}

// 预设 id 与 lib/client.js 的 SCHEMES 键一致（dsh = 不换肤，沿用 DSH 原配色）。
export const THEME_PALETTES = [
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

// base24 追加 base10/11（更深的两级背景）与 base12..17（强调色的亮色变体）；base16 只用经典的 16 色。
export const THEME_VARIANTS = ['base24', 'base16'];

function validateThemePalette(value) {
  if (typeof value !== 'string' || !THEME_PALETTES.includes(value)) {
    return { key: 'validation.theme_palette' };
  }
  return null;
}

function validateThemeVariant(value) {
  if (typeof value !== 'string' || !THEME_VARIANTS.includes(value)) {
    return { key: 'validation.theme_variant' };
  }
  return null;
}

// 16（base16）或 24（base24）项 CSS 颜色数组序列化后的字符串；空串表示未启用自定义配色。
// 颜色值交给浏览器解析（与主题注入的 CSS 消费方式一致），这里只约束结构。
function validateThemeColors(value) {
  if (typeof value !== 'string') return { key: 'validation.string' };
  if (value === '') return null;
  let colors;
  try {
    colors = JSON.parse(value);
  } catch {
    return { key: 'validation.theme_colors_invalid' };
  }
  if (
    !Array.isArray(colors) ||
    (colors.length !== 16 && colors.length !== 24) ||
    colors.some(color => typeof color !== 'string' || color.trim() === '')
  ) {
    return { key: 'validation.theme_colors_invalid' };
  }
  return null;
}

// 仅 7 个外观字段；默认值与边界必须与 crates/bot-glance-core/src/config.rs 完全一致。
const FIELD_DEFS = [
  {
    key: 'main_window.opacity',
    section: 'main_window',
    name: 'opacity',
    kind: 'float',
    min: 0,
    max: 1,
    hot: true,
    validate: floatValidator(0, 1),
  },
  {
    key: 'main_window.blur',
    section: 'main_window',
    name: 'blur',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.blur_radius',
    section: 'main_window',
    name: 'blur_radius',
    kind: 'int',
    min: 0,
    max: 128,
    hot: true,
    validate: integerValidator(0, 128),
  },
  {
    key: 'main_window.inject_transparent_css',
    section: 'main_window',
    name: 'inject_transparent_css',
    kind: 'bool',
    hot: false,
    hasNote: true,
    validate: booleanValidator,
  },
  {
    key: 'theme.palette',
    section: 'theme',
    name: 'palette',
    kind: 'enum',
    options: THEME_PALETTES,
    hot: true,
    hasNote: true,
    validate: validateThemePalette,
  },
  {
    key: 'theme.variant',
    section: 'theme',
    name: 'variant',
    kind: 'enum',
    options: THEME_VARIANTS,
    hot: true,
    hasNote: true,
    validate: validateThemeVariant,
  },
  {
    key: 'theme.custom_colors',
    section: 'theme',
    name: 'custom_colors',
    kind: 'string',
    hot: true,
    hasNote: true,
    hasPlaceholder: true,
    validate: validateThemeColors,
  },
];

function optionKeySlug(value) {
  return String(value)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_');
}

// 给浏览器设置页的字段元数据：只给字典 key 引用，不含任何展示文案。
export function schemaEntries() {
  return FIELD_DEFS.map(field => {
    const entry = {
      key: field.key,
      section: field.section,
      kind: field.kind,
      labelKey: `schema.${field.key}.label`,
    };
    if (field.min !== undefined) entry.min = field.min;
    if (field.max !== undefined) entry.max = field.max;
    if (field.options !== undefined) {
      entry.options = [...field.options];
      entry.optionKeys = {};
      for (const option of field.options) {
        entry.optionKeys[option] = `schema.${field.key}.option.${optionKeySlug(option)}`;
      }
    }
    if (field.readOnly === true) entry.readOnly = true;
    entry.hot = field.hot === true;
    if (field.hasNote) entry.noteKey = `schema.${field.key}.note`;
    if (field.hasPlaceholder) entry.placeholderKey = `schema.${field.key}.placeholder`;
    return entry;
  });
}

// 校验外观配置对象（补全默认值后的形态）；返回全部字段错误，一次报全。
export function validateConfig(config, { locale = DEFAULT_LOCALE } = {}) {
  const errorFor = (field, descriptor) => ({
    field,
    message: localizeError(locale, descriptor),
  });
  if (!isPlainObject(config)) {
    return [errorFor('', { key: 'validation.config_object' })];
  }
  const errors = [];
  for (const section of SECTION_ORDER) {
    if (!hasOwn(config, section)) {
      errors.push(errorFor(section, { key: 'validation.table_missing' }));
      continue;
    }
    const table = config[section];
    if (!isPlainObject(table)) {
      errors.push(errorFor(section, { key: 'validation.table_expected' }));
      continue;
    }
    for (const field of FIELD_DEFS) {
      if (field.section !== section) continue;
      if (!hasOwn(table, field.name)) {
        errors.push(errorFor(field.key, { key: 'validation.field_missing' }));
        continue;
      }
      const descriptor = field.validate(table[field.name]);
      if (descriptor !== null) errors.push(errorFor(field.key, descriptor));
    }
  }
  return errors;
}

// 从解析后的完整 config.toml 文档中只提取 7 个外观字段并补齐默认值；
// 其它节（[dsh]/[pet]/[widget]/[ui]/[backends] 等）与未知键由调用方保留在原始文档里。
export function configFromDocument(document, { locale = DEFAULT_LOCALE } = {}) {
  const errorFor = (field, descriptor) => ({
    field,
    message: localizeError(locale, descriptor),
  });
  if (!isPlainObject(document)) {
    return {
      config: null,
      errors: [errorFor('', { key: 'validation.document_root_table' })],
    };
  }
  const config = defaultConfig();
  const errors = [];
  for (const section of SECTION_ORDER) {
    if (!hasOwn(document, section)) continue;
    const table = document[section];
    if (!isPlainObject(table)) {
      errors.push(errorFor(section, { key: 'validation.table_expected' }));
      continue;
    }
    for (const field of FIELD_DEFS) {
      if (field.section !== section) continue;
      if (hasOwn(table, field.name)) config[section][field.name] = table[field.name];
    }
  }
  return { config, errors };
}

// 把客户端提交的外观配置覆盖到现有有效外观配置上：未知键忽略，缺失键沿用现有值/默认值。
export function mergeSubmittedConfig(baseConfig, submitted, { locale = DEFAULT_LOCALE } = {}) {
  const errorFor = (field, descriptor) => ({
    field,
    message: localizeError(locale, descriptor),
  });
  if (!isPlainObject(submitted)) {
    return { config: null, errors: [errorFor('', { key: 'validation.config_object' })] };
  }
  const config = {
    main_window: { ...(baseConfig?.main_window ?? DEFAULT_CONFIG.main_window) },
    theme: { ...(baseConfig?.theme ?? DEFAULT_CONFIG.theme) },
  };
  const errors = [];
  for (const section of SECTION_ORDER) {
    if (!hasOwn(submitted, section)) continue;
    const table = submitted[section];
    if (!isPlainObject(table)) {
      errors.push(errorFor(section, { key: 'validation.table_expected' }));
      continue;
    }
    for (const field of FIELD_DEFS) {
      if (field.section !== section) continue;
      if (hasOwn(table, field.name)) config[section][field.name] = table[field.name];
    }
  }
  if (errors.length > 0) return { config: null, errors };
  const validated = validateConfig(config, { locale });
  if (validated.length > 0) return { config: null, errors: validated };
  return { config, errors: [] };
}
