// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func giDoc(t *testing.T, text string) *repoDoc {
	t.Helper()
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		t.Fatalf("测试样本无法解析: %v\n%s", err, text)
	}
	return &repoDoc{rel: "test.scm", data: []byte(text), src: src}
}

func giTestExports(bySymbol map[string][]string) *giExports {
	return &giExports{bySymbol: bySymbol}
}

func giEqual(t *testing.T, what string, got, want []string) {
	t.Helper()
	if len(got) == 0 && len(want) == 0 {
		return
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("%s = %#v，想要 %#v", what, got, want)
	}
}

// 引号 / 准引用 / gexp 的深度语义。
func TestGenImportsFreeSymbolDepth(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"quote hides datum", `(define x '(a b))`, nil},
		{"quote form hides datum", `(define x (quote (a b)))`, nil},
		{"quasiquote enters unquote returns", "(define x `(a ,b))", []string{"b"}},
		{"unquote-splicing returns", "(define x `(a ,@(b c)))", []string{"b", "c"}},
		{"gexp enters ungexp returns", `(define x #~(a #$b))`, []string{"b"}},
		{"ungexp-splicing returns", `(define x #~(a #$@(b c)))`, []string{"b", "c"}},
		{"gexp inside quasiquote stays data", "(define x `(a ,b #~(c #$d)))", []string{"b"}},
		{"nested quasiquote needs two unquotes", "(define x `(a `(b ,c) ,d))", []string{"d"}},
		{"double unquote reaches host", "(define x `(a ,,b))", []string{"b"}},
		{"vector at host depth is data", `(define x #(a b))`, nil},
		{"vector inside quasiquote walks", "(define x `#(a ,b))", []string{"b"}},
		{"nested use-modules stays data", `(define x #~(begin (use-modules (guix build utils)) #$y))`, []string{"y"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			giEqual(t, "自由符号", giFreeSymbols(giDoc(t, tc.src).src), tc.want)
		})
	}
}

// 词法绑定遮蔽。
func TestGenImportsLexicalShadowing(t *testing.T) {
	cases := []struct {
		name string
		src  string
		want []string
	}{
		{"let binds body", `(let ((x 1)) x)`, nil},
		{"let initializer is outer scope", `(let ((x y)) x)`, []string{"y"}},
		{"let star sequential", `(let* ((x 1) (y x)) y)`, nil},
		{"letrec binds initializers", `(letrec ((f (lambda () (g)))) (f))`, []string{"g"}},
		{"named let loop name", `(let loop ((i 0)) (loop i))`, nil},
		{"lambda params", `(lambda (x) (x y))`, []string{"y"}},
		{"lambda star keywords", `(lambda* (#:key x (y 2)) x y z)`, []string{"z"}},
		{"dotted rest", `(lambda (a b . rest) (list a b rest))`, nil},
		{"match pattern binds", `(match v ((a b) a) (_ b))`, []string{"v", "b"}},
		{"internal define", `(define (f x) (define y 1) (+ x y))`, nil},
		{"define body", `(define (f x) (g x))`, []string{"g"}},
		{"do bindings", `(do ((i 0 (+ i 1))) ((= i 10) i))`, nil},
		{"guard variable", `(guard (e ((x? e) e)) (foo))`, []string{"x?", "foo"}},
		{"case-lambda clauses", `(case-lambda ((x) x) (() y))`, []string{"y"}},
		{"define-syntax-rule target", `(define-syntax-rule (twice x) (list x x))`, nil},
		{"define-syntax-rule template free", `(define-syntax-rule (twice x) (list x y))`, []string{"y"}},
		{"define-module header skipped", `(define-module (my mod) #:use-module (gnu services ssh) #:export (a))`, nil},
		{"use-modules skipped", `(use-modules (gnu services ssh) (ice-9 match))`, nil},
		{"set target is a reference", `(set! x 1)`, []string{"x"}},
		{"top-level define is not prebound", `(define x 1) (define y x)`, []string{"x"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			giEqual(t, "自由符号", giFreeSymbols(giDoc(t, tc.src).src), tc.want)
		})
	}
}

