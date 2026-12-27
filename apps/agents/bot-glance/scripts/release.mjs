// 版本号与发布辅助脚本：唯一事实源为 Workspace 根 Cargo.toml 的 [workspace.package].version。
// 用法：
//   node scripts/release.mjs check [--tag vX.Y.Z]
//   node scripts/release.mjs bump <X.Y.Z[-pre]>
//   node scripts/release.mjs notes <vX.Y.Z[-pre]>
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
// 只接受无 build metadata 的 SemVer：预发布后缀用于 rc 等 tag，打包脚本可稳定映射。
const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?$/;

const files = {
  cargo: join(ROOT, 'Cargo.toml'),
  plugin: join(ROOT, 'plugins', 'bot-glance-dsh-plugin', 'package.json'),
  dsbotPlugin: join(ROOT, 'plugins', 'bot-glance-dsbot-plugin', 'package.json'),
  almaPlugin: join(ROOT, 'plugins', 'bot-glance-alma-plugin', 'manifest.json'),
  lock: join(ROOT, 'Cargo.lock'),
  changelog: join(ROOT, 'CHANGELOG.md'),
};

function fail(message) {
  console.error(`release: ${message}`);
  process.exit(1);
}

function assertSemver(version, source) {
  if (!SEMVER.test(version)) {
    fail(`${source} 的版本 "${version}" 不是合法的 SemVer（不接受 build metadata）`);
  }
}

function readCargoVersion() {
  const lines = readFileSync(files.cargo, 'utf8').split('\n');
  const workspaceStart = lines.indexOf('[workspace.package]');
  if (workspaceStart < 0) fail('Cargo.toml 缺少 [workspace.package] 段');
  for (const line of lines.slice(workspaceStart + 1)) {
    if (line.startsWith('[')) break;
    const match = /^version\s*=\s*"([^"]+)"/.exec(line);
    if (match) return match[1];
  }
  fail('Cargo.toml 的 [workspace.package] 缺少 version');
}

function readPluginVersion() {
  return JSON.parse(readFileSync(files.plugin, 'utf8')).version;
}

function readDsbotPluginVersion() {
  return JSON.parse(readFileSync(files.dsbotPlugin, 'utf8')).version;
}

function readAlmaPluginVersion() {
  return JSON.parse(readFileSync(files.almaPlugin, 'utf8')).version;
}

function readLockVersion(name) {
  const source = readFileSync(files.lock, 'utf8');
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = new RegExp(
    `\\[\\[package\\]\\]\\nname = "${escaped}"\\nversion = "([^"]+)"`,
  ).exec(source);
  if (!match) fail(`Cargo.lock 缺少 ${name} 包条目`);
  return match[1];
}

function checkVersions() {
  const versions = {
    'Cargo.toml': readCargoVersion(),
    'plugins/bot-glance-dsh-plugin/package.json': readPluginVersion(),
    'plugins/bot-glance-dsbot-plugin/package.json': readDsbotPluginVersion(),
    'plugins/bot-glance-alma-plugin/manifest.json': readAlmaPluginVersion(),
    'Cargo.lock (bot-glance)': readLockVersion('bot-glance'),
    'Cargo.lock (bot-glance-core)': readLockVersion('bot-glance-core'),
  };
  for (const [source, version] of Object.entries(versions)) assertSemver(version, source);
  const expected = versions['Cargo.toml'];
  for (const [source, version] of Object.entries(versions)) {
    if (version !== expected) {
      fail(`版本号不一致：Cargo.toml=${expected}，${source}=${version}`);
    }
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
  const heading = new RegExp(
    `^## \\[${escaped}\\](?: - (\\d{4}-\\d{2}-\\d{2}))?\\s*$`,
    'm',
  );
  const match = heading.exec(source);
  if (!match) fail(`CHANGELOG.md 缺少 [${version}] 段`);
  if (requiredDate && !match[1]) fail(`CHANGELOG.md 的 [${version}] 缺少发布日期`);
  const start = match.index + match[0].length;
  const rest = source.slice(start);
  const next = /^## \[/m.exec(rest);
  const body = (next ? rest.slice(0, next.index) : rest).trim();
  if (!body) fail(`CHANGELOG.md 的 [${version}] 段没有内容`);
  return body;
}

function checkTag(tag) {
  const version = checkVersions();
  const tagVersion = tagToVersion(tag);
  if (tagVersion !== version) {
    fail(`tag ${tag} 与版本号不一致：tag=${tagVersion}，Cargo.toml=${version}`);
  }
  changelogSection(version, { requiredDate: version.indexOf('-') < 0 });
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
    source.replace(
      /(\[workspace\.package\][\s\S]*?^version\s*=\s*")[^"]+(")/m,
      `$1${version}$2`,
    ),
  );
  updateFile(files.plugin, (source) => {
    const json = JSON.parse(source);
    json.version = version;
    return `${JSON.stringify(json, null, 2)}\n`;
  });
  updateFile(files.dsbotPlugin, (source) => {
    const json = JSON.parse(source);
    json.version = version;
    return `${JSON.stringify(json, null, 2)}\n`;
  });
  updateFile(files.almaPlugin, (source) => {
    const json = JSON.parse(source);
    json.version = version;
    return `${JSON.stringify(json, null, 2)}\n`;
  });
  for (const name of ['bot-glance', 'bot-glance-core']) {
    const pattern = new RegExp(
      `(\\[\\[package\\]\\]\\nname = "${name}"\\nversion = ")[^"]+(")`,
    );
    updateFile(files.lock, (source) => source.replace(pattern, `$1${version}$2`));
  }
  console.log(`已将 Cargo.toml、两个 DSH 插件 package.json、Alma 插件 manifest.json 与 Cargo.lock (bot-glance, bot-glance-core) 更新为 ${version}`);
}

function parseArgs(argv) {
  const [command, ...args] = argv;
  if (command === 'check') {
    let tag = null;
    for (let index = 0; index < args.length; index += 1) {
      if (args[index] === '--tag') {
        tag = args[index + 1];
        index += 1;
      } else if (args[index].startsWith('--tag=')) {
        tag = args[index].slice('--tag='.length);
      } else {
        fail(`未知参数 ${args[index]}`);
      }
    }
    if (tag) {
      checkTag(tag);
      console.log(`版本、tag 与 CHANGELOG 一致：${tag}`);
    } else {
      const version = checkVersions();
      console.log(`版本一致：${version}`);
    }
    return;
  }
  if (command === 'bump') {
    if (args.length !== 1) fail('用法：node scripts/release.mjs bump <X.Y.Z[-pre]>');
    bump(args[0]);
    return;
  }
  if (command === 'notes') {
    if (args.length !== 1) fail('用法：node scripts/release.mjs notes <vX.Y.Z[-pre]>');
    const version = tagToVersion(args[0]);
    console.log(changelogSection(version, { requiredDate: version.indexOf('-') < 0 }));
    return;
  }
  fail('用法：release.mjs <check|bump|notes> ...');
}

parseArgs(process.argv.slice(2));
