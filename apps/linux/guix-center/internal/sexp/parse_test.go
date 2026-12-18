package sexp_test

import (
	"bytes"
	"errors"
	"os"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func mustParse(t *testing.T, src []byte) *sexp.Source {
	t.Helper()
	s, err := sexp.Parse(src)
	if err != nil {
		t.Fatalf("Parse: %v", err)
	}
	return s
}

func checkTree(t *testing.T, src []byte, n *sexp.Node) {
	t.Helper()
	if n.Start < 0 || n.End > len(src) || n.Start > n.End {
		t.Fatalf("节点区间越界: %+v", n)
	}
	if n.Text != "" {
		if got := string(src[n.Start:n.End]); got != n.Text {
			t.Fatalf("Text 与区间不符: %q != %q", got, n.Text)
		}
	}
	for _, c := range n.Children {
		if c.Start < n.Start || c.End > n.End {
			t.Fatalf("子节点超出父节点: 父 %+v 子 %+v", n, c)
		}
		checkTree(t, src, c)
	}
}

func TestParseTriviaAndPositions(t *testing.T) {
	src := []byte(";; header\n\n(define %x \"a\") ; tail\n")
	s := mustParse(t, src)
	if s.Root.Kind != sexp.File || s.Root.Start != 0 || s.Root.End != len(src) {
		t.Fatalf("根节点不覆盖全文: %+v", s.Root)
	}
	if got := len(s.Root.Forms()); got != 1 {
		t.Fatalf("顶层 form 数 = %d, 想要 1", got)
	}
	var kinds []sexp.Kind
	var texts []string
	for _, c := range s.Root.Children {
		kinds = append(kinds, c.Kind)
		if c.Kind == sexp.Comment || c.Kind == sexp.Whitespace {
			texts = append(texts, c.Text)
		}
	}
	wantKinds := []sexp.Kind{
		sexp.Comment, sexp.Whitespace, sexp.List, sexp.Whitespace, sexp.Comment, sexp.Whitespace,
	}
	if len(kinds) != len(wantKinds) {
		t.Fatalf("子节点数 = %d (%v), 想要 %d", len(kinds), kinds, len(wantKinds))
	}
	for i := range kinds {
		if kinds[i] != wantKinds[i] {
			t.Fatalf("第 %d 个子节点 kind = %v, 想要 %v", i, kinds[i], wantKinds[i])
		}
	}
	if texts[0] != ";; header" || texts[1] != "\n\n" || texts[2] != " " || texts[3] != "; tail" || texts[4] != "\n" {
		t.Fatalf("trivia 文本不符: %q", texts)
	}
	checkTree(t, src, s.Root)
}

func TestParseReaderForms(t *testing.T) {
	src, err := os.ReadFile("testdata/reader-forms.scm")
	if err != nil {
		t.Fatal(err)
	}
	s := mustParse(t, src)
	checkTree(t, src, s.Root)
	def := s.Root.Define("%sample")
	if def == nil {
		t.Fatal("没有找到 sample define")
	}
	list := def.Find("list")
	if list == nil || !list.IsList("list") {
		t.Fatal("没有找到 (list …)")
	}
	forms := list.Forms()
	if got, want := len(forms), 27; got != want {
		t.Fatalf("list 元素数 = %d, 想要 %d", got, want)
	}
	if forms[0].Head() != "" || forms[0].Kind != sexp.Symbol || forms[0].Text != "list" {
		t.Fatalf("head = %+v", forms[0])
	}
	wantStringValues := []string{"a\nb", `q"q`, `back\slash`, "tab\t", "nul\x00", "hexA"}
	for i, want := range wantStringValues {
		got, ok := forms[i+1].Value()
		if !ok || got != want {
			t.Fatalf("字符串 %d = %q, %v; 想要 %q", i, got, ok, want)
		}
	}
	kinds := []sexp.Kind{
		sexp.Bool, sexp.Bool, sexp.Bool, sexp.Bool,
		sexp.Number, sexp.Number, sexp.Number, sexp.Number, sexp.Number,
		sexp.Char, sexp.Char, sexp.Char, sexp.Char,
		sexp.Quote, sexp.Quote, sexp.Quote, sexp.Quote,
		sexp.List, sexp.List, sexp.List,
	}
	if len(kinds) != len(forms)-7 {
		t.Fatalf("测试表长度不符")
	}
	for i, want := range kinds {
		if forms[i+7].Kind != want {
			t.Fatalf("forms[%d] kind = %v, 想要 %v", i+7, forms[i+7].Kind, want)
		}
	}
	if forms[20].Prefix != "'" || forms[20].Children[0].Head() != "a" {
		t.Fatalf("quote 节点不符: %+v", forms[20])
	}
	if forms[21].Prefix != "`" || forms[21].Children[0].Head() != "c" {
		t.Fatalf("quasiquote 节点不符: %+v", forms[21])
	}
	inner := forms[21].Children[0].Forms()
	if len(inner) != 3 || inner[1].Prefix != "," || inner[2].Prefix != ",@" {
		t.Fatalf("unquote 节点不符: %+v", inner)
	}
	if forms[22].Prefix != "#~" || forms[23].Prefix != "$#" {
		t.Fatalf("Guix quote 前缀不符: %q %q", forms[22].Prefix, forms[23].Prefix)
	}
	if forms[24].Prefix != "#" || forms[25].Prefix != "#vu8" {
		t.Fatalf("向量前缀不符: %q %q", forms[24].Prefix, forms[25].Prefix)
	}
	if forms[26].Head() != "a" || len(forms[26].Forms()) != 3 || forms[26].Forms()[1].Text != "." {
		t.Fatalf("点对不符: %+v", forms[26])
	}
	var comments []string
	for _, c := range list.Children {
		if c.Kind == sexp.Comment {
			comments = append(comments, c.Text)
		}
	}
	if len(comments) != 2 || comments[0] != "#;(skipped datum)" || comments[1] != "#| cb |#" {
		t.Fatalf("注释文本不符: %q", comments)
	}
}

func TestValueEscapes(t *testing.T) {
	tests := []struct {
		name string
		text string
		want string
	}{
		{"quote", `"q\"q"`, `q"q`},
		{"backslash", `"back\\slash"`, `back\slash`},
		{"newline", `"a\nb"`, "a\nb"},
		{"tab", `"a\tb"`, "a\tb"},
		{"return", `"a\rb"`, "a\rb"},
		{"bell", `"a\ab"`, "a\ab"},
		{"backspace", `"a\bb"`, "a\bb"},
		{"nul", `"a\0b"`, "a\x00b"},
		{"hex", `"\x41"`, "A"},
		{"hex semicolon", `"\x41;"`, "A"},
		{"hex utf8", `"\xE9;"`, "é"},
		{"unknown escape", `"\z"`, "z"},
		{"line continuation", "\"a\\\n  b\"", "ab"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			n := &sexp.Node{Kind: sexp.String, Text: tt.text}
			got, ok := n.Value()
			if !ok || got != tt.want {
				t.Fatalf("Value() = %q, %v; 想要 %q", got, ok, tt.want)
			}
		})
	}
	if _, ok := (&sexp.Node{Kind: sexp.Symbol, Text: "x"}).Value(); ok {
		t.Fatal("符号的 Value() 应返回 false")
	}
}

