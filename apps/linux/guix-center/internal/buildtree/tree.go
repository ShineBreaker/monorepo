// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package buildtree

import (
	"slices"
)

// Row is one visible line of the tree: a node at its indentation depth
// with its collapse state resolved.
type Row struct {
	Node        NodeView
	Depth       int
	HasChildren bool
	Expanded    bool
	ChildCount  int
}

// Rows lays the snapshot out as a forest. Every node gets one primary
// parent (breadth-first from the roots), so shared dependencies appear
// once; cycles are impossible after that assignment. A node is expanded
// when the caller's override says so, otherwise when it lies on an
// active path (it contains a building, downloading or failed node) or
// is a root.
func Rows(snap *Snapshot, overrides map[string]bool) []Row {
	if snap == nil || len(snap.Nodes) == 0 {
		return nil
	}
	visited := map[string]bool{}
	children := map[string][]string{}
	var roots []string
	var queue []string
	for _, id := range snap.Roots {
		if _, ok := snap.Nodes[id]; !ok || visited[id] {
			continue
		}
		visited[id] = true
		roots = append(roots, id)
		queue = append(queue, id)
	}
	for len(queue) > 0 {
		id := queue[0]
		queue = queue[1:]
		n := snap.Nodes[id]
		for _, in := range n.Inputs {
			if _, ok := snap.Nodes[in]; !ok || visited[in] {
				continue
			}
			visited[in] = true
			children[id] = append(children[id], in)
			queue = append(queue, in)
		}
	}
	// 没有连到任何根的节点（计划里被剪枝后残留的合成节点等）也列出来，
	// 按名字排序，绝不让待办节点消失。
	var orphans []string
	for id := range snap.Nodes {
		if !visited[id] {
			orphans = append(orphans, id)
		}
	}
	slices.SortFunc(orphans, func(a, b string) int {
		na, nb := snap.Nodes[a], snap.Nodes[b]
		if c := compareStrings(na.Name, nb.Name); c != 0 {
			return c
		}
		return compareStrings(a, b)
	})
	for _, id := range orphans {
		roots = append(roots, id)
	}
	for _, list := range children {
		slices.SortFunc(list, func(a, b string) int {
			na, nb := snap.Nodes[a], snap.Nodes[b]
			if c := compareStrings(na.Name, nb.Name); c != 0 {
				return c
			}
			return compareStrings(a, b)
		})
	}

	active := map[string]bool{}
	var computeActive func(id string) bool
	computeActive = func(id string) bool {
		if v, ok := active[id]; ok {
			return v
		}
		n := snap.Nodes[id]
		on := n.Status == Building || n.Status == Downloading || n.Status == Failed
		for _, ch := range children[id] {
			if computeActive(ch) {
				on = true
			}
		}
		// 访问中先置 true 防环；树已去环，此值最终稳定。
		active[id] = on
		return on
	}
	for _, id := range roots {
		computeActive(id)
	}

	expanded := func(id string, depth int) bool {
		if v, ok := overrides[id]; ok {
			return v
		}
		return active[id] || depth == 0
	}

	var rows []Row
	var emit func(id string, depth int)
	emit = func(id string, depth int) {
		n, ok := snap.Nodes[id]
		if !ok {
			return
		}
		kids := children[id]
		ex := len(kids) > 0 && expanded(id, depth)
		rows = append(rows, Row{
			Node:        n,
			Depth:       depth,
			HasChildren: len(kids) > 0,
			Expanded:    ex,
			ChildCount:  len(kids),
		})
		if !ex {
			return
		}
		for _, ch := range kids {
			emit(ch, depth+1)
		}
	}
	// 孤儿根也要按名字稳定排序后出现。
	for _, id := range roots {
		if visited[id] {
			emit(id, 0)
		}
	}
	for _, id := range orphans {
		emit(id, 0)
	}
	return rows
}

// ActiveRow returns the index of the row closest to the current work:
// the first building or downloading row, else the first failed row, else
// the first row (0), or -1 for no rows. Callers scroll their window to it.
func ActiveRow(rows []Row) int {
	if len(rows) == 0 {
		return -1
	}
	for i, r := range rows {
		if r.Node.Status == Building || r.Node.Status == Downloading {
			return i
		}
	}
	for i, r := range rows {
		if r.Node.Status == Failed {
			return i
		}
	}
	return 0
}

func compareStrings(a, b string) int {
	if a < b {
		return -1
	}
	if a > b {
		return 1
	}
	return 0
}
