// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// specAnchorRepo is the converged package collection: a specifications
// anchor with spec strings and a variable list anchor with a replacement
// package the repository defines itself.
const specAnchorRepo = "testdata/spec-anchor"

const specAnchorID = "config.scm#%system-packages"

func TestSpecAnchorCollection(t *testing.T) {
	m := mustLoad(t, specAnchorRepo)
	c, err := m.Collection(specAnchorID)
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != Packages {
		t.Fatalf("kind = %s, want packages", c.Kind)
	}
	if got := packageValues(c); !equalStrings(got, []string{"a", "b:doc", "my-fix"}) {
		t.Fatalf("items = %v, want [a b:doc my-fix]", got)
	}
	wantRefs := []bool{false, false, true}
	if len(c.VarRefs) != len(wantRefs) {
		t.Fatalf("VarRefs = %v, want %v", c.VarRefs, wantRefs)
	}
	for i, want := range wantRefs {
		if got := c.IsVarRef(i); got != want {
			t.Errorf("IsVarRef(%d) = %v, want %v", i, got, want)
		}
	}
	if c.IsVarRef(-1) || c.IsVarRef(len(c.Items)) {
		t.Errorf("越界索引不该是变量引用")
	}
}

func TestSpecAnchorAddPackage(t *testing.T) {
	m := mustLoad(t, specAnchorRepo)
	c, err := m.Collection(specAnchorID)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddPackage(c.ID, "c")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `(specifications->packages '("a" "b:doc" "c"))`) {
		t.Errorf("新规格没有落进规格锚点末尾:\n%s", got)
	}
	if !strings.Contains(got, "(list my-fix)") {
		t.Errorf("追加改动了替换包锚点:\n%s", got)
	}
	checkValidChange(t, changes[0])
	checkGolden(t, "spec-anchor-add-package.scm", changes[0].New)

	after := loadEdited(t, changes[0].New)
	edited, err := after.Collection(specAnchorID)
	if err != nil {
		t.Fatal(err)
	}
	if got := packageValues(edited); !equalStrings(got, []string{"a", "b:doc", "c", "my-fix"}) {
		t.Errorf("回读 items = %v, want [a b:doc c my-fix]", got)
	}
	if !edited.IsVarRef(3) || edited.IsVarRef(2) {
		t.Errorf("回读 VarRefs = %v", edited.VarRefs)
	}
}

func TestSpecAnchorAddPackageToEmptySpecList(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %extra-packages
  (append (specifications->packages '())
          (list my-fix)))
`)
	changes, err := m.AddPackage("config.scm#%extra-packages", "fd")
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(specifications->packages '("fd"))`) {
		t.Errorf("新规格没有落进空规格锚点:\n%s", got)
	}
	if got := string(changes[0].New); !strings.Contains(got, "(list my-fix)") {
		t.Errorf("追加改动了替换包锚点:\n%s", got)
	}
	checkValidChange(t, changes[0])
}

func TestSpecAnchorAddPackageMultiline(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %extra-packages
  (append
   (specifications->packages
    '(;; 基础
      "a"
      "b:doc"))
   (list my-fix)))
`)
	changes, err := m.AddPackage("config.scm#%extra-packages", "c")
	if err != nil {
		t.Fatal(err)
	}
	checkValidChange(t, changes[0])
	checkGolden(t, "spec-anchor-add-package-multiline.scm", changes[0].New)
	after := loadEdited(t, changes[0].New)
	edited, err := after.Collection("config.scm#%extra-packages")
	if err != nil {
		t.Fatal(err)
	}
	if got := packageValues(edited); !equalStrings(got, []string{"a", "b:doc", "c", "my-fix"}) {
		t.Errorf("回读 items = %v, want [a b:doc c my-fix]", got)
	}
}

// TestSpecAnchorRemoveItem keeps RemoveItem node-driven: both the spec
// entries inside the quoted list and the variable of the list anchor come
// out by index.
func TestSpecAnchorRemoveItem(t *testing.T) {
	tests := []struct {
		name   string
		index  int
		golden string
		want   string
		absent string
	}{
		{name: "spec", index: 0, golden: "spec-anchor-remove-spec.scm", want: `'("b:doc")`, absent: `'("a"`},
		{name: "var-ref", index: 2, golden: "spec-anchor-remove-var.scm", want: "(list)", absent: "(list my-fix)"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, specAnchorRepo)
			c, err := m.Collection(specAnchorID)
			if err != nil {
				t.Fatal(err)
			}
			before := len(c.Items)
			changes, err := m.RemoveItem(c.ID, test.index)
			if err != nil {
				t.Fatal(err)
			}
			got := string(changes[0].New)
			if !strings.Contains(got, test.want) {
				t.Errorf("移除后缺少 %q:\n%s", test.want, got)
			}
			if strings.Contains(got, test.absent) {
				t.Errorf("移除后仍有 %q:\n%s", test.absent, got)
			}
			checkValidChange(t, changes[0])
			checkGolden(t, test.golden, changes[0].New)
			after := loadEdited(t, changes[0].New)
			edited, err := after.Collection(specAnchorID)
			if err != nil {
				t.Fatal(err)
			}
			if len(edited.Items) != before-1 {
				t.Errorf("回读 items = %v", packageValues(edited))
			}
		})
	}
}

// TestPackageVarRefForms pins the three forms the interface tells apart: a
// spec string, a channel package variable that has the spec shape, and a
// variable the repository defines or writes as a %-variable.
func TestPackageVarRefForms(t *testing.T) {
	tests := []struct {
		name   string
		source string
		want   []string
		refs   []bool
	}{
		{
			name:   "spec strings",
			source: `(define %extra-packages (specifications->packages '("fd" "kitty:terminfo")))`,
			want:   []string{"fd", "kitty:terminfo"},
			refs:   nil,
		},
		{
			name:   "channel variable of spec shape",
			source: `(define %extra-packages (list emacs))`,
			want:   []string{"emacs"},
			refs:   nil,
		},
		{
			name: "repository define",
			source: `(define my-fix (package (name "blue-fix")))
(define %extra-packages (append (specifications->packages '("a")) (list my-fix)))`,
			want: []string{"a", "my-fix"},
			refs: []bool{false, true},
		},
		{
			name:   "percent variable",
			source: `(define %extra-packages (list %custom-packages))`,
			want:   []string{"%custom-packages"},
			refs:   []bool{true},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := loadConfigSource(t, "(use-modules (gnu))\n"+test.source+"\n")
			c, err := m.Collection("config.scm#%extra-packages")
			if err != nil {
				t.Fatal(err)
			}
			if got := packageValues(c); !equalStrings(got, test.want) {
				t.Fatalf("items = %v, want %v", got, test.want)
			}
			if len(c.VarRefs) != len(test.refs) {
				t.Fatalf("VarRefs = %v, want %v", c.VarRefs, test.refs)
			}
			for i, want := range test.refs {
				if got := c.IsVarRef(i); got != want {
					t.Errorf("IsVarRef(%d) = %v, want %v", i, got, want)
				}
			}
		})
	}
}

