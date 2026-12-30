// Error type for everything the atelier tools report to the model: a stable
// code, the backend's own kind (when it had one), and an optional hint.
export class AtelierError extends Error {
  constructor(code, message, extra = {}) {
    super(message)
    this.name = 'AtelierError'
    this.code = code
    Object.assign(this, extra)
  }

  get info() {
    return { name: 'AtelierError', code: this.code }
  }
}

/** Wrap a backend error into an AtelierError, keeping a blocked peer recognizable. */
export function mapBackendError(error, { peer, backend } = {}) {
  if (error instanceof AtelierError) return error
  const kind = error?.kind
  if (kind === 'blocked') {
    return new AtelierError('PEER_BLOCKED', `peer ${peer ?? ''} is waiting on a person: ${error.message}`, {
      kind,
      hint: error.hint || 'Read the peer screen, ask the user, then retry with force once they decide.',
    })
  }
  if (kind === 'unavailable' || kind === 'not_found') {
    return new AtelierError(kind === 'not_found' ? 'PEER_NOT_FOUND' : 'BACKEND_UNAVAILABLE', error.message, {
      kind,
      ...(error.hint ? { hint: error.hint } : {}),
      ...(backend ? { backend } : {}),
    })
  }
  return new AtelierError('BACKEND_ERROR', error?.message ?? String(error), {
    ...(kind ? { kind } : {}),
    ...(error?.hint ? { hint: error.hint } : {}),
    ...(backend ? { backend } : {}),
  })
}
