// The runtime skill the model reads before using the atelier tools.
export const SKILL = `# Atelier — peers in herdr-core / nex

The \`peer_*\` tools talk to *peers*: terminals owned by an external terminal
runtime — herdr-core (\`hc\`) or nex (\`rex\`). A peer outlives this DSH session
and the user may attach to it. Short, bounded commands still belong in the
bash tool; use a peer when work must survive, stay watchable or steerable, or
run long (builds, test suites, dev servers, other coding agents).

- \`peer_list\` — list peers; returns references like \`herdr:t7\` or
  \`nex:block:<uuid>\`.
- \`peer_start\` — start a program or a herdr template in a new peer.
- \`peer_send\` — paste text and press Enter (steers an agent; \`wait:true\` waits
  for the turn it started). A blocked peer refuses sends unless \`force:true\` —
  blocked means a person is needed: read the peer, ask the user, then retry.
- \`peer_read\` — read the peer's screen.
- \`peer_wait\` — wait until the peer stops working or exits instead of sleeping
  or polling. A timeout is a check-in, not a failure.
- \`peer_keys\` / \`peer_interrupt\` / \`peer_close\` — keys, stop the current
  turn, end the peer.

\`subagent_atelier\` delegates one self-contained task to an external agent in
the same backends; it runs once and reports its final text back.

The user can see mirrored DSH sessions in a backend terminal named
\`dsh-<short id>\`; text typed there arrives in this session as a user message.
herdr terminals started by \`peer_start\` or \`subagent_atelier\` are also
adopted by herdr-app into its \`dsh-atelier\` space and get a sidebar terminal
tab here (running \`hc attach\`), so the person can watch or type into them.
`

export const SKILL_DESCRIPTION =
  'Use the peer_* tools and subagent_atelier: talk to agents and terminals in herdr-core / nex, wait for them, and read them.'

export const SKILL_WHEN = 'Before starting, messaging, or waiting for work in herdr-core or nex terminals.'
