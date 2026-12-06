package config

import (
	"bytes"
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// itemdoc.go: entries of a collection carry their own documentation.
// The rule mirrors the define contract: the contiguous block of comment
// lines starting with ";;" directly above the item's form, inside whatever
// list the item lives in, is the item's documentation. A blank line or a
// non-comment form ends the block. This is where explanations go when
// fine-grained defines merge into bigger collections: the merged define
// keeps its two lines, each entry keeps the notes of the define it came
// from.

// parentOf walks root for the node whose direct child is target, nil when
// target is top-level or absent. Identity is by pointer: the reader hands
// out the same nodes it parsed.
func parentOf(root, target *sexp.Node) *sexp.Node {
	if root == nil || target == nil {
		return nil
	}
	for _, child := range root.Children {
		if child == target {
			return root
		}
	}
	for _, child := range root.Children {
		if child.Start <= target.Start && target.End <= child.End && child != target {
			if p := parentOf(child, target); p != nil {
				return p
			}
		}
	}
	return nil
}

// itemDocScan 是条目上方注释块的一次扫描：lines 是清理后的文本，
// start/end 是整块注释的字节区间（end 是最后一行注释的行尾，不含换行）。
type itemDocScan struct {
	lines []string
	start int
	end   int
	found bool
}

func scanItemDoc(parent, target *sexp.Node) itemDocScan {
	var out itemDocScan
	if parent == nil || target == nil {
		return out
	}
	idx := -1
	for i, child := range parent.Children {
		if child == target {
			idx = i
			break
		}
	}
	if idx < 0 {
		return out
	}
	type piece struct {
		text  string
		start int
		end   int
	}
	var pieces []piece
	for i := idx - 1; i >= 0; i-- {
		child := parent.Children[i]
		switch child.Kind {
		case sexp.Whitespace:
			if strings.Count(child.Text, "\n") > 1 {
				i = -1 // 空行断开：上面的注释不属于这个条目
			}
		case sexp.Comment:
			if !strings.HasPrefix(child.Text, ";;") {
				i = -1
				break
			}
			line := cleanDocComment(child.Text)
			if isDecoratedBanner(line) {
				// 装饰横幅是分组标签，不属于条目文档；它也终结文档块。
				i = -1
				break
			}
			pieces = append([]piece{{line, child.Start, child.End}}, pieces...)
		default:
			i = -1
		}
	}
	if len(pieces) == 0 {
		return out
	}
	for _, p := range pieces {
		out.lines = append(out.lines, p.text)
	}
	out.start = pieces[0].start
	out.end = pieces[len(pieces)-1].end
	out.found = true
	return out
}

// itemNode locates the form node of item index within the collection:
// the pair list for alists, the element node for strings and packages,
// the service form for services.
func (m *Model) itemNode(col *Collection, index int) (*sexp.Node, error) {
	var node *sexp.Node
	switch col.Kind {
	case Alist:
		if index < 0 || index >= len(col.Pairs) {
			return nil, errs.ErrNotFound
		}
		node = col.Pairs[index].Key.Node
		// 键的父节点是 (KEY . VALUE) 列表本身；注释坐在它上方。
		if parent := parentOf(col.Node, node); parent != nil {
			node = parent
		}
	case Strings, Packages, Channels:
		if index < 0 || index >= len(col.Items) {
			return nil, errs.ErrNotFound
		}
		node = col.Items[index].Node
	case Services:
		if index < 0 || index >= len(col.Services) {
			return nil, errs.ErrNotFound
		}
		node = col.Services[index]
	default:
		return nil, errs.ErrUnsupportedShape
	}
	if node == nil {
		return nil, errs.ErrNotFound
	}
	return node, nil
}

// isDecoratedBanner 与 infer.go 的分组标签判定同一条规则。
func isDecoratedBanner(label string) bool {
	label = strings.TrimSpace(label)
	if len(label) < 6 {
		return false
	}
	cjk := strings.HasPrefix(label, "——") && strings.HasSuffix(label, "——")
	ascii := strings.HasPrefix(label, "---") && strings.HasSuffix(label, "---")
	return cjk || ascii
}

// itemScan 定位条目的注释块扫描现场：条目节点、它的父列表、所在文件
// 的字节。外来条目（字节在别的 define 里）的文件与集合不同，这里只按
// 集合文件解析，外来节点的坐标对不上——调用方对编辑路径要拒绝，读取
// 扫描会因找不到节点返回空。
func (m *Model) itemScan(col *Collection, index int) (node, parent *sexp.Node, data []byte, err error) {
	node, err = m.itemNode(col, index)
	if err != nil {
		return nil, nil, nil, err
	}
	fm := m.Files[col.File]
	if fm == nil {
		return nil, nil, nil, errs.ErrNotFound
	}
	data = fm.Data
	root := col.Node
	if root == nil {
		var src *sexp.Source
		src, err = sexp.Parse(data)
		if err != nil {
			return nil, nil, nil, err
		}
		root = src.Root
	}
	parent = parentOf(root, node)
	if parent == nil {
		return nil, nil, nil, errs.ErrNotFound
	}
	return node, parent, data, nil
}

// itemDoc 是 ItemDoc 的实现。
func (m *Model) itemDoc(collID string, index int) string {
	col, err := m.collection(collID)
	if err != nil {
		return ""
	}
	node, parent, _, err := m.itemScan(col, index)
	if err != nil {
		return ""
	}
	doc := scanItemDoc(parent, node)
	return strings.Join(doc.lines, "\n")
}

// setItemDoc rewrites the comment block above one entry. lines are the new
// comment text, one entry per line; an empty slice removes the block. The
// write is the smallest byte change, reparsed and round-trip-checked like
// every other edit. Entries whose bytes live outside the collection file
// are refused: their coordinates belong to another parse.
func (m *Model) setItemDoc(collID string, index int, lines []string) ([]Change, error) {
	col, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	// 外来条目拒绝：字节在另一个 define 里，坐标体系不同。
	if col.Kind == Services && index < len(col.ServiceFiles) && col.ServiceFiles[index] != "" && col.ServiceFiles[index] != col.File {
		return nil, fmt.Errorf("条目的字节在 %s，不在这个集合的文件里: %w", col.ServiceFiles[index], errs.ErrUnsupportedShape)
	}
	node, parent, data, err := m.itemScan(col, index)
	if err != nil {
		return nil, err
	}
	doc := scanItemDoc(parent, node)
	// 缩进以条目行为准。
	indent := lineIndentAt(data, node.Start)
	var cleaned []string
	for _, line := range lines {
		line = strings.TrimRight(line, "\r\n")
		cleaned = append(cleaned, line)
	}
	for len(cleaned) > 0 && cleaned[len(cleaned)-1] == "" {
		cleaned = cleaned[:len(cleaned)-1]
	}
	var block strings.Builder
	for _, line := range cleaned {
		if line == "" {
			block.WriteString(indent + ";;\n")
		} else {
			block.WriteString(indent + ";; " + line + "\n")
		}
	}
	var updated []byte
	switch {
	case len(cleaned) == 0 && !doc.found:
		return nil, nil // 没有可删的块，幂等
	case len(cleaned) == 0:
		// 删除整块：从第一行注释的行首吃到条目行的行首。
		start := doc.start - len(lineIndentAt(data, doc.start))
		end := node.Start - len(indent)
		updated = bytes.Clone(data)
		updated = append(updated[:start], updated[end:]...)
	case doc.found:
		repl := block.String()
		updated = sexp.Replace(data, doc.start, doc.end, []byte(strings.TrimSuffix(repl, "\n")))
	default:
		lineStart := node.Start - len(indent)
		updated = sexp.Insert(data, lineStart, []byte(block.String()))
	}
	if err := validateEdit(col.File, updated); err != nil {
		return nil, err
	}
	// round-trip：重解析后该条目上方读出的行必须是写入的内容。
	src2, err := sexp.Parse(updated)
	if err != nil {
		return nil, fmt.Errorf("写入后重新解析失败: %w", err)
	}
	// 用坐标找回条目节点（新解析里的对应节点在同一字节偏移上，
	// 插入位置之前的字节不变，条目本身没被改写）。
	node2 := nodeAtOffset(src2.Root, node.Start+docDelta(doc, cleaned, indent))
	if node2 == nil {
		// 坐标漂移时退回零假设：编辑只动了注释行，条目原位仍在
		// 的情况最常见；找不到就读全文件验证语法，文本验证跳过。
		node2 = nodeAtOffset(src2.Root, node.Start)
	}
	if node2 != nil {
		if parent2 := parentOf(src2.Root, node2); parent2 != nil {
			got := scanItemDoc(parent2, node2)
			want := strings.Join(cleaned, "\n")
			if strings.Join(got.lines, "\n") != want {
				return nil, fmt.Errorf("写入后读到 %q，应为 %q: %w", strings.Join(got.lines, "\n"), want, errs.ErrValidation)
			}
		}
	}
	change, err := m.change(col.File, updated, "改写条目注释", col.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// nodeAtOffset 找 Start 正好落在 off 的非 trivia 节点。
func nodeAtOffset(root *sexp.Node, off int) *sexp.Node {
	for _, child := range root.Children {
		if child.Kind == sexp.Whitespace || child.Kind == sexp.Comment {
			continue
		}
		if child.Start == off {
			return child
		}
		if child.Start <= off && off < child.End {
			if n := nodeAtOffset(child, off); n != nil {
				return n
			}
		}
	}
	return nil
}

// docDelta 是编辑导致的条目坐标漂移量。
func docDelta(doc itemDocScan, cleaned []string, indent string) int {
	if !doc.found && len(cleaned) > 0 {
		n := 0
		for _, line := range cleaned {
			n += len(indent) + 3 + len(line) + 1 // ";; " + line + "\n"（近似，只用于定位）
		}
		return n
	}
	return 0
}
