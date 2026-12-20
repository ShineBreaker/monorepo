import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import { THEME_PALETTES, defaultConfig, schemaEntries } from '../lib/schema.js';
import { messagesFor } from '../lib/i18n.js';

async function loadClient(extraGlobals = {}) {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  let loaded = null;
  const context = vm.createContext({
    window: {
      __ModuleLoader__: {
        load(info) {
          loaded = info;
        },
      },
    },
    console,
    URL,
    ...extraGlobals,
  });
  new vm.Script(code, { filename: 'lib/client.js' }).runInContext(context);
  assert.ok(loaded, '应当调用 window.__ModuleLoader__.load');
  return { loaded, context, code };
}

function simpleReactStub() {
  return {
    createElement: () => null,
    useState: initial => [initial, () => {}],
    useEffect: () => {},
    useCallback: fn => fn,
  };
}

function registerPlugin(loaded, react) {
  const requested = [];
  const plugin = loaded.factory(specifier => {
    requested.push(specifier);
    assert.equal(specifier, 'react');
    return react;
  });
  let injectedKey = null;
  let injectedCallback = null;
  let registration = null;
  const ctx = {
    slots: {
      inject(key, callback) {
        injectedKey = key;
        injectedCallback = callback;
        return callback;
      },
      register(descriptor, component) {
        registration = { descriptor, component };
        return () => {};
      },
    },
  };
  plugin.apply(ctx);
  const iterator = injectedCallback();
  iterator.next();
  return { plugin, requested, injectedKey, injectedCallback, registration, ctx };
}

function createHookHarness(Component) {
  const hooks = [];
  let cursor = 0;
  let pendingEffects = [];
  let currentTree = null;

  function depsChanged(previous, next) {
    if (!previous || !next) return true;
    if (previous.length !== next.length) return true;
    for (let index = 0; index < previous.length; index += 1) {
      if (!Object.is(previous[index], next[index])) return true;
    }
    return false;
  }

  const ReactImpl = {
    createElement(type, props, ...children) {
      const childList =
        children.length === 0 ? undefined : children.length === 1 ? children[0] : children;
      return { type, props: { ...(props || {}), children: childList } };
    },
    useState(initial) {
      const index = cursor;
      cursor += 1;
      if (!hooks[index]) {
        hooks[index] = {
          kind: 'state',
          value: typeof initial === 'function' ? initial() : initial,
        };
      }
      const slot = hooks[index];
      const setValue = next => {
        slot.value = typeof next === 'function' ? next(slot.value) : next;
        render();
      };
      return [slot.value, setValue];
    },
    useEffect(fn, deps) {
      const index = cursor;
      cursor += 1;
      if (!hooks[index]) {
        hooks[index] = { kind: 'effect', deps, mounted: false };
      }
      const slot = hooks[index];
      if (!slot.mounted || depsChanged(slot.deps, deps)) {
        slot.mounted = true;
        slot.deps = deps;
        pendingEffects.push(fn);
      }
    },
    useCallback(fn, deps) {
      const index = cursor;
      cursor += 1;
      if (!hooks[index]) {
        hooks[index] = { kind: 'callback', fn, deps };
      }
      const slot = hooks[index];
      if (depsChanged(slot.deps, deps)) {
        slot.fn = fn;
        slot.deps = deps;
      }
      return slot.fn;
    },
  };

  function render() {
    cursor = 0;
    pendingEffects = [];
    currentTree = Component({});
    const effects = pendingEffects;
    pendingEffects = [];
    for (const effect of effects) effect();
  }

  function expand(node) {
    if (node === null || node === undefined || node === false || node === true) return null;
    if (Array.isArray(node)) return node.map(expand).filter(part => part !== null);
    if (typeof node === 'string' || typeof node === 'number') return String(node);
    if (typeof node.type === 'function') return expand(node.type(node.props));
    return {
      type: node.type,
      props: node.props || {},
      children: expand((node.props || {}).children),
    };
  }

  return {
    ReactImpl,
    mount() {
      render();
    },
    rerender() {
      render();
    },
    tree() {
      return expand(currentTree);
    },
  };
}

