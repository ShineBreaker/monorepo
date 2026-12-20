// SPDX-License-Identifier: LicenseRef-MITNC-1.0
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
				{"docs", 0, true},
				{"lib", 0, true},
				{"packages", 0, true},
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
			},
		},
		{
			name:     "expanded dir shows children, nested stay collapsed",
			expanded: map[string]bool{"docs": true},
			want: []row{
				{"docs", 0, true},
				{"docs/agents", 1, true},
				{"docs/archive", 1, true},
				{"docs/README.md", 1, false},
				{"lib", 0, true},
				{"packages", 0, true},
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
			},
		},
		{
			name:     "fully expanded chain",
			expanded: map[string]bool{"docs": true, "docs/agents": true},
			want: []row{
				{"docs", 0, true},
				{"docs/agents", 1, true},
				{"docs/agents/a.md", 2, false},
				{"docs/agents/b.md", 2, false},
				{"docs/archive", 1, true},
				{"docs/README.md", 1, false},
				{"lib", 0, true},
				{"packages", 0, true},
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
			},
		},
		{
			name:     "sibling dir independent",
			expanded: map[string]bool{"lib": true},
			want: []row{
				{"docs", 0, true},
				{"lib", 0, true},
				{"lib/home", 1, true},
				{"lib/system.scm", 1, false},
				{"packages", 0, true},
				{"AGENTS.md", 0, false},
				{"apply.scm", 0, false},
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
	want := []string{"docs", "docs/x.md", "docs.md"}
	if len(paths) != 3 || paths[0] != want[0] || paths[1] != want[1] || paths[2] != want[2] {
		t.Errorf("paths = %v, want %v", paths, want)
	}
}

func TestFileTreeRowsDirsFirstRegardlessOfInputOrder(t *testing.T) {
	// 输入乱序：文件在前目录在后，输出仍目录优先且各自按名称排序。
	files := []string{"zebra.scm", "alpha/x.scm", "beta/y.scm", "apple.scm"}
	rows := fileTreeRows(files, map[string]bool{"alpha": true, "beta": true})
	var got []string
	for _, r := range rows {
		got = append(got, r.path)
	}
	want := []string{"alpha", "alpha/x.scm", "beta", "beta/y.scm", "apple.scm", "zebra.scm"}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
}
