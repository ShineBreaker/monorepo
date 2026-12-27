// 固定 config.rs / auth.rs / config-file.js 三处私有文件写入的共同契约：
// 同目录唯一临时文件、0600、落盘后 rename、失败清理。架构背景见 BACKLOG B03。
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const projectDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const RUST_CONFIG = readFileSync(resolve(projectDir, 'crates/bot-glance-core/src/config.rs'), 'utf8');
const RUST_AUTH = readFileSync(resolve(projectDir, 'crates/bot-glance-core/src/auth.rs'), 'utf8');
const JS_CONFIG = readFileSync(
  resolve(projectDir, '../dsh-glance/plugins/dsh-glance-plugin/lib/config-file.js'),
  'utf8',
);

const requires = [
  [RUST_CONFIG, 'create_new(true)', 'config.rs 独占创建临时文件'],
  [RUST_CONFIG, 'options.mode(0o600)', 'config.rs 0600 临时文件'],
  [RUST_CONFIG, 'file.sync_all()?', 'config.rs 落盘'],
  [RUST_CONFIG, 'fs::rename(&temporary, path)', 'config.rs rename'],
  [RUST_CONFIG, 'fs::remove_file(&temporary)', 'config.rs 失败清理'],
  [RUST_AUTH, 'create_new(true)', 'auth.rs 独占创建临时文件'],
  [RUST_AUTH, 'options.mode(0o600)', 'auth.rs 0600 临时文件'],
  [RUST_AUTH, 'file.sync_all()', 'auth.rs 落盘'],
  [RUST_AUTH, 'fs::rename(&temporary, path)', 'auth.rs rename'],
  [RUST_AUTH, 'fs::remove_file(&temporary)', 'auth.rs 失败清理'],
  [JS_CONFIG, "'wx', 0o600", 'config-file.js 独占创建 0600 临时文件'],
  [JS_CONFIG, 'await handle.sync()', 'config-file.js 落盘'],
  [JS_CONFIG, 'await rename(temporary, path)', 'config-file.js rename'],
  [JS_CONFIG, 'await unlink(temporary)', 'config-file.js 失败清理'],
];

const violations = requires
  .filter(([source, token]) => !source.includes(token))
  .map(([, token, label]) => `${label}: 缺少 ${token}`);
if (violations.length > 0) {
  console.error(`私有文件写入契约违规:\n${violations.join('\n')}`);
  process.exit(1);
}
console.log('私有文件写入契约通过: 3 处实现共用独占创建、0600、落盘与 rename');