function collectText(node, out = []) {
  if (node === null || node === undefined) return out;
  if (typeof node === 'string') {
    out.push(node);
    return out;
  }
  if (Array.isArray(node)) {
    for (const part of node) collectText(part, out);
    return out;
  }
  collectText(node.children, out);
  return out;
}

function findAll(node, predicate, out = []) {
  if (node === null || node === undefined) return out;
  if (typeof node === 'string') return out;
  if (Array.isArray(node)) {
    for (const part of node) findAll(part, predicate, out);
    return out;
  }
  if (predicate(node)) out.push(node);
  findAll(node.children, predicate, out);
  return out;
}

async function waitFor(predicate, label = 'condition') {
  for (let attempt = 0; attempt < 200; attempt += 1) {
    if (predicate()) return;
    await new Promise(resolve => setTimeout(resolve, 5));
  }
  assert.fail(`等待超时：${label}`);
}

test('client.js 是单文件经典脚本，工厂导出与 settings.section 注册形状符合 DSH 契约', async () => {
  const { loaded, code } = await loadClient();
  assert.equal(loaded.id, 'dsh-glance-plugin');
  assert.equal(typeof loaded.factory, 'function');

  const { plugin, requested, injectedKey, injectedCallback, registration } = registerPlugin(
    loaded,
    simpleReactStub(),
  );
  assert.deepEqual(requested, ['react']);
  assert.equal(plugin.name, 'dsh-glance-plugin');
  assert.deepEqual([...plugin.inject], ['slots', 'theme']);
  assert.equal(typeof plugin.apply, 'function');

  assert.equal(injectedKey, 'settings.section');
  assert.equal(typeof injectedCallback, 'function');
  assert.ok(registration, '应当通过 slots.register 注册组件');
  assert.equal(registration.descriptor.name, 'settings.section');
  assert.equal(registration.descriptor.id, 'dsh-glance');
  assert.equal(registration.descriptor.order, 40);
  // 无浏览器全局时 apply 不抛错，字典未加载前 label 返回品牌兜底。
  assert.equal(registration.descriptor.label(), 'dsh-glance');
  assert.equal(typeof registration.descriptor.inject, 'function');
  assert.deepEqual({ ...registration.descriptor.inject() }, {});
  assert.equal(typeof registration.component, 'function');

  assert.match(code, /data-plugin-css="dsh-glance"/);
  assert.match(code, /fetch\(configUrl\(\)/);
  assert.match(code, /method: 'POST'/);
  assert.match(code, /'content-type': 'application\/json'/);
  assert.match(code, /X-DSH-Glance-Locale/);
  assert.match(code, /ensureI18n\(\{ force: true \}\)/);
  assert.match(code, /role: 'status'/);
  assert.match(code, /'aria-busy': 'true'/);
  assert.match(code, /'aria-label': 'dsh-glance'/);
  assert.match(code, /i18n_error/);
});

test('apply 预取 /i18n 带语言请求头，字典到达后 label thunk 返回翻译', async () => {
  const calls = [];
  const fetchStub = async (url, init = {}) => {
    calls.push({ url, method: init.method ?? 'GET', headers: init.headers ?? {} });
    return {
      ok: true,
      status: 200,
      json: async () => ({
        ok: true,
        locale: 'en',
        messages: { 'ui.nav.label': 'Desktop Companion' },
      }),
    };
  };
  const { loaded } = await loadClient({
    document: { baseURI: 'http://example.test/app/', head: null },
    navigator: { languages: ['en-US', 'zh-CN'] },
    fetch: fetchStub,
  });
  const { registration } = registerPlugin(loaded, simpleReactStub());
  const descriptor = registration.descriptor;

  await waitFor(() => calls.length > 0, 'i18n prefetch');
  assert.equal(calls[0].url, 'http://example.test/app/api/dsh-glance/i18n');
  assert.equal(calls[0].method, 'GET');
  assert.equal(calls[0].headers['X-DSH-Glance-Locale'], 'en-US,zh-CN');

  await waitFor(() => descriptor.label() !== 'dsh-glance', 'translated label');
  assert.equal(descriptor.label(), 'Desktop Companion');
});

test('设置页中性壳、重试加载与保存切换语言强制刷新字典', async () => {
  const calls = [];
  const enMessages = messagesFor('en');
  const zhMessages = messagesFor('zh-CN');
  let i18nFailures = 1;
  let currentMessages = enMessages;
  const fetchStub = async (url, init = {}) => {
    const method = init.method ?? 'GET';
    calls.push({ url, method, headers: init.headers ?? {}, body: init.body });
    if (url.endsWith('/api/dsh-glance/i18n')) {
      if (i18nFailures > 0) {
        i18nFailures -= 1;
        return { ok: false, status: 403, json: async () => ({ ok: false }) };
      }
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: true,
          locale: currentMessages === zhMessages ? 'zh-CN' : 'en',
          messages: currentMessages,
        }),
      };
    }
    if (url.endsWith('/api/dsh-glance/config')) {
      if (method === 'GET') {
        const config = defaultConfig();
        config.ui.language = 'auto';
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ok: true,
            path: '/tmp/dsh-glance/config.toml',
            config,
            schema: schemaEntries(),
            pets: [],
            hiddenPets: [],
            managedAssets: false,
          }),
        };
      }
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: true,
          config: { ...defaultConfig(), ui: { language: 'zh-CN' } },
        }),
      };
    }
    return { ok: false, status: 404, json: async () => null };
  };

  const { loaded } = await loadClient({
    document: { baseURI: 'http://example.test/', head: null, getElementById: () => null },
    navigator: { languages: ['en-US'] },
    fetch: fetchStub,
  });

  let activeReactImpl = null;
  const ReactProxy = {
    createElement: (...args) => activeReactImpl.createElement(...args),
    useState: (...args) => activeReactImpl.useState(...args),
    useEffect: (...args) => activeReactImpl.useEffect(...args),
    useCallback: (...args) => activeReactImpl.useCallback(...args),
  };
  let captured = null;
  const plugin = loaded.factory(specifier => {
    assert.equal(specifier, 'react');
    return ReactProxy;
  });
  plugin.apply({
    slots: {
      inject(_key, callback) {
        const iterator = callback();
        iterator.next();
        return callback;
      },
      register(_descriptor, component) {
        captured = component;
        return () => {};
      },
    },
  });
  assert.equal(typeof captured, 'function');

  const harness = createHookHarness(captured);
  activeReactImpl = harness.ReactImpl;
  harness.mount();

  // 首次 /i18n 失败：只显示品牌名、HTTP 状态 token 与无文字 SVG 重试按钮。
  await waitFor(
    () => findAll(harness.tree(), node => node.type === 'button').length > 0,
    'neutral error shell',
  );
  const errorTree = harness.tree();
  const errorText = collectText(errorTree).join('');
  assert.ok(errorText.includes('dsh-glance'));
  assert.ok(errorText.includes('HTTP 403'));
  assert.equal(errorText.includes('ui.'), false);
  assert.equal(errorText.includes('桌面伴侣'), false);
  const retryButton = findAll(errorTree, node => node.type === 'button').find(
    node => node.props['aria-label'] === 'dsh-glance',
  );
  assert.ok(retryButton, '中性壳应包含无文字重试图标按钮');
  assert.ok(findAll(retryButton.children, node => node.type === 'svg').length > 0);

  // 重试：强制刷新 /i18n 后加载 /config。
  await retryButton.props.onClick();
  await waitFor(
    () => collectText(harness.tree()).join('').includes('Desktop Companion'),
    'english settings page',
  );
  const readyText = collectText(harness.tree()).join('');
  assert.ok(readyText.includes('Advanced settings'));
  assert.ok(readyText.includes('Save settings'));
  assert.equal(readyText.includes('桌面伴侣'), false);
  assert.ok(
    calls.some(
      call =>
        call.url.endsWith('/api/dsh-glance/i18n') &&
        call.headers['X-DSH-Glance-Locale'] === 'en-US',
    ),
  );
  assert.ok(
    calls.some(
      call =>
        call.url.endsWith('/api/dsh-glance/config') &&
        call.method === 'GET' &&
        call.headers['X-DSH-Glance-Locale'] === 'en-US',
    ),
  );
  const i18nCallCount = calls.filter(call => call.url.endsWith('/api/dsh-glance/i18n')).length;

  // 保存后语言从 auto -> zh-CN：再次强制刷新 /i18n 并切换界面文案。
  currentMessages = zhMessages;
  const saveButton = findAll(harness.tree(), node => node.type === 'button').find(
    node => typeof node.props.className === 'string' && node.props.className.includes('is-primary'),
  );
  assert.ok(saveButton, '就绪页应包含保存按钮');
  await saveButton.props.onClick();
  await waitFor(
    () => collectText(harness.tree()).join('').includes('桌面伴侣'),
    'chinese settings page after refresh',
  );
  const switchedText = collectText(harness.tree()).join('');
  assert.ok(switchedText.includes('高级设置'));
  assert.ok(switchedText.includes('保存设置'));
  const nextI18nCalls = calls.filter(call => call.url.endsWith('/api/dsh-glance/i18n'));
  assert.equal(nextI18nCalls.length, i18nCallCount + 1);
  const postCall = calls.find(
    call => call.url.endsWith('/api/dsh-glance/config') && call.method === 'POST',
  );
  assert.ok(postCall);
  assert.equal(postCall.headers['content-type'], 'application/json');
  assert.equal(postCall.headers['X-DSH-Glance-Locale'], 'en-US');
  assert.equal(JSON.parse(postCall.body).config.ui.language, 'auto');
});

