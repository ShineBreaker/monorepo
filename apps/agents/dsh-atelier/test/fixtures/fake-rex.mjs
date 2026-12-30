#!/usr/bin/env node
// Stand-in for `rex` (nexd): answers the CLI shapes NexBackend calls.

import { appendFileSync } from 'node:fs'

const args = process.argv.slice(2)
if (process.env.FAKE_REX_LOG) {
  appendFileSync(process.env.FAKE_REX_LOG, `${JSON.stringify(args)}\n`)
}
const out = s => process.stdout.write(`${s}\n`)
const die = (s, code = 1) => { process.stderr.write(`${s}\n`); process.exit(code) }
const flag = name => args.includes(name)
const valueOf = name => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined }
const valuesOf = name => args.reduce((acc, a, i) => (a === name ? [...acc, args[i + 1]] : acc), [])
const dd = args.indexOf('--')
const words = dd >= 0 ? args.slice(dd + 1) : []

const command = args[0]

if (command === 'whoami') {
  out(JSON.stringify({ endpoint: 'unix:///tmp/fake.sock', version: 'nex 0.4.0', pid: 1, sessions: 1 }))
  process.exit(0)
}

if (command === 'block' && args[1] === 'ls') {
  out(JSON.stringify({
    blocks: [
      {
        session_id: 'session:one', session: 'main', window: 1, window_id: 'w1',
        block_id: 'block:00000000-0000-4000-8000-000000000001', label: 'shell',
        program: 'bash', pid: 100, title: 'bash', cwd: '/tmp', me: false,
      },
    ],
  }))
  process.exit(0)
}

if (command === 'run') {
  if (!words.length) die('rex run: give the command after --', 2)
  out(JSON.stringify({ block_ids: ['block:00000000-0000-4000-8000-000000000002'], layout: {} }))
  process.exit(0)
}

if (command === 'send') {
  if (!words.length) die('rex send: nothing to send', 2)
  process.exit(0)
}

if (command === 'capture') {
  const block = valueOf('-b')
  if (!block) die('rex capture: need a block', 2)
  out(`captured ${block} ${flag('--trim') ? 'trim' : 'full'}`)
  process.exit(0)
}

if (command === 'send-key') {
  process.exit(0)
}

if (command === 'wait') {
  const target = args[args.length - 1]
  if (process.env.FAKE_REX_WAIT === 'timeout') die('timed out', 1)
  out(JSON.stringify({ block_id: target, exit_code: 0 }))
  process.exit(0)
}

die(`fake rex: unknown command ${command}`)
