import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import { schemaEntries } from '../lib/schema.js';
import { messagesFor } from '../lib/i18n.js';

const RAMP = ['#000000', '#111111', '#222222', '#333333', '#666666', '#999999', '#cccccc', '#ffffff'];
const NOTE = { text: '颜色说明', action: '前往', navLabels: ['dsh-glance', '桌面伴侣'] };
const HEX = /^#[0-9a-f]{6}$/;

// 跨 vm 上下文的对象原型不同，比较前先过一遍 JSON。
const plain = value => JSON.parse(JSON.stringify(value));

// 只支持分块用到的选择器：标签、.类、[属性]、[属性="值"]，以及空格分隔的后代关系。
function matches(node, selector) {
  const is = (element, text) => {
    const tag = text.match(/^[a-z]+/);
    if (tag && element.tagName !== tag[0].toUpperCase()) return false;
    for (const [, name] of text.matchAll(/\.([\w-]+)/g)) {
      if (!element.className.split(/\s+/).includes(name)) return false;
    }
    for (const [, name, value] of text.matchAll(/\[([\w-]+)(?:="([^"]*)")?\]/g)) {
      if (!(name in element.attrs)) return false;
      if (value !== undefined && element.attrs[name] !== value) return false;
    }
    return true;
  };
  const chain = selector.split(' ');
  if (!is(node, chain.pop())) return false;
  let ancestor = node.parentElement;
  for (const part of chain.reverse()) {
    while (ancestor && !is(ancestor, part)) ancestor = ancestor.parentElement;
    if (!ancestor) return false;
    ancestor = ancestor.parentElement;
  }
  return true;
}

const descendants = node => node.children.flatMap(child => [child, ...descendants(child)]);

// 够用的假 DOM：元素树、上面那几种选择器、可手动触发的 MutationObserver。
class FakeElement {
  constructor(tag) {
    this.tagName = tag.toUpperCase();
    this.children = [];
    this.parentElement = null;
    this.attrs = {};
    this.listeners = {};
    this.className = '';
    this.textContent = '';
  }
  appendChild(child) {
    child.parentElement = this;
    this.children.push(child);
    return child;
  }
  after(node) {
    const siblings = this.parentElement.children;
    node.parentElement = this.parentElement;
    siblings.splice(siblings.indexOf(this) + 1, 0, node);
  }
  remove() {
    if (!this.parentElement) return;
    const siblings = this.parentElement.children;
    siblings.splice(siblings.indexOf(this), 1);
    this.parentElement = null;
  }
  get previousElementSibling() {
    const siblings = this.parentElement.children;
    return siblings[siblings.indexOf(this) - 1] ?? null;
  }
  get firstElementChild() {
    return this.children[0] ?? null;
  }
  get nextElementSibling() {
    const siblings = this.parentElement.children;
    return siblings[siblings.indexOf(this) + 1] ?? null;
  }
  setAttribute(name, value) {
    this.attrs[name] = value;
  }
  addEventListener(type, listener) {
    (this.listeners[type] ??= []).push(listener);
  }
  click() {
    for (const listener of this.listeners.click ?? []) listener();
  }
  querySelector(selector) {
    return this.querySelectorAll(selector)[0] ?? null;
  }
  closest(selector) {
    for (let node = this; node; node = node.parentElement) {
      if (matches(node, selector)) return node;
    }
    return null;
  }
  querySelectorAll(selector) {
    return descendants(this).filter(node => matches(node, selector));
  }
}

function fakeHub() {
  const registrations = [];
  return {
    registrations,
    registerTheme(id, theme) {
      const record = { id, theme, released: false };
      registrations.push(record);
      return () => {
        record.released = true;
      };
    },
  };
}

function fakeBrowser(window = {}) {
  const observers = [];
  const document = {
    baseURI: 'http://example.test/',
    body: new FakeElement('body'),
    head: new FakeElement('head'),
    createElement: tag => new FakeElement(tag),
    querySelectorAll(selector) {
      return [...descendants(document.body), ...descendants(document.head)].filter(node =>
        matches(node, selector),
      );
    },
  };
  document.querySelector = selector => document.querySelectorAll(selector)[0] ?? null;
  return {
    document,
    observers,
    window,
    // 主题覆盖层要先读到 DSH 调色板原值才会套用，给它一份最小的。
    globals: {
      document,
      getComputedStyle: () => ({ length: 1, item: () => '--dsw-static-neutral-0', getPropertyValue: () => '#000000' }),
      MutationObserver: class {
        constructor(callback) {
          this.callback = callback;
          this.disconnected = false;
          observers.push(this);
        }
        observe(target) {
          this.target = target;
        }
        disconnect() {
          this.disconnected = true;
        }
      },
    },
    // 触发观察某个节点的全部观察器（已断开的除外）。
    fire(target) {
      for (const observer of observers) {
        if (observer.target === target && !observer.disconnected) observer.callback();
      }
    },
  };
}

const CHUNK_URL = new URL('../lib/client.dsbot.js', import.meta.url);

async function loadChunk(globals, window = {}) {
  const code = await readFile(CHUNK_URL, 'utf8');
  let registration = null;
  const context = vm.createContext({
    console,
    ...globals,
    window: { ...window, __ModuleLoader__: { load(info) {
      registration = info;
    } } },
  });
  new vm.Script(code, { filename: 'lib/client.dsbot.js' }).runInContext(context);
  return { dsBot: registration.factory(), window: context.window };
}

const schemeInput = (extra = {}) => ({
  name: 'Nord',
  ramp: RAMP,
  accentLight: '#4176e6',
  accentDark: '#7aaaff',
  note: NOTE,
  ...extra,
});

const themesOf = hub => hub.registrations.map(record => plain(record.theme));

test('toDsBotTheme：深色界面把坡道暗端铺在背景、亮端留给文字，浅色界面反过来，卡片都比画布略浮起', async () => {
  const { dsBot } = await loadChunk({});
  const theme = plain(dsBot.toDsBotTheme(schemeInput()));
  assert.equal(theme.label, 'Nord');
  assert.deepEqual(theme.dark, {
    bg: '#000000',
    sidebar: '#111111',
    bubble: '#222222',
    card: '#1a1a1a',
    text: '#ffffff',
    user: '#ffffff',
    userText: '#000000',
    accent: '#7aaaff',
  });
  assert.deepEqual(theme.light, {
    bg: '#f2f2f2',
    sidebar: '#e6e6e6',
    bubble: '#cccccc',
    card: '#ffffff',
    text: '#000000',
    user: '#000000',
    userText: '#ffffff',
    accent: '#4176e6',
  });
  // 兜底规则跟着主题走：DS Bot 会把它拼在自己那份声明的最后，压过以前手选的强调色。
  // 浅蓝不够深，上面的文字按 DS Bot 的判定用墨色。
  assert.equal(
    theme.css,
    'html body{--bt-accent:#4176e6;--bt-accent-ink:#ffffff}' +
      'html body[data-ds-dark-theme]{--bt-accent:#7aaaff;--bt-accent-ink:#141414}',
  );
});

test('toDsBotTheme：「DSH 默认」原样回填 DS Bot 内置的 DeepSeek 主题，并同样带上兜底', async () => {
  const { dsBot } = await loadChunk({});
  const theme = plain(dsBot.toDsBotTheme({ defaultLook: true, note: NOTE }));
  assert.equal(theme.label, 'DeepSeek');
  assert.deepEqual(
    Object.keys(theme.light).sort(),
    ['accent', 'bg', 'bubble', 'card', 'sidebar', 'text', 'user', 'userText'],
  );
  assert.equal(theme.light.bg, '#fcfcfc');
  assert.equal(theme.light.text, '#141414');
  assert.equal(theme.dark.bg, '#141414');
  assert.equal(theme.dark.text, '#f2f2f2');
  assert.equal(theme.light.accent, '#4d6bfe');
  assert.match(theme.css, /html body\{--bt-accent:#4d6bfe/);
});

test('toDsBotTheme：坡道退化时不抛错，产出仍是合法颜色；输入非法时直接报错', async () => {
  const { dsBot } = await loadChunk({});
  for (const ramp of [['#123456'], ['#101010', '#f0f0f0']]) {
    for (const mode of ['light', 'dark']) {
      for (const value of Object.values(plain(dsBot.toDsBotTheme(schemeInput({ ramp })))[mode])) {
        assert.match(value, HEX);
      }
    }
  }
  const typeError = { name: 'TypeError' };
  assert.throws(() => dsBot.toDsBotTheme(schemeInput({ ramp: [] })), { ...typeError, message: 'ramp' });
  assert.throws(() => dsBot.toDsBotTheme(schemeInput({ ramp: ['#fff'] })), typeError);
  assert.throws(() => dsBot.toDsBotTheme(schemeInput({ accentLight: 'blue' })), typeError);
});

test('accentInk：沿用 DS Bot 的判定，够深的强调色配白字，其余配墨字', async () => {
  const { dsBot } = await loadChunk({});
  assert.equal(dsBot.accentInk('#4176e6'), '#ffffff');
  // Nord 的红对白字的对比度是 4.10，刚好低于 DS Bot 的阈值 4.2。
  assert.equal(dsBot.accentInk('#bf616a'), '#141414');
  assert.equal(dsBot.accentInk('#7aaaff'), '#141414');
  assert.equal(dsBot.accentInk('#ebcb8b'), '#141414');
});

test('隐藏样式只认主题网格、强调色行和「颜色」区块并带 !important，不波及同样带颜色输入的「窗口背景」', async () => {
  const { dsBot } = await loadChunk({});
  assert.match(
    dsBot.HIDE_CSS.trimStart(),
    /^\[data-tour="theme-grid"\],\[data-setting="accent"\],\.bt-set-section:has\(\[data-setting="color-accent"\]\)\{display:none!important\}/,
  );
  assert.doesNotMatch(dsBot.HIDE_CSS, /bt-look-cin/);
  assert.doesNotMatch(dsBot.HIDE_CSS, /window-background/);
});

test('setTheme：DS Bot 已在场时立即把同一个主题注册到 5 个内置主题 id，注入隐藏样式并开始观察设置弹窗', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser();
  const { dsBot, window } = await loadChunk(browser.globals, { dshBot: hub });
  dsBot.setTheme(schemeInput());
  assert.deepEqual(
    hub.registrations.map(record => record.id),
    ['deepseek', 'mono', 'paper', 'moonlight', 'fei'],
  );
  assert.deepEqual(new Set(themesOf(hub).map(theme => theme.label)), new Set(['Nord']));
  assert.equal(browser.document.head.children.length, 1);
  assert.equal(browser.document.head.children[0].attrs['data-plugin-css'], 'dsh-glance-dsbot');
  assert.equal(browser.document.head.children[0].textContent, dsBot.HIDE_CSS);
  assert.deepEqual(
    browser.observers.map(observer => observer.target),
    [browser.document.body, browser.document.head],
    '先看 body 的增删并盯着 head 里的 settings-theme 样式',
  );
  assert.equal(window.dshBotQueue, undefined, 'hub 已在时不去动注册队列');
});

test('setTheme：DS Bot 比本插件晚加载时先挂进它的注册队列，认领前什么都不注入', async () => {
  const browser = fakeBrowser();
  const { dsBot, window } = await loadChunk(browser.globals);
  dsBot.setTheme(schemeInput());
  assert.equal(window.dshBotQueue.length, 1, '队列由本插件先建好');
  assert.equal(browser.document.head.children.length, 0);
  assert.equal(browser.observers.length, 0);

  // 期间又改了几次配色：只保留最后一份，不往队列里堆任务。
  dsBot.setTheme(schemeInput({ name: 'One Dark' }));
  dsBot.setTheme(schemeInput({ name: 'Nord' }));
  assert.equal(window.dshBotQueue.length, 1);

  const hub = fakeHub();
  for (const task of [...window.dshBotQueue]) task(hub);
  assert.equal(hub.registrations.length, 5);
  assert.deepEqual(new Set(themesOf(hub).map(theme => theme.label)), new Set(['Nord']));
  assert.equal(browser.document.head.children.length, 1);
  assert.equal(browser.observers.length, 2);
});

test('setTheme：DS Bot 不在场时永远是空操作，不留任何样式和观察器', async () => {
  const browser = fakeBrowser();
  const { dsBot, window } = await loadChunk(browser.globals);
  dsBot.setTheme(schemeInput());
  dsBot.clearTheme();
  assert.equal(window.dshBotQueue.length, 1, '队列里的任务没人认领');
  assert.equal(browser.document.head.children.length, 0);
  assert.equal(browser.observers.length, 0);
});

test('setTheme：相同的输入不重复注册，输入变了才整批换成新主题', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: hub });
  dsBot.setTheme(schemeInput());
  dsBot.setTheme(schemeInput());
  assert.equal(hub.registrations.length, 5, '拖动色块时主入口会连续下发相同的输入');

  dsBot.setTheme(schemeInput({ name: 'One Dark' }));
  assert.equal(hub.registrations.length, 10);
  assert.ok(hub.registrations.slice(0, 5).every(record => record.released), '旧主题先注销');
  assert.deepEqual(new Set(themesOf(hub).slice(5).map(theme => theme.label)), new Set(['One Dark']));
  assert.equal(browser.document.head.children.length, 1, '样式不重复');
  assert.equal(browser.observers.length, 2);
});

