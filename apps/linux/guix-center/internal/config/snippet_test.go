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
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const snippetCustom = "modules/packages/custom.scm"

// 模块文件混放四种顶层 define：带两行文档的包变量、define-public 的包集合、
// 服务集合和过程定义；入口的 %system 不是集合。
const snippetCustomSrc = `(define-module (packages custom)
  #:use-module (gnu packages)
  #:use-module (gnu services))

;;; 我的自定义包。
;;; 第二行文档。
(define my-pkg
  (package
   (name "my-pkg")
   (version "1.0")
   (source #f)
   (build-system gnu-build-system)
   (synopsis "example")
   (description "example")
   (license #f)
   (home-page "")))

(define-public %custom-packages
  (list my-pkg "curl"))

(define %custom-services
  (list (service openssh-service-type)))

;; 单分号注释不算文档块。
(define (helper x) (* x 2))
`

const snippetEntrySrc = `;;; 入口文件。
(use-modules (gnu)
             (gnu services)
             (guix gexp))

(load "modules/packages/custom.scm")

(define %system
  (operating-system
   (host-name "snippet")
   (services (append %base-services
                     %custom-services))
   (packages (append %base-packages))))
%system
`

func snippetRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), snippetEntrySrc)
	writeTestFile(t, filepath.Join(dir, snippetCustom), snippetCustomSrc)
	return dir
}

func TestSourceSnippet(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	tests := []struct {
		name     string
		collID   string
		prefix   string
		contains string
	}{
		{"集合 %custom-services", snippetCustom + "#%custom-services", "(define %custom-services\n  (list (service openssh-service-type)))\n", ""},
		{"非集合包变量带文档块", snippetCustom + "#my-pkg", ";;; 我的自定义包。\n;;; 第二行文档。\n(define my-pkg\n", "(home-page \"\")))"},
		{"非集合 %system 无文档块", "config.scm#%system", "(define %system\n  (operating-system", "(packages (append %base-packages))))"},
		{"过程定义吸收 ;; 注释行", snippetCustom + "#helper", ";; 单分号注释不算文档块。\n(define (helper x) (* x 2))\n", ""},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, err := m.SourceSnippet(tt.collID)
			if err != nil {
				t.Fatalf("SourceSnippet(%q): %v", tt.collID, err)
			}
			if !strings.HasPrefix(got, tt.prefix) {
				t.Errorf("前缀不对\n got: %q\nwant: %q", got, tt.prefix)
			}
			if tt.contains != "" && !strings.Contains(got, tt.contains) {
				t.Errorf("缺少 %q", tt.contains)
			}
			if strings.Count(got, "(define") != 1 {
				t.Errorf("片段应恰好一个 define: %q", got)
			}
		})
	}
}

func TestSourceSnippetNotFound(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	for _, id := range []string{
		snippetCustom + "#nope",
		"nope.scm#%system",
		"config.scm#",
		"#%system",
		"%system",
		"config.scm#toggle/nope",
	} {
		if _, err := m.SourceSnippet(id); !errors.Is(err, errs.ErrNotFound) {
			t.Errorf("SourceSnippet(%q) = %v, want ErrNotFound", id, err)
		}
	}
}

func TestReplaceSnippetFileDefine(t *testing.T) {
	dir := snippetRepo(t)
	m := mustLoad(t, dir)
	tests := []struct {
		name   string
		collID string
		old    string
		new    string
		want   string
	}{
		{"非集合包变量", snippetCustom + "#my-pkg", `(version "1.0")`, `(version "2.0")`, `(version "2.0")`},
		{"非集合 %system", "config.scm#%system", `(host-name "snippet")`, `(host-name "renamed")`, `(host-name "renamed")`},
		{"集合 %custom-services", snippetCustom + "#%custom-services", "(service openssh-service-type))", "(service openssh-service-type)\n       (service ntp-service-type))", "(service ntp-service-type))"},
		{"非集合 define-public", snippetCustom + "#%custom-packages", `"curl"`, `"git"`, `(list my-pkg "git")`},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			src, err := m.SourceSnippet(tt.collID)
			if err != nil {
				t.Fatalf("SourceSnippet: %v", err)
			}
			if !strings.Contains(src, tt.old) {
				t.Fatalf("片段缺少 %q: %q", tt.old, src)
			}
			edited := strings.Replace(src, tt.old, tt.new, 1)
			changes, err := m.ReplaceSnippet(tt.collID, edited)
			if err != nil {
				t.Fatalf("ReplaceSnippet: %v", err)
			}
			if len(changes) != 1 {
				t.Fatalf("want 1 change, got %d", len(changes))
			}
			if !strings.Contains(string(changes[0].New), tt.want) {
				t.Errorf("写入内容缺少 %q", tt.want)
			}
			if !strings.Contains(string(changes[0].New), tt.new) {
				t.Errorf("写入内容缺少 %q", tt.new)
			}
			after := loadAfterChanges(t, dir, changes)
			got, err := after.SourceSnippet(tt.collID)
			if err != nil {
				t.Fatalf("round-trip SourceSnippet: %v", err)
			}
			if got != edited {
				t.Errorf("round-trip 片段不一致\n got: %q\nwant: %q", got, edited)
			}
		})
	}
}

