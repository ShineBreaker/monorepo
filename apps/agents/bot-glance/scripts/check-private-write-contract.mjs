// 校验 Rust 配置及凭据共用写入器与 JS 配置写入的共同契约：
// 同目录唯一临时文件、0600、落盘后 rename、失败清理。架构背景见 BACKLOG B03。
import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const projectDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const RUST_WRITER = readFileSync(resolve(projectDir, 'crates/bot-glance-core/src/security.rs'), 'utf8');
const RUST_CONFIG = readFileSync(resolve(projectDir, 'crates/bot-glance-shared/src/config.rs'), 'utf8');
const RUST_AUTH = readFileSync(resolve(projectDir, 'crates/bot-glance-dsh-adapter/src/auth.rs'), 'utf8');
const JS_CONFIG = readFileSync(
  resolve(projectDir, '../dsh-glance/plugins/dsh-glance-plugin/lib/config-file.js'),
  'utf8',
);

const requires = [
  [RUST_CONFIG, 'security::write_private(path, DEFAULT_CONFIG.as_bytes())', '默认配置复用私有写入器'],
  [RUST_CONFIG, 'security::write_private(path, contents.as_bytes())', '保存配置复用私有写入器'],
  [RUST_AUTH, 'security::write_private(', '凭据复用私有写入器'],
  [RUST_AUTH, 'directory.sync_all()', '凭据目录落盘'],
  [RUST_WRITER, 'create_new(true)', '独占创建临时文件'],
  [RUST_WRITER, 'options.mode(0o600)', '0600 临时文件'],
  [RUST_WRITER, 'file.sync_all()?', '落盘'],
  [RUST_WRITER, 'fs::rename(&temporary, path)', 'rename'],
  [RUST_WRITER, 'fs::remove_file(&temporary)', '失败清理'],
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
console.log('私有文件写入契约通过: Rust 与 JS 共用独占创建、0600、落盘与 rename');
