// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package main

import (
	"bytes"
	"encoding/json"
	"os/exec"
	"strings"
	"testing"
)

// Use Go's resolved package graph in both module builds and Guix GOPATH builds.
func TestCorePackageBoundaries(t *testing.T) {
	const repo = "github.com/shinebreaker/guix-center/"
	out, err := exec.Command("go", "list", "-deps", "-json=ImportPath,Imports,Standard", "./...").Output()
	if err != nil {
		t.Fatal(err)
	}
	type pkg struct {
		ImportPath string
		Imports    []string
		Standard   bool
	}
	graph := map[string]pkg{}
	dec := json.NewDecoder(bytes.NewReader(out))
	for dec.More() {
		var p pkg
		if err := dec.Decode(&p); err != nil {
			t.Fatal(err)
		}
		graph[p.ImportPath] = p
	}
	for name, p := range graph {
		if !strings.HasPrefix(name, repo) {
			continue
		}
		path := strings.TrimPrefix(name, repo)
		if path == "internal/gui" || strings.HasPrefix(path, "internal/gui/") ||
			path == "cmd/gcshot" || path == "cmd/guix-center-helper" || path == "locales" ||
			strings.HasPrefix(path, "prototypes/") {
			continue
		}
		for _, dep := range p.Imports {
			if graph[dep].Standard {
				continue
			}
			local := strings.TrimPrefix(dep, repo)
			if !strings.HasPrefix(local, "internal/") || local == "internal/gui" ||
				strings.HasPrefix(local, "internal/gui/") || (local == "internal/app" && strings.HasPrefix(path, "internal/")) {
				t.Errorf("%s imports %s outside its layer", path, dep)
			}
		}
	}
}
