// dsh-glance 版本号与发布辅助脚本：唯一事实源为 Cargo.toml 的 [package].version。
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?$/;
const files = {
  cargo: join(ROOT, 'Cargo.toml'),
  plugin: join(ROOT, 'plugins', 'dsh-glance-plugin', 'package.json'),
  dsbotPlugin: join(ROOT, 'plugins', 'dsh-glance-dsbot-plugin', 'package.json'),
  lock: join(ROOT, 'Cargo.lock'),
  changelog: join(ROOT, 'CHANGELOG.md'),
};

function fail(message) {
  console.error(`release: ${message}`);
  process.exit(1);
}
function assertSemver(version, source) {
  if (!SEMVER.test(version)) fail(`${source} 的版本 "${version}" 不是合法的 SemVer`);
}
function readCargoVersion() {
  const match = /^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m.exec(readFileSync(files.cargo, 'utf8'));
  if (!match) fail('Cargo.toml 的 [package] 缺少 version');
  return match[1];
}
function readLockVersion(name) {
  const source = readFileSync(files.lock, 'utf8');
  const match = new RegExp(`\\[\\[package\\]\\]\\nname = "${name}"\\nversion = "([^"]+)"`).exec(source);
  if (!match) fail(`Cargo.lock 缺少 ${name} 包条目`);
  return match[1];
}
function checkVersions() {
  const versions = {
    'Cargo.toml': readCargoVersion(),
    'plugins/dsh-glance-plugin/package.json': JSON.parse(readFileSync(files.plugin, 'utf8')).version,
    'plugins/dsh-glance-dsbot-plugin/package.json': JSON.parse(readFileSync(files.dsbotPlugin, 'utf8')).version,
    'Cargo.lock (dsh-glance)': readLockVersion('dsh-glance'),
  };
  for (const [source, version] of Object.entries(versions)) assertSemver(version, source);
  const expected = versions['Cargo.toml'];
  for (const [source, version] of Object.entries(versions)) {
    if (version !== expected) fail(`版本号不一致：Cargo.toml=${expected}，${source}=${version}`);
  }
  return expected;
}
function tagToVersion(tag) {
  if (!tag || !tag.startsWith('v')) fail(`tag "${tag}" 必须以 v 开头`);
  const version = tag.slice(1);
  assertSemver(version, `tag ${tag}`);
  return version;
}
function changelogSection(version, { requiredDate = false } = {}) {
  const source = readFileSync(files.changelog, 'utf8');
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = new RegExp(`^## \\[${escaped}\\](?: - (\\d{4}-\\d{2}-\\d{2}))?\\s*$`, 'm').exec(source);
  if (!match) fail(`CHANGELOG.md 缺少 [${version}] 段`);
  if (requiredDate && !match[1]) fail(`CHANGELOG.md 的 [${version}] 缺少发布日期`);
  const start = match.index + match[0].length;
  const rest = source.slice(start);
  const next = /^## \[/m.exec(rest);
  const body = (next ? rest.slice(0, next.index) : rest).trim();
  if (!body) fail(`CHANGELOG.md 的 [${version}] 段没有内容`);
  return body;
}
function updateFile(path, transform) {
  const before = readFileSync(path, 'utf8');
  const after = transform(before);
  if (after === before) fail(`未能更新 ${path}`);
  writeFileSync(path, after);
}
function bump(version) {
  assertSemver(version, '参数');
  updateFile(files.cargo, (source) =>
    source.replace(/(\[package\][\s\S]*?^version\s*=\s*")[^"]+(")/m, `$1${version}$2`),
  );
  for (const path of [files.plugin, files.dsbotPlugin]) {
    updateFile(path, (source) => {
      const json = JSON.parse(source);
      json.version = version;
      return `${JSON.stringify(json, null, 2)}\n`;
    });
  }
  updateFile(files.lock, (source) =>
    source.replace(/(\[\[package\]\]\nname = "dsh-glance"\nversion = ")[^"]+(")/, `$1${version}$2`),
  );
  console.log(`已将 Cargo.toml、两个插件 package.json 与 Cargo.lock 更新为 ${version}`);
}
function parseArgs(argv) {
  const [command, ...args] = argv;
  if (command === 'check') {
    let tag = null;
    for (let index = 0; index < args.length; index += 1) {
      if (args[index] === '--tag') { tag = args[index + 1]; index += 1; }
      else if (args[index].startsWith('--tag=')) tag = args[index].slice('--tag='.length);
      else fail(`未知参数 ${args[index]}`);
    }
    if (tag) { checkVersions(); const tv = tagToVersion(tag); if (tv !== readCargoVersion()) fail(`tag ${tag} 与版本号不一致`); changelogSection(tv, { requiredDate: !tv.includes('-') }); console.log(`版本、tag 与 CHANGELOG 一致：${tag}`); }
    else console.log(`版本一致：${checkVersions()}`);
    return;
  }
  if (command === 'bump') { if (args.length !== 1) fail('用法：node scripts/release.mjs bump <X.Y.Z[-pre]>'); bump(args[0]); return; }
  if (command === 'notes') { if (args.length !== 1) fail('用法：node scripts/release.mjs notes <vX.Y.Z[-pre]>'); const version = tagToVersion(args[0]); console.log(changelogSection(version, { requiredDate: !version.includes('-') })); return; }
  fail('用法：release.mjs <check|bump|notes> ...');
}
parseArgs(process.argv.slice(2));
