// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

func forkexecStartField(t *testing.T, m *Model) *Field {
	t.Helper()
	for i := range m.Fields {
		f := &m.Fields[i]
		if len(f.Path) > 0 && f.Path[len(f.Path)-1] == "start" && f.Argv != nil {
			return f
		}
	}
	t.Fatalf("没有解析出 forkexec start 字段: %+v", m.Fields)
	return nil
}

// TestForkexecArgvReadsGexpList reads the converged G4 shape: the
// constructor's (list #$@(list …)) argument flattens to program plus args,
// with only string literals writable.
func TestForkexecArgvReadsGexpList(t *testing.T) {
	m := mustLoad(t, "testdata/forkexec")
	f := forkexecStartField(t, m)
	if !f.Opaque {
		t.Error("start 字段应保持 Opaque，由 Argv 视图接管")
	}
	argv := f.Argv
	if argv.Program.Text != "demo-pkg/bin/demo" || argv.Program.Kind != "file-append" || argv.Program.Editable {
		t.Errorf("program = %+v", argv.Program)
	}
	if len(argv.Args) != 3 {
		t.Fatalf("args = %+v", argv.Args)
	}
	wantText := []string{"--verbose", "demo.scm", "mode=fast"}
	wantKind := []string{"string", "local-file", "string"}
	wantEdit := []bool{true, false, true}
	for i := range wantText {
		arg := argv.Args[i]
		if arg.Text != wantText[i] || arg.Kind != wantKind[i] || arg.Editable != wantEdit[i] {
			t.Errorf("arg %d = %+v", i, arg)
		}
	}
}

// TestForkexecArgEdit rewrites a string inside the gexp and reads it back
// after a reload.
func TestForkexecArgEdit(t *testing.T) {
	m := mustLoad(t, "testdata/forkexec")
	f := forkexecStartField(t, m)
	changes, err := m.SetForkexecArg(f.ID, 0, "--debug")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `"--debug"`) || strings.Contains(got, `"--verbose"`) {
		t.Errorf("argv not rewritten:\n%s", got)
	}
	checkValidChange(t, changes[0])
	after := loadAfterChanges(t, "testdata/forkexec", changes)
	again := forkexecStartField(t, after)
	if again.Argv.Args[0].Text != "--debug" {
		t.Errorf("回读 arg = %+v", again.Argv.Args[0])
	}
	if _, err := m.SetForkexecArg(f.ID, 1, "other.scm"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("local-file 参数错误 = %v", err)
	}
	if _, err := m.SetForkexecArg(f.ID, 9, "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界参数错误 = %v", err)
	}
}

// TestForkexecArgComplexProgramStaysOpaque keeps a computed program
// fail-closed.
func TestForkexecArgComplexProgramStaysOpaque(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu services shepherd))
(define %x
  (list (simple-service 'x shepherd-root-service-type
          (list (shepherd-service
                 (provision (list 'x))
                 (start #~(make-forkexec-constructor
                           (string-append "/a" "/b")
                           "--flag"))
                 (stop #~(make-kill-destructor)))))))
`)
	for i := range m.Fields {
		f := &m.Fields[i]
		if len(f.Path) > 0 && f.Path[len(f.Path)-1] == "start" {
			if f.Argv != nil {
				t.Errorf("复杂程序应保持 Opaque: %+v", f.Argv)
			}
			return
		}
	}
	t.Fatal("没有 start 字段")
}

// TestForkexecArgDirectPositional reads the other accepted constructor
// shape, where the program is the first positional argument.
func TestForkexecArgDirectPositional(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu services shepherd))
(define %x
  (list (simple-service 'x shepherd-root-service-type
          (list (shepherd-service
                 (provision (list 'x))
                 (start #~(make-forkexec-constructor
                           (file-append demo "/bin/demo")
                           "--flag"
                           "mode=fast"
                           #:log-file "/var/log/x.log"))
                 (stop #~(make-kill-destructor)))))))
`)
	f := forkexecStartField(t, m)
	if len(f.Argv.Args) != 2 || f.Argv.Args[0].Text != "--flag" || !f.Argv.Args[1].Editable {
		t.Errorf("direct argv = %+v", f.Argv)
	}
}