func TestReplaceSnippetFileDefineValidation(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	pkgID := snippetCustom + "#my-pkg"
	src, err := m.SourceSnippet(pkgID)
	if err != nil {
		t.Fatalf("SourceSnippet: %v", err)
	}
	tests := []struct {
		name   string
		collID string
		text   string
		want   error
	}{
		{"非集合改名", pkgID, strings.Replace(src, "my-pkg", "other-pkg", 1), errs.ErrValidation},
		{"非集合形状破坏", pkgID, "(define my-pkg (package", errs.ErrValidation},
		{"非集合未知 define", snippetCustom + "#nope", src, errs.ErrNotFound},
		{"集合未知", snippetCustom + "#nope", src, errs.ErrNotFound},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			changes, err := m.ReplaceSnippet(tt.collID, tt.text)
			if !errors.Is(err, tt.want) {
				t.Fatalf("ReplaceSnippet(%q) = %v, want %v", tt.collID, err, tt.want)
			}
			if changes != nil {
				t.Errorf("失败时不应有 change: %v", changes)
			}
		})
	}
}

func TestLocateDefineInFileDuplicate(t *testing.T) {
	src, err := sexp.Parse([]byte("(define x 1)\n(define x 2)\n"))
	if err != nil {
		t.Fatal(err)
	}
	f := &File{Path: "a.scm", Data: []byte("(define x 1)\n(define x 2)\n"), Src: src}
	if _, err := locateDefineInFile(f, "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("重复 define = %v, want ErrUnsupportedShape", err)
	}
	if _, err := locateDefineInFile(f, "y"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("缺失 define = %v, want ErrNotFound", err)
	}
	if _, err := locateDefineInFile(nil, "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("nil file = %v, want ErrNotFound", err)
	}
}

func TestFileDefines(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	tests := []struct {
		rel  string
		want []DefineLocation
	}{
		{snippetCustom, []DefineLocation{
			{File: snippetCustom, Define: "my-pkg", Line: 7, EndLine: 16},
			{File: snippetCustom, Define: "%custom-packages", Line: 18, EndLine: 19},
			{File: snippetCustom, Define: "%custom-services", Line: 21, EndLine: 22},
			{File: snippetCustom, Define: "helper", Line: 25, EndLine: 25},
		}},
		{"config.scm", []DefineLocation{{File: "config.scm", Define: "%system", Line: 8, EndLine: 13}}},
	}
	for _, tt := range tests {
		t.Run(tt.rel, func(t *testing.T) {
			got := m.FileDefines(tt.rel)
			if len(got) != len(tt.want) {
				t.Fatalf("got %d defines (%v), want %d", len(got), got, len(tt.want))
			}
			data := m.Files[tt.rel].Data
			for i, w := range tt.want {
				if got[i].File != w.File || got[i].Define != w.Define || got[i].Line != w.Line || got[i].EndLine != w.EndLine {
					t.Errorf("[%d] = %+v, want %+v", i, got[i], w)
				}
				span := string(data[got[i].Start:got[i].End])
				if !strings.HasPrefix(span, "(define") || !strings.HasSuffix(span, ")") {
					t.Errorf("[%d] 字节区间 %q 不是完整 define", i, span)
				}
				if l, _ := m.Files[tt.rel].Src.LineCol(got[i].Start); l != w.Line {
					t.Errorf("[%d] Start 落在第 %d 行, want %d", i, l, w.Line)
				}
			}
		})
	}
	if got := m.FileDefines("nope.scm"); got != nil {
		t.Errorf("未加载文件 = %v, want nil", got)
	}
}

