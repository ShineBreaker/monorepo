import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import { THEME_PALETTES, defaultConfig, schemaEntries } from '../lib/schema.js';
import { messagesFor } from '../lib/i18n.js';

// 宿主先送达入口 deps 里声明的分块，再送达入口；两者都注册到 dsh-glance-plugin 名下。
async function loadClient(extraGlobals = {}) {
  const code = await readFile(new URL('../lib/client.js', import.meta.url), 'utf8');
  const chunkCode = await readFile(new URL('../lib/client.dsbot.js', import.meta.url), 'utf8');
  const registrations = [];
  const { window: windowExtras = {}, ...globals } = extraGlobals;
  const context = vm.createContext({
    window: {
      __ModuleLoader__: {
        load(info) {
          registrations.push(info);
        },
      },
      ...windowExtras,
    },
    console,
    URL,
    ...globals,
  });
  new vm.Script(chunkCode, { filename: 'lib/client.dsbot.js' }).runInContext(context);
  new vm.Script(code, { filename: 'lib/client.js' }).runInContext(context);
  const chunk = registrations.find(info => info.chunk);
  const loaded = registrations.find(info => !info.chunk);
  assert.ok(chunk && loaded, '应当注册分块与入口');
  return { loaded, chunk, context, code };
}

function simpleReactStub() {
  return {
    createElement: () => null,
    useState: initial => [initial, () => {}],
    useEffect: () => {},
    useCallback: fn => fn,
  };
}

// DS Bot 分块的替身：只记录主入口下发的东西，大多数用例不关心 DS Bot。
function dsBotStub() {
  const calls = { set: [], cleared: 0 };
  return {
    calls,
    setTheme(input) {
      calls.set.push(input);
    },
    clearTheme() {
      calls.cleared += 1;
    },
  };
}

// DSH 自带菜单组件的替身：Menu 渲染成一个可识别的节点，胶囊按钮原样留在 props.anchor 里。
function primitivesStub() {
  return {
    Menu: props => ({ type: 'dsh-menu', props }),
    IconChevronDownOutlineRegular: () => ({ type: 'dsh-chevron', props: {} }),
  };
}

// 宿主模块系统给插件工厂的 require：React、DSH 界面组件包、同包的 DS Bot 分块各给一份。
function hostRequire(react, primitives = primitivesStub(), dsBot = dsBotStub()) {
  const requested = [];
  const require = specifier => {
    requested.push(specifier);
    if (specifier === './client.dsbot.js') return dsBot;
    if (specifier === '@deepseek-ai/dsh-client-ui-primitives') return primitives;
    assert.equal(specifier, 'react');
    return react;
  };
  return { require, requested, dsBot };
}

function registerPlugin(loaded, react) {
  const host = hostRequire(react);
  const plugin = loaded.factory(host.require);
  const requested = host.requested;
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
  return { plugin, requested, injectedKey, injectedCallback, registration, ctx, dsBot: host.dsBot };
}

