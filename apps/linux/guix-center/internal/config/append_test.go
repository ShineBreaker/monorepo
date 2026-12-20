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

const appendRepo = "testdata/append"

// appendNestedSource has a nested (append …) as the first anchor: it is a
// list but not a plain (list …), so it stays read-only.
const appendNestedSource = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "nested")
   (kernel-arguments
    (append (append (list "a") %inner)
            %default-kernel-arguments))))
`

const appendMultilineSource = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "multi")
   (kernel-arguments
    (append (list "a")
            (list "quiet"
                  "loglevel=0")
            %default-kernel-arguments))))
`

const appendConsStarSource = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "cons")
   (kernel-arguments (cons* "a" "b" %default-kernel-arguments))))
`

const appendConsStarSingleSource = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "cons-one")
   (kernel-arguments (cons* "a" %default-kernel-arguments))))
`

const appendQuotedSource = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "quoted")
   (kernel-arguments '(append (list "a") %default-kernel-arguments))))
`

const appendQuotedConsStarSource = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "quoted-cons")
   (kernel-arguments '(cons* "a" %default-kernel-arguments))))
`

func loadEdited(t *testing.T, data []byte) *Model {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), string(data))
	return mustLoad(t, dir)
}

func collectionByKind(t *testing.T, m *Model, kind Kind) *Collection {
	t.Helper()
	for i := range m.Collections {
		if m.Collections[i].Kind == kind {
			return &m.Collections[i]
		}
	}
	t.Fatalf("缺少 %s 集合: %+v", kind, m.Collections)
	return nil
}

func TestAppendFieldModel(t *testing.T) {
	m := mustLoad(t, appendRepo)
	f := fieldByID(t, m, kernelArgsID)
	if !f.Append {
		t.Fatalf("kernel-arguments 没有标成 append: %+v", f)
	}
	if len(f.Anchors) != 3 {
		t.Fatalf("Anchors = %d, want 3: %+v", len(f.Anchors), f.Anchors)
	}
	if a := f.Anchors[0]; !a.Editable || a.Head != "list" || len(a.Items) != 1 {
		t.Errorf("anchor 0 = %+v", a)
	}
	if a := f.Anchors[1]; !a.Editable || a.Head != "list" || len(a.Items) != 2 {
		t.Errorf("anchor 1 = %+v", a)
	}
	if a := f.Anchors[2]; a.Editable || a.Head != "" {
		t.Errorf("符号引用应该只读: %+v", a)
	}
	if _, err := m.SetField(kernelArgsID, "quiet"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetField 应继续拒绝复合值: %v", err)
	}

	m = loadConfigSource(t, appendConsStarSource)
	f = fieldByID(t, m, kernelArgsID)
	if !f.Append || len(f.Anchors) != 1 || f.Anchors[0].Head != "cons*" || !f.Anchors[0].Editable {
		t.Fatalf("cons* 字段 = %+v", f)
	}
	if len(f.Anchors[0].Items) != 2 {
		t.Errorf("cons* 前导元素 = %d, want 2", len(f.Anchors[0].Items))
	}

	m = loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "plain")
   (kernel-arguments (list "quiet"))))
