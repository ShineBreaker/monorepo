// 防回归检查：校验 Rust 与插件语言目录对齐、schema 元数据以及源码中遗留的用户可见硬编码。
// 架构依据：.agents/workfile/i18n/architecture.md §7；白名单：scripts/i18n-allowlist.json。
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { basename, dirname, join, relative } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const ALLOWLIST_PATH = join(ROOT, 'scripts', 'i18n-allowlist.json');

function relPath(absolutePath) {
  return relative(ROOT, absolutePath).split('\\').join('/');
}

const RUST_LOCALES = ['zh-CN', 'en'];
const RUST_GROUPS = ['core', 'main_window', 'widget_tray', 'pet_a', 'pet_b'];
const RUST_GROUP_PREFIX = {
  core: null,
  main_window: 'mw.',
  widget_tray: 'wt.',
  pet_a: 'pa.',
  pet_b: 'pb.',
};
const PLUGIN_LOCALES = ['zh-CN', 'en'];
const PLUGIN_DIR = 'plugins/bot-glance-dsh-plugin/lib';
const PLUGIN_KEY_PREFIXES = ['ui.', 'schema.', 'validation.', 'toml.', 'host.', 'advanced.'];
const KEY_PATTERN = /^[a-z0-9_]+(\.[a-z0-9_]+)+$/;
const PLACEHOLDER_NAME = /^[a-z0-9_]+$/;
const HAN = /\p{Script=Han}/u;
const LETTER_OR_NUMBER = /[\p{L}\p{N}]/u;

const ALLOWED_RULES = new Set([
  'rust.han',
  'rust.display',
  'rust.sink',
  'rust.english',
  'js.han',
  'js.english',
  'js.ui',
]);

// ---------------------------------------------------------------------------
// 通用工具

function posToLine(text, index) {
  let line = 1;
  const end = Math.min(index, text.length);
  for (let i = 0; i < end; i++) if (text.charCodeAt(i) === 10) line++;
  return line;
}

function markRange(flags, start, end, value = 1) {
  const from = Math.max(0, start);
  const to = Math.min(flags.length - 1, end);
  for (let i = from; i <= to; i++) {
    if (!flags[i] || flags[i] < value) flags[i] = value;
  }
}

function isPureSymbol(text) {
  return text === '' || !LETTER_OR_NUMBER.test(text);
}

function placeholdersOf(template, label, errors) {
  const found = new Set();
  const re = /\{([^{}]*)\}/g;
  let match;
  while ((match = re.exec(template)) !== null) {
    const name = match[1];
    if (PLACEHOLDER_NAME.test(name)) {
      found.add(name);
    } else if (name.trim() !== '') {
      errors.push(`${label}: 占位符 {${name}} 不符合 [a-z0-9_]+ 命名规范`);
    }
  }
  return found;
}

function sameSet(a, b) {
  if (a.size !== b.size) return false;
  for (const value of a) if (!b.has(value)) return false;
  return true;
}

function setDiff(a, b) {
  return [...a].filter((value) => !b.has(value)).sort();
}

function formatSetDiff(left, right) {
  const onlyLeft = setDiff(left, right);
  const onlyRight = setDiff(right, left);
  return [...onlyLeft.map((key) => `仅左侧有 ${key}`), ...onlyRight.map((key) => `仅右侧有 ${key}`)].join('; ');
}

// ---------------------------------------------------------------------------
// JSON 扁平字典解析（保留重复 key 检测）

function scanJsonString(text, start, label, errors) {
  let i = start + 1;
  while (i < text.length) {
    if (text[i] === '\\') {
      i += 2;
      continue;
    }
    if (text[i] === '"') {
      const raw = text.slice(start, i + 1);
      try {
        return { value: JSON.parse(raw), end: i + 1 };
      } catch (error) {
        errors.push(`${label}:${posToLine(text, start)} JSON 字符串非法：${error.message}`);
        return { value: '', end: i + 1 };
      }
    }
    if (text[i] === '\n') break;
    i++;
  }
  errors.push(`${label}:${posToLine(text, start)} JSON 字符串未闭合`);
  return { value: '', end: text.length };
}

function parseFlatJsonObject(text, label, errors) {
  const entries = [];
  const seen = new Map();
  let i = 0;
  const skipWs = () => {
    while (i < text.length && /\s/.test(text[i])) i++;
  };
  skipWs();
  if (text[i] !== '{') {
    errors.push(`${label}: 顶层必须是 JSON 对象`);
    return { entries, errors };
  }
  const body = text;
  i++;
  skipWs();
  if (body[i] === '}') {
    i++;
    skipWs();
    if (i !== body.length) errors.push(`${label}: JSON 对象后有多余内容`);
    return { entries, errors };
  }
  for (;;) {
    skipWs();
    if (body[i] !== '"') {
      errors.push(`${label}:${posToLine(body, i)} 键必须是 JSON 字符串`);
      break;
    }
    const keyStart = i;
    const keyResult = scanJsonString(body, i, label, errors);
    const key = keyResult.value;
    i = keyResult.end;
    skipWs();
    if (body[i] !== ':') {
      errors.push(`${label}:${posToLine(body, i)} 缺少 ":"`);
      break;
    }
    i++;
    skipWs();
    if (body[i] !== '"') {
      errors.push(
        `${label}:${posToLine(body, i)} 值必须是字符串（扁平对象，禁止嵌套、数组、null 或数字）`,
      );
      break;
    }
    const valueResult = scanJsonString(body, i, label, errors);
    const value = valueResult.value;
    i = valueResult.end;
    if (seen.has(key)) {
      errors.push(
        `${label}:${posToLine(body, keyStart)} 重复 key ${JSON.stringify(key)}（首次在第 ${seen.get(key)} 行）`,
      );
    } else {
      seen.set(key, posToLine(body, keyStart));
      entries.push([key, value]);
    }
    skipWs();
    if (body[i] === ',') {
      i++;
      skipWs();
      if (body[i] === '}') {
        errors.push(`${label}:${posToLine(body, i)} 尾随逗号`);
        break;
      }
      continue;
    }
    if (body[i] === '}') {
      i++;
      break;
    }
    errors.push(`${label}:${posToLine(body, i)} 期待 "," 或 "}"`);
    break;
  }
  skipWs();
  if (i !== body.length && errors.length === 0) errors.push(`${label}: JSON 对象后有多余内容`);
  return { entries, errors };
}

function validateEntries(entries, label, errors, prefixCheck) {
  const map = new Map();
  for (const [key, value] of entries) {
    if (typeof key !== 'string' || !KEY_PATTERN.test(key)) {
      errors.push(`${label}: key ${JSON.stringify(key)} 不符合 ^[a-z0-9_]+(\\.[a-z0-9_]+)+$`);
    }
    if (typeof value !== 'string' || value.trim() === '') {
      errors.push(`${label}: key ${key} 的值为空或纯空白`);
    }
    if (prefixCheck && !prefixCheck(key)) errors.push(`${label}: key ${key} 前缀不属于该分组`);
    if (map.has(key)) errors.push(`${label}: 重复 key ${key}`);
    map.set(key, typeof value === 'string' ? value : '');
  }
  return map;
}

function checkLocaleMaps(localeMaps, groups, { label, errors, prefixCheck }) {
  // localeMaps: { [locale]: { [group]: Map } }
  const locales = Object.keys(localeMaps);
  for (const locale of locales) {
    const seen = new Map();
    for (const group of groups) {
      const map = localeMaps[locale][group];
      if (!map) continue;
      for (const [key, value] of map) {
        if (seen.has(key)) {
          errors.push(`${label}/${locale}: key ${key} 同时出现在 ${seen.get(key)} 与 ${group}`);
        } else {
          seen.set(key, group);
        }
        if (prefixCheck && !prefixCheck(key, group)) {
          errors.push(`${label}/${locale}/${group}: key ${key} 前缀不属于该分组`);
        }
        placeholdersOf(value, `${label}/${locale}/${group} ${key}`, errors);
      }
    }
  }
  const [leftLocale, rightLocale] = locales;
  for (const group of groups) {
    const left = localeMaps[leftLocale]?.[group];
    const right = localeMaps[rightLocale]?.[group];
    if (!left || !right) continue;
    const leftKeys = new Set(left.keys());
    const rightKeys = new Set(right.keys());
    if (!sameSet(leftKeys, rightKeys)) {
      errors.push(
        `${label}/${group}: ${leftLocale} 与 ${rightLocale} key 集合不一致（${formatSetDiff(leftKeys, rightKeys)}）`,
      );
    }
    for (const key of leftKeys) {
      if (!right.has(key)) continue;
      const leftPlaceholders = placeholdersOf(left.get(key), `${label}/${group}`, []);
      const rightPlaceholders = placeholdersOf(right.get(key), `${label}/${group}`, []);
      if (!sameSet(leftPlaceholders, rightPlaceholders)) {
        errors.push(
          `${label}/${group}: key ${key} 的占位符集合不一致（${formatSetDiff(leftPlaceholders, rightPlaceholders)}）`,
        );
      }
    }
  }
  const totalLeft = new Set();
  const totalRight = new Set();
  for (const group of groups) {
    for (const key of localeMaps[leftLocale]?.[group]?.keys() ?? []) totalLeft.add(key);
    for (const key of localeMaps[rightLocale]?.[group]?.keys() ?? []) totalRight.add(key);
  }
  if (!sameSet(totalLeft, totalRight)) {
    errors.push(
      `${label}: 总体双语 key 集合不一致（${formatSetDiff(totalLeft, totalRight)}）`,
    );
  }
}

function rustPrefixCheck(key, group) {
  if (group === 'core') return key.startsWith('core.') || key.startsWith('common.');
  const prefix = RUST_GROUP_PREFIX[group];
  return !prefix || key.startsWith(prefix);
}

function pluginPrefixCheck(key) {
  return PLUGIN_KEY_PREFIXES.some((prefix) => key.startsWith(prefix));
}

function validateRustDictionariesFromText(textByPath, errors) {
  const localeMaps = {};
  for (const locale of RUST_LOCALES) {
    localeMaps[locale] = {};
    for (const group of RUST_GROUPS) {
      const rel = `crates/bot-glance-core/src/i18n/locales/${locale}/${group}.json`;
      const text = textByPath[rel];
      if (typeof text !== 'string') {
        errors.push(`缺少 Rust 语言目录文件：${rel}`);
        localeMaps[locale][group] = new Map();
        continue;
      }
      const parsed = parseFlatJsonObject(text, rel, errors);
      localeMaps[locale][group] = validateEntries(parsed.entries, rel, errors, (key) =>
        rustPrefixCheck(key, group),
      );
    }
  }
  checkLocaleMaps(localeMaps, RUST_GROUPS, {
    label: 'Rust 语言目录',
    errors,
    prefixCheck: rustPrefixCheck,
  });
  return localeMaps;
}

function validatePluginDictionariesFromText(textByPath, errors) {
  const localeMaps = {};
  for (const locale of PLUGIN_LOCALES) {
    const rel = `${PLUGIN_DIR}/i18n/${locale}.json`;
    const text = textByPath[rel];
    if (typeof text !== 'string') {
      errors.push(`缺少插件语言目录文件：${rel}`);
      localeMaps[locale] = { plugin: new Map() };
      continue;
    }
    const parsed = parseFlatJsonObject(text, rel, errors);
    localeMaps[locale] = {
      plugin: validateEntries(parsed.entries, rel, errors, pluginPrefixCheck),
    };
  }
  checkLocaleMaps(localeMaps, ['plugin'], {
    label: '插件语言目录',
    errors,
    prefixCheck: pluginPrefixCheck,
  });
  return localeMaps;
}

function dictionaryKeys(localeMaps) {
  const result = {};
  for (const [locale, groups] of Object.entries(localeMaps)) {
    const keys = new Set();
    for (const map of Object.values(groups)) for (const key of map.keys()) keys.add(key);
    result[locale] = keys;
  }
  return result;
}

// ---------------------------------------------------------------------------
// schema.js 元数据校验

function optionSlug(value) {
  return String(value).toLowerCase().replace(/[^a-z0-9]+/g, '_');
}

const SCHEMA_KEY_PATTERN = /^schema\.[a-z0-9_]+\.[a-z0-9_]+\.(label|note|placeholder|option\.[a-z0-9_]+)$/;

const APPEARANCE_FIELDS = [
  'main_window.opacity',
  'main_window.blur',
  'main_window.blur_radius',
  'main_window.inject_transparent_css',
  'theme.palette',
  'theme.variant',
  'theme.custom_colors',
];
const APPEARANCE_SECTIONS = ['main_window', 'theme'];

function validateSchemaMetadata({ module, pluginKeys, errors }) {
  const entries = module.schemaEntries();
  if (!Array.isArray(entries)) {
    errors.push('schema.js: schemaEntries() 必须返回数组');
    return;
  }
  const zh = pluginKeys['zh-CN'];
  const en = pluginKeys.en;
  const requireKey = (key, where) => {
    if (!zh.has(key) || !en.has(key)) {
      errors.push(`schema 元数据: ${where} 引用的 key ${key} 不存在于插件双语字典`);
    }
  };
  const requireSchemaKey = (key, where) => {
    if (typeof key !== 'string' || !SCHEMA_KEY_PATTERN.test(key)) {
      errors.push(`schema 元数据: ${where} 的 key ${JSON.stringify(key)} 不符合 schema.<section>.<name>.* 规范`);
      return;
    }
    requireKey(key, where);
  };
  const seen = new Set();
  for (const entry of entries) {
    if (!entry || typeof entry.key !== 'string' || !/^[a-z0-9_]+\.[a-z0-9_]+$/.test(entry.key)) {
      errors.push(`schema 元数据: 非法条目 key ${JSON.stringify(entry && entry.key)}`);
      continue;
    }
    seen.add(entry.key);
    const [section, name] = entry.key.split('.');
    if (entry.section !== section) {
      errors.push(`schema 元数据: ${entry.key} 的 section=${JSON.stringify(entry.section)} 与 key 不一致`);
    }
    const labelExpected = `schema.${section}.${name}.label`;
    if (entry.labelKey !== labelExpected) {
      errors.push(`schema 元数据: ${entry.key}.labelKey=${JSON.stringify(entry.labelKey)}，期待 ${labelExpected}`);
    }
    requireSchemaKey(entry.labelKey, `${entry.key}.labelKey`);
    if (entry.noteKey !== undefined) {
      const expected = `schema.${section}.${name}.note`;
      if (entry.noteKey !== expected) {
        errors.push(`schema 元数据: ${entry.key}.noteKey=${JSON.stringify(entry.noteKey)}，期待 ${expected}`);
      }
      requireSchemaKey(entry.noteKey, `${entry.key}.noteKey`);
    }
    if (entry.placeholderKey !== undefined) {
      const expected = `schema.${section}.${name}.placeholder`;
      if (entry.placeholderKey !== expected) {
        errors.push(
          `schema 元数据: ${entry.key}.placeholderKey=${JSON.stringify(entry.placeholderKey)}，期待 ${expected}`,
        );
      }
      requireSchemaKey(entry.placeholderKey, `${entry.key}.placeholderKey`);
    }
    const options = Array.isArray(entry.options) ? entry.options : null;
    if (options) {
      if (!entry.optionKeys || typeof entry.optionKeys !== 'object' || Array.isArray(entry.optionKeys)) {
        errors.push(`schema 元数据: ${entry.key} 有 options 但缺少 optionKeys`);
      } else {
        if (entry.kind !== 'enum') errors.push(`schema 元数据: ${entry.key} 有 options 但 kind 不是 enum`);
        const optionNames = Object.keys(entry.optionKeys);
        if (optionNames.length !== options.length) {
          errors.push(`schema 元数据: ${entry.key}.optionKeys 数量与 options 不一致`);
        }
        for (const option of options) {
          const expected = `schema.${section}.${name}.option.${optionSlug(option)}`;
          const actual = entry.optionKeys[option];
          if (actual !== expected) {
            errors.push(`schema 元数据: ${entry.key} 选项 ${option} 的 key=${JSON.stringify(actual)}，期待 ${expected}`);
          }
          requireSchemaKey(actual, `${entry.key}.optionKeys[${option}]`);
        }
        for (const optionName of optionNames) {
          if (!options.includes(optionName)) {
            errors.push(`schema 元数据: ${entry.key}.optionKeys 含未声明选项 ${optionName}`);
          }
        }
      }
    } else if (entry.optionKeys !== undefined) {
      errors.push(`schema 元数据: ${entry.key} 有 optionKeys 但缺少 options`);
    }
  }
  const expectedFields = new Set(APPEARANCE_FIELDS);
  const missing = APPEARANCE_FIELDS.filter((key) => !seen.has(key));
  const unexpected = [...seen].filter((key) => !expectedFields.has(key)).sort();
  if (missing.length > 0) {
    errors.push(`schema 元数据: 缺少外观字段 ${missing.join(', ')}`);
  }
  if (unexpected.length > 0) {
    errors.push(`schema 元数据: 只允许 7 个外观字段，发现多余字段 ${unexpected.join(', ')}`);
  }
  if (!Array.isArray(module.SECTION_ORDER) || module.SECTION_ORDER.join(',') !== APPEARANCE_SECTIONS.join(',')) {
    errors.push([
      `schema.js: SECTION_ORDER=${JSON.stringify(module.SECTION_ORDER)}，`,
      `期待 ${JSON.stringify(APPEARANCE_SECTIONS)}`,
    ].join(''));
  }
  const defaults = module.DEFAULT_CONFIG || {};
  for (const key of APPEARANCE_FIELDS) {
    const [section, name] = key.split('.');
    if (!defaults[section] || !Object.prototype.hasOwnProperty.call(defaults[section], name)) {
      errors.push(`schema.js: DEFAULT_CONFIG 缺少 ${key} 的默认值`);
    }
  }
}

