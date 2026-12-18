// 防止领域模块反向依赖 UI、WebKit 或托盘层；架构约定见 docs/engineering/ARCHITECTURE.md。
import { readFileSync } from 'node:fs';

const DOMAIN_MODULES = [
  'src/auth.rs',
  'src/config.rs',
  'src/retry.rs',
  'src/dsh_client.rs',
  'src/session_tracker.rs',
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
console.log(`模块边界检查通过: ${DOMAIN_MODULES.length} 个领域模块`);