// 搭出设置弹窗里的外观页：主题区块（里面是主题网格）后面紧跟「颜色」区块。
function mountAppearancePage(browser) {
  const dialog = new FakeElement('div');
  dialog.className = 'bt-settings';
  const page = new FakeElement('div');
  const theme = new FakeElement('section');
  const grid = new FakeElement('div');
  grid.setAttribute('data-tour', 'theme-grid');
  theme.appendChild(grid);
  const colors = new FakeElement('section');
  const accent = new FakeElement('div');
  accent.setAttribute('data-setting', 'color-accent');
  colors.appendChild(accent);
  page.appendChild(theme);
  page.appendChild(colors);
  const nav = new FakeElement('nav');
  nav.className = 'bt-settings-nav';
  const item = new FakeElement('button');
  item.className = 'bt-settings-item';
  const label = new FakeElement('span');
  label.className = 'bt-settings-label';
  label.textContent = 'dsh-glance';
  item.appendChild(label);
  nav.appendChild(item);
  dialog.appendChild(page);
  dialog.appendChild(nav);
  browser.document.body.appendChild(dialog);
  return { dialog, theme, item, label };
}

const notesIn = browser => browser.document.body.querySelectorAll('[data-dsh-glance-dsbot-note]');

test('指引：设置弹窗出现后插在「主题」区块后面，带文案和跳转按钮；重复同步不重复插入', async () => {
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: fakeHub() });
  dsBot.setTheme(schemeInput());
  assert.equal(notesIn(browser).length, 0, '弹窗还没打开');

  const page = mountAppearancePage(browser);
  browser.fire(browser.document.body);
  assert.equal(notesIn(browser).length, 1);
  const [note] = notesIn(browser);
  assert.equal(note.previousElementSibling, page.theme, '藏掉的主题网格与「颜色」区块共用这一条指引');
  assert.equal(note.children[0].textContent, NOTE.text);
  assert.equal(note.children[1].tagName, 'BUTTON');
  assert.equal(note.children[1].textContent, NOTE.action);
  assert.deepEqual(
    browser.observers.map(observer => observer.target),
    [browser.document.body, browser.document.head, page.dialog],
    '弹窗出现后再观察它的内部',
  );

  // 弹窗内部的任何变化都会再同步一次：已就位就不动。
  browser.fire(page.dialog);
  browser.fire(page.dialog);
  assert.deepEqual(notesIn(browser), [note]);
});