`)
	if f := fieldByID(t, m, kernelArgsID); f.Append || len(f.Anchors) != 0 {
		t.Errorf("普通 (list …) 不该是 append: %+v", f)
	}
}

func TestListInsert(t *testing.T) {
	tests := []struct {
		name     string
		source   string // "" loads testdata/append
		anchor   int
		item     string
		contains []string
	}{
		{
			name:     "second list",
			anchor:   1,
			item:     `"nowatchdog"`,
			contains: []string{`(list "quiet" "loglevel=0" "nowatchdog")`, `%default-kernel-arguments`},
		},
		{
			name:     "computed element list",
			anchor:   0,
			item:     `"nowatchdog"`,
			contains: []string{`(list (string-append "resume=" %swap-uuid) "nowatchdog")`},
		},
		{
			name:     "one-line list grows",
			source:   appendMultilineSource,
			anchor:   0,
			item:     `"b"`,
			contains: []string{`(list "a" "b")`},
		},
		{
			name:     "multiline list aligns",
			source:   appendMultilineSource,
			anchor:   1,
			item:     `"nowatchdog"`,
			contains: []string{"(list \"quiet\"\n                  \"loglevel=0\"\n                  \"nowatchdog\")"},
		},
		{
			name:     "cons* chain",
			source:   appendConsStarSource,
			anchor:   0,
			item:     `"c"`,
			contains: []string{`(cons* "a" "b" "c" %default-kernel-arguments)`},
		},
		{
			name:     "quoted append",
			source:   appendQuotedSource,
			anchor:   0,
			item:     `"b"`,
			contains: []string{`'(append (list "a" "b") %default-kernel-arguments)`},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			var m *Model
			if tc.source == "" {
				m = mustLoad(t, appendRepo)
			} else {
				m = loadConfigSource(t, tc.source)
			}
			changes, err := m.ListInsert(kernelArgsID, tc.anchor, tc.item)
			if err != nil {
				t.Fatal(err)
			}
			if len(changes) != 1 {
				t.Fatalf("changes = %d, want 1", len(changes))
			}
			change := changes[0]
			if change.File != "config.scm" {
				t.Errorf("File = %q", change.File)
			}
			checkValidChange(t, change)
			got := string(change.New)
			for _, want := range tc.contains {
				if !strings.Contains(got, want) {
					t.Errorf("缺少 %q:\n%s", want, got)
				}
			}
			after := loadEdited(t, change.New)
			f := fieldByID(t, after, kernelArgsID)
			if !f.Append {
				t.Fatalf("回读不再是 append: %+v", f)
			}
			items := f.Anchors[tc.anchor].Items
			if len(items) == 0 {
				t.Fatalf("回读 anchor %d 没有元素", tc.anchor)
			}
			if last := strings.TrimSpace(string(after.Files["config.scm"].Data[items[len(items)-1].Start:items[len(items)-1].End])); last != tc.item {
				t.Errorf("回读最后一项 = %q, want %q", last, tc.item)
			}
		})
	}
}

func TestListInsertServiceForm(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "svc")
   (kernel-arguments (append (list "a") %default-kernel-arguments))))