func TestQuoteString(t *testing.T) {
	tests := []struct{ in, want string }{
		{"", `""`},
		{"abc", `"abc"`},
		{`a"b`, `"a\"b"`},
		{`a\b`, `"a\\b"`},
		{"a\nb", "\"a\nb\""},
	}
	for _, tt := range tests {
		if got := sexp.QuoteString(tt.in); got != tt.want {
			t.Fatalf("QuoteString(%q) = %q, 想要 %q", tt.in, got, tt.want)
		}
	}
}

func TestNodeQueries(t *testing.T) {
	src := []byte(`(define %packages
  (list "a" "b"))
(define (%f x) x)
(define-syntax m (syntax-rules ()))
`)
	s := mustParse(t, src)
	want := []string{"%packages", "%f", "m"}
	got := s.Root.Defines()
	if len(got) != len(want) {
		t.Fatalf("Defines() = %v", got)
	}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("Defines()[%d] = %q, 想要 %q", i, got[i], want[i])
		}
	}
	def := s.Root.Define("%packages")
	if def == nil || !def.IsList("define") {
		t.Fatalf("Define 不符: %+v", def)
	}
	if list := def.Find("list"); list == nil || !list.IsList("list") {
		t.Fatalf("Find(list) = %+v", list)
	}
	if got := len(def.WithHead("list")); got != 1 {
		t.Fatalf("WithHead(list) 长度 = %d", got)
	}
	if def.Find("list", "nope") != nil {
		t.Fatal("Find 不存在的路径应返回 nil")
	}
	var nilNode *sexp.Node
	if nilNode.Forms() != nil || nilNode.Head() != "" || nilNode.Define("x") != nil {
		t.Fatal("nil 节点不应 panic")
	}
}

