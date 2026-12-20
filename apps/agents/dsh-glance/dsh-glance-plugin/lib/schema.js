// dsh-glance 配置的字段元数据、默认值与校验规则（与 SPEC §4.6 / §5 及 src/config.rs 对齐）。

import { DEFAULT_LOCALE, localizeError } from './i18n.js';

export const SECTION_ORDER = ['dsh', 'main_window', 'widget', 'pet', 'theme', 'ui'];

function deepFreeze(object) {
  for (const value of Object.values(object)) {
    if (value !== null && typeof value === 'object') deepFreeze(value);
  }
  return Object.freeze(object);
}

export const DEFAULT_CONFIG = deepFreeze({
  dsh: {
    url: 'http://127.0.0.1:3080/',
    home: '~/.dsh',
    retry_max_attempts: 5,
    retry_step_secs: 5,
  },
  main_window: {
    width: 1100,
    height: 760,
    opacity: 0.9,
    blur: true,
    blur_radius: 20,
    inject_transparent_css: true,
    open_on_startup: false,
    idle_destroy_enabled: true,
    idle_destroy_secs: 600,
  },
  widget: {
    layer: 'top',
    size: 52,
    opacity: 0.92,
    long_press_ms: 280,
    pos_x: -1,
    pos_y: -1,
    icon_path: '',
    done_toast_secs: 6,
  },
  pet: {
    enabled: true,
    selected: '',
    assets_dir: '',
    layer: 'overlay',
    default_cwd: '',
    auto_new_session_secs: 3600,
    ds_bot_enabled: false,
    ds_bot_id: '',
    ds_bot_endpoint: '',
    ds_bot_token: '',
  },
  theme: {
    palette: 'dsh',
    variant: 'base24',
    custom_colors: '',
  },
  ui: {
    language: 'zh-CN',
  },
});

export function defaultConfig() {
  return {
    dsh: { ...DEFAULT_CONFIG.dsh },
    main_window: { ...DEFAULT_CONFIG.main_window },
    widget: { ...DEFAULT_CONFIG.widget },
    pet: { ...DEFAULT_CONFIG.pet },
    theme: { ...DEFAULT_CONFIG.theme },
    ui: { ...DEFAULT_CONFIG.ui },
  };
}

function isPlainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function hasOwn(object, key) {
  return Object.prototype.hasOwnProperty.call(object, key);
}

function integerValidator(min, max) {
  return (value) => {
    if (typeof value !== 'number' || !Number.isFinite(value) || !Number.isInteger(value)) {
      return { key: 'validation.integer' };
    }
    if (value < min || value > max) return { key: 'validation.range', params: { min, max } };
    return null;
  };
}

function floatValidator(min, max) {
  return (value) => {
    if (typeof value !== 'number' || !Number.isFinite(value)) return { key: 'validation.number' };
    if (value < min || value > max) return { key: 'validation.range', params: { min, max } };
    return null;
  };
}

function booleanValidator(value) {
  return typeof value === 'boolean' ? null : { key: 'validation.boolean' };
}

function stringValidator(value) {
  return typeof value === 'string' ? null : { key: 'validation.string' };
}

function fixedValidator(expected) {
  return (value) =>
    value === expected ? null : { key: 'validation.fixed', params: { expected } };
}

function validateDshUrl(value) {
  if (typeof value !== 'string') return { key: 'validation.string' };
  const trimmed = value.trim();
  if (trimmed === '') return { key: 'validation.not_empty' };
  let url;
  try {
    url = new URL(trimmed);
  } catch {
    return { key: 'validation.url_invalid' };
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return { key: 'validation.url_scheme' };
  if (url.hostname === '') return { key: 'validation.url_missing_host' };
  if (url.username !== '' || url.password !== '') return { key: 'validation.url_userinfo' };
  if (url.hash !== '' || trimmed.includes('#')) return { key: 'validation.url_fragment' };
  return null;
}

// 与 Rust `parse_base_url` 同一保存形态：能解析的 URL 规范化为带尾斜杠的基址；
// 解析不了或类型不对的值原样返回，由 validateDshUrl 报错。
export function normalizeDshUrl(value) {
  if (typeof value !== 'string') return value;
  let url;
  try {
    url = new URL(value);
  } catch {
    return value;
  }
  if (!url.pathname.endsWith('/')) url.pathname += '/';
  return url.href;
}

function validateHome(value) {
  if (typeof value !== 'string') return { key: 'validation.string' };
  if (value.trim() === '') return { key: 'validation.not_empty' };
  return null;
}

function validatePetAssetsDir(value) {
  if (typeof value !== 'string') return { key: 'validation.string' };
  if (value === '') return null;
  if (value === '~' || value.startsWith('~/') || value.startsWith('/')) return null;
  return { key: 'validation.pet_assets_dir_path' };
}

function validatePetSelected(value) {
  if (typeof value !== 'string') return { key: 'validation.string' };
  if (value === '') return null;
  if (value === '.' || value === '..' || value.length > 64 || /[/\\:\u0000-\u001f]/.test(value)) {
    return { key: 'validation.pet_id_invalid' };
  }
  return null;
}

function anyString(value) {
  return typeof value === 'string' ? null : { key: 'validation.string' };
}

function validateUiLanguage(value) {
  if (typeof value !== 'string' || !['zh-CN', 'en', 'auto'].includes(value)) {
    return { key: 'validation.ui_language' };
  }
  return null;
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
    !Array.isArray(colors)
    || (colors.length !== 16 && colors.length !== 24)
    || colors.some(color => typeof color !== 'string' || color.trim() === '')
  ) {
    return { key: 'validation.theme_colors_invalid' };
  }
  return null;
}

