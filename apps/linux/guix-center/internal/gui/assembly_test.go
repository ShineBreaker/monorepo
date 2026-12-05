// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
)

// TestCollectionSectionInheritsFileDescriptor pins the jump target for a
// collection that has no descriptor entry of its own but shares a file with
// one, as %system-kernel-arguments does with %system-firmware.
func TestCollectionSectionInheritsFileDescriptor(t *testing.T) {
	m := &config.Model{Collections: []config.Collection{
		{ID: "lib/system/kernel.scm#%system-firmware", File: "lib/system/kernel.scm", Descriptor: "kernel"},
		{ID: "lib/system/kernel.scm#%system-kernel-arguments", File: "lib/system/kernel.scm"},
	}}
	if got := collectionSection(m, m.Collections[1]); got != "kernel" {
		t.Fatalf("collectionSection = %q, want kernel", got)
	}
	if got := collectionSection(m, m.Collections[0]); got != "kernel" {
		t.Fatalf("collectionSection own descriptor = %q", got)
	}
	if got := collectionSection(m, config.Collection{File: "other.scm"}); got != "" {
		t.Fatalf("collectionSection without descriptor = %q", got)
	}
}
