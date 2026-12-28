#!/usr/bin/env node
// 统一驱动协议客户端只有一份实现：`plugins/shared/bot-glance-driver-client.mjs`。
// 两个插件安装位置互不可见（Alma 按目录安装、DSH 按包安装），各自持有一份逐字节副本；
// 本脚本强制三份文件一致，避免协议在某一侧悄悄漂移。
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const CANONICAL = 'plugins/shared/bot-glance-driver-client.mjs';
const COPIES = [
  'plugins/bot-glance-alma-plugin/driver-client.mjs',
  'plugins/bot-glance-dsh-plugin/lib/driver-client.mjs',
];

const canonical = await readFile(path.join(ROOT, CANONICAL), 'utf8');
let failed = false;
for (const copy of COPIES) {
  let text;
  try {
    text = await readFile(path.join(ROOT, copy), 'utf8');
  } catch (error) {
    console.error(`${copy}: cannot be read (${error.code ?? error.message})`);
    failed = true;
    continue;
  }
  if (text !== canonical) {
    console.error(
      `${copy}: differs from ${CANONICAL}; copy the canonical file over it instead of editing in place`,
    );
    failed = true;
  }
}

// 两个插件都必须真的引用自己目录里的那份客户端，避免出现没接线的死副本。
const IMPORTS = [
  ['plugins/bot-glance-alma-plugin/main.ts', './driver-client.mjs'],
  ['plugins/bot-glance-dsh-plugin/lib/index.js', './driver-client.mjs'],
];
for (const [file, specifier] of IMPORTS) {
  const text = await readFile(path.join(ROOT, file), 'utf8');
  if (!text.includes(`from '${specifier}'`)) {
    console.error(`${file}: must import the unified client via '${specifier}'`);
    failed = true;
  }
}

// 打包与 Guix 安装都从 plugins/shared 的同一份源文件取，不再依赖插件目录里的副本。
const PACKAGING = [
  ['packaging/stage.sh', 2],
  ['../../../modules/monorepo/packages/bot-glance.scm', 2],
];
for (const [file, expected] of PACKAGING) {
  const text = await readFile(path.join(ROOT, file), 'utf8');
  const count = text.split(CANONICAL).length - 1;
  if (count !== expected) {
    console.error(
      `${file}: expected ${expected} installs from ${CANONICAL}, found ${count}`,
    );
    failed = true;
  }
}

if (failed) process.exit(1);
console.log(`driver client: ${COPIES.length + 1} files in sync`);
