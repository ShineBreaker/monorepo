// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"path/filepath"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// scaffoldGroup is one descriptor the generator writes: the collections
// of one channel and category that no descriptor describes yet.
type scaffoldGroup struct {
	channel     string
	category    string
	collections []Collection
}

// scaffoldDescriptors writes a skeleton descriptor for every group of
// package or service collections under ModulesDir that no descriptor
// describes yet. The path follows the collection's own place:
// modules/packages/guix/desktop.scm becomes
// guix-center/modules/guix/desktop/module.scm. An existing module.scm is
// never overwritten, so running the generator twice changes nothing.
//
// The skeleton names the group after the first line of the collection's
// ";;;" comment, lists its collections and leaves (actions) and (status)
// empty for the author to fill. The changes are new files only; writing
// them is the caller's decision.
func scaffoldDescriptors(repo *Repo) ([]Change, error) {
	if repo == nil {
		return nil, fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	if repo.ModulesDir == "" {
		return nil, fmt.Errorf("仓库没有 %s 目录: %w", "modules", errs.ErrNotFound)
	}
	m, err := load(repo)
	if err != nil {
		return nil, err
	}
	groups := scaffoldGroups(m, repo.ModulesDir)
	changes := make([]Change, 0, len(groups))
	seen := make(map[string]bool, len(groups))
	for _, g := range groups {
		rel := scaffoldDescriptorPath(g)
		if seen[rel] || isFile(repo.Abs(rel)) {
			continue
		}
		seen[rel] = true
		changes = append(changes, Change{
			File:    rel,
			New:     []byte(scaffoldContent(g)),
			Summary: "生成说明书骨架 " + scaffoldID(g),
			Source:  g.collections[0].ID,
		})
	}
	return changes, nil
}

// scaffoldGroups collects the undescribed package and service
// collections under modulesDir, grouped by channel and category, in
// channel and category order. Collections of other kinds and collections
// outside modulesDir have no place to put a module.scm next to.
func scaffoldGroups(m *Model, modulesDir string) []scaffoldGroup {
	index := make(map[[2]string]int)
	var groups []scaffoldGroup
	for _, c := range m.Collections {
		if c.Descriptor != "" || (c.Kind != Packages && c.Kind != Services) {
			continue
		}
		if !validSymbolToken(c.Define) {
			continue
		}
		channel, category, ok := scaffoldLocation(c.File, modulesDir)
		if !ok || !safeSegment(category) || (channel != "" && !safeSegment(channel)) {
			continue
		}
		key := [2]string{channel, category}
		i, ok := index[key]
		if !ok {
			i = len(groups)
			index[key] = i
			groups = append(groups, scaffoldGroup{channel: channel, category: category})
		}
		groups[i].collections = append(groups[i].collections, c)
	}
	for i := range groups {
		sort.SliceStable(groups[i].collections, func(a, b int) bool {
			ca, cb := groups[i].collections[a], groups[i].collections[b]
			if ca.File != cb.File {
				return ca.File < cb.File
			}
			return ca.Define < cb.Define
		})
	}
	sort.SliceStable(groups, func(i, j int) bool {
		if groups[i].channel != groups[j].channel {
			return groups[i].channel < groups[j].channel
		}
		return groups[i].category < groups[j].category
	})
	return groups
}

// scaffoldLocation splits a collection's path relative to the modules
// directory into channel and category: modules/packages/guix/desktop.scm
// and modules/services/guix/desktop.scm are guix/desktop, the "packages"
// and "services" areas only say which kind the module holds;
// modules/system/kernel.scm is system/kernel.
func scaffoldLocation(rel, modulesDir string) (channel, category string, ok bool) {
	prefix := strings.TrimSuffix(filepath.ToSlash(modulesDir), "/") + "/"
	rel = filepath.ToSlash(rel)
	if !strings.HasPrefix(rel, prefix) || !strings.HasSuffix(rel, ".scm") {
		return "", "", false
	}
	parts := strings.Split(strings.TrimSuffix(strings.TrimPrefix(rel, prefix), ".scm"), "/")
	if len(parts) > 0 && (parts[0] == "packages" || parts[0] == "services") {
		parts = parts[1:]
	}
	if len(parts) == 0 || parts[len(parts)-1] == "" {
		return "", "", false
	}
	category = parts[len(parts)-1]
	if len(parts) > 1 {
		channel = parts[0]
	}
	return channel, category, true
}

// scaffoldID names the descriptor: the channel and the category, so that
// two channels' desktop.scm do not share one id.
func scaffoldID(g scaffoldGroup) string {
	if g.channel == "" {
		return symbolName(g.category)
	}
	return symbolName(g.channel + "-" + g.category)
}

func scaffoldDescriptorPath(g scaffoldGroup) string {
	parts := []string{"guix-center", "modules"}
	if g.channel != "" {
		parts = append(parts, g.channel)
	}
	parts = append(parts, g.category, "module.scm")
	return filepath.ToSlash(filepath.Join(parts...))
}

// scaffoldTitle is the group's name: the first line of the first
// collection's ";;;" comment, else its inferred title.
func scaffoldTitle(g scaffoldGroup) string {
	if len(g.collections) == 0 {
		return g.category
	}
	c := g.collections[0]
	if line := strings.TrimSpace(strings.SplitN(c.Doc, "\n", 2)[0]); line != "" {
		return line
	}
	if c.Title != "" {
		return c.Title
	}
	return c.Define
}

// scaffoldContent renders one descriptor. Collections keep their
// definitions quoted, as (define '%name), and each entry sits on its own
// line aligned under the (list …) of collections.
func scaffoldContent(g scaffoldGroup) string {
	var b strings.Builder
	b.WriteString("(guix-center-module\n")
	fmt.Fprintf(&b, " (id '%s)\n", scaffoldID(g))
	fmt.Fprintf(&b, " (title (zh-CN %s))\n", sexp.QuoteString(scaffoldTitle(g)))
	b.WriteString(" (collections\n")
	b.WriteString("  (list ")
	for i, c := range g.collections {
		if i > 0 {
			b.WriteString("\n        ")
		}
		fmt.Fprintf(&b, "(%s (file %s) (define '%s))",
			strings.ToLower(string(c.Kind)), sexp.QuoteString(filepath.ToSlash(c.File)),
			strings.TrimPrefix(c.Define, "'"))
	}
	b.WriteString("))\n")
	b.WriteString(" (actions (list))\n")
	b.WriteString(" (status (list)))\n")
	return b.String()
}