func TestStrings(t *testing.T) {
	tests := []struct {
		name string
		src  string
		want []string
		err  error
	}{
		{name: "quoted strings", src: `'("a" "b")`, want: []string{"a", "b"}},
		{name: "plain strings", src: `("a" "b")`, want: []string{"a", "b"}},
		{name: "vector strings", src: `#("a")`, want: []string{"a"}},
		{name: "empty", src: `()`, want: []string{}},
		{name: "not strings", src: `(list "a" 1)`, err: errs.ErrUnsupportedShape},
		{name: "symbol list", src: `(a b)`, err: errs.ErrUnsupportedShape},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			s := mustParse(t, []byte(tt.src))
			node := s.Root.Forms()[0]
			items, err := node.Strings()
			if tt.err != nil {
				if !errors.Is(err, tt.err) {
					t.Fatalf("Strings() err = %v, 想要 %v", err, tt.err)
				}
				return
			}
			if err != nil {
				t.Fatalf("Strings(): %v", err)
			}
			if len(items) != len(tt.want) {
				t.Fatalf("Strings() 长度 = %d", len(items))
			}
			for i, want := range tt.want {
				if items[i].Value != want {
					t.Fatalf("Strings()[%d] = %q, 想要 %q", i, items[i].Value, want)
				}
			}
		})
	}
}

func TestPairs(t *testing.T) {
	tests := []struct {
		name string
		src  string
		want [][2]string
		err  error
	}{
		{name: "pairs", src: `'(("k" . "v") ("k2" . "v2"))`, want: [][2]string{{"k", "v"}, {"k2", "v2"}}},
		{name: "plain pairs", src: `(("k" . "v"))`, want: [][2]string{{"k", "v"}}},
		{name: "empty", src: `()`, want: [][2]string{}},
		{name: "bad pair", src: `(("k" "v"))`, err: errs.ErrUnsupportedShape},
		{name: "non string key", src: `((1 . "v"))`, err: errs.ErrUnsupportedShape},
		{name: "symbol keys", src: `((id . "redmi") (cpu-vendor . intel))`, want: [][2]string{{"id", "redmi"}, {"cpu-vendor", "intel"}}},
		{name: "typed values", src: `((cpu-cores . 22) (thermald-adaptive? . #t) (ac-supply-name . #f))`, want: [][2]string{{"cpu-cores", "22"}, {"thermald-adaptive?", "#t"}, {"ac-supply-name", "#f"}}},
		{name: "not a list", src: `foo`, err: errs.ErrUnsupportedShape},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			s := mustParse(t, []byte(tt.src))
			node := s.Root.Forms()[0]
			pairs, err := node.Pairs()
			if tt.err != nil {
				if !errors.Is(err, tt.err) {
					t.Fatalf("Pairs() err = %v, 想要 %v", err, tt.err)
				}
				return
			}
			if err != nil {
				t.Fatalf("Pairs(): %v", err)
			}
			if len(pairs) != len(tt.want) {
				t.Fatalf("Pairs() 长度 = %d", len(pairs))
			}
			for i, want := range tt.want {
				if pairs[i].Key.Value != want[0] || pairs[i].Value.Value != want[1] {
					t.Fatalf("Pairs()[%d] = %+v", i, pairs[i])
				}
			}
		})
	}
}

// TestPairsSourceText keeps the source text of nested values: the machine
// archive's lists and nested alists are shown, not edited.
func TestPairsSourceText(t *testing.T) {
	src := `'((kernel-hardware-arguments . ("a" "b"))
   (ppd-ac . (("power-saver" . "x")))
   (quoted . 'sym))`
	s := mustParse(t, []byte(src))
	pairs, err := s.Pairs(s.Root.Forms()[0])
	if err != nil {
		t.Fatal(err)
	}
	want := []string{`("a" "b")`, `(("power-saver" . "x"))`, `'sym`}
	for i, w := range want {
		if pairs[i].Value.Value != w {
			t.Errorf("value %d = %q, want %q", i, pairs[i].Value.Value, w)
		}
	}
	// Node.Pairs keeps the atoms and cannot show a nested list without src.
	bare, err := s.Root.Forms()[0].Pairs()
	if err != nil {
		t.Fatal(err)
	}
	if bare[0].Value.Value != "" {
		t.Errorf("nested value without src = %q, want empty", bare[0].Value.Value)
	}
}

func TestLineColOffset(t *testing.T) {
	s := mustParse(t, []byte("a\nbc\n"))
	tests := []struct {
		off       int
		line, col int
	}{
		{0, 1, 1},
		{1, 1, 2},
		{2, 2, 1},
		{3, 2, 2},
		{4, 2, 3},
		{5, 3, 1},
		{99, 3, 1},
	}
	for _, tt := range tests {
		line, col := s.LineCol(tt.off)
		if line != tt.line || col != tt.col {
			t.Fatalf("LineCol(%d) = %d:%d, 想要 %d:%d", tt.off, line, col, tt.line, tt.col)
		}
	}
	if got := s.Offset(2, 2); got != 3 {
		t.Fatalf("Offset(2,2) = %d, 想要 3", got)
	}
	if got := s.Offset(99, 1); got != len(s.Data) {
		t.Fatalf("Offset(99,1) = %d, 想要 %d", got, len(s.Data))
	}
}

