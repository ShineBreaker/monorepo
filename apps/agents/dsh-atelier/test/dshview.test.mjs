import { test } from 'node:test'
import assert from 'node:assert/strict'
import { DshTerminalViews } from '../src/dshview.js'

function fakeTerminal() {
  const terminal = {
    written: [],
    closed: 0,
    released: 0,
    info: { control: 'agent', state: 'running' },
    read() { return { text: '$ ' } },
    async write(data) { this.written.push(data) },
    async close() { this.closed++ },
    release() { this.released++ },
  }
  return terminal
}

function setup({ terminal = fakeTerminal(), failOpen = false, hcPath = '/opt/hc' } = {}) {
  const opened = []
  const root = { id: 'root', session: { header: {} } }
  const agents = new Map([[root.id, root]])
  const controller = {
    async openForAgent(agent, request) {
      if (failOpen) throw new Error('terminal/limit-reached')
      opened.push([agent, request])
      return terminal
    },
  }
  const sandboxPolicy = { resolve: ({ session }) => ({ mode: 'workspace-write', session }) }
  const views = new DshTerminalViews({
    controller,
    sandboxPolicy,
    agents: { get: id => agents.get(id) },
    hcPath,
    log: () => {},
  })
  return { views, opened, terminal, root }
}

test('dsh views: open attaches the herdr terminal and close kills the DSH tab', async () => {
  const { views, opened, terminal, root } = setup()
  await views.open(root, { backend: 'herdr', id: 't7' }, { label: 'review' })
  assert.equal(opened.length, 1)
  assert.equal(opened[0][0], root)
  assert.equal(opened[0][1].title, 'herdr:t7 review')
  assert.equal(terminal.written[0], 'exec /opt/hc attach t7\r')
  await views.close({ backend: 'herdr', id: 't7' })
  assert.equal(terminal.closed, 1)
  await views.close({ backend: 'herdr', id: 't7' })
  assert.equal(terminal.closed, 1)
})

test('dsh views: a subagent mirrors into its top-level Session', async () => {
  const { views, opened, root } = setup()
  const child = { id: 'child', session: { header: { origin: 'subagent', parentSession: 'root' } } }
  await views.open(child, { backend: 'herdr', id: 't9' })
  assert.equal(opened[0][0], root)
  assert.equal(opened[0][1].title, 'herdr:t9')
})

test('dsh views: a terminal the person took over is released, not closed', async () => {
  const terminal = fakeTerminal()
  terminal.close = async () => {
    const error = new Error('user took over')
    error.code = 'user-control'
    throw error
  }
  const { views, root } = setup({ terminal })
  await views.open(root, { backend: 'herdr', id: 't3' })
  await views.close({ backend: 'herdr', id: 't3' })
  assert.equal(terminal.released, 1)
})

test('dsh views: open failure is logged and swallowed; hc path is shell-quoted', async () => {
  const failed = setup({ failOpen: true })
  await failed.views.open(failed.root, { backend: 'herdr', id: 't1' })
  assert.equal(failed.opened.length, 0)

  const quoted = setup({ hcPath: '/opt/my hc' })
  await quoted.views.open(quoted.root, { backend: 'herdr', id: 't2' })
  assert.equal(quoted.terminal.written[0], "exec '/opt/my hc' attach t2\r")
})

test('dsh views: close during open still closes the terminal once it arrives', async () => {
  const terminal = fakeTerminal()
  let resolveOpen
  const controller = {
    openForAgent: () => new Promise(resolve => { resolveOpen = () => resolve(terminal) }),
  }
  const root = { id: 'root', session: { header: {} } }
  const views = new DshTerminalViews({
    controller,
    sandboxPolicy: { resolve: () => ({ mode: 'danger-full-access' }) },
    hcPath: '/opt/hc',
    log: () => {},
  })
  const opening = views.open(root, { backend: 'herdr', id: 't8' })
  await views.close({ backend: 'herdr', id: 't8' })
  resolveOpen()
  await opening
  assert.equal(terminal.closed, 1)
  assert.equal(terminal.written.length, 0)
})
