// 模块边界与双进程隔离门禁：
// 1. `crates/bot-glance-core` 与 `crates/bot-glance-shared` 零 GTK/WebKit/GStreamer/UI/TUI 依赖与源码引用；
// 2. 常驻守护进程 `crates/bot-glance` 零 GTK4 / gtk4-layer-shell / GStreamer / WebKit / jieba-rs / zstd；
// 3. 按需前端 `crates/bot-glance-ui` 零 GStreamer / WebKit / jieba-rs / zstd，设置中心零硬编码十六进制色值；
// 4. 整个工作区零 TUI 代码目录、依赖与 i18n 目录残留。
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { workspacePackages } from '../../../../tooling/scripts/workspace.mjs';

const CORE_DIR = 'crates/bot-glance-core';
const SHARED_DIR = 'crates/bot-glance-shared';
const APP_DIR = 'crates/bot-glance';
const UI_DIR = 'crates/bot-glance-ui';

const API = 'bot-glance-backend-api';
const CORE = 'bot-glance-core';
const SHARED = 'bot-glance-shared';
const APP = 'bot-glance';
const UI = 'bot-glance-ui';
const TESTKIT = 'bot-glance-backend-testkit';

const GUI_AND_TUI_DEPENDENCIES = new Set([
  'gtk4',
  'gdk4-wayland-sys',
  'gio',
  'glib',
  'gtk4-layer-shell',
  'gstreamer',
  'gstreamer-app',
  'webkit6',
  'jieba-rs',
  'zstd',
  'ratatui',
  'crossterm',
  'tui-input',
  'tui-markdown',
]);

// 常驻守护进程禁止依赖的重量级 UI/媒体/分词库（确保常驻 PSS 保持在 6–15 MiB 档位）。
const DAEMON_FORBIDDEN_DEPS = new Set([
  'gtk4',
  'gdk4-wayland-sys',
  'gtk4-layer-shell',
  'gstreamer',
  'gstreamer-app',
  'webkit6',
  'jieba-rs',
  'zstd',
]);

// 全工作区永远禁止回归的已淘汰重型依赖。
const WORKSPACE_RETIRED_DEPS = new Set([
  'gstreamer',
  'gstreamer-app',
  'webkit6',
  'jieba-rs',
  'ratatui',
  'crossterm',
  'tui-input',
  'tui-markdown',
]);

const CORE_FORBIDDEN_SOURCE_TOKENS = [
  'gtk4::',
  'webkit6::',
  'gtk4_layer_shell',
  'gio::',
  'glib::',
  'gstreamer::',
  'gstreamer_app::',
  'ratatui::',
  'crossterm::',
  'tui_input::',
  'tui_markdown::',
  'crate::main_window',
  'crate::widget',
  'crate::tray',
  'crate::blur',
  'crate::style',
];

const DOMAIN_MODULES = [
  ...["catalog","codex","paths","image","portrait"].map(name => `${SHARED_DIR}/src/pet/${name}.rs`),
  `${SHARED_DIR}/src/pet/config.rs`,
  `${SHARED_DIR}/src/pet/flow.rs`,
  `${SHARED_DIR}/src/pet/geometry.rs`,
  `${SHARED_DIR}/src/pet/physics.rs`,
  `${SHARED_DIR}/src/pet/watch.rs`,
  `${SHARED_DIR}/src/pet/webm.rs`,
];
const GUI_FORBIDDEN_TOKENS = [
  'gtk4::',
  'webkit6::',
  'gtk4_layer_shell',
  'gio::',
  'glib::',
  'crate::widget',
  'crate::main_window',
  'crate::tray',
];

const SETTINGS_DIR = `${UI_DIR}/src/settings`;
const SETTINGS_FORBIDDEN_TOKENS = ['webkit6::', 'crate::main_window', 'gstreamer::'];
const HEX_COLOR_PATTERN = /#[0-9a-fA-F]{3,8}\b/g;

const violations = [];

function walkFiles(directory, extension, out = []) {
  if (!existsSync(directory)) return out;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) walkFiles(path, extension, out);
    else if (entry.isFile() && path.endsWith(extension)) out.push(path);
  }
  return out;
}

function walkDirectories(directory, out = []) {
  if (!existsSync(directory)) return out;
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const path = join(directory, entry.name);
    out.push(path);
    walkDirectories(path, out);
  }
  return out;
}

