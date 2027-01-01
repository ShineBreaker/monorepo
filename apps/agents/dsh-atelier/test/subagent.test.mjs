import { test } from 'node:test'
import assert from 'node:assert/strict'
import { AtelierSubagentProvider } from '../src/subagent.js'

function fakeAdapter(overrides = {}) {
  const calls = []
  const adapter = {
    id: 'herdr',
    calls,
    async start(spec) { calls.push(['start', spec]); return { backend: 'herdr', id: 't5' } },
    async get() { return { reported: true, state: 'idle' } },
    async send(ref, text, opts) { calls.push(['send', ref.id, text, opts?.submit]); return { turn: 1 } },
    async wait(ref, opts) { calls.push(['wait', ref.id, opts?.timeoutSec]); return { ended: true, state: 'done' } },
    async read() { return { text: 'FINAL ANSWER' } },
    async interrupt(ref) { calls.push(['interrupt', ref.id]) },
    async close(ref) { calls.push(['close', ref.id]) },
    ...overrides,
  }
  const registry = { preferred: () => adapter }
  return { adapter, registry }
}

const request = (extra = {}) => ({
  prompt: [{ type: 'text', text: 'do the thing' }],
  cwd: '/tmp/work',
  signal: new AbortController().signal,
  ...extra,
})

test('subagent provider: start, wait, read → completed result with the final text', async () => {
  const { adapter, registry } = fakeAdapter()
  const p = new AtelierSubagentProvider({ registry, config: { subagent: { command: ['pi'], timeoutSec: 99 } } })
  assert.equal(p.name, 'atelier')
  assert.equal(p.inheritsParentContext, false)
  assert.deepEqual(p.capabilities, { agentOptions: false, agentPreset: false, depthLimit: false })
  const run = await p.start(request())
  const result = await run.result
  assert.deepEqual(result, { output: [{ type: 'text', text: 'FINAL ANSWER' }], stopReason: 'completed' })
  assert.deepEqual(adapter.calls.filter(c => c[0] === 'start')[0][1].command, ['pi'])
  assert.equal(adapter.calls.find(c => c[0] === 'send')[2], 'do the thing')
  await run.dispose()
  assert.ok(adapter.calls.some(c => c[0] === 'close'))
})

test('subagent provider: template launches with task, without a separate send', async () => {
  const { adapter, registry } = fakeAdapter()
  const p = new AtelierSubagentProvider({ registry, config: { subagent: { template: 'pi-role' } } })
  const run = await p.start(request())
  await run.result
  const start = adapter.calls.find(c => c[0] === 'start')[1]
  assert.equal(start.template, 'pi-role')
  assert.equal(start.task, 'do the thing')
  assert.equal(adapter.calls.some(c => c[0] === 'send'), false)
})

test('subagent provider: abort → aborted stopReason', async () => {
  const { adapter, registry } = fakeAdapter({
    wait(ref, opts) {
      return new Promise((resolve, reject) => {
        opts.signal.addEventListener('abort', () => {
          const e = new Error('aborted'); e.name = 'AbortError'; reject(e)
        }, { once: true })
      })
    },
  })
  const p = new AtelierSubagentProvider({ registry, config: { subagent: { command: ['pi'] } } })
  const ac = new AbortController()
  const run = await p.start(request({ signal: ac.signal }))
  ac.abort()
  const result = await run.result
  assert.equal(result.stopReason, 'aborted')
  await run.dispose()
  assert.ok(adapter.calls.some(c => c[0] === 'close'))
})

test('subagent provider: error state → error stopReason with safe diagnostic', async () => {
  const { adapter, registry } = fakeAdapter({
    async wait() { return { ended: true, state: 'error' } },
    async read() { return { text: '' } },
  })
  const p = new AtelierSubagentProvider({ registry, config: { subagent: { command: ['pi'] } } })
  const run = await p.start(request())
  const result = await run.result
  assert.equal(result.stopReason, 'error')
  assert.match(result.diagnostic, /error/)
  assert.ok(Buffer.byteLength(result.diagnostic, 'utf8') <= 4096)
  await run.dispose()
})

test('subagent provider: agent + model from the settings build the command (unless command is set)', async () => {
  const { adapter, registry } = fakeAdapter()
  const p = new AtelierSubagentProvider({ registry, config: { subagent: { agent: 'claude', model: 'claude-opus-4' } } })
  const run = await p.start(request())
  await run.result
  assert.deepEqual(adapter.calls.find(c => c[0] === 'start')[1].command, ['claude', '--model', 'claude-opus-4'])
})

test('subagent provider: refuses without command/template', async () => {
  const { registry } = fakeAdapter()
  const p = new AtelierSubagentProvider({ registry, config: { subagent: {} } })
  await assert.rejects(() => p.start(request()), /subagent\.command/)
})

test('subagent provider: started herdr terminal is shown in DSH and closed with the run', async () => {
  const { adapter, registry } = fakeAdapter()
  const opened = []
  const closed = []
  const views = {
    open(agent, ref, opts) { opened.push([agent, ref, opts]); return Promise.resolve() },
    close(ref) { closed.push(ref); return Promise.resolve() },
  }
  const parent = { id: 'parent' }
  const p = new AtelierSubagentProvider({ registry, config: { subagent: { command: ['pi'] } }, views })
  const run = await p.start(request({ parent, label: 'review' }))
  await run.result
  assert.equal(adapter.calls.find(c => c[0] === 'start')[1].showInApp, true)
  assert.equal(opened.length, 1)
  assert.equal(opened[0][0], parent)
  assert.equal(opened[0][2].label, 'review')
  assert.equal(closed.length, 0)
  await run.dispose()
  assert.deepEqual(closed, [{ backend: 'herdr', id: 't5' }])
})