// ---------------------------------------------------------------------------
// 白名单

function validateAllowlistEntries(allowlist, errors) {
  if (!allowlist || typeof allowlist !== 'object' || Array.isArray(allowlist)) {
    errors.push('白名单: 顶层必须是对象 { entries: [...] }');
    return [];
  }
  const unknownTop = Object.keys(allowlist).filter((key) => key !== 'entries');
  if (unknownTop.length > 0) errors.push(`白名单: 未知顶层字段 ${unknownTop.join(', ')}`);
  if (!Array.isArray(allowlist.entries)) {
    errors.push('白名单: entries 必须是数组');
    return [];
  }
  const allowedFields = new Set(['file', 'item', 'literal', 'rule', 'reason']);
  const entries = [];
  allowlist.entries.forEach((entry, index) => {
    const where = `白名单第 ${index + 1} 条`;
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) {
      errors.push(`${where}: 必须是对象`);
      return;
    }
    for (const key of Object.keys(entry)) {
      if (!allowedFields.has(key)) errors.push(`${where}: 未知字段 ${key}`);
    }
    if (typeof entry.file !== 'string' || entry.file.trim() === '') {
      errors.push(`${where}: 缺少 file`);
    } else {
      if (entry.file.includes('*')) errors.push(`${where}: file 禁止通配：${entry.file}`);
      if (entry.file.includes('::')) errors.push(`${where}: file 不应包含 ::：${entry.file}`);
      if (entry.file.endsWith('/')) errors.push(`${where}: 禁止整目录放行：${entry.file}`);
      if (entry.file.startsWith('/')) errors.push(`${where}: file 必须是仓库相对路径：${entry.file}`);
    }
    const hasItem = typeof entry.item === 'string' && entry.item.trim() !== '';
    const hasLiteral = typeof entry.literal === 'string' && entry.literal.length > 0;
    if (hasItem === hasLiteral) {
      errors.push(`${where}: 必须且只能提供 item 或 literal 之一`);
    }
    if (entry.item !== undefined) {
      if (!hasItem) errors.push(`${where}: item 必须是非空字符串`);
      else if (entry.item.includes('*')) errors.push(`${where}: item 禁止通配：${entry.item}`);
    }
    if (entry.literal !== undefined) {
      if (!hasLiteral) errors.push(`${where}: literal 必须是非空字符串`);
      else if (entry.literal.includes('*')) errors.push(`${where}: literal 禁止通配：${entry.literal}`);
    }
    if (typeof entry.reason !== 'string' || entry.reason.trim() === '') {
      errors.push(`${where}: 缺少 reason`);
    }
    if (entry.rule !== undefined && !ALLOWED_RULES.has(entry.rule)) {
      errors.push(`${where}: 未知 rule ${JSON.stringify(entry.rule)}（可用：${[...ALLOWED_RULES].join(', ')}）`);
    }
    entries.push({
      file: entry.file,
      item: hasItem ? entry.item : undefined,
      literal: hasLiteral ? entry.literal : undefined,
      rule: entry.rule,
      reason: typeof entry.reason === 'string' ? entry.reason : '',
      index: index + 1,
    });
  });
  return entries;
}

function buildAllowlistIndex(entries) {
  const byFile = new Map();
  for (const entry of entries) {
    if (!byFile.has(entry.file)) byFile.set(entry.file, []);
    byFile.get(entry.file).push(entry);
  }
  return { byFile };
}

function isAllowed(allowlistIndex, file, tokenIndex, decoded, rule, namedRangeIndex) {
  const entries = allowlistIndex.byFile.get(file);
  if (!entries) return false;
  for (const entry of entries) {
    if (entry.rule && entry.rule !== rule) continue;
    if (entry.literal !== undefined) {
      if (entry.literal === decoded) return true;
    }
    if (entry.item !== undefined) {
      const ranges = namedRangeIndex.get(file)?.get(entry.item);
      if (ranges && ranges.some((range) => tokenIndex >= range.start && tokenIndex <= range.end)) {
        return true;
      }
    }
  }
  return false;
}

function buildNamedRangeIndex(namedRangesByFile) {
  // namedRangesByFile: Map<file, Array<{start,end,name}>>
  const index = new Map();
  for (const [file, ranges] of namedRangesByFile) {
    const map = new Map();
    for (const range of ranges) {
      if (!map.has(range.name)) map.set(range.name, []);
      map.get(range.name).push(range);
    }
    index.set(file, map);
  }
  return index;
}

// ---------------------------------------------------------------------------
// Rust 词法与结构分析

function decodeRustEscapes(raw) {
  let out = '';
  for (let i = 0; i < raw.length; i++) {
    const c = raw[i];
    if (c !== '\\') {
      out += c;
      continue;
    }
    i++;
    const e = raw[i];
    if (e === undefined) break;
    if (e === 'n') out += '\n';
    else if (e === 'r') out += '\r';
    else if (e === 't') out += '\t';
    else if (e === '0') out += '\0';
    else if (e === '\\') out += '\\';
    else if (e === '"') out += '"';
    else if (e === "'") out += "'";
    else if (e === '\n') {
      // 行延续
    } else if (e === '\r') {
      if (raw[i + 1] === '\n') i++;
    } else if (e === 'x' && /^[0-9a-fA-F]{2}$/.test(raw.slice(i + 1, i + 3))) {
      out += String.fromCharCode(parseInt(raw.slice(i + 1, i + 3), 16));
      i += 2;
    } else if (e === 'u' && raw[i + 1] === '{') {
      const close = raw.indexOf('}', i + 2);
      if (close !== -1) {
        const codePoint = parseInt(raw.slice(i + 2, close).replace(/_/g, ''), 16);
        if (Number.isFinite(codePoint)) out += String.fromCodePoint(codePoint);
        i = close;
      }
    } else {
      out += e;
    }
  }
  return out;
}

function readRustNormalString(src, quoteStart) {
  let i = quoteStart + 1;
  let raw = '';
  while (i < src.length) {
    const c = src[i];
    if (c === '\\') {
      raw += c;
      i++;
      if (i < src.length) {
        raw += src[i];
        i++;
      }
      continue;
    }
    if (c === '"') {
      return { raw, decoded: decodeRustEscapes(raw), end: i + 1 };
    }
    raw += c;
    i++;
  }
  return { raw, decoded: decodeRustEscapes(raw), end: i };
}

function tryReadRustChar(src, start) {
  let i = start + 1;
  if (src[i] === '\\') {
    i++;
    if (src[i] === 'u' && src[i + 1] === '{') {
      const close = src.indexOf('}', i + 2);
      if (close === -1) return null;
      i = close + 1;
    } else if (src[i] === 'x') {
      i += 3;
    } else {
      i += 1;
    }
    if (src[i] !== "'") return null;
    return { decoded: decodeRustEscapes(src.slice(start + 1, i)), end: i + 1 };
  }
  const cp = src.codePointAt(i);
  if (cp === undefined || src[i] === "'" || src[i] === '\n') return null;
  const len = cp > 0xffff ? 2 : 1;
  i += len;
  if (src[i] !== "'") return null;
  return { decoded: src.slice(start + 1, i), end: i + 1 };
}

function tokenizeRust(src) {
  const tokens = [];
  let i = 0;
  const n = src.length;
  const push = (type, value, start, end, extra = {}) => {
    tokens.push({ type, value, start, end, ...extra });
  };
  const multi = ['..=', '::', '->', '=>', '==', '!=', '<=', '>=', '&&', '||', '+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<', '..'];
  while (i < n) {
    const c = src[i];
    if (c === ' ' || c === '\t' || c === '\n' || c === '\r' || c === '\f' || c === '\v') {
      i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '/') {
      while (i < n && src[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '*') {
      let depth = 1;
      i += 2;
      while (i < n && depth > 0) {
        if (src[i] === '/' && src[i + 1] === '*') {
          depth++;
          i += 2;
        } else if (src[i] === '*' && src[i + 1] === '/') {
          depth--;
          i += 2;
        } else {
          i++;
        }
      }
      continue;
    }
    if (c === 'r' || c === 'b' || c === 'c') {
      const head = src.slice(i, i + 80);
      const match = /^(br|cr|r|b|c)(#*)"/.exec(head);
      if (match) {
        const prefix = match[1];
        const isRaw = prefix === 'r' || prefix === 'br' || prefix === 'cr';
        if (isRaw) {
          const hashes = match[2];
          const quotePos = i + prefix.length + hashes.length;
          const closing = '"' + hashes;
          const rel = src.slice(quotePos + 1).indexOf(closing);
          if (rel !== -1) {
            const content = src.slice(quotePos + 1, quotePos + 1 + rel);
            const end = quotePos + 1 + rel + closing.length;
            push('string', content, i, end, { decoded: content, raw: true });
            i = end;
            continue;
          }
        } else if (prefix === 'b' || prefix === 'c') {
          const result = readRustNormalString(src, i + 1);
          push('string', result.raw, i, result.end, { decoded: result.decoded });
          i = result.end;
          continue;
        }
      }
    }
    if (c === '"') {
      const result = readRustNormalString(src, i);
      push('string', result.raw, i, result.end, { decoded: result.decoded });
      i = result.end;
      continue;
    }
    if (c === "'") {
      const charResult = tryReadRustChar(src, i);
      if (charResult) {
        push('char', charResult.decoded, i, charResult.end, { decoded: charResult.decoded });
        i = charResult.end;
      } else {
        let j = i + 1;
        while (j < n && /[A-Za-z0-9_]/.test(src[j])) j++;
        push('lifetime', src.slice(i, j), i, j);
        i = j;
      }
      continue;
    }
    if (/[A-Za-z_]/.test(c)) {
      let j = i + 1;
      while (j < n && /[A-Za-z0-9_]/.test(src[j])) j++;
      push('ident', src.slice(i, j), i, j);
      i = j;
      continue;
    }
    if (/[0-9]/.test(c)) {
      let j = i + 1;
      while (j < n && /[0-9A-Za-z_]/.test(src[j])) j++;
      if (src[j] === '.' && /[0-9]/.test(src[j + 1] ?? '')) {
        j++;
        while (j < n && /[0-9A-Za-z_]/.test(src[j])) j++;
      }
      push('number', src.slice(i, j), i, j);
      i = j;
      continue;
    }
    let matched = null;
    for (const token of multi) {
      if (src.startsWith(token, i)) {
        matched = token;
        break;
      }
    }
    const value = matched ?? c;
    push('punct', value, i, i + value.length);
    i += value.length;
  }
  return tokens;
}

function buildMatchOf(tokens) {
  const pairs = { '(': ')', '[': ']', '{': '}' };
  const matchOf = new Array(tokens.length).fill(-1);
  const stack = [];
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (token.type !== 'punct') continue;
    if (token.value === '(' || token.value === '[' || token.value === '{') {
      stack.push(i);
    } else if (token.value === ')' || token.value === ']' || token.value === '}') {
      let pos = stack.length - 1;
      while (pos >= 0 && pairs[tokens[stack[pos]].value] !== token.value) pos--;
      if (pos >= 0) {
        const open = stack[pos];
        stack.splice(pos);
        matchOf[open] = i;
        matchOf[i] = open;
      }
    }
  }
  return matchOf;
}

function splitArgs(tokens, matchOf, openIdx, closeIdx) {
  const args = [];
  let start = openIdx + 1;
  let k = openIdx + 1;
  while (k < closeIdx) {
    const token = tokens[k];
    if (token.type === 'punct' && (token.value === '(' || token.value === '[' || token.value === '{')) {
      const close = matchOf[k];
      k = close === -1 ? k + 1 : close + 1;
      continue;
    }
    if (token.type === 'punct' && token.value === ',') {
      if (k > start) args.push({ start, end: k });
      start = k + 1;
    }
    k++;
  }
  if (closeIdx > start) args.push({ start, end: closeIdx });
  return args;
}

function gatedItemEnd(tokens, matchOf, start) {
  let k = start;
  while (k < tokens.length) {
    const t = tokens[k];
    if (t.type === 'punct' && t.value === '#') {
      let j = k + 1;
      if (tokens[j]?.value === '!') j++;
      if (tokens[j]?.type === 'punct' && tokens[j].value === '[') {
        const c = matchOf[j];
        if (c >= 0) {
          k = c + 1;
          continue;
        }
      }
    }
    if (t.type === 'punct' && (t.value === '(' || t.value === '[' || t.value === '{')) {
      const c = matchOf[k];
      if (c < 0) return tokens.length - 1;
      if (t.value === '{') return c;
      k = c + 1;
      continue;
    }
    if (
      t.type === 'punct' &&
      (t.value === ';' || t.value === ',' || t.value === ')' || t.value === ']' || t.value === '}')
    ) {
      return k;
    }
    k++;
  }
  return tokens.length - 1;
}

function collectRustTestAndAttrRanges(tokens, matchOf, src) {
  const attrRanges = [];
  const testRanges = [];
  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i];
    if (t.type !== 'punct' || t.value !== '#') continue;
    let j = i + 1;
    if (tokens[j] && tokens[j].value === '!') j++;
    if (!tokens[j] || tokens[j].type !== 'punct' || tokens[j].value !== '[') continue;
    const close = matchOf[j];
    if (close < 0) continue;
    attrRanges.push({ start: i, end: close });
    let gated = false;
    for (let k = j + 1; k < close; k++) {
      if (tokens[k].type === 'ident' && tokens[k].value === 'cfg' && tokens[k + 1]?.value === '(') {
        const open = k + 1;
        const cfgClose = matchOf[open];
        if (cfgClose > 0 && cfgClose <= close) {
          for (let p = open + 1; p < cfgClose; p++) {
            if (tokens[p].type === 'ident' && tokens[p].value === 'test') {
              gated = true;
              break;
            }
          }
        }
      }
      if (gated) break;
    }
    if (gated) {
      const endTok = gatedItemEnd(tokens, matchOf, close + 1);
      testRanges.push({ start: i, end: endTok });
      i = endTok;
    }
  }
  return { attrRanges, testRanges };
}