const packages = workspacePackages();
const members = new Set(packages.map((pkg) => pkg.name));
const adapters = packages.filter((pkg) => pkg.name.endsWith('-adapter'));
const adapterNames = adapters.map((pkg) => pkg.name);
const allowed = new Map([
  [API, []],
  [CORE, [API]],
  [TESTKIT, [API]],
  [SHARED, [API, CORE, ...adapterNames]],
  [APP, [API, CORE, SHARED, ...adapterNames]],
  [UI, [API, CORE, SHARED, ...adapterNames]],
]);
for (const name of allowed.keys()) {
  if (!members.has(name)) violations.push(`缺少工作区成员 ${name}`);
}
if (!adapters.length) violations.push('没有登记后端适配器');
for (const adapter of adapters) allowed.set(adapter.name, [API, CORE]);

for (const pkg of packages) {
  const manifest = relative(process.cwd(), pkg.manifest_path);
  const dependencies = allowed.get(pkg.name);
  if (!dependencies) {
    violations.push(`${manifest}: 未声明模块边界，后端 crate 必须以 -adapter 结尾`);
    continue;
  }
  for (const { name, kind } of pkg.dependencies) {
    const testkit =
      kind === 'dev' &&
      name === TESTKIT &&
      [APP, UI, CORE, SHARED, ...adapterNames].includes(pkg.name);
    if ((members.has(name) || name.endsWith('-adapter')) && !dependencies.includes(name) && !testkit) {
      violations.push(`${manifest}: ${kind ?? 'normal'} 禁止依赖 ${name}`);
    }
    if ([API, CORE].includes(pkg.name) && ['reqwest', 'tokio-tungstenite'].includes(name)) {
      violations.push(manifest + ': 协议传输依赖应由适配器持有 ' + name);
    }
    if (WORKSPACE_RETIRED_DEPS.has(name)) {
      violations.push(`${manifest}: 禁止回归已淘汰依赖 ${name}`);
    }
    if (pkg.name === APP && DAEMON_FORBIDDEN_DEPS.has(name)) {
      violations.push(`${manifest}: 常驻守护进程禁止依赖 ${name}`);
    }
    if (![APP, UI].includes(pkg.name) && GUI_AND_TUI_DEPENDENCIES.has(name)) {
      violations.push(`${manifest}: 非桌面层禁止依赖 ${name}`);
    }
  }
  const required = pkg.name === APP ? [API, CORE, SHARED, ...adapterNames] : dependencies.filter((name) => name === API);
  for (const name of required) {
    if (!pkg.dependencies.some((dep) => dep.name === name && dep.kind === null)) {
      violations.push(`${manifest}: 缺少运行时依赖 ${name}`);
    }
  }
  if (!adapterNames.includes(pkg.name)) continue;
  const sources = walkFiles(dirname(manifest), '.rs');
  if (
    !pkg.dependencies.some((dep) => dep.name === TESTKIT && dep.kind === 'dev') ||
    !sources.some((path) =>
      readFileSync(path, 'utf8').includes('bot_glance_backend_testkit::assert_backend_conformance'),
    )
  ) {
    violations.push(`${manifest}: 适配器测试必须复用共享契约断言`);
  }
}

for (const retired of ['alma.rs', 'dsh.rs']) {
  const path = join(CORE_DIR, 'src/backend', retired);
  if (existsSync(path)) violations.push(`${path}: 具体适配器不得留在 core`);
}

const dshProtocolModules = [
  'auth.rs',
  'ds_bot.rs',
  'dsh_client.rs',
  'dsh_link.rs',
  'session_tracker.rs',
  'work_status.rs',
  'retry.rs',
];
const dshAdapterDir = 'crates/bot-glance-dsh-adapter/src';
for (const module of dshProtocolModules) {
  const adapterPath = join(dshAdapterDir, module);
  if (!existsSync(adapterPath)) {
    violations.push(adapterPath + ': DSH 协议模块必须归属 DSH adapter');
  }
  for (const pkg of packages) {
    if (pkg.name === APP || pkg.name === 'bot-glance-dsh-adapter') continue;
    if (adapterNames.includes(pkg.name) && ['auth.rs', 'retry.rs', 'work_status.rs'].includes(module)) {
      continue;
    }
    const path = join(dirname(pkg.manifest_path), 'src', module);
    if (existsSync(path)) violations.push(path + ': 不得复制 DSH 协议模块');
  }
}

