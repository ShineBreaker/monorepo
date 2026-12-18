package main

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

func TestMergeAtFileStartAndKeepLiteralBytes(t *testing.T) {
	module := []byte("(define %a (list ;; first item\n    (service a \"two\n   lines\")))\n(define %b (list list))\n(define %a-extra 1)\n")
	spec := fileSpec{File: "lib/system/services.scm", Target: "%a-group", Absorb: []string{"%a", "%b"}}
	after, err := mergeFile(module, spec)
	if err != nil {
		t.Fatal(err)
	}
	want := "(define %a-group\n  (list\n    ;; first item\n    (service a \"two\n   lines\")\n    list))\n(define %a-extra 1)\n"
	if string(after) != want {
		t.Fatalf("module = %s", after)
	}
	const assembly = "(list \"%b\" '(append %a %b))\n(append\n  %a\n  %b\n  others)\n"
	entry, err := mergeAssembly([]byte(assembly), []fileSpec{spec})
	if err != nil || string(entry) != "(list \"%b\" '(append %a %b))\n(append\n  %a-group\n  others)\n" {
		t.Fatalf("assembly = %s, %v", entry, err)
	}
}

func TestMigrationPreflightsModuleAndAssemblyTogether(t *testing.T) {
	root := t.TempDir()
	write := func(rel, content string) {
		t.Helper()
		path := filepath.Join(root, rel)
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	spec := fileSpec{File: "lib/system/services.scm", Target: "%new", Absorb: []string{"%a", "%b"}}
	const module = "(define %a (list a))\n(define %b (list b))\n"
	write(spec.File, module)
	write("config.scm", "(append %a other %b)")
	if err := run(root, []fileSpec{spec}, true); err == nil {
		t.Fatal("interleaved assembly accepted")
	}
	write("config.scm", "(append %a %b)")
	if err := run(root, []fileSpec{spec}, false); err != nil {
		t.Fatal(err)
	}
	if got, err := os.ReadFile(filepath.Join(root, spec.File)); err != nil || string(got) != module {
		t.Fatalf("preflight changed file: %q, %v", got, err)
	}
	if err := run(root, []fileSpec{spec}, true); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ path, has string }{{spec.File, "(define %new"}, {"config.scm", "(append %new )"}} {
		data, err := os.ReadFile(filepath.Join(root, tc.path))
		if err != nil || !bytes.Contains(data, []byte(tc.has)) {
			t.Fatalf("%s = %s, %v", tc.path, data, err)
		}
	}
}

func TestMergeRejectsOverlapsAndDuplicateBindings(t *testing.T) {
	for _, tc := range []struct {
		src  string
		spec fileSpec
	}{
		{"(define %old (list a))", fileSpec{Target: "%new", RenameFrom: "%old", Absorb: []string{"%old"}}},
		{"(define %x (list a))", fileSpec{Target: "%new", Absorb: []string{"%x", "%x"}}},
		{"(define %x (list a)) (define %new (list b))", fileSpec{Target: "%new", Absorb: []string{"%x"}}},
		{"(define %x (list a)) (define %x (list b))", fileSpec{Target: "%new", RenameFrom: "%x"}},
	} {
		if _, err := mergeFile([]byte(tc.src), tc.spec); err == nil {
			t.Errorf("accepted %+v", tc)
		}
	}
}