test('设置页下载失败直接显示服务端已本地化错误，不重复叠加下载失败前缀', async () => {
  const messages = messagesFor('zh-CN');
  const config = defaultConfig();
  config.pet.enabled = true;
  const fetchStub = async (url, init = {}) => {
    const method = init.method ?? 'GET';
    if (url.endsWith('/api/dsh-glance/i18n')) {
      return {
        ok: true,
        status: 200,
        json: async () => ({ ok: true, locale: 'zh-CN', messages }),
      };
    }
    if (url.endsWith('/api/dsh-glance/config')) {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: true,
          path: '/tmp/dsh-glance/config.toml',
          config,
          schema: schemaEntries(),
          pets: [],
          hiddenPets: [],
          managedAssets: false,
        }),
      };
    }
    if (url.endsWith('/api/dsh-glance/pet-assets') && method === 'POST') {
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: true,
          status: 'error',
          error: '下载失败：network down',
        }),
      };
    }
    return { ok: false, status: 404, json: async () => null };
  };

  const { loaded } = await loadClient({
    document: { baseURI: 'http://example.test/', head: null, getElementById: () => null },
    navigator: { languages: ['zh-CN'] },
    fetch: fetchStub,
  });
  let activeReactImpl = null;
  const ReactProxy = {
    createElement: (...args) => activeReactImpl.createElement(...args),
    useState: (...args) => activeReactImpl.useState(...args),
    useEffect: (...args) => activeReactImpl.useEffect(...args),
    useCallback: (...args) => activeReactImpl.useCallback(...args),
  };
  let captured = null;
  loaded
    .factory(() => ReactProxy)
    .apply({
      slots: {
        inject(_key, callback) {
          const iterator = callback();
          iterator.next();
          return callback;
        },
        register(_descriptor, component) {
          captured = component;
          return () => {};
        },
      },
    });
  const harness = createHookHarness(captured);
  activeReactImpl = harness.ReactImpl;
  harness.mount();

  await waitFor(
    () => collectText(harness.tree()).join('').includes('下载桌宠素材'),
    'settings page ready',
  );
  const downloadButton = findAll(
    harness.tree(),
    node =>
      node.type === 'button' &&
      collectText(node).join('').includes('下载桌宠素材'),
  )[0];
  assert.ok(downloadButton, '没有可用桌宠时应显示下载按钮');
  await downloadButton.props.onClick();
  await waitFor(
    () => collectText(harness.tree()).join('').includes('下载失败：network down'),
    'download error rendered',
  );
  const text = collectText(harness.tree()).join('');
  assert.equal(text.split('下载失败：').length - 1, 1, text);
});