// 极简的钩子运行器：每个组件实例（按它在树里的位置）有自己的一组钩子槽位，
// setState 同步重渲染，useEffect 只执行、不执行清理函数。
function createHookHarness(Component) {
  const scopes = new Map();
  let pendingEffects = [];
  let currentTree = null;
  let active = null;

  const scopeFor = path => {
    if (!scopes.has(path)) scopes.set(path, { hooks: [], cursor: 0 });
    return scopes.get(path);
  };
  const resetCursors = () => {
    for (const scope of scopes.values()) scope.cursor = 0;
  };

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
      const owner = active;
      const index = owner.cursor;
      owner.cursor += 1;
      if (!owner.hooks[index]) {
        owner.hooks[index] = {
          kind: 'state',
          value: typeof initial === 'function' ? initial() : initial,
        };
      }
      const slot = owner.hooks[index];
      const setValue = next => {
        slot.value = typeof next === 'function' ? next(slot.value) : next;
        render();
      };
      return [slot.value, setValue];
    },
    useEffect(fn, deps) {
      const owner = active;
      const index = owner.cursor;
      owner.cursor += 1;
      if (!owner.hooks[index]) {
        owner.hooks[index] = { kind: 'effect', deps, mounted: false };
      }
      const slot = owner.hooks[index];
      if (!slot.mounted || depsChanged(slot.deps, deps)) {
        slot.mounted = true;
        slot.deps = deps;
        pendingEffects.push(fn);
      }
    },
    useCallback(fn, deps) {
      const owner = active;
      const index = owner.cursor;
      owner.cursor += 1;
      if (!owner.hooks[index]) {
        owner.hooks[index] = { kind: 'callback', fn, deps };
      }
      const slot = owner.hooks[index];
      if (depsChanged(slot.deps, deps)) {
        slot.fn = fn;
        slot.deps = deps;
      }
      return slot.fn;
    },
    useRef(initial) {
      const owner = active;
      const index = owner.cursor;
      owner.cursor += 1;
      if (!owner.hooks[index]) owner.hooks[index] = { kind: 'ref', value: { current: initial } };
      return owner.hooks[index].value;
    },
  };

  function render() {
    resetCursors();
    pendingEffects = [];
    active = scopeFor('root');
    currentTree = Component({});
    active = null;
    const effects = pendingEffects;
    pendingEffects = [];
    for (const effect of effects) effect();
  }

  function expand(node, path = '') {
    if (node === null || node === undefined || node === false || node === true) return null;
    if (Array.isArray(node)) {
      return node
        .map((part, index) => expand(part, `${path}[${index}]`))
        .filter(part => part !== null);
    }
    if (typeof node === 'string' || typeof node === 'number') return String(node);
    if (typeof node.type === 'function') {
      const componentPath = `${path}<${node.type.name || 'component'}>`;
      const saved = active;
      active = scopeFor(componentPath);
      const rendered = node.type(node.props);
      active = saved;
      return expand(rendered, componentPath);
    }
    return {
      type: node.type,
      props: node.props || {},
      children: expand((node.props || {}).children, path),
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
      // 每次展开都会重新执行子组件，各实例的游标要先归位。
      resetCursors();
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

test('入口声明同包分块，工厂导出与 settings.section 注册形状符合 DSH 契约', async () => {
  const { loaded, chunk, code } = await loadClient();
  assert.equal(loaded.id, 'dsh-glance-plugin');
  assert.equal(typeof loaded.factory, 'function');
  // DS Bot 的适配是 DSH 官方的包内分块：入口声明依赖，分块注册到同一个包名下。
  assert.deepEqual([...loaded.deps], ['./client.dsbot.js']);
  assert.equal(chunk.id, 'dsh-glance-plugin');
  assert.equal(chunk.chunk, 'client.dsbot.js');
  assert.deepEqual(Object.keys(chunk.factory()).sort(), [
    'BUILT_IN_THEME_IDS',
    'HIDE_CSS',
    'accentInk',
    'clearTheme',
    'dsBotThemeCss',
    'setTheme',
    'toDsBotTheme',
  ]);

  const { plugin, requested, injectedKey, injectedCallback, registration } = registerPlugin(
    loaded,
    simpleReactStub(),
  );
  assert.deepEqual(requested, [
    'react',
    '@deepseek-ai/dsh-client-ui-primitives',
    './client.dsbot.js',
  ]);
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

test('加载器给不出同包分块时降级为「DS Bot 不在场」：设置页照常注册、配色照常下发，不抛错', async () => {
  const { loaded } = await loadClient({
    document: { baseURI: 'http://example.test/', head: null, getElementById: () => null },
    navigator: { languages: ['zh-CN'] },
    setTimeout,
    clearTimeout,
    fetch: async () => ({ ok: false, status: 404, json: async () => null }),
  });
  const warnings = [];
  const originalWarn = console.warn;
  console.warn = (...args) => warnings.push(args.join(' '));
  try {
    for (const chunk of ['throws', undefined, { setTheme: true }]) {
      const plugin = loaded.factory(specifier => {
        if (specifier === './client.dsbot.js') {
          if (chunk === 'throws') throw new Error('no such chunk');
          return chunk;
        }
        return hostRequire(simpleReactStub()).require(specifier);
      });
      const overrides = [];
      const cleanups = [];
      let registration = null;
      let injected = null;
      plugin.apply({
        theme: {
          overrideTokens(source, tokens) {
            overrides.push({ source, tokens });
            return () => {};
          },
        },
        effect(fn) {
          cleanups.push(fn());
        },
        slots: {
          inject(_key, callback) {
            injected = callback;
            return callback;
          },
          register(descriptor) {
            registration = descriptor;
            return () => {};
          },
        },
      });
      injected().next();
      assert.equal(registration.id, 'dsh-glance', `chunk=${JSON.stringify(chunk)}：设置页照常注册`);
      plugin.applyTheme({ palette: 'nord', variant: 'base24', custom_colors: '' }, schemaEntries());
      assert.equal(overrides.length, 1, '配色照常下发');
      for (const cleanup of cleanups) cleanup();
    }
  } finally {
    console.warn = originalWarn;
  }
  assert.equal(warnings.length, 1, '只有抛错那一种情形记一条告警');
  assert.match(warnings[0], /DS Bot chunk unavailable \(no such chunk\)/);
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
    setTimeout,
    clearTimeout,
    fetch: fetchStub,
  });

  let activeReactImpl = null;
  const ReactProxy = {
    createElement: (...args) => activeReactImpl.createElement(...args),
    useState: (...args) => activeReactImpl.useState(...args),
    useEffect: (...args) => activeReactImpl.useEffect(...args),
    useCallback: (...args) => activeReactImpl.useCallback(...args),
    useRef: (...args) => activeReactImpl.useRef(...args),
  };
  let captured = null;
  const plugin = loaded.factory(hostRequire(ReactProxy).require);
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
  // 改动即自动保存：页面上不再有保存 / 重新加载按钮，也不显示配置文件路径。
  const buttonTexts = () =>
    findAll(harness.tree(), node => node.type === 'button').map(node =>
      collectText(node.children).join(''),
    );
  assert.equal(buttonTexts().includes('Save settings'), false);
  assert.equal(buttonTexts().includes('Reload'), false);
  assert.equal(readyText.includes('Config: '), false);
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

  // 拨一下开关就立刻提交自动保存；服务端把语言从 auto 换成 zh-CN，字典随之强制刷新。
  currentMessages = zhMessages;
  const petSwitch = findAll(
    harness.tree(),
    node => node.type === 'button' && node.props['data-glance-switch'] === 'pet.enabled',
  )[0];
  assert.ok(petSwitch, '就绪页应包含显示桌面伴侣开关');
  await petSwitch.props.onClick();
  await waitFor(
    () => calls.some(call => call.url.endsWith('/api/dsh-glance/config') && call.method === 'POST'),
    'autosave POST',
  );
  await waitFor(
    () => collectText(harness.tree()).join('').includes('桌面伴侣'),
    'chinese settings page after refresh',
  );
  const switchedText = collectText(harness.tree()).join('');
  assert.ok(switchedText.includes('高级设置'));
  assert.equal(buttonTexts().includes('保存设置'), false);
  assert.equal(buttonTexts().includes('重新加载'), false);
  assert.equal(switchedText.includes('配置文件：'), false);
  assert.ok(switchedText.includes('已保存'), '保存成功后标题旁给出回执');
  const nextI18nCalls = calls.filter(call => call.url.endsWith('/api/dsh-glance/i18n'));
  assert.equal(nextI18nCalls.length, i18nCallCount + 1);
  const postCall = calls.find(
    call => call.url.endsWith('/api/dsh-glance/config') && call.method === 'POST',
  );
  assert.ok(postCall);
  assert.equal(postCall.headers['content-type'], 'application/json');
  assert.equal(postCall.headers['X-DSH-Glance-Locale'], 'en-US');
  const posted = JSON.parse(postCall.body).config;
  assert.equal(posted.ui.language, 'auto');
  assert.equal(posted.pet.enabled, !defaultConfig().pet.enabled);
});

// 挂起一个中文设置页：钩子走 createHookHarness，React 经代理转发到同一套钩子实现。
async function mountZhSettingsPage(fetchStub, dsBot = dsBotStub()) {
  const { loaded } = await loadClient({
    document: { baseURI: 'http://example.test/', head: null, getElementById: () => null },
    navigator: { languages: ['zh-CN'] },
    setTimeout,
    clearTimeout,
    fetch: fetchStub,
  });
  let captured = null;
  const harness = createHookHarness(() => captured({}));
  const ReactProxy = {
    createElement: (...args) => harness.ReactImpl.createElement(...args),
    useState: (...args) => harness.ReactImpl.useState(...args),
    useEffect: (...args) => harness.ReactImpl.useEffect(...args),
    useCallback: (...args) => harness.ReactImpl.useCallback(...args),
    useRef: (...args) => harness.ReactImpl.useRef(...args),
  };
  const plugin = loaded.factory(hostRequire(ReactProxy, primitivesStub(), dsBot).require);
  plugin.apply({
    slots: {
      inject(_key, callback) {
        callback().next();
        return callback;
      },
      register(_descriptor, component) {
        captured = component;
        return () => {};
      },
    },
  });
  assert.ok(captured, '应当注册设置页组件');
  return harness;
}

test('自动保存串行提交：在途期间的新改动不被服务端结果盖掉，随后补发一次', async () => {
  const messages = messagesFor('zh-CN');
  const config = defaultConfig();
  const posts = [];
  const fetchStub = async (url, init = {}) => {
    if (url.endsWith('/api/dsh-glance/i18n')) {
      return { ok: true, status: 200, json: async () => ({ ok: true, locale: 'zh-CN', messages }) };
    }
    if (url.endsWith('/api/dsh-glance/config')) {
      if ((init.method ?? 'GET') === 'GET') {
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ok: true,
            config,
            schema: schemaEntries(),
            pets: [],
            hiddenPets: [],
            managedAssets: false,
          }),
        };
      }
      const body = JSON.parse(init.body);
      return new Promise(resolve => posts.push({ body, resolve }));
    }
    return { ok: false, status: 404, json: async () => null };
  };

  const harness = await mountZhSettingsPage(fetchStub);
  harness.mount();
  const pageText = () => collectText(harness.tree()).join('');
  await waitFor(() => pageText().includes('高级设置'), 'settings page ready');
  const toggle = name => {
    const node = findAll(
      harness.tree(),
      item => item.type === 'button' && item.props['data-glance-switch'] === name,
    )[0];
    assert.ok(node, `设置页应有开关 ${name}`);
    node.props.onClick();
  };
  const switchOn = name =>
    findAll(
      harness.tree(),
      item => item.type === 'button' && item.props['data-glance-switch'] === name,
    )[0].props['aria-checked'];
  const reply = index =>
    posts[index].resolve({
      ok: true,
      status: 200,
      json: async () => ({ ok: true, config: posts[index].body.config }),
    });

  // 第一处改动立刻发出保存；请求挂着不应答，页面先显示「保存中」。
  toggle('pet.enabled');
  await waitFor(() => posts.length === 1, 'first save request');
  assert.ok(pageText().includes('保存中'));
  assert.equal(posts[0].body.config.pet.enabled, !config.pet.enabled);

  // 请求在途时再拨一个开关：不能并发发第二个请求。
  toggle('main_window.blur');
  await new Promise(resolve => setTimeout(resolve, 10));
  assert.equal(posts.length, 1, '同一时刻只允许一个保存在途');
  assert.equal(switchOn('main_window.blur'), !config.main_window.blur);

  // 第一个应答只带第一处改动：第二处必须原样留在页面上，并触发补发。
  reply(0);
  await waitFor(() => posts.length === 2, 'follow-up save request');
  assert.equal(switchOn('main_window.blur'), !config.main_window.blur, '在途期间的改动不被盖掉');
  assert.equal(posts[1].body.config.pet.enabled, !config.pet.enabled);
  assert.equal(posts[1].body.config.main_window.blur, !config.main_window.blur);
  reply(1);
  await waitFor(() => pageText().includes('已保存'), 'saved receipt');
  await new Promise(resolve => setTimeout(resolve, 10));
  assert.equal(posts.length, 2, '没有新改动就不再提交');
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
    useRef: (...args) => activeReactImpl.useRef(...args),
  };
  let captured = null;
  loaded
    .factory(specifier => (specifier === './client.dsbot.js' ? dsBotStub() : ReactProxy))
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
    useRef: (...args) => activeReactImpl.useRef(...args),
  };
  let captured = null;
  loaded
    .factory(specifier => (specifier === './client.dsbot.js' ? dsBotStub() : ReactProxy))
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
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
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

  // 灰阶与界面明暗无关：DSH 的最深背景落到方案最暗一档，最亮前景落到最亮一档，中间落在相邻两档之间；
  // 全部 --dsw-static-* 都写静态 #rrggbb / rgba(...)，不再有运行时 color-mix。
  const deep = tokens['--dsw-static-neutral-bluish-950'];
  assert.deepEqual(deep, { light: '#181a1f', dark: '#181a1f' });
  assert.deepEqual(tokens['--dsw-static-neutral-00'], { light: '#ffffff', dark: '#ffffff' });
  assert.deepEqual(tokens['--dsw-static-neutral-1000'], { light: '#181a1f', dark: '#181a1f' });
  assert.deepEqual(tokens['--dsw-static-neutral-bluish-50'], {
    light: '#fafafa',
    dark: '#fafafa',
  });
  assert.equal(tokens['--dsw-static-neutral-bluish-875'].light, '#202329');

  // 主色直接换成强调色；淡色保持与亮端的混合比例，深色保持与暗端的混合比例。
  assert.deepEqual(tokens['--dsw-static-deepseek-500'], { light: '#4aa5f0', dark: '#4dc4ff' });
  assert.equal(tokens['--dsw-static-deepseek-100'].light, '#e6f2fd');
  assert.equal(tokens['--dsw-static-deepseek-800'].light, '#2f597d');
  assert.deepEqual(tokens['--dsw-static-red-400-a12'], {
    light: 'rgba(224, 85, 97, 0.12)',
    dark: 'rgba(255, 97, 110, 0.12)',
  });
  assert.equal(tokens['--dsw-static-green-500-a08'].light, 'rgba(140, 194, 101, 0.08)');

  for (const [name, modes] of Object.entries(tokens)) {
    if (!name.startsWith('--dsw-static-')) continue;
    for (const value of Object.values(modes)) {
      assert.match(value, /^(#[0-9a-f]{6}|rgba\(\d+, \d+, \d+, [0-9.]+\))$/, `${name}=${value}`);
      assert.equal(value.includes('color-mix('), false, `${name} 不应含 color-mix`);
      assert.equal(value.includes('var('), false, `${name} 不应引用 CSS 变量`);
    }
  }
  for (const slot of [...Array(24).keys()]) {
    assert.ok(tokens[`--base${slot.toString(16).toUpperCase().padStart(2, '0')}`], `--base${slot} 已发布`);
  }

  // base16 模式不使用亮色变体，坡道也只有 8 档。
  const base16 = plugin.buildThemeOverrides(plugin.SCHEMES.nord.colors, false, true, DSW_PALETTE);
  assert.deepEqual(base16['--dsw-static-deepseek-500'], { light: '#81a1c1', dark: '#81a1c1' });
  assert.equal(base16['--dsw-static-neutral-1000'].light, '#2e3440');
  assert.equal(base16['--dsw-static-neutral-00'].light, '#eceff4', 'Nord 最亮的是 base06，按亮度自动对位');

  // 浅色方案在暗色界面下不套用亮色变体（它的 base12..17 是为浅背景调的深色）。
  const github = plugin.buildThemeOverrides(plugin.SCHEMES.github.colors, true, false, DSW_PALETTE);
  assert.equal(github['--dsw-static-deepseek-500'].dark, '#0969da');
  assert.equal(github['--dsw-static-neutral-00'].light, '#ffffff', '浅色方案的最亮一档是 base00');
  assert.equal(github['--dsw-static-neutral-1000'].light, '#000000');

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
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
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
  assert.deepEqual(plain(calls[0].tokens['--dsw-static-neutral-bluish-950']), { light: '#181a1f', dark: '#181a1f' });

  // 换配色是整层替换，不经过「撤掉再建」的空档。
  plugin.applyTheme({ palette: 'nord', variant: 'base16', custom_colors: '' });
  assert.equal(calls.length, 2);
  assert.equal(disposed, 0);
  assert.equal(calls[1].tokens['--dsw-static-neutral-bluish-950'].light, '#2e3440');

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
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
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

test('高级设置里的枚举字段用 DSH 自带的 Menu 下拉：胶囊按钮带出浮层，选中一项即回调并自动保存', async () => {
  const messages = messagesFor('zh-CN');
  const config = defaultConfig();
  config.ui.language = 'auto';
  const posts = [];
  const fetchStub = async (url, init = {}) => {
    if (url.endsWith('/api/dsh-glance/i18n')) {
      return { ok: true, status: 200, json: async () => ({ ok: true, locale: 'zh-CN', messages }) };
    }
    if (url.endsWith('/api/dsh-glance/config')) {
      if ((init.method ?? 'GET') === 'GET') {
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ok: true,
            config,
            schema: schemaEntries(),
            pets: [],
            hiddenPets: [],
            managedAssets: false,
          }),
        };
      }
      posts.push(JSON.parse(init.body));
      // 服务端保持 auto 不变：语言没换，字典不刷新，页面继续用中文。
      return { ok: true, status: 200, json: async () => ({ ok: true, config }) };
    }
    return { ok: false, status: 404, json: async () => null };
  };

  const harness = await mountZhSettingsPage(fetchStub);
  harness.mount();
  await waitFor(() => collectText(harness.tree()).includes('高级设置'), 'settings page ready');
  // 页面上不再有原生下拉。
  assert.equal(findAll(harness.tree(), node => node.type === 'select').length, 0);
  assert.equal(findAll(harness.tree(), node => node.type === 'dsh-menu').length, 0);

  const toggle = findAll(
    harness.tree(),
    node => node.type === 'button' && String(node.props.className).includes('dsh-glance-advanced-toggle'),
  )[0];
  assert.ok(toggle, '应有高级设置折叠按钮');
  toggle.props.onClick();

  const menus = () => findAll(harness.tree(), node => node.type === 'dsh-menu');
  assert.deepEqual(
    menus().map(menu => menu.props.anchor.props['data-glance-dropdown']),
    ['widget.layer', 'pet.layer', 'ui.language'],
    '高级组里的枚举字段都换成 DSH Menu',
  );

  const trigger = menus()[2].props.anchor;
  // 锚点是还没展开的 vnode（文字挂在 props.children 上），不能走展开后树的 collectText；
  // 每次重渲染后都是新的 vnode，所以每次从最新的树上取。
  const triggerText = () => {
    const text = node => {
      if (node === null || node === undefined || typeof node === 'boolean') return '';
      if (Array.isArray(node)) return node.map(text).join('');
      if (typeof node !== 'object') return String(node);
      if (typeof node.type === 'function') return text(node.type(node.props));
      return text(node.props.children);
    };
    return text(menus()[2].props.anchor);
  };
  assert.equal(trigger.type, 'button', 'DSH Menu 的锚点是胶囊按钮');
  assert.equal(trigger.props['aria-haspopup'], 'menu');
  assert.equal(trigger.props['aria-expanded'], false);
  assert.equal(triggerText(), '跟随系统', '按钮显示当前值的文案');
  assert.deepEqual(
    menus()[2].props.items.map(item => [item.id, item.label]),
    [
      ['zh-CN', '简体中文'],
      ['en', 'English'],
      ['auto', '跟随系统'],
    ],
  );
  assert.equal(menus()[2].props.selectedId, 'auto');
  assert.equal(menus()[2].props.open, false);

  trigger.props.onClick();
  assert.equal(menus()[2].props.open, true, '点按钮展开菜单');
  menus()[2].props.onSelect('en');
  assert.equal(menus()[2].props.open, false, '选中后收起');
  assert.equal(triggerText(), 'English', '按钮随即显示新值');

  await waitFor(() => posts.length === 1, 'autosave after picking an option');
  assert.equal(posts[0].config.ui.language, 'en');
});

