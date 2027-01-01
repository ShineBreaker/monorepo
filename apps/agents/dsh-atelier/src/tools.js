// The eight model-facing `peer_*` tools. They are backend-neutral: a peer is
// `backend:id` and every adapter answers the same verbs.

import { formatPeerRef } from './refs.js'
import { AtelierError, mapBackendError } from './errors.js'

const PEER_HELP =
  'A peer reference: herdr:t7, herdr:box/t7, nex:block:<uuid>, or a bare terminal name/id when it is unique.'

/** Compact, model-friendly view of a PeerInfo (ref object → "backend:id"). */
export function peerForModel(info) {
  const { ref, ...rest } = info
  const out = { peer: formatPeerRef(ref), state: rest.state }
  for (const key of ['name', 'title', 'cwd', 'agent', 'blockedKind', 'statusText', 'progress', 'turn', 'exit', 'parent', 'startedAt', 'updatedAt']) {
    if (rest[key] !== undefined && rest[key] !== null) out[key] = rest[key]
  }
  if (rest.argv?.length) out.argv = rest.argv
  if (rest.labels && Object.keys(rest.labels).length) out.labels = rest.labels
  return out
}

function waitForModel(w) {
  if (!w) return undefined
  const out = { ended: Boolean(w.ended) }
  if (w.state) out.state = w.state
  if (w.turn !== undefined) out.turn = w.turn
  if (w.reason) out.reason = w.reason
  if (w.exit) out.exit = w.exit
  if (w.timedOut) out.timed_out = true
  return out
}

function lineWait(w) {
  if (!w) return ''
  const bits = [`ended=${Boolean(w.ended)}`]
  if (w.state) bits.push(`state=${w.state}`)
  if (w.reason) bits.push(`reason=${w.reason}`)
  if (w.timedOut) bits.push('timed out (still running — a check-in, not a failure)')
  if (w.exit) bits.push(`exit=${w.exit.code ?? w.exit.signal ?? '?'}`)
  return bits.join(' ')
}

function clipped(text, max) {
  const s = String(text ?? '')
  if (!max || s.length <= max) return s
  return `${s.slice(0, max)}\n… [${s.length - max} more characters truncated]`
}

/**
 * @param {{registry: import('./registry.js').BackendRegistry, defineTool: Function, config?: Record<string, any>,
 *          views?: Function|object}} opts  views mirrors started herdr terminals into DSH's sidebar
 */
