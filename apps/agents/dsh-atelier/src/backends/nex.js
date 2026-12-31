// nex backend: the `rex` CLI (nexd) over execFile.
//
// Every command is one short-lived `rex` child. `rex` finds the Nex server
// through REX_SERVER or nexd's own endpoint file; the block is named by its
// full id (`block:<uuid>`) which `rex` accepts anywhere a block is expected.

import { spawn } from 'node:child_process'
import { accessSync, constants, statSync } from 'node:fs'
import { delimiter, join } from 'node:path'
import { homedir } from 'node:os'
import { peerFromNex } from '../state.js'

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

/** Find `rex`: explicit → REX_BIN → PATH → ~/.local/bin → nex's own shim (outside Nex panes). */
export function resolveRexPath(explicit, env = process.env) {
  const candidates = []
  if (explicit) candidates.push(explicit)
  if (env.REX_BIN) candidates.push(env.REX_BIN)
  for (const dir of String(env.PATH ?? '').split(delimiter).filter(Boolean)) candidates.push(join(dir, 'rex'))
  const home = env.HOME || homedir()
  candidates.push(join(home, '.local', 'bin', 'rex'))
  // Nex writes its rex shim under its data dir and only puts it on PATH inside panes.
  const dataHome = env.XDG_DATA_HOME || join(home, '.local', 'share')
  candidates.push(join(dataHome, 'nex', 'bin', 'rex'))
  for (const candidate of candidates) if (candidate && executable(candidate)) return candidate
  return null
}

/**
 * Run one `rex` command. Resolves { code, stdout, stderr } — a nonzero exit is
 * a result, not an exception; only a spawn failure rejects.
 */
export function runRex(rexPath, args, { env = process.env, cwd, timeoutMs = 30_000, signal, log = () => {} } = {}) {
  return new Promise((resolve, reject) => {
    let child
    try {
      child = spawn(rexPath, args, {
        stdio: ['ignore', 'pipe', 'pipe'],
        env,
        cwd,
        detached: process.platform !== 'win32',
      })
    } catch (error) {
      reject(error)
      return
    }
    let stdout = ''
    let stderr = ''
    let settled = false
    const kill = () => {
      try {
        if (process.platform !== 'win32' && child.pid) process.kill(-child.pid, 'SIGTERM')
        else child.kill()
      } catch {}
    }
    const finish = (fn, value) => {
      if (settled) return
      settled = true
      clearTimeout(timer)
      if (signal && onAbort) signal.removeEventListener('abort', onAbort)
      fn(value)
    }
    const timer = setTimeout(() => {
      log(`rex ${args[0] ?? ''} timed out after ${timeoutMs} ms`)
      kill()
      finish(resolve, { code: 124, stdout, stderr, timedOut: true })
    }, timeoutMs)
    let onAbort
    if (signal) {
      onAbort = () => {
        kill()
        const error = new Error('aborted')
        error.name = 'AbortError'
        finish(reject, error)
      }
      if (signal.aborted) return onAbort()
      signal.addEventListener('abort', onAbort, { once: true })
    }
    child.stdout.setEncoding('utf8')
    child.stdout.on('data', chunk => { stdout += chunk })
    child.stderr.setEncoding('utf8')
    child.stderr.on('data', chunk => { stderr += chunk })
    child.on('error', error => finish(reject, error))
    child.on('close', (code, sig) => finish(resolve, { code: code ?? (sig ? 1 : 0), stdout, stderr }))
  })
}

function parseJson(text, what) {
  try {
    return JSON.parse(text)
  } catch (error) {
    throw new Error(`rex ${what}: output was not JSON (${error.message})`)
  }
}

export class NexBackend {
  constructor({ rexPath, env = process.env, log = () => {}, runner = runRex } = {}) {
    this.id = 'nex'
    this.capabilities = {
      events: false,
      wait: true,
      screen: true,
      keys: true,
      templates: false,
      multiMachine: false,
    }
    this.env = env
    this.log = log
    this.resolvedPath = rexPath || resolveRexPath(undefined, env)
    this.runner = runner
  }

  async _rex(args, opts = {}) {
    if (!this.resolvedPath) throw new Error('rex (nex) is not installed or not on PATH')
    return this.runner(this.resolvedPath, args, { env: this.env, log: this.log, ...opts })
  }

  async available() {
    if (!this.resolvedPath) return false
    try {
      const r = await this._rex(['whoami', '--json'], { timeoutMs: 10_000 })
      return r.code === 0
    } catch {
      return false
    }
  }

