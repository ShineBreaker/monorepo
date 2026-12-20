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

const fileSystemsRepo = "testdata/filesystems"

// TestFileSystemEntries reads literal records and statically expands the
// subvol/bind maps: the generated entries stay read-only, the literal
// records keep ordinary editable fields.
func TestFileSystemEntries(t *testing.T) {
	m := mustLoad(t, fileSystemsRepo)
	c, err := m.Collection("lib/fs.scm#%fs")
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != FileSystems {
		t.Fatalf("kind = %s, want file-systems", c.Kind)
	}
	wantMounts := []string{
		"/home/brokenshine/Desktop", "/home/brokenshine/Documents",
		"/boot", "/var/lib",
		"/", "/var/lock", "/efi",
	}
	if len(c.FileSystems) != len(wantMounts) {
		t.Fatalf("entries = %d, want %d: %+v", len(c.FileSystems), len(wantMounts), c.FileSystems)
	}
	for i, want := range wantMounts {
		if got := c.FileSystems[i].MountPoint; got != want {
			t.Errorf("entry %d mount = %q, want %q", i, got, want)
		}
	}
	for i := 0; i < 4; i++ {
		if !c.FileSystems[i].ReadOnly {
			t.Errorf("map entry %d should be read-only", i)
		}
	}
	if c.FileSystems[0].Device != "/data/Desktop" {
		t.Errorf("bind device = %q", c.FileSystems[0].Device)
	}
	if c.FileSystems[2].Options != "subvol=SYSTEM/@boot,compress=zstd:3" {
		t.Errorf("subvol options = %q", c.FileSystems[2].Options)
	}

	efi := c.FileSystems[6]
	if efi.ReadOnly || efi.Device != "uuid:9699-52A2(fat)" {
		t.Fatalf("efi = %+v", efi)
	}
	var device *Field
	for i := range efi.Fields {
		if efi.Fields[i].Title == "device" {
			device = &efi.Fields[i]
		}
	}
	if device == nil {
		t.Fatal("efi device field missing")
	}
	if !equalStrings(device.MachineRefsInComposite, []string{"esp-uuid"}) {
		t.Errorf("efi device machine refs = %v", device.MachineRefsInComposite)
	}
}

// TestFileSystemLiteralEdit edits a literal record through the ordinary
// field rules; the change lands in the file that holds the record.
func TestFileSystemLiteralEdit(t *testing.T) {
	m := mustLoad(t, fileSystemsRepo)
	c, err := m.Collection("lib/fs.scm#%fs")
	if err != nil {
		t.Fatal(err)
	}
	tmpfs := c.FileSystems[4]
	if tmpfs.ReadOnly {
		t.Fatalf("tmpfs should be a literal record: %+v", tmpfs)
	}
	var options *Field
	for i := range tmpfs.Fields {
		if tmpfs.Fields[i].Title == "options" {
			options = &tmpfs.Fields[i]
		}
	}
	if options == nil || options.ID == "" {
		t.Fatalf("tmpfs options field = %+v", options)
	}
	changes, err := m.SetField(options.ID, "mode=0700")
	if err != nil {
		t.Fatal(err)
	}
	if changes[0].File != "lib/fs.scm" {
		t.Errorf("change file = %q", changes[0].File)
	}
	if !strings.Contains(string(changes[0].New), `(options "mode=0700")`) {
		t.Errorf("mount options not written:\n%s", changes[0].New)
	}
	checkValidChange(t, changes[0])
}

// TestFileSystemFieldRefFlags 是 Ref 语义的验收：字符串字面字段（device、
// mount-point、type、options）不是引用，词法上它们剥了引号像裸符号，
// 形状只能由节点 Kind 定；真引用（如计算形 local-file）另说。
func TestFileSystemFieldRefFlags(t *testing.T) {
	m := mustLoad(t, fileSystemsRepo)
	c, err := m.Collection("lib/fs.scm#%fs")
	if err != nil {
		t.Fatal(err)
	}
	tmpfs := c.FileSystems[4]
	for _, f := range tmpfs.Fields {
		switch f.Title {
		case "mount-point", "device", "type", "options":
			if f.Ref {
				t.Errorf("字段 %s 的值是字符串字面，不该标 Ref", f.Title)
			}
			if f.Opaque {
				t.Errorf("字段 %s 的值是字符串字面，不该标 Opaque", f.Title)
			}
		}
	}
}

// TestSetFieldQuotedSymbolKeepsQuote 验收引号保留：'(sym) 形状的值编辑
// 后仍是引号符号，不被写成字符串——Scheme 里符号与字符串是两种类型。
func TestSetFieldQuotedSymbolKeepsQuote(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name 'testhost)
   (file-systems '())))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.SetField("config.scm#define/%system/host-name", "myhost")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(host-name 'myhost)") {
		t.Errorf("引号符号被写成别的形状:\n%s", changes[0].New)
	}
	if strings.Contains(string(changes[0].New), `(host-name "myhost")`) {
		t.Errorf("符号被写成字符串:\n%s", changes[0].New)
	}
	// 非法符号被拒
	if _, err := m.SetField("config.scm#define/%system/host-name", "not a symbol"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("非法符号错误 = %v", err)
	}
	// 裸符号引用标 Ref，setField 不该走到这（界面只读），但模型不拦：
	// Ref 是呈现层信息。这里验证字符串字面字段不标 Ref。
	for _, f := range m.Fields {
		if f.Title == "host-name" && f.Ref {
			t.Errorf("host-name 是引号符号数据，不该标 Ref")
		}
	}
}
