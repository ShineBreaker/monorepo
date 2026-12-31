// Config normalization for dsh-atelier: fills defaults, reads volatile
// (settings-form) fields whether they arrive as plain values or Volatile refs.

/** Read a volatile Config field's current value (or the plain value passed in tests). */
export function readVolatile(value) {
  return value && typeof value === 'object' && typeof value.get === 'function' ? value.get() : value
}

/** Normalized plugin configuration (defaults fill everything a patch may omit). */
export function normalizeConfig(raw = {}) {
  const c = raw && typeof raw === 'object' ? raw : {}
  const herdr = c.backends?.herdr && typeof c.backends.herdr === 'object' ? c.backends.herdr : {}
  const nex = c.backends?.nex && typeof c.backends.nex === 'object' ? c.backends.nex : {}
  const backend = readVolatile(c.defaultBackend)
  const agent = readVolatile(c.subagentAgent)
  const model = readVolatile(c.subagentModel)
  return {
    defaultBackend: typeof backend === 'string' && backend ? backend : 'herdr',
    subagentAgent: typeof agent === 'string' && agent ? agent : 'pi',
    subagentModel: typeof model === 'string' ? model : '',
    backends: {
      herdr: { enabled: herdr.enabled !== false, hcPath: herdr.hcPath },
      nex: { enabled: nex.enabled !== false, rexPath: nex.rexPath },
    },
    mirror: {
      auto: c.mirror?.auto !== false,
      backend: c.mirror?.backend,
    },
    expose: c.expose === 'osc' ? 'osc' : 'off',
    subagent: {
      backend: c.subagent?.backend,
      command: Array.isArray(c.subagent?.command) && c.subagent.command.length ? c.subagent.command : undefined,
      template: c.subagent?.template,
      timeoutSec: Number.isFinite(c.subagent?.timeoutSec) ? c.subagent.timeoutSec : 1800,
      readyTimeoutSec: Number.isFinite(c.subagent?.readyTimeoutSec) ? c.subagent.readyTimeoutSec : 20,
    },
    maxResultBytes: Number.isFinite(c.maxResultBytes) ? c.maxResultBytes : 48 * 1024,
    defaultWaitSec: Number.isFinite(c.defaultWaitSec) ? c.defaultWaitSec : 60,
    graceSeconds: Number.isFinite(c.graceSeconds) ? c.graceSeconds : 30,
  }
}
