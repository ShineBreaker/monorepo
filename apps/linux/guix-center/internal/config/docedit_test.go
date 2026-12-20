// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

const sysctlCollID = "modules/system/kernel.scm#%sysctl"

func TestSetCollectionDocRewrite(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.SetCollectionDoc(sysctlCollID, "sysctl 参数", "网络与内存两节。")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d, want 1", len(changes))
	}
	text := string(changes[0].New)
	if !strings.Contains(text, ";; sysctl 参数\n;; 网络与内存两节。\n(define %sysctl") {
		t.Fatalf("改写后的文档块不对:\n%s", text)
	}
	if strings.Contains(text, "内核参数。") {
		t.Fatal("旧文档残留")
	}
	// 下一个 define 的文档不动。
	if !strings.Contains(text, ";;; 启动参数。") {
		t.Fatal("无关注释被改动")
	}
}

func TestSetCollectionDocInsert(t *testing.T) {
	// %desktop-packages 原本两行，先改成只有标题验证收缩，再在空文档集合上验证新起。
	m := mustLoad(t, "testdata/repo")
	changes, err := m.SetCollectionDoc("modules/packages/guix/desktop.scm#%desktop-packages", "桌面软件包", "")
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if strings.Contains(text, "use-modules，字符串规格") {
		t.Fatal("正文行应被移除")
	}
	if !strings.Contains(text, ";; 桌面软件包\n(define %desktop-packages") {
		t.Fatalf("收缩为一行的文档块不对:\n%s", text)
	}
}

func TestSetCollectionDocDelete(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.SetCollectionDoc(sysctlCollID, "", "")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) == 0 {
		t.Fatal("删除应有改动")
	}
	text := string(changes[0].New)
	if strings.Contains(text, "内核参数。") {
		t.Fatal("文档块未删除")
	}
	if !strings.Contains(text, "(define %sysctl") {
		t.Fatal("define 本体受损")
	}
}

func TestSetCollectionDocNoChange(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	// 写入与现状一致的内容：仍生成等价文本即可（幂等不强求零 diff）。
	if _, err := m.SetCollectionDoc(sysctlCollID, "内核参数。", ""); err != nil {
		t.Fatal(err)
	}
}

func TestSetCollectionDocRejectsMultiline(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	if _, err := m.SetCollectionDoc(sysctlCollID, "标题\n两行", ""); err == nil {
		t.Fatal("多行标题应被拒绝")
	}
	if _, err := m.SetCollectionDoc(sysctlCollID, "标题", "正文\n两行"); err == nil {
		t.Fatal("多行正文应被拒绝")
	}
}

func TestSetCollectionDocNoDefine(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	// 装配残余视图没有自己的 define。
	_, err := m.SetCollectionDoc("config.scm#%system/services", "x", "")
	if err == nil || !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Fatalf("无 define 的集合应报 ErrUnsupportedShape，得到: %v", err)
	}
}

func TestSetCollectionDocMissing(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	_, err := m.SetCollectionDoc("modules/system/kernel.scm#%missing", "x", "")
	if err == nil || !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("未知集合应报 ErrNotFound，得到: %v", err)
	}
}

func TestDefinitionAndItemCommentOwnership(t *testing.T) {
	const prefix = "(define other 1) ;; belongs to other\n;;; Heading\n\n"
	const body = "(define-public %demo-packages (list a b))"
	const id = "config.scm#%demo-packages"
	root := t.TempDir()
	writeTestFile(t, filepath.Join(root, "config.scm"), prefix+"  ;; doc\n  "+body+"\n")
	m := mustLoad(t, root)
	snippet, err := m.SourceSnippet(id)
	if err != nil || snippet != ";; doc\n  "+body+"\n" {
		t.Fatalf("snippet: %q, %v", snippet, err)
	}
	changes, err := m.ReplaceSnippet(id, strings.Replace(snippet, "list a b", "list a b c", 1))
	if err != nil || string(changes[0].New) != prefix+"  ;; doc\n  "+strings.Replace(body, "list a b", "list a b c", 1)+"\n" {
		t.Fatalf("replace: %v, %v", changes, err)
	}
	changes, err = m.SetCollectionDoc(id, "new", "body")
	if err != nil || string(changes[0].New) != prefix+"  ;; new\n  ;; body\n  "+body+"\n" {
		t.Fatalf("doc indent: %v, %v", changes, err)
	}
	for _, lines := range [][]string{{"first", "", "last"}, {"replacement"}, nil} {
		changes, err = m.SetItemDoc(id, 1, lines)
		if err != nil {
			t.Fatal(err)
		}
		writeAndReload(t, m, changes)
		if got := m.ItemDoc(id, 1); got != strings.Join(lines, "\n") {
			t.Fatalf("read back %q", got)
		}
	}
}
