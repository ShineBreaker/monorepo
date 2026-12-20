// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// TestRenameDefine rewrites the define and every resolved reference across
// files, leaves a let-bound shadow alone, leaves comment prose alone, and
// keeps quoted/quasiquoted/gexp data untouched.
func TestRenameDefine(t *testing.T) {
	m := mustLoad(t, "testdata/rename")
	changes, err := m.RenameDefine("modules/system/web.scm", "%web-services", "%frontend-services")
	if err != nil {
		t.Fatal(err)
	}
	after := loadAfterChanges(t, "testdata/rename", changes)

	if _, err := after.Collection("modules/system/web.scm#%web-services"); err == nil {
		t.Error("old collection still exists")
	}
	renamed, err := after.Collection("modules/system/web.scm#%frontend-services")
	if err != nil {
		t.Fatalf("new collection missing: %v", err)
	}
	if renamed.Descriptor != "web" {
		t.Errorf("descriptor = %q, want web (说明书引用没有跟着改)", renamed.Descriptor)
	}
	for _, issue := range after.Issues {
		t.Errorf("reload issue: %s: %s", issue.File, issue.Message)
	}
	assembly := string(after.Files["modules/system/assembly.scm"].Data)
	if !strings.Contains(assembly, "(append %frontend-services %other-services)") {
		t.Errorf("assembly reference not renamed:\n%s", assembly)
	}
	if !strings.Contains(assembly, "(let ((%web-services %other-services))") || !strings.Contains(assembly, "\n    %web-services)") {
		t.Errorf("let-bound shadow was rewritten:\n%s", assembly)
	}
	config := string(after.Files["config.scm"].Data)
	if !strings.Contains(config, "(append %frontend-services %other-services)") {
		t.Errorf("environment reference not renamed:\n%s", config)
	}
	if !strings.Contains(string(after.Files["modules/system/web.scm"].Data), "旧名") {
		t.Error("comment was rewritten")
	}
	// Quoted data, quasiquote data and gexp template symbols are not host
	// references; only the , unquote and #$ ungexp inside them follow.
	quoted := string(after.Files["modules/system/quoted.scm"].Data)
	for _, want := range []string{
		"(list '%web-services",
		"`(%web-services ,%frontend-services)",
		"#~(list %web-services #$%frontend-services)",
		"(let ((%web-services 1)) %web-services)",
	} {
		if !strings.Contains(quoted, want) {
			t.Errorf("quoted fixture lost %q:\n%s", want, quoted)
		}
	}
	if !strings.HasSuffix(strings.TrimSpace(quoted), "%frontend-services))") {
		t.Errorf("final code reference not renamed:\n%s", quoted)
	}
	descriptor := ""
	unused := false
	for _, change := range changes {
		if change.File == "guix-center/modules/web/module.scm" {
			descriptor = string(change.New)
		}
		if change.File == "unused.scm" {
			unused = true
			text := string(change.New)
			if !strings.Contains(text, "(define %unused-reference %frontend-services)") {
				t.Errorf("unloaded reference not renamed:\n%s", text)
			}
			if !strings.Contains(text, "(define %unused-quoted '%web-services)") {
				t.Errorf("quoted datum in an unloaded file was rewritten:\n%s", text)
			}
		}
	}
	if descriptor == "" {
		t.Fatalf("descriptor file was not rewritten: %+v", changes)
	}
	if !strings.Contains(descriptor, "(define '%frontend-services)") || strings.Contains(descriptor, "(define '%web-services)") {
		t.Errorf("descriptor define entry not renamed:\n%s", descriptor)
	}
	if !unused {
		t.Error("unloaded .scm file was not scanned")
	}
	foundSummary := false
	for _, change := range changes {
		if strings.Contains(change.Summary, "注释提及 1 处未改") {
			foundSummary = true
		}
	}
	if !foundSummary {
		t.Errorf("no change reports the comment mention: %+v", changes)
	}
}

