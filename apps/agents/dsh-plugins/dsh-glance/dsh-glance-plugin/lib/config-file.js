// config.toml 的路径解析、读取、校验与原子写回。

import { randomBytes } from 'node:crypto';
import { chmod, mkdir, open, readFile, rename, unlink } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join } from 'node:path';
import { FLOAT_META, parseToml, serializeToml } from './toml.js';
import {
  SECTION_ORDER,
  configFromDocument,
  schemaEntries,
  validateConfig,
} from './schema.js';

const ENTRIES = schemaEntries();
const KEYS_BY_SECTION = {};
for (const section of SECTION_ORDER) {
  KEYS_BY_SECTION[section] = ENTRIES.filter(entry => entry.section === section).map(entry =>
    entry.key.slice(section.length + 1),
  );
}
const FLOAT_PATHS = ENTRIES.filter(entry => entry.kind === 'float').map(entry => entry.key);

function isPlainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function hasOwn(object, key) {
  return Object.prototype.hasOwnProperty.call(object, key);
}

function defineKey(target, key, value) {
  Object.defineProperty(target, key, {
    value,
    enumerable: true,
    writable: true,
    configurable: true,
  });
}

function copyFloatMeta(source, target) {
  const meta = source[FLOAT_META];
  if (meta instanceof Set) {
    Object.defineProperty(target, FLOAT_META, {
      value: new Set(meta),
      enumerable: false,
      writable: true,
      configurable: true,
    });
  }
}

function cloneValue(value) {
  if (Array.isArray(value)) {
    const clone = value.map(cloneValue);
    copyFloatMeta(value, clone);
    return clone;
  }
  if (isPlainObject(value)) {
    const clone = {};
    for (const key of Object.keys(value)) defineKey(clone, key, cloneValue(value[key]));
    copyFloatMeta(value, clone);
    return clone;
  }
  return value;
}

/**
 * dsh-glance 的配置目录：与 Rust 的 auth::config_dir 同规则，非空绝对 XDG_CONFIG_HOME
 * 优先，其次绝对 HOME/.config；都不存在（或不是绝对路径）就报错，绝不落到随当前目录
 * 漂移的相对路径。
 */
export function resolveConfigDirectory(env = process.env) {
  const xdg = env.XDG_CONFIG_HOME;
  if (typeof xdg === 'string' && xdg.length > 0 && isAbsolute(xdg)) {
    return { ok: true, directory: join(xdg, 'dsh-glance') };
  }
  const home = env.HOME;
  if (typeof home === 'string' && home.length > 0 && isAbsolute(home)) {
    return { ok: true, directory: join(home, '.config', 'dsh-glance') };
  }
  return {
    ok: false,
    message: '未设置可用的 XDG_CONFIG_HOME 或 HOME（需要绝对路径），无法定位 dsh-glance 配置目录',
  };
}

/** 配置文件路径：配置目录下的 `config.toml`。 */
export function resolveConfigPath(env = process.env) {
  const directory = resolveConfigDirectory(env);
  if (!directory.ok) return directory;
  return { ok: true, path: join(directory.directory, 'config.toml') };
}

/**
 * 读取并解析 config.toml。文件不存在时返回空文档（不创建目录或文件）；
 * 读取或 TOML 解析失败返回错误，绝不返回半个文档。
 */
export async function readConfigDocument(path) {
  let contents;
  try {
    contents = await readFile(path, 'utf8');
  } catch (error) {
    if (error && error.code === 'ENOENT') return { ok: true, document: {} };
    return {
      ok: false,
      errors: [{ field: '', message: `无法读取配置文件：${error?.message ?? String(error)}` }],
    };
  }
  try {
    return { ok: true, document: parseToml(contents) };
  } catch (error) {
    return {
      ok: false,
      errors: [{ field: '', message: `TOML 解析失败：${error?.message ?? String(error)}` }],
    };
  }
}

/** GET 用：读取、提取有效配置并完整校验。 */
export async function loadConfigFile(path) {
  const read = await readConfigDocument(path);
  if (!read.ok) return read;
  const extracted = configFromDocument(read.document);
  if (extracted.errors.length > 0) return { ok: false, errors: extracted.errors };
  const errors = validateConfig(extracted.config);
  if (errors.length > 0) return { ok: false, errors };
  return { ok: true, document: read.document, config: extracted.config };
}

export async function atomicWrite(path, contents) {
  const directory = dirname(path);
  // 只有真正保存时才创建目录；新建目录（含中间目录）按 0700 收口。
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const temporary = join(
    directory,
    `${basename(path)}.tmp-${randomBytes(8).toString('hex')}`,
  );
  let handle = null;
  let created = false;
  try {
    handle = await open(temporary, 'wx', 0o600);
    created = true;
    await handle.writeFile(contents, 'utf8');
    await handle.sync();
    await handle.close();
    handle = null;
    await chmod(temporary, 0o600);
    await rename(temporary, path);
    created = false;
    // 目录项落盘尽力而为；失败时文件已经可用，不影响本次保存。
    try {
      const directoryHandle = await open(directory, 'r');
      try {
        await directoryHandle.sync();
      } finally {
        await directoryHandle.close();
      }
    } catch {
      // 忽略目录 fsync 不支持的平台错误
    }
  } catch (error) {
    if (handle !== null) {
      try {
        await handle.close();
      } catch {
        // 已经关闭或关闭失败都交给清理
      }
    }
    if (created) {
      try {
        await unlink(temporary);
      } catch {
        // 临时文件已不在（例如 rename 之后才报错）
      }
    }
    throw error;
  }
}

/**
 * 把已知配置写回文档并原子保存：未知键/未知表原样保留在文档里，
 * 已知字段按 schema 顺序更新；写入走同目录临时文件（wx，0600）再 rename。
 */
export async function saveConfigFile(path, document, config) {
  if (!isPlainObject(document)) throw new Error('配置文件文档顶层必须是表');
  const next = cloneValue(document);
  for (const section of SECTION_ORDER) {
    let table = hasOwn(next, section) ? next[section] : undefined;
    if (!isPlainObject(table)) {
      table = {};
      defineKey(next, section, table);
    }
    for (const name of KEYS_BY_SECTION[section]) {
      defineKey(table, name, config[section][name]);
    }
  }
  const contents = serializeToml(next, {
    preferTables: SECTION_ORDER,
    preferKeys: KEYS_BY_SECTION,
    floatPaths: FLOAT_PATHS,
  });
  await atomicWrite(path, contents);
}