test('显式切换界面语言后服务端原样回显：字典照样重取，页面与下发给 DS Bot 的文案一起换成新语言；语言没变的保存不重取', async () => {
  const zh = messagesFor('zh-CN');
  const en = messagesFor('en');
  const i18nCalls = [];
  const posts = [];
  let saved = defaultConfig();
  const fetchStub = async (url, init = {}) => {
    if (url.endsWith('/api/dsh-glance/i18n')) {
      i18nCalls.push(init.headers['X-DSH-Glance-Locale']);
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ok: true,
          locale: saved.ui.language,
          messages: saved.ui.language === 'en' ? en : zh,
        }),
      };
    }
    if (url.endsWith('/api/dsh-glance/config')) {
      if ((init.method ?? 'GET') === 'GET') {
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ok: true,
            config: saved,
            schema: schemaEntries(),
            pets: [],
            hiddenPets: [],
            managedAssets: false,
          }),
        };
      }
      // 真实服务端：校验后原样回显提交的 ui.language，不会替用户换成别的值。
      saved = JSON.parse(init.body).config;
      posts.push(saved);
      return { ok: true, status: 200, json: async () => ({ ok: true, config: saved }) };
    }
    return { ok: false, status: 404, json: async () => null };
  };
  const dsBot = dsBotStub();
  const harness = await mountZhSettingsPage(fetchStub, dsBot);
  harness.mount();
  await waitFor(() => collectText(harness.tree()).includes('高级设置'), 'chinese settings page ready');
  const i18nCount = () => i18nCalls.length;
  const loaded = i18nCount();

  // 与语言无关的保存：字典不动。
  const petSwitch = findAll(
    harness.tree(),
    node => node.type === 'button' && node.props['data-glance-switch'] === 'pet.enabled',
  )[0];
  assert.ok(petSwitch);
  petSwitch.props.onClick();
  await waitFor(() => posts.length === 1, 'autosave of an unrelated field');
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.equal(posts[0].ui.language, 'zh-CN');
  assert.equal(i18nCount(), loaded, '语言没变就不重取字典');

  // 高级设置里的界面语言选 English：提交 en，应答也是 en。
  const toggle = findAll(
    harness.tree(),
    node => node.type === 'button' && String(node.props.className).includes('dsh-glance-advanced-toggle'),
  )[0];
  assert.ok(toggle);
  toggle.props.onClick();
  const languageMenu = () => findAll(harness.tree(), node => node.type === 'dsh-menu')[2];
  languageMenu().props.onSelect('en');
  await waitFor(() => posts.length === 2, 'autosave of the language');
  assert.equal(posts[1].ui.language, 'en');
  await waitFor(
    () => collectText(harness.tree()).includes('Advanced settings'),
    'english settings page after an explicit switch',
  );
  assert.equal(i18nCount(), loaded + 1, '提交值与应答值相同也要重取字典');
  assert.equal(collectText(harness.tree()).join('').includes('高级设置'), false);

  // DS Bot 外观页那条指引跟着新字典走。DS Bot 的导航行不会重画，可能还挂着切换前的名字，
  // 所以交给跳转按钮的是注册名加上两种语言下显示过的名字。
  const lastNote = JSON.parse(JSON.stringify(dsBot.calls.set.at(-1).note));
  assert.equal(lastNote.text, en['ui.dsbot.managed_note']);
  assert.equal(lastNote.action, en['ui.dsbot.managed_go']);
  assert.deepEqual([...lastNote.navLabels], ['dsh-glance', zh['ui.nav.label'], en['ui.nav.label']]);
});

