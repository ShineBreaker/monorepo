// 够用的 TOML 子集：只覆盖 dsh-glance 的 config.toml 会出现的标量、数组与表。
// 不支持的语法（内联表、多行字符串、日期、数组表等）一律抛错，调用方据此安全失败，
// 绝不把用户手写的文件写坏。

import { LocalizedError } from './i18n.js';

const BARE_KEY = /^[A-Za-z0-9_-]+$/;
const NUMBER = /^[+-]?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/;
const INTEGER = /^[+-]?\d+$/;

/** 解析出来的浮点数位置：挂在表（键名）或数组（下标）上的非枚举 Symbol。
 *  JavaScript 的 Number 不区分 1 与 1.0，序列化时靠它把原来写成浮点的未知键/数组元素写回浮点。 */
export const FLOAT_META = Symbol('tomlFloatMeta');

class FloatValue {
  constructor(value) {
    this.value = value;
  }
}

function floatMeta(container) {
  let meta = container[FLOAT_META];
  if (!(meta instanceof Set)) {
    meta = new Set();
    Object.defineProperty(container, FLOAT_META, {
      value: meta,
      enumerable: false,
      writable: true,
      configurable: true,
    });
  }
  return meta;
}

function hasOwn(object, key) {
  return Object.prototype.hasOwnProperty.call(object, key);
}

