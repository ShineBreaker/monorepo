import { test } from 'node:test'
import assert from 'node:assert/strict'
import { formatPeerRef, parsePeerRef, shortId } from '../src/refs.js'
import { peerFromHerdr, peerFromNex, waitResultFromHerdr } from '../src/state.js'

test('peer refs round-trip, ids may contain colons', () => {
  assert.deepEqual(parsePeerRef('herdr:t7'), { backend: 'herdr', id: 't7' })
  assert.deepEqual(parsePeerRef('herdr:box/t7'), { backend: 'herdr', id: 'box/t7' })
  assert.deepEqual(parsePeerRef('nex:block:0000-1111'), { backend: 'nex', id: 'block:0000-1111' })
  assert.deepEqual(parsePeerRef('t7'), { backend: null, id: 't7' })
  assert.equal(formatPeerRef({ backend: 'nex', id: 'block:x' }), 'nex:block:x')
  assert.equal(shortId('session-abc12345-rest'), 'abc12345')
})

test('herdr terminal → PeerInfo: live status words, blocked child record, exit', () => {
  const working = peerFromHerdr({
    address: 't7', name: 'review', cwd: '/repo', argv: ['pi'], state: 'live',
    status: { state: 'working', progress: 40 }, reported: true, turn: 2, labels: { a: 'b' },
    created_ms: 1, status_ms: 2, parent: 't3',
  })
  assert.equal(working.ref.backend, 'herdr')
  assert.equal(working.ref.id, 't7')
  assert.equal(working.state, 'working')
  assert.equal(working.progress, 40)
  assert.equal(working.turn, 2)
  assert.deepEqual(working.parent, { backend: 'herdr', id: 't3' })

  const blocked = peerFromHerdr({ address: 't8', state: 'live', status: null, records: { bug: { state: 'blocked', kind: 'permission', msg: 'allow?' } } })
  assert.equal(blocked.state, 'blocked')
  assert.equal(blocked.blockedKind, 'permission')
  assert.equal(blocked.statusText, 'allow?')

  const unknown = peerFromHerdr({ address: 't9', state: 'live', reported: false })
  assert.equal(unknown.state, 'unknown')
  assert.equal(unknown.reported, false)

  const exited = peerFromHerdr({ address: 't1', state: 'finished', exit_code: 3, reason: 'exited' })
  assert.equal(exited.state, 'exited')
  assert.deepEqual(exited.exit, { code: 3, signal: null, reason: 'exited' })
})

test('nex block → PeerInfo', () => {
  const p = peerFromNex({ session_id: 'session:one', block_id: 'block:abc', label: 'shell', program: 'bash', cwd: '/tmp', title: 'bash' })
  assert.equal(p.ref.id, 'block:abc')
  assert.equal(p.name, 'shell')
  assert.equal(p.agent, 'bash')
  assert.equal(p.state, 'unknown')
  assert.deepEqual(p.labels, { 'nex.session': 'session:one' })
})

test('herdr wait result mapping', () => {
  assert.deepEqual(waitResultFromHerdr({ terminal: 't7', ended: false, reason: 'timeout', status: 'working', turn: 1, children: [] }), {
    ended: false, state: 'working', turn: 1, timedOut: true, reason: 'timeout',
  })
  const exited = waitResultFromHerdr({ terminal: 't7', ended: true, reason: 'exit', status: null, exit_code: 2, signal: null, turn: 3, children: [] })
  assert.equal(exited.ended, true)
  assert.equal(exited.reason, 'exit')
  assert.deepEqual(exited.exit, { code: 2, signal: null })
  assert.equal(exited.turn, 3)
})
