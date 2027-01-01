// herdr-core backend: JSON-RPC 2.0 over one long-lived `hc connect` child.
//
// hc connect carries herdr-core's own protocol on stdin/stdout (one message per
// line), so this client never parses CLI output and never dials a socket
// itself. The child is started lazily, reused for every call, and restarted on
// the next call after it exits.

import { spawn } from 'node:child_process'
import { accessSync, constants, statSync } from 'node:fs'
import { delimiter, join } from 'node:path'
import { homedir } from 'node:os'
import { peerFromHerdr, waitResultFromHerdr } from '../state.js'
import { HERDR_APP_SPACE } from '../herdr-app.js'

export class HcError extends Error {
  constructor(message, kind = 'error', hint = '') {
    super(message)
    this.name = 'HcError'
    this.kind = kind
    this.hint = hint
  }
}

function executable(path) {
  try {
    const st = statSync(path)
    if (!st.isFile()) return false
    accessSync(path, constants.X_OK)
    return true
  } catch {
    return false
  }
}

/** Find `hc`: explicit → HC_BIN → HERDR_BIN_PATH → usual install dirs → PATH. */
export function resolveHcPath(explicit, env = process.env) {
  const candidates = []
  if (explicit) candidates.push(explicit)
  if (env.HC_BIN) candidates.push(env.HC_BIN)
  if (env.HERDR_BIN_PATH) candidates.push(env.HERDR_BIN_PATH)
  const home = env.HOME || homedir()
  candidates.push(join(home, '.local', 'bin', 'hc'), join(home, '.local', 'bin', 'herdr-core'))
  for (const dir of String(env.PATH ?? '').split(delimiter).filter(Boolean)) {
    candidates.push(join(dir, 'hc'))
  }
  for (const candidate of candidates) if (candidate && executable(candidate)) return candidate
  return null
}

export class HcClient {
  constructor({ hcPath, env = process.env, log = () => {}, defaultTimeoutMs = 30_000 }) {
    this.hcPath = hcPath
    this.env = env
    this.log = log
    this.defaultTimeoutMs = defaultTimeoutMs
    this.proc = null
    this.ready = null
    this.pending = new Map()
    this.seq = 0
    this.buffer = ''
    this.stderrTail = ''
  }

  get info() {
    return this._info ?? null
  }

  /** Start the child and run the hello handshake, unless already started. */
  async ensure() {
    if (this.ready) return this.ready
    this.ready = this._start().catch(error => {
      this.ready = null
      throw error
    })
    return this.ready
  }

  async _start() {
    if (!this.hcPath) throw new HcError('hc (herdr-core) is not installed or not on PATH', 'unavailable', 'Install herdr-core or set hcPath / HC_BIN.')
    const proc = spawn(this.hcPath, ['connect'], {
      stdio: ['pipe', 'pipe', 'pipe'],
      env: this.env,
      detached: process.platform !== 'win32',
    })
    this.proc = proc
    this.buffer = ''
    this.stderrTail = ''
    this._info = null
    proc.stdout.setEncoding('utf8')
    proc.stdout.on('data', chunk => this._onData(chunk))
    proc.stdin.on('error', () => {})
    proc.stderr.setEncoding('utf8')
    proc.stderr.on('data', chunk => {
      this.stderrTail = (this.stderrTail + chunk).slice(-2000)
    })
    proc.on('error', error => this._onExit(new HcError(`hc connect failed: ${error.message}`, 'unavailable')))
    proc.on('exit', (code, signal) => {
      const tail = this.stderrTail.trim().slice(-300)
      this._onExit(new HcError(`hc connect exited (${signal ?? code})${tail ? `: ${tail}` : ''}`, 'unavailable'))
    })
    const info = await this._send({ jsonrpc: '2.0', id: ++this.seq, method: 'hello', params: {} }, { timeoutMs: 15_000 })
    if (!info || typeof info !== 'object') throw new HcError('herdr-core hello returned nothing', 'protocol')
    if (info.generation !== 1) throw new HcError(`unsupported herdr-core generation ${info.generation}`, 'version')
    const methods = new Set(Array.isArray(info.methods) ? info.methods : [])
    for (const need of ['terminal.run', 'terminal.list', 'terminal.get', 'terminal.read', 'terminal.send', 'terminal.wait', 'terminal.keys', 'terminal.interrupt', 'terminal.kill']) {
      if (methods.size && !methods.has(need)) throw new HcError(`herdr-core is missing ${need}`, 'version', 'Update herdr-core.')
    }
    this._info = info
    return info
  }