`)
	changes, err := m.ListInsert(kernelArgsID, 0, `(service nginx-service-type)`)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `(list "a" (service nginx-service-type))`) {
		t.Errorf("任意形式元素没有插入:\n%s", got)
	}
}

func TestListRemove(t *testing.T) {
	tests := []struct {
		name     string
		source   string // "" loads testdata/append
		anchor   int
		item     int
		contains []string
		absent   []string
		collapse string // the whole field value after the edit
	}{
		{
			name:     "first of second list",
			anchor:   1,
			item:     0,
			contains: []string{`(list "loglevel=0")`},
			absent:   []string{`"quiet"`},
		},
		{
			name:     "last of second list",
			anchor:   1,
			item:     1,
			contains: []string{`(list "quiet")`},
			absent:   []string{`loglevel=0`},
		},
		{
			name:     "computed element",
			anchor:   0,
			item:     0,
			contains: []string{"(append (list)\n"},
			absent:   []string{`resume=`},
		},
		{
			name:     "leaves empty list",
			source:   `(use-modules (gnu))` + "\n" + `(define %system (operating-system (host-name "e") (kernel-arguments (append (list "a") %default-kernel-arguments))))`,
			anchor:   0,
			item:     0,
			contains: []string{`(append (list) %default-kernel-arguments)`},
		},
		{
			name:     "multiline list",
			source:   appendMultilineSource,
			anchor:   1,
			item:     0,
			contains: []string{`(list "loglevel=0")`},
			absent:   []string{`"quiet"`},
		},
		{
			name:     "cons* chain keeps tail",
			source:   appendConsStarSource,
			anchor:   0,
			item:     0,
			contains: []string{`(cons* "b" %default-kernel-arguments)`},
		},
		{
			name:     "cons* single element collapses",
			source:   appendConsStarSingleSource,
			anchor:   0,
			item:     0,
			collapse: `(kernel-arguments %default-kernel-arguments)`,
		},
		{
			name:     "quoted cons* single element collapses",
			source:   appendQuotedConsStarSource,
			anchor:   0,
			item:     0,
			collapse: `(kernel-arguments '%default-kernel-arguments)`,
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			var m *Model
			if tc.source == "" {
				m = mustLoad(t, appendRepo)
			} else {
				m = loadConfigSource(t, tc.source)
			}
			changes, err := m.ListRemove(kernelArgsID, tc.anchor, tc.item)
			if err != nil {
				t.Fatal(err)
			}
			checkValidChange(t, changes[0])
			got := string(changes[0].New)
			for _, want := range tc.contains {
				if !strings.Contains(got, want) {
					t.Errorf("缺少 %q:\n%s", want, got)
				}
			}
			for _, bad := range tc.absent {
				if strings.Contains(got, bad) {
					t.Errorf("仍含 %q:\n%s", bad, got)
				}
			}
			if tc.collapse != "" {
				if !strings.Contains(got, tc.collapse) {
					t.Errorf("缺少 %q:\n%s", tc.collapse, got)
				}
				after := loadEdited(t, changes[0].New)
				if f := fieldByID(t, after, kernelArgsID); f.Append {
					t.Errorf("回读仍是复合值: %+v", f)
				}
				return
			}
			after := loadEdited(t, changes[0].New)
			f := fieldByID(t, after, kernelArgsID)
			if !f.Append {
				t.Fatalf("回读不再是 append: %+v", f)
			}
		})
	}
}

func TestListEditErrors(t *testing.T) {
	m := mustLoad(t, appendRepo)
	for _, anchor := range []int{-1, 2, 9} {
		if _, err := m.ListInsert(kernelArgsID, anchor, `"x"`); !errors.Is(err, errs.ErrUnsupportedShape) {
			t.Errorf("ListInsert anchor %d err = %v, want ErrUnsupportedShape", anchor, err)
		}
		if _, err := m.ListRemove(kernelArgsID, anchor, 0); !errors.Is(err, errs.ErrUnsupportedShape) {
			t.Errorf("ListRemove anchor %d err = %v, want ErrUnsupportedShape", anchor, err)
		}
	}
	if _, err := m.ListRemove(kernelArgsID, 1, 2); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界项错误 = %v", err)
	}
	if _, err := m.ListInsert("config.scm#nope", 0, `"x"`); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未知字段错误 = %v", err)
	}
	for _, item := range []string{"", "   ", `(service x`, `"a" "b"`, `"a`, `"a" ; note`} {
		if _, err := m.ListInsert(kernelArgsID, 1, item); !errors.Is(err, errs.ErrValidation) {
			t.Errorf("ListInsert(%q) err = %v, want ErrValidation", item, err)
		}
	}

	nested := loadConfigSource(t, appendNestedSource)
	if _, err := nested.ListInsert(kernelArgsID, 0, `"x"`); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("嵌套 append 插入 err = %v", err)
	}
	if _, err := nested.ListRemove(kernelArgsID, 0, 0); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("嵌套 append 删除 err = %v", err)
	}

	plain := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "plain")
   (kernel-arguments (list "quiet"))))
