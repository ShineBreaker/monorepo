// Turn DSH session events into terminal text for the reverse mirror terminal:
// the prompt, streamed assistant text, one line per tool call with its result,
// and a closing line per turn.
//
// Layout and event handling are adapted from dsh-herdr-bridge (MIT, Hariketsu),
// render.js — the same shapes DSH 0.4 emits.

const CSI = '\x1b['

export const style = {
  bold: s => `${CSI}1m${s}${CSI}22m`,
  dim: s => `${CSI}2m${s}${CSI}22m`,
  red: s => `${CSI}31m${s}${CSI}39m`,
  green: s => `${CSI}32m${s}${CSI}39m`,
  yellow: s => `${CSI}33m${s}${CSI}39m`,
  cyan: s => `${CSI}36m${s}${CSI}39m`,
}

/** Raw-mode terminals need CR LF. */
export const crlf = s => String(s).replace(/\r?\n/g, '\r\n')
export const oneLine = (s, n = 120) => String(s ?? '').replace(/\s+/g, ' ').trim().slice(0, n)

const clip = (s, n) => (s.length > n ? `${s.slice(0, Math.max(1, n - 1))}…` : s)
const indent = (s, pad) => s.replace(/\n/g, `\n${pad}`)
const b64 = s => Buffer.from(String(s), 'utf8').toString('base64')

/** OSC 7501 Program Status Protocol report. */
export function osc({ state, msg, kind, app = 'dsh' }, title) {
  const parts = [`state=${state}`, `app=${app}`]
  if (title) parts.push(`title=${b64(oneLine(title, 80))}`)
  if (msg) parts.push(`msg=${b64(oneLine(msg, 500))}`)
  if (kind) parts.push(`kind=${kind}`)
  return `\x1b]7501;${parts.join(':')}\x1b\\`
}

/** The terminal's own title (OSC 2): backends name tabs/agents after it. */
export const windowTitle = title => `\x1b]2;${String(title).replace(/[\x00-\x1f\x7f]/g, '')}\x1b\\`

export const textOf = content =>
  (Array.isArray(content) ? content : [])
    .filter(p => p?.type === 'text' && typeof p.text === 'string')
    .map(p => p.text)
    .join('\n')

/** The most telling argument of a tool call, for its one-line summary. */
function toolSummary(args) {
  if (typeof args === 'string') {
    try { args = JSON.parse(args) } catch { return oneLine(args) }
  }
  if (!args || typeof args !== 'object') return ''
  for (const key of ['description', 'command', 'file_path', 'path', 'pattern', 'query', 'url', 'name', 'prompt']) {
    if (typeof args[key] === 'string' && args[key].trim()) return oneLine(args[key])
  }
  if (Array.isArray(args.questions)) return oneLine(args.questions.map(q => q?.question).join(' / '))
  return ''
}