// 顶层导入的解析：复杂子句只取模块路径，服务 / 包缩写展开，缩进的不算。
func TestGenImportsExistingModules(t *testing.T) {
	doc := giDoc(t, `(use-modules (gnu)
             (gnu services ssh #:select (openssh-service-type))
             (ice-9 match))
(use-service-modules networking ssh)
(use-package-modules bash)
#~(begin
    (use-modules (guix build utils)))
`)
	if got := len(giTopLevelImports(doc)); got != 3 {
		t.Fatalf("第 0 列导入表单数 = %d，想要 3", got)
	}
	giEqual(t, "已有模块", giExistingModules(doc), []string{
		"(gnu)", "(gnu services ssh)", "(ice-9 match)",
		"(gnu services networking)", "(gnu packages bash)",
	})
}

// --exports 的两种 JSON 形状。
func TestGenImportsExportsFormats(t *testing.T) {
	dir := t.TempDir()
	files := map[string]string{
		"object.json": `{"(gnu services ssh)": ["openssh-service-type", "openssh-configuration"]}`,
		"array.json":  `[{"module": "(gnu services ssh)", "exports": ["openssh-service-type", "openssh-configuration"]}]`,
	}
	docs := &repoDocs{byName: map[string]*repoDoc{}}
	for name, content := range files {
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
		x, err := giLoadExports(path, docs)
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		giEqual(t, name+" openssh-service-type", x.providers("openssh-service-type"), []string{"(gnu services ssh)"})
		giEqual(t, name+" openssh-configuration", x.providers("openssh-configuration"), []string{"(gnu services ssh)"})
	}
}

// 多提供者：已导入的模块按原遮蔽顺序保留，一个都没导入时记歧义。
func TestGenImportsAttributionKeepsShadowOrder(t *testing.T) {
	providers := map[string][]string{"foo": {"(mod a)", "(mod b)"}}

	doc := giDoc(t, "(use-modules (mod b) (mod a))\n(define (f) foo)\n")
	result := giAnalyzeFile(doc, giTestExports(providers), nil)
	giEqual(t, "已有提供者时不新增", result.added, nil)
	if len(result.kept) != 1 {
		t.Fatalf("想保留一条多提供者记录，得到 %#v", result.kept)
	}
	giEqual(t, "遮蔽顺序", result.kept[0].kept, []string{"(mod b)", "(mod a)"})

	doc = giDoc(t, "(use-modules (mod b))\n(define (f) foo)\n")
	result = giAnalyzeFile(doc, giTestExports(providers), nil)
	giEqual(t, "只保留已导入的 b", result.kept[0].kept, []string{"(mod b)"})
	giEqual(t, "不新增", result.added, nil)

	doc = giDoc(t, "(define (f) foo)\n")
	result = giAnalyzeFile(doc, giTestExports(providers), nil)
	if len(result.ambiguous) != 1 {
		t.Fatalf("想要一条歧义，得到 %#v", result.ambiguous)
	}
	giEqual(t, "候选", result.ambiguous[0].candidates, []string{"(mod a)", "(mod b)"})
	giEqual(t, "歧义时不新增", result.added, nil)
}

// 单一提供者直接归因；仓库已定义的名字不导入。
func TestGenImportsAttributionSingleProvider(t *testing.T) {
	doc := giDoc(t, "(define (f) foo bar)\n")
	x := giTestExports(map[string][]string{"foo": {"(mod a)"}})
	result := giAnalyzeFile(doc, x, map[string]bool{"bar": true})
	giEqual(t, "新增模块", result.added, []string{"(mod a)"})
	giEqual(t, "未归因", result.unresolved, nil)
}

// 改写只动第 0 列顶层导入，嵌套 use-modules 逐字节保留。
func TestGenImportsRewriteKeepsNestedImports(t *testing.T) {
	text := "(use-modules (gnu))\n" +
		"#~(begin\n    (use-modules (guix build utils))\n    (chmod #$file #o755))\n"
	doc := giDoc(t, text)
	after, err := giRewrite(doc, []string{"(gnu services ssh)"})
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(after), "(gnu services ssh)") {
		t.Fatalf("顶层导入缺少新增模块:\n%s", after)
	}
	oldNested, err := giNestedImports([]byte(text))
	if err != nil {
		t.Fatal(err)
	}
	newNested, err := giNestedImports(after)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(oldNested, newNested) {
		t.Fatalf("嵌套 use-modules 被改动: %#v -> %#v", oldNested, newNested)
	}
	if len(newNested) != 1 || newNested[0] != "(use-modules (guix build utils))" {
		t.Fatalf("嵌套节点不对: %#v", newNested)
	}
}

