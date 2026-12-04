// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package dotfiles

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// requireStow skips a test when GNU stow is not installed, so the suite
// still passes on a machine without it.
func requireStow(t *testing.T) {
	t.Helper()
	if _, err := exec.LookPath("stow"); err != nil {
		t.Skip("PATH 中没有 stow，跳过端到端测试")
	}
}

func scanOne(t *testing.T, root, home string) Package {
	t.Helper()
	state, err := Scan(root, home)
	if err != nil {
		t.Fatal(err)
	}
	if len(state.Packages) != 1 {
		t.Fatalf("packages = %d, want 1", len(state.Packages))
	}
	return state.Packages[0]
}

func TestStowUnstowEndToEnd(t *testing.T) {
	requireStow(t)
	root, home := t.TempDir(), t.TempDir()
	writeDir(t, root, map[string]string{
		"pkg/.stow-package":             "# package marker\n",
		"pkg/.config/pkg/settings.conf": "a = 1\n",
		"pkg/.local/bin/run":            "#!/bin/sh\n",
		"pkg/README.md":                 "ignored by the default list\n",
	})

	pkg := scanOne(t, root, home)
	if pkg.Complete || pkg.Partial {
		t.Fatalf("empty home: Complete=%v Partial=%v", pkg.Complete, pkg.Partial)
	}
	if len(pkg.Missing) != 2 {
		t.Fatalf("missing = %v, want 2", pkg.Missing)
	}

	if err := Stow(root, pkg, home); err != nil {
		t.Fatalf("Stow: %v", err)
	}
	pkg = scanOne(t, root, home)
	if !pkg.Complete || pkg.Partial {
		t.Fatalf("after Stow: Complete=%v Partial=%v files=%+v", pkg.Complete, pkg.Partial, pkg.Files)
	}
	if len(pkg.Links) != 2 || len(pkg.Missing) != 0 || len(pkg.Conflicts) != 0 {
		t.Fatalf("after Stow: links=%v missing=%v conflicts=%v", pkg.Links, pkg.Missing, pkg.Conflicts)
	}
	body, err := os.ReadFile(filepath.Join(home, ".config", "pkg", "settings.conf"))
	if err != nil {
		t.Fatalf("read through link: %v", err)
	}
	if string(body) != "a = 1\n" {
		t.Errorf("content through link = %q", body)
	}
	if _, err := os.Lstat(filepath.Join(home, "README.md")); !os.IsNotExist(err) {
		t.Errorf("README.md reached home: %v", err)
	}
	if _, err := os.Lstat(filepath.Join(home, MarkerPackage)); !os.IsNotExist(err) {
		t.Errorf("marker reached home: %v", err)
	}

	if err := Unstow(root, pkg, home); err != nil {
		t.Fatalf("Unstow: %v", err)
	}
	pkg = scanOne(t, root, home)
	if len(pkg.Links) != 0 || len(pkg.Missing) != 2 {
		t.Fatalf("after Unstow: links=%v missing=%v", pkg.Links, pkg.Missing)
	}
	if pkg.Complete || pkg.Partial {
		t.Errorf("after Unstow: Complete=%v Partial=%v", pkg.Complete, pkg.Partial)
	}
}

func TestStowConflictAborts(t *testing.T) {
	requireStow(t)
	root, home := t.TempDir(), t.TempDir()
	writeDir(t, root, map[string]string{
		"pkg/.stow-package":      "# marker\n",
		"pkg/.config/pkg/a.conf": "package a\n",
		"pkg/.config/pkg/b.conf": "package b\n",
	})
	writeDir(t, home, map[string]string{
		".config/pkg/a.conf": "hand written\n",
	})

	pkg := scanOne(t, root, home)
	if len(pkg.Conflicts) != 1 {
		t.Fatalf("conflicts = %v, want 1", pkg.Conflicts)
	}

	err := Stow(root, pkg, home)
	if !errors.Is(err, ErrConflict) {
		t.Fatalf("Stow err = %v, want ErrConflict", err)
	}
	var conflict *ConflictError
	if !errors.As(err, &conflict) {
		t.Fatalf("error type %T, want *ConflictError", err)
	}
	wantPath := filepath.Join(home, ".config", "pkg", "a.conf")
	if !reflect.DeepEqual(conflict.Paths, []string{wantPath}) {
		t.Errorf("Paths = %v, want [%s]", conflict.Paths, wantPath)
	}
	if len(conflict.Reasons) == 0 {
		t.Error("Reasons is empty")
	}
	if conflict.Package != "pkg" {
		t.Errorf("Package = %q", conflict.Package)
	}

	if body, err := os.ReadFile(wantPath); err != nil || string(body) != "hand written\n" {
		t.Errorf("conflicting file touched: %q %v", body, err)
	}
	if _, err := os.Lstat(filepath.Join(home, ".config", "pkg", "b.conf")); !os.IsNotExist(err) {
		t.Errorf("dry run wrote b.conf: %v", err)
	}
	if links, err := os.ReadDir(filepath.Join(home, ".config", "pkg")); err != nil || len(links) != 1 {
		t.Errorf("home changed after aborted Stow: %v %v", links, err)
	}
}