  _onData(chunk) {
    this.buffer += chunk
    let nl
    while ((nl = this.buffer.indexOf('\n')) >= 0) {
      const line = this.buffer.slice(0, nl).trim()
      this.buffer = this.buffer.slice(nl + 1)
      if (!line) continue
      let message
      try {
        message = JSON.parse(line)
      } catch {
        continue
      }
      this._onMessage(message)
    }
  }

  _onMessage(message) {
    if (message && message.id !== undefined && message.id !== null && this.pending.has(message.id)) {
      const entry = this.pending.get(message.id)
      this.pending.delete(message.id)
      clearTimeout(entry.timer)
      if (entry.signal && entry.onAbort) entry.signal.removeEventListener('abort', entry.onAbort)
      if (message.error) {
        const err = message.error
        entry.reject(new HcError(err.message ?? 'herdr-core error', err.data?.kind ?? 'error', err.data?.hint ?? ''))
      } else {
        entry.resolve(message.result ?? null)
      }
    }
    // Events and heartbeats are not subscribed in v1 and are ignored.
  }

  _onExit(error) {
    if (this.proc) {
      try { this.proc.stdin?.end() } catch {}
      try { this.proc.kill() } catch {}
    }
    this.proc = null
    this.ready = null
    this._info = null
    for (const [id, entry] of this.pending) {
      clearTimeout(entry.timer)
      if (entry.signal && entry.onAbort) entry.signal.removeEventListener('abort', entry.onAbort)
      entry.reject(error)
      this.pending.delete(id)
    }
  }

  _send(request, { timeoutMs = this.defaultTimeoutMs, signal } = {}) {
    return new Promise((resolve, reject) => {
      if (!this.proc || !this.proc.stdin || this.proc.exitCode !== null) {
        reject(new HcError('hc connect is not running', 'unavailable'))
        return
      }
      const id = request.id
      const timer = setTimeout(() => {
        this.pending.delete(id)
        reject(new HcError(`herdr-core ${request.method} timed out after ${timeoutMs} ms`, 'timeout'))
      }, timeoutMs)
      let onAbort
      if (signal) {
        onAbort = () => {
          this.pending.delete(id)
          clearTimeout(timer)
          const error = new Error('aborted')
          error.name = 'AbortError'
          reject(error)
        }
        if (signal.aborted) return onAbort()
        signal.addEventListener('abort', onAbort, { once: true })
      }
      this.pending.set(id, { resolve, reject, timer, signal, onAbort })
      try {
        this.proc.stdin.write(`${JSON.stringify(request)}\n`)
      } catch (error) {
        this.pending.delete(id)
        clearTimeout(timer)
        reject(new HcError(`could not write to hc connect: ${error.message}`, 'unavailable'))
      }
    })
  }

  /** One JSON-RPC request on the shared connection. */
  async call(method, params = {}, opts = {}) {
    await this.ensure()
    return this._send({ jsonrpc: '2.0', id: ++this.seq, method, params: params ?? {} }, opts)
  }

  dispose() {
    const proc = this.proc
    this._onExit(new HcError('plugin unloaded', 'unavailable'))
    if (proc && proc.pid && process.platform !== 'win32') {
      try { process.kill(-proc.pid, 'SIGTERM') } catch {}
    }
  }
}

export class HerdrBackend {
  constructor({ hcPath, env = process.env, log = () => {}, client, onShown } = {}) {
    this.id = 'herdr'
    this.capabilities = {
      events: false,
      wait: true,
      screen: true,
      keys: true,
      templates: true,
      multiMachine: true,
    }
    this.env = env
    this.log = log
    this.onShown = onShown
    this.resolvedPath = hcPath || resolveHcPath(undefined, env)
    this.client = client ?? new HcClient({ hcPath: this.resolvedPath, env, log })
  }

  async available() {
    if (!this.resolvedPath && !this.client.hcPath) return false
    try {
      await this.client.ensure()
      return true
    } catch (error) {
      this.log(`herdr unavailable: ${error.message}`)
      return false
    }
  }

  async list({ all = false } = {}) {
    const result = await this.client.call('terminal.list', all ? { all: true } : {})
    const terminals = Array.isArray(result?.terminals) ? result.terminals : []
    return terminals.map(t => peerFromHerdr(t, 'herdr'))
  }

  async get(ref) {
    try {
      const result = await this.client.call('terminal.get', { terminal: ref.id })
      return result ? peerFromHerdr(result, 'herdr') : null
    } catch (error) {
      if (error instanceof HcError && error.kind === 'not_found') return null
      throw error
    }
  }

  async templates() {
    const result = await this.client.call('templates.list', {})
    return result?.templates ?? result ?? []
  }