func TestParseErrors(t *testing.T) {
	tests := []struct {
		name string
		src  string
		want string
		pos  string
	}{
		{"unterminated string", "abc\n\"x", "字符串未闭合", "第 2 行第 1 列"},
		{"unterminated list", "(a\n  b", "列表未闭合", "第 1 行第 1 列"},
		{"unterminated block comment", "#| a\n", "块注释未闭合", "第 1 行第 1 列"},
		{"mismatched close", "(a]", "括号不匹配", "第 1 行第 3 列"},
		{"extra close", "a)", "多余的右括号", "第 1 行第 2 列"},
		{"empty datum comment", "(a #;)", "datum 注释后缺少 datum", "第 1 行第 6 列"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			_, err := sexp.Parse([]byte(tt.src))
			if err == nil || !strings.Contains(err.Error(), tt.want) {
				t.Fatalf("Parse err = %v, 想要包含 %q", err, tt.want)
			}
			if !strings.Contains(err.Error(), "行") || !strings.Contains(err.Error(), "列") {
				t.Fatalf("错误未给出行列: %v", err)
			}
			if !strings.Contains(err.Error(), tt.pos) {
				t.Fatalf("错误位置 = %v, 想要包含 %q", err, tt.pos)
			}
		})
	}
}

func TestParseDeepNesting(t *testing.T) {
	tests := []struct {
		name string
		src  []byte
	}{
		{"lists", bytes.Repeat([]byte("("), 20000)},
		{"quotes", bytes.Repeat([]byte("'"), 20000)},
		{"datum comments", bytes.Repeat([]byte("#;"), 20000)},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if _, err := sexp.Parse(tt.src); err == nil {
				t.Fatal("深层嵌套应返回错误")
			}
		})
	}
}

func TestParseTangled(t *testing.T) {
	src, err := os.ReadFile("testdata/tangled-config.scm")
	if err != nil {
		t.Fatal(err)
	}
	s := mustParse(t, src)
	checkTree(t, src, s.Root)
	if s.Root.End != len(src) {
		t.Fatalf("根节点 End = %d, 想要 %d", s.Root.End, len(src))
	}
	defines := s.Root.Defines()
	set := make(map[string]bool, len(defines))
	for _, name := range defines {
		set[name] = true
	}
	for _, name := range []string{"%home", "%system", "%mapped-devices-config"} {
		if !set[name] {
			t.Fatalf("Defines() 缺少 %s", name)
		}
	}
	def := s.Root.Define("%system")
	if def == nil {
		t.Fatalf("Define(%%system) 为 nil")
	}
	start := bytes.Index(src, []byte("(define %system"))
	if start < 0 {
		t.Fatalf("源文本中没有 (define %%system)")
	}
	if def.Start != start {
		t.Fatalf("Define(%%system).Start = %d, 想要 %d", def.Start, start)
	}
	slice := src[def.Start:def.End]
	if !bytes.HasPrefix(slice, []byte("(define %system")) ||
		!bytes.Contains(slice, []byte("(operating-system")) ||
		!bytes.HasSuffix(slice, []byte("))")) {
		t.Fatalf("Define(%%system) 切片不完整: %d 字节", len(slice))
	}
	again := mustParse(t, slice)
	if again.Root.Define("%system") == nil {
		t.Fatalf("重切片的 %%system 无法重新解析")
	}
}

func walkNodes(n *sexp.Node, visit func(*sexp.Node)) {
	visit(n)
	for _, c := range n.Children {
		walkNodes(c, visit)
	}
}

func TestTangledPackageStrings(t *testing.T) {
	src, err := os.ReadFile("testdata/tangled-config.scm")
	if err != nil {
		t.Fatal(err)
	}
	s := mustParse(t, src)
	count := 0
	walkNodes(s.Root, func(n *sexp.Node) {
		if !n.IsList("specifications->packages") {
			return
		}
		count++
		forms := n.Forms()
		if len(forms) != 2 {
			t.Fatalf("specifications->packages 参数数 = %d", len(forms))
		}
		items, err := forms[1].Strings()
		if err != nil {
			t.Fatalf("Strings(): %v", err)
		}
		for _, item := range items {
			if item.Value == "" {
				t.Fatalf("空的包规格")
			}
		}
	})
	if count == 0 {
		t.Fatal("样本中没有 specifications->packages")
	}
}