func TestStowFolding(t *testing.T) {
	requireStow(t)
	root, home := t.TempDir(), t.TempDir()
	writeDir(t, root, map[string]string{
		"pkg/.stow-package":        "# marker\n",
		"pkg/.stow-folding":        "# fold\n",
		"pkg/.config/pkg/app.conf": "a = 1\n",
		"pkg/.config/pkg/sub/x":    "x\n",
	})

	pkg := scanOne(t, root, home)
	if !pkg.Folding {
		t.Fatal("Folding = false, want true")
	}
	if err := Stow(root, pkg, home); err != nil {
		t.Fatalf("Stow: %v", err)
	}

	// Folding links the topmost directory there is, so .config itself
	// becomes the symlink, not .config/pkg.
	folded := filepath.Join(home, ".config")
	info, err := os.Lstat(folded)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode()&os.ModeSymlink == 0 {
		t.Fatalf("%s is not a symlink", folded)
	}

	pkg = scanOne(t, root, home)
	if !pkg.Complete {
		t.Errorf("Complete = false after folded Stow: files %+v", pkg.Files)
	}
	if len(pkg.Links) != 1 || pkg.Links[0].HomePath != folded {
		t.Errorf("Links = %+v, want the folded directory only", pkg.Links)
	}
}

func TestStowGroupedByName(t *testing.T) {
	requireStow(t)
	root, home := t.TempDir(), t.TempDir()
	writeDir(t, root, map[string]string{
		"group/child/.stow-package":        "# marker\n",
		"group/child/.config/child/a.conf": "a = 1\n",
	})

	state, err := Scan(root, home)
	if err != nil {
		t.Fatal(err)
	}
	if len(state.Packages) != 1 {
		t.Fatalf("packages = %d", len(state.Packages))
	}
	pkg := state.Packages[0]
	if pkg.Name != "group/child" || pkg.Group != "group" {
		t.Fatalf("package = %+v", pkg)
	}
	// Path deliberately emptied: the name split against root must find the
	// group as the stow directory and the child as the package name.
	bare := Package{Name: pkg.Name, Group: pkg.Group, Markers: pkg.Markers}
	if err := Stow(root, bare, home); err != nil {
		t.Fatalf("Stow: %v", err)
	}
	if pkg = scanOne(t, root, home); !pkg.Complete {
		t.Fatalf("not complete after grouped Stow: %+v", pkg.Files)
	}
	if err := Unstow(root, bare, home); err != nil {
		t.Fatalf("Unstow: %v", err)
	}
	if pkg = scanOne(t, root, home); len(pkg.Links) != 0 {
		t.Fatalf("links left after Unstow: %v", pkg.Links)
	}
}

func TestStowMissingBinary(t *testing.T) {
	t.Setenv("PATH", t.TempDir())
	root, home := t.TempDir(), t.TempDir()
	writeDir(t, root, map[string]string{"pkg/.stow-package": "# marker\n"})

	err := Stow(root, Package{Name: "pkg", Path: filepath.Join(root, "pkg")}, home)
	if !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("Stow err = %v, want ErrNotFound", err)
	}
	if err := Unstow(root, Package{Name: "pkg", Path: filepath.Join(root, "pkg")}, home); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("Unstow err = %v, want ErrNotFound", err)
	}
}

