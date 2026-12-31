// Options for the settings page: which backends/agents can be used here, and
// the model ids the pi agent knows about (read from its models.json).
//
// Served over the owner-only route `/api/atelier.options`; the settings page
// fetches it and falls back to a small static list when the route is missing.

import { accessSync, constants, readFileSync, statSync } from 'node:fs'
import { delimiter, join } from 'node:path'
import { homedir } from 'node:os'
import { resolveHcPath } from './backends/herdr.js'
import { resolveRexPath } from './backends/nex.js'

/** Agent commands offered in the settings picker (those found on PATH are recommended). */
export const KNOWN_AGENTS = ['pi', 'claude', 'codex', 'opencode', 'omp', 'amp', 'agy', 'gemini', 'goose']

/** Find an executable on PATH, or null. */
export function which(name, env = process.env) {
  const dirs = String(env.PATH ?? '').split(delimiter).filter(Boolean)
  for (const dir of dirs) {
    const path = join(dir, name)
    try {
      if (!statSync(path).isFile()) continue
      accessSync(path, constants.X_OK)
      return path
    } catch {}
  }
  return null
}

/** Model ids pi's models.json declares, as `provider/model-id` (what `pi --model` takes). */
export function piModels(env = process.env) {
  const home = env.HOME || homedir()
  const dir = env.PI_CODING_AGENT_DIR || join(home, '.pi', 'agent')
  try {
    const data = JSON.parse(readFileSync(join(dir, 'models.json'), 'utf8'))
    const out = []
    for (const [providerId, provider] of Object.entries(data?.providers ?? {})) {
      const models = Array.isArray(provider?.models) ? provider.models : []
      for (const model of models) {
        if (typeof model?.id === 'string' && model.id) out.push(`${providerId}/${model.id}`)
      }
    }
    return [...new Set(out)]
  } catch {
    return []
  }
}

/** The JSON `/api/atelier.options` answers with. */
export function atelierOptions({ env = process.env } = {}) {
  return {
    backends: [
      { id: 'herdr', available: Boolean(resolveHcPath(undefined, env)) },
      { id: 'nex', available: Boolean(resolveRexPath(undefined, env)) },
    ],
    agents: KNOWN_AGENTS.map(id => ({ id, available: Boolean(which(id, env)) })),
    models: { pi: piModels(env) },
  }
}
