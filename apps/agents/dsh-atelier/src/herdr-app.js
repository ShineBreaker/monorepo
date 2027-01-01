// Best-effort: give the dedicated herdr-app space that holds dsh-atelier's
// terminals its display name. herdr-app adopts terminals labeled
// `herdr.space=<id>` and creates an unnamed space when the id is new; renaming
// it once makes that space read as "dsh-atelier" in the app.

import { execFile } from 'node:child_process'
import { existsSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'

export const HERDR_APP_SPACE = 'dsh-atelier'
const MARKER = `herdr-app-space-${HERDR_APP_SPACE}.named`
const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

function runApp(env, args) {
  const bin = env.HERDR_APP_BIN || 'herdr-app'
  return new Promise(resolve => {
    execFile(bin, args, { env, timeout: 5000 }, (error) => {
      resolve({ ok: !error, code: typeof error?.code === 'number' ? error.code : null })
    })
  })
}

let inFlight = null

/**
 * Rename the dedicated space once the running herdr-app has adopted a
 * terminal labeled into it. Never throws and never blocks the caller.
 * @param {{env?: NodeJS.ProcessEnv, stateDir?: string, log?: Function}} opts
 */
export function ensureHerdrAppSpace({ env = process.env, stateDir, log = () => {} } = {}) {
  if (inFlight) return inFlight
  const marker = stateDir ? join(stateDir, MARKER) : null
  if (marker) {
    try { if (existsSync(marker)) return Promise.resolve() } catch {}
  }
  const run = async () => {
    for (let attempt = 0; attempt < 6; attempt++) {
      const result = await runApp(env, ['do', 'space.rename', JSON.stringify({ id: HERDR_APP_SPACE, name: HERDR_APP_SPACE })])
      if (result.ok) {
        try {
          if (marker) {
            mkdirSync(dirname(marker), { recursive: true })
            writeFileSync(marker, '')
          }
        } catch {}
        return
      }
      // 1 = the app answered with an error (it has not adopted the space yet);
      // 2 = no running window, null = the app is not installed: stop for now.
      if (result.code !== 1) return
      await delay(300)
    }
    log('herdr-app did not adopt the dsh-atelier space yet; will retry on the next terminal')
  }
  inFlight = run().catch(error => log(`herdr-app space: ${error.message}`)).finally(() => { inFlight = null })
  return inFlight
}