const builtinReference = /\bBackendId\s*::\s*(Dsh|Alma)\b|"(?:dsh|alma)"/;
for (const module of ['window_router.rs', 'backend_runtime.rs']) {
  const path = join(APP_DIR, 'src', module);
  const source = readFileSync(path, 'utf8');
  const production = source.replace(/^#\[cfg\(test\)\]\s*mod tests\s*\{[^]*?^\}/gm, '');
  if (builtinReference.test(production)) {
    violations.push(path + ': 通用路由与订阅不得按内置后端分派');
  }
  if (/\.subscribe\s*\(\s*BackendId\s*::/.test(source)) {
    violations.push(path + ': 必须按注册表订阅后端');
  }
}

// 2. core 源码零 GUI/TUI 引用。
if (existsSync(join(CORE_DIR, 'src/config.rs')) || existsSync(join(CORE_DIR, 'src/config'))) {
  violations.push(CORE_DIR + ': 应用配置只能由共享/桌面组合层持有');
}
const coreSources = walkFiles(join(CORE_DIR, 'src'), '.rs').sort();
for (const path of coreSources) {
  const source = readFileSync(path, 'utf8');
  for (const dependency of CORE_FORBIDDEN_SOURCE_TOKENS) {
    if (source.includes(dependency)) {
      violations.push(`${path}: use ${dependency}`);
    }
  }
  if (
    builtinReference.test(source) ||
    /(?:super|crate)::(?:alma|dsh|config)\b|\bbot_glance_\w+_adapter\b/.test(source)
  ) {
    violations.push(path + ': core 禁止绑定具体后端');
  }
  for (const module of dshProtocolModules) {
    const name = module.slice(0, -3);
    if (new RegExp('\\b(?:mod\\s+|::)' + name + '\\b').test(source)) {
      violations.push(path + ': core 禁止引入具体协议模块 ' + name);
    }
  }
}

const backendManagerPath = join(CORE_DIR, 'src/backend/manager.rs');
if (!existsSync(backendManagerPath)) {
  violations.push(backendManagerPath + ': 后端注册管理器缺失');
} else {
  const production = readFileSync(backendManagerPath, 'utf8');
  if (!production.includes('Vec<Arc<dyn BackendPort>>')) {
    violations.push(backendManagerPath + ': 后端必须通过 BackendPort 注册');
  }
}

// 3. 桌面领域模块不反向依赖 UI/WebKit/托盘。
for (const path of DOMAIN_MODULES) {
  if (!existsSync(path)) {
    violations.push(`${path}: 文件缺失`);
    continue;
  }
  const source = readFileSync(path, 'utf8');
  for (const dependency of GUI_FORBIDDEN_TOKENS) {
    if (source.includes(dependency)) {
      violations.push(`${path}: use ${dependency}`);
    }
  }
}

// 3.5 按需设置中心 UI 层：零 WebKit6/GStreamer 依赖、零硬编码十六进制色值。
const settingsSources = walkFiles(SETTINGS_DIR, '.rs').sort();
if (settingsSources.length === 0) {
  violations.push(`${SETTINGS_DIR}: 设置中心源码缺失`);
}
for (const path of settingsSources) {
  const source = readFileSync(path, 'utf8');
  for (const token of SETTINGS_FORBIDDEN_TOKENS) {
    if (source.includes(token)) {
      violations.push(`${path}: 设置中心禁止使用 ${token}`);
    }
  }
  const hexColors = source.match(HEX_COLOR_PATTERN) ?? [];
  if (hexColors.length > 0) {
    violations.push(`${path}: 设置中心禁止硬编码十六进制色值（${hexColors.slice(0, 3).join(', ')}）`);
  }
}

// 4. 工作区零 TUI 残留。
const tuiDirectories = [...walkDirectories('crates'), ...walkDirectories('src')].filter(
  (path) => path.split('/').at(-1) === 'tui',
);
for (const path of tuiDirectories) {
  violations.push(`${path}: 工作区残留 TUI 目录`);
}

for (const locale of ['zh-CN', 'en']) {
  const legacyLocale = join(CORE_DIR, 'src/i18n/locales', locale, 'tui.json');
  if (existsSync(legacyLocale)) violations.push(`${legacyLocale}: 残留 TUI 语言目录`);
}

const rustSources = walkFiles('crates', '.rs');
for (const path of rustSources) {
  const source = readFileSync(path, 'utf8');
  for (const token of ['crate::tui', 'mod tui;', 'tui::run', 'is_tui_invocation']) {
    if (source.includes(token)) violations.push(`${path}: 残留 TUI 代码 ${token}`);
  }
}

if (violations.length > 0) {
  console.error(`模块边界违规:\n${violations.join('\n')}`);
  process.exit(1);
}

console.log(`后端依赖与契约入口检查通过: ${adapterNames.join(', ')}`);
console.log(`core 边界检查通过: ${coreSources.length} 个文件，零 GUI/WebKit/GStreamer/TUI 依赖`);
console.log(`双进程隔离检查通过: 常驻守护进程零 GTK4/GStreamer/WebKit/Jieba/Zstd`);
console.log(`桌面领域边界检查通过: ${DOMAIN_MODULES.length} 个领域模块`);
console.log(`原生设置中心边界检查通过: ${settingsSources.length} 个文件，零 WebKit6 与硬编码色值`);
console.log('工作区 TUI 残留检查通过: 无 tui 目录、依赖或语言目录');
