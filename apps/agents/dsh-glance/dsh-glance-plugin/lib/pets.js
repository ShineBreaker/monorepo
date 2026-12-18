// 在插件宿主侧列出本机 dsh-pet 配置里可选的桌宠（只读，不修改 dsh-pet 文件）。
// 只做“有哪些 id / 名字 / 显示方式”的轻量发现；真正的合并与校验仍以 Rust 侧为准。

import { readdir, readFile, stat } from 'node:fs/promises';
import { isAbsolute, join } from 'node:path';
import { DEFAULT_LOCALE, t } from './i18n.js';

const MAX_PET_ID_LENGTH = 64;
const DISPLAYS = new Set(['both', 'desktop', 'web', 'none']);

/** 由 dsh-glance 直接下载并管理的桌面宠物素材目录（与 Rust 侧同规则）。 */
export function resolveManagedAssetsDirectory(env = process.env) {
  let base;
  if (typeof env.XDG_DATA_HOME === 'string' && env.XDG_DATA_HOME.length > 0 && isAbsolute(env.XDG_DATA_HOME)) {
    base = env.XDG_DATA_HOME;
  } else if (typeof env.HOME === 'string' && env.HOME.length > 0 && isAbsolute(env.HOME)) {
    base = join(env.HOME, '.local', 'share');
  } else {
    return {
      ok: false,
      key: 'host.pets.no_data_dir',
      message: t(DEFAULT_LOCALE, 'host.pets.no_data_dir'),
    };
  }
  return { ok: true, directory: join(base, 'dsh-glance', 'pet-assets') };
}

export function isValidPetId(id) {
  if (typeof id !== 'string') return false;
  if (id === '' || id === '.' || id === '..') return false;
  if (id.length > MAX_PET_ID_LENGTH) return false;
  return !/[/\\:\u0000-\u001f]/.test(id);
}

/** 去掉 JSONC 的行注释、块注释与尾逗号；保持字符串内容不变。解析失败返回 null。 */
export function parseJsonc(text) {
  let out = '';
  let i = 0;
  let inString = false;
  let escaped = false;
  while (i < text.length) {
    const ch = text[i];
    if (inString) {
      out += ch;
      if (escaped) escaped = false;
      else if (ch === '\\') escaped = true;
      else if (ch === '"') inString = false;
      i += 1;
      continue;
    }
    if (ch === '"') {
      inString = true;
      out += ch;
      i += 1;
      continue;
    }
    if (ch === '/' && text[i + 1] === '/') {
      out += ' ';
      i += 2;
      while (i < text.length && text[i] !== '\n' && text[i] !== '\r') i += 1;
      continue;
    }
    if (ch === '/' && text[i + 1] === '*') {
      const end = text.indexOf('*/', i + 2);
      if (end === -1) return null;
      for (const comment of text.slice(i, end + 2)) {
        out += comment === '\n' || comment === '\r' ? comment : ' ';
      }
      i = end + 2;
      continue;
    }
    out += ch;
    i += 1;
  }
  // 去掉字符串之外、紧跟 } 或 ] 的尾逗号。
  let cleaned = '';
  inString = false;
  escaped = false;
  for (let j = 0; j < out.length; j += 1) {
    const ch = out[j];
    if (inString) {
      cleaned += ch;
      if (escaped) escaped = false;
      else if (ch === '\\') escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') {
      inString = true;
      cleaned += ch;
      continue;
    }
    if (ch === ',') {
      let next = j + 1;
      while (next < out.length && /\s/.test(out[next])) next += 1;
      if (out[next] === '}' || out[next] === ']') continue;
    }
    cleaned += ch;
  }
  try {
    const value = JSON.parse(cleaned);
    return value !== null && typeof value === 'object' && !Array.isArray(value) ? value : null;
  } catch {
    return null;
  }
}

function expandHome(value, env) {
  if (typeof value !== 'string' || value.trim() === '') return null;
  const home =
    typeof env.HOME === 'string' && isAbsolute(env.HOME) && env.HOME.length > 0
      ? env.HOME
      : null;
  if (value === '~') return home;
  if (value.startsWith('~/')) return home ? join(home, value.slice(2)) : null;
  return isAbsolute(value) ? value : null;
}

async function isFile(path) {
  try {
    return (await stat(path)).isFile();
  } catch {
    return false;
  }
}

async function isDir(path) {
  try {
    return (await stat(path)).isDirectory();
  } catch {
    return false;
  }
}

async function readJsoncFile(path) {
  try {
    return parseJsonc(await readFile(path, 'utf8'));
  } catch {
    return null;
  }
}

function resolvedHome(config, env) {
  const configured = typeof env.DSH_HOME === 'string' && env.DSH_HOME.trim() !== ''
    ? env.DSH_HOME
    : config?.dsh?.home;
  return expandHome(configured, env);
}

async function isAssetsRoot(root) {
  return (await isFile(join(root, 'config.jsonc'))) && (await isDir(join(root, 'webm')));
}

