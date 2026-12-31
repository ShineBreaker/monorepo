// Layer 2 of the reverse direction: mirror each DSH session into a backend
// terminal (herdr terminal or nex block) running `proxy.js`.
//
// The terminal shows the conversation as text and reports OSC 7501 status;
// text typed in that terminal comes back here as a steer prompt (or cancel),
// so an agent in another terminal can talk to the DSH session and read its
// answers with the backend's own tools (hc read / rex capture).
//
// Adapted in structure from dsh-herdr-bridge (MIT, Hariketsu): control socket,
// per-session bridge, OSC 7501 mapping, input parser.

import net from 'node:net'
import { basename } from 'node:path'
import { randomUUID } from 'node:crypto'
import { mkdirSync, rmSync } from 'node:fs'
import { dirname } from 'node:path'
import { Renderer, inputParser, crlf, osc, oneLine, style, windowTitle } from '../render.js'
import { shortId } from '../refs.js'

const PROTOCOL = 1
const HISTORY_MESSAGES = 20
const REQUEST_PREFIX = 'atelier-'

function lines(socket, onMessage) {
  let buffer = ''
  socket.setEncoding('utf8')
  socket.on('data', chunk => {
    buffer += chunk
    let end
    while ((end = buffer.indexOf('\n')) >= 0) {
      const line = buffer.slice(0, end)
      buffer = buffer.slice(end + 1)
      if (!line) continue
      let message
      try { message = JSON.parse(line) } catch { continue }
      onMessage(message)
    }
  })
}

const send = (socket, message) => {
  if (!socket.destroyed) socket.write(`${JSON.stringify(message)}\n`)
}

const isSubagent = agent => agent?.session?.header?.origin === 'subagent'

export class MirrorManager {
  /**
   * @param {{ctx: any, registry: any, sessions?: any, config?: any, log?: Function,
   *          controlPath: string, proxyPath: string, env?: NodeJS.ProcessEnv, graceSeconds?: number}} opts
   */
  constructor({ ctx, registry, sessions, config = {}, log = () => {}, controlPath, proxyPath, env = process.env, graceSeconds = 30 }) {
    this.ctx = ctx
    this.registry = registry
    this.sessions = sessions
    this.config = config
    this.log = log
    this.controlPath = controlPath
    this.proxyPath = proxyPath
    this.env = env
    this.graceSeconds = graceSeconds
    this.bridges = new Map()
    this.server = null
    this.disposers = []
    this.disposed = false
  }

  /** Start the control socket server and listen to DSH events. */
  attach() {
    try {
      mkdirSync(dirname(this.controlPath), { recursive: true })
      if (process.platform !== 'win32') rmSync(this.controlPath, { force: true })
    } catch {}
    this.server = net.createServer(socket => this.serve(socket))
    this.server.on('error', error => this.log(`mirror control socket: ${error.message}`))
    this.server.listen(this.controlPath)

    this.disposers.push(this.ctx.on('agent/status', payload => this.onStatus(payload)))
    this.disposers.push(this.ctx.on('session/event', (session, event) => this.onEvent(session, event)))
    this.disposers.push(this.ctx.on('agent/assistant-stream', payload => this.onStream(payload)))
    this.disposers.push(this.ctx.on('agent/disposed', payload => this.onDisposed(payload)))
    // Observe pending approvals and questions (without answering them) so the
    // mirrored terminal reports `blocked` until the user resolves them in DSH.
    this.disposers.push(this.ctx.on('approval/request', (req, next) =>
      this.observeAsk('permission', req, next, r => `${r?.toolName ?? 'tool'}${r?.reason ? `: ${r.reason}` : ''}`), { prepend: true }))
    this.disposers.push(this.ctx.on('user-questions/request', (req, next) =>
      this.observeAsk('question', req, next, r => (r?.questions ?? []).map(q => q?.question ?? q?.header ?? '').join(' / ') || 'question'), { prepend: true }))

    // After a reload, mirror sessions that are already running. `agents` is not
    // part of this manager's injected services, so read it through the root
    // context (a scoped ctx throws on undeclared services).
    const timer = setTimeout(() => {
      try {
        const agents = this.ctx.get?.('agents')
        for (const agent of agents?.list?.() ?? []) {
          if (agent?.status === 'running' && !isSubagent(agent)) this.bridgeFor(agent.session.id, agent.session.header?.cwd).launch()
        }
      } catch (error) { this.log(`mirror re-scan: ${error.message}`) }
    }, 3000)
    this.disposers.push(() => clearTimeout(timer))
    return () => this.dispose()
  }

