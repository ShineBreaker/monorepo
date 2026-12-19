import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import { defaultConfig, schemaEntries } from '../lib/schema.js';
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
  assert.deepEqual([...plugin.inject], ['slots']);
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

test('reapplyThemeStyle 在 custom 空值/无效值时清理已注入的主题变量', async () => {
  const documentStub = {
    baseURI: 'http://example.test/',
    head: null,
    getElementById: () => null,
    body: {
      style: {
        values: new Map(),
        priorities: new Map(),
        setProperty(name, value, priority = '') {
          this.values.set(name, value);
          this.priorities.set(name, priority);
        },
        getPropertyValue(name) {
          return this.values.has(name) ? this.values.get(name) : '';
        },
        getPropertyPriority(name) {
          return this.priorities.has(name) ? this.priorities.get(name) : '';
        },
        removeProperty(name) {
          const value = this.getPropertyValue(name);
          this.values.delete(name);
          this.priorities.delete(name);
          return value;
        },
      },
      hasAttribute: name => name === 'data-ds-dark-theme',
    },
  };
  const { loaded } = await loadClient({
    document: documentStub,
    navigator: { languages: ['en-US'] },
  });
  const plugin = loaded.factory(specifier => {
    assert.equal(specifier, 'react');
    return simpleReactStub();
  });

  plugin.reapplyThemeStyle({ palette: 'nord', custom_colors: '' });
  const style = documentStub.body.style;
  assert.equal(style.getPropertyValue('--base00'), '#2e3440');
  assert.equal(style.getPropertyValue('--dsw-alias-label-primary'), '#eceff4');
  assert.equal(style.getPropertyPriority('--dsw-alias-label-primary'), 'important');

  // 预设 -> custom 空值：清理旧主题变量（复核 finding 1）。
  plugin.reapplyThemeStyle({ palette: 'custom', custom_colors: '' });
  assert.equal(style.getPropertyValue('--base00'), '');
  assert.equal(style.getPropertyValue('--base0F'), '');
  assert.equal(style.getPropertyValue('--dsw-alias-label-primary'), '');
  assert.equal(style.getPropertyValue('--dsw-specific-sidebar-fill'), '');

  // 无效 custom JSON 也清理，不残留。
  plugin.reapplyThemeStyle({ palette: 'github', custom_colors: '' });
  assert.equal(style.getPropertyValue('--base00'), '#0d1117');
  plugin.reapplyThemeStyle({ palette: 'custom', custom_colors: '{bad json' });
  assert.equal(style.getPropertyValue('--base00'), '');
  assert.equal(style.getPropertyValue('--dsw-alias-label-primary'), '');

  // 有效 custom 仍可应用。
  const custom = ['#111111','#222222','#333333','#444444','#555555','#666666','#777777','#888888','#999999','#aaaaaa','#bbbbbb','#cccccc','#dddddd','#eeeeee','#f0f0f0','#010101'];
  plugin.reapplyThemeStyle({ palette: 'custom', custom_colors: JSON.stringify(custom) });
  assert.equal(style.getPropertyValue('--base00'), '#111111');
  assert.equal(style.getPropertyValue('--base0F'), '#010101');
  assert.equal(style.getPropertyValue('--dsw-alias-label-primary'), '#666666');
});

test('主题映射：每套预设 16 色合法，buildThemeStyleCss 输出 alias 与 base00..base0F 双套声明', async () => {
  const { loaded } = await loadClient();
  const plugin = loaded.factory(specifier => {
    assert.equal(specifier, 'react');
    return simpleReactStub();
  });
  assert.equal(typeof plugin.buildThemeStyleCss, 'function');
  assert.equal(typeof plugin.reapplyThemeStyle, 'function');
  assert.ok(plugin.BASE16_PRESETS && typeof plugin.BASE16_PRESETS === 'object');

  const names = Object.keys(plugin.BASE16_PRESETS);
  assert.deepEqual(names, ['default', 'nord', 'solarized', 'gruvbox', 'onedark', 'github']);
  for (const name of names) {
    const preset = plugin.BASE16_PRESETS[name];
    for (const scheme of ['dark', 'light']) {
      const colors = preset[scheme];
      assert.equal(colors.length, 16, `${name}.${scheme} 必须是 16 色`);
      for (const color of colors) {
        assert.match(color, /^#[0-9a-fA-F]{6}$/, `${name}.${scheme} 颜色值 ${color}`);
      }
      const css = plugin.buildThemeStyleCss(colors);
      assert.ok(css.includes('--base00:'), `${name}.${scheme} 含 base00`);
      assert.ok(css.includes('--base0F:'), `${name}.${scheme} 含 base0F`);
      for (const token of [
        '--dsw-alias-label-primary',
        '--dsw-alias-state-business-primary',
        '--dsw-alias-border-l4',
        '--dsw-specific-sidebar-fill',
      ]) {
        assert.ok(css.includes(token), `${name}.${scheme} 含 ${token}`);
      }
    }
  }
  assert.equal(plugin.buildThemeStyleCss(['#000000']), '', '非 16 色返回空串');
});