function collectRustMacroRanges(tokens, matchOf) {
  const ranges = [];
  for (let i = 1; i < tokens.length - 1; i++) {
    if (tokens[i].type !== 'punct' || tokens[i].value !== '!') continue;
    if (tokens[i - 1].type !== 'ident') continue;
    const next = tokens[i + 1];
    if (!next || next.type !== 'punct' || !['(', '[', '{'].includes(next.value)) continue;
    const close = matchOf[i + 1];
    if (close < 0) continue;
    const parts = [tokens[i - 1].value];
    let p = i - 1;
    while (p >= 2 && tokens[p - 1].value === '::' && tokens[p - 2].type === 'ident') {
      parts.unshift(tokens[p - 2].value);
      p -= 2;
    }
    const path = parts.join('::');
    const name = parts[parts.length - 1];
    const isLog = /^log::(trace|debug|info|warn|error)$/.test(path);
    const isDiagnostic =
      ['panic', 'println', 'eprintln', 'cfg', 'cfg_attr', 'unreachable', 'unimplemented', 'todo'].includes(name) ||
      /^(debug_)?assert(_eq|_ne)?$/.test(name);
    if (isLog || isDiagnostic) ranges.push({ start: i + 1, end: close });
  }
  return ranges;
}

function collectRustDotCallRanges(tokens, matchOf) {
  const ranges = [];
  for (let i = 0; i < tokens.length - 2; i++) {
    if (tokens[i].type !== 'punct' || tokens[i].value !== '.') continue;
    const name = tokens[i + 1];
    if (!name || name.type !== 'ident') continue;
    if (name.value !== 'expect' && name.value !== 'unwrap_or_else') continue;
    if (tokens[i + 2]?.type !== 'punct' || tokens[i + 2].value !== '(') continue;
    const close = matchOf[i + 2];
    if (close < 0) continue;
    ranges.push({ start: i + 2, end: close });
  }
  return ranges;
}

function rustCalleeAt(tokens, openIdx) {
  let p = openIdx - 1;
  if (p < 0 || tokens[p].type !== 'ident') return null;
  const segments = [tokens[p].value];
  let firstTok = p;
  let cursor = p - 1;
  while (cursor >= 1) {
    const sep = tokens[cursor];
    if (sep.type === 'punct' && (sep.value === '::' || sep.value === '.')) {
      const prev = tokens[cursor - 1];
      if (prev && prev.type === 'ident') {
        segments.unshift(prev.value);
        firstTok = cursor - 1;
        cursor -= 2;
        continue;
      }
    }
    break;
  }
  return { segments, firstTok, lastName: segments[segments.length - 1] };
}

const RUST_T_ARG_INDEX = { t: 0, t_args: 0, t_in: 1, t_args_in: 1 };
const RUST_SIMPLE_SINKS = new Map([
  ['set_label', [0]],
  ['set_title', [0]],
  ['set_tooltip_text', [0]],
  ['set_placeholder_text', [0]],
  ['set_accessible_name', [0]],
  ['set_accessible_description', [0]],
  ['show_failed', [0]],
  ['page_failed', [0]],
  ['show_summary', [0]],
  ['show_error', [0]],
  ['set_status', [0]],
  ['failed', [0]],
  ['on_prompt_failed', [0]],
  ['announce_widget_hint', [0]],
  ['show_hint', [0, 1]],
  ['label_pairs', [0]],
]);

const RUST_BUILDER_TEXT_SINKS = new Map([
  ['title', [0]],
  ['label', [0]],
  ['tooltip_text', [0]],
  ['placeholder_text', [0]],
  ['accessible_name', [0]],
  ['accessible_description', [0]],
  ['message', [0]],
  ['detail', [0]],
  ['secondary_text', [0]],
]);

function collectRustBuilderTextCalls(tokens, matchOf) {
  const calls = [];
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (token.type !== 'ident' || token.value !== 'builder') continue;
    if (tokens[i - 1]?.type === 'ident' && tokens[i - 1].value === 'fn') continue;
    if (tokens[i + 1]?.type !== 'punct' || tokens[i + 1].value !== '(') continue;
    const builderClose = matchOf[i + 1];
    if (builderClose < 0) continue;
    let cursor = builderClose + 1;
    while (
      tokens[cursor]?.type === 'punct' &&
      tokens[cursor].value === '.' &&
      tokens[cursor + 1]?.type === 'ident' &&
      tokens[cursor + 2]?.type === 'punct' &&
      tokens[cursor + 2].value === '('
    ) {
      const name = tokens[cursor + 1].value;
      const openIdx = cursor + 2;
      const closeIdx = matchOf[openIdx];
      if (closeIdx < 0) break;
      if (RUST_BUILDER_TEXT_SINKS.has(name)) {
        calls.push({ name, args: splitArgs(tokens, matchOf, openIdx, closeIdx) });
      }
      cursor = closeIdx + 1;
    }
  }
  return calls;
}

function collectRustBindingInitializers(tokens, matchOf, testSkip) {
  const bindings = new Map();
  const record = (name, kind, declStart, declEnd, start, end) => {
    if (!bindings.has(name)) bindings.set(name, []);
    bindings.get(name).push({ kind, declStart, declEnd, start, end });
  };
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (testSkip[i]) continue;
    if (
      token.type !== 'ident' ||
      !['let', 'const', 'static'].includes(token.value)
    ) {
      continue;
    }
    let nameIdx = i + 1;
    if (
      tokens[nameIdx]?.type === 'ident' &&
      ['mut', 'ref'].includes(tokens[nameIdx].value)
    ) {
      nameIdx++;
    }
    if (
      token.value === 'const' &&
      tokens[nameIdx]?.type === 'ident' &&
      ['fn', 'unsafe', 'extern'].includes(tokens[nameIdx].value)
    ) {
      continue;
    }
    const nameToken = tokens[nameIdx];
    if (!nameToken || nameToken.type !== 'ident' || nameToken.value === '_') continue;
    const previous = tokens[i - 1];
    if (
      previous?.type === 'ident' &&
      ['if', 'while'].includes(previous.value)
    ) {
      continue;
    }
    if (previous?.type === 'punct' && ['&&', '||'].includes(previous.value)) {
      continue;
    }
    const afterName = tokens[nameIdx + 1];
    if (
      !afterName ||
      afterName.type !== 'punct' ||
      (afterName.value !== '=' && afterName.value !== ':')
    ) {
      continue;
    }
    let equalsIdx = -1;
    let k = nameIdx + 1;
    while (k < tokens.length) {
      const tk = tokens[k];
      if (tk.type === 'punct' && (tk.value === '(' || tk.value === '[' || tk.value === '{')) {
        const close = matchOf[k];
        if (close < 0) {
          k = tokens.length;
          break;
        }
        k = close + 1;
        continue;
      }
      if (tk.type === 'punct' && tk.value === ';') break;
      if (tk.type === 'punct' && tk.value === '=') {
        equalsIdx = k;
        break;
      }
      k++;
    }
    if (equalsIdx < 0) continue;
    let end = equalsIdx + 1;
    while (end < tokens.length) {
      const tk = tokens[end];
      if (tk.type === 'punct' && (tk.value === '(' || tk.value === '[' || tk.value === '{')) {
        const close = matchOf[end];
        if (close < 0) {
          end = tokens.length;
          break;
        }
        end = close + 1;
        continue;
      }
      if (tk.type === 'punct' && tk.value === ';') break;
      end++;
    }
    if (end > equalsIdx + 1) {
      record(nameToken.value, token.value, i, end, equalsIdx + 1, end);
    }
  }
  return bindings;
}

function collectRustScopes(tokens, matchOf, testSkip) {
  const named = [];
  const displayRanges = [];

  function skipAttribute(i, endTok) {
    let j = i + 1;
    if (tokens[j]?.value === '!') j++;
    if (tokens[j]?.type === 'punct' && tokens[j].value === '[') {
      const close = matchOf[j];
      if (close >= 0 && close < endTok) return close + 1;
    }
    return i + 1;
  }

  function itemEndAfter(from, endTok) {
    let k = from;
    while (k < endTok) {
      const t = tokens[k];
      if (t.type === 'punct') {
        if (t.value === '(' || t.value === '[') {
          const c = matchOf[k];
          k = c < 0 ? k + 1 : c + 1;
          continue;
        }
        if (t.value === '{') {
          const c = matchOf[k];
          return c < 0 ? endTok - 1 : c;
        }
        if (t.value === ';') return k;
      }
      k++;
    }
    return endTok - 1;
  }

  function scanScope(startTok, endTok, ctx) {
    let i = startTok;
    while (i < endTok) {
      if (testSkip[i]) {
        i++;
        continue;
      }
      const t = tokens[i];
      if (t.type === 'punct' && t.value === '#') {
        i = skipAttribute(i, endTok);
        continue;
      }
      if (t.type !== 'ident') {
        i++;
        continue;
      }
      if (t.value === 'pub') {
        if (tokens[i + 1]?.value === '(') {
          const c = matchOf[i + 1];
          i = c < 0 ? i + 1 : c + 1;
        } else {
          i++;
        }
        continue;
      }
      if (['unsafe', 'async', 'default', 'auto'].includes(t.value)) {
        i++;
        continue;
      }
      if (t.value === 'extern') {
        let k = i + 1;
        if (tokens[k]?.type === 'string') k++;
        if (tokens[k]?.type === 'punct' && tokens[k].value === '{') {
          const c = matchOf[k];
          i = c < 0 ? endTok : c + 1;
          continue;
        }
        if (tokens[k]?.type === 'ident' && tokens[k].value === 'crate') {
          i = itemEndAfter(i, endTok) + 1;
          continue;
        }
        i++;
        continue;
      }
      if (t.value === 'const') {
        let k = i + 1;
        while (k < endTok) {
          const tk = tokens[k];
          if (tk.type === 'ident' && ['unsafe', 'async'].includes(tk.value)) {
            k++;
            continue;
          }
          if (tk.type === 'ident' && tk.value === 'extern') {
            k++;
            if (tokens[k]?.type === 'string') k++;
            continue;
          }
          break;
        }
        if (tokens[k]?.type === 'ident' && tokens[k].value === 'fn') {
          i++;
          continue;
        }
        const end = itemEndAfter(i + 1, endTok);
        if (tokens[i + 1]?.type === 'ident') named.push({ start: i, end, name: tokens[i + 1].value });
        i = end + 1;
        continue;
      }
      if (['static', 'type', 'use', 'mut'].includes(t.value)) {
        const end = itemEndAfter(i + 1, endTok);
        if (t.value === 'static' && tokens[i + 1]?.type === 'ident' && tokens[i + 2]?.value === ':') {
          named.push({ start: i, end, name: tokens[i + 1].value });
        }
        i = end + 1;
        continue;
      }
      if (t.value === 'fn') {
        const nameToken = tokens[i + 1];
        if (!nameToken || nameToken.type !== 'ident') {
          i++;
          continue;
        }
        const fnName = nameToken.value;
        let k = i + 2;
        let end = endTok - 1;
        while (k < endTok) {
          const tk = tokens[k];
          if (tk.type === 'punct') {
            if (tk.value === '(' || tk.value === '[') {
              const c = matchOf[k];
              k = c < 0 ? k + 1 : c + 1;
              continue;
            }
            if (tk.value === '{') {
              const c = matchOf[k];
              end = c < 0 ? endTok - 1 : c;
              break;
            }
            if (tk.value === ';') {
              end = k;
              break;
            }
          }
          k++;
        }
        const name = ctx.implType ? `${ctx.implType}::${fnName}` : fnName;
        named.push({ start: i, end, name });
        i = end + 1;
        continue;
      }
      if (t.value === 'mod') {
        const name = tokens[i + 1]?.type === 'ident' ? tokens[i + 1].value : null;
        let k = i + 2;
        let advanced = false;
        while (k < endTok) {
          const tk = tokens[k];
          if (tk.type === 'punct' && tk.value === ';') {
            if (name) named.push({ start: i, end: k, name });
            i = k + 1;
            advanced = true;
            break;
          }
          if (tk.type === 'punct' && tk.value === '{') {
            const c = matchOf[k];
            if (name) named.push({ start: i, end: c < 0 ? endTok - 1 : c, name });
            if (c < 0) {
              i = endTok;
              advanced = true;
              break;
            }
            scanScope(k + 1, c, { implType: null });
            i = c + 1;
            advanced = true;
            break;
          }
          k++;
        }
        if (!advanced) i = endTok;
        continue;
      }
      if (t.value === 'struct' || t.value === 'enum' || t.value === 'union' || t.value === 'trait') {
        const name = tokens[i + 1]?.type === 'ident' ? tokens[i + 1].value : null;
        const end = itemEndAfter(i + 1, endTok);
        if (name) named.push({ start: i, end, name });
        i = end + 1;
        continue;
      }
      if (t.value === 'impl') {
        let k = i + 1;
        let angle = 0;
        let headerEnd = -1;
        let bodyStart = -1;
        let close = -1;
        while (k < endTok) {
          const tk = tokens[k];
          if (tk.type === 'punct') {
            if (tk.value === '<') {
              angle++;
              k++;
              continue;
            }
            if (tk.value === '>') {
              if (angle > 0) angle--;
              k++;
              continue;
            }
            if (tk.value === '(' || tk.value === '[') {
              const c = matchOf[k];
              k = c < 0 ? k + 1 : c + 1;
              continue;
            }
            if (tk.value === '{' && angle === 0) {
              headerEnd = k;
              bodyStart = k;
              close = matchOf[k];
              break;
            }
            if (tk.value === ';' && angle === 0) {
              headerEnd = k;
              break;
            }
          }
          k++;
        }
        let traitName = null;
        let typeName = null;
        let forPos = -1;
        let angle2 = 0;
        for (let p = i + 1; p < headerEnd; p++) {
          const tk = tokens[p];
          if (tk.type === 'punct') {
            if (tk.value === '<') angle2++;
            else if (tk.value === '>') {
              if (angle2 > 0) angle2--;
            }
            continue;
          }
          if (angle2 === 0 && tk.type === 'ident' && tk.value === 'for') {
            let back = p - 1;
            while (back > i && tokens[back].type === 'punct' && tokens[back].value === '>') {
              let depth = 0;
              let q = back;
              for (; q > i; q--) {
                if (tokens[q].value === '>') depth++;
                else if (tokens[q].value === '<') {
                  depth--;
                  if (depth === 0) break;
                }
              }
              back = q - 1;
            }
            if (tokens[back]?.type === 'ident') {
              traitName = tokens[back].value;
              forPos = p;
              break;
            }
          }
        }
        if (forPos !== -1) {
          let p = forPos + 1;
          while (p < headerEnd && tokens[p].type !== 'ident') p++;
          if (p < headerEnd) typeName = tokens[p].value;
        } else {
          let p = i + 1;
          let ad = 0;
          while (p < headerEnd) {
            const tk = tokens[p];
            if (tk.type === 'punct' && tk.value === '<') {
              ad++;
              p++;
              continue;
            }
            if (tk.type === 'punct' && tk.value === '>') {
              if (ad > 0) ad--;
              p++;
              continue;
            }
            if (tk.type === 'punct' && tk.value === '(') {
              const c = matchOf[p];
              p = c < 0 ? p + 1 : c + 1;
              continue;
            }
            if (tk.type === 'ident' && ad === 0) {
              typeName = tk.value;
              break;
            }
            p++;
          }
        }
        const implName = traitName ? `impl ${traitName} for ${typeName}` : `impl ${typeName}`;
        const implEnd = close >= 0 ? close : headerEnd >= 0 ? headerEnd : endTok - 1;
        named.push({ start: i, end: implEnd, name: implName });
        if (traitName === 'Display' && close >= 0) {
          displayRanges.push({ start: bodyStart, end: close });
        }
        if (close >= 0) {
          scanScope(bodyStart + 1, close, { implType: typeName });
          i = close + 1;
        } else {
          i = implEnd + 1;
        }
        continue;
      }
      if (t.value === 'macro_rules') {
        let k = i + 1;
        if (tokens[k]?.type === 'punct' && tokens[k].value === '!') k++;
        if (tokens[k]?.type === 'ident') k++;
        if (tokens[k]?.type === 'punct' && tokens[k].value === '{') {
          const c = matchOf[k];
          i = c < 0 ? endTok : c + 1;
        } else {
          i = k;
        }
        continue;
      }
      i++;
    }
  }

  scanScope(0, tokens.length, { implType: null });
  return { named, displayRanges };
}