`)
	if _, err := plain.ListInsert(kernelArgsID, 0, `"x"`); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("普通列表插入 err = %v", err)
	}
}

func TestAppendCollections(t *testing.T) {
	m := mustLoad(t, appendRepo)
	services := collectionByKind(t, m, Services)
	if len(services.Services) != 2 {
		t.Fatalf("services = %d, want 2", len(services.Services))
	}
	packages := collectionByKind(t, m, Packages)
	if len(packages.Items) != 1 || packages.Items[0].Value != "emacs" {
		t.Fatalf("packages = %+v", packages.Items)
	}

	changes, err := m.AddPackage(packages.ID, "fd")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "(list emacs fd)") {
		t.Errorf("包没有插进第一个 list:\n%s", got)
	}
	if !strings.Contains(got, "%base-packages") {
		t.Errorf("追加改动了 %%base-packages:\n%s", got)
	}
	after := loadEdited(t, changes[0].New)
	if p := collectionByKind(t, after, Packages); len(p.Items) != 2 || p.Items[1].Value != "fd" {
		t.Errorf("回读 packages = %+v", p.Items)
	}

	m = mustLoad(t, appendRepo)
	services = collectionByKind(t, m, Services)
	changes, err = m.AddService(services.ID, "gnu services web", "nginx", false)
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if !strings.Contains(got, "(service nginx-service-type)") {
		t.Errorf("服务没有插进锚定列表:\n%s", got)
	}
	if !strings.Contains(got, "%base-services") {
		t.Errorf("追加改动了 %%base-services:\n%s", got)
	}
	if strings.Count(got, "(gnu services web)") != 1 {
		t.Errorf("use-modules 没有补上:\n%s", got)
	}
	after = loadEdited(t, changes[0].New)
	if s := collectionByKind(t, after, Services); len(s.Services) != 3 {
		t.Errorf("回读 services = %d, want 3", len(s.Services))
	}

	m = mustLoad(t, appendRepo)
	services = collectionByKind(t, m, Services)
	changes, err = m.RemoveItem(services.ID, 0)
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if strings.Contains(got, "syslog-service-type") {
		t.Errorf("服务没有移除:\n%s", got)
	}
	if !strings.Contains(got, "(service openssh-service-type") || !strings.Contains(got, "%base-services") {
		t.Errorf("移除改动了其他部分:\n%s", got)
	}
	after = loadEdited(t, changes[0].New)
	if s := collectionByKind(t, after, Services); len(s.Services) != 1 {
		t.Errorf("回读 services = %d, want 1", len(s.Services))
	}
}

// TestAppendEditsGolden pins the exact bytes of an append edit, so that a
// change to indentation or to the untouched parts shows up in review.
func TestAppendEditsGolden(t *testing.T) {
	tests := []struct {
		name string
		run  func(*testing.T, *Model) ([]Change, error)
	}{
		{"list-insert-second", func(_ *testing.T, m *Model) ([]Change, error) {
			return m.ListInsert(kernelArgsID, 1, `"nowatchdog"`)
		}},
		{"list-remove-quiet", func(_ *testing.T, m *Model) ([]Change, error) {
			return m.ListRemove(kernelArgsID, 1, 0)
		}},
		{"add-service-append", func(t *testing.T, m *Model) ([]Change, error) {
			return m.AddService(collectionByKind(t, m, Services).ID, "gnu services web", "nginx", false)
		}},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, appendRepo)
			changes, err := test.run(t, m)
			if err != nil {
				t.Fatal(err)
			}
			checkValidChange(t, changes[0])
			checkGolden(t, test.name+".scm", changes[0].New)
		})
	}
}

// TestAppendEmptyListAnchors keeps an (append (list) …) collection
// editable: the empty (list) is still the landing for additions.
func TestAppendEmptyListAnchors(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "empty-anchor")
   (packages (append (list) %base-packages))
   (services (append (list) %base-services))))
`)
	packages := collectionByKind(t, m, Packages)
	if len(packages.Items) != 0 {
		t.Fatalf("packages = %+v", packages.Items)
	}
	changes, err := m.AddPackage(packages.ID, "fd")
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, "(append (list fd) %base-packages)") {
		t.Errorf("包没有落进空的 list:\n%s", got)
	}

	m = loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "empty-anchor")
   (packages (append (list) %base-packages))
   (services (append (list) %base-services))))
