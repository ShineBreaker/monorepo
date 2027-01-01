// The atelier SubagentProvider: one external terminal agent (in herdr-core or
// nex) as a one-shot DSH subagent.
//
// The DSH subagent seam calls start() with a task and gets a SubagentRun whose
// result settles with the child's final answer. External terminal agents get
// one execution — no follow-ups — exactly like the acp/claude-code providers.

import { randomUUID } from 'node:crypto'
import { textOf } from './render.js'

const DIAGNOSTIC_LIMIT = 4096

function clipped(s, n = DIAGNOSTIC_LIMIT) {
  const text = String(s ?? '')
  return Buffer.byteLength(text, 'utf8') <= n ? text : text.slice(0, n)
}

const sleep = (ms, signal) =>
  new Promise(resolve => {
    if (signal?.aborted) return resolve()
    const timer = setTimeout(done, ms)
    function done() {
      clearTimeout(timer)
      signal?.removeEventListener('abort', done)
      resolve()
    }
    signal?.addEventListener('abort', done, { once: true })
  })

export class AtelierSubagentProvider {
  /**
   * @param {{registry: any, config?: any, log?: Function, env?: NodeJS.ProcessEnv}} opts
   */
  constructor({ registry, config = {}, log = () => {}, env = process.env, views }) {
    this.registry = registry
    this.config = config
    this.log = log
    this.env = env
    this.views = views
    this.name = 'atelier'
    this.capabilities = { agentOptions: false, agentPreset: false, depthLimit: false }
    this.inheritsParentContext = false
  }

  subConfig() {
    return this.config.subagent ?? {}
  }

  getViews() {
    return typeof this.views === 'function' ? this.views() : this.views
  }

  /** Mirror a started herdr terminal into a DSH sidebar terminal, without waiting for it. */
  showView(request, ref, name) {
    try {
      const view = this.getViews()
      if (view) void Promise.resolve(view.open(request.parent, ref, { label: request.label ?? name })).catch(() => {})
    } catch {}
  }

  async closeView(ref) {
    try {
      await this.getViews()?.close?.(ref)
    } catch {}
  }

  /** Poll a freshly started agent until it has reported status (herdr). */
  async waitReady(adapter, ref, signal, timeoutMs) {
    if (adapter.statusReports === false) return
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline && !signal?.aborted) {
      try {
        const info = await adapter.get(ref)
        if (!info) throw new Error('the terminal disappeared')
        if (info.reported === true) return
        if (info.state === 'exited') throw new Error('the agent exited before it was ready')
      } catch (error) {
        if (error?.code === 'PEER_NOT_FOUND' || /disappeared|exited/.test(error?.message ?? '')) throw error
      }
      await sleep(250, signal)
    }
  }

  async start(request) {
    const sc = this.subConfig()
    const text = textOf(request?.prompt).trim()
    if (!text) throw new Error('subagent_atelier: the task is empty')
    if (request?.signal?.aborted) {
      const error = new Error('aborted')
      error.name = 'AbortError'
      throw error
    }
    const adapter = this.registry.preferred(sc.backend)
    const name = `atelier-${randomUUID().slice(0, 8)}`
    const cwd = request?.cwd
    const timeoutSec = sc.timeoutSec ?? 1800
    let ref
    let sendWait
    if (sc.template) {
      // herdr templates wait for the agent's first status report, then send
      // the body plus the task, so the prompt is part of the launch.
      ref = await adapter.start({ template: sc.template, task: text, cwd, name, showInApp: true })
      this.showView(request, ref, name)
    } else {
      const explicit = Array.isArray(sc.command) && sc.command.length ? sc.command.map(String) : null
      // The settings page picks an agent command and a model; subagent.command
      // (argv) still wins when a config names it explicitly.
      const command = explicit ?? (sc.agent ? [String(sc.agent), ...(sc.model ? ['--model', String(sc.model)] : [])] : null)
      if (!command) throw new Error('subagent_atelier: configure subagentAgent/subagentModel (or subagent.command / subagent.template)')
      ref = await adapter.start({ command, cwd, name, showInApp: true })
      this.showView(request, ref, name)
      await this.waitReady(adapter, ref, request.signal, (sc.readyTimeoutSec ?? 20) * 1000)
      if (request.signal?.aborted) {
        await adapter.close(ref).catch(() => {})
        await this.closeView(ref)
        const error = new Error('aborted')
        error.name = 'AbortError'
        throw error
      }
      // A freshly spawned terminal may still be settling its first output;
      // herdr refuses a send during that window ("still starting"), so retry.
      const deadline = Date.now() + (sc.readyTimeoutSec ?? 20) * 1000
      let sent
      for (;;) {
        try {
          sent = await adapter.send(ref, text, { submit: true, wait: true, timeoutSec, signal: request.signal })
          break
        } catch (error) {
          const stillStarting = /still starting|not settled/i.test(error?.message ?? '')
          if (!stillStarting || request.signal?.aborted || Date.now() > deadline) throw error
          await sleep(300, request.signal)
        }
      }
      sendWait = sent?.wait
    }

    let disposed = false
    const dispose = async () => {
      if (disposed) return
      disposed = true
      await this.closeView(ref)
      try { await adapter.interrupt(ref) } catch {}
      try { await adapter.close(ref) } catch {}
    }

    const result = (async () => {
      try {
        const w = sendWait ?? await adapter.wait(ref, { timeoutSec, signal: request.signal })
        if (request.signal?.aborted) return { output: [], stopReason: 'aborted' }
        if (!w.ended || w.timedOut) {
          return { output: [], diagnostic: clipped('subagent timed out waiting for the external agent'), stopReason: 'error' }
        }
        let state = w.state
        if (!state) {
          try { state = (await adapter.get(ref))?.state } catch {}
        }
        let extracted = ''
        try {
          // Screen only (lines 0): herdr's history read (`--lines N`) is slow
          // (tens of seconds for full scrollback); the visible screen is enough.
          const read = await adapter.read(ref)
          extracted = typeof read?.text === 'string' ? read.text.trim() : ''
        } catch {}
        const exitCode = w.exit?.code
        if (state === 'error' || (typeof exitCode === 'number' && exitCode !== 0)) {
          return {
            output: extracted ? [{ type: 'text', text: extracted }] : [],
            diagnostic: clipped(`external agent ended with ${state ?? 'error'}${typeof exitCode === 'number' ? ` (exit ${exitCode})` : ''}`),
            stopReason: 'error',
          }
        }
        return { output: extracted ? [{ type: 'text', text: extracted }] : [], stopReason: 'completed' }
      } catch (error) {
        if (error?.name === 'AbortError' || request.signal?.aborted) return { output: [], stopReason: 'aborted' }
        return { output: [], diagnostic: clipped(`external agent failed: ${error?.message ?? String(error)}`), stopReason: 'error' }
      }
    })()

    return { id: randomUUID(), result, dispose }
  }
}
