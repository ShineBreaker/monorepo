import { test } from 'node:test'
import assert from 'node:assert/strict'
import { Renderer, inputParser, osc, crlf } from '../src/render.js'
import { oscStatus, stateForStatus, supervisorTerminal } from '../src/reverse/osc.js'

test('Renderer renders durable session events', () => {
  const r = new Renderer()
  assert.match(r.event({ type: 'user/message', data: { source: { kind: 'user' }, content: [{ type: 'text', text: 'hi' }] } }), /❯.*hi/)
  assert.match(r.event({ type: 'tool/call', data: { name: 'bash', arguments: { command: 'ls' } } }), /bash.*ls/)
  const result = r.event({ type: 'tool/result', data: { message: { content: [{ type: 'text', text: 'ok' }] } } })
  assert.match(result, /ok/)
  const end = r.event({ type: 'turn/end', data: { turn: 1, reason: { kind: 'completed' } } })
  assert.match(end, /done/)
  assert.equal(r.event({ type: 'unknown/thing' }), '')
})

test('Renderer streams text deltas once', () => {
  const r = new Renderer()
  assert.equal(r.stream({ type: 'start', turn: 1, step: 1 }), '')
  const a = r.stream({ type: 'chunk', chunk: { type: 'text-delta', text: 'Hel' } })
  assert.match(a, /Hel/)
  const b = r.stream({ type: 'chunk', chunk: { type: 'text-delta', text: 'lo' } })
  assert.equal(b, 'lo')
  assert.equal(r.stream({ type: 'end' }), '\r\n')
  // The durable assistant/message after a streamed step is not repeated.
  assert.equal(r.event({ type: 'assistant/message', data: { turn: 1, step: 1, message: { content: [{ type: 'text', text: 'Hello' }] } } }), '')
})

test('inputParser: Enter submits, Ctrl+C cancels, bracketed paste is unwrapped', () => {
  const events = []
  const feed = inputParser({ submit: t => events.push(['submit', t]), cancel: () => events.push(['cancel']), echo: () => {} })
  feed('ls -l')
  feed('\r')
  feed('\x03')
  feed('\x1b[200~pasted\ntext\x1b[201~\r')
  assert.deepEqual(events, [['submit', 'ls -l'], ['cancel'], ['submit', 'pasted\ntext']])
})

test('osc 7501 encoding: state/app/title/msg base64 + limits', () => {
  const s = osc({ state: 'blocked', kind: 'permission', msg: 'allow?' }, 'my title')
  assert.match(s, /^\x1b\]7501;state=blocked:app=dsh/)
  assert.match(s, /kind=permission/)
  assert.match(s, /title=bXkgdGl0bGU=/)
  const long = osc({ state: 'working', msg: 'x'.repeat(5000) })
  const msg = /msg=([A-Za-z0-9+/=]+)/.exec(long)?.[1] ?? ''
  assert.ok(Buffer.from(msg, 'base64').length <= 600)
  assert.equal(crlf('a\nb'), 'a\r\nb')
})

test('stateForStatus maps DSH facts to OSC 7501 words', () => {
  assert.deepEqual(stateForStatus('running', null), { state: 'working' })
  assert.deepEqual(stateForStatus('idle', { kind: 'completed' }), { state: 'done' })
  assert.deepEqual(stateForStatus('idle', { kind: 'aborted' }), { state: 'idle' })
  assert.equal(stateForStatus('idle', { kind: 'error', error: { message: 'boom' } }).state, 'error')
  assert.equal(stateForStatus('idle', { kind: 'error', error: { message: 'boom' } }).msg, 'boom')
  assert.deepEqual(stateForStatus('idle', null), { state: 'idle' })
})

test('oscStatus adds a child id and supervisor detection reads env', () => {
  assert.match(oscStatus({ state: 'working', id: 'abc' }), /id=abc/)
  assert.equal(supervisorTerminal({ HC_TERMINAL_ID: 't1' }), 'herdr')
  assert.equal(supervisorTerminal({ REX_BLOCK: '7', NEX: '1' }), 'nex')
  assert.equal(supervisorTerminal({}), null)
})
