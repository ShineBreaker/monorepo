// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Command loadcheck opens a migrated config repository through the same code
// the app uses (config.Open + config.Load) and reports the detected layout,
// every collection and every field, plus the issues. Exit status is non-zero
// when Load returns an issue, so a migration can be checked without the GUI.
//
// Usage: go run ./docs/migration/split/loadcheck /path/to/config-repo
package main

import (
	"fmt"
	"os"
	"sort"

	"github.com/shinebreaker/guix-center/internal/config"
)

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: loadcheck <config repo>")
		os.Exit(2)
	}
	repo, err := config.Open(os.Args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, "Open:", err)
		os.Exit(1)
	}
	fmt.Printf("entry=%s home=%q channels=%q lock=%q modules=%q descriptors=%q\n",
		repo.Entry, repo.HomeEntry, repo.Channels, repo.Lock, repo.ModulesDir, repo.DescriptorDir)

	m, err := config.Load(repo)
	if err != nil {
		fmt.Fprintln(os.Stderr, "Load:", err)
		os.Exit(1)
	}
	fmt.Printf("load-order=%d files=%d collections=%d fields=%d modules=%d issues=%d\n",
		len(m.LoadOrder), len(m.Files), len(m.Collections), len(m.Fields), len(m.Modules), len(m.Issues))

	fmt.Println("-- collections --")
	sort.Slice(m.Collections, func(i, j int) bool { return m.Collections[i].ID < m.Collections[j].ID })
	for _, c := range m.Collections {
		fmt.Printf("%-8s %-7s %s  title=%q default=%v descriptor=%q items=%d\n",
			c.Kind, c.Layer, c.ID, c.Title, c.Default, c.Descriptor, len(c.Items)+len(c.Pairs)+len(c.Services))
	}
	fmt.Println("-- modules --")
	for _, mod := range m.Modules {
		fmt.Printf("%s group=%s order=%d title=%q\n", mod.ID, mod.Group, mod.Order, mod.Title)
	}
	for _, issue := range m.Issues {
		fmt.Printf("ISSUE %s:%d:%d %s\n", issue.File, issue.Line, issue.Col, issue.Message)
	}
	if len(m.Issues) > 0 {
		os.Exit(1)
	}
}
