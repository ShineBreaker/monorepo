// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const machineRepo = "testdata/machine"

const machineID = "machines/redmi.scm#%machine"

// pairCase is one key of the fixture archive with the value text and node
// kind the model must read.
type pairCase struct {
	key   string
	value string
	kind  sexp.Kind
}

// machinePairs is the fixture in document order: string, number, symbol,
// boolean and nested list values.
var machinePairs = []pairCase{
	{"id", "redmi", sexp.String},
	{"host-name", "BrokenShine-Laptop", sexp.String},
	{"cpu-vendor", "intel", sexp.Symbol},
	{"cpu-cores", "22", sexp.Number},
	{"guix-max-jobs", "6", sexp.Number},
	{"thermald-adaptive?", "#t", sexp.Bool},
	{"ac-supply-name", "#f", sexp.Bool},
	{"kernel-hardware-arguments", `("kvm_intel.nested=1" "module_blacklist=xe")`, sexp.List},
	{"ppd-ac", `(("power-saver" . "redmibook-battery") ("balanced" . "redmibook-ac"))`, sexp.List},
	{"guix-http-proxy", "http://127.0.0.1:7890", sexp.String},
	{"kernel", "linux-cachyos", sexp.Symbol},
	{"ssh-password?", "#f", sexp.Bool},
}

// TestMachineArchiveLoaded loads the archive through the computed (load …)
// of the selector and reads its symbol keys and mixed values.
func TestMachineArchiveLoaded(t *testing.T) {
	m := mustLoad(t, machineRepo)
	if !slices.Contains(m.LoadOrder, "machines/redmi.scm") {
		t.Fatalf("档案文件没有进加载图: %v", m.LoadOrder)
	}
	c, err := m.Collection(machineID)
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != Alist {
		t.Fatalf("kind = %s, want alist", c.Kind)
	}
	if c.Descriptor != "machines" {
		t.Errorf("Descriptor = %q, want machines", c.Descriptor)
	}
	if c.Title != "redmi" {
		t.Errorf("Title = %q, want the archive id", c.Title)
	}
	if len(c.Pairs) != len(machinePairs) {
		t.Fatalf("pairs = %d, want %d", len(c.Pairs), len(machinePairs))
	}
	for i, want := range machinePairs {
		pair := c.Pairs[i]
		if pair.Key.Value != want.key {
			t.Errorf("pair %d key = %q, want %q", i, pair.Key.Value, want.key)
		}
		if pair.Key.Node == nil || pair.Key.Node.Kind != sexp.Symbol {
			t.Errorf("pair %d key kind = %v, want symbol", i, pair.Key.Node)
		}
		if pair.Value.Value != want.value {
			t.Errorf("pair %d value = %q, want %q", i, pair.Value.Value, want.value)
		}
		if pair.Value.Node == nil || pair.Value.Node.Kind != want.kind {
			t.Errorf("pair %d kind = %v, want %v", i, pair.Value.Node, want.kind)
		}
	}
}

// TestMachineArchiveEdits pins the type-preserving write: a string keeps
// its quotes, a symbol, number and boolean stay bare atoms.
func TestMachineArchiveEdits(t *testing.T) {
	tests := []struct {
		name    string
		index   int
		value   string
		wantRaw string
		want    string
		kind    sexp.Kind
	}{
		{name: "string", index: 1, value: "Laptop", wantRaw: `(host-name . "Laptop")`, want: "Laptop", kind: sexp.String},
		{name: "symbol", index: 2, value: "amd", wantRaw: "(cpu-vendor . amd)", want: "amd", kind: sexp.Symbol},
		{name: "number", index: 3, value: "8", wantRaw: "(cpu-cores . 8)", want: "8", kind: sexp.Number},
		{name: "bool", index: 5, value: "#f", wantRaw: "(thermald-adaptive? . #f)", want: "#f", kind: sexp.Bool},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, machineRepo)
			changes, err := m.SetPair(machineID, test.index, "", test.value)
			if err != nil {
				t.Fatal(err)
			}
			checkValidChange(t, changes[0])
			if !strings.Contains(string(changes[0].New), test.wantRaw) {
				t.Errorf("写入后缺少 %q:\n%s", test.wantRaw, changes[0].New)
			}
			after := loadAfterChanges(t, machineRepo, changes)
			c, err := after.Collection(machineID)
			if err != nil {
				t.Fatal(err)
			}
			pair := c.Pairs[test.index]
			if pair.Value.Value != test.want || pair.Value.Node.Kind != test.kind {
				t.Errorf("回读 pair = %q (%v), want %q (%v)", pair.Value.Value, pair.Value.Node.Kind, test.want, test.kind)
			}
		})
	}
}

// TestMachineArchiveSymbolKeyEdit keeps a symbol key bare when it changes.
func TestMachineArchiveSymbolKeyEdit(t *testing.T) {
	m := mustLoad(t, machineRepo)
	changes, err := m.SetPair(machineID, 0, "machine-id", "redmi")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), `(machine-id . "redmi")`) {
		t.Errorf("符号键改后不是裸符号:\n%s", changes[0].New)
	}
	after := loadAfterChanges(t, machineRepo, changes)
	c, err := after.Collection(machineID)
	if err != nil {
		t.Fatal(err)
	}
	if c.Pairs[0].Key.Value != "machine-id" || c.Pairs[0].Key.Node.Kind != sexp.Symbol {
		t.Errorf("回读 key = %q (%v)", c.Pairs[0].Key.Value, c.Pairs[0].Key.Node.Kind)
	}
}

