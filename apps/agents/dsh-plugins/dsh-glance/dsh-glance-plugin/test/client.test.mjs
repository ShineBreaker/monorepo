import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

test('client.js 是单文件经典脚本，工厂导出与 settings.section 注册形状符合 DSH 契约', async () => {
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
  });
  new vm.Script(code, { filename: 'lib/client.js' }).runInContext(context);

  assert.ok(loaded, '应当调用 window.__ModuleLoader__.load');
  assert.equal(loaded.id, 'dsh-glance-plugin');
  assert.equal(typeof loaded.factory, 'function');

  const ReactStub = {
    createElement: () => null,
    useState: initial => [initial, () => {}],
    useEffect: () => {},
    useCallback: fn => fn,
  };
  const requested = [];
  const plugin = loaded.factory(specifier => {
    requested.push(specifier);
    assert.equal(specifier, 'react');
    return ReactStub;
  });

  assert.deepEqual(requested, ['react']);
  assert.equal(plugin.name, 'dsh-glance-plugin');
  assert.deepEqual([...plugin.inject], ['slots']);
  assert.equal(typeof plugin.apply, 'function');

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

  assert.equal(injectedKey, 'settings.section');
  assert.equal(typeof injectedCallback, 'function');
  const iterator = injectedCallback();
  assert.equal(typeof iterator.next, 'function');
  iterator.next();

  assert.ok(registration, '应当通过 slots.register 注册组件');
  assert.equal(registration.descriptor.name, 'settings.section');
  assert.equal(registration.descriptor.id, 'dsh-glance');
  assert.equal(registration.descriptor.order, 40);
  assert.equal(registration.descriptor.label(), 'dsh-glance');
  assert.equal(typeof registration.descriptor.inject, 'function');
  assert.deepEqual({ ...registration.descriptor.inject() }, {});
  assert.equal(typeof registration.component, 'function');

  assert.match(code, /data-plugin-css="dsh-glance"/);
  assert.match(code, /fetch\(configUrl\(\)/);
  assert.match(code, /method: 'POST'/);
  assert.match(code, /'content-type': 'application\/json'/);
});