test('指引：被界面重渲染挤掉后会重新插回；弹窗关闭后停止观察它的内部', async () => {
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: fakeHub() });
  dsBot.setTheme(schemeInput());
  const page = mountAppearancePage(browser);
  browser.fire(browser.document.body);
  const [first] = notesIn(browser);
  first.remove();
  browser.fire(page.dialog);
  assert.equal(notesIn(browser).length, 1);
  assert.notEqual(notesIn(browser)[0], first);

  const dialogObserver = browser.observers.find(observer => observer.target === page.dialog);
  page.dialog.remove();
  browser.fire(browser.document.body);
  assert.equal(dialogObserver.disconnected, true);
  assert.equal(notesIn(browser).length, 0, '指引是弹窗的子孙，随弹窗一起移除');
});

test('指引：文案没到时不插入；跳转按钮按导航项的两个候选名字找「桌面伴侣」，找不到就静默不动', async () => {
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: fakeHub() });
  dsBot.setTheme(schemeInput({ note: { text: '', action: '', navLabels: NOTE.navLabels } }));
  const page = mountAppearancePage(browser);
  browser.fire(browser.document.body);
  assert.equal(notesIn(browser).length, 0, '字典没到时不把键名摆出来');

  let clicked = 0;
  page.item.click = () => {
    clicked += 1;
  };
  dsBot.setTheme(schemeInput());
  browser.fire(page.dialog);
  notesIn(browser)[0].children[1].click();
  assert.equal(clicked, 1, 'DS Bot 的导航行可能仍显示注册名');

  page.label.textContent = NOTE.navLabels[1];
  notesIn(browser)[0].children[1].click();
  assert.equal(clicked, 2, '字典到了之后显示本地化名字');

  page.label.textContent = '不相关的项';
  notesIn(browser)[0].children[1].click();
  assert.equal(clicked, 2);
});