  async start(spec = {}) {
    const params = {}
    if (Array.isArray(spec.command) && spec.command.length) params.argv = spec.command.map(String)
    else if (typeof spec.line === 'string' && spec.line.trim()) params.line = spec.line
    else if (typeof spec.template === 'string' && spec.template.trim()) {
      params.argv = spec.task ? [spec.template, String(spec.task)] : [spec.template]
    } else throw new Error('peer_start needs command, line or template')
    if (spec.cwd) params.cwd = spec.cwd
    if (spec.name) params.name = spec.name
    const labels = { ...(spec.labels && typeof spec.labels === 'object' ? spec.labels : {}) }
    // herdr-app adopts a terminal into its window only when it carries a
    // `herdr.space` label; peer and subagent terminals ask to be shown there.
    if (spec.showInApp && !labels['herdr.space']) labels['herdr.space'] = HERDR_APP_SPACE
    if (Object.keys(labels).length) params.labels = labels
    if (spec.env && typeof spec.env === 'object' && Object.keys(spec.env).length) params.env = spec.env
    if (spec.keep !== undefined) params.keep = Boolean(spec.keep)
    if (spec.machine) params.on = spec.machine
    const result = await this.client.call('terminal.run', params, { timeoutMs: 30_000 })
    if (spec.showInApp) {
      try { this.onShown?.() } catch (error) { this.log(`onShown: ${error.message}`) }
    }
    return { backend: 'herdr', id: result.address }
  }

  async send(ref, text, opts = {}) {
    if (opts.submit === false) {
      throw new Error('herdr terminal.send always pastes and submits; submit:false is not available on the herdr backend')
    }
    const params = { terminal: ref.id, text: String(text) }
    if (opts.wait) params.wait = true
    if (typeof opts.timeoutSec === 'number' && Number.isFinite(opts.timeoutSec)) params.timeout = opts.timeoutSec
    if (opts.force) params.force = true
    const timeoutMs = (typeof opts.timeoutSec === 'number' ? opts.timeoutSec + 10 : opts.wait ? 190 : 75) * 1000
    const result = await this.client.call('terminal.send', params, { timeoutMs, signal: opts.signal })
    const out = { turn: result?.turn }
    if (result?.wait) out.wait = waitResultFromHerdr(result.wait)
    if (typeof result?.started === 'boolean') out.started = result.started
    return out
  }

  async read(ref, { lines = 0 } = {}) {
    const result = await this.client.call('terminal.read', { terminal: ref.id, lines })
    return {
      text: typeof result?.text === 'string' ? result.text : '',
      ...(result?.how ? { how: result.how } : {}),
      ...(result?.complete === false ? { truncated: true } : {}),
    }
  }

  async wait(ref, opts = {}) {
    const params = { terminal: ref.id }
    const timeout = Number.isFinite(opts.timeoutSec) && opts.timeoutSec > 0 ? opts.timeoutSec : 60
    params.timeout = timeout
    if (opts.output) params.output = String(opts.output)
    const result = await this.client.call('terminal.wait', params, {
      timeoutMs: (timeout + 5) * 1000,
      signal: opts.signal,
    })
    return waitResultFromHerdr(result)
  }

  async keys(ref, keys = []) {
    const list = Array.isArray(keys) ? keys.map(String) : [String(keys)]
    if (!list.length) throw new Error('peer_keys needs at least one key')
    await this.client.call('terminal.keys', { terminal: ref.id, keys: list })
    return { sent: true }
  }

  async interrupt(ref) {
    const result = await this.client.call('terminal.interrupt', { terminal: ref.id })
    return { interrupted: true, ...(result?.key ? { key: result.key } : {}), ...(result?.outcome ? { outcome: result.outcome } : {}) }
  }

  async label(ref, labels) {
    const result = await this.client.call('terminal.label', { terminal: ref.id, labels })
    return result ? peerFromHerdr(result, 'herdr') : null
  }

  /** End the program, then remove the terminal (when asked). */
  async close(ref, { rm = true } = {}) {
    try {
      await this.client.call('terminal.kill', { terminal: ref.id }, { timeoutMs: 30_000 })
    } catch (error) {
      if (!(error instanceof HcError) || error.kind !== 'not_found') throw error
    }
    if (rm) {
      try {
        await this.client.call('terminal.rm', { terminal: ref.id })
      } catch (error) {
        // The program is already gone; a terminal record that cannot be
        // removed now (not_found or a race with another client) is not a
        // failure of close().
        this.log(`close: terminal.rm failed: ${error.message}`)
      }
    }
    return { closed: true }
  }

  dispose() {
    this.client.dispose?.()
  }
}
