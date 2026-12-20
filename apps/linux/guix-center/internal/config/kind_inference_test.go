// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"strings"
	"testing"
)

const kindRepo = "testdata/kind-inference"

// TestKindAnchors pins the kind of the three list shapes a migrated
// repository offers: the kernel arguments of an (append …), the firmware
// symbols of a (list …), and a real specifications->packages anchor. Only
// the last one is a package collection.
func TestKindAnchors(t *testing.T) {
	m := mustLoad(t, kindRepo)
	tests := []struct {
		id    string
		kind  Kind
		items []string
	}{
		{
			// The (string-append …) element and the external
			// %default-kernel-arguments stay out: they are not data.
			id:    "lib/kernel.scm#%system-kernel-arguments",
			kind:  Strings,
			items: []string{"kvm.ignore_msrs=1", "loglevel=0", "nowatchdog", "quiet"},
		},
		{
			id:    "lib/kernel.scm#%system-firmware",
			kind:  Strings,
			items: []string{"bluez-firmware", "linux-firmware", "ovmf-x86-64", "sof-firmware"},
		},
		{
			id:    "modules/packages/base.scm#%system-packages",
			kind:  Packages,
			items: []string{"bash", "coreutils", "ripgrep"},
		},
	}
	for _, tc := range tests {
		c, err := m.Collection(tc.id)
		if err != nil {
			t.Errorf("Collection(%q): %v", tc.id, err)
			continue
		}
		if c.Kind != tc.kind {
			t.Errorf("%s kind = %s, want %s", tc.id, c.Kind, tc.kind)
		}
		if got := packageValues(c); !equalStrings(got, tc.items) {
			t.Errorf("%s items = %v, want %v", tc.id, got, tc.items)
		}
	}
	for _, c := range m.Collections {
		if c.Kind == Packages && c.ID != "modules/packages/base.scm#%system-packages" {
			t.Errorf("多余的包集合 %s: %v", c.ID, packageValues(&c))
		}
	}
	for _, issue := range m.Issues {
		t.Errorf("issue: %s: %s", issue.File, issue.Message)
	}

	// The whole-file model keeps both field shapes: the collection kind
	// does not change how the operating-system field is edited.
	args := fieldByID(t, m, "lib/kernel.scm#define/%system/kernel-arguments")
	if !args.Append || len(args.Anchors) != 4 {
		t.Errorf("kernel-arguments = append=%v anchors=%d, want true 4", args.Append, len(args.Anchors))
	}
	if firmware := fieldByID(t, m, "lib/kernel.scm#define/%system/firmware"); firmware.Type != SymbolList {
		t.Errorf("firmware type = %s, want symbol-list", firmware.Type)
	}
}

// TestKindAnchorName covers what makes a bare string or an unresolved
// symbol a package: only a -packages define, or the environment's
// (packages …) entry, is the anchor. The same element elsewhere is data.
func TestKindAnchorName(t *testing.T) {
	tests := []struct {
		name   string
		source string
		kind   Kind
		items  []string
	}{
		{
			name:   "spec string in a packages define",
			source: `(define %extra-packages (append (list "fd") %base-packages))`,
			kind:   Packages,
			items:  []string{"fd"},
		},
		{
			name:   "package variable in a packages define",
			source: `(define %extra-packages (append (list hello) %base-packages))`,
			kind:   Packages,
			items:  []string{"hello"},
		},
		{
			name:   "spec string in another define",
			source: `(define %extra-arguments (append (list "fd") %default-kernel-arguments))`,
			kind:   Strings,
			items:  []string{"fd"},
		},
		{
			name:   "unresolved symbol in another define",
			source: `(define %extra-modules (append (list v4l2loopback-linux-module)))`,
			kind:   Strings,
			items:  []string{"v4l2loopback-linux-module"},
		},
		{
			// The specification anchor names the collection, so a plain
			// string next to it is not a package item and not a conflict.
			name:   "specs anchor next to a plain string",
			source: `(define %system-extra (append (specifications->packages '("fd")) (list "quiet")))`,
			kind:   Packages,
			items:  []string{"fd"},
		},
		{
			// The -packages suffix decides when nothing was classified,
			// here because every element is a quoted data list.
			name:   "packages define of symbols",
			source: `(define %base-packages (list bash coreutils))`,
			kind:   Packages,
			items:  []string{"bash", "coreutils"},
		},
		{
			name:   "other define of symbols",
			source: `(define %system-firmware (list linux-firmware))`,
			kind:   Strings,
			items:  []string{"linux-firmware"},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			m := loadConfigSource(t, "(use-modules (gnu))\n"+tc.source+"\n")
			var cols []Collection
			for _, c := range m.Collections {
				if c.Kind == Packages || c.Kind == Strings {
					cols = append(cols, c)
				}
			}
			if len(cols) != 1 {
				t.Fatalf("集合 = %+v, want 1", cols)
			}
			if cols[0].Kind != tc.kind {
				t.Errorf("kind = %s, want %s", cols[0].Kind, tc.kind)
			}
			if got := packageValues(&cols[0]); !equalStrings(got, tc.items) {
				t.Errorf("items = %v, want %v", got, tc.items)
			}
		})
	}
}

// TestKindStringsEditable keeps a strings collection a plain data list the
// interface edits one entry at a time, not a package grid.
func TestKindStringsEditable(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %boot-arguments (append (list "quiet")))
`)
	c, err := m.Collection("config.scm#%boot-arguments")
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != Strings {
		t.Fatalf("kind = %s, want strings", c.Kind)
	}
	changes, err := m.AddString(c.ID, "splash")
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(list "quiet" "splash")`) {
		t.Errorf("字符串没有落进字面列表:\n%s", got)
	}
	after := loadEdited(t, changes[0].New)
	edited, err := after.Collection("config.scm#%boot-arguments")
	if err != nil {
		t.Fatal(err)
	}
	if got := packageValues(edited); !equalStrings(got, []string{"quiet", "splash"}) {
		t.Errorf("回读 items = %v", got)
	}
	if _, err := m.AddPackage(c.ID, "fd"); err == nil {
		t.Error("字符串清单不该接受包")
	}
}
