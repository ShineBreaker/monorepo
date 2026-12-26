// 防回归检查：校验 zh-CN / en 字典对齐、占位符一致、Rust 源码 key 引用存在且无未用 key，
// 并阻止测试模块之外新增未登记的硬编码中文界面文案。零第三方依赖。
// 用法：node scripts/check-i18n.mjs [--self-test]
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const LOCALES = ['zh-CN', 'en'];
const GROUPS = [
  { name: 'core', prefix: 'core.' },
  { name: 'tui', prefix: 'tui.' },
];
const KEY_PATTERN = /^[a-z0-9_]+(\.[a-z0-9_]+)+$/;
const PLACEHOLDER_NAME = /^[a-z0-9_]+$/;
const HAN = /\p{Script=Han}/u;
// 这些 key 只用于验证缺失 key 的渲染行为，不应出现在字典里。
const MISSING_KEY_FIXTURES = new Set(['core.missing', 'core.missing.key']);

function fail(label, errors) {
  console.error(`${label}:\n${errors.map((error) => `  - ${error}`).join('\n')}`);
  process.exit(1);
}

function placeholdersOf(template) {
  const found = new Set();
  const re = /\{([^{}]*)\}/g;
  let match;
  while ((match = re.exec(template)) !== null) found.add(match[1]);
  return found;
}

function sameSet(left, right) {
  return left.size === right.size && [...left].every((value) => right.has(value));
}

function parseLocaleText(text, label, errors) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    errors.push(`${label}: JSON 解析失败：${error.message}`);
    return new Map();
  }
  if (parsed === null || Array.isArray(parsed) || typeof parsed !== 'object') {
    errors.push(`${label}: 顶层必须是 JSON 对象`);
    return new Map();
  }
  // JSON.parse 会静默覆盖重复 key；扫描顶层键发现重复项。
  const seen = new Set();
  for (const line of text.split('\n')) {
    for (const match of line.matchAll(/(?:^|[{,]\s*)"((?:[^"\\]|\\.)+)"\s*:/g)) {
      const key = JSON.parse(`"${match[1]}"`);
      if (seen.has(key)) errors.push(`${label}: 重复 key ${key}`);
      seen.add(key);
    }
  }
  const entries = new Map();
  for (const [key, value] of Object.entries(parsed)) {
    if (!KEY_PATTERN.test(key)) errors.push(`${label}: key 不合规 ${JSON.stringify(key)}`);
    if (typeof value !== 'string' || value.trim() === '') {
      errors.push(`${label}: ${key} 的值必须是非空字符串`);
      continue;
    }
    const invalidPlaceholder = [...placeholdersOf(value)].find(
      (name) => !PLACEHOLDER_NAME.test(name),
    );
    if (invalidPlaceholder !== undefined) {
      errors.push(`${label}: ${key} 的占位符 {${invalidPlaceholder}} 不合规`);
    }
    entries.set(key, value);
  }
  return entries;
}

function validateDictionaries(dictionaryFiles) {
  const errors = [];
  const catalogs = [];
  for (const locale of LOCALES) {
    const all = new Map();
    for (const group of GROUPS) {
      const path = dictionaryFiles(locale, group.name);
      if (!existsSync(path)) {
        errors.push(`${locale}/${group.name}: 缺少字典文件 ${relative(ROOT, path)}`);
        continue;
      }
      const entries = parseLocaleText(
        readFileSync(path, 'utf8'),
        `${locale}/${group.name}`,
        errors,
      );
      for (const [key, value] of entries) {
        if (!key.startsWith(group.prefix)) {
          errors.push(`${locale}/${group.name}: key ${key} 必须以 ${group.prefix} 开头`);
        }
        if (all.has(key)) errors.push(`${locale}/${group.name}: key ${key} 跨组重复`);
        all.set(key, value);
      }
    }
    catalogs.push(all);
  }
  const [zh, en] = catalogs;
  if (!zh || !en) return { catalogs, errors };
  for (const key of zh.keys()) {
    if (!en.has(key)) errors.push(`en 缺少 key ${key}`);
  }
  for (const key of en.keys()) {
    if (!zh.has(key)) errors.push(`zh-CN 缺少 key ${key}`);
  }
  for (const [key, zhValue] of zh) {
    const enValue = en.get(key);
    if (enValue === undefined) continue;
    if (!sameSet(placeholdersOf(zhValue), placeholdersOf(enValue))) {
      errors.push(`${key}: zh-CN 与 en 的占位符集合不一致`);
    }
  }
  return { catalogs, errors };
}

