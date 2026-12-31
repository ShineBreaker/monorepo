import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import vm from 'node:vm'
import { fileURLToPath } from 'node:url'

const CLIENT = fileURLToPath(new URL('../src/client.js', import.meta.url))

test('client.js is a lazy-CJS factory that registers the bundle settings page', () => {
  const code = readFileSync(CLIENT, 'utf8')
  let entry
  const sandbox = { window: { __ModuleLoader__: { load(e) { entry = e } } } }
  vm.runInNewContext(code, sandbox, { filename: 'client.js' })
  assert.equal(entry.id, 'dsh-atelier')
  assert.equal(typeof entry.factory, 'function')

  class SettingsFormModel {
    constructor(scope, fields) { this.scope = scope; this.fields = fields }
    shell() { return { writable: true, saving: false, dirty: false } }
    field(name) { return { text: '', overridden: false, invalid: false, name } }
    actions() { return { edit() {}, resetField() {}, save() {}, discard() {} } }
    bind(fn) { return { get: fn } }
    dispose() {}
  }
  const required = []
  const mod = entry.factory(name => {
    required.push(name)
    if (name === 'react') return { createElement: () => null, useEffect: () => {}, useId: () => 'id', useState: () => [null, () => {}] }
    if (name === '@deepseek-ai/dsh-client-ui-primitives/client') {
      return { SettingsForm: function SettingsForm() {}, SettingsFormModel, settingsTextField: field => ({ type: 'text', field }) }
    }
    throw new Error(`unexpected require(${name})`)
  })
  assert.ok(required.includes('react'))
  assert.ok(required.includes('@deepseek-ai/dsh-client-ui-primitives/client'))
  assert.equal(typeof mod.apply, 'function')
  assert.deepEqual(Array.from(mod.inject), ['slots', 'locale', 'configForms'])

  let registered = null
  const ctx = {
    effect(fn) { const dispose = fn(); return dispose },
    locale: { register(ns, dicts) { assert.equal(ns, 'atelierSettings'); assert.ok(dicts.en && dicts.zh); return () => {} } },
    configForms: { get(ns) { assert.equal(ns, 'atelier'); return { namespace: ns } }, whileServed(ns, cb) { assert.deepEqual(Array.from(ns), ['atelier']); cb() } },
    slots: {
      inject(name, cb) { assert.equal(name, 'plugins.bundle.config'); cb() },
      register(options, component) { registered = { options, component }; return () => {} },
    },
  }
  mod.apply(ctx)
  assert.ok(registered)
  assert.equal(registered.options.name, 'plugins.bundle.config')
  assert.equal(registered.options.key, 'dsh-atelier')
  assert.equal(registered.options.locale, 'atelierSettings')
  assert.equal(typeof registered.component, 'function')
  assert.ok(registered.options.inject().hooks.atelierForm)
})