func TestScanDefines(t *testing.T) {
	tests := []struct {
		name string
		data string
		want []DefineLocation
	}{
		{"空文件", "", nil},
		{"无法解析", "(define x", nil},
		{"define-public 多行", ";; doc\n(define-public %pkgs\n  (list \"a\"\n        \"b\"))\n(define y 1)", []DefineLocation{
			{File: "f.scm", Define: "%pkgs", Line: 2, EndLine: 4},
			{File: "f.scm", Define: "y", Line: 5, EndLine: 5},
		}},
		{"非 define 不计", "(use-modules (gnu))\n(list 1 2)\n", nil},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := ScanDefines("f.scm", []byte(tt.data))
			if len(got) != len(tt.want) {
				t.Fatalf("got %v, want %v", got, tt.want)
			}
			data := []byte(tt.data)
			for i, w := range tt.want {
				if got[i].File != w.File || got[i].Define != w.Define || got[i].Line != w.Line || got[i].EndLine != w.EndLine {
					t.Errorf("[%d] = %+v, want %+v", i, got[i], w)
				}
				span := string(data[got[i].Start:got[i].End])
				if !strings.HasPrefix(span, "(define") || !strings.HasSuffix(span, ")") {
					t.Errorf("[%d] 字节区间 %q 不是完整 define", i, span)
				}
			}
		})
	}
}

func TestLocateDefine(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	tests := []struct {
		name   string
		define string
		want   DefineLocation
		ok     bool
	}{
		{"模块文件", "my-pkg", DefineLocation{File: snippetCustom, Define: "my-pkg", Line: 7, EndLine: 16}, true},
		{"入口文件", "%system", DefineLocation{File: "config.scm", Define: "%system", Line: 8, EndLine: 13}, true},
		{"集合 define", "%custom-services", DefineLocation{File: snippetCustom, Define: "%custom-services", Line: 21, EndLine: 22}, true},
		{"不存在", "nope", DefineLocation{}, false},
		{"空名", "", DefineLocation{}, false},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, ok := m.LocateDefine(tt.define)
			if ok != tt.ok {
				t.Fatalf("ok = %v, want %v", ok, tt.ok)
			}
			if got.File != tt.want.File || got.Define != tt.want.Define || got.Line != tt.want.Line || got.EndLine != tt.want.EndLine {
				t.Errorf("= %+v, want %+v", got, tt.want)
			}
		})
	}
}

func TestLocateDefineLastFileWins(t *testing.T) {
	a, _ := sexp.Parse([]byte("(define x (list 1))\n"))
	b, _ := sexp.Parse([]byte("(define x (list 1 2))\n"))
	m := &Model{
		Files: map[string]*File{
			"a.scm": {Path: "a.scm", Src: a},
			"b.scm": {Path: "b.scm", Src: b},
		},
		LoadOrder: []string{"a.scm", "b.scm"},
	}
	got, ok := m.LocateDefine("x")
	if !ok || got.File != "b.scm" {
		t.Fatalf("= %+v, %v; want b.scm", got, ok)
	}
	m.LoadOrder = []string{"b.scm", "a.scm"}
	if got, _ := m.LocateDefine("x"); got.File != "a.scm" {
		t.Errorf("LoadOrder 反过来应得 a.scm, got %s", got.File)
	}
}

func TestLocateCollection(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	tests := []struct {
		name   string
		collID string
		want   DefineLocation
		ok     bool
	}{
		{"集合", snippetCustom + "#%custom-services", DefineLocation{File: snippetCustom, Define: "%custom-services", Line: 21, EndLine: 22}, true},
		{"环境级集合无 define", "config.scm#%system/services", DefineLocation{File: "config.scm", Define: "", Line: 11, EndLine: 12}, true},
		{"非集合 file#define", "config.scm#%system", DefineLocation{File: "config.scm", Define: "%system", Line: 8, EndLine: 13}, true},
		{"非集合过程", snippetCustom + "#helper", DefineLocation{File: snippetCustom, Define: "helper", Line: 25, EndLine: 25}, true},
		{"不存在", "config.scm#nope", DefineLocation{}, false},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, ok := m.LocateCollection(tt.collID)
			if ok != tt.ok {
				t.Fatalf("ok = %v, want %v", ok, tt.ok)
			}
			if got.File != tt.want.File || got.Define != tt.want.Define || got.Line != tt.want.Line || got.EndLine != tt.want.EndLine {
				t.Errorf("= %+v, want %+v", got, tt.want)
			}
		})
	}
	var nilModel *Model
	if _, ok := nilModel.LocateCollection(snippetCustom + "#my-pkg"); ok {
		t.Error("nil model 应返回 false")
	}
}