function luminanceOf(color) {
  const channels = [1, 3, 5].map(offset => Number.parseInt(color.slice(offset, offset + 2), 16) / 255);
  const linear = channels.map(value => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
  return Number((0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]).toFixed(4));
}

test('apply 注入 uiWorkspace 后把页面会话切换入口挂到 window 上，卸载时撤掉', async () => {
  const { loaded, context } = await loadClient();
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
  const opened = [];
  let cleanup = null;
  let requested = null;
  const scope = {
    uiWorkspace: { openSession(id) { opened.push(id); } },
    effect(fn) {
      cleanup = fn();
      return () => {};
    },
  };
  plugin.apply({
    inject(services, callback) {
      requested = [...services];
      callback(scope);
    },
    slots: {
      inject(_key, callback) { return callback; },
      register() { return () => {}; },
    },
  });
  assert.deepEqual(requested, ['uiWorkspace']);
  assert.equal(typeof context.window.__dshGlanceOpenSession, 'function');
  context.window.__dshGlanceOpenSession('session-abc');
  assert.deepEqual(opened, ['session-abc']);
  cleanup();
  assert.equal('__dshGlanceOpenSession' in context.window, false);
});

test('旧版 DSH 没有 ctx.inject/uiWorkspace 时 apply 不抛错，也不挂会话切换入口', async () => {
  const { loaded, context } = await loadClient();
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
  plugin.apply({
    slots: {
      inject(_key, callback) { return callback; },
      register() { return () => {}; },
    },
  });
  assert.equal('__dshGlanceOpenSession' in context.window, false);
});

