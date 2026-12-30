import { test } from 'node:test'
import assert from 'node:assert/strict'
import net from 'node:net'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { MirrorManager } from '../src/reverse/mirror.js'

class FakeCtx {
  constructor() { this.handlers = new Map() }
  on(name, fn) {
    const arr = this.handlers.get(name) ?? []
    arr.push(fn)
    this.handlers.set(name, arr)
    return () => {
      const list = this.handlers.get(name) ?? []
      this.handlers.set(name, list.filter(f => f !== fn))
    }
  }
  emit(name, ...args) { for (const fn of this.handlers.get(name) ?? []) fn(...args) }
}

const tick = (ms = 30) => new Promise(r => setTimeout(r, ms))

test('mirror: session runs → backend terminal launched; proxy conn → OSC status; input steers; events render', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'atelier-mirror-'))
  const controlPath = join(dir, 'control.sock')
  const ctx = new FakeCtx()
  const starts = []
  const prompts = []
  let cancels = 0
  const adapter = {
    id: 'herdr',
    async start(spec) { starts.push(spec); return { backend: 'herdr', id: 't9' } },
  }
  const registry = { preferred: () => adapter }
  const sessions = {
    async prompt(req) { prompts.push(req); return { accepted: true } },
    async cancel() { cancels += 1; return { accepted: true } },
    async list() { return { items: [] } },
    async page() { return { records: [] } },
  }
  const mirror = new MirrorManager({ ctx, registry, sessions, config: {}, log: () => {}, controlPath, proxyPath: '/x/proxy.js' })
  const dispose = mirror.attach()
  await new Promise(r => mirror.server.listening ? r() : mirror.server.once('listening', r))

  const agent = { session: { id: 'session-abcdef12-3456', header: { cwd: '/tmp/proj' } } }
  ctx.emit('agent/status', { agent, status: 'running' })
  await tick()
  assert.equal(starts.length, 1)
  assert.equal(starts[0].name, 'dsh-abcdef12')
  assert.deepEqual(starts[0].labels, { 'atelier.session': 'session-abcdef12-3456', 'atelier.title': 'proj' })
  assert.ok(starts[0].command.includes('/x/proxy.js'))
  assert.equal(starts[0].env.ATELIER_CONTROL, controlPath)

  // A proxy connects and says hello.
  const socket = net.createConnection(controlPath)
  const inbox = []
  socket.setEncoding('utf8')
  let buf = ''
  socket.on('data', chunk => {
    buf += chunk
    let nl
    while ((nl = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, nl); buf = buf.slice(nl + 1)
      if (line) inbox.push(JSON.parse(line))
    }
  })
  await new Promise(r => socket.once('connect', r))
  socket.write(`${JSON.stringify({ t: 'hello', v: 1, session: 'session-abcdef12-3456' })}\n`)
  await tick(60)
  assert.equal(inbox[0].t, 'welcome')
  const outs = inbox.filter(m => m.t === 'out').map(m => m.d).join('')
  assert.match(outs, /\x1b\]7501;state=working/)

  // Typed input (Enter) becomes a steer prompt.
  socket.write(`${JSON.stringify({ t: 'in', d: 'hello dsh\r' })}\n`)
  await tick(40)
  assert.equal(prompts.length, 1)
  assert.equal(prompts[0].sessionId, 'session-abcdef12-3456')
  assert.equal(prompts[0].mode, 'steer')
  assert.deepEqual(prompts[0].content, [{ type: 'text', text: 'hello dsh' }])

  // Esc cancels the current turn.
  socket.write(`${JSON.stringify({ t: 'in', d: '\x1b' })}\n`)
  await tick(40)
  assert.equal(cancels, 1)

  // Session events are rendered out to the terminal.
  ctx.emit('session/event', agent.session, { type: 'user/message', data: { source: { kind: 'user' }, content: [{ type: 'text', text: 'from DSH' }] } })
  await tick(30)
  assert.match(inbox.filter(m => m.t === 'out').map(m => m.d).join(''), /from DSH/)

  // done state after the turn
  ctx.emit('session/event', agent.session, { type: 'turn/end', data: { turn: 1, reason: { kind: 'completed' } } })
  ctx.emit('agent/status', { agent, status: 'idle' })
  await tick(20)
  assert.match(inbox.filter(m => m.t === 'out').map(m => m.d).join(''), /state=done/)

  // A pending approval turns the reported state blocked, then back to working.
  const askHandler = ctx.handlers.get('approval/request')?.[0]
  assert.equal(typeof askHandler, 'function')
  let releaseAsk
  const pending = askHandler({ agent, toolName: 'bash', reason: 'run a command' }, () => new Promise(r => { releaseAsk = () => r('allowed-once') }))
  await tick(30)
  const lastOut = () => inbox.filter(m => m.t === 'out').map(m => m.d).join('')
  assert.match(lastOut().slice(-300), /state=blocked/)
  releaseAsk()
  await pending
  await tick(30)
  assert.match(lastOut().slice(-300), /state=working/)

  socket.end()
  dispose()
  rmSync(dir, { recursive: true, force: true })
})