function seconds(ms) {
  const s = Math.max(0, Math.round(ms / 1000))
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`
}

/** Per-session rendering state: which steps were streamed live, and when each turn started. */
export class Renderer {
  constructor() {
    this.cols = 100
    this.streamed = new Set()
    this.turnStarted = new Map()
    this.inText = false
    this.partial = ''
    this.step = ''
  }

  /** The step in flight as a terminal that joins now would have seen it. */
  inFlight() {
    return this.inText ? `${style.cyan('⏺')} ${crlf(this.partial.replace(/\n/g, '\n  '))}` : ''
  }

  /** A durable session event (live or replayed from history) to terminal text. */
  event(event) {
    const data = event?.data ?? {}
    switch (event?.type) {
      case 'turn/start':
        this.turnStarted.set(data.turn, event.time ?? Date.now())
        return ''
      case 'user/message': {
        if (data.source?.kind !== 'user') return ''
        const text = textOf(data.content).trim()
        return text ? crlf(`\n${style.bold('❯')} ${indent(text, '  ')}\n`) : ''
      }
      case 'assistant/message': {
        // Streamed already, even if the stream began before this renderer existed.
        if (this.inText) { this.inText = false; return '\r\n' }
        if (this.streamed.has(`${data.turn}:${data.step}`)) return ''
        const text = textOf(data.message?.content).trim()
        return text ? crlf(`${style.cyan('⏺')} ${indent(text, '  ')}\n`) : ''
      }
      case 'tool/call': {
        const summary = toolSummary(data.arguments)
        const head = `${style.cyan('⏺')} ${style.bold(data.name ?? 'tool')}`
        return crlf(`${head}${summary ? ` ${style.dim(clip(summary, this.cols - (data.name?.length ?? 4) - 4))}` : ''}\n`)
      }
      case 'tool/result': {
        const message = data.message ?? {}
        const lines = textOf(message.content).split('\n').map(l => l.trimEnd())
          .filter(l => l.trim() && !/^\[(stdout|stderr)\]$/.test(l.trim()))
        const failed = message.isError || data.error !== undefined
        let first = lines[0] ?? (failed ? 'failed' : 'done')
        first = clip(first.trim(), this.cols - 16)
        const more = lines.length > 1 ? style.dim(` (+${lines.length - 1} lines)`) : ''
        return crlf(`  ${style.dim('⎿')} ${failed ? style.red(first) : style.dim(first)}${more}\n`)
      }
      case 'turn/end': {
        const reason = data.reason ?? { kind: 'completed' }
        const started = this.turnStarted.get(data.turn)
        this.turnStarted.delete(data.turn)
        const took = started !== undefined ? ` · ${seconds((event.time ?? Date.now()) - started)}` : ''
        if (reason.kind === 'completed' || reason.kind === 'max-tokens') return crlf(`${style.dim(`✻ done${took}`)}\n`)
        if (reason.kind === 'aborted') return crlf(`${style.yellow('✻ cancelled')}${style.dim(took)}\n`)
        if (reason.kind === 'interrupted') return ''
        return crlf(`${style.red(`✻ error: ${indent(String(reason.error?.message ?? reason.kind).trim(), '  ')}`)}\n`)
      }
      default:
        return ''
    }
  }

  /** A live assistant-stream frame to terminal text (text deltas only). */
  stream(frame) {
    if (frame?.type === 'start') {
      this.step = `${frame.turn}:${frame.step}`
      this.inText = false
      this.partial = ''
      return ''
    }
    if (frame?.type === 'chunk' && frame.chunk?.type === 'text-delta' && frame.chunk.text) {
      const lead = this.inText ? '' : `${style.cyan('⏺')} `
      this.inText = true
      this.partial += frame.chunk.text
      if (this.step) this.streamed.add(this.step)
      return lead + crlf(frame.chunk.text.replace(/\n/g, '\n  '))
    }
    if (frame?.type === 'end') {
      const close = this.inText ? '\r\n' : ''
      this.inText = false
      this.partial = ''
      return close
    }
    return ''
  }
}

/** Split terminal input into submitted text (Enter outside a paste) and cancel (lone Esc / Ctrl+C). */
export function inputParser({ submit, cancel, echo }) {
  const PASTE_START = '\x1b[200~'
  const PASTE_END = '\x1b[201~'
  let text = ''
  let pasting = false
  let held = ''
  return chunk => {
    const s = held + chunk
    held = ''
    if (s === '\x1b') return cancel()
    let i = 0
    while (i < s.length) {
      const rest = s.slice(i)
      if (rest.startsWith(PASTE_START)) { pasting = true; i += PASTE_START.length; continue }
      if (rest.startsWith(PASTE_END)) { pasting = false; i += PASTE_END.length; continue }
      if (rest[0] === '\x1b') {
        if (PASTE_START.startsWith(rest) || PASTE_END.startsWith(rest)) { held = rest; break }
        const seq = /^\x1b(\[[0-9;?]*[ -/]*[@-~]|.)/.exec(rest)
        i += seq ? seq[0].length : 1
        continue
      }
      const c = rest[0]
      i += 1
      if (pasting) { text += c === '\r' ? '\n' : c; continue }
      if (c === '\r') {
        const done = text
        text = ''
        echo('\r\n')
        if (done.trim()) submit(done)
      } else if (c === '\x7f' || c === '\b') {
        if (text) { text = text.slice(0, -1); echo('\b \b') }
      } else if (c === '\x03') {
        cancel()
      } else if (c >= ' ' || c === '\t') {
        text += c
        echo(c)
      }
    }
  }
}