func TestStowMissingPackage(t *testing.T) {
	requireStow(t)
	root, home := t.TempDir(), t.TempDir()
	err := Stow(root, Package{Name: "absent", Path: filepath.Join(root, "absent")}, home)
	if !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("Stow err = %v, want ErrNotFound", err)
	}
	if err := Stow(root, Package{}, home); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("nameless package err = %v, want ErrNotFound", err)
	}
	if err := Stow("", Package{Name: "group/child"}, home); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("grouped package without root err = %v, want ErrValidation", err)
	}
}

func TestConflictErrorParsing(t *testing.T) {
	home := "/home/tester"
	tests := []struct {
		name    string
		output  string
		reasons int
		paths   []string
	}{
		{
			name: "adopt message",
			output: "WARNING! stowing pkg would cause conflicts:\n" +
				"  * cannot stow ../repo/pkg/.config/app/a.conf over existing target .config/app/a.conf since neither a link nor a directory and --adopt not specified\n" +
				"All operations aborted.\n",
			reasons: 1,
			paths:   []string{"/home/tester/.config/app/a.conf"},
		},
		{
			name: "different package",
			output: "WARNING! stowing pkg would cause conflicts:\n" +
				"  * existing target is stowed to a different package: .config/app/a.conf => ../repo/other/.config/app/a.conf\n" +
				"All operations aborted.\n",
			reasons: 1,
			paths:   []string{"/home/tester/.config/app/a.conf"},
		},
		{
			name: "not owned by stow",
			output: "WARNING! stowing pkg would cause conflicts:\n" +
				"  * existing target is not owned by stow: .local/bin/x\n" +
				"All operations aborted.\n",
			reasons: 1,
			paths:   []string{"/home/tester/.local/bin/x"},
		},
		{
			name: "directory over file",
			output: "WARNING! stowing pkg would cause conflicts:\n" +
				"  * cannot stow directory ../repo/pkg/.config/app over existing non-directory target .config/app\n" +
				"All operations aborted.\n",
			reasons: 1,
			paths:   []string{"/home/tester/.config/app"},
		},
		{
			name: "absolute symlink names the package side",
			output: "WARNING! stowing pkg would cause conflicts:\n" +
				"  * source is an absolute symlink ../repo/pkg/.config/app => /etc/app\n" +
				"All operations aborted.\n",
			reasons: 1,
			paths:   nil,
		},
		{
			name: "several",
			output: "WARNING! stowing pkg would cause conflicts:\n" +
				"  * existing target is not owned by stow: .a\n" +
				"  * existing target is not owned by stow: .b\n" +
				"All operations aborted.\n",
			reasons: 2,
			paths:   []string{"/home/tester/.a", "/home/tester/.b"},
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			err := conflictError("pkg", home, tt.output)
			if !errors.Is(err, ErrConflict) {
				t.Fatalf("err = %v, want ErrConflict", err)
			}
			var conflict *ConflictError
			if !errors.As(err, &conflict) {
				t.Fatalf("error type %T", err)
			}
			if len(conflict.Reasons) != tt.reasons {
				t.Errorf("Reasons = %v, want %d", conflict.Reasons, tt.reasons)
			}
			if len(conflict.Paths) != len(tt.paths) {
				t.Fatalf("Paths = %v, want %v", conflict.Paths, tt.paths)
			}
			for i, want := range tt.paths {
				if conflict.Paths[i] != want {
					t.Errorf("Paths = %v, want %v", conflict.Paths, tt.paths)
					break
				}
			}
		})
	}
}

func TestStowArgs(t *testing.T) {
	tests := []struct {
		name    string
		folding bool
		remove  bool
		want    []string
	}{
		{
			name: "no folding",
			want: []string{markersIgnore, "--no-folding", "--dir=/root", "--target=/home/u", "pkg"},
		},
		{
			name:    "folding",
			folding: true,
			want:    []string{markersIgnore, "--dir=/root", "--target=/home/u", "pkg"},
		},
		{
			name:   "delete",
			remove: true,
			want:   []string{markersIgnore, "--no-folding", "--dir=/root", "--target=/home/u", "--delete", "pkg"},
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := stowArgs("/root", "pkg", "/home/u", tt.folding, tt.remove)
			if !reflect.DeepEqual(got, tt.want) {
				t.Errorf("argv = %v, want %v", got, tt.want)
			}
		})
	}
}