test('设置页绑定 DS-Bot：bot 列表来自本地 API 下拉选择并保存 id，支持刷新与错误提示', async () => {
  const messages = messagesFor('zh-CN');
  const config = defaultConfig();
  config.pet.ds_bot_enabled = true;
  config.pet.ds_bot_id = '';
  const posts = [];
  let botsCalls = 0;
  let botsReply = {
    ok: true,
    bots: [{ id: 'bot_1', name: '瑞树', role: 'main', busy: false, isMain: true }],
  };
  const fetchStub = async (url, init = {}) => {
    if (url.endsWith('/api/dsh-glance/i18n')) {
      return { ok: true, status: 200, json: async () => ({ ok: true, locale: 'zh-CN', messages }) };
    }
    if (url.endsWith('/api/dsh-glance/ds-bot/bots')) {
      botsCalls += 1;
      return { ok: true, status: 200, json: async () => botsReply };
    }
    if (url.endsWith('/api/dsh-glance/config')) {
      if ((init.method ?? 'GET') === 'GET') {
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ok: true,
            config,
            schema: schemaEntries(),
            pets: [],
            hiddenPets: [],
            managedAssets: false,
            dsBot: { installed: true },
          }),
        };
      }
      const body = JSON.parse(init.body);
      posts.push(body);
      return { ok: true, status: 200, json: async () => ({ ok: true, config: body.config }) };
    }
    return { ok: false, status: 404, json: async () => null };
  };

  const harness = await mountZhSettingsPage(fetchStub);
  harness.mount();
  const pageText = () => collectText(harness.tree()).join('');
  const botMenu = () =>
    findAll(
      harness.tree(),
      node =>
        node.type === 'dsh-menu' &&
        node.props.anchor &&
        node.props.anchor.props &&
        node.props.anchor.props['data-glance-dropdown'] === 'pet.ds_bot_id',
    )[0];
  const refreshButton = () =>
    findAll(
      harness.tree(),
      node =>
        node.type === 'button' &&
        collectText(node).join('') === messages['ui.pet.ds_bot_refresh'],
    )[0];

  await waitFor(() => pageText().includes(messages['ui.pet.ds_bot_refresh']), 'bot picker ready');
  await waitFor(() => botsCalls >= 1, 'bots fetched');
  await waitFor(() => botMenu() !== undefined, 'bot dropdown rendered');

  let menu = botMenu();
  assert.equal(menu.props.selectedId, '__dsh_glance_unbound__');
  assert.deepEqual(
    plain(menu.props.items.map(item => item.id)),
    ['__dsh_glance_unbound__', 'bot_1'],
  );
  assert.equal(menu.props.items[1].label, '瑞树 (bot_1)');
  assert.equal(
    botMenu().props.anchor.props.children[0].props.children,
    messages['ui.pet.ds_bot_unbound'],
  );

  // 选中 bot：立即保存 id（而不是显示名）。
  menu.props.onSelect('bot_1');
  await waitFor(() => posts.length === 1, 'selection saved');
  assert.equal(posts[0].config.pet.ds_bot_id, 'bot_1');
  await waitFor(() => botMenu().props.selectedId === 'bot_1', 'selected bot shown');
  assert.equal(botMenu().props.anchor.props.children[0].props.children, '瑞树 (bot_1)');

  // 手动刷新重新拉取列表；当前值不在新列表时仍作为选项保留。
  const beforeRefresh = botsCalls;
  botsReply = { ok: true, bots: [{ id: 'bot_2', name: 'Other' }] };
  refreshButton().props.onClick();
  await waitFor(() => botsCalls > beforeRefresh, 'refresh refetched bots');
  await waitFor(() => botMenu().props.items.some(item => item.id === 'bot_2'), 'new bot listed');
  menu = botMenu();
  assert.ok(menu.props.items.some(item => item.id === 'bot_1'), '当前值不在列表时保留在下拉里');
  assert.equal(menu.props.selectedId, 'bot_1');

  // API 错误显示在绑定项下方，恢复后再次刷新可恢复列表。
  botsReply = { ok: false, error: '缺少 DS-Bot API token' };
  refreshButton().props.onClick();
  await waitFor(() => pageText().includes('缺少 DS-Bot API token'), 'error shown');
  botsReply = { ok: true, bots: [{ id: 'bot_1', name: '瑞树' }] };
  refreshButton().props.onClick();
  await waitFor(() => !pageText().includes('缺少 DS-Bot API token'), 'error cleared');
  await waitFor(
    () => botMenu().props.items.some(item => item.id === 'bot_1' && item.label === '瑞树 (bot_1)'),
    'bot list restored',
  );
});

