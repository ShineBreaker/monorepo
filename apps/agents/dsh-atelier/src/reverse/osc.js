// Layer 1 of the reverse direction: report the DSH host's own state to the
// terminal it runs in, with OSC 7501 (the Program Status Protocol shared by
// herdr-core and nex). Optional and off by default: turn it on with
// `expose: 'osc'` when `dsh web` runs inside a herdr terminal or a nex block.
//
// Never throws into the host: every write and listener is wrapped.

import { writeSync, openSync, closeSync } from 'node:fs'

const b64 = s => Buffer.from(String(s), 'utf8').toString('base64')
const clip = (s, n) => {
  let out = String(s ?? '')
  if (Buffer.byteLength(out, 'utf8') > n) {
    while (Buffer.byteLength(out, 'utf8') > n) out = out.slice(0, -1)
  }
  return out
}

/** One OSC 7501 record. `id` makes it a child record of the root. */
export function oscStatus({ state, kind, title, msg, id, app = 'dsh' }) {
  const parts = [`state=${state}`, `app=${app}`]
  if (id) parts.push(`id=${id}`)
  if (kind) parts.push(`kind=${kind}`)
  if (title) parts.push(`title=${b64(clip(title, 180))}`)
  if (msg) parts.push(`msg=${b64(clip(msg, 600))}`)
  return `\x1b]7501;${parts.join(':')}\x1b\\`
}

/** The terminal title (OSC 2). */
export const oscTitle = title => `\x1b]2;${String(title ?? '').replace(/[\x00-\x1f\x7f]/g, '')}\x1b\\`

/**
 * The DSH facts → the shared state word. Mirrors dsh-herdr-bridge's table:
 * running → working; completed/max-tokens → done; aborted → idle; error → error.
 */
export function stateForStatus(status, lastEnd) {
  if (status === 'running') return { state: 'working' }
  if (lastEnd) {
    if (lastEnd.kind === 'completed' || lastEnd.kind === 'max-tokens') return { state: 'done' }
    if (lastEnd.kind === 'aborted' || lastEnd.kind === 'interrupted') return { state: 'idle' }
    return { state: 'error', msg: String(lastEnd.error?.message ?? lastEnd.kind ?? 'error') }
  }
  return { state: 'idle' }
}

/** Is this process inside a herdr terminal or a nex block? */
export function supervisorTerminal(env = process.env) {
  if (env.HC_TERMINAL_ID) return 'herdr'
  if (env.REX_BLOCK && env.NEX === '1') return 'nex'
  return null
}

/** Where to write: stdout when it is a terminal, else /dev/tty. Null when neither exists. */
export function defaultSink(stdout = process.stdout) {
  if (stdout?.isTTY) return data => stdout.write(data)
  if (process.platform !== 'win32') {
    try {
      const fd = openSync('/dev/tty', 'w')
      return data => writeSync(fd, data)
    } catch {}
  }
  return null
}

/**
 * Wire the OSC reporter to DSH events. Returns a disposer.
 * @param {{ctx: any, log?: Function, sink?: Function | null, expose: boolean, env?: NodeJS.ProcessEnv}} opts
 */
export function createOscReporter({ ctx, log = () => {}, sink, expose, env = process.env }) {
  if (!expose) return () => {}
  const write = sink === undefined ? defaultSink() : sink
  if (!write) {
    log('osc reporter: no terminal to write to; off')
    return () => {}
  }
  const sessions = new Map() // sessionId → { id, key, status, lastEnd, title }
  let disposed = false
  const safeWrite = data => {
    try { write(data) } catch (error) { log(`osc write failed: ${error.message}`) }
  }
  const keyOf = id => String(id ?? '').replace(/^session-/, '').slice(0, 12)

  const entryFor = (sessionId, key) => {
    let entry = sessions.get(sessionId)
    if (!entry) {
      entry = { id: sessionId, key: key ?? keyOf(sessionId), status: 'idle', lastEnd: null, title: '' }
      sessions.set(sessionId, entry)
    }
    return entry
  }

  const report = () => {
    if (disposed) return
    try {
      const entries = [...sessions.values()]
      if (!entries.length) return
      // The most recently changed working session is the root record; the
      // rest follow as child records with `id=`.
      const root = entries.find(e => e.status === 'running') ?? entries[entries.length - 1]
      const rootState = stateForStatus(root.status, root.lastEnd)
      let out = oscStatus({ ...rootState, title: root.title || undefined })
      for (const e of entries) {
        if (e === root) continue
        const st = stateForStatus(e.status, e.lastEnd)
        out += oscStatus({ ...st, id: e.key, title: e.title || undefined })
      }
      safeWrite(out)
    } catch (error) {
      log(`osc report failed: ${error.message}`)
    }
  }

  const offStatus = ctx.on('agent/status', payload => {
    try {
      const agent = payload?.agent
      const sessionId = agent?.session?.id
      if (!sessionId) return
      const entry = entryFor(sessionId)
      entry.status = payload.status === 'running' ? 'running' : 'idle'
      if (payload.status === 'running') entry.lastEnd = null
      report()
    } catch (error) { log(`osc status listener: ${error.message}`) }
  })
  const offEvent = ctx.on('session/event', (session, event) => {
    try {
      const sessionId = session?.id
      if (!sessionId) return
      const entry = sessions.get(sessionId)
      if (event?.type === 'turn/end') {
        const target = entry ?? entryFor(sessionId)
        target.lastEnd = event.data?.reason ?? { kind: 'completed' }
        report()
      } else if (event?.type === 'session/title') {
        const target = entry ?? entryFor(sessionId)
        target.title = event.data?.title ?? ''
        report()
      }
    } catch (error) { log(`osc event listener: ${error.message}`) }
  })

  return () => {
    disposed = true
    try { offStatus?.() } catch {}
    try { offEvent?.() } catch {}
  }
}
