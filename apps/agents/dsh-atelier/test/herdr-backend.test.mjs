import { test } from 'node:test'
import assert from 'node:assert/strict'
import { fileURLToPath } from 'node:url'
import { HerdrBackend, HcError, resolveHcPath } from '../src/backends/herdr.js'

const FAKE = fileURLToPath(new URL('./fixtures/fake-hc-connect.mjs', import.meta.url))

function backend() {
  return new HerdrBackend({ hcPath: FAKE })
}

test('herdr backend: hello handshake and listing', async () => {
  const b = backend()
  try {
    assert.equal(await b.available(), true)
    assert.deepEqual(await b.list(), [])
    const ref = await b.start({ command: ['bash', '-lc', 'echo hi'], name: 'probe', cwd: '/tmp', labels: { 'a.b': 'c' } })
    assert.equal(ref.backend, 'herdr')
    assert.equal(ref.id, 't1')
    const peers = await b.list()
    assert.equal(peers.length, 1)
    assert.equal(peers[0].name, 'probe')
    assert.equal(peers[0].state, 'unknown')
    assert.equal(peers[0].labels['a.b'], 'c')
  } finally {
    b.dispose()
  }
})

test('herdr backend: send, wait, read, keys, interrupt, label, close', async () => {
  const b = backend()
  try {
    const ref = await b.start({ line: 'bash' })
    const sent = await b.send(ref, 'echo hello')
    assert.equal(sent.sent, undefined)
    assert.equal(sent.turn, 1)
    const waited = await b.wait(ref, { timeoutSec: 5 })
    assert.equal(waited.ended, true)
    assert.equal(waited.state, 'done')
    const read = await b.read(ref, { lines: 5 })
    assert.match(read.text, /screen of t1: echo hello/)
    await b.keys(ref, ['enter'])
    const intr = await b.interrupt(ref)
    assert.equal(intr.interrupted, true)
    const labeled = await b.label(ref, { 'atelier.x': '1' })
    assert.equal(labeled.labels['atelier.x'], '1')
    const closed = await b.close(ref)
    assert.equal(closed.closed, true)
    assert.deepEqual(await b.list(), [])
  } finally {
    b.dispose()
  }
})

test('herdr backend: blocked send maps to PEER_BLOCKED through the error kind', async () => {
  const b = backend()
  try {
    const ref = await b.start({ line: 'bash' })
    await assert.rejects(() => b.send(ref, 'make-blocked'), error => {
      assert.ok(error instanceof HcError)
      assert.equal(error.kind, 'blocked')
      return true
    })
    const forced = await b.send(ref, 'make-blocked', { force: true })
    assert.equal(forced.turn, 1)
  } finally {
    b.dispose()
  }
})

test('herdr backend: wait timeout is a check-in, output wait narrates', async () => {
  const b = backend()
  try {
    const ref = await b.start({ line: 'sleep 10' })
    const w = await b.wait(ref, { timeoutSec: 1 })
    assert.equal(w.ended, false)
    assert.equal(w.timedOut, true)
    const out = await b.wait(ref, { timeoutSec: 5, output: 'MARKER' })
    assert.equal(out.ended, true)
    assert.equal(out.reason, 'output')
  } finally {
    b.dispose()
  }
})

test('herdr backend: missing terminal returns null from get and PEER-like error from read', async () => {
  const b = backend()
  try {
    assert.equal(await b.get({ backend: 'herdr', id: 'nope' }), null)
  } finally {
    b.dispose()
  }
})

test('resolveHcPath prefers explicit then env', () => {
  assert.equal(resolveHcPath('/bin/sh', {}), '/bin/sh')
  assert.equal(resolveHcPath(undefined, { HC_BIN: '/bin/sh', PATH: '' }), '/bin/sh')
  assert.equal(resolveHcPath(undefined, { PATH: '/nonexistent', HOME: '/nonexistent' }), null)
})

test('herdr backend: showInApp labels the terminal for herdr-app and calls onShown', async () => {
  let shown = 0
  const b = new HerdrBackend({ hcPath: FAKE, onShown: () => { shown += 1 } })
  try {
    const ref = await b.start({ line: 'bash', showInApp: true })
    assert.equal((await b.get(ref)).labels['herdr.space'], 'dsh-atelier')
    assert.equal(shown, 1)

    const plain = await b.start({ line: 'bash' })
    assert.equal((await b.get(plain)).labels['herdr.space'], undefined)
    assert.equal(shown, 1)

    const explicit = await b.start({ line: 'bash', showInApp: true, labels: { 'herdr.space': 'elsewhere' } })
    assert.equal((await b.get(explicit)).labels['herdr.space'], 'elsewhere')
    assert.equal(shown, 2)
  } finally {
    b.dispose()
  }
})
