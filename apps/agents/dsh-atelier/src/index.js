// dsh-atelier — a DeepSeek Harness plugin.
//
// Forward: peer_* tools and the subagent_atelier provider let a DSH agent talk
// to agents/terminals in herdr-core (`hc`) and nex (`rex`).
// Reverse: each DSH session is mirrored into a backend terminal (proxy.js +
// OSC 7501 + steer input), and an optional OSC reporter exposes the host's own
// state when it runs inside a herdr/nex terminal.

import { defineTool } from '@deepseek-ai/dsh-tools'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { BackendRegistry } from './registry.js'
import { HerdrBackend } from './backends/herdr.js'
import { NexBackend } from './backends/nex.js'
import { createTools } from './tools.js'
import { AtelierSubagentProvider } from './subagent.js'
import { createOscReporter, supervisorTerminal } from './reverse/osc.js'
import { MirrorManager } from './reverse/mirror.js'
import { SKILL, SKILL_DESCRIPTION, SKILL_WHEN } from './skill.js'

export const name = 'atelier'

const PROXY_PATH = fileURLToPath(new URL('./reverse/proxy.js', import.meta.url))

/** Normalized plugin configuration (defaults fill everything a patch may omit). */
export function normalizeConfig(raw = {}) {
  const c = raw && typeof raw === 'object' ? raw : {}
  const herdr = c.backends?.herdr && typeof c.backends.herdr === 'object' ? c.backends.herdr : {}
  const nex = c.backends?.nex && typeof c.backends.nex === 'object' ? c.backends.nex : {}
  return {
    defaultBackend: typeof c.defaultBackend === 'string' ? c.defaultBackend : 'herdr',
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
      command: Array.isArray(c.subagent?.command) ? c.subagent.command : undefined,
      template: c.subagent?.template,
      timeoutSec: Number.isFinite(c.subagent?.timeoutSec) ? c.subagent.timeoutSec : 1800,
      readyTimeoutSec: Number.isFinite(c.subagent?.readyTimeoutSec) ? c.subagent.readyTimeoutSec : 20,
    },
    maxResultBytes: Number.isFinite(c.maxResultBytes) ? c.maxResultBytes : 48 * 1024,
    defaultWaitSec: Number.isFinite(c.defaultWaitSec) ? c.defaultWaitSec : 60,
    graceSeconds: Number.isFinite(c.graceSeconds) ? c.graceSeconds : 30,
  }
}

/**
 * The `tools/pre-execute` decision for one tool call, or null to pass.
 * Riskier peer operations go through DSH's own approval policy and answerers
 * (the session's approval setting decides whether the user is asked).
 */
export function preExecuteDecision(exec) {
  const toolName = exec?.name
  if (typeof toolName !== 'string' || !toolName.startsWith('peer_')) return null
  const args = exec?.arguments && typeof exec.arguments === 'object' ? exec.arguments : {}
  let reason
  if (toolName === 'peer_start') {
    reason = 'peer_start runs a command in an external terminal (herdr-core / nex), outside the DSH sandbox, as your user account.'
  } else if (toolName === 'peer_send' && args.force === true) {
    reason = `peer_send with force types into ${args.peer ?? 'a peer'} even though it is blocked on a dialog.`
  } else if (toolName === 'peer_close' && args.mode !== 'interrupt') {
    reason = `peer_close (kill) ends the program in ${args.peer ?? 'a peer'} and removes its terminal.`
  } else {
    return null
  }
  return { kind: 'ask', reason, displayReason: { en: reason, zh: reason } }
}

function atelierDir(env = process.env) {
  const home = env.DSH_HOME || join(homedir(), '.dsh')
  return join(home, 'atelier')
}

