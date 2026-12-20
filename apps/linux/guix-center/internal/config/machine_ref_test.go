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

// machineRefField finds the field whose path ends with name, failing the
// test when the model has none. Machine references live on the machine
// board's settings (the operating-system fields) and on service
// configuration fields, so the search spans both.
func machineRefField(t *testing.T, m *Model, name string) *Field {
	t.Helper()
	for i := range m.Fields {
		f := &m.Fields[i]
		if len(f.Path) == 0 || f.Path[len(f.Path)-1] != name {
			continue
		}
		return f
	}
	t.Fatalf("字段 %s 不在模型里", name)
	return nil
}

// TestMachineRefRecognized reads both call forms: the key, whether it is
// required, and the optional default of machine-ref.
func TestMachineRefRecognized(t *testing.T) {
	m := mustLoad(t, machineRepo)
	tests := []struct {
		field    string
		key      string
		required bool
		def      string
	}{
		{"host-name", "host-name", true, ""},
		{"timezone", "timezone", false, "Asia/Shanghai"},
		{"locale", "locale", true, ""},
		{"kernel", "kernel", false, ""},
		{"http-proxy", "guix-http-proxy", false, ""},
		{"password-authentication?", "ssh-password?", true, ""},
	}
	for _, test := range tests {
		t.Run(test.field, func(t *testing.T) {
			f := machineRefField(t, m, test.field)
			ref := f.Machine
			if ref == nil {
				t.Fatalf("%s 没有识别成机器引用", test.field)
			}
			if ref.Key != test.key {
				t.Errorf("Key = %q, want %q", ref.Key, test.key)
			}
			if ref.Required != test.required {
				t.Errorf("Required = %v, want %v", ref.Required, test.required)
			}
			if ref.Default != test.def {
				t.Errorf("Default = %q, want %q", ref.Default, test.def)
			}
			if ref.File != "machines/redmi.scm" {
				t.Errorf("File = %q, want the archive file", ref.File)
			}
		})
	}
}

// TestMachineRefResolvesArchive shows the archive value in place of the
// reference: strings without their quotes, atoms as written, lists as an
// item count, and a missing key flagged instead of a value.
func TestMachineRefResolvesArchive(t *testing.T) {
	m := mustLoad(t, machineRepo)
	tests := []struct {
		field string
		value string
		kind  string
		count int
		found bool
		typ   ValueType
	}{
		{"host-name", "BrokenShine-Laptop", "string", 0, true, String},
		{"http-proxy", "http://127.0.0.1:7890", "string", 0, true, String},
		{"kernel", "linux-cachyos", "symbol", 0, true, String},
		{"password-authentication?", "#f", "bool", 0, true, Bool},
		{"kernel-arguments", `("kvm_intel.nested=1" "module_blacklist=xe")`, "list", 2, true, String},
		{"timezone", "", "", 0, false, String},
		{"locale", "", "", 0, false, String},
	}
	for _, test := range tests {
		t.Run(test.field, func(t *testing.T) {
			f := machineRefField(t, m, test.field)
			ref := f.Machine
			if ref == nil {
				t.Fatalf("%s 没有识别成机器引用", test.field)
			}
			if ref.Found != test.found {
				t.Errorf("Found = %v, want %v", ref.Found, test.found)
			}
			if ref.Kind != test.kind {
				t.Errorf("Kind = %q, want %q", ref.Kind, test.kind)
			}
			if ref.Count != test.count {
				t.Errorf("Count = %d, want %d", ref.Count, test.count)
			}
			if test.found && f.Value != test.value {
				t.Errorf("Value = %q, want %q", f.Value, test.value)
			}
			if test.found && f.Type != test.typ {
				t.Errorf("Type = %v, want %v", f.Type, test.typ)
			}
		})
	}
}