// TestMachineArchiveReadonlyValues refuses the nested list and nested alist:
// structure and references are edited in the source file.
func TestMachineArchiveReadonlyValues(t *testing.T) {
	m := mustLoad(t, machineRepo)
	for _, i := range []int{7, 8} {
		if _, err := m.SetPair(machineID, i, "", "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
			t.Errorf("SetPair(%d) err = %v, want ErrUnsupportedShape", i, err)
		}
	}
}

// TestMachineArchiveTypeValidation keeps a scalar edit inside its type.
func TestMachineArchiveTypeValidation(t *testing.T) {
	m := mustLoad(t, machineRepo)
	tests := []struct {
		name  string
		index int
		value string
	}{
		{name: "symbol with a space", index: 2, value: "amd intel"},
		{name: "number that is a word", index: 3, value: "eight"},
		{name: "boolean that is a word", index: 5, value: "yes"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, err := m.SetPair(machineID, test.index, "", test.value); !errors.Is(err, errs.ErrValidation) {
				t.Errorf("SetPair = %v, want ErrValidation", err)
			}
		})
	}
	if _, err := m.SetPair(machineID, 1, "id", "x"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("重复键错误 = %v, want ErrValidation", err)
	}
}

// TestMachineLoadOnlyFoldsLiterals leaves a computed load alone when a part
// is not a literal: the model does not guess a path.
func TestMachineLoadOnlyFoldsLiterals(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(load \"machines.scm\")\n")
	writeTestFile(t, filepath.Join(dir, "machines.scm"), `(define %machine-id (string-upcase "redmi"))

(load (string-append (dirname (current-filename))
                     "/machines/" %machine-id ".scm"))
`)
	writeTestFile(t, filepath.Join(dir, "machines/redmi.scm"), `(define %machine '((id . "redmi")))`)
	m := mustLoad(t, dir)
	if slices.Contains(m.LoadOrder, "machines/redmi.scm") {
		t.Errorf("非字面 load 不该猜路径: %v", m.LoadOrder)
	}
	for _, c := range m.Collections {
		if c.Define == "%machine" {
			t.Errorf("非字面 load 不该产出机器集合: %+v", c)
		}
	}
}

// TestMachineArchiveWithoutDescriptor keeps the archive a plain collection
// when the repository has no machine section descriptor.
func TestMachineArchiveWithoutDescriptor(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(load \"machines.scm\")\n")
	writeTestFile(t, filepath.Join(dir, "machines.scm"), "(load \"machines/redmi.scm\")\n")
	writeTestFile(t, filepath.Join(dir, "machines/redmi.scm"), `(define %machine '((id . "redmi")))`)
	m := mustLoad(t, dir)
	c, err := m.Collection("machines/redmi.scm#%machine")
	if err != nil {
		t.Fatal(err)
	}
	if c.Descriptor != "" {
		t.Errorf("Descriptor = %q, want empty without a machines section", c.Descriptor)
	}
	if c.Title != "machine" {
		t.Errorf("Title = %q", c.Title)
	}
}

// loadAfterChanges copies the fixture, applies the edits and loads it again,
// so a round trip is checked against the file on disk.
func loadAfterChanges(t *testing.T, src string, changes []Change) *Model {
	t.Helper()
	dir := t.TempDir()
	err := filepath.WalkDir(src, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		target := filepath.Join(dir, rel)
		if d.IsDir() {
			return os.MkdirAll(target, 0o755)
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		return os.WriteFile(target, data, 0o644)
	})
	if err != nil {
		t.Fatal(err)
	}
	for _, change := range changes {
		writeTestFile(t, filepath.Join(dir, filepath.FromSlash(change.File)), string(change.New))
	}
	return mustLoad(t, dir)
}

func TestComputedLoadsUseBindingsAtTheLoad(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(load later)
(define later "too-early.scm")
(load "selector.scm")
(load selected)
(define selected (getenv "UNKNOWN"))
(load selected)
(define (procedure) "not-a-path.scm")
(load procedure)
(define only-system "system-only.scm")`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), `(load only-system)
(load "selector.scm")
(load selected)`)
	writeTestFile(t, filepath.Join(dir, "selector.scm"), `(define selected "correct.scm")`)
	writeTestFile(t, filepath.Join(dir, "correct.scm"), "")
	m := mustLoad(t, dir)
	if len(m.Issues) != 0 || !slices.Equal(m.LoadOrder, []string{"config.scm", "selector.scm", "correct.scm", "home.scm"}) {
		t.Fatalf("order %v, issues %+v", m.LoadOrder, m.Issues)
	}
}

func TestReplayedLoadUsesCurrentEntryBindings(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(define selected "one.scm")
(load "selector.scm")
(set! selected "two.scm")
(load "selector.scm")
(load selected)`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), `(define selected "home-module.scm")
(load "selector.scm")
(load selected)`)
	writeTestFile(t, filepath.Join(dir, "selector.scm"), `(load selected)
(set! selected "after-selector.scm")`)
	for _, file := range []string{"one.scm", "two.scm", "after-selector.scm", "home-module.scm"} {
		writeTestFile(t, filepath.Join(dir, file), "")
	}
	m := mustLoad(t, dir)
	want := []string{"config.scm", "selector.scm", "one.scm", "two.scm", "after-selector.scm", "home.scm", "home-module.scm"}
	if len(m.Issues) != 0 || !slices.Equal(m.LoadOrder, want) {
		t.Fatalf("order %v, issues %+v", m.LoadOrder, m.Issues)
	}
}
