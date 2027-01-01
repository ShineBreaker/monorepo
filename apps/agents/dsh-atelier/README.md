# dsh-atelier

A DeepSeek Harness (DSH) plugin that puts DSH agents and the agents/terminals in
**herdr-core** (`hc`) and **nex** (`rex`) in the same room.

- **Forward — DSH → peers.** Eight backend-neutral `peer_*` tools
  (`peer_list`, `peer_start`, `peer_send`, `peer_read`, `peer_wait`, `peer_keys`,
  `peer_interrupt`, `peer_close`) talk to terminals in herdr-core and nex
  through one `AgentBackend` interface. A `subagent_atelier` subagent provider
  hands one self-contained task to an external coding agent and returns its
  answer.
- **Reverse — peers → DSH.** Every DSH session can be mirrored into a backend
  terminal (named `dsh-<short id>`, running `src/reverse/proxy.js`): it shows
  the conversation as text, reports OSC 7501 status, and text typed there
  (via `hc send` / `rex send`) arrives in the DSH session as a steer prompt.
  An optional OSC reporter exposes the host's own state when `dsh web` runs
  inside a herdr terminal or nex block (`expose: osc`).
- **Both sides see started peers.** herdr terminals started by `peer_start` or
  `subagent_atelier` carry the `herdr.space=dsh-atelier` label, so herdr-app
  adopts them into its `dsh-atelier` space (one tab each, kept by the app).
  The same terminals get a terminal tab in the caller's DSH sidebar Session
  running `hc attach <id>`: the person can watch and type there; the tab is
  closed when the peer ends, or released to the person if they took it over.
  The DSH session mirror (`dsh-*`) is not shown this way.

## Install

```sh
dsh plugin --profile web add ./apps/agents/dsh-atelier
```

The bundle layer inserts the plugin and the `subagent_atelier` tool
(`@deepseek-ai/dsh-tool-subagent` with `provider: atelier`).

## Configuration (cordis.patch.yml)

```yaml
- id: atelier
  config:
    defaultBackend: herdr          # herdr | nex — also editable in Plugins → dsh-atelier
    subagentAgent: pi              # agent command subagent_atelier runs (pi, claude, codex, …)
    subagentModel: ''              # --model for that agent; empty uses its default
    backends:
      herdr: { enabled: true }     # hcPath optional (HC_BIN → HERDR_BIN_PATH → ~/.local/bin → PATH)
      nex:   { enabled: true }     # rexPath optional (REX_BIN → ~/.local/bin → PATH); inert without rex
    mirror:
      auto: true                   # mirror each DSH session into a backend terminal
      backend: herdr               # which backend the mirror uses
    expose: off                    # off | osc — Layer 1: report the host's own state via OSC 7501
    subagent:
      command: ['pi']              # optional argv override; or template: <herdr template name>
      timeoutSec: 1800
    maxResultBytes: 49152
    defaultWaitSec: 60
```

## Settings page

Plugins → **dsh-atelier** shows three pickers backed by the volatile Config
fields (`defaultBackend`, `subagentAgent`, `subagentModel`); changes apply live
and are saved to the profile patch:

- **Default backend** — `herdr` or `nex` (default for `peer_*`, the mirror and
  `subagent_atelier`; a call's own `backend` still overrides it).
- **Agent** — the command `subagent_atelier` runs (`pi`, `claude`, `codex`, …;
  those found on PATH are marked available).
- **Model** — passed as `--model` to that agent; suggestions come from pi's
  `models.json` when the agent is `pi`.

Options come from the owner-only route `GET /api/atelier.options`
(`src/options.js`): backends with availability, agents on PATH, and pi models.
`subagent.command` (argv) and `subagent.template` still override agent+model.

Approval follows the **current DSH session's** permission policy: `peer_start`,
`peer_close (kill)` and `peer_send (force)` return `ask` from
`tools/pre-execute`, so DSH's own approval flow decides (the session's
`ask` / `never` policy and its UI answerer; no answerer fails closed).

## Layout

```
src/
  index.js            plugin entry: backends, tools, systemPrompt, skill, commands, gate, mirror, osc
  config.js           normalizeConfig + volatile-field reader
  options.js          /api/atelier.options: backends, agents on PATH, pi models
  client.js           browser half: settings page (Plugins → dsh-atelier)
  registry.js         backend registry + peer resolution (backend:id, bare ids)
  tools.js            the eight peer_* tools
  state.js            herdr Terminal / nex block → PeerInfo, state words
  errors.js           AtelierError + backend error mapping (PEER_BLOCKED, …)
  subagent.js         the atelier SubagentProvider
  render.js           session events → terminal text, OSC 7501, input parser
  skill.js            runtime skill text
  backends/herdr.js   hc connect JSON-RPC client + HerdrBackend
  backends/nex.js     rex CLI NexBackend
  reverse/osc.js      Layer 1 OSC 7501 reporter
  reverse/mirror.js   Layer 2 mirror manager (control socket + bridges)
  reverse/proxy.js    the program running in the mirrored terminal
  dshview.js          DSH sidebar terminal per herdr peer (runs `hc attach`)
  herdr-app.js        names the dedicated `dsh-atelier` herdr-app space once
test/                 node:test unit tests + herdr integration (ATELIER_IT=1)
```

See `docs/dsh-atelier/` in the repository root for the design and usage guide.
