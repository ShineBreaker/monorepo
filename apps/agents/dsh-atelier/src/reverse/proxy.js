// atelier proxy: the thin program that runs inside the backend terminal that
// mirrors one DSH session (a herdr terminal or a nex block).
//
// It connects to the atelier control socket, sends a hello, then relays:
//   host → terminal: {"t":"out","d":"…"} raw terminal text (incl. OSC 7501)
//   terminal → host: {"t":"in","d":"…"} raw input bytes
// It survives a plugin reload for a grace period by reconnecting, then exits.

import net from 'node:net'

function arg(name) {
  const i = process.argv.indexOf(name)
  return i >= 0 ? process.argv[i + 1] : undefined
}

const session = arg('--session') ?? process.env.ATELIER_SESSION ?? ''
const control = process.env.ATELIER_CONTROL ?? ''
const graceSeconds = Number(process.env.ATELIER_GRACE ?? '') || 30
const term = process.env.HC_TERMINAL_ID ?? process.env.REX_BLOCK ?? ''

let socket = null
let exited = false
let graceTimer = null

function exit(code = 0) {
  if (exited) return
  exited = true
  try { socket?.destroy() } catch {}
  try { if (process.stdin.isTTY) process.stdin.setRawMode(false) } catch {}
  try { process.stdin.pause() } catch {}
  process.exit(code)
}

function send(message) {
  if (socket && !socket.destroyed) socket.write(`${JSON.stringify(message)}\n`)
}

function connect() {
  if (exited) return
  socket = net.createConnection(control)
  socket.setEncoding('utf8')
  let buffer = ''
  socket.on('connect', () => {
    if (graceTimer) { clearTimeout(graceTimer); graceTimer = null }
    send({ t: 'hello', v: 1, session, term, cols: process.stdout.columns || 100, rows: process.stdout.rows || 30 })
  })
  socket.on('data', chunk => {
    buffer += chunk
    let nl
    while ((nl = buffer.indexOf('\n')) >= 0) {
      const line = buffer.slice(0, nl)
      buffer = buffer.slice(nl + 1)
      if (!line) continue
      let message
      try { message = JSON.parse(line) } catch { continue }
      if (message.t === 'out' && typeof message.d === 'string') {
        try { process.stdout.write(message.d) } catch {}
      } else if (message.t === 'bye') {
        exit(0)
      }
    }
  })
  socket.on('error', () => {})
  socket.on('close', () => {
    socket = null
    if (exited) return
    // The plugin may be reloading: reconnect within the grace period, else exit.
    graceTimer ??= setTimeout(() => exit(0), graceSeconds * 1000)
    setTimeout(() => { if (!exited && !socket) connect() }, 500)
  })
}

function main() {
  if (!control) {
    process.stderr.write('atelier proxy: ATELIER_CONTROL is not set\n')
    process.exit(1)
  }
  if (process.stdin.isTTY) {
    try { process.stdin.setRawMode(true) } catch {}
  }
  process.stdin.resume()
  process.stdin.setEncoding('utf8')
  process.stdin.on('data', data => send({ t: 'in', d: data }))
  process.stdin.on('end', () => exit(0))
  connect()
}

main()