// 多行顶层导入：新增模块对齐第一个模块的列。
func TestGenImportsRewriteMultiline(t *testing.T) {
	doc := giDoc(t, "(use-modules (gnu)\n             (ice-9 match))\n")
	after, err := giRewrite(doc, []string{"(gnu services ssh)"})
	if err != nil {
		t.Fatal(err)
	}
	want := "(use-modules (gnu)\n             (ice-9 match)\n             (gnu services ssh))\n"
	if string(after) != want {
		t.Fatalf("改写结果:\n%q\n想要:\n%q", after, want)
	}
}

// 守恒检查能检出嵌套节点被破坏。
func TestGenImportsConservationDetectsBreak(t *testing.T) {
	old := "(use-modules (gnu))\n#~(begin\n  (use-modules (guix build utils)))\n"
	if err := giCheckConservation([]byte(old), []byte(old)); err != nil {
		t.Fatalf("相同内容应通过: %v", err)
	}
	broken := strings.Replace(old, "(guix build utils)", "(guix build syscalls)", 1)
	if err := giCheckConservation([]byte(old), []byte(broken)); err == nil {
		t.Fatal("嵌套 use-modules 内容改变时应报错")
	}
	removed := strings.Replace(old, "(use-modules (guix build utils))", "", 1)
	if err := giCheckConservation([]byte(old), []byte(removed)); err == nil {
		t.Fatal("嵌套 use-modules 数量改变时应报错")
	}
}

// 没有 use-modules 时的插入点：头部注释之后、define-module 之后。
func TestGenImportsInsertBlock(t *testing.T) {
	cases := []struct {
		name, src, want string
	}{
		{
			"after leading comments",
			";; 头部\n(define x openssh-service-type)\n",
			";; 头部\n(use-modules (gnu services ssh))\n(define x openssh-service-type)\n",
		},
		{
			"after define-module",
			"(define-module (my mod))\n(define x 1)\n",
			"(define-module (my mod))\n(use-modules (gnu services ssh))\n(define x 1)\n",
		},
		{
			"before existing service imports",
			"(use-service-modules ssh)\n(define x 1)\n",
			"(use-modules (gnu services ssh))\n(use-service-modules ssh)\n(define x 1)\n",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			after, err := giRewrite(giDoc(t, tc.src), []string{"(gnu services ssh)"})
			if err != nil {
				t.Fatal(err)
			}
			if string(after) != tc.want {
				t.Fatalf("改写结果:\n%q\n想要:\n%q", after, tc.want)
			}
		})
	}
}

// 预演零写入，--apply 原子写盘且只改第 0 列顶层导入。
func TestGenImportsPreviewAndApply(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":   "(use-modules (gnu))\n(define (f) (list openssh-service-type))\n",
		"exports.json": `{"(gnu services ssh)": ["openssh-service-type"]}`,
	})
	exports := filepath.Join(root, "exports.json")
	before := readRepoFile(t, root, "config.scm")

	out, errOut, code := runSubcommand(t, execRunner{}, "gen-imports", root, "--exports", exports)
	if code != 0 {
		t.Fatalf("预演退出码 %d，stderr:\n%s", code, errOut)
	}
	if !strings.Contains(out, "+") || !strings.Contains(out, "(gnu services ssh)") {
		t.Fatalf("预演应打印差异与归因:\n%s", out)
	}
	if got := readRepoFile(t, root, "config.scm"); got != before {
		t.Fatalf("预演写盘了:\n%s", got)
	}

	_, errOut, code = runSubcommand(t, execRunner{}, "gen-imports", root, "--exports", exports, "--apply")
	if code != 0 {
		t.Fatalf("--apply 退出码 %d，stderr:\n%s", code, errOut)
	}
	after := readRepoFile(t, root, "config.scm")
	want := "(use-modules (gnu) (gnu services ssh))\n(define (f) (list openssh-service-type))\n"
	if after != want {
		t.Fatalf("写盘结果:\n%q\n想要:\n%q", after, want)
	}
	if _, err := sexp.Parse([]byte(after)); err != nil {
		t.Fatalf("写盘结果无法解析: %v", err)
	}
}

