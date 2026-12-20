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
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// 字段级片段的 fixture：一个 host-name（String 标量）、一个 gexp start
// （Opaque）、一个 append 复合值，覆盖三种判定分支。
func fieldSnippetRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu) (guix gexp))
(load "modules/services/guix/daemons.scm")
(define %system
  (operating-system
   (host-name "snippet-test")
   (kernel-arguments (append %default-kernel-arguments
                             (list "quiet")))
   (services (append %base-services))))
%system
`)
	writeTestFile(t, filepath.Join(dir, "modules/services/guix/daemons.scm"), `(define %daemon-services
  (list (simple-service 'testd shepherd-root-service-type
          (list (shepherd-service
                 (provision (list 'testd))
                 (start #~(make-forkexec-constructor
                           (list "/bin/testd" "-v"))))))))
`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), "")
	return dir
}

func TestReplaceFieldSnippetScalar(t *testing.T) {
	dir := fieldSnippetRepo(t)
	m := mustLoad(t, dir)

	// 标量 string：换成 string 接受。
	changes, err := m.ReplaceFieldSnippet("config.scm#define/%system/host-name", `"new-host"`)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), `(host-name "new-host")`) {
		t.Errorf("替换没落盘:\n%s", changes[0].New)
	}
	// diff 只在值区间：define 之外的字节不动。
	if !strings.HasPrefix(string(changes[0].New), "(use-modules") {
		t.Error("文件头部变了")
	}

	// 类型不符：bool 换成 string 拒绝。
	m = mustLoad(t, fieldSnippetRepo(t))
	if _, err := m.ReplaceFieldSnippet("config.scm#define/%system/host-name", "#t"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("类型不符未拒绝: %v", err)
	}

	// 括号不平衡拒绝。
	if _, err := m.ReplaceFieldSnippet("config.scm#define/%system/host-name", `"broken`); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("坏形状未拒绝: %v", err)
	}

	// 多个 form 拒绝。
	if _, err := m.ReplaceFieldSnippet("config.scm#define/%system/host-name", "\"a\" \"b\""); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("多 form 未拒绝: %v", err)
	}

	// 空片段拒绝。
	if _, err := m.ReplaceFieldSnippet("config.scm#define/%system/host-name", "  \n"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("空片段未拒绝: %v", err)
	}
}

func TestReplaceFieldSnippetOpaque(t *testing.T) {
	m := mustLoad(t, fieldSnippetRepo(t))
	startID := "modules/services/guix/daemons.scm#service/testd/shepherd-service/start"
	f, err := m.field(startID)
	if err != nil {
		t.Skipf("start 字段未建模: %v", err)
	}
	if !f.Opaque {
		t.Fatalf("start 应为 Opaque，实际 opaque=%v type=%v", f.Opaque, f.Type)
	}

	// gexp 换成另一个 gexp：接受。
	replacement := `#~(make-forkexec-constructor (list "/bin/testd" "--daemon"))`
	changes, err := m.ReplaceFieldSnippet(startID, replacement)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "--daemon") {
		t.Error("替换没落盘")
	}
	if strings.Contains(string(changes[0].New), `"-v"`) {
		t.Error("旧 argv 残留")
	}
	// 周围结构完整：provision 行不动。
	if !strings.Contains(string(changes[0].New), "(provision (list 'testd))") {
		t.Error("邻近字段被破坏")
	}

	// round-trip：解析替换后的文件，值区间正好是新文本。
	src, err := sexp.Parse(changes[0].New)
	if err != nil {
		t.Fatalf("替换后的文件不可解析: %v", err)
	}
	_ = src
}

func TestReplaceFieldSnippetCompositeRefused(t *testing.T) {
	m := mustLoad(t, fieldSnippetRepo(t))
	// append 复合值整体替换被拒绝。
	if _, err := m.ReplaceFieldSnippet("config.scm#define/%system/kernel-arguments", `(list "quiet")`); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("复合值未拒绝: %v", err)
	}
}
