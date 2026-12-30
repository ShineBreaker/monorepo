// Peer references: `backend:id` on the outside, {backend, id} inside.
//
// herdr ids are terminal addresses (`t7`, `box/t7`); nex ids are block ids
// (`block:<uuid>`). The backend is the first colon-separated segment so ids
// may contain colons themselves (`nex:block:…`).

/** @param {{backend: string, id: string}} ref */
export function formatPeerRef(ref) {
  return `${ref.backend}:${ref.id}`
}

/**
 * Split a peer reference on the first colon, when there is one.
 * @param {string} value
 * @returns {{backend: string | null, id: string}}
 */
export function parsePeerRef(value) {
  const text = typeof value === 'string' ? value.trim() : ''
  const colon = text.indexOf(':')
  if (colon <= 0) return { backend: null, id: text }
  return { backend: text.slice(0, colon), id: text.slice(colon + 1) }
}

/** Identity key: the same peer always compares equal through this. */
export function peerKey(ref) {
  return `${ref.backend}:${ref.id}`
}

/** Short display id for names: session-abc123 → abc123; without a session- prefix, first 8. */
export function shortId(sessionId) {
  return String(sessionId ?? '').replace(/^session-/, '').slice(0, 8)
}
