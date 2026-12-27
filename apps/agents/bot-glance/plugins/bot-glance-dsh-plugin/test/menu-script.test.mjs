import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

// 外壳注入页面的菜单定位脚本（crates/bot-glance/src/main_window/webview.rs）。它只为绕开 WebKitGTK 的
// 锚点定位缺陷而在页面里跑，这里用一个只实现脚本所需接口的假 DOM 验证它的摆放决策。

const rust = await readFile(new URL('../../../crates/bot-glance/src/main_window/webview.rs', import.meta.url), 'utf8');
const match = rust.match(/const WEBKIT_MENU_SCRIPT: &str = r##"([\s\S]*?)"##;/);
assert.ok(match, 'webview.rs 应当声明 WEBKIT_MENU_SCRIPT');

class FakeElement {
  constructor() {
    this.attributes = [];
  }
  setAttribute(name, value) {
    this.attributes.push([name, String(value)]);
  }
}

// 挂上脚本并送入一个刚出现的菜单浮层；返回它在浮层上写下的内联声明与触发滚动/尺寸变化的句柄。
function mount({
  top,
  bottom,
  height = 76,
  viewport = 768,
  side = 'bottom',
  overlayTop = '',
  position = 'fixed',
  positionArea = '',
  justifySelf = '',
  marginTop = 0,
  marginBottom = 0,
  anchorKind = 'inline',
}) {
  const writes = [];
  const listeners = {};
  let rect = { top, bottom };
  const anchorName = '--dsh-menu-trigger-t';
  const anchor = Object.assign(new FakeElement(), {
    style: {
      getPropertyValue: name => (name === 'anchor-name' && anchorKind === 'inline' ? anchorName : ''),
    },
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
    matches: selector => selector === '[data-menu-material]',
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
      getComputedStyle: element => {
        if (element === popup) {
          return {
            position,
            positionAnchor: anchorName,
            positionArea,
            justifySelf,
            marginTop: `${marginTop}px`,
            marginBottom: `${marginBottom}px`,
            getPropertyValue: () => overlayTop,
          };
        }
        if (element === anchor) {
          return { anchorName: anchorKind === 'computed' ? anchorName : 'none' };
        }
        return {};
      },
      document: {
        body: {},
        addEventListener() {},
        querySelectorAll: selector => {
          if (selector === '[style*="anchor-name"]') return anchorKind === 'inline' ? [anchor] : [];
          if (selector.startsWith('button, a, input, textarea, select')) {
            return anchorKind === 'computed' ? [anchor] : [];
          }
          return [];
        },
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

test('拦掉 aria-activedescendant 写入以避开 WebKitGTK AT-SPI 崩溃，其余属性照常写', () => {
  mount({ top: 393, bottom: 429 });
  const element = new FakeElement();
  element.setAttribute('aria-activedescendant', 'menu-model-0');
  element.setAttribute('aria-label', 'search');
  assert.deepEqual(element.attributes, [['aria-label', 'search']]);
});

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
      if (selector.includes('data-shortcut-modal')) {
        const needsPanel = selector.includes('_panel');
        return this._attrs.has('data-shortcut-modal') &&
          (!needsPanel || [...this._classes].some(name => name.endsWith('_panel')));
      }
      return false;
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
          return [...markedHosts].filter(host => host.hasAttribute('data-bot-glance-fullpanel-host'));
        }
        return [];
      },
    },
    window: { innerHeight: 768, addEventListener() {} },
  });
  assert.equal(typeof onMutations, 'function');
  for (const [host, expectedContainer] of [
    [new SettingElement({ 'data-shortcut-modal': 'settings' }, ['SettingsRoot_x_panel']), null],
  ]) {
    const container = expectedContainer ?? host;
    markedHosts.add(container);
    activeHosts.push(host);
    onMutations([{ addedNodes: [container], removedNodes: [] }]);
    assert.equal(root.getAttribute('data-bot-glance-fullpanel'), '1');
    assert.equal(container.getAttribute('data-bot-glance-fullpanel-host'), '1');
    activeHosts.splice(activeHosts.indexOf(host), 1);
    onMutations([{ addedNodes: [], removedNodes: [container] }]);
    assert.equal(root.getAttribute('data-bot-glance-fullpanel'), null);
    assert.equal(container.getAttribute('data-bot-glance-fullpanel-host'), null);
  }
});

test('模型选择浮层（position-area + 回退链）也被接管：关掉 position-area、回退链与自对齐', () => {
  const page = mount({
    top: 393,
    bottom: 429,
    height: 110,
    viewport: 768,
    side: null,
    positionArea: 'span-left top',
    justifySelf: 'safe end',
    marginTop: 12,
    marginBottom: 8,
    anchorKind: 'computed',
  });
  page.appear();
  for (const declaration of [
    'align-self:auto!important',
    'position-try-fallbacks:none!important',
    'position-area:none!important',
    'justify-self:auto!important',
    'left:auto!important',
    'right:anchor(right)!important',
  ]) {
    assert.ok(page.writes.includes(declaration), declaration);
  }
  // 上方：菜单自己的 margin-bottom 8px 已经提供了间距，不再加 GAP。
  assert.deepEqual(page.lastDeclarations().slice(2), [
    'top:auto!important',
    'bottom:calc(anchor(top) + 0px)!important',
  ]);
});

test('模型选择浮层上方放不下时翻到下方，并按 margin-top 留出间距', () => {
  const page = mount({
    top: 80,
    bottom: 116,
    height: 110,
    viewport: 260,
    side: null,
    positionArea: 'span-left top',
    justifySelf: 'safe end',
    marginTop: 12,
    marginBottom: 8,
    anchorKind: 'computed',
  });
  page.appear();
  // 上方 80 - 8 - 110 < 12 放不下；下方 116 + 12 + 110 <= 248 放得下。
  assert.deepEqual(page.lastDeclarations().slice(2), [
    'top:max(12px, calc(anchor(bottom) + 0px))!important',
    'bottom:auto!important',
  ]);
});

test('position-area 菜单横向按原对齐方向：justify-self 起点对齐时锚在锚点左边', () => {
  const page = mount({
    top: 393,
    bottom: 429,
    side: null,
    positionArea: 'top span-right',
    justifySelf: 'safe start',
    anchorKind: 'computed',
  });
  page.appear();
  assert.ok(page.writes.includes('left:anchor(left)!important'));
  assert.ok(page.writes.includes('right:auto!important'));
  assert.ok(!page.writes.includes('right:anchor(right)!important'));
});

test('没有 data-anchor-side 也没有 position-area 的菜单浮层保持内核原样', () => {
  const page = mount({ top: 393, bottom: 429, side: null });
  page.appear();
  assert.deepEqual(page.writes, []);
});
