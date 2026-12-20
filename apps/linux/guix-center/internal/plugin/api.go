// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package plugin discovers guix-center plugins and calls them: each plugin
// is an independent executable directory described by plugin.scm and spoken
// to over a JSON protocol on stdin/stdout (docs/PLUGINS.md, and the
// guix-center-plugins skill for writing one).
//
// Discovery reads two levels, the repository's guix-center/plugins/ first
// and $XDG_DATA_HOME/guix-center/plugins/ second; a repository plugin
// shadows a user plugin of the same id. A directory without plugin.scm is
// ignored, so a half-written plugin is simply not there yet. A declaration
// that cannot be read (bad s-expression, unknown protocol version, missing
// required field) yields a Plugin with Err set instead of disappearing: the
// interface shows the reason, which is the "accurate emptiness" rule
// applied to a plugin that is present but broken.
//
// Scan runs with a ten second timeout and a one mebibyte output cap; a
// violation is a scan failure with the stderr tail as the reason. Actions
// get no timeout of their own: the caller runs them as a job and cancels
// the context. guix-center does not sandbox plugins: they come from the
// user's own repository or data directory and are trusted like shell
// scripts.
package plugin

import (
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"time"
)

// Protocol limits. A scan that breaks them is a failed plugin, never a
// hanging interface.
const (
	ScanTimeout = 10 * time.Second
	OutputLimit = 1 << 20 // 1 MiB of JSON
	RepoEnv     = "GUI_CENTER_REPO"
)

// Title is a plugin or action title in the interface's two locales.
type Title struct {
	ZhCN string
	En   string
}

// Text picks the Chinese title when there is one, else English, else the
// fallback.
func (t Title) Text(fallback string) string {
	if t.ZhCN != "" {
		return t.ZhCN
	}
	if t.En != "" {
		return t.En
	}
	return fallback
}

// Action is one declared action a plugin offers. Exec is relative to the
// plugin directory.
type Action struct {
	ID    string
	Title Title
	Exec  string
}

// Declaration is what plugin.scm says.
type Declaration struct {
	ID      string
	Version int
	Title   Title
	Icon    string
	Page    bool // declares (page …): gets its own sidebar entry
	Order   int  // page order among sidebar entries
	Scan    string
	Actions []Action
}

// Plugin is one discovered plugin directory.
type Plugin struct {
	Declaration
	Dir   string // absolute plugin directory
	Layer string // "repo" or "user"
	// Err is the reason the declaration is unusable. A plugin with Err is
	// listed with the reason instead of dropped.
	Err string
}

// Report is the decoded scan output.
type Report struct {
	Sections []Section `json:"sections"`
	Notices  []Notice  `json:"notices"`
}

// Section is one group of rows. Kind is "rows" in protocol version 1;
// other kinds are kept verbatim so an unknown one shows as empty rather
// than crashing the page.
type Section struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	Kind  string `json:"kind"`
	Rows  []Row  `json:"rows"`
}

// Row is one item a plugin reports: a package, a unit, a host.
type Row struct {
	ID       string      `json:"id"`
	Title    string      `json:"title"`
	Subtitle string      `json:"subtitle"`
	Status   string      `json:"status"` // deployed, partial, retracted, unknown
	Detail   string      `json:"detail"`
	Actions  []RowAction `json:"actions"`
}

// RowAction names a declared action and carries its arguments back to the
// plugin verbatim.
type RowAction struct {
	Action string         `json:"action"`
	Args   map[string]any `json:"args"`
}

// Notice is a plugin-level message shown above the sections.
type Notice struct {
	Level string `json:"level"` // info, warn, error
	Text  string `json:"text"`
}

// State is the latest scan result of one plugin, held by the app.
type State struct {
	Report Report
	// Err is the scan failure reason (stderr tail, timeout, bad JSON);
	// empty means the last scan succeeded.
	Err string
	At  time.Time
}

// Discover lists the plugins of a repository and the user's data directory.
// repoRoot may be empty, which keeps only the user layer. The result is
// sorted by page order and then id; plugins without a page come last
// because they only carry actions.
func Discover(repoRoot string) []Plugin {
	var out []Plugin
	seen := map[string]int{}
	add := func(dir, layer string) {
		for _, p := range readDir(dir, layer) {
			if i, ok := seen[p.ID]; ok {
				// 仓库级遮蔽用户级同 id：先读到的那层胜出。
				_ = i
				continue
			}
			seen[p.ID] = len(out)
			out = append(out, p)
		}
	}
	if repoRoot != "" {
		add(filepath.Join(repoRoot, "guix-center", "plugins"), "repo")
	}
	add(filepath.Join(userDataDir(), "guix-center", "plugins"), "user")
	sort.SliceStable(out, func(i, j int) bool {
		a, b := out[i], out[j]
		if a.Page != b.Page {
			return a.Page
		}
		if a.Page && a.Order != b.Order {
			return a.Order < b.Order
		}
		return a.ID < b.ID
	})
	return out
}

// userDataDir is $XDG_DATA_HOME, defaulting to ~/.local/share.
func userDataDir() string {
	if dir := os.Getenv("XDG_DATA_HOME"); dir != "" {
		return dir
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return ""
	}
	return filepath.Join(home, ".local", "share")
}

// readDir reads the plugin directories one level below dir, in name order.
// A directory without plugin.scm is ignored; a directory whose declaration
// is broken comes back with Err set.
func readDir(dir, layer string) []Plugin {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	var out []Plugin
	for _, e := range entries {
		if !e.IsDir() {
			continue
		}
		abs, err := filepath.Abs(filepath.Join(dir, e.Name()))
		if err != nil {
			continue
		}
		data, err := os.ReadFile(filepath.Join(abs, "plugin.scm"))
		if err != nil {
			continue // 半成品目录：没有声明就是还不存在
		}
		decl, err := ParseDeclaration(data)
		if err != nil {
			out = append(out, Plugin{
				Declaration: Declaration{ID: e.Name(), Title: Title{ZhCN: e.Name()}},
				Dir:         abs,
				Layer:       layer,
				Err:         err.Error(),
			})
			continue
		}
		p := Plugin{Declaration: decl, Dir: abs, Layer: layer}
		if decl.ID != e.Name() {
			p.Err = "目录名与声明 id 不一致: " + e.Name() + " ≠ " + decl.ID
		}
		out = append(out, p)
	}
	return out
}

// Action finds a declared action by id.
func (p Plugin) Action(id string) (Action, bool) {
	for _, a := range p.Actions {
		if a.ID == id {
			return a, true
		}
	}
	return Action{}, false
}

// DecodeReport reads one JSON report, rejecting trailing garbage.
func DecodeReport(r io.Reader) (Report, error) {
	var rep Report
	dec := json.NewDecoder(r)
	if err := dec.Decode(&rep); err != nil {
		return Report{}, err
	}
	var extra any
	if err := dec.Decode(&extra); err != io.EOF {
		return Report{}, fmt.Errorf("JSON 后还有多余内容")
	}
	return rep, nil
}
