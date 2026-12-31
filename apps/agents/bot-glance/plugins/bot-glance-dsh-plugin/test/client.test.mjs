import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');

function attrsApi(node) {
  node._attrs = new Map();
  node.setAttribute = function (name, value) { this._attrs.set(name, String(value)); };
  node.removeAttribute = function (name) { this._attrs.delete(name); };
  node.hasAttribute = function (name) { return this._attrs.has(name); };
  node.getAttribute = function (name) { return this._attrs.get(name) ?? null; };
  return node;
}

// 只实现适配器用到的 DOM 方法：根元素、body、样式节点、设置 sheet 与它的遮罩祖先。
function fakeDocument({ sheetPresent = true } = {}) {
  const headNodes = [];
  const root = attrsApi({ tagName: 'HTML' });
  root.style = {
    props: new Map(),
    setProperty(name, value) { this.props.set(name, String(value)); },
    removeProperty(name) { this.props.delete(name); },
  };
  const body = attrsApi({ tagName: 'BODY', parentElement: null });
  const mask = attrsApi({ tagName: 'DIV', parentElement: body });
  const liquidIn = attrsApi({ tagName: 'DIV', parentElement: mask });
  const sheet = attrsApi({
    tagName: 'DIV',
    parentElement: liquidIn,
    closest(selector) { return selector === '.bt-ui-dialog-mask' ? mask : null; },
  });
  const state = { sheetPresent };
  const document = {
    documentElement: root,
    head: {
      appendChild(node) { node.parentNode = this; headNodes.push(node); },
      removeChild(node) {
        const index = headNodes.indexOf(node);
        if (index !== -1) headNodes.splice(index, 1);
        node.parentNode = null;
      },
    },
    body,
    createElement(tag) {
      const node = attrsApi({ tagName: String(tag).toUpperCase(), textContent: '', parentNode: null });
      node.remove = function () {
        const index = headNodes.indexOf(this);
        if (index !== -1) headNodes.splice(index, 1);
        this.parentNode = null;
      };
      return node;
    },
    querySelector(selector) {
      return selector === '.bt-intent-sheet.bt-settings' && state.sheetPresent ? sheet : null;
    },
  };
  return { document, root, body, mask, sheet, headNodes, state };
}

async function loadPlugin(extraWindow = {}, extras = {}) {
  const registrations = [];
  const window = {
    __ModuleLoader__: { load(info) { registrations.push(info); } },
    ...extraWindow,
  };
  const context = vm.createContext({ window, console, ...extras });
  new vm.Script(code, { filename: 'lib/client.js' }).runInContext(context);
  assert.equal(registrations.length, 1, '应当注册一个客户端模块');
  return { loaded: registrations[0], window, context };
}

test('客户端以包名注册，只导出一个无宿主依赖的 web 插件', async () => {
  const { loaded } = await loadPlugin();
  assert.equal(loaded.id, 'bot-glance-dsh-plugin');
  assert.deepEqual([...loaded.deps], ['./client.dsbot.js'], '声明 DS Bot 外观分块');
  assert.equal(typeof loaded.factory, 'function');
  const plugin = loaded.factory();
  assert.equal(plugin.name, 'bot-glance-dsh-plugin');
  assert.deepEqual([...plugin.inject], []);
  assert.equal(typeof plugin.apply, 'function');
});

test('普通浏览器（无壳层标记）只挂 DS Bot 外观桥接，不注入壳层样式也不装观察器', async () => {
  const fake = fakeDocument();
  const { loaded } = await loadPlugin({}, { document: fake.document });
  const plugin = loaded.factory();
  const cleanups = [];
  plugin.apply({ effect(fn) { cleanups.push(fn); } });
  assert.equal(fake.headNodes.length, 0);
  assert.equal(cleanups.length, 1, '只注册外观桥接的清理');
  assert.equal(fake.root.hasAttribute(plugin.PANEL_ATTR), false);
});

