// Real herdr-core integration tests, isolated from the user's core:
// a private HC_SESSION and scratch XDG directories, and the pi coding agent
// with the cheap-first model for the agent-level tests.
//
// Opt in with ATELIER_IT=1 (just test-herdr).

import { test, after } from 'node:test'
import assert from 'node:assert/strict'
import net from 'node:net'
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { HerdrBackend, resolveHcPath } from '../src/backends/herdr.js'
import { BackendRegistry } from '../src/registry.js'
import { AtelierSubagentProvider } from '../src/subagent.js'
import { MirrorManager } from '../src/reverse/mirror.js'
import { fileURLToPath } from 'node:url'

const IT = process.env.ATELIER_IT === '1'
const HC = resolveHcPath(undefined, process.env)
const PI = ['pi', '--model', 'magpie/group/cheap-first']
const PROXY = fileURLToPath(new URL('../src/reverse/proxy.js', import.meta.url))

// Keep the runtime dir short: the herdr-core socket path must fit 107 bytes.
const root = mkdtempSync('/tmp/ai-')
for (const dir of ['state', 'config', 'cache']) mkdirSync(join(root, dir), { recursive: true })
const env = {
  ...process.env,
  HC_SESSION: 'it',
  XDG_STATE_HOME: join(root, 'state'),
  XDG_RUNTIME_DIR: root,
  XDG_CONFIG_HOME: join(root, 'config'),
  XDG_CACHE_HOME: join(root, 'cache'),
}
const backend = new HerdrBackend({ hcPath: HC, env: { ...env } })

const sleep = ms => new Promise(r => setTimeout(r, ms))
async function until(fn, { timeoutMs = 30_000, everyMs = 250 } = {}) {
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
  try { await backend.client.call('server.stop', {}, { timeoutMs: 5000 }) } catch {}
  backend.dispose()
  await sleep(300)
  try { rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }) } catch {}
})

test('herdr IT: start bash, read, send, wait, kill', { skip: !IT }, async () => {
  assert.ok(HC, 'hc must be on PATH for integration tests')
  const ref = await backend.start({ command: ['bash', '-lc', 'echo ATELIER-READY; sleep 0.2'], name: 'it-bash' })
  const w = await backend.wait(ref, { timeoutSec: 20 })
  assert.equal(w.ended, true)
  const read = await backend.read(ref)
  assert.match(read.text, /ATELIER-READY/)
  await backend.close(ref)

  const shell = await backend.start({ command: ['bash', '--norc', '--noprofile'], name: 'it-shell' })
  await sleep(800)
  const sent = await backend.send(shell, 'echo ATELIER-SENT')
  assert.ok(sent.turn >= 0)
  await until(async () => (await backend.read(shell)).text.includes('ATELIER-SENT'), { timeoutMs: 15_000 })
  const closed = await backend.close(shell)
  assert.equal(closed.closed, true)
})

test('herdr IT: pi (cheap-first) as a peer, status and reply readable', { skip: !IT }, async () => {
  const ref = await backend.start({
    command: [...PI, 'Reply with exactly: ATELIER-PI-OK'],
    name: 'it-pi',
  })
  await until(async () => {
    const info = await backend.get(ref)
    return info?.reported && info.state === 'done' && (info.turn ?? 0) >= 1 ? info : null
  }, { timeoutMs: 120_000 })
  const read = await backend.read(ref)
  assert.match(read.text, /ATELIER-PI-OK/)
  const info = await backend.get(ref)
  assert.equal(info.state, 'done')
  await backend.close(ref)
})

test('herdr IT: subagent_atelier provider with pi cheap-first returns its answer', { skip: !IT }, async () => {
  const registry = new BackendRegistry()
  registry.register(backend)
  const provider = new AtelierSubagentProvider({
    registry,
    // The settings-page path: agent + model (builds `pi --model magpie/group/cheap-first`).
    config: { subagent: { agent: 'pi', model: 'magpie/group/cheap-first', timeoutSec: 180, readyTimeoutSec: 30 } },
  })
  const ac = new AbortController()
  const run = await provider.start({
    prompt: [{ type: 'text', text: 'Reply with exactly: ATELIER-SUB-OK' }],
    cwd: root,
    signal: ac.signal,
  })
  const result = await run.result
  assert.equal(result.stopReason, 'completed')
  const text = result.output.map(b => b.text ?? '').join('')
  assert.match(text, /ATELIER-SUB-OK/)
  await run.dispose()
})

test('herdr IT: mirror a DSH session into a real hc terminal and talk both ways', { skip: !IT }, async () => {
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
  const mirror = new MirrorManager({
    ctx,
    registry: { preferred: () => backend },
    sessions,
    config: {},
    log: () => {},
    controlPath: join(root, 'mirror.sock'),
    proxyPath: PROXY,
    env,
  })
  const dispose = mirror.attach()
  await new Promise(r => mirror.server.listening ? r() : mirror.server.once('listening', r))

  const sessionId = 'session-mirror01-abcd'
  const agent = { session: { id: sessionId, header: { cwd: root } } }
  ctx.emit('agent/status', { agent, status: 'running' })

  const peer = await until(async () => {
    const peers = await backend.list()
    return peers.find(p => p.labels?.['atelier.session'] === sessionId) ?? null
  }, { timeoutMs: 30_000 })
  assert.equal(peer.name, 'dsh-mirror01')

  // The proxy's OSC 7501 status reaches herdr.
  await until(async () => (await backend.get(peer.ref))?.state === 'working', { timeoutMs: 15_000 })

  // Text sent into the terminal arrives as a steer prompt in the DSH session.
  await backend.send(peer.ref, 'hello from hc')
  await until(async () => prompts.find(p => p.content?.[0]?.text === 'hello from hc'), { timeoutMs: 20_000 })
  assert.equal(prompts.at(-1).mode, 'steer')
  assert.equal(prompts.at(-1).sessionId, sessionId)

  // The terminal shows the mirror banner.
  const read = await backend.read(peer.ref)
  assert.match(read.text, /dsh mirror01/)

  await backend.close(peer.ref)
  dispose()
  try { await backend.client.call('server.stop', {}, { timeoutMs: 5000 }) } catch {}
})
