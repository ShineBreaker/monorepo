import { test } from 'node:test'
import assert from 'node:assert/strict'
import { fileURLToPath } from 'node:url'
import { mkdtempSync, readFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { NexBackend } from '../src/backends/nex.js'

const FAKE = fileURLToPath(new URL('./fixtures/fake-rex.mjs', import.meta.url))

function make(logPath) {
  const env = { ...process.env, FAKE_REX_LOG: logPath }
  return new NexBackend({ rexPath: FAKE, env })
}

test('nex backend: whoami + block ls → peers', async () => {
  const log = join(mkdtempSync(join(tmpdir(), 'atelier-nex-')), 'log.jsonl')
  const b = make(log)
  assert.equal(await b.available(), true)
  const peers = await b.list()
  assert.equal(peers.length, 1)
  assert.equal(peers[0].ref.id, 'block:00000000-0000-4000-8000-000000000001')
  assert.equal(peers[0].name, 'shell')
  assert.equal(peers[0].agent, 'bash')
  const got = await b.get({ backend: 'nex', id: 'block:00000000-0000-4000-8000-000000000001' })
  assert.equal(got.name, 'shell')
})

test('nex backend: start builds rex run args and returns block id', async () => {
  const log = join(mkdtempSync(join(tmpdir(), 'atelier-nex-')), 'log.jsonl')
  const b = make(log)
  const ref = await b.start({ command: ['bash', '-lc', 'true'], name: 'probe', cwd: '/tmp', env: { FOO: 'bar' } })
  assert.deepEqual(ref, { backend: 'nex', id: 'block:00000000-0000-4000-8000-000000000002' })
  const calls = readFileSync(log, 'utf8').trim().split('\n').map(l => JSON.parse(l))
  assert.deepEqual(calls.at(-1), ['run', '--json', '--focus=false', '--label', 'probe', '-c', '/tmp', '--env', 'FOO=bar', '--', 'bash', '-lc', 'true'])
})

test('nex backend: send (submit on/off), read, wait, keys, interrupt', async () => {
  const log = join(mkdtempSync(join(tmpdir(), 'atelier-nex-')), 'log.jsonl')
  const b = make(log)
  const ref = { backend: 'nex', id: 'block:abc' }
  await b.send(ref, 'hello', { submit: true })
  await b.send(ref, 'hello', { submit: false })
  const calls = readFileSync(log, 'utf8').trim().split('\n').map(l => JSON.parse(l))
  assert.deepEqual(calls.at(-2), ['send', '-b', 'block:abc', '--submit', '--', 'hello'])
  assert.deepEqual(calls.at(-1), ['send', '-b', 'block:abc', '--', 'hello'])

  const read = await b.read(ref)
  assert.equal(read.text.trim(), 'captured block:abc trim')
  const w = await b.wait(ref, { timeoutSec: 3 })
  assert.equal(w.ended, true)
  assert.equal(w.state, 'exited')
  assert.equal(w.exit.code, 0)
  const intr = await b.interrupt(ref)
  assert.equal(intr.interrupted, true)
  await b.keys(ref, ['enter'])
})

test('nex backend: wait timeout is a check-in', async () => {
  const log = join(mkdtempSync(join(tmpdir(), 'atelier-nex-')), 'log.jsonl')
  const env = { ...process.env, FAKE_REX_LOG: log, FAKE_REX_WAIT: 'timeout' }
  const b = new NexBackend({ rexPath: FAKE, env })
  const w = await b.wait({ backend: 'nex', id: 'block:abc' }, { timeoutSec: 1 })
  assert.equal(w.ended, false)
  assert.equal(w.timedOut, true)
})

test('nex backend: available is false without a rex binary', async () => {
  const b = new NexBackend({ rexPath: '/nonexistent/rex', env: { PATH: '/nonexistent' } })
  assert.equal(b.resolvedPath, '/nonexistent/rex')
  const prev = process.env.PATH
  try {
    process.env.PATH = '/nonexistent'
    const b2 = new NexBackend({ env: { PATH: '/nonexistent' } })
    assert.equal(await b2.available(), false)
  } finally {
    process.env.PATH = prev
  }
})