test('设置页初始挂载在字典未就绪时只渲染无文字骨架与品牌名', async () => {
  const pending = new Promise(() => {});
  const { loaded } = await loadClient({
    document: { baseURI: 'http://example.test/', head: null, getElementById: () => null },
    navigator: { languages: ['en-US'] },
    fetch: () => pending,
  });
  let activeReactImpl = null;
  const ReactProxy = {
    createElement: (...args) => activeReactImpl.createElement(...args),
    useState: (...args) => activeReactImpl.useState(...args),
    useEffect: (...args) => activeReactImpl.useEffect(...args),
    useCallback: (...args) => activeReactImpl.useCallback(...args),
  };
  let captured = null;
  loaded
    .factory(() => ReactProxy)
    .apply({
      slots: {
        inject(_key, callback) {
          const iterator = callback();
          iterator.next();
          return callback;
        },
        register(_descriptor, component) {
          captured = component;
          return () => {};
        },
      },
    });
  const harness = createHookHarness(captured);
  activeReactImpl = harness.ReactImpl;
  harness.mount();
  const tree = harness.tree();
  const text = collectText(tree).join('');
  assert.equal(text, 'dsh-glance');
  const statusNodes = findAll(
    tree,
    node => node.props.role === 'status' && node.props['aria-busy'] === 'true',
  );
  assert.equal(statusNodes.length, 1);
  assert.equal(text.includes('ui.'), false);
});