test('指引：换了界面语言就原位换文案和按钮文字，不重建节点；按钮点的时候才读导航名', async () => {
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: fakeHub() });
  const english = { text: 'Colors follow Desktop Companion', action: 'Open', navLabels: ['dsh-glance', 'Desktop Companion'] };
  // 构建按钮时本插件的导航行还叫注册名。
  dsBot.setTheme(schemeInput({ note: { ...NOTE, navLabels: ['dsh-glance'] } }));
  const page = mountAppearancePage(browser);
  browser.fire(browser.document.body);
  const [note] = notesIn(browser);
  const button = note.children[1];
  let clicked = 0;
  page.item.click = () => {
    clicked += 1;
  };

  // 弹窗一直开着、内部没有任何变化：只换了语言也要立刻跟上。
  dsBot.setTheme(schemeInput({ note: english }));
  assert.deepEqual(notesIn(browser), [note], '同一个节点，没有重建');
  assert.equal(note.children[0].textContent, english.text);
  assert.equal(note.children[1], button);
  assert.equal(button.textContent, english.action);

  // 弹窗内部的变化触发的同步同样只换文字。
  dsBot.setTheme(schemeInput({ note: { ...english, text: NOTE.text } }));
  browser.fire(page.dialog);
  assert.deepEqual(notesIn(browser), [note]);
  assert.equal(note.children[0].textContent, NOTE.text);

  // 字典到了以后那一行改了名：按钮必须拿最新的名字去找。
  page.label.textContent = 'Desktop Companion';
  dsBot.setTheme(schemeInput({ note: english }));
  button.click();
  assert.equal(clicked, 1, '点的时候读最新的导航名，而不是构建按钮时记下的');

  // 按钮文字没了就摘掉按钮，回来再加上。
  dsBot.setTheme(schemeInput({ note: { ...english, action: '' } }));
  assert.equal(note.children.length, 1, '没有按钮文字就不留空按钮');
  assert.deepEqual(notesIn(browser), [note]);
  dsBot.setTheme(schemeInput({ note: english }));
  assert.equal(note.children.length, 2);
  assert.equal(note.children[1].textContent, english.action);
});