function isTable(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function defineKey(target, key, value) {
  // 用 defineProperty 而不是赋值：键名恰好是 __proto__ 时也只写自己的数据属性。
  Object.defineProperty(target, key, {
    value,
    enumerable: true,
    writable: true,
    configurable: true,
  });
}

function isValueTerminator(character) {
  return (
    character === undefined ||
    character === ' ' ||
    character === '\t' ||
    character === '\n' ||
    character === ',' ||
    character === ']' ||
    character === '#'
  );
}

// TOML 解析底层英文诊断的唯一出处（仅作为外层本地化包装的 detail 参数）。
function parserDiagnostic(code, params = {}) {
  const line = params.line ?? 1;
  const column = params.column ?? 1;
  let detail;
  switch (code) {
    case 'unexpected_character':
      detail = `unexpected character ${params.character} after value`;
      break;
    case 'array_of_tables':
      detail = 'array of tables is not supported';
      break;
    case 'expected_table_header_close':
      detail = 'expected "]" after table header';
      break;
    case 'duplicate_table':
      detail = `duplicate table [${params.path}]`;
      break;
    case 'expected_key':
      detail = 'expected a key';
      break;
    case 'expected_equals':
      detail = 'expected "=" after key';
      break;
    case 'missing_value':
      detail = 'missing value';
      break;
    case 'key_not_table':
      detail = `key ${params.key} is not a table`;
      break;
    case 'duplicate_key':
      detail = `duplicate key ${params.key}`;
      break;
    case 'multiline_string':
      detail = 'multiline strings are not supported';
      break;
    case 'inline_table':
      detail = 'inline tables are not supported';
      break;
    case 'unsupported_value_character':
      detail = `unsupported value starting with ${params.character}`;
      break;
    case 'invalid_number':
      detail = 'invalid number';
      break;
    case 'number_out_of_range':
      detail = 'number is out of range';
      break;
    case 'integer_out_of_range':
      detail = 'integer is out of supported range';
      break;
    case 'expected_basic_string':
      detail = 'expected basic string';
      break;
    case 'unterminated_basic_string':
      detail = 'unterminated basic string';
      break;
    case 'unterminated_escape':
      detail = 'unterminated escape sequence';
      break;
    case 'unsupported_escape':
      detail = `unsupported escape sequence \\${params.escape}`;
      break;
    case 'control_character':
      detail = 'control character in string';
      break;
    case 'invalid_unicode_escape':
      detail = 'invalid unicode escape';
      break;
    case 'invalid_unicode_codepoint':
      detail = 'invalid unicode code point';
      break;
    case 'expected_literal_string':
      detail = 'expected literal string';
      break;
    case 'unterminated_literal_string':
      detail = 'unterminated literal string';
      break;
    case 'expected_array':
      detail = 'expected array';
      break;
    case 'unterminated_array':
      detail = 'unterminated array';
      break;
    case 'array_separator':
      detail = 'expected "," or "]" in array';
      break;
    default:
      detail = code;
      break;
  }
  return `line ${line}, column ${column}: ${detail}`;
}

class TomlParser {
  constructor(text) {
    const withoutBom = text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
    this.text = withoutBom.replace(/\r\n/g, '\n');
    this.pos = 0;
  }

  isEof() {
    return this.pos >= this.text.length;
  }

  peek(offset = 0) {
    return this.text[this.pos + offset];
  }

  fail(code, params = {}) {
    const before = this.text.slice(0, this.pos);
    const line = before.split('\n').length;
    const column = this.pos - before.lastIndexOf('\n');
    throw new Error(parserDiagnostic(code, { ...params, line, column }));
  }

  skipSpaces() {
    while (!this.isEof() && (this.peek() === ' ' || this.peek() === '\t')) this.pos += 1;
  }

  skipComment() {
    if (this.peek() !== '#') return;
    while (!this.isEof() && this.peek() !== '\n') this.pos += 1;
  }

  skipWhitespaceAndComments() {
    for (;;) {
      const character = this.peek();
      if (character === ' ' || character === '\t' || character === '\n') {
        this.pos += 1;
        continue;
      }
      if (character === '#') {
        this.skipComment();
        continue;
      }
      break;
    }
  }

  finishLine() {
    this.skipSpaces();
    if (this.peek() === '#') this.skipComment();
    if (this.isEof()) return;
    if (this.peek() !== '\n') {
      this.fail('unexpected_character', { character: JSON.stringify(this.peek()) });
    }
    this.pos += 1;
  }

  parse() {
    const root = {};
    const explicitTables = new Set();
    let current = root;

    while (!this.isEof()) {
      this.skipWhitespaceAndComments();
      if (this.isEof()) break;
      if (this.peek() === '[') {
        if (this.peek(1) === '[') this.fail('array_of_tables');
        this.pos += 1;
        const path = this.parseKeyPath();
        this.skipSpaces();
        if (this.peek() !== ']') this.fail('expected_table_header_close');
        this.pos += 1;
        this.finishLine();
        const id = path.map(segment => JSON.stringify(segment)).join('.');
        if (explicitTables.has(id)) this.fail('duplicate_table', { path: path.join('.') });
        explicitTables.add(id);
        current = this.tableAt(root, path);
        continue;
      }
      this.parseKeyValue(current);
    }

    return root;
  }

  parseKeyPath() {
    this.skipSpaces();
    const segments = [];
    for (;;) {
      segments.push(this.parseKeySegment());
      this.skipSpaces();
      if (this.peek() === '.') {
        this.pos += 1;
        this.skipSpaces();
        continue;
      }
      break;
    }
    return segments;
  }

  parseKeySegment() {
    const character = this.peek();
    if (character === undefined || character === '\n') this.fail('expected_key');
    if (character === '"') return this.parseBasicString();
    if (character === "'") return this.parseLiteralString();
    const start = this.pos;
    while (!this.isEof() && BARE_KEY.test(this.peek())) this.pos += 1;
    if (this.pos === start) this.fail('expected_key');
    return this.text.slice(start, this.pos);
  }

  parseKeyValue(current) {
    const path = this.parseKeyPath();
    this.skipSpaces();
    if (this.peek() !== '=') this.fail('expected_equals');
    this.pos += 1;
    this.skipSpaces();
    if (this.isEof() || this.peek() === '\n' || this.peek() === '#') {
      this.fail('missing_value');
    }
    const value = this.parseValue();
    this.finishLine();
    this.assign(current, path, value);
  }

  tableAt(root, path) {
    let target = root;
    for (const segment of path) {
      if (hasOwn(target, segment)) {
        target = target[segment];
        if (!isTable(target)) this.fail('key_not_table', { key: JSON.stringify(segment) });
      } else {
        const table = {};
        defineKey(target, segment, table);
        target = table;
      }
    }
    return target;
  }

  assign(current, path, value) {
    let target = current;
    for (let index = 0; index < path.length - 1; index += 1) {
      const segment = path[index];
      if (hasOwn(target, segment)) {
        target = target[segment];
        if (!isTable(target)) this.fail('key_not_table', { key: JSON.stringify(segment) });
      } else {
        const table = {};
        defineKey(target, segment, table);
        target = table;
      }
    }
    const last = path[path.length - 1];
    if (hasOwn(target, last)) this.fail('duplicate_key', { key: JSON.stringify(last) });
    if (value instanceof FloatValue) {
      defineKey(target, last, value.value);
      floatMeta(target).add(last);
    } else {
      defineKey(target, last, value);
    }
  }

  parseValue() {
    const character = this.peek();
    if (character === undefined || character === '\n') this.fail('missing_value');
    if (character === '"') {
      if (this.peek(1) === '"' && this.peek(2) === '"') {
        this.fail('multiline_string');
      }
      return this.parseBasicString();
    }
    if (character === "'") {
      if (this.peek(1) === "'" && this.peek(2) === "'") {
        this.fail('multiline_string');
      }
      return this.parseLiteralString();
    }
    if (character === '[') return this.parseArray();
    if (character === '{') this.fail('inline_table');
    if (this.matchesWord('true')) {
      this.pos += 4;
      return true;
    }
    if (this.matchesWord('false')) {
      this.pos += 5;
      return false;
    }
    if (character === '+' || character === '-' || (character >= '0' && character <= '9')) {
      return this.parseNumber();
    }
    this.fail('unsupported_value_character', { character: JSON.stringify(character) });
  }

  matchesWord(word) {
    if (!this.text.startsWith(word, this.pos)) return false;
    return isValueTerminator(this.text[this.pos + word.length]);
  }

  parseNumber() {
    const match = NUMBER.exec(this.text.slice(this.pos));
    if (match === null) this.fail('invalid_number');
    const token = match[0];
    if (!isValueTerminator(this.text[this.pos + token.length])) this.fail('invalid_number');
    this.pos += token.length;
    const value = Number(token);
    if (token.includes('.') || token.includes('e') || token.includes('E')) {
      if (!Number.isFinite(value)) this.fail('number_out_of_range');
      return new FloatValue(value);
    }
    if (!INTEGER.test(token) || !Number.isSafeInteger(value)) {
      this.fail('integer_out_of_range');
    }
    return value;
  }

  parseBasicString() {
    if (this.peek() !== '"') this.fail('expected_basic_string');
    this.pos += 1;
    let result = '';
    for (;;) {
      if (this.isEof() || this.peek() === '\n') this.fail('unterminated_basic_string');
      const character = this.peek();
      if (character === '"') {
        this.pos += 1;
        return result;
      }
      if (character === '\\') {
        this.pos += 1;
        if (this.isEof()) this.fail('unterminated_escape');
        const escape = this.peek();
        this.pos += 1;
        switch (escape) {
          case '"':
            result += '"';
            break;
          case '\\':
            result += '\\';
            break;
          case 'b':
            result += '\b';
            break;
          case 'f':
            result += '\f';
            break;
          case 'n':
            result += '\n';
            break;
          case 'r':
            result += '\r';
            break;
          case 't':
            result += '\t';
            break;
          case 'u':
            result += this.readUnicodeEscape(4);
            break;
          case 'U':
            result += this.readUnicodeEscape(8);
            break;
          default:
            this.fail('unsupported_escape', { escape });
        }
        continue;
      }
      const code = character.codePointAt(0);
      if ((code < 0x20 && character !== '\t') || code === 0x7f) {
        this.fail('control_character');
      }
      result += character;
      this.pos += 1;
    }
  }

  readUnicodeEscape(length) {
    const hex = this.text.slice(this.pos, this.pos + length);
    if (hex.length !== length || !/^[0-9A-Fa-f]+$/.test(hex)) {
      this.fail('invalid_unicode_escape');
    }
    const codePoint = Number.parseInt(hex, 16);
    if (codePoint > 0x10ffff || (codePoint >= 0xd800 && codePoint <= 0xdfff)) {
      this.fail('invalid_unicode_codepoint');
    }
    this.pos += length;
    return String.fromCodePoint(codePoint);
  }

  parseLiteralString() {
    if (this.peek() !== "'") this.fail('expected_literal_string');
    this.pos += 1;
    let result = '';
    for (;;) {
      if (this.isEof() || this.peek() === '\n') this.fail('unterminated_literal_string');
      const character = this.peek();
      if (character === "'") {
        this.pos += 1;
        return result;
      }
      const code = character.charCodeAt(0);
      if ((code < 0x20 && character !== '\t') || code === 0x7f) {
        this.fail('control_character');
      }
      result += character;
      this.pos += 1;
    }
  }

  parseArray() {
    if (this.peek() !== '[') this.fail('expected_array');
    this.pos += 1;
    const values = [];
    for (;;) {
      this.skipWhitespaceAndComments();
      if (this.isEof()) this.fail('unterminated_array');
      if (this.peek() === ']') {
        this.pos += 1;
        return values;
      }
      const value = this.parseValue();
      if (value instanceof FloatValue) {
        floatMeta(values).add(values.length);
        values.push(value.value);
      } else {
        values.push(value);
      }
      this.skipWhitespaceAndComments();
      const character = this.peek();
      if (character === ',') {
        this.pos += 1;
        continue;
      }
      if (character === ']') {
        this.pos += 1;
        return values;
      }
      this.fail('array_separator');
    }
  }
}

export function parseToml(text) {
  if (typeof text !== 'string') throw new LocalizedError('toml.content_must_be_string');
  return new TomlParser(text).parse();
}

function quoteString(value) {
  let result = '"';
  for (const character of value) {
    const code = character.codePointAt(0);
    switch (character) {
      case '\\':
        result += '\\\\';
        break;
      case '"':
        result += '\\"';
        break;
      case '\b':
        result += '\\b';
        break;
      case '\f':
        result += '\\f';
        break;
      case '\n':
        result += '\\n';
        break;
      case '\r':
        result += '\\r';
        break;
      case '\t':
        result += '\\t';
        break;
      default:
        if (code < 0x20 || code === 0x7f) {
          result += `\\u${code.toString(16).padStart(4, '0')}`;
        } else {
          result += character;
        }
    }
  }
  return `${result}"`;
}

function formatKey(key) {
  if (typeof key !== 'string') throw new LocalizedError('toml.key_must_be_string');
  if (key.length > 0 && BARE_KEY.test(key)) return key;
  return quoteString(key);
}

function formatFloat(value) {
  if (Object.is(value, -0)) return '-0.0';
  const text = String(value);
  if (text.includes('.') || text.includes('e') || text.includes('E')) return text;
  return `${text}.0`;
}

function formatValue(value, forceFloat) {
  if (typeof value === 'string') return quoteString(value);
  if (typeof value === 'boolean') return value ? 'true' : 'false';
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) throw new LocalizedError('toml.non_finite_number');
    if (forceFloat) return formatFloat(value);
    if (Number.isInteger(value)) {
      if (!Number.isSafeInteger(value)) throw new LocalizedError('toml.integer_out_of_range');
      return String(value);
    }
    return formatFloat(value);
  }
  if (Array.isArray(value)) {
    const floats = value[FLOAT_META] instanceof Set ? value[FLOAT_META] : null;
    return `[${value
      .map((item, index) => formatValue(item, floats?.has(index) ?? false))
      .join(', ')}]`;
  }
  throw new LocalizedError('toml.unsupported_value_type', {
    type: value === null ? 'null' : typeof value,
  });
}