// TestMachineRefEditWritesArchive redirects the edit to the archive file,
// leaves the referencing file alone and keeps the pair's kind.
func TestMachineRefEditWritesArchive(t *testing.T) {
	m := mustLoad(t, machineRepo)
	tests := []struct {
		field string
		value string
		want  string
		read  string
	}{
		{"host-name", "test-host", `(host-name . "test-host")`, "test-host"},
		{"kernel", "linux-6.12", "(kernel . linux-6.12)", "linux-6.12"},
		{"password-authentication?", "#t", "(ssh-password? . #t)", "#t"},
		{"http-proxy", "http://127.0.0.1:7891", `(guix-http-proxy . "http://127.0.0.1:7891")`, "http://127.0.0.1:7891"},
	}
	for _, test := range tests {
		t.Run(test.field, func(t *testing.T) {
			f := machineRefField(t, m, test.field)
			before := string(m.Files["config.scm"].Data)
			changes, err := m.SetField(f.ID, test.value)
			if err != nil {
				t.Fatal(err)
			}
			if len(changes) != 1 {
				t.Fatalf("changes = %d, want 1", len(changes))
			}
			if changes[0].File != "machines/redmi.scm" {
				t.Errorf("Change.File = %q, want the archive file", changes[0].File)
			}
			if !strings.Contains(string(changes[0].New), test.want) {
				t.Errorf("档案没有写回 %s:\n%s", test.want, changes[0].New)
			}
			after := loadAfterChanges(t, machineRepo, changes)
			got := machineRefField(t, after, test.field)
			if got.Value != test.read {
				t.Errorf("回读 Value = %q, want %q", got.Value, test.read)
			}
			// 引用本身留在字段文件里：换值只动档案，消费点跟着档案走。
			if string(after.Files["config.scm"].Data) != before {
				t.Errorf("config.scm 里的机器引用被改动了:\n%s", after.Files["config.scm"].Data)
			}
		})
	}
}

// TestMachineRefMissingKeyReadOnly refuses to edit a key the archive does
// not hold: adding keys is a structural change that stays in the source.
func TestMachineRefMissingKeyReadOnly(t *testing.T) {
	m := mustLoad(t, machineRepo)
	for _, name := range []string{"locale", "timezone"} {
		f := machineRefField(t, m, name)
		_, err := m.SetField(f.ID, "x")
		if !errors.Is(err, errs.ErrNotFound) {
			t.Errorf("SetField(%s) = %v, want ErrNotFound", name, err)
		}
		if !strings.Contains(err.Error(), f.Machine.Key) {
			t.Errorf("错误没有点名缺的键: %v", err)
		}
	}
}

// TestMachineRefListReadOnly refuses to replace a list value whole: the
// structure inside it is edited in the source.
func TestMachineRefListReadOnly(t *testing.T) {
	m := mustLoad(t, machineRepo)
	f := machineRefField(t, m, "kernel-arguments")
	_, err := m.SetField(f.ID, "x")
	if !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetField = %v, want ErrUnsupportedShape", err)
	}
}

// TestMachineRefOtherFormsAreNotRefs keeps forms that only look like a
// machine reference out: a string key, a wrong argument count and ordinary
// values stay as they are.
func TestMachineRefOtherFormsAreNotRefs(t *testing.T) {
	m := mustLoad(t, writeMachineRefRepo(t))
	tests := []struct {
		field string
		ref   bool
	}{
		{"host-name", false}, // 键是字符串而不是引号符号
		{"timezone", false},  // 参数个数不对
		{"locale", false},    // 普通值
		{"kernel", true},     // 唯一的真引用
	}
	for _, test := range tests {
		t.Run(test.field, func(t *testing.T) {
			f := machineRefField(t, m, test.field)
			if (f.Machine != nil) != test.ref {
				t.Errorf("%s: Machine = %v, want reference %v", test.field, f.Machine, test.ref)
			}
		})
	}
}

// writeMachineRefRepo builds a repository whose fields cover the forms that
// must not count as machine references, next to one real reference.
func writeMachineRefRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "machines.scm"),
		`(define %machine-id "redmi")
(load (string-append (dirname (current-filename)) "/machines/" %machine-id ".scm"))
`)
	writeTestFile(t, filepath.Join(dir, "machines", "redmi.scm"),
		`(define %machine '((kernel . linux-cachyos)))
`)
	writeTestFile(t, filepath.Join(dir, "config.scm"),
		`(load "machines.scm")
(define %system
  (operating-system
   (host-name (machine-required "host-name"))
   (timezone (machine-ref 'a 'b 'c))
   (locale "zh_CN.utf8")
   (kernel (machine-ref 'kernel))))
%system
`)
	return dir
}

// TestMachineRefServiceFieldRedirect edits a machine reference that lives in
// a service configuration: the write goes to the archive, not to the
// service record.
func TestMachineRefServiceFieldRedirect(t *testing.T) {
	m := mustLoad(t, machineRepo)
	collID := "config.scm#%services"
	if _, err := m.Collection(collID); err != nil {
		t.Fatalf("%s: %v", collID, err)
	}
	changes, err := m.SetServiceField(collID, 1, "openssh-configuration", "password-authentication?", "#t")
	if err != nil {
		t.Fatal(err)
	}
	if changes[0].File != "machines/redmi.scm" {
		t.Errorf("Change.File = %q, want the archive file", changes[0].File)
	}
	if !strings.Contains(string(changes[0].New), "(ssh-password? . #t)") {
		t.Errorf("档案没有写回新值:\n%s", changes[0].New)
	}
}
