import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createTools, peerForModel } from '../src/tools.js'
import { BackendRegistry } from '../src/registry.js'
import { AtelierError } from '../src/errors.js'

function fakeAdapter() {
  const calls = []
  return {
    id: 'herdr',
    calls,
    capabilities: {},
    async available() { return true },
    async list() {
      return [{ ref: { backend: 'herdr', id: 't1' }, name: 'one', state: 'idle', cwd: '/tmp' }]
    },
    async get(ref) { return ref.id === 't1' ? { ref, state: 'idle' } : null },
    async start(spec) { calls.push(['start', spec]); return { backend: 'herdr', id: 't2' } },
    async send(ref, text, opts) { calls.push(['send', ref.id, text, opts?.submit, opts?.force, opts?.wait]); return { turn: 3 } },
    async read(ref, opts) { calls.push(['read', ref.id, opts?.lines]); return { text: 'hello screen' } },
    async wait(ref, opts) { calls.push(['wait', ref.id, opts?.timeoutSec, opts?.output]); return { ended: true, state: 'done', turn: 1 } },
    async keys(ref, keys) { calls.push(['keys', ref.id, keys]); return { sent: true } },
    async interrupt(ref) { calls.push(['interrupt', ref.id]); return { interrupted: true } },
    async close(ref) { calls.push(['close', ref.id]); return { closed: true } },
  }
}

function setup() {
  const adapter = fakeAdapter()
  const registry = new BackendRegistry()
  registry.register(adapter)
  const defs = createTools({ registry, defineTool: x => x, config: { defaultWaitSec: 10 } })
  const byName = Object.fromEntries(defs.map(d => [d.name, d]))
  return { adapter, defs, byName }
}

test('all eight peer tools are registered with parameters', () => {
  const { defs } = setup()
  assert.deepEqual(defs.map(d => d.name), [
    'peer_list', 'peer_start', 'peer_send', 'peer_read', 'peer_wait', 'peer_keys', 'peer_interrupt', 'peer_close',
  ])
  for (const d of defs) assert.ok(d.parameters && d.description && d.output && typeof d.execute === 'function')
})

test('peer_list and peerForModel compaction', async () => {
  const { byName } = setup()
  const value = await byName.peer_list.execute({})
  assert.deepEqual(value.peers, [{ peer: 'herdr:t1', state: 'idle', name: 'one', cwd: '/tmp' }])
  const text = byName.peer_list.output.render({}, value)[0].text
  assert.match(text, /herdr:t1 idle name=one/)
  assert.equal(peerForModel({ ref: { backend: 'herdr', id: 't1' }, state: 'idle', argv: ['bash'] }).argv[0], 'bash')
})

test('peer_start calls the adapter with the spec', async () => {
  const { byName, adapter } = setup()
  const v = await byName.peer_start.execute({ command: ['bash', '-lc', 'true'], cwd: '/tmp', name: 'x' })
  assert.deepEqual(v, { peer: 'herdr:t2' })
  assert.equal(adapter.calls[0][1].command[0], 'bash')
  assert.equal(byName.peer_start.output.render({}, v)[0].text, 'started herdr:t2')
  await assert.rejects(() => byName.peer_start.execute({}), /needs command, line or template/)
})

test('peer_send maps args and errors; blocked error → PEER_BLOCKED via registry path', async () => {
  const { byName, adapter } = setup()
  const v = await byName.peer_send.execute({ peer: 'herdr:t1', text: 'hi', wait: true, timeout_sec: 30 })
  assert.equal(v.sent, true)
  assert.equal(v.turn, 3)
  const call = adapter.calls.at(-1)
  assert.deepEqual(call, ['send', 't1', 'hi', true, false, true])

  adapter.send = async () => { const e = new Error('blocked on person'); e.kind = 'blocked'; throw e }
  await assert.rejects(() => byName.peer_send.execute({ peer: 'herdr:t1', text: 'x' }), error => {
    assert.ok(error instanceof AtelierError)
    assert.equal(error.code, 'PEER_BLOCKED')
    return true
  })
})

test('peer_read/peer_wait/peer_keys/peer_interrupt/peer_close', async () => {
  const { byName, adapter } = setup()
  const read = await byName.peer_read.execute({ peer: 'herdr:t1', lines: 5 })
  assert.equal(read.text, 'hello screen')
  assert.equal(byName.peer_read.output.render({}, read)[0].text, 'hello screen')

  const w = await byName.peer_wait.execute({ peer: 'herdr:t1', output: 'X' })
  assert.equal(w.ended, true)
  assert.equal(w.state, 'done')
  assert.equal(adapter.calls.at(-1)[2], 10)

  await byName.peer_keys.execute({ peer: 'herdr:t1', keys: ['enter'] })
  await byName.peer_interrupt.execute({ peer: 'herdr:t1' })
  const closed = await byName.peer_close.execute({ peer: 'herdr:t1' })
  assert.deepEqual(closed, { peer: 'herdr:t1', closed: true })
  const intr = await byName.peer_close.execute({ peer: 'herdr:t1', mode: 'interrupt' })
  assert.deepEqual(intr, { peer: 'herdr:t1', interrupted: true })
})

test('a bare peer name resolves when unique, and errors when not found', async () => {
  const { byName } = setup()
  const v = await byName.peer_read.execute({ peer: 't1' })
  assert.equal(v.peer, 'herdr:t1')
  await assert.rejects(() => byName.peer_read.execute({ peer: 't9' }), error => {
    assert.equal(error.code, 'PEER_NOT_FOUND')
    return true
  })
})

test('peer_start asks herdr-app to show the terminal and mirrors it into a DSH view; peer_close closes it', async () => {
  const adapter = fakeAdapter()
  const registry = new BackendRegistry()
  registry.register(adapter)
  const opened = []
  const closed = []
  const views = {
    open(agent, ref, opts) { opened.push([agent, ref, opts]); return Promise.resolve() },
    close(ref) { closed.push(ref); return Promise.resolve() },
  }
  const defs = createTools({ registry, defineTool: x => x, views })
  const byName = Object.fromEntries(defs.map(d => [d.name, d]))
  const agent = { id: 'root' }

  await byName.peer_start.execute({ command: ['bash'], name: 'review' }, { agent })
  assert.equal(adapter.calls.find(c => c[0] === 'start')[1].showInApp, true)
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(opened.length, 1)
  assert.equal(opened[0][0], agent)
  assert.deepEqual(opened[0][1], { backend: 'herdr', id: 't2' })
  assert.equal(opened[0][2].label, 'review')

  await byName.peer_close.execute({ peer: 'herdr:t2' })
  assert.deepEqual(closed, [{ backend: 'herdr', id: 't2' }])
  await byName.peer_close.execute({ peer: 'herdr:t2', mode: 'interrupt' })
  assert.equal(closed.length, 1)
})
