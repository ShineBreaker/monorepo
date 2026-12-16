// dsh-glance 配置的字段元数据、默认值与校验规则（与 SPEC §4.6 / §5 及 src/config.rs 对齐）。

export const SECTION_ORDER = ['dsh', 'main_window', 'widget', 'pet'];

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
    enabled: true,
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
  },
});

export function defaultConfig() {
  return {
    dsh: { ...DEFAULT_CONFIG.dsh },
    main_window: { ...DEFAULT_CONFIG.main_window },
    widget: { ...DEFAULT_CONFIG.widget },
    pet: { ...DEFAULT_CONFIG.pet },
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
      return '必须是整数';
    }
    if (value < min || value > max) return `必须在 ${min} 到 ${max} 之间`;
    return null;
  };
}

function floatValidator(min, max) {
  return (value) => {
    if (typeof value !== 'number' || !Number.isFinite(value)) return '必须是数字';
    if (value < min || value > max) return `必须在 ${min} 到 ${max} 之间`;
    return null;
  };
}

function booleanValidator(value) {
  return typeof value === 'boolean' ? null : '必须是布尔值';
}

function stringValidator(value) {
  return typeof value === 'string' ? null : '必须是字符串';
}

function fixedValidator(expected) {
  return (value) => (value === expected ? null : `固定为 ${expected}，不可修改`);
}

