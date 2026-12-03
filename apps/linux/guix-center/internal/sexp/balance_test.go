package sexp_test

import (
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func TestBalanceSamples(t *testing.T) {
	tests := []struct {
		name string
		file string
		want []sexp.Imbalance
	}{
		{name: "ok", file: "testdata/balance-ok.scm"},
		{
			name: "unclosed paren",
			file: "testdata/balance-unclosed.scm",
			want: []sexp.Imbalance{{Line: 1, Col: 1, Message: "缺少匹配的 )"}},
		},
		{
			name: "unclosed bracket",
			file: "testdata/balance-open-bracket.scm",
			want: []sexp.Imbalance{
				{Line: 1, Col: 1, Message: "缺少匹配的 )"},
				{Line: 2, Col: 3, Message: "缺少匹配的 ]"},
			},
		},
		{
			name: "extra close",
			file: "testdata/balance-extra-close.scm",
			want: []sexp.Imbalance{{Line: 3, Col: 1, Message: "多余的 )"}},
		},
		{
			name: "mismatch",
			file: "testdata/balance-mismatch.scm",
			want: []sexp.Imbalance{
				{Line: 1, Col: 1, Message: "缺少匹配的 )"},
				{Line: 2, Col: 12, Message: "括号不匹配，期望 )，遇到 ]"},
			},
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			src := readTestFile(t, tt.file)
			got := sexp.Balance(src)
			if len(got) != len(tt.want) {
				t.Fatalf("Balance() = %+v, 想要 %+v", got, tt.want)
			}
			for i, want := range tt.want {
				if got[i].Line != want.Line || got[i].Col != want.Col {
					t.Fatalf("Balance()[%d] = %d:%d, 想要 %d:%d", i, got[i].Line, got[i].Col, want.Line, want.Col)
				}
				if !strings.Contains(got[i].Message, want.Message) {
					t.Fatalf("Balance()[%d].Message = %q, 想要包含 %q", i, got[i].Message, want.Message)
				}
			}
		})
	}
}

func TestBalanceTangled(t *testing.T) {
	src := readTestFile(t, "testdata/tangled-config.scm")
	if got := sexp.Balance(src); len(got) != 0 {
		t.Fatalf("tangled-config.scm 不平衡: %+v", got)
	}
}

func TestBalanceUnterminatedStringNotReported(t *testing.T) {
	if got := sexp.Balance([]byte("\"(((")); len(got) != 0 {
		t.Fatalf("未闭合字符串不应报告括号: %+v", got)
	}
}
