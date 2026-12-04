//go:build integration

// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package dotfiles

// Run with:
//
//	go test -tags=integration ./internal/dotfiles/ -run TestIntegrationRealRepository -v
//
// The test reads the live dotfiles repository and compares what Scan
// derives with what GNU Stow itself says it would link into an empty
// home. Set GUIX_CENTER_DOTFILES to point at another stow directory.

import (
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

func realStowDir(t *testing.T) string {
	t.Helper()
	if root := os.Getenv("GUIX_CENTER_DOTFILES"); root != "" {
		return root
	}
	home, err := os.UserHomeDir()
	if err != nil {
		t.Skipf("no home directory: %v", err)
	}
	return filepath.Join(home, "Projects", "dotfiles", "guix", "Guix-configs", "dotfiles", "mutable")
}

func TestIntegrationRealRepository(t *testing.T) {
	root := realStowDir(t)
	if _, err := os.Stat(root); err != nil {
		t.Skipf("no dotfiles repository at %s", root)
	}
	if _, err := exec.LookPath("stow"); err != nil {
		t.Skip("no stow on PATH")
	}

	empty := t.TempDir()
	state, err := Scan(root, empty)
	if err != nil {
		t.Fatalf("Scan(%s): %v", root, err)
	}
	t.Logf("root %s: %d packages", state.Root, len(state.Packages))
	if len(state.Packages) == 0 {
		t.Fatal("no packages found")
	}

	for _, pkg := range state.Packages {
		t.Run(pkg.Name, func(t *testing.T) {
			files := map[string]bool{}
			for _, file := range pkg.Files {
				files[file.HomePath] = true
			}
			covered := map[string]bool{}
			var unmodelled []string
			for _, link := range stowLinks(t, root, pkg, empty) {
				// A folded directory link covers every file below it.
				matched := false
				for file := range files {
					if file == link || strings.HasPrefix(file, link+string(filepath.Separator)) {
						covered[file] = true
						matched = true
					}
				}
				if !matched {
					unmodelled = append(unmodelled, link)
				}
			}

			var missed []string
			for file := range files {
				if !covered[file] {
					missed = append(missed, file)
				}
			}
			sort.Strings(missed)
			sort.Strings(unmodelled)
			if len(missed) > 0 {
				t.Errorf("Scan expects but stow does not link: %v", missed)
			}
			if len(unmodelled) > 0 {
				t.Errorf("stow links but Scan does not expect: %v", unmodelled)
			}
		})
	}

	// The live home must be readable by Scan; the states are whatever the
	// machine happens to have, so only the shape is checked.
	home, err := os.UserHomeDir()
	if err != nil {
		t.Skipf("no home directory: %v", err)
	}
	live, err := Scan(root, home)
	if err != nil {
		t.Fatalf("Scan against the live home: %v", err)
	}
	linked, complete := 0, 0
	for _, pkg := range live.Packages {
		linked += len(pkg.Links)
		if pkg.Complete {
			complete++
			continue
		}
		states := map[FileState]int{}
		for _, file := range pkg.Files {
			states[file.State]++
		}
		t.Logf("%s: %d files (%d linked), %d missing, %d conflicts, %d links",
			pkg.Name, len(pkg.Files), states[Linked], states[Missing], states[Conflicted], len(pkg.Links))
	}
	t.Logf("live home: %d links, %d of %d packages complete", linked, complete, len(live.Packages))
	if linked == 0 {
		t.Error("no link found in the live home")
	}
}

// stowLinks runs the dry run for one package and returns the absolute home
// paths of the LINK lines. Folding is not forced, so a folded package may
// report a directory instead of its files.
func stowLinks(t *testing.T, root string, pkg Package, home string) []string {
	t.Helper()
	binary, err := exec.LookPath("stow")
	if err != nil {
		t.Fatal(err)
	}
	dir, name, err := stowLocation(root, pkg)
	if err != nil {
		t.Fatal(err)
	}
	argv := append([]string{"--no", "--verbose"}, stowArgs(dir, name, home, pkg.Folding, false)...)
	output, err := callStow(binary, argv)
	if err != nil {
		t.Fatalf("stow dry run for %s: %v\n%s", pkg.Name, err, output)
	}
	var links []string
	for _, line := range strings.Split(output, "\n") {
		if !strings.HasPrefix(line, "LINK: ") {
			continue
		}
		rest := strings.TrimPrefix(line, "LINK: ")
		rel := rest
		if i := strings.Index(rest, " => "); i >= 0 {
			rel = rest[:i]
		}
		links = append(links, homePath(home, rel))
	}
	return links
}