const FIELD_DEFS = [
  {
    key: 'dsh.url',
    section: 'dsh',
    name: 'url',
    kind: 'string',
    hot: false,
    hasNote: true,
    validate: validateDshUrl,
  },
  {
    key: 'dsh.home',
    section: 'dsh',
    name: 'home',
    kind: 'string',
    hot: false,
    hasNote: true,
    validate: validateHome,
  },
  {
    key: 'dsh.retry_max_attempts',
    section: 'dsh',
    name: 'retry_max_attempts',
    kind: 'int',
    readOnly: true,
    hot: false,
    hasNote: true,
    validate: fixedValidator(5),
  },
  {
    key: 'dsh.retry_step_secs',
    section: 'dsh',
    name: 'retry_step_secs',
    kind: 'int',
    readOnly: true,
    hot: false,
    hasNote: true,
    validate: fixedValidator(5),
  },
  {
    key: 'main_window.width',
    section: 'main_window',
    name: 'width',
    kind: 'int',
    min: 320,
    max: 7680,
    hot: false,
    validate: integerValidator(320, 7680),
  },
  {
    key: 'main_window.height',
    section: 'main_window',
    name: 'height',
    kind: 'int',
    min: 240,
    max: 4320,
    hot: false,
    validate: integerValidator(240, 4320),
  },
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
    key: 'main_window.open_on_startup',
    section: 'main_window',
    name: 'open_on_startup',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.idle_destroy_enabled',
    section: 'main_window',
    name: 'idle_destroy_enabled',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.idle_destroy_secs',
    section: 'main_window',
    name: 'idle_destroy_secs',
    kind: 'int',
    min: 1,
    max: 86400,
    hot: false,
    hasNote: true,
    validate: integerValidator(1, 86400),
  },
  {
    key: 'widget.layer',
    section: 'widget',
    name: 'layer',
    kind: 'enum',
    options: ['top', 'overlay'],
    hot: false,
    validate: value => {
      if (typeof value !== 'string') return { key: 'validation.string' };
      if (!['top', 'overlay'].includes(value)) return { key: 'validation.widget_layer_enum' };
      return null;
    },
  },
  {
    key: 'widget.size',
    section: 'widget',
    name: 'size',
    kind: 'int',
    min: 8,
    max: 256,
    hot: true,
    validate: integerValidator(8, 256),
  },
  {
    key: 'widget.opacity',
    section: 'widget',
    name: 'opacity',
    kind: 'float',
    min: 0,
    max: 1,
    hot: true,
    validate: floatValidator(0, 1),
  },
  {
    key: 'widget.long_press_ms',
    section: 'widget',
    name: 'long_press_ms',
    kind: 'int',
    min: 50,
    max: 2000,
    hot: true,
    validate: integerValidator(50, 2000),
  },
  {
    key: 'widget.pos_x',
    section: 'widget',
    name: 'pos_x',
    kind: 'int',
    min: -1,
    max: 32768,
    hot: true,
    hasNote: true,
    validate: integerValidator(-1, 32768),
  },
  {
    key: 'widget.pos_y',
    section: 'widget',
    name: 'pos_y',
    kind: 'int',
    min: -1,
    max: 32768,
    hot: true,
    hasNote: true,
    validate: integerValidator(-1, 32768),
  },
  {
    key: 'widget.icon_path',
    section: 'widget',
    name: 'icon_path',
    kind: 'string',
    hot: true,
    hasNote: true,
    hasPlaceholder: true,
    validate: stringValidator,
  },
  {
    key: 'widget.done_toast_secs',
    section: 'widget',
    name: 'done_toast_secs',
    kind: 'int',
    min: 0,
    max: 60,
    hot: true,
    validate: integerValidator(0, 60),
  },
  {
    key: 'pet.enabled',
    section: 'pet',
    name: 'enabled',
    kind: 'bool',
    hot: false,
    hasNote: true,
    validate: booleanValidator,
  },
  {
    key: 'pet.selected',
    section: 'pet',
    name: 'selected',
    kind: 'string',
    hot: false,
    hasNote: true,
    validate: validatePetSelected,
  },
  {
    key: 'pet.assets_dir',
    section: 'pet',
    name: 'assets_dir',
    kind: 'string',
    hot: false,
    hasNote: true,
    hasPlaceholder: true,
    validate: validatePetAssetsDir,
  },
  {
    key: 'pet.layer',
    section: 'pet',
    name: 'layer',
    kind: 'enum',
    options: ['overlay', 'top'],
    hot: false,
    validate: value => {
      if (typeof value !== 'string') return { key: 'validation.string' };
      if (!['overlay', 'top'].includes(value)) return { key: 'validation.pet_layer_enum' };
      return null;
    },
  },
  {
    key: 'pet.default_cwd',
    section: 'pet',
    name: 'default_cwd',
    kind: 'string',
    hot: true,
    hasNote: true,
    hasPlaceholder: true,
    validate: validatePetAssetsDir,
  },
  {
    key: 'pet.auto_new_session_secs',
    section: 'pet',
    name: 'auto_new_session_secs',
    kind: 'int',
    min: 1,
    max: 86400,
    hot: true,
    validate: integerValidator(1, 86400),
  },
  {
    key: 'pet.ds_bot_enabled',
    section: 'pet',
    name: 'ds_bot_enabled',
    kind: 'bool',
    hot: true,
    validate: booleanValidator,
  },
  {
    key: 'pet.ds_bot_id',
    section: 'pet',
    name: 'ds_bot_id',
    kind: 'string',
    hot: true,
    hasNote: true,
    hasPlaceholder: true,
    validate: anyString,
  },
  {
    key: 'pet.ds_bot_endpoint',
    section: 'pet',
    name: 'ds_bot_endpoint',
    kind: 'string',
    hot: true,
    hasNote: true,
    hasPlaceholder: true,
    validate: anyString,
  },
  {
    key: 'pet.ds_bot_token',
    section: 'pet',
    name: 'ds_bot_token',
    kind: 'string',
    hot: true,
    hasNote: true,
    validate: anyString,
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
  {
    key: 'ui.language',
    section: 'ui',
    name: 'language',
    kind: 'enum',
    options: ['zh-CN', 'en', 'auto'],
    hot: false,
    hasNote: true,
    validate: validateUiLanguage,
  },
];