test('设置搜索阶段不触发全屏；只有完整设置 sheet 出现时才隐藏背景并铺满窗口', async () => {
  const fake = fakeDocument({ sheetPresent: false });
  const observers = [];
  class FakeMutationObserver {
    constructor(callback) { this.callback = callback; observers.push(this); }
    observe() {}
    disconnect() {}
  }
  const shell = { opacity: 0.9, transparent: true };
  const { loaded, window } = await loadPlugin(
    { __dshGlanceShell: shell },
    { document: fake.document, MutationObserver: FakeMutationObserver },
  );
  const plugin = loaded.factory();
  const dispose = plugin.install(fake.document);
  // 搜索阶段：场景里只有 .bt-intent 搜索框，没有 .bt-settings sheet → 不隐藏底层页面。
  assert.equal(fake.root.hasAttribute(plugin.PANEL_ATTR), false);
  assert.equal(fake.root.hasAttribute(plugin.VEIL_ATTR), false);
  assert.equal(fake.mask.hasAttribute(plugin.KEEP_ATTR), false);

  // 点「全部设置」后 sheet 出现，MutationObserver 的回调触发同步。
  assert.equal(observers.length, 2, 'body 与壳层根节点各一个观察器');
  const bodyObserver = observers[0];
  fake.state.sheetPresent = true;
  bodyObserver.callback();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(fake.root.getAttribute(plugin.PANEL_ATTR), '1');
  assert.equal(fake.root.getAttribute(plugin.VEIL_ATTR), '1');
  assert.equal(fake.mask.getAttribute(plugin.KEEP_ATTR), '1');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-light-alpha'), '86%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-dark-alpha'), '56%');

  // 透明样式关闭时仍然全屏，但不把设置面板换成半透明底色。
  window.__dshGlanceShell.transparent = false;
  bodyObserver.callback();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(fake.root.getAttribute(plugin.PANEL_ATTR), '1');
  assert.equal(fake.root.hasAttribute(plugin.VEIL_ATTR), false);

  // 关闭对话框后恢复。
  fake.state.sheetPresent = false;
  bodyObserver.callback();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(fake.root.hasAttribute(plugin.PANEL_ATTR), false);
  assert.equal(fake.root.hasAttribute(plugin.VEIL_ATTR), false);
  assert.equal(fake.mask.hasAttribute(plugin.KEEP_ATTR), false);

  dispose();
  assert.equal(fake.headNodes.length, 0, '卸载移除样式');
});

test('样式只针对完整设置面板，且不再用 data-shortcut-modal 误伤搜索对话框', async () => {
  const { loaded } = await loadPlugin();
  const plugin = loaded.factory();
  const css = plugin.CSS;
  assert.ok(css.includes('html[data-bot-glance-dsh-fullpanel="1"] .bt-intent-sheet.bt-settings'));
  assert.ok(css.includes('html[data-bot-glance-dsh-fullpanel="1"] .bt-ui-dialog.bt-intent .bt-liquid.bt-intent-pane'));
  assert.ok(css.includes('html[data-bot-glance-dsh-fullpanel="1"] body > :not([data-bot-glance-dsh-keep="1"])'));
  assert.ok(css.includes('--bot-glance-dsh-light-alpha'));
  assert.ok(css.includes('--bot-glance-dsh-dark-alpha'));
  // 只认完整设置 sheet 的状态属性，不依赖搜索界面也带的 data-shortcut-modal。
  assert.ok(!css.includes('data-shortcut-modal'));
  assert.ok(!css.includes('[data-dsh-glance-fullpanel'));
});

test('透明壳层给 DS Bot 左栏叠半透明主题侧栏层，主设置面板改用主画布底色', async () => {
  const fake = fakeDocument({ sheetPresent: false });
  const observers = [];
  class FakeMutationObserver {
    constructor(callback) { this.callback = callback; observers.push(this); }
    observe() {}
    disconnect() {}
  }
  const shell = { opacity: 0.9, transparent: true };
  const { loaded, window } = await loadPlugin(
    { __dshGlanceShell: shell },
    { document: fake.document, MutationObserver: FakeMutationObserver },
  );
  const plugin = loaded.factory();
  const dispose = plugin.install(fake.document);

  assert.equal(fake.root.getAttribute(plugin.SKIN_ATTR), '1');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-light-alpha'), '86%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-dark-alpha'), '56%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-sidebar-light-alpha'), '59%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-sidebar-dark-alpha'), '32%');

  const css = plugin.CSS;
  assert.ok(css.includes("html[data-dsh-glance-shell='1'][data-bot-glance-dsh-skin='1'] .bt-leftcol"));
  assert.ok(css.includes(
    'background-color: color-mix(in srgb, var(--bt-leftcol-fill, var(--bt-sidebar)) var(--bot-glance-dsh-sidebar-light-alpha, 59%), transparent) !important'
  ));
  assert.ok(css.includes(
    "html[data-dsh-glance-shell='1'][data-bot-glance-dsh-skin='1'] body[data-ds-dark-theme] .bt-leftcol"
  ));
  assert.ok(css.includes(
    'var(--dsw-alias-bg-base, var(--dsw-specific-sidebar-fill, var(--bt-main, var(--base00, #f9fafb))))'
  ));

  // 壳层透明度变化（主窗口热更新会改根 style 变量）时重算侧栏层 alpha。
  window.__dshGlanceShell.opacity = 0.7;
  observers[1].callback();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-light-alpha'), '67%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-dark-alpha'), '43%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-sidebar-light-alpha'), '24%');
  assert.equal(fake.root.style.props.get('--bot-glance-dsh-sidebar-dark-alpha'), '25%');

  // 透明样式关闭时撤销覆盖，侧栏回到 DS Bot 自己的实心背景。
  window.__dshGlanceShell.transparent = false;
  observers[0].callback();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(fake.root.hasAttribute(plugin.SKIN_ATTR), false);
  for (const name of [
    '--bot-glance-dsh-light-alpha',
    '--bot-glance-dsh-dark-alpha',
    '--bot-glance-dsh-sidebar-light-alpha',
    '--bot-glance-dsh-sidebar-dark-alpha',
  ]) {
    assert.equal(fake.root.style.props.has(name), false);
  }

  dispose();
  assert.equal(fake.headNodes.length, 0, '卸载移除样式');
});