// 取自真实 DSH 调色板（body 规则里的 --dsw-static-*）的一小部分，足够覆盖灰阶、彩色与带透明度的色阶。
const DSW_PALETTE = {
  '--dsw-static-neutral-bluish-950': '#151517',
  '--dsw-static-neutral-bluish-875': '#232324',
  '--dsw-static-neutral-bluish-600': '#81858c',
  '--dsw-static-neutral-bluish-50': '#f9fafb',
  '--dsw-static-neutral-00': '#ffffff',
  '--dsw-static-neutral-1000': '#000000',
  '--dsw-static-deepseek-500': '#4176e6',
  '--dsw-static-deepseek-100': '#e4edfd',
  '--dsw-static-deepseek-800': '#34415b',
  '--dsw-static-red-500': '#ef4444',
  '--dsw-static-red-400-a12': '#f25a5a1f',
  '--dsw-static-green-500-a08': '#22c55e14',
};

// client.js 跑在独立 vm 上下文里，返回的对象原型与本测试文件不同；比较前先转成本上下文的普通对象。
function plain(value) {
  return JSON.parse(JSON.stringify(value));
}

async function themePlugin() {
  const { loaded } = await loadClient();
  const plugin = loaded.factory(() => simpleReactStub());
  return {
    ...plugin,
    schemeColors: colors => plain(plugin.schemeColors(colors)),
    buildThemeOverrides: (...args) => plain(plugin.buildThemeOverrides(...args)),
  };
}

