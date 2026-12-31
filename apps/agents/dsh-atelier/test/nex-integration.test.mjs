// Real nex integration tests. Uses the Nex server the user already runs: the
// blocks this file creates are labelled `atelier-it-*` and closed at the end.
//
// Opt in with ATELIER_IT=1 (and a working `rex`: REX_BIN, PATH, or nex's own
// ~/.local/share/nex/bin/rex shim). Skips when rex is absent.

import { test, after } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { NexBackend, resolveRexPath } from '../src/backends/nex.js'
import { MirrorManager } from '../src/reverse/mirror.js'

const IT = process.env.ATELIER_IT === '1'
const REX = resolveRexPath(undefined, process.env)
const skip = !IT || !REX
const backend = new NexBackend()
const PROXY = fileURLToPath(new URL('../src/reverse/proxy.js', import.meta.url))
const made = []

const sleep = ms => new Promise(r => setTimeout(r, ms))
async function until(fn, { timeoutMs = 20_000, everyMs = 250 } = {}) {
  const deadline = Date.now() + timeoutMs
  let last
  while (Date.now() < deadline) {
    try {
      const value = await fn()
      if (value) return value
      last = value
    } catch (error) { last = error }
    await sleep(everyMs)
  }
  throw new Error(`timed out waiting; last=${last instanceof Error ? last.message : JSON.stringify(last)}`)
}

after(async () => {
  for (const ref of made) { try { await backend.close(ref) } catch {} }
  await sleep(300)
})

test('nex IT: available and list reach the user Nex server', { skip }, async () => {
  assert.equal(await backend.available(), true)
  const peers = await backend.list()
  assert.ok(Array.isArray(peers))
  for (const p of peers) assert.equal(p.ref.backend, 'nex')
})

test('nex IT: start bash block, read, send, wait timeout, close', { skip }, async () => {
  const ref = await backend.start({ command: ['bash', '--norc', '--noprofile'], name: `atelier-it-${process.pid}`, cwd: '/tmp' })
  made.push(ref)
  assert.match(ref.id, /^block:/)
  await until(async () => (await backend.read(ref)).text.includes('bash'), { timeoutMs: 10_000 })

  await backend.send(ref, 'echo ATELIER-NEX-OK')
  await until(async () => (await backend.read(ref)).text.includes('ATELIER-NEX-OK'), { timeoutMs: 10_000 })

  const w = await backend.wait(ref, { timeoutSec: 1 })
  assert.equal(w.ended, false)
  assert.equal(w.timedOut, true)

  const intr = await backend.interrupt(ref)
  assert.equal(intr.interrupted, true)
  await backend.keys(ref, ['enter'])

  await backend.close(ref)
  await until(async () => !(await backend.list()).some(p => p.ref.id === ref.id), { timeoutMs: 10_000 })
  made.splice(made.indexOf(ref), 1)
})

test('nex IT: wait returns the exit code of a program that ends', { skip }, async () => {
  const ref = await backend.start({ command: ['sh', '-c', 'echo ATELIER-EXIT; sleep 0.3'], name: `atelier-it-exit-${process.pid}`, cwd: '/tmp' })
  const w = await backend.wait(ref, { timeoutSec: 15 })
  assert.equal(w.ended, true)
  assert.equal(w.state, 'exited')
  assert.equal(w.exit.code, 0)
})

test('nex IT: mirror a DSH session into a nex block and steer it from rex', { skip }, async () => {
  class FakeCtx {
    constructor() { this.handlers = new Map() }
    on(name, fn) {
      const arr = this.handlers.get(name) ?? []
      arr.push(fn); this.handlers.set(name, arr)
      return () => this.handlers.set(name, (this.handlers.get(name) ?? []).filter(f => f !== fn))
    }
    emit(name, ...args) { for (const fn of this.handlers.get(name) ?? []) fn(...args) }
  }
  const ctx = new FakeCtx()
  const prompts = []
  const sessions = {
    async prompt(req) { prompts.push(req); return { accepted: true } },
    async cancel() { return { accepted: true } },
    async list() { return { items: [] } },
    async page() { return { records: [] } },
  }
  const dir = mkdtempSync('/tmp/atelier-nexm-')
  const controlPath = join(dir, 'control.sock')
  const mirror = new MirrorManager({
    ctx,
    registry: { preferred: () => backend },
    sessions,
    config: {},
    log: () => {},
    controlPath,
    proxyPath: PROXY,
  })
  const dispose = mirror.attach()
  try {
    await new Promise(r => mirror.server.listening ? r() : mirror.server.once('listening', r))
    const sessionId = `session-nexit${process.pid}`
    const agent = { session: { id: sessionId, header: { cwd: '/tmp' } } }
    ctx.emit('agent/status', { agent, status: 'running' })

    const short = sessionId.replace(/^session-/, '').slice(0, 8)
    const peer = await until(async () => (await backend.list()).find(p => p.name === `dsh-${short}`) ?? null, { timeoutMs: 20_000 })
    await until(() => (mirror.bridges.get(sessionId)?.conns.size ?? 0) > 0)
    await until(async () => (await backend.read(peer.ref)).text.includes('Enter sends'), { timeoutMs: 10_000 })

    await backend.send(peer.ref, 'hello from nex')
    await until(() => prompts.find(p => p.content?.[0]?.text === 'hello from nex'), { timeoutMs: 15_000 })
    assert.equal(prompts.at(-1).mode, 'steer')
    assert.equal(prompts.at(-1).sessionId, sessionId)

    await backend.close(peer.ref)
  } finally {
    dispose()
    rmSync(dir, { recursive: true, force: true })
  }
})
