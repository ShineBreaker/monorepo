// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

package gui

import (
	"reflect"
	"testing"
)

func TestFileTreeRows(t *testing.T) {
	files := []string{
		"AGENTS.md",
		"apply.scm",
		"docs/README.md",
		"docs/agents/a.md",
		"docs/agents/b.md",
		"docs/archive/x.md",
		"lib/home/env.scm",
		"lib/system.scm",
		"packages/p.scm",
	}
	type row struct {
		path  string
		depth int
		dir   bool
	}
	shape := func(rows []fileTreeRow) []row {
		var out []row
		for _, r := range rows {
			out = append(out, row{r.path, r.depth, r.dir})
		}
		return out
	}
	for _, tc := range []struct {
		name     string
		expanded map[string]bool
		want     []row
	}{
		{
			name:     "collapsed shows only top level",
			expanded: nil,
			want: []row{
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
				{"docs", 0, true},
				{"lib", 0, true},
				{"packages", 0, true},
			},
		},
		{
			name:     "expanded dir shows children, nested stay collapsed",
			expanded: map[string]bool{"docs": true},
			want: []row{
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
				{"docs", 0, true},
				{"docs/README.md", 1, false},
				{"docs/agents", 1, true},
				{"docs/archive", 1, true},
				{"lib", 0, true},
				{"packages", 0, true},
			},
		},
		{
			name:     "fully expanded chain",
			expanded: map[string]bool{"docs": true, "docs/agents": true},
			want: []row{
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
				{"docs", 0, true},
				{"docs/README.md", 1, false},
				{"docs/agents", 1, true},
				{"docs/agents/a.md", 2, false},
				{"docs/agents/b.md", 2, false},
				{"docs/archive", 1, true},
				{"lib", 0, true},
				{"packages", 0, true},
			},
		},
		{
			name:     "sibling dir independent",
			expanded: map[string]bool{"lib": true},
			want: []row{
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
				{"docs", 0, true},
				{"lib", 0, true},
				{"lib/home", 1, true},
				{"lib/system.scm", 1, false},
				{"packages", 0, true},
			},
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			got := shape(fileTreeRows(files, tc.expanded))
			if !reflect.DeepEqual(got, tc.want) {
				t.Errorf("got  %v\nwant %v", got, tc.want)
			}
		})
	}
}

func TestFileTreeRowsFilteredSparse(t *testing.T) {
	// 搜索过滤后的清单照出稀疏树：只含命中文件的祖先目录。
	files := []string{"docs/agents/a.md", "docs/agents/b.md"}
	rows := fileTreeRows(files, map[string]bool{"docs": true, "docs/agents": true})
	if len(rows) != 4 {
		t.Fatalf("rows = %v, want 4 (2 dirs + 2 files)", rows)
	}
	if rows[0].path != "docs" || rows[1].path != "docs/agents" {
		t.Errorf("ancestor order wrong: %v", rows)
	}
}

func TestFileTreeRowsEmpty(t *testing.T) {
	if rows := fileTreeRows(nil, nil); len(rows) != 0 {
		t.Errorf("empty input should give no rows: %v", rows)
	}
}

func TestFileTreeRowsDirNameCollision(t *testing.T) {
	// 文件名与目录同名前缀（docs.md 与 docs/）不互相干扰。
	files := []string{"docs.md", "docs/x.md"}
	rows := fileTreeRows(files, map[string]bool{"docs": true})
	var paths []string
	for _, r := range rows {
		paths = append(paths, r.path)
	}
	want := []string{"docs.md", "docs", "docs/x.md"}
	if len(paths) != 3 || paths[0] != want[0] || paths[1] != want[1] || paths[2] != want[2] {
		t.Errorf("paths = %v, want %v", paths, want)
	}
}
