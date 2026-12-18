package sexp

import (
	"fmt"
	"sort"
)

type openDelim struct {
	ch  byte
	off int
}

type imbalanceAt struct {
	off int
	imb Imbalance
}

// Balance scans Scheme the way `blue check` does: ( with ) and [ with ],
// skipping strings, characters, and `;` and #| |# comments. An empty
// result means balance. It does not report unterminated strings.
func balance(src []byte) []Imbalance {
	lines := lineOffsets(src)
	var found []imbalanceAt
	report := func(off int, format string, args ...any) {
		line, col := offsetLineCol(lines, len(src), off)
		found = append(found, imbalanceAt{off: off, imb: Imbalance{
			Line:    line,
			Col:     col,
			Message: fmt.Sprintf(format, args...),
		}})
	}

	var stack []openDelim
	for i := 0; i < len(src); {
		switch c := src[i]; {
		case c == ';':
			for i < len(src) && src[i] != '\n' && src[i] != '\r' {
				i++
			}
		case c == '"':
			i++
			for i < len(src) {
				if src[i] == '\\' {
					if i+1 < len(src) {
						i += 2
					} else {
						i = len(src)
					}
					continue
				}
				if src[i] == '"' {
					i++
					break
				}
				i++
			}
		case c == '#' && i+1 < len(src) && src[i+1] == '\\':
			i = skipCharAt(src, i)
		case c == '#' && i+1 < len(src) && src[i+1] == '|':
			i = skipBlockCommentAt(src, i, len(src))
		case c == '(' || c == '[':
			stack = append(stack, openDelim{ch: c, off: i})
			i++
		case c == ')' || c == ']':
			want := byte('(')
			if c == ']' {
				want = '['
			}
			if len(stack) == 0 {
				report(i, "多余的 %c", c)
				i++
				continue
			}
			top := stack[len(stack)-1]
			stack = stack[:len(stack)-1]
			if top.ch != want {
				report(i, "括号不匹配，期望 %c，遇到 %c", closingOf(top.ch), c)
			}
			i++
		default:
			i++
		}
	}
	for _, open := range stack {
		report(open.off, "缺少匹配的 %c", closingOf(open.ch))
	}
	sort.Slice(found, func(i, j int) bool { return found[i].off < found[j].off })
	out := make([]Imbalance, len(found))
	for i := range found {
		out[i] = found[i].imb
	}
	return out
}

func closingOf(open byte) byte {
	if open == '[' {
		return ']'
	}
	return ')'
}

func skipCharAt(src []byte, start int) int {
	i := start + 2
	if i >= len(src) {
		return len(src)
	}
	if isSpace(src[i]) || isDelimiter(src[i]) {
		return i + 1
	}
	for i < len(src) && !isDelimiter(src[i]) {
		i++
	}
	return i
}
