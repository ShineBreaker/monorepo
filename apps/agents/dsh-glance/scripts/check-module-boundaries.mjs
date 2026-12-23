// 防止领域模块反向依赖 UI、WebKit 或托盘层；架构约定见 docs/engineering/ARCHITECTURE.md。
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const DOMAIN_MODULES = [
  'src/auth.rs',
  'src/config.rs',
  'src/retry.rs',
  'src/dsh_client.rs',
  'src/session_tracker.rs',
  'src/ds_bot.rs',
  'src/i18n/mod.rs',
  'src/i18n/locale.rs',
  'src/i18n/message.rs',
  'src/pet/config.rs',
  'src/pet/flow.rs',
  'src/pet/geometry.rs',
  'src/pet/physics.rs',
  'src/pet/status.rs',
  'src/pet/watch.rs',
];
const FORBIDDEN_DEPENDENCIES = [
  'gtk4::',
  'webkit6::',
  'gtk4_layer_shell',
  'gio::',
  'glib::',
  'crate::widget',
  'crate::main_window',
  'crate::tray',
];

const violations = [];
for (const path of DOMAIN_MODULES) {
  const source = readFileSync(path, 'utf8');
  for (const dependency of FORBIDDEN_DEPENDENCIES) {
    if (source.includes(dependency)) {
      violations.push(`${path}: use ${dependency}`);
    }
  }
}
if (violations.length > 0) {
  console.error(`架构边界违规:\n${violations.join('\n')}`);
  process.exit(1);
}
// TUI 终端形态只允许依赖纯领域模块与终端/网络 crate；不得触碰 GTK/WebKit 或 UI 层。
const TUI_FORBIDDEN = [
  'gtk4::',
  'webkit6::',
  'gtk4_layer_shell',
  'gio::',
  'glib::',
  'crate::main_window',
  'crate::tray',
  'crate::widget',
  'crate::pet',
  'crate::blur',
  'crate::style',
  'crate::onboarding',
  'crate::dsh_client',
  'crate::session_tracker',
  'crate::retry',
  'crate::file_watch',
  'crate::main',
];
const TUI_ALLOWED_CRATE_MODULES = new Set([
  'crate::ds_bot',
  'crate::config',
  'crate::i18n',
  'crate::auth',
  'crate::tui',
]);

function walkTuiSources(directory, out = []) {
  if (!existsSync(directory)) return out;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) walkTuiSources(path, out);
    else if (entry.isFile() && path.endsWith('.rs')) out.push(path);
  }
  return out;
}

const tuiFiles = walkTuiSources('src/tui').sort();
const tuiViolations = [];
for (const path of tuiFiles) {
  const source = readFileSync(path, 'utf8');
  for (const dependency of TUI_FORBIDDEN) {
    if (source.includes(dependency)) {
      tuiViolations.push(`${path}: use ${dependency}`);
    }
  }
  for (const match of source.matchAll(/crate::[A-Za-z0-9_]+/g)) {
    const moduleRef = match[0];
    if (!TUI_ALLOWED_CRATE_MODULES.has(moduleRef)) {
      tuiViolations.push(`${path}: crate module ${moduleRef}`);
    }
  }
}
if (tuiViolations.length > 0) {
  console.error(`TUI 模块边界违规:\n${tuiViolations.join('\n')}`);
  process.exit(1);
}
console.log(`模块边界检查通过: ${DOMAIN_MODULES.length} 个领域模块`);
console.log(`TUI 模块边界检查通过: ${tuiFiles.length} 个文件`);