// TestRenameDefineSkipsBrokenFile keeps one malformed .scm from blocking the
// whole rename: the file is reported in Skipped and every other reference is
// still rewritten.
func TestRenameDefineSkipsBrokenFile(t *testing.T) {
	m := mustLoad(t, "testdata/rename")
	report, err := m.RenameDefineReport("modules/system/web.scm", "%web-services", "%frontend-services")
	if err != nil {
		t.Fatal(err)
	}
	if len(report.Skipped) != 1 || report.Skipped[0].File != "broken.scm" {
		t.Fatalf("Skipped = %+v, want broken.scm", report.Skipped)
	}
	if report.Skipped[0].Reason == "" {
		t.Error("skipped file has no reason")
	}
	for _, change := range report.Changes {
		if change.File == "broken.scm" {
			t.Errorf("broken file produced a change: %+v", change)
		}
	}
	if report.References == 0 || report.Comments == 0 {
		t.Errorf("report counts = refs %d comments %d", report.References, report.Comments)
	}
}

// TestRenameDefineRequiresColumnZero refuses to rewrite a top-level define
// that does not follow the column-0 layout discipline.
func TestRenameDefineRequiresColumnZero(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, dir+"/config.scm", `(use-modules (gnu))
  (define %a-services
    (list (service a-service-type)))
`)
	m := mustLoad(t, dir)
	if _, err := m.RenameDefine("config.scm", "%a-services", "%b-services"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("indented define rename err = %v, want ErrUnsupportedShape", err)
	}
}

// TestRenameDefineRejectsCollision keeps a rename from making two defines
// share a name.
func TestRenameDefineRejectsCollision(t *testing.T) {
	m := mustLoad(t, "testdata/rename")
	if _, err := m.RenameDefine("modules/system/web.scm", "%web-services", "%other-services"); err == nil {
		t.Error("rename onto an existing define should fail")
	}
	if _, err := m.RenameDefine("modules/system/web.scm", "%missing", "%x"); err == nil {
		t.Error("rename of a missing define should fail")
	}
}

func TestRenameReadsOnlyRepositorySources(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(define old 1)")
	outside := filepath.Join(t.TempDir(), "other.scm")
	writeTestFile(t, outside, "(define new 2)")
	if err := os.Symlink(outside, filepath.Join(dir, "external.scm")); err != nil {
		t.Fatal(err)
	}
	m := mustLoad(t, dir)
	report, err := m.RenameDefineReport("config.scm", "old", "new")
	if err != nil || len(report.Changes) != 1 || len(report.Skipped) != 1 || report.Skipped[0].File != "external.scm" {
		t.Fatalf("rename report %+v, error %v", report, err)
	}
}

func TestRenamePreservesLexicalScope(t *testing.T) {
	tests := []struct{ input, want string }{
		{"#(old)", "#(old)"},
		{"(let ((old 1) (x old)) old)", "(let ((old 1) (x next)) old)"},
		{"(let* ((old 1) (x old)) old)", "(let* ((old 1) (x old)) old)"},
		{"(letrec ((x (lambda () old)) (old 1)) old)", "(letrec ((x (lambda () old)) (old 1)) old)"},
		{"(letrec* ((x (lambda () old)) (old 1)) old)", "(letrec* ((x (lambda () old)) (old 1)) old)"},
		{"(let old ((v old)) (old v))", "(let old ((v next)) (old v))"},
		{"(do ((v old old) (old 0)) ((zero? old) old))", "(do ((v next old) (old 0)) ((zero? old) old))"},
		{"(guard (old (#t old)) old)", "(guard (old (#t old)) next)"},
		{"(guard (e (#t old)) old)", "(guard (e (#t next)) next)"},
		{"`#(old ,old `(,old ,,old))", "`#(old ,next `(,old ,,next))"},
		{"(let) (lambda) (let loop) (do) (guard) (do (v))", "(let) (lambda) (let loop) (do) (guard) (do (v))"},
	}
	for _, tc := range tests {
		t.Run(tc.input, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), "(define old 1)\n"+tc.input)
			m := mustLoad(t, dir)
			changes, err := m.RenameDefine("config.scm", "old", "next")
			if err != nil || len(changes) != 1 {
				t.Fatalf("changes %v, error %v", changes, err)
			}
			if got := string(changes[0].New); got != "(define next 1)\n"+tc.want {
				t.Errorf("renamed source %q", got)
			}
		})
	}
}

func TestRenameRefusesToCaptureReference(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(define old 1)\n(let ((next 2)) old)")
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("config.scm", "old", "next")
	if !errors.Is(err, errs.ErrValidation) || len(changes) != 0 {
		t.Fatalf("changes %v, error %v", changes, err)
	}
}
