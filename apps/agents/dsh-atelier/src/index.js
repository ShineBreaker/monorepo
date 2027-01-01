// dsh-atelier — a DeepSeek Harness plugin.
//
// Forward: peer_* tools and the subagent_atelier provider let a DSH agent talk
// to agents/terminals in herdr-core (`hc`) and nex (`rex`).
// Reverse: each DSH session is mirrored into a backend terminal (proxy.js +
// OSC 7501 + steer input), and an optional OSC reporter exposes the host's own
// state when it runs inside a herdr/nex terminal.
// Settings: three volatile fields (defaultBackend, subagentAgent,
// subagentModel) with a page on the Plugins page (src/client.js).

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
import { DshTerminalViews } from './dshview.js'
import { ensureHerdrAppSpace } from './herdr-app.js'
import { SKILL, SKILL_DESCRIPTION, SKILL_WHEN } from './skill.js'
import { atelierOptions, which, piModels } from './options.js'
import { normalizeConfig, readVolatile } from './config.js'

export const name = 'atelier'

const PROXY_PATH = fileURLToPath(new URL('./reverse/proxy.js', import.meta.url))

/** Schemastery ships with DSH; a linked checkout may not resolve it, in which case there is no Config export. */
const Schema = await import('@deepseek-ai/schemastery').then(m => m.default ?? m, () => null)

// Volatile fields are the settings page's form; the rest stays in the profile
// patch (cordis.patch.yml). Names are flat so the Settings form projects them.
export const Config = Schema
  ? Schema.object({
    defaultBackend: Schema.union(['herdr', 'nex']).default('herdr').volatile()
      .description('Default backend for the peer_* tools, the session mirror and subagent_atelier (herdr | nex)'),
    subagentAgent: Schema.string().default('pi').volatile()
      .description('Agent command subagent_atelier runs (pi, claude, codex, …)'),
    subagentModel: Schema.string().default('').volatile()
      .description('Model passed to that agent (--model); empty uses the agent default'),
    backends: Schema.object({
      herdr: Schema.object({ enabled: Schema.boolean().default(true), hcPath: Schema.string() }),
      nex: Schema.object({ enabled: Schema.boolean().default(true), rexPath: Schema.string() }),
    }),
    mirror: Schema.object({
      auto: Schema.boolean().default(true),
      backend: Schema.union(['herdr', 'nex']),
    }),
    expose: Schema.union(['off', 'osc']).default('off'),
    subagent: Schema.object({
      backend: Schema.union(['herdr', 'nex']),
      command: Schema.array(Schema.string()),
      template: Schema.string(),
      timeoutSec: Schema.number().default(1800),
      readyTimeoutSec: Schema.number().default(20),
    }),
    maxResultBytes: Schema.number().default(48 * 1024),
    defaultWaitSec: Schema.number().default(60),
    graceSeconds: Schema.number().default(30),
  })
  : undefined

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
  const raw = rawConfig && typeof rawConfig === 'object' ? rawConfig : {}
  const config = normalizeConfig(raw)
  const log = (...args) => {
    try { console.log('[atelier]', ...args) } catch {}
  }
  // Volatile fields are read live: the settings page can change them without
  // reloading the plugin.
  const liveDefaultBackend = () => {
    const v = readVolatile(raw.defaultBackend)
    return typeof v === 'string' && v ? v : config.defaultBackend
  }
  const liveSubagentAgent = () => {
    const v = readVolatile(raw.subagentAgent)
    return typeof v === 'string' && v ? v : config.subagentAgent
  }
  const liveSubagentModel = () => {
    const v = readVolatile(raw.subagentModel)
    return typeof v === 'string' ? v : config.subagentModel
  }
  const subagentConfig = {
    ...config.subagent,
    get agent() { return liveSubagentAgent() },
    get model() { return liveSubagentModel() },
  }

  const registry = new BackendRegistry({ log, defaultBackend: () => liveDefaultBackend() })
  const disposers = []
  let dshViews = null

  if (config.backends.herdr.enabled) {
    disposers.push(registry.register(new HerdrBackend({
      hcPath: config.backends.herdr.hcPath,
      log,
      // herdr-app creates its space unnamed when it adopts a labeled terminal;
      // name the dedicated one once so it reads as "dsh-atelier" in the app.
      onShown: () => { void ensureHerdrAppSpace({ env: process.env, stateDir: atelierDir(), log }) },
    })))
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
    for (const definition of createTools({ registry, defineTool, config, views: () => dshViews })) c.tools.register(definition)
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
    const provider = new AtelierSubagentProvider({ registry, config: { ...config, subagent: subagentConfig }, log, views: () => dshViews })
    c.subagents.registerProvider(provider)
  })

  // Every herdr peer/subagent terminal also gets a DSH sidebar terminal
  // running `hc attach <ref>`, so it can be watched (and typed into) here too.
  ctx.inject(['terminalController', 'sandboxPolicy'], c => {
    const views = new DshTerminalViews({
      controller: c.terminalController,
      sandboxPolicy: c.sandboxPolicy,
      agents: ctx.get?.('agents') ?? c.get?.('agents'),
      hcPath: () => registry.get('herdr')?.resolvedPath ?? null,
      log,
    })
    dshViews = views
    c.effect(() => () => {
      if (dshViews === views) dshViews = null
      return views.dispose()
    }, 'atelier: dsh terminals')
  })

  // The plugin has its own settings page on the Plugins page (src/client.js).
  ctx.inject(['settings'], c => {
    c.effect(() => c.settings.configure({ auto: false }, ctx.fiber), 'atelier: own settings page')
  })

  // Options for the settings pickers (backends, agents on PATH, pi models).
  ctx.inject(['connection'], c => {
    c.effect(() => c.connection.fetch.register({
      path: '/api/atelier.options',
      methods: ['GET'],
      requestBody: 'buffered',
      fetch: async () => new Response(JSON.stringify(atelierOptions()), {
        headers: { 'content-type': 'application/json', 'cache-control': 'no-store' },
      }),
    }), 'atelier: options route')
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

// Re-exported for tests and other modules.
export { which, piModels }
