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

const (
	firmwareID   = "config.scm#define/%system/firmware"
	kernelID     = "config.scm#define/%system/kernel"
	kernelArgsID = "config.scm#define/%system/kernel-arguments"
	hostNameID   = "config.scm#define/%system/host-name"
)

// symbolListConfig is a system whose firmware and kernel carry the shapes
// the list task is about.
const symbolListConfig = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "symbols")
   (kernel linux)
   (kernel-arguments (list "quiet"))
   (firmware (list linux-firmware some-firmware))))
%system
`

func loadConfigSource(t *testing.T, src string) *Model {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), src)
	return mustLoad(t, dir)
}

func fieldByID(t *testing.T, m *Model, id string) Field {
	t.Helper()
	i := m.fieldIndex(id)
	if i < 0 {
		t.Fatalf("缺少字段 %q: %+v", id, m.Fields)
	}
	return m.Fields[i]
}

func TestSymbolListField(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	f := fieldByID(t, m, firmwareID)
	if f.Type != SymbolList {
		t.Fatalf("Type = %s, want symbol-list", f.Type)
	}
	if f.Value != "linux-firmware" {
		t.Errorf("Value = %q, want linux-firmware", f.Value)
	}

	changes, err := m.SetField(firmwareID, "linux-firmware\nother")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d", len(changes))
	}
	if !strings.Contains(string(changes[0].New), "(firmware (list linux-firmware other))") {
		t.Errorf("符号列表没有按 (list …) 渲染:\n%s", changes[0].New)
	}
	checkValidChange(t, changes[0])

	// Round-trip: the edited file reads back the two symbols.
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), string(changes[0].New))
	after := fieldByID(t, mustLoad(t, dir), firmwareID)
	if after.Type != SymbolList || after.Value != "linux-firmware\nother" {
		t.Errorf("回读 field = %+v", after)
	}
}

// TestSymbolListTwoSymbols reads the value of a (list a b) firmware the
// way the interface does, one symbol per line, and edits it in place.
func TestSymbolListTwoSymbols(t *testing.T) {
	m := loadConfigSource(t, symbolListConfig)
	f := fieldByID(t, m, firmwareID)
	if f.Type != SymbolList {
		t.Fatalf("Type = %s, want symbol-list", f.Type)
	}
	if f.Value != "linux-firmware\nsome-firmware" {
		t.Errorf("Value = %q, want two lines", f.Value)
	}
	changes, err := m.SetField(firmwareID, "linux-firmware\nother")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(firmware (list linux-firmware other)))") {
		t.Errorf("替换后的符号列表不对:\n%s", changes[0].New)
	}
	checkValidChange(t, changes[0])
}

func TestQuotedSymbolListField(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "quoted")
   (firmware '(linux-firmware))))
%system
`)
	f := fieldByID(t, m, firmwareID)
	if f.Type != SymbolList || f.Value != "linux-firmware" {
		t.Fatalf("field = %+v", f)
	}
	changes, err := m.SetField(firmwareID, "linux-firmware, other")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(firmware (list linux-firmware other))") {
		t.Errorf("引号列表设置后的值不对:\n%s", changes[0].New)
	}
	checkValidChange(t, changes[0])
}

// TestMixedListFallsBack keeps a list that mixes symbols with strings or
// numbers out of symbol-list: it is not a list of symbols, so the value
// stays whatever it was before, a string.
func TestMixedListFallsBack(t *testing.T) {
	tests := []struct {
		name  string
		value string
		want  ValueType
	}{
		{"string and symbol", `(list "a" b)`, String},
		{"symbol and number", `(list a 1)`, String},
		{"all strings", `(list "a" "b")`, StringList},
		{"quoted mixed", `'(a "b")`, String},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "mixed")
   (firmware `+tc.value+`)))
%system
`)
			f := fieldByID(t, m, firmwareID)
			if f.Type != tc.want {
				t.Errorf("%s 的类型 = %s, want %s", tc.value, f.Type, tc.want)
			}
		})
	}
}

func TestKernelEnumField(t *testing.T) {
	m := loadConfigSource(t, symbolListConfig)
	f := fieldByID(t, m, kernelID)
	if f.Type != Enum {
		t.Fatalf("Type = %s, want enum", f.Type)
	}
	if len(f.Options) != 0 {
		t.Errorf("Options = %v, 界面层动态填，模型留空", f.Options)
	}
	if f.Value != "linux" {
		t.Errorf("Value = %q", f.Value)
	}

	changes, err := m.SetField(kernelID, "linux-libre")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(kernel linux-libre)") {
		t.Errorf("枚举符号没有替换:\n%s", changes[0].New)
	}
	checkValidChange(t, changes[0])

	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), string(changes[0].New))
	after := fieldByID(t, mustLoad(t, dir), kernelID)
	if after.Type != Enum || after.Value != "linux-libre" {
		t.Errorf("回读 field = %+v", after)
	}
}

// TestKernelNonSymbolStaysString keeps a kernel named by a non-symbol
// value out of the enum: an option list cannot be offered for it.
func TestKernelNonSymbolStaysString(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "kernel")
   (kernel "linux")))
%system
`)
	if f := fieldByID(t, m, kernelID); f.Type != String {
		t.Errorf("Type = %s, want string", f.Type)
	}
}

func TestAppendValueRefused(t *testing.T) {
	tests := []struct {
		name string
		head string
		args string
	}{
		{"append", "append", `%default-kernel-arguments (list "a")`},
		{"cons", "cons", `"a" %default-kernel-arguments`},
		{"cons*", "cons*", `"a" "b" %default-kernel-arguments`},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "append")
   (kernel-arguments (`+tc.head+` `+tc.args+`))))
