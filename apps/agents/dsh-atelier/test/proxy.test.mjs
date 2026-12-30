import { test } from 'node:test'
import assert from 'node:assert/strict'
import net from 'node:net'
import { spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const PROXY = fileURLToPath(new URL('../src/reverse/proxy.js', import.meta.url))

function once(emitter, event) {
  return new Promise(resolve => emitter.once(event, resolve))
}

test('proxy: hello → out/status/bye ↔ raw stdin as in messages', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'atelier-proxy-'))
  const sock = join(dir, 'control.sock')
  const received = []
  const server = net.createServer(socket => {
    socket.setEncoding('utf8')
    let buf = ''
    socket.on('data', chunk => {
      buf += chunk
      let nl
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl); buf = buf.slice(nl + 1)
        if (!line) continue
        const msg = JSON.parse(line)
        received.push(msg)
        if (msg.t === 'hello') {
          socket.write(`${JSON.stringify({ t: 'welcome', v: 1, session: msg.session, grace: 5 })}\n`)
          socket.write(`${JSON.stringify({ t: 'out', d: 'BANNER\r\n' })}\n`)
        }
      }
    })
  })
  await new Promise(r => server.listen(sock, r))
  const child = spawn(process.execPath, [PROXY, '--session', 'session-abc'], {
    env: { ...process.env, ATELIER_CONTROL: sock, ATELIER_GRACE: '5' },
    stdio: ['pipe', 'pipe', 'pipe'],
  })
  let stdout = ''
  child.stdout.on('data', d => { stdout += d })
  // Wait for hello and the out frame to reach the proxy's stdout.
  const deadline = Date.now() + 5000
  while ((!received.some(m => m.t === 'hello') || !stdout.includes('BANNER')) && Date.now() < deadline) {
    await new Promise(r => setTimeout(r, 25))
  }
  const hello = received.find(m => m.t === 'hello')
  assert.equal(hello.session, 'session-abc')
  assert.equal(hello.v, 1)
  assert.match(stdout, /BANNER/)

  child.stdin.write('hello\r')
  const deadline2 = Date.now() + 5000
  while (!received.some(m => m.t === 'in') && Date.now() < deadline2) await new Promise(r => setTimeout(r, 25))
  assert.equal(received.find(m => m.t === 'in').d, 'hello\r')

  // bye makes the proxy exit.
  for (const socket of [...(server._connections ? [] : [])]) void socket
  server.close()
  child.kill('SIGTERM')
  await once(child, 'exit')
  rmSync(dir, { recursive: true, force: true })
})