export function apply(ctx, rawConfig = {}) {
  const config = normalizeConfig(rawConfig)
  const log = (...args) => {
    try { console.log('[atelier]', ...args) } catch {}
  }
  const registry = new BackendRegistry({ log, defaultBackend: config.defaultBackend })
  const disposers = []

  if (config.backends.herdr.enabled) {
    disposers.push(registry.register(new HerdrBackend({ hcPath: config.backends.herdr.hcPath, log })))
  }
  if (config.backends.nex.enabled) {
    disposers.push(registry.register(new NexBackend({ rexPath: config.backends.nex.rexPath, log })))
  }

  ctx.effect(() => () => {
    for (const backend of registry.backends.values()) {
      try { backend.dispose?.() } catch {}
    }
    for (const dispose of disposers.splice(0)) {
      try { dispose?.() } catch {}
    }
  }, 'atelier: dispose backends')

  ctx.inject(['tools'], c => {
    for (const definition of createTools({ registry, defineTool, config })) c.tools.register(definition)
  })

  ctx.on('tools/pre-execute', async (exec, next) => {
    const decision = preExecuteDecision(exec)
    if (decision) return decision
    return next()
  })

  ctx.inject(['systemPrompt'], c => {
    c.systemPrompt.section({
      name: 'tool:atelier',
      order: c.systemPrompt.getSectionOrder?.('TOOL_PTY') ?? 1700,
      text:
        'atelier: the peer_* tools drive terminals and coding agents in herdr-core and nex (persistent, outliving this session). ' +
        'Use bash for bounded one-shot commands; use a peer when work must survive, stay watchable or be steered, or run long. ' +
        'Wait with peer_wait instead of polling. Never stop or restart the user’s herdr core. Only close peers you started. ' +
        'subagent_atelier delegates one self-contained task to an external agent and returns its final text.',
    })
  })

  ctx.inject(['skills'], c => {
    c.skills.register({
      name: 'atelier',
      description: SKILL_DESCRIPTION,
      whenToUse: SKILL_WHEN,
      source: 'runtime',
      content: SKILL,
    })
  })

  ctx.inject(['subagents'], c => {
    const provider = new AtelierSubagentProvider({ registry, config, log })
    c.subagents.registerProvider(provider)
  })

  // Reverse layer 1: report this host's own state with OSC 7501 when asked.
  disposers.push(createOscReporter({ ctx, log, expose: config.expose === 'osc' }))

  // Reverse layer 2: mirror DSH sessions into backend terminals (needs the
  // session controller; without it the plugin still serves the forward tools).
  let mirror = null
  if (config.mirror.auto) {
    ctx.inject(['sessionController'], c => {
      const sessions = c.sessionController ?? ctx.get?.('sessionController')
      if (!sessions) return
      mirror = new MirrorManager({
        ctx: c,
        registry,
        sessions,
        config,
        log,
        controlPath: join(atelierDir(), 'control.sock'),
        proxyPath: PROXY_PATH,
        graceSeconds: config.graceSeconds,
      })
      const dispose = mirror.attach()
      c.effect(() => dispose, 'atelier: mirror')
    })
  }

  ctx.inject(['commands'], c => {
    c.commands.register({
      name: 'atelier',
      description: 'Mirror this session into a herdr/nex terminal and print its peer reference',
      handler: async ({ agent } = {}) => {
        if (!agent?.session || agent.session.header?.origin === 'subagent') {
          return { kind: 'error', text: 'Only a top-level session can be mirrored.' }
        }
        if (!mirror) return { kind: 'error', text: 'The mirror is not available in this host (no sessionController or mirror.auto is off).' }
        const bridge = mirror.bridgeFor(agent.session.id, agent.session.header?.cwd)
        await bridge.launch()
        if (!bridge.terminalRef) return { kind: 'error', text: 'Could not open a backend terminal for this session; see the log.' }
        const ref = `${bridge.terminalRef.backend}:${bridge.terminalRef.id}`
        return { kind: 'success', text: `Mirrored as ${ref} (dsh-${bridge.short}).` }
      },
    })
  })

  // Only log the terminal we are in, once, for the OSC reporter's default-off mode.
  if (config.expose !== 'osc') {
    const term = supervisorTerminal()
    if (term) log(`inside a ${term} terminal; expose is off (set expose: osc to report status)`)
  }
}
