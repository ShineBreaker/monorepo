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

// bootloaderID is the nested field of (bootloader (bootloader-configuration
// (bootloader …))) in the fixture repository.
const bootloaderID = "config.scm#define/%system/bootloader/bootloader-configuration/bootloader"

func TestBootloaderEnumField(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	i := m.fieldIndex(bootloaderID)
	if i < 0 {
		t.Fatalf("缺少 %q: %+v", bootloaderID, m.Fields)
	}
	f := m.Fields[i]
	if f.Type != Enum {
		t.Errorf("Type = %s, want enum", f.Type)
	}
	if len(f.Options) != len(bootloaderOptions) {
		t.Errorf("Options = %v", f.Options)
	}
	for _, want := range bootloaderOptions {
		if !containsString(f.Options, want) {
			t.Errorf("Options 缺少 %q: %v", want, f.Options)
		}
	}
	if f.Value != "grub-efi-bootloader" {
		t.Errorf("Value = %q", f.Value)
	}
	// The opaque outer field would let the interface replace the whole
	// bootloader-configuration with a string; with the shape known, only
	// the variable is offered.
	if j := m.fieldIndex("config.scm#define/%system/bootloader"); j >= 0 {
		t.Errorf("外层 bootloader 字段不该出现: %+v", m.Fields[j])
	}

	changes, err := m.SetField(bootloaderID, "grub-bootloader")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d", len(changes))
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "(bootloader grub-bootloader)") {
		t.Errorf("没有替换引导器:\n%s", got)
	}
	checkValidChange(t, changes[0])

	if _, err := m.SetField(bootloaderID, "grub-nonsense-bootloader"); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("枚举外的值 err = %v, want ErrValidation", err)
	}
}

// TestBootloaderOpaqueShapes keeps the outer field when the value is not
// a bootloader-configuration, or when the configuration names the
// bootloader by a variable the model cannot resolve to a symbol value.
func TestBootloaderOpaqueShapes(t *testing.T) {
	tests := []struct {
		name  string
		value string
	}{
		{"variable", "(bootloader %bootloader)"},
		{"missing setting", "(bootloader (bootloader-configuration (target \"/dev/sda\")))"},
		{"custom nested bootloader", "(bootloader (bootloader-configuration (bootloader (bootloader (inherit grub-efi-bootloader))) (targets (list \"/boot/efi\"))))"},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "opaque")
   `+tc.value+`))
%system
`)
			m := mustLoad(t, dir)
			if i := m.fieldIndex(bootloaderID); i >= 0 {
				t.Errorf("不该推断出嵌套字段: %+v", m.Fields[i])
			}
			i := m.fieldIndex("config.scm#define/%system/bootloader")
			if i < 0 {
				t.Fatalf("缺少外层 bootloader 字段: %+v", m.Fields)
			}
			if m.Fields[i].Type == Enum {
				t.Errorf("外层字段类型 = %s", m.Fields[i].Type)
			}
			if !m.Fields[i].Opaque {
				t.Errorf("外层 bootloader 字段 Opaque = false, want true")
			}
		})
	}
}

// TestBootloaderUnknownValueStaysSelectable keeps a channel's own
// bootloader (limine from rosenthal, say) in the options, first, so the
// user can leave it as it is.
func TestBootloaderUnknownValueStaysSelectable(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "limine")
   (bootloader (bootloader-configuration
                (bootloader limine-efi-removable-bootloader)))))
%system
`)
	m := mustLoad(t, dir)
	i := m.fieldIndex(bootloaderID)
	if i < 0 {
		t.Fatalf("缺少 %q: %+v", bootloaderID, m.Fields)
	}
	f := m.Fields[i]
	if f.Type != Enum || len(f.Options) != len(bootloaderOptions)+1 {
		t.Fatalf("field = %+v", f)
	}
	if f.Options[0] != "limine-efi-removable-bootloader" || f.Value != f.Options[0] {
		t.Errorf("options = %v", f.Options)
	}
	if _, err := m.SetField(bootloaderID, "limine-efi-removable-bootloader"); err != nil {
		t.Errorf("保留现值被拒: %v", err)
	}
}