export function createTools({ registry, defineTool, config = {}, views }) {
  const maxResultBytes = config.maxResultBytes ?? 48 * 1024
  const defaultWaitSec = config.defaultWaitSec ?? 60
  const getViews = () => (typeof views === 'function' ? views() : views)

  const resolvePeer = async (value) => registry.resolve(value)

  return [
    defineTool({
      name: 'peer_list',
      description:
        'List the terminals/agents reachable through the atelier backends (herdr-core, nex). ' +
        'Each peer is a persistent terminal: it outlives this session, can be read, typed into, waited on, and the user can attach to it. ' +
        'Use peer_list to find the peer reference the other peer_* tools take. Short, bounded one-shot commands still belong in bash; ' +
        'peers are for work that must survive, stay watchable or steerable, or run long (builds, test suites, dev servers, other coding agents).',
      parameters: {
        backend: { type: 'string', description: 'Only this backend ("herdr" or "nex"). Omit for all backends.' },
        all: { type: 'boolean', description: 'Include finished/exited peers as well as live ones.' },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => {
          const peers = value?.peers ?? []
          if (!peers.length) return [{ type: 'text', text: 'no peers' }]
          const lines = peers.map(p => {
            const bits = [`${p.peer}`, p.state]
            if (p.agent) bits.push(`agent=${p.agent}`)
            if (p.name) bits.push(`name=${p.name}`)
            if (p.title) bits.push(`title=${JSON.stringify(p.title)}`)
            if (p.cwd) bits.push(`cwd=${p.cwd}`)
            if (p.exit) bits.push(`exit=${p.exit.code ?? p.exit.signal ?? '?'}`)
            return bits.join(' ')
          })
          return [{ type: 'text', text: lines.join('\n') }]
        },
      },
      async execute(args = {}) {
        const peers = await registry.list({ backend: args.backend, all: args.all === true })
        return { peers: peers.map(peerForModel) }
      },
    }),

    defineTool({
      name: 'peer_start',
      description:
        'Start a program in a new persistent terminal on a backend and return its peer reference at once (background). ' +
        'Give command (argv, e.g. ["bash","-lc","just test"]) or line (a shell line), or template + task on herdr. ' +
        'The terminal keeps running after the call returns; use peer_wait to wait for it and peer_read to look at it. ' +
        'This runs outside the DSH sandbox, on the machine where the backend runs, as your user account.',
      parameters: {
        backend: { type: 'string', description: 'Backend to start it on ("herdr" or "nex"). Omit for the default backend.' },
        command: { type: 'array', items: { type: 'string' }, description: 'Program and arguments (argv).' },
        line: { type: 'string', description: 'A shell line instead of an argv.' },
        template: { type: 'string', description: 'herdr template name (e.g. a coding agent role).' },
        task: { type: 'string', description: 'The task text sent with a herdr template.' },
        cwd: { type: 'string', description: 'Working directory.' },
        name: { type: 'string', description: 'Name for the peer, when the backend supports names.' },
        keep: { type: 'boolean', description: 'herdr: keep the terminal recoverable after a crash.' },
        split: { type: 'string', enum: ['right', 'left', 'above', 'below'], description: 'nex: split beside the anchor instead of a new tab.' },
        env: { type: 'object', additionalProperties: true, description: 'Extra environment variables (string values).' },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => [{ type: 'text', text: `started ${value.peer}` }],
      },
      async execute(args = {}, exec) {
        if (!args.command?.length && !args.line && !args.template) {
          throw new AtelierError('PEER_START_ARGS', 'peer_start needs command, line or template')
        }
        const ref = await registry.start({
          backend: args.backend,
          command: args.command,
          line: args.line,
          template: args.template,
          task: args.task,
          cwd: args.cwd,
          name: args.name,
          keep: args.keep,
          split: args.split,
          env: args.env,
          showInApp: true,
          signal: exec?.signal,
        })
        const view = getViews()
        if (view) void Promise.resolve(view.open(exec?.agent, ref, { label: args.name })).catch(() => {})
        return { peer: formatPeerRef(ref) }
      },
    }),

    defineTool({
      name: 'peer_send',
      description:
        'Paste text into a peer terminal and press Enter — the way you steer a coding agent or answer a shell there. ' +
        'With wait:true it waits for the turn this send started and returns its outcome (a timeout is a check-in, not a failure). ' +
        'A peer that is blocked on a person refuses the send unless force:true — blocked means a human must answer; read the screen, ask the user, then retry with force once they decide.',
      parameters: {
        peer: { type: 'string', required: true, description: PEER_HELP },
        text: { type: 'string', required: true, description: 'The text to paste.' },
        submit: { type: 'boolean', description: 'Press Enter after pasting (default true).' },
        force: { type: 'boolean', description: 'Type even if the peer is blocked on a dialog.' },
        wait: { type: 'boolean', description: 'Wait for the turn this send started to end.' },
        timeout_sec: { type: 'number', description: 'Upper bound in seconds for wait (default from herdr, usually 180).' },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => {
          const lines = [`sent to ${value.peer}`]
          if (value.turn) lines.push(`turn ${value.turn}`)
          if (value.wait) lines.push(lineWait(value.wait))
          return [{ type: 'text', text: lines.join(' · ') }]
        },
      },
      async execute(args = {}, exec) {
        const ref = await resolvePeer(args.peer)
        const adapter = registry.get(ref.backend)
        try {
          const result = await adapter.send(ref, args.text, {
            submit: args.submit !== false,
            force: args.force === true,
            wait: args.wait === true,
            timeoutSec: args.timeout_sec,
            signal: exec?.signal,
          })
          return {
            peer: formatPeerRef(ref),
            sent: true,
            ...(result?.turn !== undefined ? { turn: result.turn } : {}),
            ...(result?.wait ? { wait: waitForModel(result.wait) } : {}),
          }
        } catch (error) {
          throw mapBackendError(error, { peer: formatPeerRef(ref), backend: ref.backend })
        }
      },
    }),

    defineTool({
      name: 'peer_read',
      description:
        'Read a peer terminal’s screen and a few lines of scrollback as plain text. ' +
        'Use it to see what an agent answered, or to look at the screen before asking the user about a blocked dialog.',
      parameters: {
        peer: { type: 'string', required: true, description: PEER_HELP },
        lines: { type: 'integer', description: 'Lines of history above the screen (default 0, the screen only).' },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => [{ type: 'text', text: clipped(value.text, maxResultBytes) || '(empty screen)' }],
      },
      async execute(args = {}) {
        const ref = await resolvePeer(args.peer)
        const adapter = registry.get(ref.backend)
        try {
          const result = await adapter.read(ref, { lines: Number.isInteger(args.lines) && args.lines > 0 ? args.lines : 0 })
          return {
            peer: formatPeerRef(ref),
            text: typeof result?.text === 'string' ? result.text : '',
            ...(result?.how ? { how: result.how } : {}),
            ...(result?.truncated ? { truncated: true } : {}),
          }
        } catch (error) {
          throw mapBackendError(error, { peer: formatPeerRef(ref), backend: ref.backend })
        }
      },
    }),

    defineTool({
      name: 'peer_wait',
      description:
        'Wait until the peer stops working (its status word is no longer working, or it exited), or until its output contains text. ' +
        'Use it instead of sleep or polling loops. A timeout is a check-in, not a failure: it returns ended:false with the current state. ' +
        'Programs that never report a status word count as working until they exit.',
      parameters: {
        peer: { type: 'string', required: true, description: PEER_HELP },
        output: { type: 'string', description: 'For plain programs: end when output printed after the wait starts contains this text.' },
        timeout_sec: { type: 'number', description: `Seconds before checking in (default ${defaultWaitSec}).` },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => [{ type: 'text', text: `${value.peer}: ${lineWait(value)}` }],
      },
      async execute(args = {}, exec) {
        const ref = await resolvePeer(args.peer)
        const adapter = registry.get(ref.backend)
        try {
          const w = await adapter.wait(ref, {
            timeoutSec: Number.isFinite(args.timeout_sec) ? args.timeout_sec : defaultWaitSec,
            output: args.output,
            signal: exec?.signal,
          })
          return { peer: formatPeerRef(ref), ...waitForModel(w) }
        } catch (error) {
          throw mapBackendError(error, { peer: formatPeerRef(ref), backend: ref.backend })
        }
      },
    }),

    defineTool({
      name: 'peer_keys',
      description:
        'Press named keys in a peer terminal (enter, esc, tab, up, down, ctrl+c, ctrl+d, …). ' +
        'Use it for dialogs and menus; to type a line of text use peer_send instead.',
      parameters: {
        peer: { type: 'string', required: true, description: PEER_HELP },
        keys: { type: 'array', items: { type: 'string' }, required: true, description: 'Key names, e.g. ["esc"] or ["down","enter"].' },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => [{ type: 'text', text: `sent keys to ${value.peer}` }],
      },
      async execute(args = {}) {
        const ref = await resolvePeer(args.peer)
        const adapter = registry.get(ref.backend)
        try {
          await adapter.keys(ref, args.keys)
          return { peer: formatPeerRef(ref), sent: true }
        } catch (error) {
          throw mapBackendError(error, { peer: formatPeerRef(ref), backend: ref.backend })
        }
      },
    }),

    defineTool({
      name: 'peer_interrupt',
      description:
        'Stop the peer’s current turn (herdr: the stop key — esc if the program reports status, else ctrl+c; nex: escape) without ending the program.',
      parameters: {
        peer: { type: 'string', required: true, description: PEER_HELP },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => [{ type: 'text', text: `interrupted ${value.peer}` }],
      },
      async execute(args = {}) {
        const ref = await resolvePeer(args.peer)
        const adapter = registry.get(ref.backend)
        try {
          await adapter.interrupt(ref)
          return { peer: formatPeerRef(ref), interrupted: true }
        } catch (error) {
          throw mapBackendError(error, { peer: formatPeerRef(ref), backend: ref.backend })
        }
      },
    }),

    defineTool({
      name: 'peer_close',
      description:
        'End a peer: mode "kill" ends the program and removes the terminal (default); mode "interrupt" only stops its current turn. ' +
        'Only clean up peers you started, unless the user asked you to close another one.',
      parameters: {
        peer: { type: 'string', required: true, description: PEER_HELP },
        mode: { type: 'string', enum: ['kill', 'interrupt'], description: 'kill (default) or interrupt.' },
      },
      output: {
        schema: { type: 'json' },
        render: (_args, value) => [{ type: 'text', text: value.interrupted ? `interrupted ${value.peer}` : `closed ${value.peer}` }],
      },
      async execute(args = {}) {
        const ref = await resolvePeer(args.peer)
        const adapter = registry.get(ref.backend)
        try {
          if (args.mode === 'interrupt') {
            await adapter.interrupt(ref)
            return { peer: formatPeerRef(ref), interrupted: true }
          }
          await adapter.close(ref)
          const view = getViews()
          if (view) await Promise.resolve(view.close(ref)).catch(() => {})
          return { peer: formatPeerRef(ref), closed: true }
        } catch (error) {
          throw mapBackendError(error, { peer: formatPeerRef(ref), backend: ref.backend })
        }
      },
    }),
  ]
}
