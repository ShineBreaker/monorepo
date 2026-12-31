import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, writeFileSync, chmodSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { atelierOptions, piModels, which } from '../src/options.js'
import { normalizeConfig } from '../src/config.js'

test('options: backends and agents come from what is on PATH; pi models from models.json', () => {
  const home = mkdtempSync(join(tmpdir(), 'atelier-options-'))
  try {
    const bin = join(home, 'bin')
    mkdirSync(bin)
    for (const name of ['hc', 'pi', 'claude']) {
      const p = join(bin, name)
      writeFileSync(p, '#!/bin/sh\n')
      chmodSync(p, 0o755)
    }
    const agentDir = join(home, 'pi-agent')
    mkdirSync(agentDir)
    writeFileSync(join(agentDir, 'models.json'), JSON.stringify({
      providers: {
        magpie: { models: [{ id: 'group/cheap-first' }, { id: 'auto/deepseek-v4.1-flash' }] },
        openai: { models: [{ id: 'gpt-5' }] },
      },
    }))
    const env = { HOME: home, PATH: bin, PI_CODING_AGENT_DIR: agentDir }
    assert.equal(which('pi', env), join(bin, 'pi'))
    assert.equal(which('codex', env), null)
    assert.deepEqual(piModels(env), ['magpie/group/cheap-first', 'magpie/auto/deepseek-v4.1-flash', 'openai/gpt-5'])

    const o = atelierOptions({ env })
    assert.deepEqual(o.backends, [
      { id: 'herdr', available: true },
      { id: 'nex', available: false },
    ])
    assert.equal(o.agents.find(a => a.id === 'pi').available, true)
    assert.equal(o.agents.find(a => a.id === 'claude').available, true)
    assert.equal(o.agents.find(a => a.id === 'codex').available, false)
    assert.deepEqual(o.models.pi, ['magpie/group/cheap-first', 'magpie/auto/deepseek-v4.1-flash', 'openai/gpt-5'])
  } finally {
    rmSync(home, { recursive: true, force: true })
  }
})

test('normalizeConfig reads plain and volatile-shaped fields', () => {
  const volatile = value => ({ get: () => value })
  const plain = normalizeConfig({})
  assert.equal(plain.defaultBackend, 'herdr')
  assert.equal(plain.subagentAgent, 'pi')
  assert.equal(plain.subagentModel, '')
  const v = normalizeConfig({
    defaultBackend: volatile('nex'),
    subagentAgent: volatile('claude'),
    subagentModel: volatile('claude-opus-4'),
    backends: { herdr: { enabled: false } },
  })
  assert.equal(v.defaultBackend, 'nex')
  assert.equal(v.subagentAgent, 'claude')
  assert.equal(v.subagentModel, 'claude-opus-4')
  assert.equal(v.backends.herdr.enabled, false)
  assert.equal(v.backends.nex.enabled, true)
})