function validateDshUrl(value) {
  if (typeof value !== 'string') return '必须是字符串';
  const trimmed = value.trim();
  if (trimmed === '') return '不能为空';
  let url;
  try {
    url = new URL(trimmed);
  } catch {
    return '必须是合法的 http/https 地址';
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return '只支持 http 或 https 地址';
  if (url.hostname === '') return '缺少主机名';
  if (url.username !== '' || url.password !== '') return '不能包含用户名或密码';
  if (url.hash !== '' || trimmed.includes('#')) return '不能包含片段';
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
  if (typeof value !== 'string') return '必须是字符串';
  if (value.trim() === '') return '不能为空';
  return null;
}

function validatePetAssetsDir(value) {
  if (typeof value !== 'string') return '必须是字符串';
  if (value === '') return null;
  if (value === '~' || value.startsWith('~/') || value.startsWith('/')) return null;
  return '必须是绝对路径或以 ~ 开头';
}

function validatePetSelected(value) {
  if (typeof value !== 'string') return '必须是字符串';
  if (value === '') return null;
  if (value === '.' || value === '..' || value.length > 64 || /[/\\:\u0000-\u001f]/.test(value)) {
    return '不是合法的宠物 id（最长 64，不能包含 / \\ : 或控制字符）';
  }
  return null;
}

const FIELD_DEFS = [
  {
    key: 'dsh.url',
    section: 'dsh',
    name: 'url',
    label: 'DSH 服务地址',
    kind: 'string',
    hot: false,
    note: 'dsh web 的 http/https 地址，例如 http://127.0.0.1:3080',
    validate: validateDshUrl,
  },
  {
    key: 'dsh.home',
    section: 'dsh',
    name: 'home',
    label: 'DSH 数据目录',
    kind: 'string',
    hot: false,
    note: '默认 ~/.dsh；环境变量 DSH_HOME 优先，支持 ~ 开头',
    validate: validateHome,
  },
  {
    key: 'dsh.retry_max_attempts',
    section: 'dsh',
    name: 'retry_max_attempts',
    label: '连接重试次数',
    kind: 'int',
    readOnly: true,
    hot: false,
    note: '固定为 5 次，不可修改',
    validate: fixedValidator(5),
  },
  {
    key: 'dsh.retry_step_secs',
    section: 'dsh',
    name: 'retry_step_secs',
    label: '重试间隔（秒）',
    kind: 'int',
    readOnly: true,
    hot: false,
    note: '固定为 5 秒，不可修改',
    validate: fixedValidator(5),
  },
  {
    key: 'main_window.width',
    section: 'main_window',
    name: 'width',
    label: '主窗口宽度',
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
    label: '主窗口高度',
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
    label: '主窗口不透明度',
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
    label: '背景模糊',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.blur_radius',
    section: 'main_window',
    name: 'blur_radius',
    label: '模糊程度',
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
    label: '透明页面样式',
    note: '让 DSH 页面背景透明，透出桌面与模糊效果',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.open_on_startup',
    section: 'main_window',
    name: 'open_on_startup',
    label: '启动时打开主窗口',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.idle_destroy_enabled',
    section: 'main_window',
    name: 'idle_destroy_enabled',
    label: '轻量模式',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'main_window.idle_destroy_secs',
    section: 'main_window',
    name: 'idle_destroy_secs',
    label: '轻量模式触发时间（秒）',
    kind: 'int',
    min: 1,
    max: 86400,
    hot: false,
    note: '关闭主窗口后等待多少秒销毁 WebView',
    validate: integerValidator(1, 86400),
  },
  {
    key: 'widget.enabled',
    section: 'widget',
    name: 'enabled',
    label: '悬浮窗',
    kind: 'bool',
    hot: false,
    validate: booleanValidator,
  },
  {
    key: 'widget.layer',
    section: 'widget',
    name: 'layer',
    label: '悬浮窗层级',
    kind: 'enum',
    options: ['top', 'overlay'],
    hot: false,
    validate: value => {
      if (typeof value !== 'string') return '必须是字符串';
      if (!['top', 'overlay'].includes(value)) return '必须是 "top" 或 "overlay"';
      return null;
    },
  },
  {
    key: 'widget.size',
    section: 'widget',
    name: 'size',
    label: '徽章大小',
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
    label: '徽章不透明度',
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
    label: '长按拖动时间（毫秒）',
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
    label: '位置 X',
    kind: 'int',
    min: -1,
    max: 32768,
    hot: true,
    note: '-1 表示首次启动自动对齐右下角',
    validate: integerValidator(-1, 32768),
  },
  {
    key: 'widget.pos_y',
    section: 'widget',
    name: 'pos_y',
    label: '位置 Y',
    kind: 'int',
    min: -1,
    max: 32768,
    hot: true,
    note: '-1 表示首次启动自动对齐右下角',
    validate: integerValidator(-1, 32768),
  },
  {
    key: 'widget.icon_path',
    section: 'widget',
    name: 'icon_path',
    label: '自定义图标',
    kind: 'string',
    hot: true,
    note: '可选 .png / .svg；~ 原样存储、加载时展开；留空使用默认徽章',
    validate: stringValidator,
  },
  {
    key: 'widget.done_toast_secs',
    section: 'widget',
    name: 'done_toast_secs',
    label: '完成提醒停留（秒）',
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
    label: '原生桌宠',
    kind: 'bool',
    hot: false,
    note: '找到 dsh-pet 素材时显示桌宠并替代悬浮徽章；重启后生效',
    validate: booleanValidator,
  },
  {
    key: 'pet.selected',
    section: 'pet',
    name: 'selected',
    label: '显示桌宠',
    kind: 'string',
    hot: false,
    note: '留空显示全部桌宠；选择一只只显示该桌宠，重启后生效',
    validate: validatePetSelected,
  },
  {
    key: 'pet.assets_dir',
    section: 'pet',
    name: 'assets_dir',
    label: '桌宠素材目录',
    kind: 'string',
    hot: false,
    note: '可选：包含 config.jsonc 与 webm/ 的目录（绝对路径或 ~ 开头），留空按 DSH profile 自动查找',
    validate: validatePetAssetsDir,
  },
  {
    key: 'pet.layer',
    section: 'pet',
    name: 'layer',
    label: '桌宠层级',
    kind: 'enum',
    options: ['overlay', 'top'],
    hot: false,
    validate: value => {
      if (typeof value !== 'string') return '必须是字符串';
      if (!['overlay', 'top'].includes(value)) return '必须是 "overlay" 或 "top"';
      return null;
    },
  },
];

// 给浏览器设置页的字段元数据（不含校验函数）。
export function schemaEntries() {
  return FIELD_DEFS.map((field) => {
    const entry = {
      key: field.key,
      section: field.section,
      label: field.label,
      kind: field.kind,
    };
    if (field.min !== undefined) entry.min = field.min;
    if (field.max !== undefined) entry.max = field.max;
    if (field.options !== undefined) entry.options = [...field.options];
    if (field.readOnly === true) entry.readOnly = true;
    entry.hot = field.hot === true;
    if (field.note !== undefined) entry.note = field.note;
    return entry;
  });
}

// 校验完整配置对象（补全默认值后的形态）；返回全部字段错误，一次报全。
export function validateConfig(config) {
  if (!isPlainObject(config)) return [{ field: '', message: 'config 必须是对象' }];
  const errors = [];
  for (const section of SECTION_ORDER) {
    if (!hasOwn(config, section)) {
      errors.push({ field: section, message: '缺少该表' });
      continue;
    }
    const table = config[section];
    if (!isPlainObject(table)) {
      errors.push({ field: section, message: '必须是表对象' });
      continue;
    }
    for (const field of FIELD_DEFS) {
      if (field.section !== section) continue;
      if (!hasOwn(table, field.name)) {
        errors.push({ field: field.key, message: '缺少该字段' });
        continue;
      }
      const message = field.validate(table[field.name]);
      if (message !== null) errors.push({ field: field.key, message });
    }
  }
  return errors;
}

// 从解析后的 TOML 文档提取已知字段并补齐默认值；未知键由调用方保留在原始文档里。
// 这里只检查表结构，不检查取值范围（POST 时允许用户提交合法值修复文件里的旧越界值）。
export function configFromDocument(document) {
  if (!isPlainObject(document)) {
    return { config: null, errors: [{ field: '', message: '配置文件顶层必须是表' }] };
  }
  const config = defaultConfig();
  const errors = [];
  for (const section of SECTION_ORDER) {
    if (!hasOwn(document, section)) continue;
    const table = document[section];
    if (!isPlainObject(table)) {
      errors.push({ field: section, message: '必须是表对象' });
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
export function mergeSubmittedConfig(baseConfig, submitted) {
  if (!isPlainObject(submitted)) {
    return { config: null, errors: [{ field: '', message: 'config 必须是对象' }] };
  }
  const config = {
    dsh: { ...baseConfig.dsh },
    main_window: { ...baseConfig.main_window },
    widget: { ...baseConfig.widget },
    pet: { ...baseConfig.pet },
  };
  const errors = [];
  for (const section of SECTION_ORDER) {
    if (!hasOwn(submitted, section)) continue;
    const table = submitted[section];
    if (!isPlainObject(table)) {
      errors.push({ field: section, message: '必须是表对象' });
      continue;
    }
    for (const field of FIELD_DEFS) {
      if (field.section !== section) continue;
      if (hasOwn(table, field.name)) config[section][field.name] = table[field.name];
    }
  }
  if (errors.length > 0) return { config: null, errors };
  config.dsh.url = normalizeDshUrl(config.dsh.url);
  return { config, errors: validateConfig(config) };
}
