import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

// 外壳注入页面的菜单定位脚本（src/main_window/webview.rs）。它只为绕开 WebKitGTK 的
// 锚点定位缺陷而在页面里跑，这里用一个只实现脚本所需接口的假 DOM 验证它的摆放决策。

const rust = await readFile(new URL('../../src/main_window/webview.rs', import.meta.url), 'utf8');
const match = rust.match(/const WEBKIT_MENU_SCRIPT: &str = r##"([\s\S]*?)"##;/);
assert.ok(match, 'webview.rs 应当声明 WEBKIT_MENU_SCRIPT');

class FakeElement {}

// 挂上脚本并送入一个刚出现的菜单浮层；返回它在浮层上写下的内联声明与触发滚动/尺寸变化的句柄。
function mount({ top, bottom, height = 76, viewport = 768, side = 'bottom', overlayTop = '', position = 'fixed' }) {
  const writes = [];
  const listeners = {};
  let rect = { top, bottom };
  const anchor = Object.assign(new FakeElement(), {
    style: { getPropertyValue: name => (name === 'anchor-name' ? '--dsh-menu-trigger-t' : '') },
    getBoundingClientRect: () => ({ ...rect }),
  });
  const popup = Object.assign(new FakeElement(), {
    isConnected: true,
    offsetHeight: height,
    style: {
      setProperty: (name, value, priority) => writes.push(`${name}:${value}!${priority}`),
    },
    getAttribute: name => (name === 'data-anchor-side' ? side : null),
    hasAttribute: () => false,
    matches: selector => selector === '[role="menu"][data-anchor-side][data-menu-material]',
    querySelector: () => null,
  });
  let onAdded = null;
  vm.runInNewContext(
    match[1],
    {
      Element: FakeElement,
      MutationObserver: class {
        constructor(callback) {
          onAdded = callback;
        }
        observe() {}
      },
      ResizeObserver: class {
        observe() {}
        unobserve() {}
      },
      requestAnimationFrame: callback => {
        callback();
        return 1;
      },
      getComputedStyle: element =>
        element === popup
          ? { position, positionAnchor: '--dsh-menu-trigger-t', getPropertyValue: () => overlayTop }
          : {},
      document: {
        body: {},
        addEventListener() {},
        querySelectorAll: selector => (selector === '[style*="anchor-name"]' ? [anchor] : []),
      },
      window: {
        innerHeight: viewport,
        addEventListener: (type, callback) => {
          listeners[type] = callback;
        },
      },
    },
  );
  assert.equal(typeof onAdded, 'function', '脚本应当开始监听 <body> 的子节点变化');
  const lastDeclarations = () => writes.slice(-4);
  const appear = () => onAdded([{ addedNodes: [popup], removedNodes: [] }]);
  return { writes, lastDeclarations, appear, popup, listeners, moveTo: next => {
    rect = next;
  } };
}

test('下方放得下就摆在锚点下方，并关掉内核的回退链与纵向自对齐', () => {
  const page = mount({ top: 393, bottom: 429 });
  page.appear();
  assert.deepEqual(page.lastDeclarations(), [
    "align-self:auto!important",
    "position-try-fallbacks:none!important",
    'top:max(12px, calc(anchor(bottom) + 4px))!important',
    'bottom:auto!important',
  ]);
});

test('下方放不下就翻到锚点上方；上下都放不下才贴着窗口顶部', () => {
  const flipped = mount({ top: 708, bottom: 744 });
  flipped.appear();
  assert.deepEqual(flipped.lastDeclarations(), [
    "align-self:auto!important",
    "position-try-fallbacks:none!important",
    'top:auto!important',
    'bottom:calc(anchor(top) + 4px)!important',
  ]);

  const pinned = mount({ top: 60, bottom: 96, viewport: 150 });
  pinned.appear();
  assert.deepEqual(pinned.lastDeclarations(), [
    "align-self:auto!important",
    "position-try-fallbacks:none!important",
    'top:12px!important',
    'bottom:auto!important',
  ]);
});

test('顶部留白跟随 DSH 的 --dsh-frame-overlay-top', () => {
  const page = mount({ top: 20, bottom: 56, overlayTop: '40px' });
  page.appear();
  // 锚点底边 56 + 间距 4 = 60 已经越过 40px 的下限，取锚点下方。
  assert.ok(page.lastDeclarations().includes('top:max(40px, calc(anchor(bottom) + 4px))!important'));

  const cramped = mount({ top: 60, bottom: 96, overlayTop: '40px', viewport: 150 });
  cramped.appear();
  // 下方 34 < 40 放不下，上方也放不下：贴在 40px 处。
  assert.deepEqual(cramped.lastDeclarations().slice(2), ['top:40px!important', 'bottom:auto!important']);
});

test('DSH 声明在上方展开的菜单优先摆上方；从右侧展开的子菜单与就地渲染的浮层不接管', () => {
  const preferred = mount({ top: 393, bottom: 429, side: 'top' });
  preferred.appear();
  assert.ok(preferred.lastDeclarations().includes('bottom:calc(anchor(top) + 4px)!important'));

  for (const options of [
    { top: 393, bottom: 429, side: 'right' },
    { top: 393, bottom: 429, position: 'absolute' },
  ]) {
    const page = mount(options);
    page.appear();
    assert.deepEqual(page.writes, [], JSON.stringify(options));
  }
});

test('滚动或窗口变化后按锚点的新位置重摆，浮层撤下后不再管它', () => {
  const page = mount({ top: 393, bottom: 429 });
  page.appear();
  assert.ok(page.lastDeclarations().includes('bottom:auto!important'));

  page.moveTo({ top: 708, bottom: 744 });
  page.listeners.scroll();
  assert.ok(page.lastDeclarations().includes('bottom:calc(anchor(top) + 4px)!important'));

  const before = page.writes.length;
  page.popup.isConnected = false;
  page.moveTo({ top: 393, bottom: 429 });
  page.listeners.resize();
  assert.equal(page.writes.length, before, '已撤下的浮层不再写声明');
  page.moveTo({ top: 708, bottom: 744 });
  page.listeners.scroll();
  assert.equal(page.writes.length, before, '撤下的浮层已从接管名单移除');
});

test('官方设置浮层挂载时标记全屏属性，卸载后清除', () => {
  class SettingElement {
    constructor(attrs = {}, classes = [], parent = null) {
      this._attrs = new Map(Object.entries(attrs));
      this._classes = new Set(classes);
      this.parentElement = parent;
      this._children = [];
      if (parent) parent._children.push(this);
    }
    hasAttribute(name) { return this._attrs.has(name); }
    setAttribute(name, value) { this._attrs.set(name, String(value)); }
    removeAttribute(name) { this._attrs.delete(name); }
    getAttribute(name) { return this._attrs.get(name) ?? null; }
    closest(selector) {
      let cur = this;
      while (cur) {
        if (cur.matches(selector)) return cur;
        cur = cur.parentElement;
      }
      return null;
    }
    matches(selector) {
      if (selector.includes('data-shortcut-modal') && this._attrs.has('data-shortcut-modal')) return true;
      if (selector.includes('.bt-ui-dialog-mask') && this._classes.has('bt-ui-dialog-mask')) return true;
      return selector.includes('.bt-settings') && this._classes.has('bt-settings');
    }
    querySelector(selector) {
      for (const child of this._children) {
        if (child.matches(selector)) return child;
        const found = child.querySelector(selector);
        if (found) return found;
      }
      return null;
    }
  }
  const root = new SettingElement();
  const activeHosts = [];
  const markedHosts = new Set();
  let onMutations = null;
  vm.runInNewContext(match[1], {
    Element: SettingElement,
    MutationObserver: class {
      constructor(callback) { onMutations = callback; }
      observe() {}
    },
    ResizeObserver: class {
      observe() {}
      unobserve() {}
    },
    requestAnimationFrame: callback => { callback(); return 1; },
    getComputedStyle: () => ({ position: 'fixed', positionAnchor: 'auto', getPropertyValue: () => '' }),
    document: {
      documentElement: root,
      body: {},
      addEventListener() {},
      querySelectorAll(selector) {
        if (selector.includes('data-shortcut-modal')) return activeHosts;
        if (selector.includes('fullpanel-host')) {
          return [...markedHosts].filter(host => host.hasAttribute('data-dsh-glance-fullpanel-host'));
        }
        return [];
      },
    },
    window: { innerHeight: 768, addEventListener() {} },
  });
  assert.equal(typeof onMutations, 'function');
  const botMask = new SettingElement({}, ['bt-ui-dialog-mask']);
  const botSettings = new SettingElement({}, ['bt-settings'], botMask);
  for (const [host, expectedContainer] of [
    [new SettingElement({ 'data-shortcut-modal': 'settings' }), null],
    [botSettings, botMask],
  ]) {
    const container = expectedContainer ?? host;
    markedHosts.add(container);
    activeHosts.push(host);
    onMutations([{ addedNodes: [container], removedNodes: [] }]);
    assert.equal(root.getAttribute('data-dsh-glance-fullpanel'), '1');
    assert.equal(container.getAttribute('data-dsh-glance-fullpanel-host'), '1');
    activeHosts.splice(activeHosts.indexOf(host), 1);
    onMutations([{ addedNodes: [], removedNodes: [container] }]);
    assert.equal(root.getAttribute('data-dsh-glance-fullpanel'), null);
    assert.equal(container.getAttribute('data-dsh-glance-fullpanel-host'), null);
  }
});
