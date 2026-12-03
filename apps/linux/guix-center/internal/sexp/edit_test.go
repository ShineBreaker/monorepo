package sexp_test

import (
	"bytes"
	"errors"
	"os"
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
			index: 1, golden: "testdata/remove-comment.golden",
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
	out, err := sexp.RemoveItem(src, list, 2)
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
	out, err := sexp.ReplaceItem(src, list, 1, `"z"`)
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
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("CommentOut 后无法解析: %v", err)
	}
	back, err := sexp.Uncomment(out, target)
	if err != nil {
		t.Fatalf("Uncomment: %v", err)
	}
	if !bytes.Equal(back, src) {
		t.Fatal("CommentOut/Uncomment 没有复原字节")
	}
}

func TestCommentRoundTripMultiline(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	var target *sexp.Node
	for _, n := range serviceNodes(t, src) {
		text := string(src[n.Start:n.End])
		if bytes.HasPrefix([]byte(text), []byte("(service openssh-service-type")) {
			target = n
			break
		}
	}
	if target == nil {
		t.Fatal("没有找到多行 service")
	}
	out, err := sexp.CommentOut(src, target)
	if err != nil {
		t.Fatalf("CommentOut: %v", err)
	}
	if _, err := sexp.Parse(out); err != nil {
		t.Fatalf("CommentOut 后无法解析: %v", err)
	}
	back, err := sexp.Uncomment(out, target)
	if err != nil {
		t.Fatalf("Uncomment: %v", err)
	}
	if !bytes.Equal(back, src) {
		t.Fatal("CommentOut/Uncomment 没有复原字节")
	}
}

func TestCommentRoundTripAllSafeServices(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	checked := 0
	for _, n := range serviceNodes(t, src) {
		lineStart := n.Start
		for lineStart > 0 && src[lineStart-1] != '\n' {
			lineStart--
		}
		lineEnd := n.End
		for lineEnd < len(src) && src[lineEnd] != '\n' {
			lineEnd++
		}
		if !allBlank(src[lineStart:n.Start]) || !allBlank(src[n.End:lineEnd]) {
			continue
		}
		checked++
		out, err := sexp.CommentOut(src, n)
		if err != nil {
			t.Fatalf("CommentOut %q: %v", src[n.Start:n.End], err)
		}
		if _, err := sexp.Parse(out); err != nil {
			t.Fatalf("CommentOut 后无法解析 %q: %v", src[n.Start:n.End], err)
		}
		back, err := sexp.Uncomment(out, n)
		if err != nil {
			t.Fatalf("Uncomment %q: %v", src[n.Start:n.End], err)
		}
		if !bytes.Equal(back, src) {
			t.Fatalf("service %q 没有复原", src[n.Start:n.End])
		}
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
		out, err := sexp.CommentOut(src, n)
		if err != nil {
			t.Fatalf("CommentOut %q: %v", src[n.Start:n.End], err)
		}
		back, err := sexp.Uncomment(out, n)
		if err != nil {
			t.Fatalf("Uncomment %q: %v", src[n.Start:n.End], err)
		}
		if !bytes.Equal(back, src) {
			t.Fatalf("service %q 没有复原", src[n.Start:n.End])
		}
	}
}

func TestCommentInlineRoundTrip(t *testing.T) {
	src := []byte("(list (service foo))")
	s := mustParse(t, src)
	service := s.Root.Forms()[0].Forms()[1]
	out, err := sexp.CommentOut(src, service)
	if err != nil {
		t.Fatalf("CommentOut: %v", err)
	}
	if got, want := string(out), "(list ;;(service foo))"; got != want {
		t.Fatalf("CommentOut = %q, 想要 %q", got, want)
	}
	back, err := sexp.Uncomment(out, service)
	if err != nil {
		t.Fatalf("Uncomment: %v", err)
	}
	if !bytes.Equal(back, src) {
		t.Fatalf("内联节点没有复原: %q", back)
	}
}

func allBlank(b []byte) bool {
	for _, c := range b {
		if c != ' ' && c != '\t' {
			return false
		}
	}
	return true
}

func TestCommentRefusals(t *testing.T) {
	src := []byte("  ;; (define x 1)\n")
	commented := &sexp.Node{Kind: sexp.List, Start: 5, End: 17}
	if _, err := sexp.CommentOut(src, commented); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("已注释节点 CommentOut err = %v", err)
	}
	plain := mustParse(t, []byte("(define x 1)"))
	def := plain.Root.Define("x")
	if _, err := sexp.Uncomment([]byte("(define x 1)"), def); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("未注释节点 Uncomment err = %v", err)
	}
	comment := &sexp.Node{Kind: sexp.Comment, Start: 0, End: 2, Text: ";;"}
	if _, err := sexp.CommentOut([]byte(";;"), comment); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("Comment 节点 CommentOut err = %v", err)
	}
	simple := []byte("  (define x 1)\n")
	s := mustParse(t, simple)
	def = s.Root.Define("x")
	out, err := sexp.CommentOut(simple, def)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := sexp.CommentOut(out, def); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("重复 CommentOut err = %v", err)
	}
}