%system
`)
			if _, err := m.SetField(kernelArgsID, "quiet"); !errors.Is(err, errs.ErrUnsupportedShape) {
				t.Fatalf("SetField err = %v, want ErrUnsupportedShape", err)
			}
			// Every other field of the same file stays editable.
			if _, err := m.SetField(hostNameID, "renamed"); err != nil {
				t.Errorf("host-name 被误拒: %v", err)
			}
		})
	}
}

// TestSymbolListRejectsNonSymbol keeps a value that would not parse as
// symbols out of the list.
func TestSymbolListRejectsNonSymbol(t *testing.T) {
	m := loadConfigSource(t, symbolListConfig)
	for _, value := range []string{"linux-firmware\n\"q\"", "linux-firmware\na b"} {
		if _, err := m.SetField(firmwareID, value); !errors.Is(err, errs.ErrValidation) {
			t.Errorf("SetField(%q) err = %v, want ErrValidation", value, err)
		}
	}
}

// TestStringListStillQuoted keeps the string-list rendering apart from
// the symbol one.
func TestStringListStillQuoted(t *testing.T) {
	m := loadConfigSource(t, symbolListConfig)
	f := fieldByID(t, m, kernelArgsID)
	if f.Type != StringList {
		t.Fatalf("Type = %s, want string-list", f.Type)
	}
	changes, err := m.SetField(kernelArgsID, "quiet\nsplash")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), `(kernel-arguments (list "quiet" "splash"))`) {
		t.Errorf("字符串列表设置后的值不对:\n%s", changes[0].New)
	}
}

// TestCompoundAndNestedFieldsStayOpaque verifies that customized package
// expressions, nested record lists (e.g. ntp-configuration servers), and
// inherited compound expressions are marked Opaque instead of falling back
// to editable string fields (which would quote and corrupt Scheme forms).
func TestCompoundAndNestedFieldsStayOpaque(t *testing.T) {
	src := `(use-modules (gnu))

(define %base-services-custom
  (modify-services %desktop-services
    (ntp-service-type config =>
      (ntp-configuration
       (inherit config)
       (servers (list (ntp-server (type 'pool) (address "cn.pool.ntp.org"))
                      (ntp-server (type 'pool) (address "ntp.aliyun.com"))))))
    (elogind-service-type config =>
      (elogind-configuration
       (inherit config)
       (handle-power-key 'lock)
       (hibernate-mode (list "shutdown"))))))

(define %base-os
  (operating-system
   (host-name "base")
   (kernel (package
             (inherit linux-cachyos)
             (properties
               (acons 'base-initrd-modules
                      '(("x86_64-linux" . ()))
                      (package-properties linux-cachyos)))))
   (bootloader (bootloader-configuration
                 (bootloader (bootloader (inherit grub-efi-bootloader)))
                 (targets (list "/boot/efi"))))
   (services %base-services-custom)))

(define %system
  (operating-system
   (inherit %base-os)
   (host-name "laptop")))

%system
`
	m := loadConfigSource(t, src)

	// Inherited custom kernel must stay Opaque (not Enum, not clobbered to false).
	kernel := fieldByID(t, m, "config.scm#define/%base-os/kernel")
	if !kernel.Opaque || kernel.Type == Enum {
		t.Errorf("custom kernel: Type=%s Opaque=%v, want String+Opaque", kernel.Type, kernel.Opaque)
	}
	if _, err := m.SetField(kernel.ID, "linux"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetField on custom kernel err = %v, want ErrUnsupportedShape", err)
	}
	if changes, err := m.ReplaceFieldSnippet(kernel.ID, "linux-libre"); err != nil {
		t.Errorf("ReplaceFieldSnippet on custom kernel: %v", err)
	} else {
		checkValidChange(t, changes[0])
	}

	// Custom bootloader-configuration without a bare symbol must stay Opaque.
	boot := fieldByID(t, m, "config.scm#define/%base-os/bootloader")
	if !boot.Opaque || boot.Type == Enum {
		t.Errorf("custom bootloader: Type=%s Opaque=%v, want String+Opaque", boot.Type, boot.Opaque)
	}

	// Nested record list (list (ntp-server ...)) must be Opaque, while sibling
	// quoted symbol ('lock) and plain string list stay editable.
	var servers, powerKey, hibMode *Field
	for i := range m.Fields {
		f := &m.Fields[i]
		switch f.Title {
		case "servers":
			servers = f
		case "handle-power-key":
			powerKey = f
		case "hibernate-mode":
			hibMode = f
		}
	}
	if servers == nil {
		t.Fatalf("missing servers field: %+v", m.Fields)
	}
	if !servers.Opaque {
		t.Errorf("servers (list (ntp-server ...)) Opaque = false, want true")
	}
	if _, err := m.SetField(servers.ID, "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetField on servers err = %v, want ErrUnsupportedShape", err)
	}
	if changes, err := m.ReplaceFieldSnippet(servers.ID, "(list (ntp-server (type 'pool) (address \"pool.ntp.org\")))"); err != nil {
		t.Errorf("ReplaceFieldSnippet on servers: %v", err)
	} else {
		checkValidChange(t, changes[0])
	}
	if powerKey == nil || powerKey.Opaque || powerKey.Type != String || powerKey.Value != "lock" {
		t.Errorf("quoted symbol handle-power-key should stay editable scalar: %+v", powerKey)
	}
	if hibMode == nil || hibMode.Opaque || hibMode.Type != StringList {
		t.Errorf("string list hibernate-mode should stay editable StringList: %+v", hibMode)
	}
}