  bridgeFor(sessionId, cwd) {
    let bridge = this.bridges.get(sessionId)
    if (!bridge) {
      bridge = new MirrorBridge(this, sessionId, cwd)
      this.bridges.set(sessionId, bridge)
    }
    return bridge
  }

  onStatus({ agent, status } = {}) {
    if (isSubagent(agent)) return
    const session = agent?.session
    if (!session?.id) return
    const bridge = this.bridgeFor(session.id, session.header?.cwd)
    if (status === 'running') {
      bridge.lastEnd = null
      bridge.launch()
      bridge.set('working')
      return
    }
    const end = bridge.lastEnd
    if (!end || end.kind === 'completed' || end.kind === 'max-tokens') bridge.set(end ? 'done' : 'idle')
    else if (end.kind === 'aborted' || end.kind === 'interrupted') bridge.set('idle')
    else bridge.set('error', { msg: oneLine(end.error?.message ?? end.kind, 500) })
  }

  onEvent(session, event) {
    if (session?.header?.origin === 'subagent') return
    const bridge = this.bridges.get(session?.id)
    if (!bridge) return
    if (event.type === 'turn/end') bridge.lastEnd = event.data?.reason ?? { kind: 'completed' }
    else if (event.type === 'session/title') bridge.retitle(event.data?.title)
    bridge.out(bridge.renderer.event(event))
  }

  onStream({ agent, frame } = {}) {
    if (isSubagent(agent)) return
    const bridge = this.bridges.get(agent?.session?.id)
    if (bridge) bridge.out(bridge.renderer.stream(frame))
  }

  onDisposed({ agent } = {}) {
    if (isSubagent(agent)) return
    this.bridges.get(agent?.session?.id)?.dispose('the DSH session closed')
  }

  /** Pass a pending ask through the waterfall untouched, but mark the mirror blocked meanwhile. */
  async observeAsk(kind, req, next, describe) {
    const sessionId = req?.agent?.session?.id
    const bridge = sessionId ? this.bridges.get(sessionId) : null
    if (!bridge) return next()
    bridge.set('blocked', { kind, msg: oneLine(describe(req), 500) })
    try {
      return await next()
    } finally {
      if (bridge.status.state === 'blocked') bridge.set('working')
    }
  }

  /** A proxy connected: its hello binds the socket to a bridge. */
  serve(socket) {
    let greeted = false
    socket.on('error', () => {})
    lines(socket, message => {
      if (greeted) return
      if (message?.t !== 'hello') return
      greeted = true
      try {
        if (message.v !== PROTOCOL) throw new Error(`proxy speaks protocol ${message.v}; this plugin speaks ${PROTOCOL}`)
        const bridge = this.bridges.get(message.session) ?? this.bridgeFor(message.session)
        bridge.attach(socket, message)
      } catch (error) {
        this.log(`mirror hello: ${error.message}`)
        send(socket, { t: 'bye', reason: error.message })
        socket.end()
      }
    })
  }

  dispose() {
    this.disposed = true
    for (const off of this.disposers.splice(0)) { try { off?.() } catch {} }
    for (const bridge of [...this.bridges.values()]) bridge.dispose('the plugin was unloaded')
    this.bridges.clear()
    try { this.server?.close() } catch {}
    try { if (process.platform !== 'win32') rmSync(this.controlPath, { force: true }) } catch {}
  }
}

class MirrorBridge {
  constructor(manager, sessionId, cwd) {
    this.manager = manager
    this.sessionId = sessionId
    this.cwd = cwd
    this.title = basename(cwd || '') || 'dsh'
    this.terminalRef = null // {backend, id} once started
    this.status = { state: 'idle' }
    this.lastEnd = null
    this.conns = new Map() // socket → { queue }
    this.renderer = new Renderer()
    this.launching = false
  }

  get short() {
    return shortId(this.sessionId)
  }

  get mirrored() {
    return this.conns.size > 0 || this.launching
  }

  out(s) {
    if (!s) return
    for (const [socket, conn] of this.conns) {
      if (conn.queue) conn.queue.push(s)
      else send(socket, { t: 'out', d: s })
    }
  }

  set(state, extra = {}) {
    this.status = { state, ...extra }
    this.out(osc(this.status, this.title))
  }

  retitle(title) {
    const clean = oneLine(title, 80)
    if (!clean || clean === this.title) return
    this.title = clean
    this.out(osc(this.status, this.title) + windowTitle(this.title))
  }

