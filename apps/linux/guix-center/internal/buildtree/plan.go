// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package buildtree turns Guix's build events and a system derivation's
// .drv graph into a live dependency tree: which derivations are waiting,
// downloading, building or finished. It has no UI dependencies so both
// the terminal and the native window render the same state.
package buildtree

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// Node is one derivation of the pending build plan.
type Node struct {
	ID      string   // /gnu/store/…-foo.drv
	Name    string   // foo-1.2
	Outputs []string // store paths produced by this derivation
	Inputs  []string // pending input derivations (subset of all inputs)
}

// Plan is the pruned dependency graph of the derivations that still have
// to be built or downloaded. Outputs already present in the store are
// left out together with their subtrees.
type Plan struct {
	Roots []string
	Nodes map[string]*Node
	Items map[string]string // output store path -> producing derivation ID
}

// LoadPlan reads the derivations rooted at rootDrvs and keeps only the
// ones whose outputs are not all present. An input derivation whose
// outputs all exist is pruned without reading its own inputs.
func LoadPlan(rootDrvs []string) (*Plan, error) {
	return loadPlan(rootDrvs, os.ReadFile, pathExists)
}

// loadPlan is LoadPlan with injectable file reads and existence checks
// so tests need no real store.
func loadPlan(rootDrvs []string, readFile func(string) ([]byte, error), exists func(string) bool) (*Plan, error) {
	l := &planner{
		read:    readFile,
		exists:  exists,
		parsed:  map[string]*parsedDrv{},
		kept:    map[string]*Node{},
		visited: map[string]bool{},
	}
	for _, root := range rootDrvs {
		n, err := l.visit(root)
		if err != nil {
			return nil, err
		}
		if n != nil {
			l.roots = append(l.roots, n.ID)
		}
	}
	plan := &Plan{
		Roots: append([]string(nil), l.roots...),
		Nodes: l.kept,
		Items: map[string]string{},
	}
	for id, n := range plan.Nodes {
		for _, out := range n.Outputs {
			if _, ok := plan.Items[out]; !ok {
				plan.Items[out] = id
			}
		}
	}
	return plan, nil
}

type parsedDrv struct {
	outputs []string
	inputs  []string
}

type planner struct {
	read    func(string) ([]byte, error)
	exists  func(string) bool
	parsed  map[string]*parsedDrv
	kept    map[string]*Node
	visited map[string]bool
	roots   []string
}

// visit returns the pending node of path, nil when its outputs already
// exist (or it has no outputs), and an error when the derivation file
// cannot be read or parsed.
func (l *planner) visit(path string) (*Node, error) {
	if n, ok := l.kept[path]; ok {
		return n, nil
	}
	if l.visited[path] {
		// 一个正在展开中的环（.drv 依赖理论上不成环）：按已见处理。
		return nil, nil
	}
	l.visited[path] = true
	info, ok := l.parsed[path]
	if !ok {
		data, err := l.read(path)
		if err != nil {
			return nil, fmt.Errorf("读取派生物 %s: %w", path, err)
		}
		outputs, inputs, err := ParseDrv(data)
		if err != nil {
			return nil, fmt.Errorf("解析派生物 %s: %w", path, err)
		}
		info = &parsedDrv{outputs: outputs, inputs: inputs}
		l.parsed[path] = info
	}
	if len(info.outputs) == 0 {
		return nil, nil
	}
	present := true
	for _, out := range info.outputs {
		if !l.exists(out) {
			present = false
			break
		}
	}
	if present {
		return nil, nil
	}
	node := &Node{
		ID:      path,
		Name:    DisplayName(path),
		Outputs: append([]string(nil), info.outputs...),
	}
	for _, in := range info.inputs {
		child, err := l.visit(in)
		if err != nil {
			return nil, err
		}
		if child == nil {
			continue
		}
		node.Inputs = appendUnique(node.Inputs, child.ID)
	}
	l.kept[path] = node
	return node, nil
}

func appendUnique(list []string, item string) []string {
	for _, v := range list {
		if v == item {
			return list
		}
	}
	return append(list, item)
}

func pathExists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

// DisplayName strips the store hash and the .drv suffix: the label a
// tree row shows, e.g. "guix-1.5.0" or "linux-cachyos-7.3.8-1".
func DisplayName(path string) string {
	base := filepath.Base(path)
	base = strings.TrimSuffix(base, ".drv")
	if i := strings.IndexByte(base, '-'); i > 0 && len(base[:i]) >= 32 {
		// /gnu/store/<32 位 base32>-<name>，或测试里等长的假哈希。
		return base[i+1:]
	}
	return base
}
