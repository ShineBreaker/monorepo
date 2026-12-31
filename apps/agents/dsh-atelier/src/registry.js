// Backend registry: one Cordis service (`ctx.atelier`) holding every adapter.
//
// Tools speak PeerRef and never know which backend answers; adapters are
// registered as a side effect and removed with their plugin.

import { parsePeerRef, peerKey } from './refs.js'
import { AtelierError } from './errors.js'

export class BackendRegistry {
  constructor({ log = () => {}, defaultBackend = 'herdr' } = {}) {
    this.backends = new Map()
    this.log = log
    this.defaultBackend = defaultBackend
  }

  register(backend) {
    if (!backend?.id) throw new Error('a backend needs an id')
    if (this.backends.has(backend.id)) throw new Error(`a backend named "${backend.id}" is already registered`)
    this.backends.set(backend.id, backend)
    return () => {
      if (this.backends.get(backend.id) === backend) this.backends.delete(backend.id)
    }
  }

  get(id) {
    return this.backends.get(id)
  }

  ids() {
    return [...this.backends.keys()]
  }

  /** The backend a call goes to when none was named (`defaultBackend` may be a live getter). */
  preferred(explicit) {
    if (explicit) {
      const backend = this.backends.get(explicit)
      if (!backend) throw new AtelierError('BACKEND_UNKNOWN', `no backend "${explicit}"`, { hint: `Known backends: ${this.ids().join(', ') || '(none)'}` })
      return backend
    }
    const preferred = typeof this.defaultBackend === 'function' ? this.defaultBackend() : this.defaultBackend
    const first = this.backends.get(preferred) ?? [...this.backends.values()][0]
    if (!first) throw new AtelierError('BACKEND_UNAVAILABLE', 'no terminal backend is registered')
    return first
  }

  /**
   * Resolve a peer argument: `backend:id`, or a bare id/name looked up in
   * every backend. Returns the { backend, id } the caller should use.
   */
  async resolve(value) {
    const parsed = parsePeerRef(value)
    if (!parsed.id) throw new AtelierError('PEER_REQUIRED', 'peer is required (for example herdr:t7)')
    if (parsed.backend) {
      if (!this.backends.has(parsed.backend)) {
        throw new AtelierError('BACKEND_UNKNOWN', `no backend "${parsed.backend}"`, { hint: `Known backends: ${this.ids().join(', ') || '(none)'}` })
      }
      return { backend: parsed.backend, id: parsed.id }
    }
    const hits = []
    for (const backend of this.backends.values()) {
      try {
        const info = await backend.get({ backend: backend.id, id: parsed.id })
        if (info) hits.push(info.ref)
      } catch {}
    }
    if (hits.length === 1) return hits[0]
    if (hits.length === 0) throw new AtelierError('PEER_NOT_FOUND', `no peer matches "${value}"`)
    throw new AtelierError('PEER_AMBIGUOUS', `"${value}" matches more than one peer: ${hits.map(peerKey).join(', ')}`, {
      hint: 'Write the full backend:id reference.',
    })
  }

  async list({ backend, all = false } = {}) {
    const chosen = backend ? [this.preferred(backend)] : [...this.backends.values()]
    const peers = []
    for (const adapter of chosen) {
      try {
        if (typeof adapter.available === 'function' && !(await adapter.available())) continue
        const rows = await adapter.list({ all })
        peers.push(...rows)
      } catch (error) {
        this.log(`list ${adapter.id}: ${error.message}`)
      }
    }
    return peers
  }

  async start(spec = {}) {
    const adapter = this.preferred(spec.backend)
    if (spec.backend === undefined) spec = { ...spec, backend: adapter.id }
    return adapter.start(spec)
  }

  async call(method, ref, ...args) {
    const adapter = this.backends.get(ref.backend)
    if (!adapter) throw new AtelierError('BACKEND_UNKNOWN', `no backend "${ref.backend}"`)
    if (typeof adapter[method] !== 'function') {
      throw new AtelierError('UNSUPPORTED', `backend "${ref.backend}" does not support ${method}`)
    }
    return adapter[method](ref, ...args)
  }
}
