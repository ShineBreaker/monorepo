// 在插件宿主侧列出本机 dsh-pet 配置里可选的桌宠（只读，不修改 dsh-pet 文件）。
// 只做“有哪些 id / 名字 / 显示方式”的轻量发现；真正的合并与校验仍以 Rust 侧为准。

import { readdir, readFile, stat } from 'node:fs/promises';
import { isAbsolute, join } from 'node:path';

const MAX_PET_ID_LENGTH = 64;
const DISPLAYS = new Set(['both', 'desktop', 'web', 'none']);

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

async function locateAssets(config, env, dshHome) {
  const configured = config?.pet?.assets_dir;
  if (typeof configured === 'string' && configured.trim() !== '') {
    const root = expandHome(configured, env);
    if (!root) return null;
    return (await isFile(join(root, 'config.jsonc'))) && (await isDir(join(root, 'webm')))
      ? root
      : null;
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
    if ((await isFile(join(candidate, 'config.jsonc'))) && (await isDir(join(candidate, 'webm')))) {
      return candidate;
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
 * 列出可用于原生桌宠的实例。找不到 dsh-pet、配置损坏或目录不存在时返回 []，
 * 不抛错、不创建任何文件。
 */
export async function discoverPets(config, env = process.env) {
  const dshHome = resolvedHome(config, env);
  if (!dshHome) return [];
  const assetsRoot = await locateAssets(config, env, dshHome);
  if (!assetsRoot) return [];

  const packageConfig = await readJsoncFile(join(assetsRoot, 'config.jsonc'));
  const packagePets = normalizePets(packageConfig?.pets, null, 'main');
  const basePet = packagePets[0] || null;

  const userRoot =
    typeof env.DSH_PET_DATA_DIR === 'string' && env.DSH_PET_DATA_DIR.trim() !== ''
      ? env.DSH_PET_DATA_DIR
      : join(dshHome, 'dsh-pet');

  let mainSource = packagePets;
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

  const seen = new Set();
  const pets = [];
  const push = list => {
    for (const pet of list) {
      if (seen.has(pet.id)) continue;
      seen.add(pet.id);
      if (pet.display === 'desktop' || pet.display === 'both') pets.push(pet);
    }
  };
  push(mainSource);
  for (const [prefix, path] of await petPackFiles(userRoot)) {
    const packConfig = await readJsoncFile(path);
    if (!packConfig) continue;
    push(normalizePets(packConfig.pets, basePet, prefix));
  }
  return pets;
}