test('clearTheme：注销全部主题、撤掉样式与指引、停止观察，可重复调用', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: hub });
  dsBot.setTheme(schemeInput());
  mountAppearancePage(browser);
  browser.fire(browser.document.body);
  assert.equal(notesIn(browser).length, 1);

  dsBot.clearTheme();
  dsBot.clearTheme();
  assert.ok(hub.registrations.every(record => record.released));
  assert.equal(browser.document.head.children.length, 0);
  assert.ok(browser.observers.every(observer => observer.disconnected));
  assert.equal(notesIn(browser).length, 0);
});

// 主入口 + 真实分块 + 假 DS Bot：校验主入口交给分块的东西。
async function loadPlugin(browser, { dshBot, withTheme = true } = {}) {
  const entry = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  const chunk = await readFile(CHUNK_URL, 'utf8');
  const registrations = [];
  const context = vm.createContext({
    console,
    URL,
    setTimeout,
    clearTimeout,
    ...browser.globals,
    window: {
      ...browser.window,
      __ModuleLoader__: {
        load(info) {
          registrations.push(info);
        },
      },
    },
  });
  new vm.Script(chunk, { filename: 'lib/client.dsbot.js' }).runInContext(context);
  new vm.Script(entry, { filename: 'lib/client.js' }).runInContext(context);
  const dsBotModule = registrations.find(info => info.chunk).factory();
  const react = {
    createElement: () => null,
    useState: initial => [initial, () => {}],
    useEffect: () => {},
    useCallback: fn => fn,
  };
  const plugin = registrations
    .find(info => !info.chunk)
    .factory(specifier => (specifier === './client.dsbot.js' ? dsBotModule : react));
  const overrides = [];
  const cleanups = [];
  plugin.apply({
    theme: withTheme
      ? {
          overrideTokens(source, tokens) {
            overrides.push({ source, tokens });
            return () => {};
          },
        }
      : undefined,
    effect(fn) {
      cleanups.push(fn());
    },
    slots: {
      inject(_key, callback) {
        const iterator = callback();
        iterator.next();
        return callback;
      },
      register() {
        return () => {};
      },
    },
  });
  return { plugin, overrides, cleanups };
}

