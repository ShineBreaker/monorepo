// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"sort"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/guixstate"
)

func timemachine(p Plan, args ...string) []string {
	argv := make([]string, 0, len(args)+5)
	argv = append(argv, p.Guix)
	if p.Lock != "" {
		argv = append(argv, "time-machine", "-C", p.Lock, "--")
	}
	return append(argv, args...)
}

// command builds the argv of a step; see Plan.Command. The pruning and
// the post actions of the system step are not part of its argv, they are
// separate commands of that step. Flags follow the file, as blue writes
// them.
func command(p Plan, s Step) []string {
	switch s {
	case DryRun:
		return timemachine(p, "system", "build", p.Entry, "--dry-run")
	case Build:
		return timemachine(p, "system", "build", p.Entry)
	case Home:
		if p.HomeEntry == "" {
			return nil
		}
		return timemachine(p, "home", "reconfigure", p.HomeEntry)
	case System:
		rest := make([]string, 0, len(p.SystemFlags)+3)
		rest = append(rest, "system", "reconfigure", p.Entry)
		rest = append(rest, p.SystemFlags...)
		return timemachine(p, rest...)
	}
	return nil
}

// pruneCommand is the privileged command that deletes the system
// generations beyond KeepGenerations, or nil when there is nothing to
// prune: KeepGenerations is 0, the generations do not exceed it, or the
// only ones over the limit are the current generation and generation 0.
// The ones that go are named explicitly and in ascending order, as blue
// does; the current generation and generation 0 are never named, because
// guix itself never deletes them.
func pruneCommand(p Plan, gens []guixstate.Generation) []string {
	if p.KeepGenerations <= 0 || len(gens) <= p.KeepGenerations {
		return nil
	}
	numbers := make([]int, 0, len(gens))
	current := -1
	for _, g := range gens {
		numbers = append(numbers, g.Number)
		if g.Current {
			current = g.Number
		}
	}
	sort.Ints(numbers)
	stale := numbers[:len(numbers)-p.KeepGenerations]
	list := make([]string, 0, len(stale))
	for _, n := range stale {
		if n > 0 && n != current {
			list = append(list, strconv.Itoa(n))
		}
	}
	if len(list) == 0 {
		return nil
	}
	return timemachine(p, "system", "delete-generations", strings.Join(list, ","))
}