test('预设与 schema 的 palette 枚举一致，16 色方案按 base24 回退表补足后 8 色', async () => {
  const plugin = await themePlugin();
  assert.deepEqual(Object.keys(plugin.SCHEMES), THEME_PALETTES.filter(palette => palette !== 'custom'));
  for (const [name, scheme] of Object.entries(plugin.SCHEMES)) {
    assert.ok(scheme.variant === 'dark' || scheme.variant === 'light', `${name} 标注明暗`);
    assert.ok(scheme.colors.length === 16 || scheme.colors.length === 24, `${name} 是 16 或 24 色`);
    for (const color of scheme.colors) assert.match(color, /^#[0-9a-fA-F]{6}$/, `${name} 颜色值 ${color}`);
    const background = plugin.mapPalette({}, scheme.colors, true, false, scheme.variant === 'dark');
    const first = background['--base00'];
    const last = background['--base07'];
    const topIsLighter = scheme.variant === 'dark';
    assert.equal(topIsLighter, luminanceOf(first) < luminanceOf(last), `${name} 的灰阶方向与 variant 一致`);
  }

  const nord = plugin.schemeColors(plugin.SCHEMES.nord.colors);
  assert.equal(nord.length, 24);
  assert.deepEqual(nord.slice(16), [
    nord[0], nord[0], nord[8], nord[10], nord[11], nord[12], nord[13], nord[14],
  ]);
  assert.equal(plugin.schemeColors(plugin.SCHEMES.onedark.colors).length, 24);
  assert.equal(plugin.schemeColors(Array.from({ length: 20 }, () => '#000000')), null, '只接受 16 或 24 色');
  assert.equal(plugin.schemeColors(Array.from({ length: 16 }, () => 'red')), null, '只接受十六进制颜色');
});

test('buildThemeOverrides：灰阶按亮度对位、彩色换成强调色，暗色界面用 base24 亮色变体', async () => {
  const plugin = await themePlugin();
  const tokens = plugin.buildThemeOverrides(plugin.SCHEMES.onedark.colors, true, true, DSW_PALETTE);
  // One Dark：base11=#181a1f 最暗、base00=#282c34、base06=#e6e6e6、base07=#ffffff 最亮。
  assert.equal(tokens['--base00'].light, '#282c34');
  assert.equal(tokens['--base00'].dark, '#282c34');
  assert.equal(tokens['--base17'].dark, '#de73ff');

  // 灰阶与界面明暗无关：DSH 的最深背景落到方案最暗一档，最亮前景落到最亮一档，中间落在相邻两档之间。
  const deep = tokens['--dsw-static-neutral-bluish-950'];
  assert.deepEqual(deep, { light: 'var(--base11)', dark: 'var(--base11)' });
  assert.deepEqual(tokens['--dsw-static-neutral-00'], { light: 'var(--base07)', dark: 'var(--base07)' });
  assert.deepEqual(tokens['--dsw-static-neutral-1000'], { light: 'var(--base11)', dark: 'var(--base11)' });
  assert.deepEqual(tokens['--dsw-static-neutral-bluish-50'], {
    light: 'color-mix(in srgb, var(--base07) 78%, var(--base06))',
    dark: 'color-mix(in srgb, var(--base07) 78%, var(--base06))',
  });
  const mid = tokens['--dsw-static-neutral-bluish-875'].light;
  assert.match(mid, /^color-mix\(in srgb, var\(--base10\) \d+%, var\(--base11\)\)$/);

  // 主色直接换成强调色；淡色保持与亮端的混合比例，深色保持与暗端的混合比例。
  assert.deepEqual(tokens['--dsw-static-deepseek-500'], { light: 'var(--base0D)', dark: 'var(--base16)' });
  assert.match(tokens['--dsw-static-deepseek-100'].light, /^color-mix\(in srgb, var\(--base0D\) \d+%, var\(--base07\)\)$/);
  assert.match(tokens['--dsw-static-deepseek-800'].light, /^color-mix\(in srgb, var\(--base0D\) \d+%, var\(--base11\)\)$/);
  assert.deepEqual(tokens['--dsw-static-red-400-a12'], {
    light: 'color-mix(in srgb, var(--base08) 12%, transparent)',
    dark: 'color-mix(in srgb, var(--base12) 12%, transparent)',
  });
  assert.match(tokens['--dsw-static-green-500-a08'].light, /^color-mix\(in srgb, var\(--base0B\) 8%, transparent\)$/);

  // 每个被引用的 --baseNN 都已定义，否则整条值在计算时会失效。
  for (const [name, modes] of Object.entries(tokens)) {
    for (const value of Object.values(modes)) {
      for (const [, reference] of value.matchAll(/var\((--base[0-9A-F]+)\)/g)) {
        assert.ok(tokens[reference], `${name} 引用了未定义的 ${reference}`);
      }
    }
  }
  for (const slot of [...Array(24).keys()]) {
    assert.ok(tokens[`--base${slot.toString(16).toUpperCase().padStart(2, '0')}`], `--base${slot} 已发布`);
  }

  // base16 模式不使用亮色变体，坡道也只有 8 档。
  const base16 = plugin.buildThemeOverrides(plugin.SCHEMES.nord.colors, false, true, DSW_PALETTE);
  assert.deepEqual(base16['--dsw-static-deepseek-500'], { light: 'var(--base0D)', dark: 'var(--base0D)' });
  assert.equal(base16['--dsw-static-neutral-1000'].light, 'var(--base00)');
  assert.equal(base16['--dsw-static-neutral-00'].light, 'var(--base06)', 'Nord 最亮的是 base06，按亮度自动对位');

  // 浅色方案在暗色界面下不套用亮色变体（它的 base12..17 是为浅背景调的深色）。
  const github = plugin.buildThemeOverrides(plugin.SCHEMES.github.colors, true, false, DSW_PALETTE);
  assert.equal(github['--dsw-static-deepseek-500'].dark, 'var(--base0D)');
  assert.equal(github['--dsw-static-neutral-00'].light, 'var(--base00)', '浅色方案的最亮一档是 base00');
  assert.equal(github['--dsw-static-neutral-1000'].light, 'var(--base11)');

  assert.deepEqual(plugin.buildThemeOverrides(['#000000'], true, true, DSW_PALETTE), {});
});

test('applyTheme 经 ctx.theme.overrideTokens 下发；DSH 默认与无效自定义配色会撤掉覆盖层', async () => {
  const calls = [];
  let disposed = 0;
  const computed = {
    length: Object.keys(DSW_PALETTE).length,
    item(index) {
      return Object.keys(DSW_PALETTE)[index];
    },
    getPropertyValue(name) {
      return DSW_PALETTE[name] || '';
    },
  };
  const { loaded } = await loadClient({
    document: { body: {}, baseURI: 'http://example.test/' },
    getComputedStyle: () => computed,
    fetch: async () => ({ ok: true, json: async () => ({ ok: true, config: defaultConfig() }) }),
  });
  const plugin = loaded.factory(() => simpleReactStub());
  const ctx = {
    theme: {
      overrideTokens(source, tokens) {
        calls.push({ source, tokens });
        return () => {
          disposed += 1;
        };
      },
    },
    effect(fn) {
      return fn();
    },
    slots: {
      inject(key, callback) {
        return callback;
      },
      register() {
        return () => {};
      },
    },
  };
  plugin.apply(ctx);
  // 启动时按服务端配置套用一次；默认是 DSH 默认配色，所以不建覆盖层。
  await waitFor(() => calls.length === 0 && disposed === 0, '启动套用默认配色');
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.equal(calls.length, 0, 'DSH 默认配色不建覆盖层');

  plugin.applyTheme({ palette: 'onedark', variant: 'base24', custom_colors: '' });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].source, 'dsh-glance');
  assert.deepEqual(plain(calls[0].tokens['--dsw-static-neutral-bluish-950']), { light: 'var(--base11)', dark: 'var(--base11)' });

  // 换配色是整层替换，不经过「撤掉再建」的空档。
  plugin.applyTheme({ palette: 'nord', variant: 'base16', custom_colors: '' });
  assert.equal(calls.length, 2);
  assert.equal(disposed, 0);
  assert.equal(calls[1].tokens['--dsw-static-neutral-bluish-950'].light, 'var(--base00)');

  plugin.applyTheme({ palette: 'custom', custom_colors: '{bad json' });
  plugin.applyTheme({ palette: 'dsh', variant: 'base24', custom_colors: '' });
  assert.equal(calls.length, 2, '无效自定义与 DSH 默认都只是撤层');
  assert.equal(disposed, 1);
});