  async list() {
    const r = await this._rex(['block', 'ls', '-A', '--json'], { timeoutMs: 20_000 })
    if (r.code !== 0) throw new Error(`rex block ls failed: ${(r.stderr || r.stdout || '').trim().slice(0, 300)}`)
    const data = parseJson(r.stdout, 'block ls')
    const blocks = Array.isArray(data?.blocks) ? data.blocks : []
    return blocks.map(b => peerFromNex(b, 'nex'))
  }

  async get(ref) {
    const peers = await this.list()
    return peers.find(p => p.ref.id === ref.id) ?? null
  }

  async start(spec = {}) {
    const args = ['run', '--json', '--focus=false']
    if (spec.name) args.push('--label', String(spec.name))
    if (spec.cwd) args.push('-c', spec.cwd)
    if (spec.env && typeof spec.env === 'object') {
      for (const [k, v] of Object.entries(spec.env)) args.push('--env', `${k}=${v}`)
    }
    if (spec.split) args.push('--split', String(spec.split))
    let command
    if (Array.isArray(spec.command) && spec.command.length) command = spec.command.map(String)
    else if (typeof spec.line === 'string' && spec.line.trim()) command = ['sh', '-c', spec.line]
    else if (typeof spec.template === 'string' && spec.template.trim()) command = [spec.template, ...(spec.task ? [String(spec.task)] : [])]
    else throw new Error('peer_start needs command, line or template')
    args.push('--', ...command)
    const r = await this._rex(args, { timeoutMs: 30_000 })
    if (r.code !== 0) throw new Error(`rex run failed: ${(r.stderr || r.stdout || '').trim().slice(0, 300)}`)
    const result = parseJson(r.stdout, 'run')
    const id = Array.isArray(result?.block_ids) ? result.block_ids[0] : undefined
    if (!id) throw new Error(`rex run did not return a block id: ${r.stdout.trim().slice(0, 200)}`)
    return { backend: 'nex', id }
  }

  async send(ref, text, opts = {}) {
    const args = ['send', '-b', ref.id]
    if (opts.submit !== false) args.push('--submit')
    args.push('--', String(text))
    const r = await this._rex(args, { timeoutMs: 20_000, signal: opts.signal })
    if (r.code !== 0) throw new Error(`rex send failed: ${(r.stderr || r.stdout || '').trim().slice(0, 300)}`)
    return { sent: true }
  }

  async read(ref) {
    const r = await this._rex(['capture', '-b', ref.id, '--trim', '--format', 'text'], { timeoutMs: 20_000 })
    if (r.code !== 0) throw new Error(`rex capture failed: ${(r.stderr || r.stdout || '').trim().slice(0, 300)}`)
    return { text: r.stdout }
  }

  async wait(ref, opts = {}) {
    const timeout = Number.isFinite(opts.timeoutSec) && opts.timeoutSec > 0 ? opts.timeoutSec : 60
    const r = await this._rex(['wait', '--json', '--for', `${timeout}s`, ref.id], {
      timeoutMs: (timeout + 5) * 1000,
      signal: opts.signal,
    })
    const text = r.stdout.trim()
    if (text) {
      try {
        const data = JSON.parse(text)
        if (data.closed) return { ended: true, state: 'exited', reason: 'closed' }
        if ('exit_code' in data) {
          return {
            ended: true,
            state: 'exited',
            reason: 'exit',
            exit: { code: typeof data.exit_code === 'number' ? data.exit_code : null, signal: null },
          }
        }
      } catch {}
    }
    if (r.timedOut || (r.code === 1 && !text)) return { ended: false, timedOut: true }
    if (r.code !== 0) throw new Error(`rex wait failed: ${(r.stderr || '').trim().slice(0, 300)}`)
    return { ended: true }
  }

  async keys(ref, keys = []) {
    const list = Array.isArray(keys) ? keys.map(String) : [String(keys)]
    if (!list.length) throw new Error('peer_keys needs at least one key')
    const r = await this._rex(['send-key', '-b', ref.id, ...list], { timeoutMs: 15_000 })
    if (r.code !== 0) throw new Error(`rex send-key failed: ${(r.stderr || r.stdout || '').trim().slice(0, 300)}`)
    return { sent: true }
  }

  async interrupt(ref) {
    await this.keys(ref, ['escape'])
    return { interrupted: true }
  }

  /**
   * The rex CLI has no `block close`; the usual keys end the block's program,
   * and a block closes when its program ends. ctrl+c and ctrl+d must be two
   * separate calls with a gap: sent in one input they do not end a shell.
   */
  async close(ref) {
    try {
      await this.keys(ref, ['ctrl+c'])
      await new Promise(resolve => setTimeout(resolve, 200))
      await this.keys(ref, ['ctrl+d'])
    } catch (error) {
      this.log(`nex close: ${error.message}`)
    }
    return { closed: true }
  }
}
