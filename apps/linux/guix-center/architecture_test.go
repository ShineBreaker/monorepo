// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"encoding/json"
	"go/ast"
	"go/parser"
	"go/token"
	"os/exec"
	"path"
	"path/filepath"
	"slices"
	"strconv"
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
	// Domain packages can grow internally without a change here. A new
	// production dependency between domains is an architecture decision.
	domainImports := map[string][]string{
		"buildtree": {},
		"bundle":    {"atomicfile", "errs", "sexp"},
		"catalog":   {"atomicfile", "errs"},
		"channeldb": {"atomicfile", "errs", "sexp"},
		"config":    {"atomicfile", "catalog", "channeldb", "errs", "guixstate", "sexp"},
		"deploy":    {"buildtree", "bundle", "errs", "exec", "guixstate", "priv"},
		"exec":      {"errs"},
		"guixstate": {"errs", "sexp"},
		"guixdoc":   {},
		"icons":     {"atomicfile"},
		"plugin":    {"sexp"},
		"priv":      {"errs", "exec"},
		"sexp":      {"errs"},
		"testenv":   {"priv"},
	}
	for name, p := range graph {
		if name != strings.TrimSuffix(repo, "/") && !strings.HasPrefix(name, repo) {
			continue
		}
		if slices.Contains(p.Imports, repo+"internal/testrepo") {
			t.Errorf("%s imports the integration-test fixture in production", name)
		}
		path := strings.TrimPrefix(name, repo)
		if name == strings.TrimSuffix(repo, "/") || path == "internal/gui" || strings.HasPrefix(path, "internal/gui/") ||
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
			if domain, internal := strings.CutPrefix(path, "internal/"); internal && domain != "app" {
				depDomain := strings.TrimPrefix(local, "internal/")
				if !slices.Contains(domainImports[domain], depDomain) {
					t.Errorf("%s imports %s outside its domain contract", path, dep)
				}
			}
		}
	}
}

// Multiline widgets keep their syntax, scrolling and keyboard presets in one file.
func TestGUITextConstructors(t *testing.T) {
	files, err := filepath.Glob("internal/gui/*.go")
	if err != nil || len(files) == 0 {
		t.Fatalf("GUI sources: %v", err)
	}
	fs := token.NewFileSet()
	for _, file := range files {
		if strings.HasSuffix(file, "_test.go") || filepath.Base(file) == "textview.go" {
			continue
		}
		f, err := parser.ParseFile(fs, file, nil, 0)
		if err != nil {
			t.Fatal(err)
		}
		packages := map[string]string{}
		for _, imp := range f.Imports {
			pkg, _ := strconv.Unquote(imp.Path.Value)
			if pkg != "github.com/egoist/mygo/ui" && pkg != "github.com/egoist/mygo/ui/editor" {
				continue
			}
			name := path.Base(pkg)
			if imp.Name != nil {
				name = imp.Name.Name
			}
			if name == "." {
				t.Errorf("%s: use named imports for MyGo widgets", file)
			}
			packages[name] = path.Base(pkg)
		}
		ast.Inspect(f, func(n ast.Node) bool {
			var expr ast.Expr
			switch node := n.(type) {
			case *ast.CallExpr:
				expr = node.Fun
			case *ast.CompositeLit:
				expr = node.Type
			default:
				return true
			}
			sel, ok := expr.(*ast.SelectorExpr)
			if !ok {
				return true
			}
			ident, ok := sel.X.(*ast.Ident)
			if !ok {
				return true
			}
			switch packages[ident.Name] + "." + sel.Sel.Name {
			case "ui.TextArea", "ui.TextAreaBase", "editor.NewBuffer", "editor.State", "editor.DiffState":
				t.Errorf("%s: construct multiline controls in textview.go", fs.Position(sel.Pos()))
			}
			return true
		})
	}
}