test('主入口把配色方案交给分块：坡道由暗到亮，深色界面的强调色只在 base24 暗色方案下取亮色变体', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser({ dshBot: hub });
  const { plugin, overrides } = await loadPlugin(browser);
  const onedark = plugin.SCHEMES.onedark.colors;
  plugin.applyTheme({ palette: 'onedark', variant: 'base24', custom_colors: '' }, schemaEntries());
  assert.equal(hub.registrations.length, 5);
  const [theme] = themesOf(hub);
  // 字典还没到：主题名先落方案 id。
  assert.equal(theme.label, 'onedark');
  assert.equal(theme.dark.bg, onedark[17], 'base24 多出来的最深一档是深色界面的画布');
  assert.equal(theme.light.text, onedark[17], 'base24 多出来的最深一档在浅色界面里当墨色');
  assert.equal(theme.dark.accent, onedark[22], '深色界面用亮色变体');
  assert.equal(theme.light.accent, onedark[13]);
  assert.equal(overrides.length, 1, 'DSH 调色板的覆盖层照常下发');

  plugin.applyTheme({ palette: 'onedark', variant: 'base16', custom_colors: '' }, schemaEntries());
  assert.equal(hub.registrations.length, 10);
  const base16 = themesOf(hub)[5];
  assert.equal(base16.dark.bg, onedark[0], 'base16 只用经典 16 色');
  assert.equal(base16.dark.accent, onedark[13]);

  plugin.applyTheme({ palette: 'solarized-light', variant: 'base24', custom_colors: '' }, schemaEntries());
  assert.equal(
    themesOf(hub)[10].dark.accent,
    plugin.SCHEMES['solarized-light'].colors[13],
    '浅色方案不套用亮色变体',
  );
});

