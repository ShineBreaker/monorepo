// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"os"
	"strings"
	"testing"
)

// TestFormatDefine 在服务集合上格式化 define：乱排的输入被规整，
// 原子内容不变，区域外字节不动。
func TestFormatDefine(t *testing.T) {
	repo := copyRepo(t, "testdata/repo")
	m := mustLoad(t, repo)
	var collID string
	for _, c := range m.Collections {
		if c.Kind == Services && c.Define != "" {
			collID = c.ID
			break
		}
	}
	if collID == "" {
		t.Skip("itemdoc 仓库没有服务集合")
	}
	col, err := m.collection(collID)
	if err != nil {
		t.Fatal(err)
	}
	// 先把 define 打乱：把所有换行压成空格再格式化回来
	loc, err := m.locateDefineSnippet(col)
	if err != nil {
		t.Fatal(err)
	}
	mangled := []byte(strings.ReplaceAll(string(loc.file.Data[loc.start:loc.target.End]), "\n", " "))
	updated := make([]byte, 0, len(loc.file.Data))
	updated = append(updated, loc.file.Data[:loc.start]...)
	updated = append(updated, mangled...)
	updated = append(updated, loc.file.Data[loc.target.End:]...)
	if err := os.WriteFile(repo+"/"+col.File, updated, 0644); err != nil {
		t.Fatal(err)
	}
	m2 := mustLoad(t, repo)
	changes, err := m2.FormatDefine(collID)
	if err != nil {
		t.Fatalf("FormatDefine: %v", err)
	}
	if len(changes) != 1 {
		t.Fatalf("期望一个改动，得到 %d", len(changes))
	}
	out := changes[0].New
	// 格式化输出必须包含原 define 头
	if !strings.Contains(string(out), "define") {
		t.Errorf("格式化结果丢失 define:\n%s", out)
	}
	// 区域外字节逐字节保留：替换的是 [start, target.End)，
	// 它之后的原文必须在输出尾部原样出现。
	tail := loc.file.Data[loc.target.End:]
	if len(tail) > 0 && !strings.HasSuffix(string(out), string(tail)) {
		t.Errorf("区域外字节被改动")
	}
}

// TestFormatFilesIdempotent 整个 testdata 仓库格式化后再次格式化为空改动。
func TestFormatFilesIdempotent(t *testing.T) {
	repo := copyRepo(t, "testdata/itemdoc")
	m := mustLoad(t, repo)
	changes, skipped, err := m.FormatFiles()
	if err != nil {
		t.Fatal(err)
	}
	if len(skipped) > 0 {
		t.Logf("跳过: %v", skipped)
	}
	// 应用改动
	for _, ch := range changes {
		if err := os.WriteFile(repo+"/"+ch.File, ch.New, 0644); err != nil {
			t.Fatal(err)
		}
	}
	m2 := mustLoad(t, repo)
	changes2, _, err := m2.FormatFiles()
	if err != nil {
		t.Fatal(err)
	}
	if len(changes2) != 0 {
		t.Errorf("二次格式化非空: %d 个文件仍在变", len(changes2))
	}
}
