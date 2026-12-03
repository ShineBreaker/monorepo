package sexp_test

import (
	"bytes"
	"os"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func FuzzParse(f *testing.F) {
	for _, name := range []string{
		"testdata/tangled-config.scm",
		"testdata/reader-forms.scm",
		"testdata/append-multiline.scm",
		"testdata/balance-ok.scm",
	} {
		data, err := os.ReadFile(name)
		if err != nil {
			f.Fatal(err)
		}
		f.Add(data)
	}
	f.Add([]byte("(a #;b c)"))
	f.Add([]byte("(a #; #; b c)"))
	f.Add([]byte(`#| a #| b |# c |#`))
	f.Add([]byte(`"unterminated`))
	f.Add([]byte(`#| unterminated`))
	f.Add([]byte("(]"))
	f.Add(bytes.Repeat([]byte("'"), 20000))
	f.Add(bytes.Repeat([]byte("#;"), 20000))
	f.Add([]byte{0xff, 0xfe, 0x00, '('})

	f.Fuzz(func(t *testing.T, data []byte) {
		s, err := sexp.Parse(data)
		_ = sexp.Balance(data)
		if err != nil {
			return
		}
		if s.Root.Start != 0 || s.Root.End != len(data) {
			t.Fatalf("根节点 = [%d,%d), 想要 [0,%d)", s.Root.Start, s.Root.End, len(data))
		}
		var walk func(*sexp.Node)
		walk = func(n *sexp.Node) {
			if n.Start < 0 || n.End > len(data) || n.Start > n.End {
				t.Fatalf("节点区间越界: %+v", n)
			}
			if n.Text != "" && string(data[n.Start:n.End]) != n.Text {
				t.Fatalf("Text 与区间不符: %q", n.Text)
			}
			_, _ = s.LineCol(n.Start)
			for _, c := range n.Children {
				if c.Start < n.Start || c.End > n.End {
					t.Fatalf("子节点越界: 父 %+v 子 %+v", n, c)
				}
				walk(c)
			}
		}
		walk(s.Root)
	})
}