test('主入口每个分支都下发：「DSH 默认」、无效自定义配色、读不到配置都让 DS Bot 显示默认观感；没有主题服务时照样接管', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser({ dshBot: hub });
  const { plugin, overrides } = await loadPlugin(browser, { withTheme: false });
  assert.equal(overrides.length, 0);
  for (const theme of [
    { palette: 'dsh', variant: 'base24', custom_colors: '' },
    { palette: 'custom', custom_colors: '{bad json' },
    null,
  ]) {
    plugin.applyTheme(theme);
  }
  assert.deepEqual(new Set(themesOf(hub).map(theme => theme.label)), new Set(['DeepSeek']));
  assert.equal(themesOf(hub)[0].light.bg, '#fcfcfc');
  assert.equal(hub.registrations.length, 5, '默认观感只注册一次');
});

test('字典到达后主入口重新下发：主题名换成方案名，指引换成翻译后的文案；停用时把 DS Bot 的内置主题放回去', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser({ dshBot: hub });
  // 配置先回、字典晚 15ms：启动时的真实顺序。
  Object.assign(browser.globals, {
    navigator: { languages: ['zh-CN'] },
    fetch: async url => {
      if (!url.endsWith('/api/dsh-glance/i18n')) {
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ok: true,
            config: { theme: { palette: 'nord', variant: 'base24', custom_colors: '' } },
            schema: schemaEntries(),
          }),
        };
      }
      await new Promise(resolve => setTimeout(resolve, 15));
      return {
        ok: true,
        status: 200,
        json: async () => ({ ok: true, locale: 'zh-CN', messages: messagesFor('zh-CN') }),
      };
    },
  });
  const { cleanups } = await loadPlugin(browser);
  await new Promise(resolve => setTimeout(resolve, 5));
  assert.deepEqual(new Set(themesOf(hub).map(theme => theme.label)), new Set(['nord']), '字典到达前先落方案 id');

  await new Promise(resolve => setTimeout(resolve, 40));
  assert.equal(themesOf(hub).length, 10, '字典到达后整批重新下发');
  assert.deepEqual(new Set(themesOf(hub).slice(5).map(theme => theme.label)), new Set(['Nord']));

  const messages = messagesFor('zh-CN');
  const page = mountAppearancePage(browser);
  browser.fire(browser.document.body);
  const [note] = notesIn(browser);
  assert.equal(note.children[0].textContent, messages['ui.dsbot.managed_note']);
  assert.equal(note.children[1].textContent, messages['ui.dsbot.managed_go']);
  page.label.textContent = 'dsh-glance';
  let clicked = 0;
  page.item.click = () => {
    clicked += 1;
  };
  note.children[1].click();
  assert.equal(clicked, 1, '导航行还显示注册名时能跳');
  page.label.textContent = messages['ui.nav.label'];
  note.children[1].click();
  assert.equal(clicked, 2, '导航行重画成本地化名字后也能跳');

  for (const cleanup of cleanups) cleanup();
  assert.ok(hub.registrations.every(record => record.released));
  assert.equal(browser.document.head.children.length, 0);
  assert.ok(browser.observers.every(observer => observer.disconnected));
});

