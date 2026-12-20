// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"os"
	"strings"
	"testing"
)

func TestRenameThenReplace(t *testing.T) {
	repo := copyRepo(t, "testdata/repo")
	m := mustLoad(t, repo)
	// 找一个有 define 的集合
	var col *Collection
	for i := range m.Collections {
		if m.Collections[i].Define != "" && m.Collections[i].Kind == Services {
			col = &m.Collections[i]
			break
		}
	}
	if col == nil {
		t.Skip("testdata/repo 无服务集合 define")
	}
	// 改名
	changes, err := m.RenameDefine(col.File, col.Define, col.Define+"-renamed")
	if err != nil {
		t.Fatalf("rename: %v", err)
	}
	for _, ch := range changes {
		if err := os.WriteFile(repo+"/"+ch.File, ch.New, 0644); err != nil {
			t.Fatal(err)
		}
	}
	m2 := mustLoad(t, repo)
	newID := col.File + "#" + col.Define + "-renamed"
	if _, err := m2.Collection(newID); err != nil {
		t.Fatalf("改名后集合找不到: %v", err)
	}
	// 替换 define（名字已改）
	snippet, err := m2.SourceSnippet(newID)
	if err != nil {
		t.Fatal(err)
	}
	changes2, err := m2.ReplaceSnippet(newID, snippet)
	if err != nil {
		t.Fatalf("replace 同名应通过: %v", err)
	}
	_ = changes2
	// 引用同步：新名字符串必须出现在 assembly 文件里
	data, _ := os.ReadFile(repo + "/" + col.File)
	if !strings.Contains(string(data), col.Define+"-renamed") {
		t.Errorf("定义文件没有新名")
	}
}
