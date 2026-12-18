---
name: guix-center-plugins
description: Write or debug a guix-center plugin (a directory with plugin.scm and executables spoken to over JSON on stdin/stdout), or change the plugin protocol in internal/plugin. Use when a user wants a custom page or action in guix-center for a mechanism the core does not model (stow deployment, sync scripts, third-party tool wrappers), or when a plugin page shows a scan or declaration failure.
---

# guix-center plugins

A plugin is an independent executable directory. guix-center discovers it,
runs its `scan`, renders the JSON report as a page, and runs its actions as
jobs. Any language that reads stdin and writes stdout works; the protocol is
JSON, not Go.

The core only models Guix native mechanisms (`operating-system` /
`home-environment` fields, service and package collections). Everything
self-made goes through a plugin.

Plugins are as trusted as shell scripts: guix-center does not sandbox them.
It discovers, calls, displays and refreshes; the plugin decides what it does.

## Layout

Two levels; a repository plugin shadows a user plugin with the same id.

1. `<config repo>/guix-center/plugins/<id>/` (machine-specific, travels with the repo)
2. `$XDG_DATA_HOME/guix-center/plugins/<id>/` (user-level, shared across repos; `~/.local/share` when `XDG_DATA_HOME` is unset)

A directory without `plugin.scm` is ignored, so a half-written plugin simply
does not exist yet. A declaration that cannot be read (bad s-expression,
unknown protocol version, missing field) still shows in the sidebar with the
reason on its page. A directory whose name differs from the declared `id`
does too.

## plugin.scm

```scheme
(guix-center-plugin
 (id 'mutable-stow)                 ; symbol, must equal the directory name
 (version 1)                        ; protocol version; only 1 is understood
 (title (zh-CN "可变配置") (en "Mutable dotfiles"))
 (icon "files")                     ; optional; unknown names fall back to files
 (page (order 60))                  ; optional: own sidebar entry; without it the
                                    ; plugin only offers actions
 (scan (exec "scan"))               ; required
 (actions
  (list (action (id 'deploy) (title (zh-CN "部署")) (exec "deploy"))
        (action (id 'retract) (title (zh-CN "撤出")) (exec "retract")))))
```

`exec` resolves relative to the plugin directory. Scripts carry a shebang and
are executable (`chmod +x`); guix-center never guesses an interpreter.
`(page #f)` means no page. Sidebar order is `(page (order N))` then id;
plugins without a page sort last.

## scan protocol

`scan` runs in the plugin directory with `GUI_CENTER_REPO` set to the config
repository root. Its stdout is one JSON object:

```json
{
  "sections": [
    {"id": "packages", "title": "包", "kind": "rows",
     "rows": [
       {"id": "emacs", "title": "emacs", "subtitle": "12 个文件",
        "status": "deployed",
        "detail": "可选的多行详情",
        "actions": [{"action": "retract", "args": {"package": "emacs"}}]}
     ]}
  ],
  "notices": [{"level": "warn", "text": "PATH 中没有 stow"}]
}
```

- `status` is `deployed` / `partial` / `retracted` / `unknown`, rendered as a
  green, yellow, grey or untoned badge; missing means `unknown`.
- `actions` may only name declared action ids; `args` travels back verbatim.
- `kind` is `rows` in protocol version 1. An unknown kind renders as an empty
  section, never a crash.
- `notices[].level` is `info` / `warn` / `error`, shown as chips above the
  sections.

Limits: 10 second timeout, 1 MiB of output. A timeout, an over-limit output,
a non-zero exit or bad JSON is a scan failure: the page shows the reason and
the stderr tail, the rest of the program is unaffected. The tail keeps the
last six lines.

## action protocol

An action runs in the plugin directory with the arguments as JSON on stdin:

```json
{"action": "deploy", "args": {"package": "emacs"}, "repo": "/home/me/guix-configs"}
```

stdout and stderr merge into the job log shown in the same panel as deploy
jobs. Exit code 0 is success; a non-zero exit fails the job and shows the
output tail. After an action guix-center rescans the plugin page. Actions of
one plugin run serially (a plugin's own bookkeeping is usually single);
different plugins may overlap.

## Debugging

```sh
cd <repo>/guix-center/plugins/<id>
GUI_CENTER_REPO=<repo root> ./scan | python3 -m json.tool
echo '{"action":"deploy","args":{"package":"emacs"}}' | GUI_CENTER_REPO=<repo root> ./deploy
```

The page shows declaration and scan failures verbatim; a plugin never
disappears silently.

## Reference implementation

`<config repo>/guix-center/plugins/mutable-stow/` is the first instance:
`scan` reads the stow packages under `dotfiles/mutable` and reports link
state (deployed / partial / retracted), `deploy` / `retract` call GNU Stow.
Its rules (`.stow-package` markers, grouped packages, folding, ignore lists,
link classification) are documented in the package comment of
`mutable_stow.py`. Test it with `python3 test.py` (needs `stow` on PATH).

## Changing the protocol

The Go side is `internal/plugin`: `api.go` is the contract (types, limits,
discovery), `decl.go` parses `plugin.scm` and fails closed on unknown
versions, `run.go` runs scan and actions. The interface side is
`internal/app/plugins.go` (discovery, serial actions, rescan) and
`internal/gui/config.go` (`pagePlugin`, `pluginRow`). Bump
`ProtocolVersion` only with a backwards-compatible reader, and update
`docs/PLUGINS.md` with the same change.
