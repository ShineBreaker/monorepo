// 跨项目共享的版本号与发布辅助脚本（在项目根目录执行）。
// 用法：
//   node <repo>/tooling/scripts/release.mjs check [--tag vX.Y.Z]
//   node <repo>/tooling/scripts/release.mjs bump <X.Y.Z[-pre]>
//   node <repo>/tooling/scripts/release.mjs notes <vX.Y.Z[-pre]>
//
// 约定：
//   - 版本事实源：Cargo.toml 的 [workspace.package].version（Workspace）或 [package].version；
//   - 需要同步的版本：Cargo.lock 中所有 workspace crate，以及 scripts/release.json 的 jsonFiles 列表；
//   - CHANGELOG.md 的 [版本] 段落即 release notes。
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { workspacePackages } from './workspace.mjs';

const ROOT = process.cwd();
// 只接受无 build metadata 的 SemVer：预发布后缀用于 rc 等 tag，打包脚本可稳定映射。
const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?$/;

const files = {
  cargo: join(ROOT, 'Cargo.toml'),
  lock: join(ROOT, 'Cargo.lock'),
  changelog: join(ROOT, 'CHANGELOG.md'),
  config: join(ROOT, 'scripts', 'release.json'),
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

function readConfig() {
  if (!existsSync(files.config)) return { jsonFiles: [] };
  const config = JSON.parse(readFileSync(files.config, 'utf8'));
  return { jsonFiles: Array.isArray(config.jsonFiles) ? config.jsonFiles : [] };
}

function cargoSection() {
  if (!existsSync(files.cargo)) fail('当前目录没有 Cargo.toml（请在项目根目录执行）');
  return readFileSync(files.cargo, 'utf8').includes('[workspace.package]')
    ? 'workspace.package'
    : 'package';
}

function readCargoVersion() {
  const section = cargoSection();
  const lines = readFileSync(files.cargo, 'utf8').split('\n');
  const start = lines.indexOf(`[${section}]`);
  if (start < 0) fail(`Cargo.toml 缺少 [${section}] 段`);
  for (const line of lines.slice(start + 1)) {
    if (line.startsWith('[')) break;
    const match = /^version\s*=\s*"([^"]+)"/.exec(line);
    if (match) return match[1];
  }
  fail(`Cargo.toml 的 [${section}] 缺少 version`);
}

function readLockVersion(name) {
  const source = readFileSync(files.lock, 'utf8');
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = new RegExp(`\\[\\[package\\]\\]\\nname = "${escaped}"\\nversion = "([^"]+)"`).exec(source);
  if (!match) fail(`Cargo.lock 缺少 ${name} 包条目`);
  return match[1];
}

function checkVersions() {
  const versions = { 'Cargo.toml': readCargoVersion() };
  for (const relative of readConfig().jsonFiles) {
    versions[relative] = JSON.parse(readFileSync(join(ROOT, relative), 'utf8')).version;
  }
  for (const { name, version } of workspacePackages()) {
    versions[`Cargo.toml (${name})`] = version;
    versions[`Cargo.lock (${name})`] = readLockVersion(name);
  }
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
  const section = cargoSection().replace('.', '\\.');
  const pattern = new RegExp(`(\\[${section}\\][\\s\\S]*?^version\\s*=\\s*")[^"]+(")`, 'm');
  updateFile(files.cargo, (source) => {
    if (!pattern.test(source)) fail(`Cargo.toml 的 [${cargoSection()}] 缺少 version`);
    return source.replace(pattern, `$1${version}$2`);
  });
  for (const relative of readConfig().jsonFiles) {
    updateFile(join(ROOT, relative), (source) => {
      const json = JSON.parse(source);
      json.version = version;
      return `${JSON.stringify(json, null, 2)}\n`;
    });
  }
  const packages = workspacePackages();
  for (const { name } of packages) {
    const lockPattern = new RegExp(
      `(\\[\\[package\\]\\]\\nname = "${name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}"\\nversion = ")[^"]+(")`,
    );
    updateFile(files.lock, (source) => source.replace(lockPattern, `$1${version}$2`));
  }
  console.log(`已将 Cargo.toml、Cargo.lock (${packages.length} 个 Workspace crate) 与配置的 JSON 清单更新为 ${version}`);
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
      console.log(`版本一致：${checkVersions()}`);
    }
    return;
  }
  if (command === 'bump') {
    if (args.length !== 1) fail('用法：node tooling/scripts/release.mjs bump <X.Y.Z[-pre]>');
    bump(args[0]);
    return;
  }
  if (command === 'notes') {
    if (args.length !== 1) fail('用法：node tooling/scripts/release.mjs notes <vX.Y.Z[-pre]>');
    const version = tagToVersion(args[0]);
    console.log(changelogSection(version, { requiredDate: version.indexOf('-') < 0 }));
    return;
  }
  fail('用法：release.mjs <check|bump|notes> ...');
}

parseArgs(process.argv.slice(2));
