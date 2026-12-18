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

func readTestFile(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile(name)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func defineList(t *testing.T, src []byte, name string) (*sexp.Source, *sexp.Node) {
	t.Helper()
	s := mustParse(t, src)
	def := s.Root.Define(name)
	if def == nil {
		t.Fatalf("没有 define %s", name)
	}
	forms := def.Forms()
	if len(forms) < 3 {
		t.Fatalf("%s 没有值", name)
	}
	value := forms[2]
	if value.Kind == sexp.Quote && len(value.Children) == 1 {
		value = value.Children[0]
	}
	if value.Kind != sexp.List {
		t.Fatalf("%s 的值不是列表", name)
	}
	return s, value
}

func TestAppendItemGolden(t *testing.T) {
	tests := []struct {
		name   string
		file   string
		def    string
		item   string
		golden string
	}{
		{
			name: "multiline",
			file: "testdata/append-multiline.scm", def: "%packages",
			item: `"gamma"`, golden: "testdata/append-multiline.golden",
		},
		{
			name: "singleline",
			file: "testdata/append-singleline.scm", def: "%features",
			item: `"c"`, golden: "testdata/append-singleline.golden",
		},
		{
			name: "trailing comment",
			file: "testdata/append-comment.scm", def: "%features",
			item: `"c"`, golden: "testdata/append-comment.golden",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			src := readTestFile(t, tt.file)
			_, list := defineList(t, src, tt.def)
			before := len(list.Forms())
			out, err := sexp.AppendItem(src, list, tt.item)
			if err != nil {
				t.Fatalf("AppendItem: %v", err)
			}
			want := readTestFile(t, tt.golden)
			if !bytes.Equal(out, want) {
				t.Fatalf("AppendItem 结果不符\n得到:\n%s\n想要:\n%s", out, want)
			}
			_, newList := defineList(t, out, tt.def)
			if got := len(newList.Forms()); got != before+1 {
				t.Fatalf("元素数 = %d, 想要 %d", got, before+1)
			}
		})
	}
}

func TestAppendItemEmptyList(t *testing.T) {
	src := []byte("(list)")
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	out, err := sexp.AppendItem(src, list, `"a"`)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := string(out), `(list "a")`; got != want {
		t.Fatalf("AppendItem = %q, 想要 %q", got, want)
	}
	mustParse(t, out)
}

func TestRemoveItemGolden(t *testing.T) {
	tests := []struct {
		name   string
		file   string
		def    string
		index  int
		golden string
	}{
		{
			name: "following comment and whitespace",
			file: "testdata/remove-comment.scm", def: "%features",
			index: 0, golden: "testdata/remove-comment.golden",
		},
		{
			name: "quoted list",
			file: "testdata/remove-comment-quoted.scm", def: "%features",
			index: 0, golden: "testdata/remove-comment-quoted.golden",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			src := readTestFile(t, tt.file)
			_, list := defineList(t, src, tt.def)
			before := len(list.Forms())
			out, err := sexp.RemoveItem(src, list, tt.index)
			if err != nil {
				t.Fatalf("RemoveItem: %v", err)
			}
			want := readTestFile(t, tt.golden)
			if !bytes.Equal(out, want) {
				t.Fatalf("RemoveItem 结果不符\n得到:\n%s\n想要:\n%s", out, want)
			}
			_, newList := defineList(t, out, tt.def)
			if got := len(newList.Forms()); got != before-1 {
				t.Fatalf("元素数 = %d, 想要 %d", got, before-1)
			}
		})
	}
}

func TestRemoveItemLast(t *testing.T) {
	src := []byte(`(list "a" "b")`)
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	out, err := sexp.RemoveItem(src, list, 1)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := string(out), `(list "a")`; got != want {
		t.Fatalf("RemoveItem = %q, 想要 %q", got, want)
	}
}

func TestReplaceItem(t *testing.T) {
	src := []byte(`(list "a" "b")`)
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	out, err := sexp.ReplaceItem(src, list, 0, `"z"`)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := string(out), `(list "z" "b")`; got != want {
		t.Fatalf("ReplaceItem = %q, 想要 %q", got, want)
	}
	mustParse(t, out)
}

func TestSetString(t *testing.T) {
	src := []byte(`(list "a" "b")`)
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	node := list.Forms()[1]
	out, err := sexp.SetString(src, node, "x\"y\\z\n\t")
	if err != nil {
		t.Fatal(err)
	}
	s2 := mustParse(t, out)
	node2 := s2.Root.Forms()[0].Forms()[1]
	got, ok := node2.Value()
	if !ok {
		t.Fatal("替换后的节点不是字符串")
	}
	if want := "x\"y\\z\n\t"; got != want {
		t.Fatalf("SetString 值 = %q, 想要 %q", got, want)
	}
}

