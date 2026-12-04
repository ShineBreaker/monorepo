// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"strings"
	"testing"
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