  async loadTitle() {
    try {
      const list = await this.manager.sessions?.list?.({}, new AbortController().signal)
      const item = list?.items?.find(i => i.sessionId === this.sessionId)
      if (item?.projections?.values?.title) this.retitle(item.projections.values.title)
    } catch {}
  }

  async history(socket, auto) {
    try {
      const page = await this.manager.sessions?.page?.(
        { address: { kind: 'session', sessionId: this.sessionId }, maxMessages: HISTORY_MESSAGES },
        new AbortController().signal,
      )
      const replay = new Renderer()
      replay.cols = this.renderer.cols
      const text = (page?.records ?? []).map(record => replay.event(record?.event ?? record)).join('')
      if (text) send(socket, { t: 'out', d: auto ? text : text + crlf(`${style.dim('─── earlier conversation above ───')}\n`) })
    } catch (error) {
      this.manager.log(`mirror history: ${error.message}`)
    }
  }

  attach(socket, hello) {
    this.manager.log(`mirror attach ${this.sessionId} (${this.short})`)
    const conn = { queue: [] }
    this.conns.set(socket, conn)
    if (!this.cwd && hello.cwd) this.cwd = hello.cwd
    socket.on('close', () => this.conns.delete(socket))
    send(socket, { t: 'welcome', v: PROTOCOL, session: this.sessionId, grace: this.manager.graceSeconds })
    send(socket, {
      t: 'out',
      d: osc(this.status, this.title) + windowTitle(this.title) +
        crlf(`${style.bold(this.title)} ${style.dim(`· dsh ${this.short} · ${this.cwd ?? ''}`)}\n${style.dim('Enter sends · Esc cancels')}\n`),
    })
    const feed = inputParser({
      submit: text => this.submit(text),
      cancel: () => this.cancel(),
      echo: s => send(socket, { t: 'out', d: s }),
    })
    lines(socket, message => {
      if (message.t === 'in' && typeof message.d === 'string') feed(message.d)
    })
    if (hello.resumed) {
      // already past history
    } else {
      this.history(socket, true).catch(() => {})
    }
    const inFlight = this.renderer.inFlight()
    if (inFlight) send(socket, { t: 'out', d: inFlight })
    for (const s of conn.queue) send(socket, { t: 'out', d: s })
    conn.queue = null
  }

  async submit(text) {
    const controller = this.manager.sessions
    if (!controller?.prompt) {
      this.out(crlf('[atelier] this DSH host cannot take prompts\n'))
      return
    }
    try {
      await controller.prompt({
        requestId: REQUEST_PREFIX + randomUUID(),
        sessionId: this.sessionId,
        mode: 'steer',
        content: [{ type: 'text', text }],
      }, new AbortController().signal)
    } catch (error) {
      this.manager.log(`mirror prompt: ${error.message}`)
      this.out(crlf(`${style.red(`[atelier] prompt failed: ${error.message}`)}\n`))
    }
  }

  async cancel() {
    try {
      await this.manager.sessions?.cancel?.({ sessionId: this.sessionId })
    } catch (error) {
      this.manager.log(`mirror cancel: ${error.message}`)
    }
  }

  /** Open the backend terminal that runs the proxy. */
  async launch() {
    if (this.mirrored || this.terminalRef) return
    this.launching = true
    try {
      const adapter = this.manager.registry.preferred(this.manager.config.mirror?.backend)
      // Only the extras: backends merge this on top of their own environment,
      // and nex passes each entry as one `--env` argument.
      const env = { ATELIER_CONTROL: this.manager.controlPath, ATELIER_GRACE: String(this.manager.graceSeconds), ATELIER_SESSION: this.sessionId }
      const command = [process.execPath, this.manager.proxyPath, '--session', this.sessionId]
      if (process.versions.electron) env.ELECTRON_RUN_AS_NODE = '1'
      const labels = { 'atelier.session': this.sessionId, 'atelier.title': this.title }
      const ref = await adapter.start({
        backend: adapter.id,
        command,
        cwd: this.cwd || process.cwd(),
        name: `dsh-${this.short}`,
        labels,
        env,
      })
      this.terminalRef = ref
      this.status.state = this.status.state === 'idle' ? 'working' : this.status.state
      this.out(osc(this.status, this.title))
    } catch (error) {
      this.manager.log(`mirror launch: ${error.message}`)
    } finally {
      this.launching = false
    }
  }

  dispose(reason) {
    for (const socket of this.conns.keys()) {
      send(socket, { t: 'bye', reason })
      socket.end()
      this.conns.delete(socket)
    }
    this.manager.bridges.delete(this.sessionId)
    this.terminalRef = null
  }
}
