---
name: mygo-maintenance
description: Maintain Go applications using github.com/egoist/mygo (1.x), including UI changes, crash fixes, and dependency upgrades. Apply MyGo-specific lifetime, identity, threading, and testing practices.
---

# MyGo app maintenance (1.x)

Check the app's pinned MyGo version and existing conventions before changing APIs. Locate its source with `go list -m -f '{{.Dir}}' github.com/egoist/mygo`; read `ui/doc.go`, `docs/ui/migration.md` and relevant implementation comments. Confirm API availability against the pinned source.

The native UI rules below apply where the app uses package `ui`.

## Rendering model

- A view function runs once when its component mounts. Only reactive bindings recompute afterwards: properties given a function/signal/memo, `ui.Text(func() string)`, style attributes given reactive values, `ui.Themed(themeSignal)`.
- `if`/`for`/`switch` on state in a view body is frozen at mount. Use `ui.Show` (branching), `ui.For` (keyed lists) or `ui.Dynamic` (anything else). `ui.Dynamic` rebuilds its whole subtree on any tracked change: focus, editor state and scroll positions inside it are lost. Never put stateful controls (editors, text inputs) inside a Dynamic that rebuilds often; mount them once and feed them through editor `State`/`DiffState` fields plus `Refresh()`, or use `ui.Show` for mount/unmount switching.
- `ui.For(items, key, row)` retains rows by key, but a row rebuilds when its item value changes; keep per-row edit state outside row rendering (a map keyed by the item id).

## Signals

- `ui.NewSignal[T comparable](v)`; `Get` tracks, `Peek` doesn't, `Set`/`Update` publish. `NewSignalFunc(v, nil)` notifies on every write; use it for map/slice states whose equality is by reference.
- Signal writes are legal only in handlers (`OnClick`/`OnChange`/`OnSubmit`), a `ui.Watch` apply callback, or `win.Update`/`c.Post` callbacks. `go tool mygo vet .` catches writes in view bodies, bindings, Effects and goroutines — run it before committing UI changes.
- `ui.Watch(compute, apply)`: compute is tracked, apply is untracked and may write; it runs once initially. Use it instead of `ui.Effect`+`ui.Untrack` when the point is to write signals.
- Derived values: `ui.NewMemo`. Dialog visibility: pass the `*ui.Signal[bool]` straight to `ui.DialogBase`/`ui.AlertDialog` with no outer `if`; closing gestures set it false. Cleanup on cancel needs a `ui.Watch` on the open signal.
- Goroutines: capture `c := ui.Current()` before starting, publish with `c.Post(func(){ sig.Set(v) })`.

## Controls

- `ui.TextInput`/`TextArea`/`Select`/`Switch`/`Checkbox` take signals: `ui.TextInput(sig)`, `ui.Switch(sig, "label")`. `.Changed()` is gone: use `.OnChange(fn)`, `.OnSubmit(fn)`.
- These typed constructors return `*TextInputElement` etc. embedding `Element`. Type-specific methods (`Lines`, `OnSubmit`, `Placeholder`, `SetTextSelection`) must be called before any `.Style(...)`, because `Style` returns plain `ui.Element`; to pass one where `ui.Element` is expected, use `area.Element`.
- `ui.Button`/`ui.Text` labels accept a `func() string` and follow it. Package-level helper constructors must be generic (`func textButton[V ui.StringValue](label V)`) or vet cannot track bindings through them; when in doubt inline `ui.Button`.
- `ui.Icon` paints SVG shapes in the inherited text color whatever the SVG's own colors are: one copy of an icon is enough, no light/dark variants.
- Keys/buttons: `Ctrl+Enter` inside `editor.State` is eaten by the editor keymap (`NewlineBelow`); ancestor `OnShortcut` never sees it. Intercept in `State.OnInput` (`ev.Kind == editor.InputKeyDown`, return true) which is offered events first.
- `OnInput` scroll events are offered before the editor applies them: positions read inside are pre-scroll; judge by delta sign plus inferred landing position.

## Editor and retained states

- Editors are retained: `st := &editor.State{Buffer: ...}` lives in app state; `editor.View(st)` mounts it once. Mutate fields then `st.Refresh()`; `st.Buffer.Set` + `Refresh` syncs content.
- Layout-sensitive reads (`LineTop`, `ViewportHeight`) are stale by one paint: `heights.n` syncs at paint time. Scrolling to content end right after appending lands one line short; either pad the target by one line height or pin again a frame later.
- `editor.State` zero value shows line numbers and allows scrolling past the end; log viewers and previews need explicit `LineNumbers: editor.LineNumbersOff, NoScrollPastEnd: true`.
- `editor.DiffState`: set `Old`/`New` buffers then `d.Refresh()`. Default theme comes free (`editor.DefaultTheme` derives from the window theme when Theme fields are zero).
- `editor.Font` fields are exactly `Family, Size, Weight, Italic, Features` — nothing else exists.

## Platform facts (Linux)

- MyGo 1.0 dlopens GTK 4 (`libgtk-4.so.1`, 4.14+), plus glib/gobject/gio, cairo, pango/pangocairo/pangoft2, harfbuzz, fontconfig. Optional and lazy: webkitgtk-6.0 (web content), gtk4-layer-shell (Wayland panels), libsecret-1 (secrets). A missing optional only degrades its feature.
- Offscreen/tester rendering of text needs the same dlopen chain; run `guix shell gtk pango cairo harfbuzz` with `LD_LIBRARY_PATH=$GUIX_ENVIRONMENT/lib` for gcshot and UI tests on Guix.

## Verification

- Reproduce UI behavior with `ui.NewTester(view, w, h float32)`. Views mount once: to change a mount-time input (read-only, initial values) build a new Tester instead of mutating captured variables. Double-click is `tt.ClickCount(p, 2)`, wheel is `tt.Wheel(p, dx, dy, precise, mods)`.
- Gates before committing UI work: `CGO_ENABLED=0 go build ./...`, `go vet ./...`, `go tool mygo vet .`, `CGO_ENABLED=0 go test ./...`, `gofmt -l .` empty, and a gcshot render when layout/theme behavior changed.
