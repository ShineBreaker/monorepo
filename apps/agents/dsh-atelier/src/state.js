// Turn backend records into the one PeerInfo shape the tools and the model see.
//
// State names follow OSC 7501 where a program reported one (idle, working,
// done, blocked, error), `exited` when the program ended, `unknown` when the
// backend has no word (a program that never reported status).

/** @typedef {'working'|'idle'|'done'|'blocked'|'error'|'exited'|'unknown'} PeerState */

const HERDR_STATUS_WORDS = new Set(['idle', 'working', 'done', 'blocked', 'error'])

/**
 * Map one herdr `Terminal` record (terminal.list / terminal.get / terminal.run).
 * @param {Record<string, any>} t
 */
export function peerFromHerdr(t, backend = 'herdr') {
  const live = t.state !== 'finished'
  let state = 'unknown'
  let blockedKind
  let statusText
  let progress
  if (!live) {
    state = 'exited'
  } else if (t.status && typeof t.status === 'object' && HERDR_STATUS_WORDS.has(t.status.state)) {
    state = t.status.state
    blockedKind = t.status.kind
    statusText = t.status.msg || t.status.title || undefined
    progress = typeof t.status.progress === 'number' ? t.status.progress : undefined
  } else if (t.records && typeof t.records === 'object') {
    // The effective state falls back to a blocked child record, as herdr does.
    const blocked = Object.values(t.records).find(r => r && r.state === 'blocked')
    if (blocked) {
      state = 'blocked'
      blockedKind = blocked.kind
      statusText = blocked.msg || blocked.title || undefined
    }
  }
  const exit = !live
    ? {
        code: typeof t.exit_code === 'number' ? t.exit_code : null,
        signal: typeof t.signal === 'number' ? t.signal : null,
        reason: t.reason ?? undefined,
      }
    : undefined
  return {
    ref: { backend, id: t.address },
    ...(t.name ? { name: t.name } : {}),
    ...(t.title ? { title: t.title } : {}),
    ...(t.cwd ? { cwd: t.cwd } : {}),
    ...(Array.isArray(t.argv) && t.argv.length ? { argv: t.argv } : {}),
    ...(typeof t.agent === 'string' && t.agent ? { agent: t.agent } : {}),
    state,
    ...(blockedKind ? { blockedKind } : {}),
    ...(statusText ? { statusText } : {}),
    ...(progress !== undefined ? { progress } : {}),
    ...(typeof t.turn === 'number' ? { turn: t.turn } : {}),
    ...(t.labels && typeof t.labels === 'object' ? { labels: t.labels } : {}),
    ...(t.parent ? { parent: { backend, id: t.parent } } : {}),
    ...(exit ? { exit } : {}),
    ...(typeof t.created_ms === 'number' ? { startedAt: t.created_ms } : {}),
    ...(typeof t.status_ms === 'number' ? { updatedAt: t.status_ms } : {}),
    ...(typeof t.reported === 'boolean' ? { reported: t.reported } : {}),
  }
}

/**
 * Map one nex block row (from `rex block ls -A --json`) to PeerInfo.
 * The rex CLI exposes no live status word; state stays 'unknown' unless a
 * probe says otherwise.
 * @param {Record<string, any>} b
 */
export function peerFromNex(b, backend = 'nex') {
  const id = b.block_id ?? b.blockId
  return {
    ref: { backend, id },
    ...(b.label ? { name: b.label } : {}),
    ...(b.title ? { title: b.title } : {}),
    ...(b.cwd ? { cwd: b.cwd } : {}),
    ...(b.program ? { agent: b.program } : {}),
    state: 'unknown',
    ...(b.session_id ? { labels: { 'nex.session': b.session_id } } : {}),
  }
}

const WORD_TO_STATE = {
  idle: 'idle',
  working: 'working',
  done: 'done',
  blocked: 'blocked',
  error: 'error',
}

/** Map one herdr wait result to the shared WaitResult shape. */
export function waitResultFromHerdr(res) {
  const word = typeof res?.status === 'string' ? res.status : undefined
  const ended = res?.ended !== false
  const out = {
    ended,
    state: word && WORD_TO_STATE[word] ? WORD_TO_STATE[word] : ended ? undefined : word ?? 'unknown',
    ...(typeof res?.turn === 'number' ? { turn: res.turn } : {}),
    ...(res?.reason === 'timeout' ? { timedOut: true } : {}),
    ...(res?.reason ? { reason: res.reason } : {}),
  }
  if (res?.reason === 'exit' || res?.exit_code !== undefined && res?.exit_code !== null) {
    out.exit = {
      code: typeof res?.exit_code === 'number' ? res.exit_code : null,
      signal: typeof res?.signal === 'number' ? res.signal : null,
    }
  }
  return out
}
