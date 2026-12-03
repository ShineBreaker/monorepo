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
	elems := formsOf(list)
	if len(elems) == 0 {
		return insertBytes(src, list.Open+1, []byte(item)), nil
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
	elems := formsOf(list)
	if i < 0 || i >= len(elems) {
		return nil, fmt.Errorf("第 %d 项不存在: %w", i, errs.ErrNotFound)
	}
	if len(elems) == 1 {
		return removeBytes(src, list.Open+1, list.Close), nil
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
	elems := formsOf(list)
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

// CommentOut puts ";;" before every line of the node's span, after each
// line's indentation; Uncomment removes such a prefix. Both refuse nodes
// that already are, or are not, commented.
func commentOut(src []byte, n *Node) ([]byte, error) {
	if err := checkSpan(src, n); err != nil {
		return nil, err
	}
	if n.Kind == Comment {
		return nil, fmt.Errorf("节点已经是注释: %w", errs.ErrValidation)
	}
	firstStart := lineStartAt(src, n.Start)
	firstEnd := lineEndAt(src, firstStart)
	firstText := firstNonBlank(src, firstStart, firstEnd)
	if firstText <= n.Start && firstText+1 < len(src) &&
		src[firstText] == ';' && src[firstText+1] == ';' {
		return nil, fmt.Errorf("节点已经注释: %w", errs.ErrValidation)
	}
	if n.Start+1 < len(src) && src[n.Start] == ';' && src[n.Start+1] == ';' {
		return nil, fmt.Errorf("节点已经注释: %w", errs.ErrValidation)
	}

	var positions []int
	first := true
	for ls := firstStart; ls < n.End; ls = lineEndAt(src, ls) + 1 {
		le := lineEndAt(src, ls)
		ins := firstNonBlank(src, ls, le)
		if first && ins < n.Start {
			ins = n.Start
		}
		positions = append(positions, ins)
		first = false
		if le >= len(src) {
			break
		}
	}
	out := clone(src)
	for k := len(positions) - 1; k >= 0; k-- {
		out = insertBytes(out, positions[k], []byte(";;"))
	}
	// 插入后把 End 移到返回文本中的对应位置，同一个节点可直接交给 Uncomment。
	n.End += 2 * len(positions)
	return out, nil
}

// Uncomment reverses CommentOut.
func uncomment(src []byte, n *Node) ([]byte, error) {
	if err := checkSpan(src, n); err != nil {
		return nil, err
	}
	firstStart := lineStartAt(src, n.Start)
	firstEnd := lineEndAt(src, firstStart)
	firstText := firstNonBlank(src, firstStart, firstEnd)
	prefix := firstText
	if prefix+1 >= len(src) || src[prefix] != ';' || src[prefix+1] != ';' || prefix > n.Start {
		if n.Start+1 < len(src) && src[n.Start] == ';' && src[n.Start+1] == ';' {
			prefix = n.Start
		} else {
			return nil, fmt.Errorf("节点未注释: %w", errs.ErrValidation)
		}
	}

	var positions []int
	first := true
	for ls := firstStart; ls < n.End; ls = lineEndAt(src, ls) + 1 {
		le := lineEndAt(src, ls)
		ins := firstNonBlank(src, ls, le)
		if first {
			ins = prefix
			first = false
		}
		if ins+1 >= len(src) || src[ins] != ';' || src[ins+1] != ';' {
			line, col := offsetLineCol(lineOffsets(src), len(src), ls)
			return nil, fmt.Errorf("第 %d 行第 %d 列缺少 ;; 前缀: %w", line, col, errs.ErrValidation)
		}
		positions = append(positions, ins)
		if le >= len(src) {
			break
		}
	}
	out := clone(src)
	for k := len(positions) - 1; k >= 0; k-- {
		out = removeBytes(out, positions[k], positions[k]+2)
	}
	// 移除前缀后把 End 移回未注释文本中的位置。
	n.End -= 2 * len(positions)
	return out, nil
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
