#!/usr/bin/env node
// Stand-in for `hc connect`: a line JSON-RPC 2.0 server on stdin/stdout, with
// just enough of herdr-core's terminal.* methods for unit tests.

import readline from 'node:readline'

const terminals = new Map()
let seq = 0

const reply = (id, result) => process.stdout.write(`${JSON.stringify({ jsonrpc: '2.0', id, result })}\n`)
const fail = (id, message, kind = 'error', hint = '') =>
  process.stdout.write(`${JSON.stringify({ jsonrpc: '2.0', id, error: { code: -32000, message, data: { kind, hint } } })}\n`)

function record(address, params) {
  const t = {
    address,
    argv: params.argv ?? [],
    cols: 200,
    created_ms: Date.now(),
    cwd: params.cwd ?? process.cwd(),
    exit_code: null,
    finished_ms: null,
    keep: Boolean(params.keep),
    labels: params.labels ?? {},
    name: params.name ?? null,
    notify: true,
    parent: null,
    pid: 12345,
    reason: null,
    reported: false,
    rows: 40,
    signal: null,
    state: 'live',
    status: null,
    status_ms: null,
    template: null,
    title: '',
    turn: 0,
  }
  terminals.set(address, t)
  return t
}

function find(id) {
  const t = terminals.get(id)
  if (!t) return null
  return t
}

function handle(req) {
  const { id, method, params = {} } = req
  switch (method) {
    case 'hello':
      return reply(id, {
        generation: 1,
        version: '0.1.23',
        core: { id: 'fake-core', name: 'fake' },
        features: [],
        methods: [
          'hello', 'terminal.run', 'terminal.list', 'terminal.get', 'terminal.read', 'terminal.send',
          'terminal.wait', 'terminal.keys', 'terminal.interrupt', 'terminal.kill', 'terminal.rm',
          'terminal.label', 'templates.list',
        ],
      })
    case 'terminal.run': {
      const address = `t${++seq}`
      const t = record(address, params)
      return reply(id, t)
    }
    case 'terminal.list': {
      const all = [...terminals.values()].filter(t => params.all === true || t.state === 'live')
      return reply(id, { terminals: all, hidden_finished: 0, machines: [] })
    }
    case 'terminal.get': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      return reply(id, t)
    }
    case 'terminal.read': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      return reply(id, { text: `screen of ${t.address}: ${(t._lastInput ?? '').slice(0, 80)}`, complete: true, how: 'screen' })
    }
    case 'terminal.send': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      if (/make-blocked/.test(params.text ?? '') && !params.force) {
        return fail(id, 't9 is blocked on a person', 'blocked', 'ask the user first')
      }
      t._lastInput = params.text
      t.turn += 1
      t.reported = true
      t.status = { state: 'done' }
      const res = { started: true, status: 'done', turn: t.turn }
      if (params.wait) {
        res.wait = { terminal: t.address, ended: true, reason: 'status', status: 'done', turn: t.turn, children: [] }
      }
      return reply(id, res)
    }
    case 'terminal.wait': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      if (params.output) {
        return reply(id, { terminal: t.address, ended: true, reason: 'output', status: null, turn: t.turn, children: [] })
      }
      if (params.timeout === 1) {
        return reply(id, { terminal: t.address, ended: false, reason: 'timeout', status: 'working', turn: t.turn, children: [] })
      }
      return reply(id, { terminal: t.address, ended: true, reason: 'status', status: 'done', turn: t.turn, children: [] })
    }
    case 'terminal.keys':
      return reply(id, { status: 'idle', turn: 0 })
    case 'terminal.interrupt':
      return reply(id, { key: 'escape', outcome: 'sent' })
    case 'terminal.kill': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      t.state = 'finished'
      t.finished_ms = Date.now()
      t.exit_code = 0
      t.reason = 'killed'
      return reply(id, t)
    }
    case 'terminal.rm': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      terminals.delete(params.terminal)
      return reply(id, { removed: params.terminal })
    }
    case 'terminal.label': {
      const t = find(params.terminal)
      if (!t) return fail(id, `no terminal ${params.terminal}`, 'not_found')
      t.labels = { ...t.labels, ...(params.labels ?? {}) }
      return reply(id, t)
    }
    case 'templates.list':
      return reply(id, { templates: [{ name: 'pi', description: 'pi agent' }] })
    default:
      return fail(id, `unknown method ${method}`, 'invalid_params')
  }
}

const rl = readline.createInterface({ input: process.stdin })
rl.on('line', line => {
  if (!line.trim()) return
  let req
  try { req = JSON.parse(line) } catch { return }
  try { handle(req) } catch (error) {
    fail(req.id, String(error?.message ?? error))
  }
})
// Stay alive until stdin closes.
rl.on('close', () => process.exit(0))