// TestValidatePackageSpec pins the accepted spec shapes and the refused
// characters.
func TestValidatePackageSpec(t *testing.T) {
	ok := []string{"emacs", "emacs@30.1", "guile:debug", "emacs@30.1:debug", "kitty:terminfo"}
	for _, spec := range ok {
		if err := validatePackageSpec(spec); err != nil {
			t.Errorf("validatePackageSpec(%q) = %v, want nil", spec, err)
		}
	}
	bad := []string{"", "bad spec", "bad\tspec", "bad\nspec", `bad"spec`, "bad;spec", "bad(spec", "emacs@", "@30.1", "guile:", "a@b@c"}
	for _, spec := range bad {
		err := validatePackageSpec(spec)
		if !errors.Is(err, errs.ErrValidation) {
			t.Errorf("validatePackageSpec(%q) = %v, want ErrValidation", spec, err)
		}
	}
}

// TestSpecAnchorFieldListInsert keeps ListInsert on a field working when
// the anchor is a specifications call: the item lands in its quoted list.
func TestSpecAnchorFieldListInsert(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "spec-field")
   (kernel-arguments (append (specifications->manifest '("a"))
                             %default-kernel-arguments))))
%system
`)
	f := fieldByID(t, m, kernelArgsID)
	if len(f.Anchors) != 2 || !f.Anchors[0].Editable || f.Anchors[0].Head != "specifications->manifest" {
		t.Fatalf("anchors = %+v", f.Anchors)
	}
	changes, err := m.ListInsert(kernelArgsID, 0, `"b"`)
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(specifications->manifest '("a" "b"))`) {
		t.Errorf("条目没有落进引号列表:\n%s", got)
	}
	checkValidChange(t, changes[0])

	// The model holds the bytes from load time, so removing goes through
	// a reload of the inserted source.
	m = loadEdited(t, changes[0].New)
	changes, err = m.ListRemove(kernelArgsID, 0, 0)
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(specifications->manifest '("b"))`) {
		t.Errorf("条目没有从引号列表移除:\n%s", got)
	}
	checkValidChange(t, changes[0])
}

func TestInstallerPackageCalls(t *testing.T) {
	const expr = "(specification->package \"icewm\")"
	for _, list := range []string{"(list " + expr + ")", "(append (list " + expr + ") %base-packages)"} {
		src := "(use-modules (gnu))\n(operating-system (packages " + list + "))\n"
		const id = "config.scm#packages"
		m := loadConfigSource(t, src)
		col, err := m.Collection(id)
		if err != nil || len(col.Items) != 1 || col.Items[0].Value != "icewm" {
			t.Fatalf("read %s: %v, %v", list, col, err)
		}
		changes, err := m.AddPackage(id, "ripgrep")
		if err != nil {
			t.Fatal(err)
		}
		expected := strings.Replace(src, expr, expr+" (specification->package \"ripgrep\")", 1)
		if string(changes[0].New) != expected {
			t.Fatalf("add: %s", changes[0].New)
		}
		edited := loadEdited(t, changes[0].New)
		changes, err = edited.CollectionSetItem(id, 1, "fd")
		if err != nil || string(changes[0].New) != strings.Replace(expected, "ripgrep", "fd", 1) {
			t.Fatalf("rename: %v, %v", changes, err)
		}
		changes, err = edited.RemoveItem(id, 1)
		if err != nil || string(changes[0].New) != src {
			t.Fatalf("remove: %v, %v", changes, err)
		}
		if _, err := m.AddPackage(id, "kitty:terminfo"); !errors.Is(err, errs.ErrUnsupportedShape) {
			t.Fatalf("single-output conversion: %v", err)
		}
	}
}
