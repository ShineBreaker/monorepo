// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const https = require('node:https');
const { spawnSync } = require('node:child_process');

const { version: VERSION } = require(path.join(__dirname, '..', 'package.json'));

const SUPPORTED = {
  'linux-x64': { name: 'linux-x64', ext: '' },
  'linux-arm64': { name: 'linux-arm64', ext: '' },
  'darwin-x64': { name: 'darwin-x64', ext: '' },
  'darwin-arm64': { name: 'darwin-arm64', ext: '' },
  'win32-x64': { name: 'win32-x64', ext: '.exe' },
};

function releaseUrl(name) {
  return `https://github.com/ShineBreaker/monorepo/releases/download/agenote-v${VERSION}/${name}`;
}

function cacheRoot() {
  if (process.env.AGENOTE_NPM_CACHE) return process.env.AGENOTE_NPM_CACHE;
  if (process.env.XDG_CACHE_HOME) return process.env.XDG_CACHE_HOME;
  if (process.platform === 'darwin') return path.join(os.homedir(), 'Library', 'Caches');
  if (process.platform === 'win32') {
    return process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local');
  }
  return path.join(os.homedir(), '.cache');
}

function binaryPath(platformKey, assetName) {
  return path.join(cacheRoot(), 'agenote', 'npm', VERSION, platformKey, assetName);
}

function get(url, redirects = 0) {
  return new Promise((resolve, reject) => {
    const request = https.get(url, { headers: { 'User-Agent': `agenote-npm/${VERSION}` } }, (response) => {
      if (response.statusCode >= 300 && response.statusCode < 400 && response.headers.location) {
        response.resume();
        if (redirects >= 5) {
          reject(new Error(`too many redirects fetching ${url}`));
          return;
        }
        resolve(get(new URL(response.headers.location, url).toString(), redirects + 1));
        return;
      }
      if (response.statusCode !== 200) {
        response.resume();
        reject(new Error(`HTTP ${response.statusCode} fetching ${url}`));
        return;
      }
      const chunks = [];
      response.on('data', (chunk) => chunks.push(chunk));
      response.on('end', () => resolve(Buffer.concat(chunks)));
      response.on('error', reject);
    });
    request.on('error', reject);
    request.setTimeout(120000, () => request.destroy(new Error(`timeout fetching ${url}`)));
  });
}

function parseChecksum(text, filename) {
  for (const line of text.split(/\r?\n/)) {
    const match = /^([0-9a-fA-F]{64})\s+\*?(.+?)\s*$/.exec(line.trim());
    if (match && match[2] === filename) return match[1].toLowerCase();
  }
  return null;
}

async function ensureBinary(platformKey, assetName) {
  const target = binaryPath(platformKey, assetName);
  if (fs.existsSync(target)) return target;

  const sumsUrl = releaseUrl('SHA256SUMS');
  const sums = (await get(sumsUrl)).toString('utf8');
  const expected = parseChecksum(sums, assetName);
  if (!expected) {
    throw new Error(`SHA256SUMS 中没有 ${assetName}`);
  }

  const assetUrl = releaseUrl(assetName);
  console.error(`agenote: downloading ${assetName} from ${releaseUrl(assetName)}`);
  const data = await get(assetUrl);
  const actual = crypto.createHash('sha256').update(data).digest('hex');
  if (actual !== expected) {
    throw new Error(`sha256 校验失败：${assetName}（期望 ${expected}，实际 ${actual}）`);
  }

  fs.mkdirSync(path.dirname(target), { recursive: true });
  const temp = `${target}.tmp-${process.pid}`;
  fs.writeFileSync(temp, data, { mode: 0o755 });
  fs.chmodSync(temp, 0o755);
  fs.renameSync(temp, target);
  return target;
}

async function main(entry) {
  const platformKey = `${process.platform}-${process.arch}`;
  const info = SUPPORTED[platformKey];
  if (!info) {
    throw new Error(`不支持的平台 ${platformKey}（支持：${Object.keys(SUPPORTED).join(', ')}）`);
  }

  const assetName = `agenote-${VERSION}-${info.name}${info.ext}`;
  const executable = await ensureBinary(platformKey, assetName);
  const result = spawnSync(executable, process.argv.slice(2), {
    stdio: 'inherit',
    env: { ...process.env, AGENOTE_NPM_ENTRY: entry },
  });
  if (result.error) throw result.error;
  if (result.signal) {
    const code = result.signal === 'SIGINT' ? 130 : result.signal === 'SIGTERM' ? 143 : 1;
    process.exit(code);
  }
  process.exit(result.status === null ? 1 : result.status);
}

function run(entry) {
  main(entry).catch((error) => {
    console.error(`agenote: ${error.message}`);
    process.exit(1);
  });
}

module.exports = { run, parseChecksum };
