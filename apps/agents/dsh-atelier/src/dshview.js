// Show herdr terminals inside DSH's own sidebar terminal panel.
//
// A peer/subagent terminal lives in herdr-core, outside DSH's terminalController,
// so DSH shows nothing for it. Each such terminal gets one DSH agent terminal
// that runs `hc attach <ref>` in the parent Session: the tab appears by itself,
// stays interactive, and is closed (or released to the person) when the peer ends.

const SHELL_WORD = /^[A-Za-z0-9_@%+=:,./-]+$/
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

function shellWord(value) {
  const text = String(value)
  return SHELL_WORD.test(text) ? text : `'${text.replace(/'/g, `'\\''`)}'`
}

const keyOf = ref => `${ref.backend}:${ref.id}`

export class DshTerminalViews {
  /**
   * @param {{controller: any, sandboxPolicy: any, agents?: any, hcPath: Function|string,
   *          log?: Function, cols?: number, rows?: number}} opts
   */
  constructor({ controller, sandboxPolicy, agents, hcPath, log = () => {}, cols = 160, rows = 40 }) {
    this.controller = controller
    this.sandboxPolicy = sandboxPolicy
    this.agents = agents
    this.hcPath = hcPath
    this.log = log
    this.cols = cols
    this.rows = rows
    this.entries = new Map()
  }

  /** A terminal in a subagent's Session would not be visible; use its top-level Session. */
  rootAgent(agent) {
    let current = agent
    for (let depth = 0; current && depth < 16; depth++) {
      const header = current.session?.header
      if (header?.origin !== 'subagent') return current
      const parent = header.parentSession
      current = parent ? this.agents?.get?.(parent) : undefined
    }
    return undefined
  }

  /** Open a DSH terminal for ref. Never throws: a failure leaves herdr unaffected. */
  async open(agent, ref, { label } = {}) {
    if (!agent || !ref || ref.backend !== 'herdr') return
    const key = keyOf(ref)
    if (this.entries.has(key)) return
    const entry = { closing: false, terminal: null }
    this.entries.set(key, entry)
    try {
      const root = this.rootAgent(agent)
      if (!root) {
        if (this.entries.get(key) === entry) this.entries.delete(key)
        return
      }
      const policy = this.sandboxPolicy.resolve({ session: root.session })
      const base = `herdr:${ref.id}`
      const title = (label ? `${base} ${label}` : base).trim().slice(0, 120)
      const terminal = await this.controller.openForAgent(root, {
        title,
        cols: this.cols,
        rows: this.rows,
        policy,
        preferredShells: [],
      }, new AbortController().signal)
      entry.terminal = terminal
      if (entry.closing) {
        await this.closeTerminal(terminal)
        if (this.entries.get(key) === entry) this.entries.delete(key)
        return
      }
      await this.attach(terminal, ref, entry)
    } catch (error) {
      if (!entry.closing) this.log(`dsh terminal for ${key}: ${error?.message ?? error}`)
      if (entry.terminal && !entry.closing) await this.closeTerminal(entry.terminal)
      if (this.entries.get(key) === entry) this.entries.delete(key)
    }
  }

  async attach(terminal, ref, entry) {
    const hc = typeof this.hcPath === 'function' ? this.hcPath() : this.hcPath
    if (!hc) {
      this.log(`dsh terminal for ${keyOf(ref)}: no hc path`)
      return
    }
    await this.waitPrompt(terminal)
    if (entry.closing || (terminal.info?.state && terminal.info.state !== 'running')) return
    // exec replaces the shell so closing this terminal kills only the attach.
    await terminal.write(`exec ${shellWord(hc)} attach ${shellWord(ref.id)}\r`)
  }

  /** Give the shell a moment to print its prompt before pasting the command. */
  async waitPrompt(terminal, timeoutMs = 4000) {
    const deadline = Date.now() + timeoutMs
    for (;;) {
      if (terminal.info?.state && terminal.info.state !== 'running') return
      try {
        if (terminal.read({ offset: 0, count: 40, maxBytes: 16384 })?.text?.trim()) return
      } catch {
        return
      }
      if (Date.now() >= deadline) return
      await delay(100)
    }
  }

  async closeTerminal(terminal) {
    if (!terminal) return
    try {
      if (terminal.info?.control !== 'agent') {
        terminal.release?.()
        return
      }
      await terminal.close()
    } catch (error) {
      if (error?.code === 'user-control') {
        try { terminal.release?.() } catch {}
        return
      }
      this.log(`dsh terminal close: ${error?.message ?? error}`)
    }
  }

  /** Close the DSH terminal mirroring ref (after the person took it over: release it instead). */
  async close(ref) {
    const key = typeof ref === 'string' ? ref : keyOf(ref)
    const entry = this.entries.get(key)
    if (!entry) return
    entry.closing = true
    this.entries.delete(key)
    await this.closeTerminal(entry.terminal)
  }

  async dispose() {
    const entries = [...this.entries.values()]
    this.entries.clear()
    for (const entry of entries) entry.closing = true
    for (const entry of entries) await this.closeTerminal(entry.terminal)
  }
}