// 歧义在预演里只报告，在 --apply 下 fail-closed 且零写入。
func TestGenImportsAmbiguityFailsClosed(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":   "(define (f) foo)\n",
		"exports.json": `{"(mod a)": ["foo"], "(mod b)": ["foo"]}`,
	})
	exports := filepath.Join(root, "exports.json")
	before := readRepoFile(t, root, "config.scm")

	out, errOut, code := runSubcommand(t, execRunner{}, "gen-imports", root, "--exports", exports)
	if code != 0 {
		t.Fatalf("预演退出码 %d，stderr:\n%s", code, errOut)
	}
	if !strings.Contains(out, "歧义") || !strings.Contains(out, "(mod a)") || !strings.Contains(out, "(mod b)") {
		t.Fatalf("预演应打印候选:\n%s", out)
	}

	_, errOut, code = runSubcommand(t, execRunner{}, "gen-imports", root, "--exports", exports, "--apply")
	if code != 1 {
		t.Fatalf("--apply 歧义应失败退出 1，得到 %d", code)
	}
	if !strings.Contains(errOut, "歧义") {
		t.Fatalf("stderr 应说明歧义:\n%s", errOut)
	}
	if got := readRepoFile(t, root, "config.scm"); got != before {
		t.Fatalf("歧义时不得写盘:\n%s", got)
	}
}

// --files 限定处理范围，越界路径被拒绝。
func TestGenImportsFilesFilter(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"a.scm":        "(use-modules (gnu))\n(define (f) openssh-service-type)\n",
		"b.scm":        "(use-modules (gnu))\n(define (f) openssh-service-type)\n",
		"exports.json": `{"(gnu services ssh)": ["openssh-service-type"]}`,
	})
	exports := filepath.Join(root, "exports.json")
	bBefore := readRepoFile(t, root, "b.scm")
	_, errOut, code := runSubcommand(t, execRunner{}, "gen-imports", root, "--exports", exports, "--files", "a.scm", "--apply")
	if code != 0 {
		t.Fatalf("退出码 %d，stderr:\n%s", code, errOut)
	}
	if got := readRepoFile(t, root, "b.scm"); got != bBefore {
		t.Fatalf("--files 之外的文件被改了:\n%s", got)
	}
	if !strings.Contains(readRepoFile(t, root, "a.scm"), "(gnu services ssh)") {
		t.Fatal("--files 指定的文件没被改写")
	}

	_, _, code = runSubcommand(t, execRunner{}, "gen-imports", root, "--files", "../escape.scm")
	if code != 2 {
		t.Fatalf("越界 --files 应是用法错误退出 2，得到 %d", code)
	}
}

// 自动遍历跳过 .git 与 tmp。
func TestGenImportsWalkSkipsGitAndTmp(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"ok.scm":          "(define x 1)\n",
		".git/hidden.scm": "(define x 1)\n",
		"tmp/scratch.scm": "(define x 1)\n",
		"notes.txt":       "ignored\n",
	})
	got, err := giTargetFiles(root, nil)
	if err != nil {
		t.Fatal(err)
	}
	giEqual(t, "自动遍历", got, []string{"ok.scm"})
}

// 本地 define-module 的导出与 define-public 进入导出表。
func TestGenImportsLocalExports(t *testing.T) {
	docs := &repoDocs{
		order:  []string{"util.scm"},
		byName: map[string]*repoDoc{},
	}
	docs.byName["util.scm"] = giDoc(t, "(define-module (local util)\n  #:export (helper))\n(define-public (another x) x)\n")
	x := &giExports{bySymbol: map[string][]string{}}
	giScanLocalExports(docs, x)
	giEqual(t, "helper", x.providers("helper"), []string{"(local util)"})
	giEqual(t, "another", x.providers("another"), []string{"(local util)"})
}

// 参数错误。
func TestGenImportsUsageErrors(t *testing.T) {
	cases := [][]string{
		{"gen-imports"},
		{"gen-imports", "a", "b"},
	}
	for _, args := range cases {
		if _, _, code := runSubcommand(t, execRunner{}, args...); code != 2 {
			t.Fatalf("%v 应是用法错误退出 2，得到 %d", args, code)
		}
	}
}
