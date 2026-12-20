// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"slices"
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
// them; the -L directories of the plan follow the flags, the position the
// helper's whitelist and the guix CLI both take.
func command(p Plan, s Step) []string {
	switch s {
	case DryRun:
		return timemachine(p, append([]string{"system", "build", p.Entry, "--dry-run"}, loadPathArgs(p.LoadPaths)...)...)
	case Build:
		return timemachine(p, stepArgs([]string{"system", "build", p.Entry}, p.BuildFlags, p.LoadPaths)...)
	case Home:
		if p.HomeEntry == "" {
			return nil
		}
		return timemachine(p, stepArgs([]string{"home", "reconfigure", p.HomeEntry}, p.HomeFlags, p.LoadPaths)...)
	case System:
		rest := make([]string, 0, len(p.SystemFlags)+3+2*len(p.LoadPaths))
		rest = append(rest, "system", "reconfigure", p.Entry)
		rest = append(rest, p.SystemFlags...)
		rest = append(rest, loadPathArgs(p.LoadPaths)...)
		return timemachine(p, rest...)
	}
	return nil
}

// stepArgs is what follows the guix prefix of a build or home step: the
// command with its file, then the step's flags, then the -L directories.
func stepArgs(command []string, flags, paths []string) []string {
	args := append(slices.Clone(command), flags...)
	return append(args, loadPathArgs(paths)...)
}

// loadPathArgs turns the plan's -L directories into guix arguments, skipping
// empty items and repeats in declared order. No directories means no
// arguments, so a plan without them builds the argv it built before.
func loadPathArgs(paths []string) []string {
	if len(paths) == 0 {
		return nil
	}
	args := make([]string, 0, 2*len(paths))
	seen := make(map[string]bool, len(paths))
	for _, dir := range paths {
		if dir == "" || seen[dir] {
			continue
		}
		seen[dir] = true
		args = append(args, "-L", dir)
	}
	return args
}

// staleGenerations lists the generations beyond KeepGenerations as the
// comma-separated argument of a delete-generations command, "" when
// there is nothing to prune: KeepGenerations is 0, gens has no more
// than KeepGenerations entries, or the ones over the limit are only the
// current generation and generation 0. The ones that go are named
// explicitly and in ascending order; the current generation and
// generation 0 are never named, because guix itself never deletes them.
func staleGenerations(p Plan, gens []guixstate.Generation) string {
	if p.KeepGenerations <= 0 || len(gens) <= p.KeepGenerations {
		return ""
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
	return strings.Join(list, ",")
}