func TestEditErrors(t *testing.T) {
	src := []byte(`(list "a")`)
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	nonList := list.Forms()[0]
	tests := []struct {
		name string
		call func() error
		want error
	}{
		{
			name: "append to non list",
			call: func() error { _, err := sexp.AppendItem(src, nonList, `x`); return err },
			want: errs.ErrUnsupportedShape,
		},
		{
			name: "remove out of range",
			call: func() error { _, err := sexp.RemoveItem(src, list, 9); return err },
			want: errs.ErrNotFound,
		},
		{
			name: "replace negative",
			call: func() error { _, err := sexp.ReplaceItem(src, list, -1, `x`); return err },
			want: errs.ErrNotFound,
		},
		{
			name: "set string on symbol",
			call: func() error { _, err := sexp.SetString(src, nonList, "x"); return err },
			want: errs.ErrUnsupportedShape,
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if err := tt.call(); !errors.Is(err, tt.want) {
				t.Fatalf("err = %v, 想要 %v", err, tt.want)
			}
		})
	}
}

func serviceNodes(t *testing.T, src []byte) []*sexp.Node {
	t.Helper()
	s := mustParse(t, src)
	var out []*sexp.Node
	walkNodes(s.Root, func(n *sexp.Node) {
		if n.IsList("service") {
			out = append(out, n)
		}
	})
	return out
}

// commentSpan finds, in the commented source out, the span of the
// comment that CommentOut put at the offset where the form started in
// src: one #| … |# node, or the run of ";;" lines from that offset.
func commentSpan(t *testing.T, out []byte, at int) (int, int) {
	t.Helper()
	parsed, err := sexp.Parse(out)
	if err != nil {
		t.Fatalf("注释后无法解析: %v", err)
	}
	var comments []*sexp.Node
	var walk func(n *sexp.Node)
	walk = func(n *sexp.Node) {
		if n.Kind == sexp.Comment && n.Start <= at && at < n.End {
			comments = append(comments, n)
			return
		}
		for _, c := range n.Children {
			if c.Start <= at && at < c.End {
				walk(c)
				return
			}
		}
		if n.Kind == sexp.File {
			// at may be exactly at the start of a comment
			for _, c := range n.Children {
				if c.Kind == sexp.Comment && c.Start == at {
					comments = append(comments, c)
				}
			}
		}
	}
	walk(parsed.Root)
	if len(comments) == 0 {
		t.Fatalf("在 %d 处没有找到注释节点", at)
	}
	first := comments[0]
	start, end := first.Start, first.End
	if first.Text != "" && strings.HasPrefix(first.Text, ";;") {
		// extend over the following ";;" lines
		for {
			ls := end + 1
			if ls >= len(out) {
				break
			}
			ins := ls
			for ins < len(out) && (out[ins] == ' ' || out[ins] == '\t') {
				ins++
			}
			if ins+1 < len(out) && out[ins] == ';' && out[ins+1] == ';' {
				le := ins
				for le < len(out) && out[le] != '\n' {
					le++
				}
				end = le
			} else {
				break
			}
		}
	}
	return start, end
}

func roundTrip(t *testing.T, src []byte, n *sexp.Node) {
	t.Helper()
	out, err := sexp.CommentOut(src, n)
	if err != nil {
		t.Fatalf("CommentOut %q: %v", src[n.Start:n.End], err)
	}
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("CommentOut 后无法解析 %q: %v", src[n.Start:n.End], err)
	}
	start, end := commentSpan(t, out, n.Start)
	back, err := sexp.Uncomment(out, start, end)
	if err != nil {
		t.Fatalf("Uncomment %q: %v", src[n.Start:n.End], err)
	}
	if !bytes.Equal(back, src) {
		t.Fatalf("%q 没有复原:\n%s", src[n.Start:n.End], back)
	}
}

func TestCommentRoundTripSingleLine(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	var target *sexp.Node
	for _, n := range serviceNodes(t, src) {
		if string(src[n.Start:n.End]) == "(service home-nosdshell-service-type)" {
			target = n
			break
		}
	}
	if target == nil {
		t.Fatal("没有找到单行 service")
	}
	out, err := sexp.CommentOut(src, target)
	if err != nil {
		t.Fatalf("CommentOut: %v", err)
	}
	if !bytes.Contains(out, []byte(";; (service home-nosdshell-service-type)")) {
		t.Fatalf("单行整行节点应得到 ;; 前缀: %q", out[target.Start-4:target.Start+60])
	}
	_ = bytes.Contains
	roundTrip(t, src, target)
}