func TestLocateField(t *testing.T) {
	m := mustLoad(t, snippetRepo(t))
	entry := m.Files["config.scm"]
	tests := []struct {
		name    string
		fieldID string
		line    int
		endLine int
		text    string
		ok      bool
	}{
		{"单行值", "config.scm#define/%system/host-name", 10, 10, `"snippet"`, true},
		{"不存在", "config.scm#define/%system/nope", 0, 0, "", false},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, ok := m.LocateField(tt.fieldID)
			if ok != tt.ok {
				t.Fatalf("ok = %v, want %v", ok, tt.ok)
			}
			if !ok {
				return
			}
			if got.File != "config.scm" || got.Define != "" || got.Line != tt.line || got.EndLine != tt.endLine {
				t.Errorf("= %+v, want %s:%d-%d", got, "config.scm", tt.line, tt.endLine)
			}
			if text := string(entry.Data[got.Start:got.End]); text != tt.text {
				t.Errorf("字节区间 = %q, want %q", text, tt.text)
			}
		})
	}
}

// TestSnippetDefineNameShape covers the relaxed validation: procedure and
// syntax defines are legal snippet shapes, illegal arities stay closed.
func TestSnippetDefineNameShape(t *testing.T) {
	tests := []struct {
		name string
		text string
		want string
	}{
		{"变量 define", "(define %x 1)", "%x"},
		{"变量 define-public", "(define-public %x 1)", "%x"},
		{"变量 define*", "(define* %x 1)", "%x"},
		{"过程 define", "(define (f x) x)", "f"},
		{"过程 define*", "(define* (f x #:key y) x)", "f"},
		{"过程 define-public", "(define-public (f) 1)", "f"},
		{"语法 define-syntax", "(define-syntax m (lambda (x) x))", "m"},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			got, err := SnippetDefineName(tc.text)
			if err != nil {
				t.Fatalf("SnippetDefineName(%q): %v", tc.text, err)
			}
			if got != tc.want {
				t.Errorf("name = %q, want %q", got, tc.want)
			}
		})
	}

	bad := []struct {
		name string
		text string
	}{
		{"空", ""},
		{"非 define", "(use-modules (gnu))"},
		{"多 form", "(define x 1) (define y 2)"},
		{"变量无值", "(define x)"},
		{"变量多值", "(define x 1 2)"},
		{"过程无体", "(define (f x))"},
		{"向量数据", "#(define x 1)"},
	}
	for _, tc := range bad {
		t.Run("拒绝/"+tc.name, func(t *testing.T) {
			if _, err := SnippetDefineName(tc.text); !errors.Is(err, errs.ErrValidation) {
				t.Errorf("SnippetDefineName(%q) = %v, want ErrValidation", tc.text, err)
			}
		})
	}
}

// TestReplaceSnippetProcedureDefine edits the procedure define of the
// fixture file through its file#define id, and proves a variable define
// rejects a procedure replacement while a procedure define accepts one.
func TestReplaceSnippetProcedureDefine(t *testing.T) {
	dir := snippetRepo(t)
	m := mustLoad(t, dir)
	helperID := snippetCustom + "#helper"

	src, err := m.SourceSnippet(helperID)
	if err != nil {
		t.Fatalf("SourceSnippet: %v", err)
	}
	if !strings.Contains(src, ";; 单分号注释不算文档块。") == strings.Contains(src, "(define (helper x) (* x 2))") {
		t.Logf("helper 片段: %q", src)
	}
	edited := strings.Replace(src, "(* x 2)", "(* x 3)", 1)
	changes, err := m.ReplaceSnippet(helperID, edited)
	if err != nil {
		t.Fatalf("过程 define 替换: %v", err)
	}
	if len(changes) != 1 || !strings.Contains(string(changes[0].New), "(* x 3)") {
		t.Fatalf("changes = %+v", changes)
	}
	after := loadAfterChanges(t, dir, changes)
	got, err := after.SourceSnippet(helperID)
	if err != nil {
		t.Fatalf("round-trip: %v", err)
	}
	if got != edited {
		t.Errorf("round-trip 不一致\n got: %q\nwant: %q", got, edited)
	}

	// 变量 define 拒绝被过程 define 覆盖；过程 define 接受同名过程替换。
	pkgID := snippetCustom + "#my-pkg"
	pkgSrc, err := m.SourceSnippet(pkgID)
	if err != nil {
		t.Fatal(err)
	}
	lines := strings.SplitN(pkgSrc, "(define my-pkg", 2)
	if len(lines) != 2 {
		t.Fatalf("包片段形状异常: %q", pkgSrc)
	}
	asProc := lines[0] + "(define (my-pkg)" + lines[1]
	if _, err := m.ReplaceSnippet(pkgID, asProc); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("变量被过程覆盖 err = %v, want ErrValidation", err)
	}
	if _, err := m.ReplaceSnippet(helperID, "(define helper 42)"); err != nil {
		t.Errorf("过程目标改为变量 define 不应被形状规则拒绝（同名规则仍校验）: %v", err)
	}
}