`)
	services := collectionByKind(t, m, Services)
	changes, err = m.AddService(services.ID, "", "nginx", false)
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, "(append (list (service nginx-service-type)) %base-services)") {
		t.Errorf("服务没有落进空的 list:\n%s", got)
	}
}

// TestAppendDefineEmptyList reads a top-level (append (list) …) whose
// define name carries the kind.
func TestAppendDefineEmptyList(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %extra-packages (append (list) %base-packages))
`)
	packages := collectionByKind(t, m, Packages)
	if packages.ID != "config.scm#%extra-packages" {
		t.Errorf("ID = %q", packages.ID)
	}
	changes, err := m.AddPackage(packages.ID, "fd")
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, "(define %extra-packages (append (list fd) %base-packages))") {
		t.Errorf("包没有落进空的 list:\n%s", got)
	}
}

// TestAppendStringPackageList keeps the quoted form of the packages the
// (list …) anchor already holds.
func TestAppendStringPackageList(t *testing.T) {
	m := loadConfigSource(t, `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "strings")
   (packages (append (list "emacs") %base-packages))))
`)
	packages := collectionByKind(t, m, Packages)
	changes, err := m.AddPackage(packages.ID, "fd")
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(append (list "emacs" "fd") %base-packages)`) {
		t.Errorf("字符串包没有按引号形式追加:\n%s", got)
	}
}

func TestListSet(t *testing.T) {
	m := mustLoad(t, appendRepo)
	changes, err := m.ListSet(kernelArgsID, 1, 0, "\"silent\"")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d, want 1", len(changes))
	}
	text := string(changes[0].New)
	if !strings.Contains(text, `(list "silent" "loglevel=0")`) {
		t.Fatalf("改写未生效:\n%s", text)
	}
	// 第一项原样：计算形式（string-append …）不被碰。
	if !strings.Contains(text, `(string-append "resume=" %swap-uuid)`) {
		t.Fatal("无关元素被改动")
	}
	// 多行文本被拒绝。
	if _, err := m.ListSet(kernelArgsID, 1, 0, "\"a\" \"b\""); err == nil {
		t.Fatal("两个形式的条目应被拒绝")
	}
	// 只读锚点被拒绝。
	if _, err := m.ListSet(kernelArgsID, 2, 0, "\"x\""); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Fatalf("符号引用锚点应报 ErrUnsupportedShape，得到: %v", err)
	}
	// 越界报 ErrNotFound。
	if _, err := m.ListSet(kernelArgsID, 1, 9, "\"x\""); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("越界应报 ErrNotFound，得到: %v", err)
	}
}

func TestListMove(t *testing.T) {
	m := mustLoad(t, appendRepo)
	// (list "quiet" "loglevel=0")：把 quiet 移到 loglevel=0 之后。
	changes, err := m.ListMove(kernelArgsID, 1, 0, 1)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d, want 1", len(changes))
	}
	text := string(changes[0].New)
	if !strings.Contains(text, `(list "loglevel=0" "quiet")`) {
		t.Fatalf("移动后顺序不对:\n%s", text)
	}
	// 未涉及的锚点原样。
	if !strings.Contains(text, `(string-append "resume=" %swap-uuid)`) {
		t.Fatal("无关元素被改动")
	}
	// 原位置移动是无变化。
	if changes, err := m.ListMove(kernelArgsID, 1, 0, 0); err != nil || len(changes) != 0 {
		t.Fatalf("原位移动应无变化: %v %d", err, len(changes))
	}
	// specifications/cons 锚点失败关闭。
	m2 := loadConfigSource(t, appendConsStarSource)
	if _, err := m2.ListMove(kernelArgsID, 0, 0, 1); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Fatalf("cons 链排序应报 ErrUnsupportedShape，得到: %v", err)
	}
}

func TestListMoveMultiline(t *testing.T) {
	m := loadConfigSource(t, appendMultilineSource)
	// 第一个锚点 (list "a") 里只有一项，测第二个锚点两行清单的移动。
	changes, err := m.ListMove(kernelArgsID, 1, 0, 1)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d, want 1", len(changes))
	}
	text := string(changes[0].New)
	qi := strings.Index(text, `"quiet"`)
	li := strings.Index(text, `"loglevel=0"`)
	if qi < 0 || li < 0 || qi < li {
		t.Fatalf("多行清单移动后顺序不对:\n%s", text)
	}
}

// appendScopedSource wraps real service lists in let and begin forms, as
// the home configuration does.
const appendScopedSource = `(use-modules (gnu))
(define %composed-services
  (append
   (list (simple-service 'plain shepherd-root-service-type
                         (list (shepherd-service (provision '(plain)) (start #t)))))
   (let ()
     (list (simple-service 'flatpak-profile-install profile-service-type
                           (list flatpak))))
   (let ((file (local-file "x")))
     (list (simple-service 'hosts hosts-service-type
                           (list (host "127.0.0.1" "local")))))
   (begin
     (list (simple-service 'auto-update shepherd-root-service-type
                           (list (shepherd-service (provision '(auto-update)) (start #t))))))))
`

// appendScopedNegativeSource holds scoped forms that are not service
// lists: they must stay read-only expressions.
const appendScopedNegativeSource = `(use-modules (gnu))
(define %computed-services
  (append
   (list (service syslog-service-type))
   (let ((x 1)) x)
   (let loop ((i 0)) (list (service openssh-service-type)))
   (let ((n 2)) (map (lambda (i) (service nginx-service-type)) (list n)))))
`

// appendBeginDefineSource wraps a service list in a begin inside another
// define, reached through a symbol reference.
const appendBeginDefineSource = `(use-modules (gnu))
(define %auto-services
  (begin
    (list (simple-service 'auto-update shepherd-root-service-type
                          (list (shepherd-service (provision '(auto-update)) (start #t)))))))
(define %composed-services
  (append %auto-services))
`

func TestAppendScopedServiceLists(t *testing.T) {
	m := loadConfigSource(t, appendScopedSource)
	c := collectionByKind(t, m, Services)
	if len(c.Services) != 4 {
		t.Fatalf("services = %d, want 4", len(c.Services))
	}
	for i, service := range c.Services {
		if c.foreignNode(service) {
			t.Errorf("第 %d 个服务不该是外来的", i)
		}
	}
	if cfg := c.ServiceConfig(1); cfg == nil || cfg.Kind != ServiceProfilePkgs {
		t.Errorf("let 里的 profile 包列表 = %+v", cfg)
	}
	if cfg := c.ServiceConfig(2); cfg == nil || cfg.Kind != ServiceHosts {
		t.Errorf("let 里的 hosts = %+v", cfg)
	}
	if len(c.Expressions) != 0 {
		t.Errorf("expressions = %d, want 0", len(c.Expressions))
	}
}

func TestAppendScopedNegative(t *testing.T) {
	m := loadConfigSource(t, appendScopedNegativeSource)
	c := collectionByKind(t, m, Services)
	if len(c.Services) != 1 {
		t.Fatalf("services = %d, want 1", len(c.Services))
	}
	if len(c.Expressions) != 3 {
		t.Errorf("expressions = %d, want 3", len(c.Expressions))
	}
}

func TestAppendBeginThroughDefine(t *testing.T) {
	m := loadConfigSource(t, appendBeginDefineSource)
	c := collectionByKind(t, m, Services)
	if len(c.Services) != 1 {
		t.Fatalf("services = %d, want 1", len(c.Services))
	}
	if !c.foreignNode(c.Services[0]) {
		t.Error("符号引用来的服务应该是外来的")
	}
}