async function locateAssets(config, env, dshHome) {
  const configured = config?.pet?.assets_dir;
  if (typeof configured === 'string' && configured.trim() !== '') {
    const root = expandHome(configured, env);
    if (!root) return null;
    return (await isAssetsRoot(root)) ? { root, managed: false } : null;
  }
  const managed = resolveManagedAssetsDirectory(env);
  if (managed.ok && (await isAssetsRoot(managed.directory))) {
    return { root: managed.directory, managed: true };
  }
  const profiles = join(dshHome, 'profiles');
  const candidates = [
    join(profiles, 'web', 'node_modules', 'dsh-pet', 'assets'),
    join(profiles, 'desktop', 'node_modules', 'dsh-pet', 'assets'),
  ];
  let entries = [];
  try {
    entries = (await readdir(profiles, { withFileTypes: true }))
      .filter(entry => entry.isDirectory())
      .map(entry => entry.name)
      .sort();
  } catch {
    entries = [];
  }
  for (const profile of entries) {
    const candidate = join(profiles, profile, 'node_modules', 'dsh-pet', 'assets');
    if (!candidates.includes(candidate)) candidates.push(candidate);
  }
  for (const candidate of candidates) {
    if (await isAssetsRoot(candidate)) {
      return { root: candidate, managed: false };
    }
  }
  return null;
}

function normalizePets(rawPets, basePet, source) {
  if (!Array.isArray(rawPets)) return [];
  const out = [];
  for (const item of rawPets) {
    if (item === null || typeof item !== 'object' || Array.isArray(item)) continue;
    const merged = { ...(basePet || {}), ...item };
    const id = merged.id;
    if (!isValidPetId(id)) continue;
    const name =
      typeof merged.name === 'string' && merged.name.trim() !== '' ? merged.name : id;
    const display = DISPLAYS.has(merged.display) ? merged.display : 'both';
    out.push({ id, name, display, source });
  }
  return out;
}

async function petPackFiles(userRoot) {
  const directory = join(userRoot, 'pet');
  let entries;
  try {
    entries = await readdir(directory, { withFileTypes: true });
  } catch {
    return [];
  }
  const byPrefix = new Map();
  const files = entries
    .filter(entry => entry.isFile())
    .map(entry => entry.name)
    .filter(name => name.endsWith('-config.jsonc') || name.endsWith('-config.json'))
    .sort();
  for (const name of files) {
    const prefix = name.endsWith('-config.jsonc')
      ? name.slice(0, -'-config.jsonc'.length)
      : name.slice(0, -'-config.json'.length);
    if (!isValidPetId(prefix)) continue;
    byPrefix.set(prefix, join(directory, name));
  }
  return [...byPrefix.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

/**
 * 列出本机 dsh-pet 配置里的宠物，并单独报告被 display 过滤掉的条目与素材来源。
 * dsh-glance 自己下载管理的素材不读取 dsh-pet 插件的用户层配置，避免旧配置把宠物隐藏。
 */
export async function discoverPetReport(config, env = process.env) {
  const dshHome = resolvedHome(config, env);
  if (!dshHome) return { pets: [], hiddenPets: [], managed: false };
  const located = await locateAssets(config, env, dshHome);
  if (!located) return { pets: [], hiddenPets: [], managed: false };

  const packageConfig = await readJsoncFile(join(located.root, 'config.jsonc'));
  const packagePets = normalizePets(packageConfig?.pets, null, 'main');
  const basePet = packagePets[0] || null;

  const userRoot = located.managed
    ? null
    : typeof env.DSH_PET_DATA_DIR === 'string' && env.DSH_PET_DATA_DIR.trim() !== ''
      ? env.DSH_PET_DATA_DIR
      : join(dshHome, 'dsh-pet');

  let mainSource = packagePets;
  if (userRoot) {
    for (const name of ['main-config.jsonc', 'main-config.json']) {
      const path = join(userRoot, name);
      if (!(await isFile(path))) continue;
      const userConfig = await readJsoncFile(path);
      if (Array.isArray(userConfig?.pets) && userConfig.pets.length > 0) {
        const merged = normalizePets(userConfig.pets, basePet, 'main');
        if (merged.length > 0) mainSource = merged;
      }
      break;
    }
  }

  const seen = new Set();
  const pets = [];
  const hiddenPets = [];
  const push = list => {
    for (const pet of list) {
      if (seen.has(pet.id)) continue;
      seen.add(pet.id);
      if (pet.display === 'desktop' || pet.display === 'both') pets.push(pet);
      else hiddenPets.push(pet);
    }
  };
  push(mainSource);
  if (userRoot) {
    for (const [prefix, path] of await petPackFiles(userRoot)) {
      const packConfig = await readJsoncFile(path);
      if (!packConfig) continue;
      push(normalizePets(packConfig.pets, basePet, prefix));
    }
  }
  return { pets, hiddenPets, managed: located.managed };
}

/**
 * 列出可用于原生桌宠的实例。找不到 dsh-pet、配置损坏或目录不存在时返回 []，
 * 不抛错、不创建任何文件。
 */
export async function discoverPets(config, env = process.env) {
  return (await discoverPetReport(config, env)).pets;
}