test('普通浏览器（无 window.__dshGlanceShell）不注册 dsh-glance:shell 令牌层与壳层样式', async () => {
  const overrides = [];
  const cleanups = [];
  const { loaded, context } = await loadClient({
    document: {
      documentElement: { style: { setProperty() {} }, setAttribute() {}, removeAttribute() {} },
      head: { appendChild() { throw new Error('unexpected shell stylesheet'); } },
      body: {},
    },
  });
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
  plugin.apply({
    theme: {
      overrideTokens(source, tokens) {
        overrides.push({ source, tokens });
        return () => {};
      },
    },
    effect(fn) { cleanups.push(fn()); },
    slots: {
      inject(_key, callback) { return callback; },
      register() { return () => {}; },
    },
  });
  assert.equal(overrides.length, 0, '普通浏览器不注册壳层性能令牌');
  assert.equal('__dshGlanceSetPaused' in context.window, false);
  for (const cleanup of cleanups) {
    if (typeof cleanup === 'function') cleanup();
  }
});

test('原生壳层模式注册 dsh-glance:shell 令牌、托管样式表、暂停协调器与全屏设置同步，并可完整清理', async () => {
  const rootAttrs = new Map();
  const rootProps = new Map();
  const headNodes = [];
  const listeners = new Map();
  const hosts = [];
  let observerCallback = null;
  const root = {
    style: { setProperty(name, value) { rootProps.set(name, value); } },
    setAttribute(name, value) { rootAttrs.set(name, value); },
    removeAttribute(name) { rootAttrs.delete(name); },
  };
  const head = {
    appendChild(node) {
      node.parentNode = head;
      headNodes.push(node);
      return node;
    },
  };
  const document = {
    documentElement: root,
    head,
    body: {},
    hidden: false,
    visibilityState: 'visible',
    createElement(tag) {
      const node = {
        tagName: String(tag).toUpperCase(),
        attrs: new Map(),
        textContent: '',
        setAttribute(name, value) { this.attrs.set(name, value); },
        removeAttribute(name) { this.attrs.delete(name); },
        remove() {
          const index = headNodes.indexOf(this);
          if (index !== -1) headNodes.splice(index, 1);
          this.parentNode = null;
        },
      };
      return node;
    },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      if (listeners.has(type)) listeners.get(type).delete(fn);
    },
    querySelectorAll(selector) {
      if (selector.includes('data-shortcut-modal')) return hosts;
      if (selector.includes('fullpanel-host')) {
        return hosts
          .map(node => (typeof node.closest === 'function' ? node.closest('[role="presentation"]') : null) || node)
          .filter(host => host.attrs.has('data-dsh-glance-fullpanel-host'));
      }
      return [];
    },
  };
  class FakeMutationObserver {
    constructor(callback) { observerCallback = callback; }
    observe() {}
    disconnect() { observerCallback = null; }
  }
  const { loaded, context } = await loadClient({
    document,
    MutationObserver: FakeMutationObserver,
    window: { __dshGlanceShell: { opacity: 0.9, transparent: true } },
  });
  const plugin = loaded.factory(hostRequire(simpleReactStub()).require);
  const overrides = [];
  let disposed = 0;
  const cleanups = [];
  plugin.apply({
    theme: {
      overrideTokens(source, tokens) {
        overrides.push({ source, tokens });
        return () => { disposed += 1; };
      },
    },
    effect(fn) { cleanups.push(fn()); },
    slots: {
      inject(_key, callback) { return callback; },
      register() { return () => {}; },
    },
  });

  assert.equal(overrides.length, 1);
  assert.equal(overrides[0].source, 'dsh-glance:shell');
  assert.deepEqual(plain(overrides[0].tokens), {
    '--dsw-mask-blur': { light: 'none', dark: 'none' },
    '--dsw-menu-backdrop-filter': { light: 'none', dark: 'none' },
    '--dsw-menu-surface-fill': {
      light: 'rgba(252,253,254,0.96)',
      dark: 'rgba(42,44,50,0.96)',
    },
    '--ds-transition-duration': { light: '0.14s', dark: '0.14s' },
    '--ds-transition-duration-slow': { light: '0.14s', dark: '0.14s' },
  });

  const style = headNodes.find(node => node.attrs.get('data-plugin-css') === 'dsh-glance-shell');
  assert.ok(style, '壳层样式表已注入');
  for (const needle of [
    "div[class$='_frame'][data-animating]",
    'transition:none!important',
    'DropOverlay',
    'DropZone',
    'backdrop-filter:none!important',
    'animation-play-state:paused!important',
    'content-visibility:hidden!important',
    '--bt-set-w:100vw!important',
    '--bt-set-h:100vh!important',
    '.bt-settings-main',
    '.bt-settings-page>*',
  ]) {
    assert.ok(style.textContent.includes(needle), `壳层样式缺少：${needle}`);
  }
  assert.equal(rootProps.get('--dsh-glance-bg-alpha'), '0.9');
  assert.equal(typeof context.window.__dshGlanceSetPaused, 'function');
  context.window.__dshGlanceSetPaused(true);
  assert.equal(rootAttrs.get('data-dsh-glance-paused'), '1');
  context.window.__dshGlanceSetPaused(false);
  assert.equal(rootAttrs.get('data-dsh-glance-paused'), undefined);
  document.hidden = true;
  document.visibilityState = 'hidden';
  for (const fn of [...(listeners.get('visibilitychange') || [])]) fn();
  assert.equal(rootAttrs.get('data-dsh-glance-paused'), '1');
  document.hidden = false;
  document.visibilityState = 'visible';
  for (const fn of [...(listeners.get('visibilitychange') || [])]) fn();
  assert.equal(rootAttrs.get('data-dsh-glance-paused'), undefined);

  const overlay = {
    nodeType: 1,
    attrs: new Map([['role', 'presentation']]),
    setAttribute(name, value) { this.attrs.set(name, value); },
    removeAttribute(name) { this.attrs.delete(name); },
    hasAttribute(name) { return this.attrs.has(name); },
    matches(selector) { return selector.includes('presentation'); },
    querySelector(selector) { return selector.includes('data-shortcut-modal') ? host : null; },
  };
  const host = {
    nodeType: 1,
    parentElement: overlay,
    attrs: new Map([['data-shortcut-modal', 'settings']]),
    setAttribute(name, value) { this.attrs.set(name, value); },
    removeAttribute(name) { this.attrs.delete(name); },
    hasAttribute(name) { return this.attrs.has(name); },
    closest(selector) { return selector.includes('presentation') ? overlay : null; },
    matches(selector) { return selector.includes('data-shortcut-modal'); },
  };
  hosts.push(host);
  observerCallback([{ addedNodes: [overlay], removedNodes: [] }]);
  assert.equal(rootAttrs.get('data-dsh-glance-fullpanel'), '1');
  assert.equal(overlay.attrs.get('data-dsh-glance-fullpanel-host'), '1');
  hosts.splice(hosts.indexOf(host), 1);
  observerCallback([{ addedNodes: [], removedNodes: [overlay] }]);
  assert.equal(rootAttrs.get('data-dsh-glance-fullpanel'), undefined);
  assert.equal(overlay.attrs.has('data-dsh-glance-fullpanel-host'), false);

  const botMask = {
    nodeType: 1,
    attrs: new Map([['class', 'bt-ui-dialog-mask']]),
    setAttribute(name, value) { this.attrs.set(name, value); },
    removeAttribute(name) { this.attrs.delete(name); },
    hasAttribute(name) { return this.attrs.has(name); },
    matches(selector) { return selector.includes('.bt-ui-dialog-mask'); },
    querySelector(selector) { return selector.includes('.bt-settings') ? botHost : null; },
  };
  const botHost = {
    nodeType: 1,
    parentElement: botMask,
    attrs: new Map([['class', 'bt-settings']]),
    setAttribute(name, value) { this.attrs.set(name, value); },
    removeAttribute(name) { this.attrs.delete(name); },
    hasAttribute(name) { return this.attrs.has(name); },
    closest(selector) { return selector.includes('.bt-ui-dialog-mask') ? botMask : null; },
    matches(selector) { return selector.includes('.bt-settings'); },
  };
  hosts.push(botHost);
  observerCallback([{ addedNodes: [botMask], removedNodes: [] }]);
  assert.equal(rootAttrs.get('data-dsh-glance-fullpanel'), '1');
  assert.equal(botMask.attrs.get('data-dsh-glance-fullpanel-host'), '1');
  hosts.splice(hosts.indexOf(botHost), 1);
  observerCallback([{ addedNodes: [], removedNodes: [botMask] }]);
  assert.equal(rootAttrs.get('data-dsh-glance-fullpanel'), undefined);
  assert.equal(botMask.attrs.has('data-dsh-glance-fullpanel-host'), false);

  for (const cleanup of cleanups) {
    if (typeof cleanup === 'function') cleanup();
  }
  assert.equal(disposed, 1);
  assert.equal(headNodes.length, 0, '卸载时移除壳层样式表');
  assert.equal('__dshGlanceSetPaused' in context.window, false);
  assert.equal(rootAttrs.has('data-dsh-glance-paused'), false);
  assert.equal(rootAttrs.has('data-dsh-glance-fullpanel'), false);
});
