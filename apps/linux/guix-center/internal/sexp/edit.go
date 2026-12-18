package sexp

import (
	"fmt"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// Insert returns src with text inserted at off.
func insertBytes(src []byte, off int, text []byte) []byte {
	if off < 0 {
		off = 0
	}
	if off > len(src) {
		off = len(src)
	}
	out := make([]byte, 0, len(src)+len(text))
	out = append(out, src[:off]...)
	out = append(out, text...)
	out = append(out, src[off:]...)
	return out
}

// Remove returns src without the bytes of [start, end).
func removeBytes(src []byte, start, end int) []byte {
	if start < 0 {
		start = 0
	}
	if end > len(src) {
		end = len(src)
	}
	if start > end {
		start, end = end, start
	}
	if start > len(src) {
		start = len(src)
	}
	out := make([]byte, 0, len(src)-(end-start))
	out = append(out, src[:start]...)
	out = append(out, src[end:]...)
	return out
}

// Replace returns src with the bytes of [start, end) replaced by text.
func replaceBytes(src []byte, start, end int, text []byte) []byte {
	return insertBytes(removeBytes(src, start, end), start, text)
}

func checkList(src []byte, list *Node) error {
	if list == nil || list.Kind != List {
		return fmt.Errorf("节点不是列表: %w", errs.ErrUnsupportedShape)
	}
	if list.Start < 0 || list.Open < list.Start || list.Close <= list.Open ||
		list.Close >= len(src) || list.End != list.Close+1 {
		return fmt.Errorf("列表区间无效: %w", errs.ErrValidation)
	}
	return nil
}

// AppendItem adds item before the list's closing parenthesis, on a new
// line indented like its last element when the elements are on separate
// lines, or after one space when they share a line. A comment that ends
// the last element's line stays above the new item.
func appendItem(src []byte, list *Node, item string) ([]byte, error) {
	if err := checkList(src, list); err != nil {
		return nil, err
	}
	elems := dataForms(list)
	if len(elems) == 0 {
		at := dataStart(list)
		if at > list.Open+1 {
			return insertBytes(src, at, []byte(" "+item)), nil
		}
		return insertBytes(src, at, []byte(item)), nil
	}
	last := elems[len(elems)-1]
	if last.Start < list.Open || last.End > list.Close {
		return nil, fmt.Errorf("列表元素区间无效: %w", errs.ErrValidation)
	}
	multiline := false
	for i := list.Open + 1; i < last.Start; i++ {
		if src[i] == '\n' {
			multiline = true
			break
		}
	}
	if !multiline {
		return insertBytes(src, last.End, []byte(" "+item)), nil
	}
	indent := lineIndent(src, last.Start)
	pos := appendInsertPos(src, last.End, list.Close)
	text := "\n" + indent + item
	return insertBytes(src, pos, []byte(text)), nil
}

func appendInsertPos(src []byte, from, close int) int {
	p := from
	for p < close {
		switch {
		case src[p] == ';':
			for p < close && src[p] != '\n' && src[p] != '\r' {
				p++
			}
			return p
		case src[p] == '#' && p+1 < close && src[p+1] == '|':
			p = skipBlockCommentAt(src, p, close)
		case isSpace(src[p]):
			for p < close {
				if src[p] == '\n' {
					return p
				}
				if !isSpace(src[p]) {
					break
				}
				p++
			}
		default:
			return close
		}
	}
	return close
}

func skipBlockCommentAt(src []byte, start, limit int) int {
	depth := 1
	i := start + 2
	for i < limit {
		switch {
		case i+1 < limit && src[i] == '#' && src[i+1] == '|':
			depth++
			i += 2
		case i+1 < limit && src[i] == '|' && src[i+1] == '#':
			depth--
			i += 2
			if depth == 0 {
				return i
			}
		default:
			i++
		}
	}
	return limit
}

// RemoveItem takes out the list's element at index i together with the
// whitespace and comments that follow it (those that precede it, when it
// is the last).
func removeItem(src []byte, list *Node, i int) ([]byte, error) {
	if err := checkList(src, list); err != nil {
		return nil, err
	}
	elems := dataForms(list)
	if i < 0 || i >= len(elems) {
		return nil, fmt.Errorf("第 %d 项不存在: %w", i, errs.ErrNotFound)
	}
	if len(elems) == 1 {
		return removeBytes(src, dataStart(list), list.Close), nil
	}
	if i < len(elems)-1 {
		return removeBytes(src, elems[i].Start, elems[i+1].Start), nil
	}
	return removeBytes(src, elems[i-1].End, elems[i].End), nil
}

// ReplaceItem substitutes the list's element at index i by text.
func replaceItem(src []byte, list *Node, i int, text string) ([]byte, error) {
	if err := checkList(src, list); err != nil {
		return nil, err
	}
	elems := dataForms(list)
	if i < 0 || i >= len(elems) {
		return nil, fmt.Errorf("第 %d 项不存在: %w", i, errs.ErrNotFound)
	}
	return replaceBytes(src, elems[i].Start, elems[i].End, []byte(text)), nil
}

// SetString replaces a String node by the literal of value.
func setString(src []byte, node *Node, value string) ([]byte, error) {
	if node == nil || node.Kind != String {
		return nil, fmt.Errorf("节点不是字符串: %w", errs.ErrUnsupportedShape)
	}
	if node.Start < 0 || node.End > len(src) || node.Start >= node.End {
		return nil, fmt.Errorf("字符串区间无效: %w", errs.ErrValidation)
	}
	return replaceBytes(src, node.Start, node.End, []byte(quoteString(value))), nil
}

// CommentOut disables the form n in src. When n owns whole lines, nothing
// but blanks before its first line's start and nothing but blanks or a
// comment after its last line's end, each of its lines gets ";;" after its
// indentation, the style of the configuration's toggles; otherwise n is
// wrapped in a #| … |# block comment, which is valid anywhere a form is.
// The result parses with a Comment node in n's place whose Start and End
// are the span Uncomment takes.
func commentOut(src []byte, n *Node) ([]byte, error) {
	if err := checkSpan(src, n); err != nil {
		return nil, err
	}
	if n.Kind == Comment {
		return nil, fmt.Errorf("节点已经是注释: %w", errs.ErrValidation)
	}
	if first := firstNonBlank(src, lineStartAt(src, n.Start), n.End); first < n.End && first+1 < len(src) && src[first] == ';' && src[first+1] == ';' {
		return nil, fmt.Errorf("节点已经注释: %w", errs.ErrValidation)
	}
	if !ownsLines(src, n) {
		out := insertBytes(src, n.End, []byte("|#"))
		return insertBytes(out, n.Start, []byte("#|")), nil
	}
	var positions []int
	for ls := lineStartAt(src, n.Start); ls < n.End; ls = lineEndAt(src, ls) + 1 {
		ins := firstNonBlank(src, ls, lineEndAt(src, ls))
		positions = append(positions, ins)
	}
	out := clone(src)
	for k := len(positions) - 1; k >= 0; k-- {
		out = insertBytes(out, positions[k], []byte(";; "))
	}
	return out, nil
}

// ownsLines reports whether nothing but blanks precedes n on its first
// line and nothing but blanks or a comment follows it on its last.
func ownsLines(src []byte, n *Node) bool {
	if !allBlank(src[lineStartAt(src, n.Start):n.Start]) {
		return false
	}
	last := n.End - 1
	le := lineEndAt(src, last)
	rest := src[n.End:le]
	return allBlank(rest) || (len(rest) > 0 && rest[0] == ';')
}

// Uncomment reverses CommentOut on the commented span [start, end) of
// src: a #| … |# block loses its delimiters, or every line of the span
// loses the ";;" after its indentation. Any other span is ErrValidation.
func uncomment(src []byte, start, end int) ([]byte, error) {
	if start < 0 || end > len(src) || start+2 > end {
		return nil, fmt.Errorf("区间无效: %w", errs.ErrValidation)
	}
	if string(src[start:start+2]) == "#|" && string(src[end-2:end]) == "|#" {
		out := removeBytes(src, end-2, end)
		return removeBytes(out, start, start+2), nil
	}
	var positions []int
	for ls := lineStartAt(src, start); ls < end; ls = lineEndAt(src, ls) + 1 {
		if lineStartAt(src, ls) >= end {
			break
		}
		ins := firstNonBlank(src, ls, lineEndAt(src, ls))
		if ins+1 >= len(src) || ins >= end || src[ins] != ';' || src[ins+1] != ';' {
			line, col := offsetLineCol(lineOffsets(src), len(src), ls)
			return nil, fmt.Errorf("第 %d 行第 %d 列缺少 ;; 前缀: %w", line, col, errs.ErrValidation)
		}
		width := 2
		if ins+2 < end && src[ins+2] == ' ' {
			width = 3
		}
		positions = append(positions, ins, ins+width)
		if lineEndAt(src, ls) >= len(src) {
			break
		}
	}
	out := clone(src)
	for k := len(positions) - 2; k >= 0; k -= 2 {
		out = removeBytes(out, positions[k], positions[k+1])
	}
	return out, nil
}

func allBlank(b []byte) bool {
	for _, c := range b {
		if c != ' ' && c != '\t' && c != '\r' {
			return false
		}
	}
	return true
}

func checkSpan(src []byte, n *Node) error {
	if n == nil {
		return fmt.Errorf("节点为空: %w", errs.ErrValidation)
	}
	if n.Start < 0 || n.End > len(src) || n.Start >= n.End {
		return fmt.Errorf("节点区间无效: %w", errs.ErrValidation)
	}
	return nil
}

func clone(src []byte) []byte {
	out := make([]byte, len(src))
	copy(out, src)
	return out
}

func lineStartAt(src []byte, off int) int {
	if off > len(src) {
		off = len(src)
	}
	for off > 0 && src[off-1] != '\n' {
		off--
	}
	return off
}

func lineEndAt(src []byte, ls int) int {
	for ls < len(src) && src[ls] != '\n' {
		ls++
	}
	return ls
}

func firstNonBlank(src []byte, start, end int) int {
	for start < end && (src[start] == ' ' || src[start] == '\t') {
		start++
	}
	return start
}

func lineIndent(src []byte, off int) string {
	ls := lineStartAt(src, off)
	i := ls
	for i < off && (src[i] == ' ' || src[i] == '\t') {
		i++
	}
	return string(src[ls:i])
}