test('启动时主题样式表还没装上就稍后重试，读到调色板原值后再建覆盖层', async () => {
  let ready = false;
  const names = Object.keys(DSW_PALETTE);
  const computed = {
    get length() {
      return ready ? names.length : 0;
    },
    item(index) {
      return names[index];
    },
    getPropertyValue(name) {
      return ready ? DSW_PALETTE[name] : '';
    },
  };
  const { loaded } = await loadClient({
    document: { body: {}, baseURI: 'http://example.test/' },
    getComputedStyle: () => computed,
    setTimeout,
    fetch: async () => ({
      ok: true,
      json: async () => ({ ok: true, config: { ...defaultConfig(), theme: { palette: 'onedark', variant: 'base24', custom_colors: '' } } }),
    }),
  });
  const plugin = loaded.factory(() => simpleReactStub());
  const calls = [];
  plugin.apply({
    theme: { overrideTokens(source, tokens) { calls.push(tokens); return () => {}; } },
    effect(fn) { return fn(); },
    slots: { inject(key, callback) { return callback; }, register() { return () => {}; } },
  });
  await new Promise(resolve => setTimeout(resolve, 60));
  assert.equal(calls.length, 0, '读不到原值时不建只含 --baseNN 的空壳覆盖层');
  ready = true;
  await waitFor(() => calls.length === 1, '样式表装上后重试成功');
  assert.ok(calls[0]['--dsw-static-neutral-bluish-950'], '覆盖层含 DSH 调色板重映射');
});

function luminanceOf(color) {
  const channels = [1, 3, 5].map(offset => Number.parseInt(color.slice(offset, offset + 2), 16) / 255);
  const linear = channels.map(value => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
  return Number((0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]).toFixed(4));
}
