// 模块边界与拆分门禁：
// 1. `crates/bot-glance-core` 零 GTK/WebKit/GStreamer/UI/TUI 依赖与源码引用；
// 2. 桌面领域模块不反向依赖 UI、WebKit 或托盘层（架构约定见 docs/engineering/ARCHITECTURE.md）；
// 3. 整个工作区零 TUI 代码目录、依赖与 i18n 目录残留。
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { workspacePackages } from './workspace.mjs';

const CORE_DIR = 'crates/bot-glance-core';
const APP_DIR = 'crates/bot-glance';
const API = 'bot-glance-backend-api';
const CORE = 'bot-glance-core';
const APP = 'bot-glance';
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

const TUI_DEPENDENCIES = ['ratatui', 'crossterm', 'tui-input', 'tui-markdown'];

// 桌面领域模块：允许依赖纯领域逻辑与数据模型，不得反向依赖 UI/WebKit/托盘。
const DOMAIN_MODULES = [
  `${APP_DIR}/src/pet/config.rs`,
  `${APP_DIR}/src/pet/flow.rs`,
  `${APP_DIR}/src/pet/geometry.rs`,
  `${APP_DIR}/src/pet/physics.rs`,
  `${APP_DIR}/src/pet/watch.rs`,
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

// 原生设置中心属于 UI 层：允许 gtk4/gio/glib，但不得依赖 WebKit6，也不得硬编码十六进制色值。
const SETTINGS_DIR = `${APP_DIR}/src/settings`;
const SETTINGS_FORBIDDEN_TOKENS = ['webkit6::', 'crate::main_window'];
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
  [APP, [CORE, API, ...adapterNames]],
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
    const testkit = kind === 'dev' && name === TESTKIT && [APP, CORE, ...adapterNames].includes(pkg.name);
    if ((members.has(name) || name.endsWith('-adapter')) && !dependencies.includes(name) && !testkit) {
      violations.push(`${manifest}: ${kind ?? 'normal'} 禁止依赖 ${name}`);
    }
    if ([API, CORE].includes(pkg.name) && ['reqwest', 'tokio-tungstenite'].includes(name)) {
      violations.push(manifest + ': 协议传输依赖应由适配器持有 ' + name);
    }
    if (pkg.name !== APP && GUI_AND_TUI_DEPENDENCIES.has(name)) {
      violations.push(`${manifest}: 非桌面层禁止依赖 ${name}`);
    }
    if (TUI_DEPENDENCIES.includes(name)) violations.push(`${manifest}: 残留 TUI 依赖 ${name}`);
  }
  const required = pkg.name === APP ? dependencies : dependencies.filter((name) => name === API);
  for (const name of required) {
    if (!pkg.dependencies.some((dep) => dep.name === name && dep.kind === null)) {
      violations.push(`${manifest}: 缺少运行时依赖 ${name}`);
    }
  }
  if (!adapterNames.includes(pkg.name)) continue;
  const sources = walkFiles(dirname(manifest), '.rs');
  if (!pkg.dependencies.some((dep) => dep.name === TESTKIT && dep.kind === 'dev') ||
      !sources.some((path) => readFileSync(path, 'utf8').includes('bot_glance_backend_testkit::assert_backend_conformance'))) {
    violations.push(`${manifest}: 适配器测试必须复用共享契约断言`);
  }
}
for (const retired of ['alma.rs', 'dsh.rs']) {
  const path = join(CORE_DIR, 'src/backend', retired);
  if (existsSync(path)) violations.push(`${path}: 具体适配器不得留在 core`);
}

const dshProtocolModules = ['auth.rs', 'ds_bot.rs', 'dsh_client.rs', 'dsh_link.rs', 'session_tracker.rs', 'work_status.rs', 'retry.rs'];
const dshAdapterDir = 'crates/bot-glance-dsh-adapter/src';
for (const module of dshProtocolModules) {
  const adapterPath = join(dshAdapterDir, module);
  if (!existsSync(adapterPath)) {
    violations.push(adapterPath + ': DSH 协议模块必须归属 DSH adapter');
  }
  for (const pkg of packages) {
    if (pkg.name === APP || pkg.name === 'bot-glance-dsh-adapter') continue;
    if (adapterNames.includes(pkg.name) && ['auth.rs', 'retry.rs', 'work_status.rs'].includes(module)) continue;
    const path = join(dirname(pkg.manifest_path), 'src', module);
    if (existsSync(path)) violations.push(path + ': 不得复制 DSH 协议模块');
  }
}

const windowRouterPath = join(APP_DIR, 'src/window_router.rs');
if (!existsSync(windowRouterPath)) {
  violations.push(windowRouterPath + ': generic window router missing');
} else {
  const production = readFileSync(windowRouterPath, 'utf8');
  for (const token of ['BackendId::Dsh', 'BackendId::Alma']) {
    if (production.includes(token)) {
      violations.push(windowRouterPath + ': generic window router must not branch on ' + token);
    }
  }
}

// 2. core 源码零 GUI/TUI 引用。
if (existsSync(join(CORE_DIR, 'src/config.rs')) || existsSync(join(CORE_DIR, 'src/config'))) {
  violations.push(CORE_DIR + ': 应用配置只能由桌面组合层持有');
}
const coreSources = walkFiles(join(CORE_DIR, 'src'), '.rs').sort();
for (const path of coreSources) {
  const source = readFileSync(path, 'utf8');
  for (const dependency of CORE_FORBIDDEN_SOURCE_TOKENS) {
    if (source.includes(dependency)) {
      violations.push(`${path}: use ${dependency}`);
    }
  }
  if (/\bBackendId\s*::\s*(Dsh|Alma)\b|(?:super|crate)::(?:alma|dsh)::|"(?:dsh|alma)"|\bbot_glance_\w+_adapter\b/.test(source)) {
    violations.push(path + ': core 禁止绑定具体后端');
  }
  for (const module of dshProtocolModules) {
    const name = module.slice(0, -3);
    if (new RegExp('\\b(?:mod\\s+|::)' + name + '\\b').test(source)) {
      violations.push(path + ': core 禁止引入具体协议模块 ' + name);
    }
  }
}

// 后端注册表只通过共享 Port 分派，不引用具体适配器或后端标识。
const runtimePath = join(APP_DIR, 'src/backend_runtime.rs');
const runtimeSource = readFileSync(runtimePath, 'utf8');
if (/\.subscribe\s*\(\s*BackendId\s*::/.test(runtimeSource)) {
  violations.push(runtimePath + ': 必须按注册表订阅后端，禁止按具体后端订阅');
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

// 3.5 原生设置中心 UI 层：零 WebKit6 依赖、零硬编码十六进制色值。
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

// 4. 工作区零 TUI 残留：目录、Cargo 依赖、i18n 与源码引用。
const tuiDirectories = [
  ...walkDirectories('crates'),
  ...walkDirectories('src'),
].filter((path) => path.split('/').at(-1) === 'tui');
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
console.log(`桌面领域边界检查通过: ${DOMAIN_MODULES.length} 个领域模块`);
console.log(`原生设置中心边界检查通过: ${settingsSources.length} 个文件，零 WebKit6 与硬编码色值`);
console.log('工作区 TUI 残留检查通过: 无 tui 目录、依赖或语言目录');