func TestCommentRoundTripMultiline(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	var target *sexp.Node
	for _, n := range serviceNodes(t, src) {
		if bytes.HasPrefix(src[n.Start:n.End], []byte("(service openssh-service-type")) {
			target = n
			break
		}
	}
	if target == nil {
		t.Fatal("没有找到多行 service")
	}
	roundTrip(t, src, target)
}

func TestCommentRoundTripAllSafeServices(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	checked := 0
	for _, n := range serviceNodes(t, src) {
		if !allBlank(src[lineStart(src, n.Start):n.Start]) || !allBlank(src[n.End:lineEnd(src, n.End)]) {
			continue
		}
		checked++
		roundTrip(t, src, n)
	}
	if checked < 10 {
		t.Fatalf("只检查到 %d 个独占行的 service", checked)
	}
}

func TestCommentRoundTripEveryService(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	nodes := serviceNodes(t, src)
	if len(nodes) < 20 {
		t.Fatalf("只找到 %d 个 service", len(nodes))
	}
	for _, n := range nodes {
		roundTrip(t, src, n)
	}
}

func TestCommentInlineUsesBlock(t *testing.T) {
	src := []byte("(list (service foo))")
	s := mustParse(t, src)
	service := s.Root.Forms()[0].Forms()[1]
	out, err := sexp.CommentOut(src, service)
	if err != nil {
		t.Fatalf("CommentOut: %v", err)
	}
	if got, want := string(out), "(list #|(service foo)|#)"; got != want {
		t.Fatalf("CommentOut = %q, 想要 %q", got, want)
	}
	roundTrip(t, src, service)
}

func TestCommentLastLineWithOuterParenUsesBlock(t *testing.T) {
	src := []byte("(list\n  (service foo)\n  (service bar (bar-configuration)))")
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	bar := list.Forms()[2]
	out, err := sexp.CommentOut(src, bar)
	if err != nil {
		t.Fatalf("CommentOut: %v", err)
	}
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("CommentOut 后无法解析: %v", err)
	}
	if !bytes.Contains(out, []byte("#|(service bar (bar-configuration))|#")) {
		t.Fatalf("末行带外层括号的节点应用块注释: %q", out)
	}
	roundTrip(t, src, bar)
}

func allBlank(b []byte) bool {
	for _, c := range b {
		if c != ' ' && c != '\t' {
			return false
		}
	}
	return true
}

func lineStart(src []byte, off int) int {
	for off > 0 && src[off-1] != '\n' {
		off--
	}
	return off
}

func lineEnd(src []byte, off int) int {
	for off < len(src) && src[off] != '\n' {
		off++
	}
	return off
}

func TestCommentRefusals(t *testing.T) {
	comment := &sexp.Node{Kind: sexp.Comment, Start: 0, End: 2, Text: ";;"}
	if _, err := sexp.CommentOut([]byte(";;"), comment); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("Comment 节点 CommentOut err = %v", err)
	}
	already := []byte("  ;; (define x 1)\n")
	node := &sexp.Node{Kind: sexp.List, Start: 4, End: 18}
	if _, err := sexp.CommentOut(already, node); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("已注释节点 CommentOut err = %v", err)
	}
	if _, err := sexp.Uncomment([]byte("(define x 1)"), 0, 10); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("未注释区间 Uncomment err = %v", err)
	}
	if _, err := sexp.Uncomment([]byte(";; x"), 0, 1); err == nil {
		t.Fatal("半个注释前缀不应被接受")
	}
}

func TestListHeadIsNotAnItem(t *testing.T) {
	src := []byte(`(list "a" "b")`)
	s := mustParse(t, src)
	list := s.Root.Forms()[0]
	items, err := list.Strings()
	if err != nil || len(items) != 2 || items[0].Value != "a" {
		t.Fatalf("Strings = %v, %v", items, err)
	}
	out, err := sexp.AppendItem(src, list, `"c"`)
	if err != nil || string(out) != `(list "a" "b" "c")` {
		t.Fatalf("AppendItem = %q, %v", out, err)
	}
	out, err = sexp.RemoveItem(src, list, 0)
	if err != nil || string(out) != `(list "b")` {
		t.Fatalf("RemoveItem = %q, %v", out, err)
	}
	empty := []byte(`(list)`)
	s2 := mustParse(t, empty)
	out, err = sexp.AppendItem(empty, s2.Root.Forms()[0], `"a"`)
	if err != nil || string(out) != `(list "a")` {
		t.Fatalf("AppendItem 到 (list) = %q, %v", out, err)
	}
	single := mustParse(t, []byte(`(list "a")`))
	out, err = sexp.RemoveItem([]byte(`(list "a")`), single.Root.Forms()[0], 0)
	if err != nil || string(out) != `(list)` {
		t.Fatalf("RemoveItem 到空 = %q, %v", out, err)
	}
}