function orderedKeys(keys, preferred) {
  const seen = new Set();
  const result = [];
  for (const key of preferred) {
    if (keys.includes(key) && !seen.has(key)) {
      result.push(key);
      seen.add(key);
    }
  }
  for (const key of keys) {
    if (!seen.has(key)) result.push(key);
  }
  return result;
}

/**
 * 把解析后的文档写回 TOML 文本。
 * options.preferTables 指定顶层表的优先顺序；options.preferKeys 按表路径（如 "widget"）
 * 指定键的优先顺序；options.floatPaths 中的键即使数值是整数也按浮点输出（1.0 而非 1），
 * 否则 Rust 的 f64 反序列化会把整数拒绝。
 */
export function serializeToml(document, options = {}) {
  if (!isTable(document)) throw new LocalizedError('toml.document_root_table');
  const preferTables = options.preferTables ?? [];
  const preferKeys = options.preferKeys ?? {};
  const floatPaths = new Set(options.floatPaths ?? []);
  const sections = [];

  function writeTable(table, path, isRoot) {
    const pathKey = path.join('.');
    const keys = Object.keys(table);
    let ordered;
    if (isRoot) {
      const scalarKeys = [];
      const tableKeys = [];
      for (const key of keys) {
        if (isTable(table[key])) tableKeys.push(key);
        else scalarKeys.push(key);
      }
      const preferredTables = preferTables.filter(key => tableKeys.includes(key));
      const remainingTables = tableKeys.filter(key => !preferredTables.includes(key));
      ordered = [...scalarKeys, ...preferredTables, ...remainingTables];
    } else {
      ordered = orderedKeys(keys, preferKeys[pathKey] ?? []);
    }

    const scalarLines = [];
    const nestedTables = [];
    const floatKeys = table[FLOAT_META] instanceof Set ? table[FLOAT_META] : null;
    for (const key of ordered) {
      const value = table[key];
      if (isTable(value)) {
        nestedTables.push([key, value]);
        continue;
      }
      const fullPath = pathKey === '' ? key : `${pathKey}.${key}`;
      scalarLines.push(
        `${formatKey(key)} = ${formatValue(
          value,
          floatPaths.has(fullPath) || (floatKeys?.has(key) ?? false),
        )}`,
      );
    }

    if (scalarLines.length > 0) {
      if (isRoot) sections.push(scalarLines);
      else sections.push([`[${path.map(formatKey).join('.')}]`, ...scalarLines]);
    } else if (!isRoot && nestedTables.length === 0) {
      // 未知的空表（[alpha] 下面什么都没有）也要原样写回，不能静默丢掉。
      sections.push([`[${path.map(formatKey).join('.')}]`]);
    }
    for (const [key, value] of nestedTables) {
      writeTable(value, [...path, key], false);
    }
  }

  writeTable(document, [], true);
  if (sections.length === 0) return '';
  return `${sections.map(lines => lines.join('\n')).join('\n\n')}\n`;
}