function walkRust(directory, out = []) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) walkRust(path, out);
    else if (entry.isFile() && path.endsWith('.rs')) out.push(path);
  }
  return out;
}

function referencedKeys(source) {
  const keys = new Set();
  const patterns = [
    /(?:i18n::)?\bt_args\s*\(\s*"([^"]+)"/g,
    /(?:i18n::)?\bt\s*\(\s*"([^"]+)"/g,
    /\bt_args_in\s*\(\s*[^,]+,\s*"([^"]+)"/g,
    /\bt_in\s*\(\s*[^,]+,\s*"([^"]+)"/g,
    /LocalizedMessage::new\s*\(\s*"([^"]+)"/g,
  ];
  for (const pattern of patterns) {
    for (const match of source.matchAll(pattern)) keys.add(match[1]);
  }
  return keys;
}

// 去掉注释、属性与字符串字面量，返回非测试模块中出现的字符串字面量（含行号）。
function scanCodeStrings(source) {
  const strings = [];
  let i = 0;
  let line = 1;
  let testDepth = 0;
  const stack = [];
  const countLines = (from, to) => {
    for (let index = from; index < to; index += 1) if (source[index] === '\n') line += 1;
  };

  while (i < source.length) {
    if (source.startsWith('//', i)) {
      const newline = source.indexOf('\n', i);
      if (newline < 0) break;
      i = newline;
      continue;
    }
    if (source.startsWith('/*', i)) {
      const start = i;
      let depth = 1;
      i += 2;
      while (i < source.length && depth > 0) {
        if (source.startsWith('/*', i)) {
          depth += 1;
          i += 2;
        } else if (source.startsWith('*/', i)) {
          depth -= 1;
          i += 2;
        } else {
          i += 1;
        }
      }
      countLines(start, i);
      continue;
    }
    if (source[i] === '#' && source[i + 1] === '[') {
      // 跳过整个属性（例如 #[allow(dead_code, reason = "...")]）里的字符串。
      const start = i;
      let depth = 1;
      i += 2;
      while (i < source.length && depth > 0) {
        if (source[i] === '"') {
          i += 1;
          while (i < source.length) {
            if (source[i] === '\\') i += 2;
            else if (source[i] === '"') {
              i += 1;
              break;
            } else i += 1;
          }
          continue;
        }
        if (source[i] === '[') depth += 1;
        else if (source[i] === ']') depth -= 1;
        i += 1;
      }
      countLines(start, i);
      continue;
    }
    if (source[i] === 'r' && /^r(#*)"/.test(source.slice(i, i + 16))) {
      const previous = i > 0 ? source[i - 1] : '';
      if (!/[A-Za-z0-9_]/.test(previous)) {
        const match = /^r(#*)"/.exec(source.slice(i, i + 16));
        const terminator = `"${match[1]}`;
        const start = i;
        const contentStart = i + match[0].length;
        const end = source.indexOf(terminator, contentStart);
        const stop = end < 0 ? source.length : end + terminator.length;
        if (testDepth === 0) {
          strings.push({ line, value: source.slice(contentStart, end < 0 ? source.length : end) });
        }
        countLines(start, stop);
        i = stop;
        continue;
      }
    }
    if (source[i] === '"') {
      const start = i;
      let value = '';
      i += 1;
      while (i < source.length) {
        const character = source[i];
        if (character === '\\') {
          value += source[i + 1] ?? '';
          i += 2;
          continue;
        }
        if (character === '"') {
          i += 1;
          break;
        }
        value += character;
        i += 1;
      }
      countLines(start, i);
      if (testDepth === 0) strings.push({ line, value });
      continue;
    }
    if (source[i] === "'" && source[i + 2] === "'" && source[i + 1] !== '\\') {
      i += 3;
      continue;
    }
    if (source.startsWith('mod tests', i)) {
      const previous = i > 0 ? source[i - 1] : '';
      if (!/[A-Za-z0-9_]/.test(previous)) {
        const brace = source.indexOf('{', i);
        if (brace >= 0) {
          stack.push({ closesTest: true });
          testDepth += 1;
          i = brace + 1;
          continue;
        }
      }
    }
    if (source[i] === '{') stack.push({ closesTest: false });
    else if (source[i] === '}') {
      const top = stack.pop();
      if (top?.closesTest) testDepth = Math.max(0, testDepth - 1);
    }
    if (source[i] === '\n') line += 1;
    i += 1;
  }
  return strings;
}

function validateSources(sourceFiles, catalogs, allowlist) {
  const errors = [];
  const used = new Set();
  const allow = new Set(allowlist.map((entry) => `${entry.file}::${entry.literal}`));
  for (const path of sourceFiles) {
    const file = relative(ROOT, path).split('\\').join('/');
    const source = readFileSync(path, 'utf8');
    for (const key of referencedKeys(source)) {
      if (MISSING_KEY_FIXTURES.has(key)) continue;
      used.add(key);
      if (!catalogs[0].has(key)) errors.push(`${file}: 源码引用了不存在的 key ${key}`);
    }
    for (const { line, value } of scanCodeStrings(source)) {
      if (!HAN.test(value)) continue;
      if (allow.has(`${file}::${value}`)) continue;
      errors.push(`${file}:${line}: 疑似硬编码中文文案 ${JSON.stringify(value)}`);
    }
  }
  for (const key of catalogs[0].keys()) {
    if (!used.has(key)) errors.push(`字典 key 未被源码引用：${key}`);
  }
  return errors;
}

const defaultFiles = (locale, group) =>
  join(ROOT, 'src', 'i18n', 'locales', locale, `${group}.json`);

function run() {
  const allowlistPath = join(ROOT, 'scripts', 'i18n-allowlist.json');
  const allowlist = existsSync(allowlistPath)
    ? JSON.parse(readFileSync(allowlistPath, 'utf8')).entries
    : [];
  const { catalogs, errors: dictErrors } = validateDictionaries(defaultFiles);
  if (dictErrors.length > 0) fail('i18n 字典校验失败', dictErrors);
  const sourceFiles = walkRust(join(ROOT, 'src')).sort();
  const sourceErrors = validateSources(sourceFiles, catalogs, allowlist);
  if (sourceErrors.length > 0) fail('i18n 源码校验失败', sourceErrors);
  console.log(
    `i18n 校验通过：2 个语言 × ${GROUPS.length} 组，共 ${catalogs[0].size} 个 key，${sourceFiles.length} 个 Rust 文件`,
  );
}

function selfTest() {
  const errors = [];
  const zh = parseLocaleText('{"core.a.b":"甲 {x}","core.a.c":"乙"}', 'zh', errors);
  const en = parseLocaleText('{"core.a.b":"A {x}","core.a.c":"B"}', 'en', errors);
  if (errors.length > 0) throw new Error(`i18n 自测失败：合法字典被拒绝：${errors.join('; ')}`);
  if (!sameSet(placeholdersOf(zh.get('core.a.b')), placeholdersOf(en.get('core.a.b')))) {
    throw new Error('i18n 自测失败：占位符提取失效');
  }
  const bad = [];
  parseLocaleText('{"core.a.b":"甲","core.a.b":"乙"}', 'dup', bad);
  parseLocaleText('{"core.a.b":"  "}', 'empty', bad);
  parseLocaleText('{"core.a.b":"{Bad}","core.a.c":1}', 'bad', bad);
  for (const needle of ['重复 key', '非空字符串', '不合规']) {
    if (!bad.some((error) => error.includes(needle))) {
      throw new Error(`i18n 自测失败：未检测 ${needle}`);
    }
  }
  const keys = referencedKeys('i18n::t("tui.k"); LocalizedMessage::new("core.a.b")');
  if (!keys.has('tui.k') || !keys.has('core.a.b')) {
    throw new Error('i18n 自测失败：key 提取失效');
  }
  const sample = [
    'fn a(){ let x = "中文"; let y = r#"说明"#; }',
    '#[allow(dead_code, reason = "中文理由")] fn b(){}',
    'mod tests { fn t(){ let _ = "测试中文"; } }',
    'fn c(){ let _ = "后续中文"; }',
  ].join('\n');
  const scanned = scanCodeStrings(sample).map((item) => item.value);
  if (JSON.stringify(scanned) !== JSON.stringify(['中文', '说明', '后续中文'])) {
    throw new Error(`i18n 自测失败：硬编码扫描结果异常 ${JSON.stringify(scanned)}`);
  }
  console.log('i18n 自测通过：字典对齐、重复 key、占位符、引用提取与硬编码守卫');
}

if (process.argv.includes('--self-test')) selfTest();
else run();

export { parseLocaleText, placeholdersOf, referencedKeys, scanCodeStrings, validateDictionaries };