function optionKeySlug(value) {
  return String(value)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_');
}

// 给浏览器设置页的字段元数据：只给字典 key 引用，不含任何展示文案。
export function schemaEntries() {
  return FIELD_DEFS.map((field) => {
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

// 校验完整配置对象（补全默认值后的形态）；返回全部字段错误，一次报全。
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

// 从解析后的 TOML 文档提取已知字段并补齐默认值；未知键由调用方保留在原始文档里。
// 这里只检查表结构，不检查取值范围（POST 时允许用户提交合法值修复文件里的旧越界值）。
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
  config.dsh.url = normalizeDshUrl(config.dsh.url);
  return { config, errors };
}

// 把客户端提交的 config 覆盖到现有有效配置上：未知键忽略，缺失键沿用现有值/默认值。
// 只读字段原样覆盖进结果，由 validateConfig 统一拒绝被修改的固定值。
export function mergeSubmittedConfig(baseConfig, submitted, { locale = DEFAULT_LOCALE } = {}) {
  const errorFor = (field, descriptor) => ({
    field,
    message: localizeError(locale, descriptor),
  });
  if (!isPlainObject(submitted)) {
    return { config: null, errors: [errorFor('', { key: 'validation.config_object' })] };
  }
  const config = {
    dsh: { ...baseConfig.dsh },
    main_window: { ...baseConfig.main_window },
    widget: { ...baseConfig.widget },
    pet: { ...baseConfig.pet },
    theme: { ...(baseConfig.theme ?? DEFAULT_CONFIG.theme) },
    ui: { ...(baseConfig.ui ?? DEFAULT_CONFIG.ui) },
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
  config.dsh.url = normalizeDshUrl(config.dsh.url);
  return { config, errors: validateConfig(config, { locale }) };
}