test('DS Bot 设置壳的 settings-theme 样式：主题切换、弹窗重开都同步成当前主题，停用时恢复默认主题', async () => {
  const hub = fakeHub();
  const browser = fakeBrowser();
  const { dsBot } = await loadChunk(browser.globals, { dshBot: hub });

  // 与 DS Bot 0.4.15 的 themeVars 同式的变量表：浅/深两段、强调色与派生色都齐全。
  const theme = plain(dsBot.toDsBotTheme(schemeInput()));
  const css = dsBot.dsBotThemeCss(theme);
  assert.ok(css.includes('html body{'));
  assert.ok(css.includes('html body[data-ds-dark-theme]{'));
  for (const [needle, why] of [
    ['--bt-ink:#000000', '浅色用暗端作墨色'],
    ['--bt-ink:#ffffff', '深色用亮端作墨色'],
    ['--bt-ink-2:rgba(0,0,0,0.6)', '次级文字按墨色透明度派生'],
    ['--bt-line-2:rgba(0,0,0,0.15)', '描边按墨色透明度派生'],
    ['--bt-hover:rgba(119,119,119,.09)', '浅色悬停色与 DS Bot 一致'],
    ['--bt-hover:rgba(160,160,160,.12)', '深色悬停色与 DS Bot 一致'],
    ['--bt-tag-bg:rgba(0,0,0,0.06)', '浅色标签底色与 DS Bot 一致'],
    ['--bt-tag-bg:rgba(255,255,255,0.09)', '深色标签底色与 DS Bot 一致'],
    ['--bt-warn:#8a5a00', '浅色警告色与 DS Bot 一致'],
    ['--bt-warn:#f0b84a', '深色警告色与 DS Bot 一致'],
    ['--bt-sidebar:var(--bt-skin-sidebar, #e6e6e6)', '侧栏保留皮肤变量回退'],
    ['--bt-main:var(--bt-skin-main, #f2f2f2)', '主背景保留皮肤变量回退'],
    ['--bt-accent:#4176e6', '浅色强调色'],
    ['--bt-accent:#7aaaff', '深色强调色'],
  ]) {
    assert.ok(css.includes(needle), `${why}：${needle}`);
  }
  for (const key of [
    '--bt-ink', '--bt-ink-2', '--bt-ink-3', '--bt-bubble', '--bt-sidebar', '--bt-main',
    '--bt-solid-main', '--bt-card', '--bt-line', '--bt-line-2', '--bt-hover', '--bt-active',
    '--bt-accent', '--bt-accent-ink', '--bt-user', '--bt-user-ink', '--bt-tag-bg', '--bt-tag-ink', '--bt-warn',
  ]) {
    assert.ok(css.includes(`${key}:`), `缺少变量 ${key}`);
  }

  // 弹窗先于主题注册打开：DS Bot 已安装旧主题的 settings-theme 样式，setTheme 立即把它同步成当前主题。
  const sheet = browser.document.createElement('style');
  sheet.setAttribute('data-dsh-bot', 'settings-theme');
  sheet.textContent = 'html body{--bt-main:#faf6ee}';
  browser.document.head.appendChild(sheet);
  dsBot.setTheme(schemeInput());
  assert.equal(sheet.textContent, dsBot.dsBotThemeCss(plain(dsBot.toDsBotTheme(schemeInput()))));
  assert.equal(browser.document.querySelectorAll('style[data-dsh-bot="settings-theme"]').length, 1);

  // 弹窗关闭再打开：DS Bot 重新插一份按旧主题生成的 settings-theme，head 观察器立即同步。
  sheet.remove();
  const reopened = browser.document.createElement('style');
  reopened.setAttribute('data-dsh-bot', 'settings-theme');
  reopened.textContent = 'html body{--bt-main:#faf6ee}';
  browser.document.head.appendChild(reopened);
  browser.fire(browser.document.head);
  assert.equal(reopened.textContent, css);

  // 在设置弹窗里切换主题：settings-theme 随注册表即时更新。
  dsBot.setTheme(schemeInput({ name: 'One Dark', accentLight: '#ff0000', accentDark: '#00ff00' }));
  assert.ok(reopened.textContent.includes('--bt-accent:#ff0000'));
  assert.ok(reopened.textContent.includes('--bt-accent:#00ff00'));
  assert.equal(browser.document.querySelectorAll('style[data-dsh-bot="settings-theme"]').length, 1);

  // 没有 settings-theme 时不凭空创建它（主 shell 的主题由 DS Bot 的 theme 样式负责）。
  const fresh = fakeBrowser();
  const loaded = await loadChunk(fresh.globals, { dshBot: fakeHub() });
  loaded.dsBot.setTheme(schemeInput());
  assert.equal(fresh.document.querySelectorAll('style[data-dsh-bot="settings-theme"]').length, 0);

  // 停用插件：已安装的 settings-theme 回到 DS Bot 默认主题，观察器全部断开。
  dsBot.clearTheme();
  assert.ok(reopened.textContent.includes('--bt-main:var(--bt-skin-main, #fcfcfc)'));
  assert.ok(reopened.textContent.includes('--bt-main:var(--bt-skin-main, #141414)'));
  assert.ok(browser.observers.every(observer => observer.disconnected));
});