function analyzeRust(src) {
  const tokens = tokenizeRust(src);
  const matchOf = buildMatchOf(tokens);
  const { attrRanges, testRanges } = collectRustTestAndAttrRanges(tokens, matchOf, src);
  const skipUi = new Uint8Array(tokens.length);
  const testSkip = new Uint8Array(tokens.length);
  const inDisplay = new Uint8Array(tokens.length);
  const inErrReturn = new Uint8Array(tokens.length);
  const sinkName = new Array(tokens.length).fill(null);
  const namedRanges = [];
  const tCalls = [];

  for (const range of testRanges) {
    markRange(testSkip, range.start, range.end);
    markRange(skipUi, range.start, range.end);
  }
  for (const range of attrRanges) markRange(skipUi, range.start, range.end);
  for (const range of collectRustMacroRanges(tokens, matchOf)) markRange(skipUi, range.start, range.end);
  for (const range of collectRustDotCallRanges(tokens, matchOf)) markRange(skipUi, range.start, range.end);

  const errRanges = [];
  for (let openIdx = 0; openIdx < tokens.length; openIdx++) {
    const token = tokens[openIdx];
    if (token.type !== 'punct' || token.value !== '(') continue;
    const info = rustCalleeAt(tokens, openIdx);
    if (!info) continue;
    const closeIdx = matchOf[openIdx];
    if (closeIdx < 0) continue;
    const args = splitArgs(tokens, matchOf, openIdx, closeIdx);
    const { segments, firstTok, lastName } = info;
    const previous = segments.length >= 2 ? segments[segments.length - 2] : null;
    const isDefinition = tokens[firstTok - 1]?.value === 'fn';

    if (
      !isDefinition &&
      Object.hasOwn(RUST_T_ARG_INDEX, lastName) &&
      (segments.length === 1 || previous === 'i18n')
    ) {
      const kind = lastName;
      tCalls.push({
        kind,
        openIdx,
        closeIdx,
        args,
        keyArgIndex: RUST_T_ARG_INDEX[kind],
        firstTok,
      });
      markRange(skipUi, openIdx, closeIdx);
      continue;
    }
    if (!isDefinition && segments.length >= 2 && previous === 'LocalizedMessage' && lastName === 'new') {
      tCalls.push({
        kind: 'localized_new',
        openIdx,
        closeIdx,
        args,
        keyArgIndex: 0,
        firstTok,
      });
      if (args[0]) markRange(skipUi, args[0].start, args[0].end - 1);
      continue;
    }
    if (segments.length >= 2 && (lastName === 'log' || lastName === 'report')) {
      namedRanges.push({ start: openIdx, end: closeIdx, name: lastName });
    }
    if (!isDefinition && segments.length === 1 && lastName === 'warn_once') {
      namedRanges.push({ start: openIdx, end: closeIdx, name: 'warn_once' });
    }

    if (segments.length === 1 && lastName === 'Err' && !isDefinition) {
      errRanges.push({ start: openIdx + 1, end: closeIdx });
    }

    let sinkArgIndexes = [];
    let menuAppend = false;
    if (!isDefinition && lastName === 'text' && args.length >= 2 && args[0]) {
      // LocalizedMessage::text(占位符名, 值)：第 1 参数是占位符名，不是展示文案
      markRange(skipUi, args[0].start, args[0].end - 1);
    }
    if (!isDefinition && lastName === 'message' && args.length >= 2 && args[0]) {
      // LocalizedMessage::message(占位符名, 嵌套消息)：第 1 参数是占位符名
      markRange(skipUi, args[0].start, args[0].end - 1);
    }
    if (previous === 'Button' && lastName === 'with_label') sinkArgIndexes = [0];
    else if (previous === 'Label' && lastName === 'new') sinkArgIndexes = [0];
    else if (previous === 'MenuLeaf' && lastName === 'action') sinkArgIndexes = [0];
    else if (previous === 'Error' && lastName === 'new' && segments.includes('glib')) sinkArgIndexes = [1];
    else if (
      lastName === 'append' &&
      !isDefinition &&
      (segments.includes('Menu') || (segments.length >= 2 && /menu/i.test(previous ?? '')))
    ) {
      sinkArgIndexes = [0];
      menuAppend = true;
    } else if (!isDefinition && RUST_SIMPLE_SINKS.has(lastName)) {
      sinkArgIndexes = RUST_SIMPLE_SINKS.get(lastName);
    } else if (!isDefinition && lastName === 'message' && args.length === 1) {
      sinkArgIndexes = [0];
    } else if (!isDefinition && lastName === 'detail' && args.length === 1) {
      sinkArgIndexes = [0];
    }

    for (const argIndex of sinkArgIndexes) {
      const arg = args[argIndex];
      if (!arg) continue;
      for (let k = arg.start; k < arg.end; k++) sinkName[k] = lastName;
    }
    if (menuAppend && args[1]) {
      // 第 1 参数是 GAction id / 协议字符串，整段豁免
      markRange(skipUi, args[1].start, args[1].end - 1);
    }
  }

  // GTK builder 链上的文本属性（.title/.label/.message/.detail 等）同样是 UI sink。
  for (const call of collectRustBuilderTextCalls(tokens, matchOf)) {
    const argIndexes = RUST_BUILDER_TEXT_SINKS.get(call.name) ?? [];
    for (const argIndex of argIndexes) {
      const arg = call.args[argIndex];
      if (!arg) continue;
      for (let k = arg.start; k < arg.end; k++) sinkName[k] = call.name;
    }
  }
  const { named, displayRanges } = collectRustScopes(tokens, matchOf, testSkip);
  for (const range of named) namedRanges.push(range);
  for (const range of displayRanges) markRange(inDisplay, range.start, range.end);

  // 把传给 sink 的局部变量/常量名回溯到初始化右值，防止单英文词绕过 sink 直接传参。
  const bindings = collectRustBindingInitializers(tokens, matchOf, testSkip);
  if (bindings.size > 0) {
    const smallestScope = (index) => {
      let best = null;
      for (const range of named) {
        if (index < range.start || index > range.end) continue;
        if (!best || range.end - range.start < best.end - best.start) best = range;
      }
      return best;
    };
    for (let i = 0; i < tokens.length; i++) {
      if (!sinkName[i] || testSkip[i] || tokens[i].type !== 'ident') continue;
      const ranges = bindings.get(tokens[i].value);
      if (!ranges) continue;
      const previous = tokens[i - 1];
      if (previous && (previous.value === '::' || previous.value === '.')) continue;
      const callScope = smallestScope(i);
      for (const binding of ranges) {
        if (binding.kind === 'let') {
          if (!callScope) continue;
          if (binding.declStart < callScope.start || binding.declEnd > callScope.end) continue;
        }
        for (let k = binding.start; k < binding.end; k++) {
          if (!sinkName[k]) sinkName[k] = tokens[i].value;
        }
      }
    }
  }

  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (token.type !== 'ident' || token.value !== 'return') continue;
    let k = i + 1;
    let end = i;
    while (k < tokens.length) {
      const tk = tokens[k];
      if (tk.type === 'punct' && (tk.value === '(' || tk.value === '[' || tk.value === '{')) {
        const c = matchOf[k];
        if (c < 0) break;
        k = c + 1;
        continue;
      }
      if (tk.type === 'punct' && tk.value === ';') {
        end = k;
        break;
      }
      if (tk.type === 'punct' && (tk.value === '}' || tk.value === ')' || tk.value === ']' || tk.value === ',')) {
        end = k - 1;
        break;
      }
      k++;
    }
    errRanges.push({ start: i + 1, end });
  }
  for (const range of errRanges) markRange(inErrReturn, range.start, range.end);

  // LocalSay { text: ... }：text 字段是本地化话语正文
  for (let i = 0; i < tokens.length; i++) {
    if (tokens[i].type !== 'ident' || tokens[i].value !== 'LocalSay') continue;
    const prev = tokens[i - 1];
    if (prev && prev.type === 'ident' && ['struct', 'enum', 'impl', 'for'].includes(prev.value)) continue;
    if (tokens[i + 1]?.type !== 'punct' || tokens[i + 1].value !== '{') continue;
    const close = matchOf[i + 1];
    if (close < 0) continue;
    let k = i + 2;
    while (k < close) {
      const t = tokens[k];
      if (t.type === 'punct' && (t.value === '(' || t.value === '[' || t.value === '{')) {
        const c = matchOf[k];
        k = c < 0 ? k + 1 : c + 1;
        continue;
      }
      if (
        t.type === 'ident' &&
        t.value === 'text' &&
        tokens[k + 1]?.type === 'punct' &&
        tokens[k + 1].value === ':'
      ) {
        let end = k + 2;
        while (end < close) {
          const e = tokens[end];
          if (e.type === 'punct' && (e.value === '(' || e.value === '[' || e.value === '{')) {
            const c = matchOf[end];
            end = c < 0 ? end + 1 : c + 1;
            continue;
          }
          if (e.type === 'punct' && e.value === ',') break;
          end++;
        }
        for (let p = k + 2; p < end; p++) sinkName[p] = 'LocalSay.text';
        k = end;
        continue;
      }
      k++;
    }
  }

  return {
    tokens,
    matchOf,
    testRanges,
    testSkip,
    skipUi,
    inDisplay,
    inErrReturn,
    sinkName,
    namedRanges,
    tCalls,
  };
}

function isExcludedEnglishText(text) {
  if (text.includes('://')) return true;
  // CSS 声明块 / 颜色片段（避免把含 "{}" 与 ";" 的普通格式串当成 CSS）
  if (/\{[^{}]*:[^{}]*;[^{}]*\}/.test(text)) return true;
  if (/[a-z]+-[a-z-]+\s*:\s*[^;\n]+;/.test(text)) return true;
  if (/#[0-9a-fA-F]{3,8}\b/.test(text) && /[;:]/.test(text)) return true;
  // D-Bus XML
  const trimmed = text.trimStart();
  if (
    trimmed.startsWith('<') &&
    (text.includes('interface') ||
      text.includes('xml') ||
      text.includes('node') ||
      text.includes('signal') ||
      text.includes('method') ||
      text.includes('arg') ||
      text.includes('property'))
  ) {
    return true;
  }
  return false;
}

function looksEnglishSentence(text) {
  if (!/\s/.test(text)) return false;
  const words = text.match(/[A-Za-z]{2,}/g) ?? [];
  return words.length >= 2;
}

function looksLikeEnglishUiWord(text) {
  if (isExcludedEnglishText(text)) return false;
  if (/\s/.test(text)) return false;
  if (!/^[A-Z][A-Za-z]{2,}[.!?]?$/.test(text)) return false;
  return text.replace(/[.!?]/g, '').length >= 3;
}

function sourceSnippet(src, tokens, start, end) {
  if (!tokens[start]) return '';
  const from = tokens[start].start;
  const last = Math.min(Math.max(end - 1, start), tokens.length - 1);
  const to = tokens[last].end;
  return src.slice(from, to).replace(/\s+/g, ' ').trim().slice(0, 80);
}

function describeScope(namedRangeIndex, file, tokenIndex) {
  const byName = namedRangeIndex.get(file);
  if (!byName) return null;
  let best = null;
  for (const ranges of byName.values()) {
    for (const range of ranges) {
      if (tokenIndex < range.start || tokenIndex > range.end) continue;
      if (!best || range.end - range.start < best.end - best.start) best = range;
    }
  }
  return best ? best.name : null;
}

function rustOwnership(file) {
  // 领域模块从 src/pet/ 抽到 core 后仍属 pb 组；状态与素材模块沿用原归属。
  if (
    file === 'crates/bot-glance-dsh-adapter/src/work_status.rs' ||
    file === 'crates/bot-glance-core/src/status.rs' ||
    file === 'crates/bot-glance-core/src/pet_assets.rs' ||
    file === 'crates/bot-glance-core/src/pet.rs'
  ) {
    return { group: 'pb', prefix: 'pb.' };
  }
  // 工作区路径归一化成旧布局相对路径，self-test 的 src/ 夹具路径保持原样。
  const normalized = file
    .replace(/^crates\/bot-glance(?:-core|-dsh-adapter)?\/src\//, 'src/');
  const coreFiles = new Set([
    'src/i18n/mod.rs',
    'src/i18n/locale.rs',
    'src/i18n/message.rs',
    'src/config.rs',
    'src/security.rs',
    'src/main.rs',
    'src/debug.rs',
    'src/logging.rs',
    'src/blur.rs',
    'src/blur/wayland.rs',
    'src/style.rs',
  ]);
  const mwFiles = new Set([
    'src/retry.rs',
    'src/auth.rs',
    'src/dsh_client.rs',
    'src/session_tracker.rs',
    'src/window_types.rs',
    'src/main_window_stub.rs',
  ]);
  const wtFiles = new Set(['src/tray.rs', 'src/file_watch.rs', 'src/backend_runtime.rs']);
  const paFiles = new Set(['src/pet/mod.rs', 'src/pet/menu.rs', 'src/pet/bubble.rs']);
  if (coreFiles.has(normalized)) return { group: 'core', prefix: 'core.' };
  if (normalized.startsWith('src/main_window/') || mwFiles.has(normalized)) return { group: 'mw', prefix: 'mw.' };
  if (normalized.startsWith('src/widget/') || wtFiles.has(normalized)) return { group: 'wt', prefix: 'wt.' };
  if (normalized.startsWith('src/settings/')) return { group: 'wt', prefix: 'wt.' };
  if (paFiles.has(normalized)) return { group: 'pa', prefix: 'pa.' };
  if (normalized.startsWith('src/pet/')) return { group: 'pb', prefix: 'pb.' };
  return { group: 'core', prefix: 'core.' };
}

function collectRustHardcodeViolations({ file, src, model, allowlistIndex, namedRangesByFile }) {
  const violations = [];
  const styleRanges = [];
  for (const [name, ranges] of (namedRangesByFile.get(file) ?? new Map()).entries()) {
    // 常量名含 STYLE / CSS 的字面量按样式文本排除英文启发式（Han 仍由规则 A 拦截）
    if (/STYLE|CSS/.test(name)) styleRanges.push(...ranges);
  }
  const insideStyleConstant = (index) =>
    styleRanges.some((range) => index >= range.start && index <= range.end);
  for (let k = 0; k < model.tokens.length; k++) {
    const token = model.tokens[k];
    if (token.type !== 'string' && token.type !== 'char') continue;
    if (model.skipUi[k]) continue;
    const text = token.decoded ?? token.value;
    if (text === '') continue;
    const rules = new Set();
    if (HAN.test(text)) rules.add('rust.han');
    if (!isPureSymbol(text)) {
      if (model.inDisplay[k]) rules.add('rust.display');
      if (model.sinkName[k]) rules.add('rust.sink');
      if (!isExcludedEnglishText(text) && !insideStyleConstant(k)) {
        if (looksEnglishSentence(text)) {
          rules.add('rust.english');
        } else if (model.inErrReturn[k] && looksLikeEnglishUiWord(text)) {
          rules.add('rust.english');
        }
      }
    }
    if (rules.size === 0) continue;
    const remaining = [...rules].filter(
      (rule) => !isAllowed(allowlistIndex, file, k, text, rule, namedRangesByFile),
    );
    if (remaining.length === 0) continue;
    const scope = describeScope(namedRangesByFile, file, k) ?? '顶层';
    violations.push({
      file,
      line: posToLine(src, token.start),
      rules: remaining,
      message: `硬编码用户可见字符串 ${JSON.stringify(text)}（${remaining.join(', ')}；${scope}）`,
    });
  }
  return violations;
}

function collectRustKeyViolations({ file, src, model, zhKeys, enKeys }) {
  const violations = [];
  const ownership = rustOwnership(file);
  for (const call of model.tCalls) {
    if (model.testSkip[call.firstTok]) continue;
    const calleeToken = model.tokens[call.firstTok];
    const line = posToLine(src, calleeToken.start);
    const arg = call.args[call.keyArgIndex];
    if (!arg) {
      violations.push(`${file}:${line} 动态或缺少本地化 key（${call.kind} 必须传字面量 key）`);
      continue;
    }
    const slice = model.tokens.slice(arg.start, arg.end);
    if (slice.length !== 1 || (slice[0].type !== 'string' && slice[0].type !== 'char')) {
      violations.push(
        `${file}:${line} 禁止动态本地化 key：${sourceSnippet(src, model.tokens, arg.start, arg.end)}`,
      );
      continue;
    }
    const key = slice[0].decoded ?? slice[0].value;
    if (!KEY_PATTERN.test(key)) {
      violations.push(`${file}:${line} 本地化 key ${JSON.stringify(key)} 不符合命名规范`);
    }
    if (!zhKeys.has(key) || !enKeys.has(key)) {
      violations.push(`${file}:${line} 本地化 key ${JSON.stringify(key)} 不存在于语言目录`);
    }
    const prefixOk =
      ownership.group === 'core'
        ? key.startsWith('core.') || key.startsWith('common.')
        : key.startsWith(ownership.prefix) || key.startsWith('common.');
    if (!prefixOk) {
      violations.push(
        `${file}:${line} 本地化 key ${JSON.stringify(key)} 前缀不属于 ${file} 的归属组（需要 ${ownership.prefix}*. 或 common.*）`,
      );
    }
  }
  return violations;
}

// ---------------------------------------------------------------------------
// JavaScript 词法与扫描（bot-glance-dsh-plugin/lib）

function decodeJsEscapes(raw) {
  return raw.replace(
    /\\(u\{[0-9a-fA-F]+\}|u[0-9a-fA-F]{4}|x[0-9a-fA-F]{2}|['"`\\/nrtbfv0])/g,
    (match, escape) => {
      if (escape[0] === 'u') {
        const hex = escape[1] === '{' ? escape.slice(2, -1) : escape.slice(1);
        const codePoint = parseInt(hex, 16);
        return Number.isFinite(codePoint) ? String.fromCodePoint(codePoint) : match;
      }
      if (escape[0] === 'x') return String.fromCharCode(parseInt(escape.slice(1), 16));
      const map = {
        n: '\n',
        r: '\r',
        t: '\t',
        b: '\b',
        f: '\f',
        v: '\v',
        '0': '\0',
        '\\': '\\',
        "'": "'",
        '"': '"',
        '`': '`',
        '/': '/',
      };
      return map[escape] ?? escape;
    },
  );
}

function readJsQuoted(src, start, quote) {
  let i = start + 1;
  let raw = '';
  while (i < src.length) {
    const c = src[i];
    if (c === '\\') {
      raw += c + (src[i + 1] ?? '');
      i += 2;
      continue;
    }
    if (c === quote) return { value: decodeJsEscapes(raw), end: i + 1 };
    if (c === '\n') break;
    raw += c;
    i++;
  }
  return { value: decodeJsEscapes(raw), end: i };
}

function skipJsTemplateExpr(src, start) {
  let i = start;
  let depth = 1;
  while (i < src.length && depth > 0) {
    const c = src[i];
    if (c === '\\') {
      i += 2;
      continue;
    }
    if (c === "'" || c === '"') {
      i = readJsQuoted(src, i, c).end;
      continue;
    }
    if (c === '`') {
      i = readJsTemplate(src, i).end;
      continue;
    }
    if (c === '/' && src[i + 1] === '/') {
      while (i < src.length && src[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '*') {
      const close = src.indexOf('*/', i + 2);
      i = close === -1 ? src.length : close + 2;
      continue;
    }
    if (c === '{') depth++;
    else if (c === '}') {
      depth--;
      if (depth === 0) return i + 1;
    }
    i++;
  }
  return i;
}

function readJsTemplate(src, start) {
  let i = start + 1;
  let staticText = '';
  let hasExpr = false;
  while (i < src.length) {
    const c = src[i];
    if (c === '\\') {
      staticText += decodeJsEscapes(c + (src[i + 1] ?? ''));
      i += 2;
      continue;
    }
    if (c === '`') return { end: i + 1, staticText, hasExpr };
    if (c === '$' && src[i + 1] === '{') {
      hasExpr = true;
      i = skipJsTemplateExpr(src, i + 2);
      continue;
    }
    staticText += c;
    i++;
  }
  return { end: i, staticText, hasExpr };
}

function tokenizeJs(src) {
  const tokens = [];
  let i = 0;
  const n = src.length;
  const push = (type, value, start, end, extra = {}) => tokens.push({ type, value, start, end, ...extra });
  const regexAllowedAfter = (token) => {
    if (!token) return true;
    if (token.type === 'ident') {
      return ['return', 'typeof', 'instanceof', 'in', 'of', 'new', 'delete', 'void', 'throw', 'case', 'yield', 'await', 'do', 'else'].includes(token.value);
    }
    if (token.type === 'punct') {
      return ['(', '[', '{', ',', ';', ':', '=', '?', '!', '&', '|', '+', '-', '*', '%', '<', '>', '=>', '...'].includes(token.value);
    }
    return false;
  };
  const multi = ['===', '!==', '>>>', '**=', '...', '=>', '==', '!=', '<=', '>=', '&&', '||', '??', '?.', '++', '--', '+=', '-=', '*=', '/=', '%=', '<<', '>>'];
  while (i < n) {
    const c = src[i];
    if (/\s/.test(c)) {
      i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '/') {
      while (i < n && src[i] !== '\n') i++;
      continue;
    }
    if (c === '/' && src[i + 1] === '*') {
      const close = src.indexOf('*/', i + 2);
      i = close === -1 ? n : close + 2;
      continue;
    }
    if (c === "'" || c === '"') {
      const result = readJsQuoted(src, i, c);
      push('string', result.value, i, result.end, { quote: c });
      i = result.end;
      continue;
    }
    if (c === '`') {
      const result = readJsTemplate(src, i);
      const raw = src.slice(i + 1, result.end > i ? result.end - 1 : result.end);
      push('template', result.staticText, i, result.end, { hasExpr: result.hasExpr, raw });
      i = result.end;
      continue;
    }
    if (c === '/' && regexAllowedAfter(tokens[tokens.length - 1])) {
      let j = i + 1;
      let inClass = false;
      while (j < n) {
        const ch = src[j];
        if (ch === '\\') {
          j += 2;
          continue;
        }
        if (ch === '[') {
          inClass = true;
          j++;
          continue;
        }
        if (ch === ']') {
          inClass = false;
          j++;
          continue;
        }
        if (ch === '/' && !inClass) break;
        if (ch === '\n') break;
        j++;
      }
      if (j < n && src[j] === '/') {
        let k = j + 1;
        while (k < n && /[a-zA-Z]/.test(src[k])) k++;
        push('regex', src.slice(i, k), i, k);
        i = k;
        continue;
      }
    }
    if (/[A-Za-z_$]/.test(c)) {
      let j = i + 1;
      while (j < n && /[A-Za-z0-9_$]/.test(src[j])) j++;
      push('ident', src.slice(i, j), i, j);
      i = j;
      continue;
    }
    if (/[0-9]/.test(c)) {
      let j = i + 1;
      while (j < n) {
        const ch = src[j];
        if (/[0-9a-zA-Z_.]/.test(ch)) {
          j++;
        } else if ((ch === '+' || ch === '-') && /[eE]/.test(src[j - 1])) {
          j++;
        } else {
          break;
        }
      }
      push('number', src.slice(i, j), i, j);
      i = j;
      continue;
    }
    let matched = null;
    for (const value of multi) {
      if (src.startsWith(value, i)) {
        matched = value;
        break;
      }
    }
    const value = matched ?? c;
    push('punct', value, i, i + value.length);
    i += value.length;
  }
  return tokens;
}

function jsCalleeAt(tokens, openIdx) {
  let p = openIdx - 1;
  // 可选调用 `fn?.(...)`：把 `?.(` 前的函数名当作被调者
  if (p >= 0 && tokens[p].type === 'punct' && tokens[p].value === '?.') p -= 1;
  if (p < 0 || tokens[p].type !== 'ident') return null;
  const segments = [tokens[p].value];
  let firstTok = p;
  let cursor = p - 1;
  while (cursor >= 1) {
    const sep = tokens[cursor];
    if (sep.type === 'punct' && (sep.value === '.' || sep.value === '?.')) {
      const prev = tokens[cursor - 1];
      if (prev && prev.type === 'ident') {
        segments.unshift(prev.value);
        firstTok = cursor - 1;
        cursor -= 2;
        continue;
      }
    }
    break;
  }
  return { segments, firstTok, lastName: segments[segments.length - 1] };
}

function collectJsFunctionRanges(tokens, matchOf) {
  const ranges = [];
  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i];
    if (t.type !== 'ident' || t.value !== 'function') continue;
    const nameToken = tokens[i + 1];
    if (!nameToken || nameToken.type !== 'ident' || tokens[i + 2]?.value !== '(') continue;
    const closeParen = matchOf[i + 2];
    if (closeParen < 0) continue;
    let openBrace = closeParen + 1;
    while (openBrace < tokens.length && tokens[openBrace].value !== '{') openBrace++;
    if (openBrace >= tokens.length) continue;
    const closeBrace = matchOf[openBrace];
    if (closeBrace < 0) continue;
    ranges.push({ start: i, end: closeBrace, name: nameToken.value });
  }
  return ranges;
}

function parseJsObjectEntries(tokens, matchOf, openIdx, closeIdx) {
  let hasSemicolon = false;
  const entries = [];
  let segmentStart = openIdx + 1;
  const flush = (end) => {
    if (end <= segmentStart) return;
    let p = segmentStart;
    if (tokens[p].type === 'punct' && tokens[p].value === '...') return;
    if (tokens[p].type === 'ident' || tokens[p].type === 'string' || tokens[p].type === 'number') {
      const keyName = tokens[p].value;
      if (tokens[p + 1] && tokens[p + 1].type === 'punct' && tokens[p + 1].value === ':') {
        entries.push({
          openIdx,
          keyName,
          keyStart: p,
          keyEnd: p + 1,
          valueStart: p + 2,
          valueEnd: end,
        });
      }
    }
  };
  let k = openIdx + 1;
  while (k < closeIdx) {
    const token = tokens[k];
    if (token.type === 'punct') {
      if (token.value === '(' || token.value === '[' || token.value === '{') {
        const close = matchOf[k];
        k = close < 0 ? k + 1 : close + 1;
        continue;
      }
      if (token.value === ';') hasSemicolon = true;
      if (token.value === ',') {
        flush(k);
        segmentStart = k + 1;
      }
    }
    k++;
  }
  flush(closeIdx);
  if (hasSemicolon) return [];
  return entries;
}

const JS_NON_TEXT_PROPS = new Set([
  'rel',
  'target',
  'href',
  'role',
  'className',
  'style',
  'headers',
  'key',
  'type',
  'method',
  'allow',
  'id',
  'path',
  'requestBody',
  'methods',
  'htmlFor',
  'for',
  'inputMode',
  'autoComplete',
  'd',
  'fill',
  'stroke',
  'strokeWidth',
  'strokeLinecap',
  'strokeLinejoin',
  'viewBox',
  'cx',
  'cy',
  'r',
  'width',
  'height',
  'xmlns',
  'points',
  'transform',
  'aria-controls',
  'aria-expanded',
  'aria-checked',
  'aria-hidden',
  'aria-busy',
  'aria-valuemin',
  'aria-valuemax',
  'aria-valuenow',
  'content-type',
  // schema.js 的字段元数据原始值（key/section/kind/options），不是展示文案
  'section',
  'kind',
  'options',
]);

const JS_USER_VISIBLE_PROPS = new Set([
  'aria-label',
  'aria-description',
  'aria-valuetext',
  'title',
  'placeholder',
  'alt',
  'label',
  'description',
  'text',
  'message',
  'caption',
  'hint',
  'note',
]);

function looksLikeCssTemplate(text, tokens, index) {
  if (
    text.includes('{') &&
    text.includes(';') &&
    text.includes('}') &&
    /(^|\n)\s*[.#@[:alpha:]\[-]/.test(text)
  ) {
    return true;
  }
  for (let p = Math.max(0, index - 12); p < index; p++) {
    if (tokens[p].type === 'ident' && /STYLE|CSS/i.test(tokens[p].value)) return true;
  }
  return false;
}

function analyzeJs(src) {
  const tokens = tokenizeJs(src);
  const matchOf = buildMatchOf(tokens);
  const skipUi = new Uint8Array(tokens.length);
  const tCalls = [];
  const localizedErrorCalls = [];
  const localizeErrorCalls = [];
  const hCalls = [];
  const registerCalls = [];
  const namedRanges = collectJsFunctionRanges(tokens, matchOf);

  for (let openIdx = 0; openIdx < tokens.length; openIdx++) {
    const token = tokens[openIdx];
    if (token.type !== 'punct' || token.value !== '(') continue;
    const info = jsCalleeAt(tokens, openIdx);
    if (!info) continue;
    const closeIdx = matchOf[openIdx];
    if (closeIdx < 0) continue;
    const args = splitArgs(tokens, matchOf, openIdx, closeIdx);
    const { segments, firstTok, lastName } = info;
    const isDefinition = tokens[firstTok - 1]?.value === 'function';

    if (!isDefinition && segments.length === 1 && lastName === 't') {
      tCalls.push({ openIdx, closeIdx, args, firstTok });
      markRange(skipUi, openIdx, closeIdx);
      continue;
    }
    if (!isDefinition && segments.length === 1 && lastName === 'LocalizedError') {
      localizedErrorCalls.push({ openIdx, closeIdx, args, firstTok });
      continue;
    }
    if (!isDefinition && segments.length === 1 && lastName === 'localizeError') {
      localizeErrorCalls.push({ openIdx, closeIdx, args, firstTok });
      continue;
    }
    if (!isDefinition && segments.length === 1 && lastName === 'h') {
      hCalls.push({ openIdx, closeIdx, args, firstTok });
      continue;
    }
    if (segments.includes('ctx') && lastName === 'effect' && args[1]) {
      markRange(skipUi, args[1].start, args[1].end - 1);
      continue;
    }
    if (segments.includes('ctx') && lastName === 'on' && args[0]) {
      markRange(skipUi, args[0].start, args[0].end - 1);
      continue;
    }
    if (lastName === 'inject' && args[0] && (segments.includes('ctx') || segments.includes('slots'))) {
      markRange(skipUi, args[0].start, args[0].end - 1);
      continue;
    }
    if (lastName === 'register' && segments.includes('slots') && args[0]) {
      registerCalls.push({ args });
      continue;
    }
    if (segments.includes('logger') || segments.includes('console')) {
      for (const arg of args) markRange(skipUi, arg.start, arg.end - 1);
      continue;
    }
    if (['fetch', 'fetchImpl', 'URL'].includes(lastName) && !isDefinition) {
      for (const arg of args) markRange(skipUi, arg.start, arg.end - 1);
      continue;
    }
    if (['querySelector', 'querySelectorAll', 'getElementById', 'createElement', 'setAttribute'].includes(lastName)) {
      if (args[0]) markRange(skipUi, args[0].start, args[0].end - 1);
      continue;
    }
  }

  // 对象字面量属性分析：对象键、非文案属性、用户可见属性候选
  const objectEntries = [];
  for (let openIdx = 0; openIdx < tokens.length; openIdx++) {
    if (tokens[openIdx].type !== 'punct' || tokens[openIdx].value !== '{') continue;
    const closeIdx = matchOf[openIdx];
    if (closeIdx < 0) continue;
    const entries = parseJsObjectEntries(tokens, matchOf, openIdx, closeIdx);
    for (const entry of entries) {
      objectEntries.push(entry);
      markRange(skipUi, entry.keyStart, entry.keyEnd - 1);
      if (entry.keyName.startsWith('data-') || JS_NON_TEXT_PROPS.has(entry.keyName)) {
        markRange(skipUi, entry.valueStart, entry.valueEnd - 1);
      }
    }
  }
  // 槽位描述符（ctx.slots.register 的 name/id）是框架标识
  for (const call of registerCalls) {
    const arg = call.args[0];
    if (!arg) continue;
    for (const entry of objectEntries) {
      if (entry.keyStart < arg.start || entry.keyEnd >= arg.end) continue;
      if (entry.keyName === 'name' || entry.keyName === 'id') {
        markRange(skipUi, entry.valueStart, entry.valueEnd - 1);
      }
    }
  }
  // 漏网的字符串对象键（字符串后紧跟 ':' 且不是三元表达式）
  for (let k = 0; k < tokens.length; k++) {
    if (tokens[k].type !== 'string') continue;
    if (tokens[k + 1]?.type === 'punct' && tokens[k + 1].value === ':') {
      const before = tokens[k - 1];
      if (!(before && before.type === 'punct' && before.value === '?')) markRange(skipUi, k, k);
    }
  }
  // CSS 文本模板
  for (let k = 0; k < tokens.length; k++) {
    if (tokens[k].type !== 'template') continue;
    if (looksLikeCssTemplate(tokens[k].value, tokens, k)) markRange(skipUi, k, k);
  }

  return {
    tokens,
    matchOf,
    skipUi,
    tCalls,
    localizedErrorCalls,
    localizeErrorCalls,
    hCalls,
    objectEntries,
    namedRanges,
  };
}

function collectJsHardcodeViolations({ file, src, model, allowlistIndex, namedRangesByFile }) {
  const violations = [];
  const visibleTokens = new Map();
  for (const entry of model.objectEntries) {
    if (!JS_USER_VISIBLE_PROPS.has(entry.keyName)) continue;
    const slice = model.tokens.slice(entry.valueStart, entry.valueEnd);
    if (slice.length !== 1) continue;
    if (slice[0].type !== 'string' && slice[0].type !== 'template') continue;
    visibleTokens.set(entry.valueStart, `属性 ${entry.keyName}`);
  }
  const hRanges = model.hCalls.map((call) => ({ start: call.openIdx, end: call.closeIdx }));
  for (const call of model.hCalls) {
    const args = call.args;
    let childStart = 1;
    if (args.length >= 2) {
      const second = args[1];
      const firstToken = model.tokens[second.start];
      const lastToken = model.tokens[second.end - 1];
      if (
        firstToken?.type === 'punct' &&
        firstToken.value === '{' &&
        lastToken?.type === 'punct' &&
        lastToken.value === '}' &&
        model.matchOf[second.start] === second.end - 1
      ) {
        childStart = 2;
      }
    }
    for (let argIndex = childStart; argIndex < args.length; argIndex++) {
      const arg = args[argIndex];
      for (let k = arg.start; k < arg.end; k++) {
        const token = model.tokens[k];
        if (token.type !== 'string' && token.type !== 'template') continue;
        if (model.skipUi[k]) continue;
        let nested = false;
        for (const range of hRanges) {
          if (range.start === call.openIdx && range.end === call.closeIdx) continue;
          if (k >= range.start && k <= range.end) {
            nested = true;
            break;
          }
        }
        if (nested) continue;
        visibleTokens.set(k, 'h() 文本子节点');
      }
    }
  }

  for (let k = 0; k < model.tokens.length; k++) {
    const token = model.tokens[k];
    if (token.type !== 'string' && token.type !== 'template') continue;
    if (model.skipUi[k]) continue;
    const text = token.value;
    if (text === '' || isPureSymbol(text)) continue;
    const rules = new Set();
    if (HAN.test(text) || (token.type === 'template' && token.raw && HAN.test(token.raw))) {
      rules.add('js.han');
    }
    const trimmed = text.trim();
    const brand = trimmed === 'BOT Glance' || trimmed === 'bot-glance' || trimmed === 'bot-glance-dsh-plugin';
    if (!isExcludedEnglishText(text)) {
      if (!brand && looksEnglishSentence(text)) rules.add('js.english');
      if (visibleTokens.has(k)) {
        const httpToken = token.type === 'template' && token.hasExpr && trimmed === 'HTTP';
        if (!brand && !httpToken) rules.add('js.ui');
      }
    } else if (visibleTokens.has(k) && !brand) {
      // 纯符号已跳过；品牌名与 HTTP 状态 token 之外的可见文本即使命中 CSS/URL 排除规则也要拦截
      const httpToken = token.type === 'template' && token.hasExpr && trimmed === 'HTTP';
      if (!httpToken) rules.add('js.ui');
    }
    if (rules.size === 0) continue;
    const remaining = [...rules].filter(
      (rule) => !isAllowed(allowlistIndex, file, k, text, rule, namedRangesByFile),
    );
    if (remaining.length === 0) continue;
    const scope = describeScope(namedRangesByFile, file, k) ?? '顶层';
    violations.push({
      file,
      line: posToLine(src, token.start),
      rules: remaining,
      message: `硬编码用户可见字符串 ${JSON.stringify(text)}（${remaining.join(', ')}；${scope}）`,
    });
  }
  return violations;
}

function collectJsKeyViolations({ file, src, model, zhKeys, enKeys }) {
  const violations = [];
  const isClient = basename(file) === 'client.js';
  const isI18nImplementation = basename(file) === 'i18n.js';
  const checkKey = (key, line) => {
    if (!KEY_PATTERN.test(key)) {
      violations.push(`${file}:${line} 本地化 key ${JSON.stringify(key)} 不符合命名规范`);
    }
    if (!PLUGIN_KEY_PREFIXES.some((prefix) => key.startsWith(prefix))) {
      violations.push(`${file}:${line} 本地化 key ${JSON.stringify(key)} 前缀不在插件允许范围`);
    }
    if (!zhKeys.has(key) || !enKeys.has(key)) {
      violations.push(`${file}:${line} 本地化 key ${JSON.stringify(key)} 不存在于插件语言目录`);
    }
  };
  for (const call of model.tCalls) {
    if (isI18nImplementation) continue;
    const keyIndex = isClient ? 0 : 1;
    const arg = call.args[keyIndex];
    const line = posToLine(src, model.tokens[call.firstTok].start);
    if (!arg) {
      violations.push(`${file}:${line} 缺少本地化 key`);
      continue;
    }
    const slice = model.tokens.slice(arg.start, arg.end);
    if (slice.length === 1 && slice[0].type === 'string') {
      checkKey(slice[0].value, line);
    } else if (isClient) {
      const expr = src.slice(model.tokens[arg.start].start, model.tokens[arg.end - 1].end).trim();
      const allowed =
        /^entry\.(labelKey|noteKey|placeholderKey)$/.test(expr) ||
        /^(?:entry\.)?optionKeys\[[^\[\]]+\]$/.test(expr);
      if (!allowed) violations.push(`${file}:${line} 禁止动态 t key：${expr}`);
    } else {
      violations.push(
        `${file}:${line} 禁止动态 t key：${sourceSnippet(src, model.tokens, arg.start, arg.end)}`,
      );
    }
  }
  for (const call of model.localizedErrorCalls) {
    const arg = call.args[0];
    if (!arg) continue;
    const line = posToLine(src, model.tokens[call.firstTok].start);
    const slice = model.tokens.slice(arg.start, arg.end);
    if (slice.length === 1 && slice[0].type === 'string') {
      checkKey(slice[0].value, line);
    } else {
      for (let k = arg.start; k < arg.end; k++) {
        const token = model.tokens[k];
        if (token.type !== 'string') continue;
        if (
          KEY_PATTERN.test(token.value) &&
          PLUGIN_KEY_PREFIXES.some((prefix) => token.value.startsWith(prefix))
        ) {
          checkKey(token.value, posToLine(src, token.start));
        }
      }
    }
  }
  for (const call of model.localizeErrorCalls) {
    if (call.args.length < 2) continue;
    const arg = call.args[1];
    const slice = model.tokens.slice(arg.start, arg.end);
    if (slice.length === 1 && slice[0].type === 'string') {
      checkKey(slice[0].value, posToLine(src, model.tokens[call.firstTok].start));
    }
  }
  for (const entry of model.objectEntries) {
    if (entry.keyName !== 'key') continue;
    const siblings = new Set(
      model.objectEntries
        .filter((other) => other.openIdx === entry.openIdx)
        .map((other) => other.keyName),
    );
    // schema.js 的 FIELD_DEFS 对象（key/section/name/kind）描述配置字段名，不是 i18n key
    if (siblings.has('section') || siblings.has('kind')) continue;
    const slice = model.tokens.slice(entry.valueStart, entry.valueEnd);
    if (slice.length !== 1 || slice[0].type !== 'string') continue;
    const value = slice[0].value;
    if (!KEY_PATTERN.test(value)) continue;
    if (!PLUGIN_KEY_PREFIXES.some((prefix) => value.startsWith(prefix))) continue;
    checkKey(value, posToLine(src, slice[0].start));
  }
  return violations;
}

// ---------------------------------------------------------------------------
// 仓库检查入口

function walkFiles(dir, extension) {
  const out = [];
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkFiles(path, extension));
    else if (entry.isFile() && path.endsWith(extension)) out.push(path);
  }
  return out.sort();
}

async function runRepositoryCheck() {
  const errors = [];
  const rustTexts = {};
  for (const locale of RUST_LOCALES) {
    for (const group of RUST_GROUPS) {
      const rel = `crates/bot-glance-core/src/i18n/locales/${locale}/${group}.json`;
      const abs = join(ROOT, rel);
      if (existsSync(abs)) rustTexts[rel] = readFileSync(abs, 'utf8');
    }
  }
  const rustMaps = validateRustDictionariesFromText(rustTexts, errors);
  // 插件目录带 i18n 词典时逐语言校验；随包的 DSH 适配插件没有词典与 schema.js。
  const hasPluginDir = existsSync(join(ROOT, PLUGIN_DIR));
  const hasPluginI18n = existsSync(join(ROOT, PLUGIN_DIR, 'i18n'));
  const pluginKeys = { 'zh-CN': new Set(), en: new Set() };
  if (hasPluginI18n) {
    const pluginTexts = {};
    for (const locale of PLUGIN_LOCALES) {
      const rel = `${PLUGIN_DIR}/i18n/${locale}.json`;
      const abs = join(ROOT, rel);
      if (existsSync(abs)) pluginTexts[rel] = readFileSync(abs, 'utf8');
    }
    const pluginMaps = validatePluginDictionariesFromText(pluginTexts, errors);
    for (const locale of PLUGIN_LOCALES) {
      pluginKeys[locale] = new Set(pluginMaps[locale].plugin.keys());
    }
  }
  const rustKeys = dictionaryKeys(rustMaps);

  let schemaModule = null;
  let schemaEntriesCount = 0;
  const pluginSchemaPath = join(ROOT, PLUGIN_DIR, 'schema.js');
  if (existsSync(pluginSchemaPath)) {
    try {
      schemaModule = await import(pathToFileURL(pluginSchemaPath).href);
    } catch (error) {
      errors.push(`无法导入 ${PLUGIN_DIR}/schema.js：${error.message}`);
    }
  }
  if (schemaModule) {
    try {
      validateSchemaMetadata({
        module: schemaModule,
        pluginKeys,
        rustConfigSource: readFileSync(join(ROOT, 'crates/bot-glance/src/config.rs'), 'utf8'),
        errors,
      });
      schemaEntriesCount = schemaModule.schemaEntries().length;
    } catch (error) {
      errors.push(`schema 元数据校验异常：${error.message}`);
    }
  }

  let allowlistEntries = [];
  if (!existsSync(ALLOWLIST_PATH)) {
    errors.push('缺少 scripts/i18n-allowlist.json');
  } else {
    let allowlist = null;
    try {
      allowlist = JSON.parse(readFileSync(ALLOWLIST_PATH, 'utf8'));
    } catch (error) {
      errors.push(`scripts/i18n-allowlist.json 解析失败：${error.message}`);
    }
    if (allowlist) allowlistEntries = validateAllowlistEntries(allowlist, errors);
  }
  const allowlistIndex = buildAllowlistIndex(allowlistEntries);

  const rawScopes = new Map();
  const scannedFiles = new Set();
  const rustModels = new Map();
  const rustFiles = walkFiles(join(ROOT, 'crates'), '.rs')
    .filter((path) => path.split('/').includes('src'))
    .sort();
  for (const abs of rustFiles) {
    const file = relPath(abs);
    scannedFiles.add(file);
    const src = readFileSync(abs, 'utf8');
    const model = analyzeRust(src);
    rawScopes.set(file, model.namedRanges);
    rustModels.set(file, { src, model });
  }
  const jsModels = new Map();
  const jsFiles = hasPluginDir ? walkFiles(join(ROOT, PLUGIN_DIR), '.js') : [];
  for (const abs of jsFiles) {
    const file = relPath(abs);
    scannedFiles.add(file);
    const src = readFileSync(abs, 'utf8');
    const model = analyzeJs(src);
    rawScopes.set(file, model.namedRanges);
    jsModels.set(file, { src, model });
  }
  for (const entry of allowlistEntries) {
    if (
      typeof entry.file === 'string' &&
      entry.file.trim() !== '' &&
      !entry.file.includes('*') &&
      !scannedFiles.has(entry.file)
    ) {
      errors.push(`白名单引用了不存在或不在扫描范围的文件：${entry.file}`);
    }
  }
  const namedRangeIndex = buildNamedRangeIndex(rawScopes);
  for (const entry of allowlistEntries) {
    if (typeof entry.file !== 'string' || entry.file.includes('*')) continue;
    if (entry.item !== undefined && !namedRangeIndex.get(entry.file)?.has(entry.item)) {
      errors.push(`白名单 item 不存在于源码命名范围：${entry.file}::${entry.item}`);
    }
  }

  const violations = [];
  const keyViolations = [];
  for (const [file, { src, model }] of rustModels) {
    violations.push(
      ...collectRustHardcodeViolations({
        file,
        src,
        model,
        allowlistIndex,
        namedRangesByFile: namedRangeIndex,
      }),
    );
    keyViolations.push(
      ...collectRustKeyViolations({
        file,
        src,
        model,
        zhKeys: rustKeys['zh-CN'],
        enKeys: rustKeys.en,
      }),
    );
  }
  for (const [file, { src, model }] of jsModels) {
    violations.push(
      ...collectJsHardcodeViolations({
        file,
        src,
        model,
        allowlistIndex,
        namedRangesByFile: namedRangeIndex,
      }),
    );
    keyViolations.push(
      ...collectJsKeyViolations({
        file,
        src,
        model,
        zhKeys: pluginKeys['zh-CN'],
        enKeys: pluginKeys.en,
      }),
    );
  }
  violations.sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line);
  keyViolations.sort();

  if (errors.length > 0 || violations.length > 0 || keyViolations.length > 0) {
    console.error('i18n 检查失败:');
    for (const error of errors) console.error(`  - ${error}`);
    for (const item of keyViolations) console.error(`  - ${item}`);
    for (const item of violations) console.error(`  - ${item.file}:${item.line}: ${item.message}`);
    console.error(
      `共 ${errors.length} 项目录/元数据错误、${keyViolations.length} 项 key 引用错误、${violations.length} 处硬编码违规`,
    );
    process.exitCode = 1;
    return;
  }
  const pluginSummary = hasPluginDir
    ? `、插件 ${PLUGIN_LOCALES.length} 语言（${pluginKeys['zh-CN'].size} keys）、schema 元数据 ${schemaEntriesCount} 项`
    : '';
  console.log(
    `i18n 检查通过: Rust ${RUST_GROUPS.length} 组 × ${RUST_LOCALES.length} 语言（${rustKeys['zh-CN'].size} keys）${pluginSummary}、源码 ${scannedFiles.size} 个文件（Rust ${rustFiles.length}、JS ${jsFiles.length}），白名单 ${allowlistEntries.length} 条`,
  );
}

// ---------------------------------------------------------------------------
// 夹具自检

function fixtureAllowlistEntry(file, extra) {
  return { file, reason: '夹具', ...extra };
}

function scanRustHardcodeFixture(src, file, entries = []) {
  const model = analyzeRust(src);
  const namedRangeIndex = buildNamedRangeIndex(new Map([[file, model.namedRanges]]));
  const allowlistIndex = buildAllowlistIndex(
    entries.map((entry, index) => ({ ...entry, index: index + 1 })),
  );
  return collectRustHardcodeViolations({
    file,
    src,
    model,
    allowlistIndex,
    namedRangesByFile: namedRangeIndex,
  });
}

function scanRustKeysFixture(src, file, zhKeys, enKeys) {
  const model = analyzeRust(src);
  return collectRustKeyViolations({ file, src, model, zhKeys, enKeys });
}

function scanJsHardcodeFixture(src, file, entries = []) {
  const model = analyzeJs(src);
  const namedRangeIndex = buildNamedRangeIndex(new Map([[file, model.namedRanges]]));
  const allowlistIndex = buildAllowlistIndex(
    entries.map((entry, index) => ({ ...entry, index: index + 1 })),
  );
  return collectJsHardcodeViolations({
    file,
    src,
    model,
    allowlistIndex,
    namedRangesByFile: namedRangeIndex,
  });
}

function scanJsKeysFixture(src, file, zhKeys, enKeys) {
  const model = analyzeJs(src);
  return collectJsKeyViolations({ file, src, model, zhKeys, enKeys });
}

function runSelfTests() {
  const failures = [];
  const expect = (condition, label) => {
    if (!condition) failures.push(label);
  };

  // 字典夹具：重复、空值、对齐、占位符
  {
    const errors = [];
    parseFlatJsonObject('{"a.b": "x", "a.b": "y"}', 'fixture', errors);
    expect(errors.some((e) => e.includes('重复 key')), '自检: 重复 key 必须报错');
    const valueErrors = [];
    validateEntries([['a.b', '   ']], 'fixture', valueErrors, () => true);
    expect(valueErrors.some((e) => e.includes('值为空')), '自检: 空值/空白值必须报错');
    const formatErrors = [];
    validateEntries([['Bad.Key', 'x']], 'fixture', formatErrors, () => true);
    expect(formatErrors.length > 0, '自检: 非法 key 命名必须报错');

    const alignErrors = [];
    checkLocaleMaps(
      {
        'zh-CN': {
          plugin: new Map([
            ['validation.range', '范围 {min} 到 {max}'],
            ['validation.only_zh', '只有中文'],
          ]),
        },
        en: {
          plugin: new Map([
            ['validation.range', 'Range {min}..{max}'],
            ['validation.only_en', 'English only'],
          ]),
        },
      },
      ['plugin'],
      { label: 'fixture', errors: alignErrors, prefixCheck: pluginPrefixCheck },
    );
    expect(
      alignErrors.some((e) => e.includes('key 集合不一致')),
      '自检: 双语缺 key 必须报错',
    );

    const placeholderErrors = [];
    checkLocaleMaps(
      {
        'zh-CN': { plugin: new Map([['validation.range', '范围 {min} 到 {max}']]) },
        en: { plugin: new Map([['validation.range', 'Range {min}..{other}']]) },
      },
      ['plugin'],
      { label: 'fixture', errors: placeholderErrors, prefixCheck: pluginPrefixCheck },
    );
    expect(
      placeholderErrors.some((e) => e.includes('占位符集合不一致')),
      '自检: 占位符集合不一致必须报错',
    );
  }

  // schema 元数据夹具
  {
    const fieldDefs = [
      ['main_window.opacity', 'main_window', 'float', true],
      ['main_window.blur', 'main_window', 'bool', false],
      ['main_window.blur_radius', 'main_window', 'int', true],
      ['main_window.inject_transparent_css', 'main_window', 'bool', false],
      ['theme.palette', 'theme', 'enum', true],
      ['theme.variant', 'theme', 'enum', true],
      ['theme.custom_colors', 'theme', 'string', true],
    ];
    const entriesFor = fieldDefs.map(([key, section, kind, hot]) => {
      const [, name] = key.split('.');
      const entry = {
        key,
        section,
        kind,
        hot,
        labelKey: `schema.${section}.${name}.label`,
      };
      if (key === 'theme.palette' || key === 'theme.variant') {
        entry.options = key === 'theme.palette' ? ['dsh', 'custom'] : ['base24', 'base16'];
        entry.noteKey = `schema.${section}.${name}.note`;
        entry.optionKeys = {};
        for (const option of entry.options) {
          const slug = option.toLowerCase().replace(/[^a-z0-9]+/g, '_');
          entry.optionKeys[option] = `schema.${section}.${name}.option.${slug}`;
        }
      }
      if (key === 'theme.custom_colors') {
        entry.noteKey = `schema.${section}.${name}.note`;
        entry.placeholderKey = `schema.${section}.${name}.placeholder`;
      }
      if (key === 'main_window.inject_transparent_css') {
        entry.noteKey = `schema.${section}.${name}.note`;
      }
      return entry;
    });
    const dictKeys = new Set();
    for (const entry of entriesFor) {
      dictKeys.add(entry.labelKey);
      if (entry.noteKey) dictKeys.add(entry.noteKey);
      if (entry.placeholderKey) dictKeys.add(entry.placeholderKey);
      if (entry.optionKeys) for (const value of Object.values(entry.optionKeys)) dictKeys.add(value);
    }
    const makeModule = (entries, overrides = {}) => ({
      schemaEntries: () => entries,
      DEFAULT_CONFIG: {
        main_window: {
          opacity: 0.9,
          blur: true,
          blur_radius: 20,
          inject_transparent_css: true,
        },
        theme: { palette: 'dsh', variant: 'base24', custom_colors: '' },
      },
      SECTION_ORDER: ['main_window', 'theme'],
      ...overrides,
    });
    const configSource = 'const DEFAULT_CONFIG: &str = r#"[theme]\npalette = \"dsh\"\n"#;';
    const schemaOkErrors = [];
    validateSchemaMetadata({
      module: makeModule(entriesFor),
      pluginKeys: { 'zh-CN': dictKeys, en: new Set(dictKeys) },
      rustConfigSource: configSource,
      errors: schemaOkErrors,
    });
    expect(
      schemaOkErrors.length === 0,
      `自检: 合法 schema 元数据不应报错（${schemaOkErrors.join('; ')}）`,
    );

    const badNameErrors = [];
    validateSchemaMetadata({
      module: makeModule([
        { ...entriesFor[0], labelKey: 'schema.main_window_opacity.label' },
        ...entriesFor.slice(1),
      ]),
      pluginKeys: { 'zh-CN': dictKeys, en: new Set(dictKeys) },
      rustConfigSource: configSource,
      errors: badNameErrors,
    });
    expect(
      badNameErrors.some((e) => e.includes('不符合 schema.<section>.<name>.* 规范')),
      '自检: schema 元数据 key 非规范形式必须报错',
    );

    const missingKeyErrors = [];
    const missingZh = new Set(
      [...dictKeys].filter((key) => key !== 'schema.theme.palette.option.custom'),
    );
    validateSchemaMetadata({
      module: makeModule(entriesFor),
      pluginKeys: { 'zh-CN': missingZh, en: new Set(dictKeys) },
      rustConfigSource: configSource,
      errors: missingKeyErrors,
    });
    expect(
      missingKeyErrors.some((e) => e.includes('不存在于插件双语字典')),
      '自检: schema 元数据引用缺失 key 必须报错',
    );

    const fieldSetErrors = [];
    validateSchemaMetadata({
      module: makeModule([
        ...entriesFor.slice(0, 6),
        {
          ...entriesFor[0],
          key: 'ui.language',
          section: 'ui',
          labelKey: 'schema.ui.language.label',
        },
      ]),
      pluginKeys: {
        'zh-CN': new Set([...dictKeys, 'schema.ui.language.label']),
        en: new Set([...dictKeys, 'schema.ui.language.label']),
      },
      rustConfigSource: configSource,
      errors: fieldSetErrors,
    });
    expect(
      fieldSetErrors.some((e) => e.includes('缺少外观字段')),
      '自检: 缺失外观字段必须报错',
    );
    expect(
      fieldSetErrors.some((e) => e.includes('多余字段')),
      '自检: 多余非外观字段必须报错',
    );
  }

  // 白名单格式夹具
  {
    const allowErrors = [];
    validateAllowlistEntries(
      {
        entries: [
          { file: 'src/main.rs', reason: '缺少目标' },
          { file: 'src/*.rs', item: 'f', reason: '通配' },
          { file: 'src/main.rs', item: 'f' },
          { file: 'src/main.rs', item: 'f', literal: 'x', reason: '两者都有' },
          { file: 'src/main.rs', item: 'f', rule: 'unknown.rule', reason: '未知规则' },
          { file: 'src/main.rs', literal: 'Save*', reason: '字面量通配' },
        ],
      },
      allowErrors,
    );
    expect(
      allowErrors.some((e) => e.includes('必须且只能提供 item 或 literal')),
      '自检: 白名单禁止缺少或同时提供 item/literal',
    );
    expect(
      allowErrors.some((e) => e.includes('file 禁止通配')),
      '自检: 白名单禁止通配 file',
    );
    expect(
      allowErrors.some((e) => e.includes('literal 禁止通配')),
      '自检: 白名单禁止通配 literal',
    );
    expect(
      allowErrors.some((e) => e.includes('缺少 reason')),
      '自检: 白名单必须有 reason',
    );
    expect(
      allowErrors.some((e) => e.includes('未知 rule')),
      '自检: 白名单 rule 必须合法',
    );
    const okErrors = [];
    const okEntries = validateAllowlistEntries(
      { entries: [{ file: 'src/main.rs', item: 'f', reason: '夹具' }] },
      okErrors,
    );
    expect(okErrors.length === 0 && okEntries.length === 1, '自检: 合法白名单条目通过');
  }

  // Rust 硬编码夹具
  {
    const testCfgSrc = `
#[cfg(test)]
mod tests { const X: &str = "中文测试"; }
#[cfg(all(test, unix))]
mod more { fn f() { let _ = "Save now"; } }
fn real() {}
`;
    expect(
      scanRustHardcodeFixture(testCfgSrc, 'src/main.rs', []).length === 0,
      '自检: #[cfg(test)] 与 #[cfg(all(test, unix))] 门控项必须跳过',
    );

    const describeSrc = 'pub fn describe() -> String { format!("CSS backdrop-filter (GTK 1)") }';
    expect(
      scanRustHardcodeFixture(describeSrc, 'src/blur.rs', [
        fixtureAllowlistEntry('src/blur.rs', { item: 'describe', rule: 'rust.english' }),
      ]).length === 0,
      '自检: blur::describe 精确项放行后不再误报',
    );
    expect(
      scanRustHardcodeFixture(describeSrc, 'src/blur.rs', []).length > 0,
      '自检: blur::describe 无放行仍会报英文诊断',
    );

    const parseJsoncSrc =
      'fn parse_jsonc_text() -> Result<(), String> { Err("invalid JSONC: {error}".to_owned()) }';
    expect(
      scanRustHardcodeFixture(parseJsoncSrc, 'src/pet/config.rs', [
        fixtureAllowlistEntry('src/pet/config.rs', {
          item: 'parse_jsonc_text',
          rule: 'rust.english',
        }),
      ]).length === 0,
      '自检: pet/config.rs::parse_jsonc_text 精确项放行',
    );

    expect(
      scanRustHardcodeFixture('fn f() { let _ = Button::with_label("×"); }', 'src/main_window/error_page.rs', [])
        .length === 0,
      '自检: Button::with_label("×") 纯符号必须放行',
    );
    const sinkBad = scanRustHardcodeFixture(
      'fn f() { let _ = Button::with_label("保存"); }',
      'src/main_window/error_page.rs',
      [],
    );
    expect(
      sinkBad.some((v) => v.rules.includes('rust.sink')) &&
        sinkBad.some((v) => v.rules.includes('rust.han')),
      '自检: Button::with_label 中文文案必须被拦截',
    );
    expect(
      scanRustHardcodeFixture('fn f() { let _ = Label::new(Some("page")); }', 'src/main_window/error_page.rs', [])
        .some((v) => v.rules.includes('rust.sink')),
      '自检: Label::new 英文文案必须被拦截',
    );
    expect(
      scanRustHardcodeFixture(
        'fn f() { let _ = glib::Error::new(glib::IOErrorEnum::Failed, "Save now"); }',
        'src/main_window/webview.rs',
        [],
      ).length > 0,
      '自检: glib::Error::new 第 2 参数英文文案必须被拦截',
    );
    expect(
      scanRustHardcodeFixture(
        'fn f() -> String { return "Retry".to_owned(); }',
        'src/main.rs',
        [],
      ).some((v) => v.rules.includes('rust.english')),
      '自检: return 单英文词 UI 文本必须被拦截',
    );

    const builderSink = scanRustHardcodeFixture(
      'fn f() { let _ = gtk4::ApplicationWindow::builder().title("DSH").build(); }',
      'src/main_window/mod.rs',
      [],
    );
    expect(
      builderSink.some(
        (v) => v.message.includes('"DSH"') && v.rules.includes('rust.sink'),
      ),
      '自检: GTK builder .title("DSH") 必须被拦截',
    );
    const variableSink = scanRustHardcodeFixture(
      'fn f() { let text = "Save"; let _ = gtk4::Button::with_label(text); }',
      'src/main_window/error_page.rs',
      [],
    );
    expect(
      variableSink.some(
        (v) => v.message.includes('"Save"') && v.rules.includes('rust.sink'),
      ),
      '自检: 经局部变量传入 sink 的单英文词必须被拦截',
    );
    const constantSink = scanRustHardcodeFixture(
      'const TITLE: &str = "DSH"; fn f() { let _ = gtk4::ApplicationWindow::builder().title(TITLE).build(); }',
      'src/main_window/mod.rs',
      [],
    );
    expect(
      constantSink.some((v) => v.rules.includes('rust.sink')),
      '自检: 经常量传入 builder 的单英文词必须被拦截',
    );
    expect(
      scanRustHardcodeFixture(
        'fn f() { let text = i18n::t("core.cli.eval_denied"); let _ = gtk4::Button::with_label(&text); }',
        'src/main_window/error_page.rs',
        [],
      ).length === 0,
      '自检: 经变量传入 i18n::t() 不误报',
    );

    const displaySrc =
      'impl fmt::Display for Foo { fn fmt(&self, f: &mut fmt::Formatter<\'_>) -> fmt::Result { write!(f, "Retry") } }';
    expect(
      scanRustHardcodeFixture(displaySrc, 'src/main.rs', []).some((v) =>
        v.rules.includes('rust.display'),
      ),
      '自检: Display 块内字面量必须被拦截',
    );
    expect(
      scanRustHardcodeFixture(displaySrc, 'src/main.rs', [
        fixtureAllowlistEntry('src/main.rs', { item: 'impl Display for Foo' }),
      ]).length === 0,
      '自检: Display 精确项放行',
    );
    const displayLocalized =
      'impl fmt::Display for Foo { fn fmt(&self, f: &mut fmt::Formatter<\'_>) -> fmt::Result { write!(f, "{}", i18n::t("core.cli.eval_denied")) } }';
    expect(
      scanRustHardcodeFixture(displayLocalized, 'src/main.rs', []).length === 0,
      '自检: Display 内 i18n::t 的 key 不算硬编码',
    );

    const menuSrc = `
fn f() {
  let label = i18n::t("core.cli.eval_denied");
  let name = "widget";
  let menu = gio::Menu::new();
  menu.append(Some(&label), Some(&format!("pet-menu.{name}")));
  gio::Menu::append(Some(&label), Some("widget.open-main"));
}
`;
    expect(
      scanRustHardcodeFixture(menuSrc, 'src/widget/mod.rs', []).length === 0,
      '自检: Menu::append 第 2 参数 GAction id 与 format!("pet-menu.{name}") 不误报',
    );
    const menuBad = scanRustHardcodeFixture(
      'fn f() { let menu = gio::Menu::new(); menu.append(Some("Save now"), Some("widget.x")); }',
      'src/widget/mod.rs',
      [],
    );
    expect(
      menuBad.some(
        (v) => v.rules.includes('rust.sink') || v.rules.includes('rust.english'),
      ),
      '自检: 菜单 label 英文文案必须被拦截',
    );

    const jsStringSrc = 'fn js_string() -> String { "[object Object]".to_owned() }';
    expect(
      scanRustHardcodeFixture(jsStringSrc, 'src/pet/status.rs', []).length > 0,
      '自检: js_string 无放行必须报',
    );
    expect(
      scanRustHardcodeFixture(jsStringSrc, 'src/pet/status.rs', [
        fixtureAllowlistEntry('src/pet/status.rs', { item: 'js_string', rule: 'rust.english' }),
      ]).length === 0,
      '自检: js_string 精确项放行',
    );

    const skippedSrc = `
fn f() {
  log::warn!("无法保存 {x}");
  println!("保存失败");
  assert_eq!(a, "失败");
  let _ = foo().expect("中文文案");
  let _ = bar().unwrap_or_else(|| "Save now".to_owned());
}
`;
    expect(
      scanRustHardcodeFixture(skippedSrc, 'src/main.rs', []).length === 0,
      '自检: 日志/panic/assert/expect/unwrap_or_else 参数必须跳过',
    );

    const englishSentenceSrc = 'fn f() -> String { format!("could not save the file") }';
    expect(
      scanRustHardcodeFixture(englishSentenceSrc, 'src/main.rs', []).some((v) =>
        v.rules.includes('rust.english'),
      ),
      '自检: 普通英文句子必须被拦截',
    );

    const messageSrc =
      'fn f() { let _ = LocalizedMessage::new("core.cli.unknown_argument").message("other", value); }';
    expect(
      scanRustHardcodeFixture(messageSrc, 'src/main.rs', []).length === 0,
      '自检: LocalizedMessage 占位符参数不误报',
    );

    const cssDeclSrc = 'fn f() -> String { format!("backdrop-filter: blur({radius}px);") }';
    expect(
      scanRustHardcodeFixture(cssDeclSrc, 'src/blur.rs', []).length === 0,
      '自检: CSS 声明串不误报',
    );
    const semicolonFormatSrc = 'fn f() -> String { format!("companion: badge; {}", 1) }';
    expect(
      scanRustHardcodeFixture(semicolonFormatSrc, 'src/main.rs', []).some((v) =>
        v.rules.includes('rust.english'),
      ),
      '自检: 含 ";" 与 "{}" 的普通格式串不按 CSS 排除',
    );
    const localSayBad = scanRustHardcodeFixture(
      'fn f() { let s = &LocalSay { text: "Save now".to_owned(), image: None, url: None, duration: None, anim: None }; }',
      'src/pet/mod.rs',
      [],
    );
    expect(
      localSayBad.some((v) => v.rules.includes('rust.sink')),
      '自检: LocalSay text 英文文案必须被拦截',
    );
    expect(
      scanRustHardcodeFixture(
        'fn f() { let s = &LocalSay { text: i18n::t("core.hint.pet_text"), image: None, url: None, duration: None, anim: None }; }',
        'src/pet/mod.rs',
        [],
      ).length === 0,
      '自检: LocalSay text 使用 i18n::t 合法',
    );
  }

  // Rust key 引用夹具
  {
    const mainSrc =
      'fn f() { let _ = i18n::t("core.cli.eval_denied"); let _ = i18n::t_args_in(Locale::En, "core.cli.eval_failed", &[]); let _ = LocalizedMessage::new("core.cli.no_main_window"); }';
    const mainKeys = new Set([
      'core.cli.eval_denied',
      'core.cli.eval_failed',
      'core.cli.no_main_window',
    ]);
    expect(
      scanRustKeysFixture(mainSrc, 'src/main.rs', mainKeys, mainKeys).length === 0,
      '自检: 合法 Rust key 引用通过',
    );
    const missingSrc = 'fn f() { let _ = i18n::t("core.cli.missing"); }';
    expect(
      scanRustKeysFixture(missingSrc, 'src/main.rs', new Set(), new Set()).some((e) =>
        e.includes('不存在于语言目录'),
      ),
      '自检: 缺失 Rust key 必须报错',
    );
    const prefixSrc = 'fn f() { let _ = i18n::t("wt.widget.menu_quit"); }';
    const prefixKeys = new Set(['wt.widget.menu_quit']);
    expect(
      scanRustKeysFixture(prefixSrc, 'src/pet/mod.rs', prefixKeys, prefixKeys).some((e) =>
        e.includes('前缀不属于'),
      ),
      '自检: Rust 跨组 key 前缀必须报错',
    );
    const dynamicSrc = 'fn f() { let key = "x"; let _ = i18n::t(key); }';
    expect(
      scanRustKeysFixture(dynamicSrc, 'src/main.rs', new Set(), new Set()).some((e) =>
        e.includes('禁止动态本地化 key'),
      ),
      '自检: Rust 动态 key 必须报错',
    );
    const testOnlySrc =
      '#[cfg(test)] mod tests { fn f() { let k = "x"; let _ = t_in(Locale::ZhCn, k); } }';
    expect(
      scanRustKeysFixture(testOnlySrc, 'src/main.rs', new Set(), new Set()).length === 0,
      '自检: 测试内动态/缺失 key 调用跳过',
    );
  }

  // JS 硬编码夹具
  const clientFile = 'bot-glance-dsh-plugin/lib/client.js';
  const tomlFile = 'bot-glance-dsh-plugin/lib/toml.js';
  {
    const parserSrc = `
function parserDiagnostic(code, params) {
  const detail = \`unexpected character \${params.character} after value\`;
  return \`line 1, column 1: \${detail}\`;
}
function other() { throw new Error('something went wrong here'); }
`;
    const allowParser = [
      fixtureAllowlistEntry(tomlFile, { item: 'parserDiagnostic', rule: 'js.english' }),
    ];
    const withAllow = scanJsHardcodeFixture(parserSrc, tomlFile, allowParser);
    expect(
      !withAllow.some((v) => v.line <= 5),
      '自检: parserDiagnostic 英文诊断按 item 放行',
    );
    expect(
      withAllow.some((v) => v.line >= 6 && v.rules.includes('js.english')),
      '自检: toml.js 其他函数新增英文必须被拦截',
    );
    expect(
      scanJsHardcodeFixture(parserSrc, tomlFile, []).some((v) => v.line <= 4),
      '自检: 无放行时 parserDiagnostic 英文诊断必须被拦截',
    );
    const parserHanSrc = "function parserDiagnostic() { return '意外错误'; } function other() {}";
    expect(
      scanJsHardcodeFixture(parserHanSrc, tomlFile, allowParser).some((v) =>
        v.rules.includes('js.han'),
      ),
      '自检: parserDiagnostic 内中文仍被规则 A 拦截（Han 不放行）',
    );

    const falsePositiveSrc = `
function f(ctx) {
  ctx.effect(() => {}, 'bot-glance: config route');
  ctx.slots.inject('settings.section', function* () {});
  ctx.slots.register({ name: 'settings.section', id: 'bot-glance' }, X);
  return h('a', { href: 'https://github.com/PC2005-cloud/dsh-pet', target: '_blank', rel: 'noopener noreferrer' }, t('ui.nav.label'));
}
`;
    expect(
      scanJsHardcodeFixture(falsePositiveSrc, clientFile, []).length === 0,
      '自检: rel/target/effect/inject/slot 描述符不误报',
    );

    const visibleSrc =
      "function f() { return h('div', { className: 'bot-glance-field bot-glance-row-inline', 'aria-label': 'Retry' }, 'Save now'); }";
    const visible = scanJsHardcodeFixture(visibleSrc, clientFile, []);
    expect(
      visible.some(
        (v) => v.message.includes('"Save now"') && v.rules.includes('js.ui'),
      ),
      '自检: h() 文本子节点英文必须被拦截',
    );
    expect(
      visible.some(
        (v) => v.message.includes('"Retry"') && v.rules.includes('js.ui'),
      ),
      '自检: aria-label 可见属性英文必须被拦截',
    );
    expect(
      !visible.some((v) => v.message.includes('bot-glance-field')),
      '自检: className 属性值不误报',
    );

    expect(
      scanJsHardcodeFixture(
        "function f() { return h('h2', { className: 'bot-glance-title' }, 'bot-glance'); }",
        clientFile,
        [],
      ).length === 0,
      '自检: 品牌名 bot-glance 不误报',
    );
    expect(
      scanJsHardcodeFixture(
        "function f() { return h('span', {}, `HTTP ${status}`); }",
        clientFile,
        [],
      ).length === 0,
      '自检: HTTP 状态 token 不误报',
    );
    const svgSrc =
      "function f() { return h('svg', { viewBox: '0 0 16 16' }, h('path', { d: 'M8 1.8C5.5 5 3.5 7.2 3.5 9.4a4.5 4.5 0 0 0 9 0' })); }";
    expect(
      scanJsHardcodeFixture(svgSrc, clientFile, []).length === 0,
      '自检: SVG path data 不误报',
    );
    const sliderHan = scanJsHardcodeFixture(
      "function f() { return h('div', { role: 'slider', 'aria-valuetext': '保存' }); }",
      clientFile,
      [],
    );
    expect(
      sliderHan.some((v) => v.message.includes('"保存"') && v.rules.includes('js.han')),
      '自检: aria-valuetext 中文文案必须被拦截',
    );
    const sliderEnglish = scanJsHardcodeFixture(
      "function f() { return h('div', { role: 'slider', 'aria-valuetext': 'Save' }); }",
      clientFile,
      [],
    );
    expect(
      sliderEnglish.some((v) => v.rules.includes('js.ui')),
      '自检: aria-valuetext 英文文案必须被拦截',
    );
    expect(
      scanJsHardcodeFixture(
        "function f() { return h('div', { 'aria-valuetext': t('ui.nav.label') }); }",
        clientFile,
        [],
      ).length === 0,
      '自检: aria-valuetext 经 t() 本地化不误报',
    );
    const cssSrc =
      "function f() { const CSS_TEXT = `\\n.bot-glance-settings{\\n  color:#fff;\\n}\\n`; return CSS_TEXT; }";
    expect(
      scanJsHardcodeFixture(cssSrc, clientFile, []).length === 0,
      '自检: CSS_TEXT 模板不误报',
    );
    const schemaFieldSrc =
      "const FIELDS = [{ key: 'ui.language', section: 'ui', kind: 'enum', options: ['two words'] }];";
    expect(
      scanJsHardcodeFixture(schemaFieldSrc, 'bot-glance-dsh-plugin/lib/schema.js', []).length === 0,
      '自检: schema.js 的 key/section/kind/options 原始值不误报',
    );
  }

  // JS key 引用夹具
  {
    const clientKeys = new Set(['ui.nav.label', 'ui.tag.hot']);
    const okClient =
      "function f() { const a = t('ui.nav.label'); const b = t(entry.labelKey); const c = t(entry.noteKey); const d = t(entry.placeholderKey); const e = t(entry.optionKeys[option]); return [a, b, c, d, e]; }";
    expect(
      scanJsKeysFixture(okClient, clientFile, clientKeys, clientKeys).length === 0,
      '自检: client.js 字面量与 schema 元数据动态 key 合法',
    );
    const badClient =
      "function f() { const a = t('ui.missing'); const b = t(someVar); const c = t(entry.optionKeys); return [a, b, c]; }";
    const badClientViolations = scanJsKeysFixture(badClient, clientFile, clientKeys, clientKeys);
    expect(
      badClientViolations.some((e) => e.includes('ui.missing')),
      '自检: client.js 缺失 key 必须报错',
    );
    expect(
      badClientViolations.some((e) => e.includes('禁止动态 t key')),
      '自检: client.js 非 schema 动态 key 必须报错',
    );

    const hostFile = 'bot-glance-dsh-plugin/lib/config-file.js';
    const hostKeys = new Set([
      'host.config.read_failed',
      'host.config.write_failed',
      'host.pets.no_data_dir',
      'validation.integer',
    ]);
    const okHost =
      "function f(locale, resolved) { const a = t(locale, 'host.config.read_failed', { error: 1 }); const b = new LocalizedError('host.config.write_failed'); const c = new LocalizedError(resolved.key ?? 'host.pets.no_data_dir'); return { key: 'validation.integer', a, b, c }; }";
    expect(
      scanJsKeysFixture(okHost, hostFile, hostKeys, hostKeys).length === 0,
      '自检: 宿主字面量 key 引用合法',
    );
    const badHost =
      "function f(locale) { const a = t(locale, 'host.config.missing'); const b = new LocalizedError('host.config.also_missing'); return { key: 'validation.missing', a, b }; }";
    const badHostViolations = scanJsKeysFixture(badHost, hostFile, hostKeys, hostKeys);
    expect(
      badHostViolations.filter((e) => e.includes('不存在于插件语言目录')).length === 3,
      `自检: 宿主缺失 t/LocalizedError/descriptor key 必须报错（实际 ${badHostViolations.length}）`,
    );

    const i18nFile = 'bot-glance-dsh-plugin/lib/i18n.js';
    const i18nSrc = 'function t(locale, key, params) { return key; } function f(locale, key) { return t(locale, key, {}); }';
    expect(
      scanJsKeysFixture(i18nSrc, i18nFile, new Set(), new Set()).length === 0,
      '自检: i18n.js 实现内动态 t 调用跳过',
    );
  }

  if (failures.length > 0) {
    console.error('i18n 自检失败:');
    for (const failure of failures) console.error(`  - ${failure}`);
    process.exitCode = 1;
    return;
  }
  console.log('i18n 自检通过: 词典、schema 元数据、白名单、Rust/JS key 引用与硬编码夹具全部通过');
}

const selfTest = process.argv.includes('--self-test');
if (selfTest) {
  runSelfTests();
} else {
  await runRepositoryCheck();
}
