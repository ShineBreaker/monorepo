// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"fmt"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// compound is an append-style value, (append …), (cons …) or (cons* …),
// read into the parts an element edit addresses.
type compound struct {
	head    string
	anchors []compoundAnchor
}

// compoundAnchor is one part of a compound value: one argument of
// (append …), or the chain of leading elements of (cons …)/(cons* …).
type compoundAnchor struct {
	node     *sexp.Node // the (list …), or the compound form for a cons/cons* chain
	head     string
	editable bool
	items    []*sexp.Node
	spec     *sexp.Node // specifications->packages: the quoted data list an element lands in
	tail     *sexp.Node // cons/cons*: the form after the leading elements
	parent   *sexp.Node // append: the (append …) form the anchor belongs to
}

// compoundOf reads n as a compound value, descending one quote layer.
// Each plain (list …) argument of (append …) is editable, as is the chain
// of leading elements of (cons …) or (cons* …); every other argument is a
// reference and stays read-only. A nil result means n is not compound.
func compoundOf(n *sexp.Node) *compound {
	list := unwrapList(n)
	if list == nil {
		return nil
	}
	items := dataNodes(list)
	switch list.Head() {
	case "append":
		if len(items) == 0 {
			return nil
		}
		c := &compound{head: "append"}
		for _, item := range items {
			if inner := unwrapList(item); inner != nil && inner.Head() == "list" {
				c.anchors = append(c.anchors, compoundAnchor{
					node:     inner,
					head:     "list",
					editable: true,
					items:    dataNodes(inner),
					parent:   list,
				})
				continue
			}
			// A specifications argument is editable through its quoted
			// data list: that list, not the call form, holds the entries.
			if spec := specificationsDataList(item); spec != nil {
				c.anchors = append(c.anchors, compoundAnchor{
					node:     item,
					head:     item.Head(),
					editable: true,
					items:    dataNodes(spec),
					spec:     spec,
					parent:   list,
				})
				continue
			}
			// A simple-service argument is a whole service entry, not a
			// list of them: it is added to and removed from the append as
			// one argument.
			if item.Kind == sexp.List && item.Head() == "simple-service" {
				c.anchors = append(c.anchors, compoundAnchor{
					node:     item,
					head:     "arg",
					editable: true,
					items:    []*sexp.Node{item},
					parent:   list,
				})
				continue
			}
			c.anchors = append(c.anchors, compoundAnchor{node: item, head: item.Head(), parent: list})
		}
		return c
	case "cons", "cons*":
		if len(items) < 2 {
			return nil
		}
		return &compound{head: list.Head(), anchors: []compoundAnchor{{
			node:     list,
			head:     list.Head(),
			editable: true,
			items:    items[:len(items)-1],
			tail:     items[len(items)-1],
		}}}
	}
	return nil
}

// specificationAnchor is the first specifications anchor: where a
// packages collection adds a new spec, ahead of any variable list.
func (c *compound) specificationAnchor() (compoundAnchor, bool) {
	if c == nil {
		return compoundAnchor{}, false
	}
	for _, a := range c.anchors {
		if a.spec != nil {
			return a, true
		}
	}
	return compoundAnchor{}, false
}

func (c *compound) anchorAt(i int) (compoundAnchor, error) {
	if i < 0 || i >= len(c.anchors) {
		return compoundAnchor{}, fmt.Errorf("第 %d 个锚点不存在（共 %d 个）: %w", i, len(c.anchors), errs.ErrUnsupportedShape)
	}
	return c.anchors[i], nil
}

// listAnchorsOf projects a compound onto the exported part description.
func listAnchorsOf(n *sexp.Node) []ListAnchor {
	c := compoundOf(n)
	if c == nil {
		return nil
	}
	out := make([]ListAnchor, 0, len(c.anchors))
	for _, a := range c.anchors {
		items := make([]*sexp.Node, 0, len(a.items))
		items = append(items, a.items...)
		out = append(out, ListAnchor{
			Node:     a.node,
			Head:     a.head,
			Editable: a.editable,
			Items:    items,
		})
	}
	return out
}

// itemTexts is the source text of each element, trimmed.
func itemTexts(data []byte, items []*sexp.Node) []string {
	out := make([]string, 0, len(items))
	for _, item := range items {
		if item == nil || item.Start < 0 || item.End > len(data) || item.Start >= item.End {
			continue
		}
		out = append(out, strings.TrimSpace(string(data[item.Start:item.End])))
	}
	return out
}

// listItemText validates the text of one element to insert: one balanced
// Scheme form and nothing else.
func listItemText(item string) (string, error) {
	text := strings.TrimSpace(item)
	if text == "" {
		return "", fmt.Errorf("条目为空: %w", errs.ErrValidation)
	}
	if imbalance := sexp.Balance([]byte(text)); len(imbalance) > 0 {
		return "", fmt.Errorf("条目 %q 括号不平衡: %s: %w", text, imbalance[0].Message, errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return "", fmt.Errorf("条目 %q 不是合法的 Scheme 形式: %w", text, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 || forms[0].Start != 0 || forms[0].End != len(text) {
		return "", fmt.Errorf("条目 %q 不是单个 Scheme 形式: %w", text, errs.ErrValidation)
	}
	return text, nil
}

// insertChainItem adds item after the chain's last leading element, before
// its tail. The element joins the tail's line when they share one.
func insertChainItem(src []byte, a compoundAnchor, item string) ([]byte, error) {
	if len(a.items) == 0 || a.tail == nil {
		return nil, fmt.Errorf("cons 链没有可插入的位置: %w", errs.ErrUnsupportedShape)
	}
	last := a.items[len(a.items)-1]
	if last.Start < 0 || last.End > a.tail.Start || a.tail.End > len(src) {
		return nil, fmt.Errorf("cons 链的元素区间无效: %w", errs.ErrValidation)
	}
	if bytes.IndexByte(src[last.End:a.tail.Start], '\n') >= 0 {
		return sexp.Insert(src, last.End, []byte("\n"+lineIndentAt(src, last.Start)+item)), nil
	}
	return sexp.Insert(src, last.End, []byte(" "+item)), nil
}

func (m *Model) listInsert(fieldID string, anchor int, item string) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	text, err := listItemText(item)
	if err != nil {
		return nil, err
	}
	c := compoundOf(f.Node)
	if c == nil {
		return nil, fmt.Errorf("字段 %s 的值不是 append/cons/cons* 复合值: %w", fieldID, errs.ErrUnsupportedShape)
	}
	a, err := c.anchorAt(anchor)
	if err != nil {
		return nil, err
	}
	data := m.Files[f.File].Data
	var updated []byte
	switch {
	case a.spec != nil:
		updated, err = appendElement(data, a.spec, text)
	case a.head == "list":
		updated, err = appendElement(data, a.node, text)
	case a.head == "cons*":
		updated, err = insertChainItem(data, a, text)
	default:
		return nil, fmt.Errorf("字段 %s 的第 %d 个锚点不能插入条目: %w", fieldID, anchor, errs.ErrUnsupportedShape)
	}
	if err != nil {
		return nil, err
	}
	want := append(itemTexts(data, a.items), text)
	if err := verifyListItems(updated, f, anchor, want, ""); err != nil {
		return nil, err
	}
	change, err := m.change(f.File, updated, "插入条目 "+text, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) listRemove(fieldID string, anchor, item int) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	c := compoundOf(f.Node)
	if c == nil {
		return nil, fmt.Errorf("字段 %s 的值不是 append/cons/cons* 复合值: %w", fieldID, errs.ErrUnsupportedShape)
	}
	a, err := c.anchorAt(anchor)
	if err != nil {
		return nil, err
	}
	if !a.editable {
		return nil, fmt.Errorf("字段 %s 的第 %d 个锚点不能移除条目: %w", fieldID, anchor, errs.ErrUnsupportedShape)
	}
	if item < 0 || item >= len(a.items) {
		return nil, fmt.Errorf("字段 %s 第 %d 个锚点没有第 %d 项（共 %d 项）: %w",
			fieldID, anchor, item, len(a.items), errs.ErrNotFound)
	}
	data := m.Files[f.File].Data
	old := itemTexts(data, a.items)
	want := make([]string, 0, len(old)-1)
	want = append(want, old[:item]...)
	want = append(want, old[item+1:]...)
	collapsed := ""
	var updated []byte
	switch {
	case a.spec != nil:
		updated, err = removeNode(data, a.spec, a.items[item])
	case a.head == "list":
		updated, err = removeNode(data, a.node, a.items[item])
	case a.head == "arg":
		// The anchor is one whole append argument.
		updated, err = removeNode(data, a.parent, a.items[item])
	case a.head == "cons" || a.head == "cons*":
		if len(a.items) == 1 {
			tail := strings.TrimSpace(string(data[a.tail.Start:a.tail.End]))
			collapsed = quotePrefix(data, f.Node) + tail
			updated = sexp.Replace(data, f.Node.Start, f.Node.End, []byte(collapsed))
			want = nil
		} else {
			updated, err = removeNode(data, a.node, a.items[item])
		}
	default:
		return nil, fmt.Errorf("字段 %s 的第 %d 个锚点不能移除条目: %w", fieldID, anchor, errs.ErrUnsupportedShape)
	}
	if err != nil {
		return nil, err
	}
	if err := verifyListItems(updated, f, anchor, want, collapsed); err != nil {
		return nil, err
	}
	change, err := m.change(f.File, updated, "移除条目 "+old[item], f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// quotePrefix is the read-macro prefix a value node carries, "" for a
// list.
func quotePrefix(data []byte, n *sexp.Node) string {
	if n == nil || n.Kind != sexp.Quote || len(n.Children) != 1 {
		return ""
	}
	return string(data[n.Start:n.Children[0].Start])
}

// verifyListItems re-parses the edited bytes and reads the anchor's
// elements back: they must be want. A collapsed chain instead must read
// as exactly the expected text.
func verifyListItems(data []byte, f *Field, anchor int, want []string, collapsed string) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	node := nodeStartingAt(src.Root, f.Node.Start)
	if node == nil {
		return fmt.Errorf("字段 %s 写入后找不到值节点: %w", f.ID, errs.ErrValidation)
	}
	if collapsed != "" {
		got := strings.TrimSpace(string(data[node.Start:node.End]))
		if got != collapsed {
			return fmt.Errorf("字段 %s 回读为 %q，期望 %q: %w", f.ID, got, collapsed, errs.ErrValidation)
		}
		return nil
	}
	c := compoundOf(node)
	if c == nil {
		return fmt.Errorf("字段 %s 写入后不是复合值: %w", f.ID, errs.ErrValidation)
	}
	a, err := c.anchorAt(anchor)
	if err != nil {
		return fmt.Errorf("字段 %s 写入后锚点丢失: %w", f.ID, errs.ErrValidation)
	}
	got := itemTexts(data, a.items)
	if !slices.Equal(got, want) {
		return fmt.Errorf("字段 %s 回读为 %v，期望 %v: %w", f.ID, got, want, errs.ErrValidation)
	}
	return nil
}

// nodeStartingAt is the form whose first byte is start.
func nodeStartingAt(n *sexp.Node, start int) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind != sexp.File && n.Kind != sexp.Whitespace && n.Kind != sexp.Comment && n.Start == start {
		return n
	}
	for _, child := range n.Children {
		if found := nodeStartingAt(child, start); found != nil {
			return found
		}
	}
	return nil
}

// insertCollectionItem appends item to the part of a collection that holds
// its literal elements: the collection's own list, or an editable part of
// an append-style collection. A packages collection puts the item into its
// (specifications->packages '(…)) anchor when there is one, ahead of any
// variable list; every other collection takes the last editable (list …)
// or (cons* …) part.
func insertCollectionItem(src []byte, node *sexp.Node, item string, kind Kind) ([]byte, error) {
	a, err := insertionAnchor(node, kind)
	if err != nil {
		return nil, err
	}
	if kind == Packages {
		item, err = packageExpression(a, item)
		if err != nil {
			return nil, err
		}
	}
	if a.tail != nil {
		return insertChainItem(src, a, item)
	}
	return appendElement(src, a.node, item)
}

func insertionAnchor(node *sexp.Node, kind Kind) (compoundAnchor, error) {
	c := compoundOf(node)
	if c == nil {
		return compoundAnchor{node: node, items: dataNodes(node)}, nil
	}
	if kind == Packages {
		if a, ok := c.specificationAnchor(); ok {
			a.node = a.spec
			return a, nil
		}
	}
	for i := len(c.anchors) - 1; i >= 0; i-- {
		a := c.anchors[i]
		if a.editable && (a.head == "list" || a.head == "cons*") {
			return a, nil
		}
	}
	return compoundAnchor{}, fmt.Errorf("复合值没有可插入的锚定列表: %w", errs.ErrUnsupportedShape)
}

// removeCollectionItem removes target from the part of a collection that
// holds it.
func removeCollectionItem(src []byte, node, target *sexp.Node) ([]byte, error) {
	c := compoundOf(node)
	if c == nil {
		return removeNode(src, node, target)
	}
	for _, a := range c.anchors {
		if !a.editable {
			continue
		}
		for _, item := range a.items {
			if item != target {
				continue
			}
			switch {
			case a.spec != nil:
				return removeNode(src, a.spec, target)
			case a.head == "list":
				return removeNode(src, a.node, target)
			case a.head == "arg":
				return removeNode(src, a.parent, target)
			case a.head == "cons" || a.head == "cons*":
				if len(a.items) == 1 {
					tail := strings.TrimSpace(string(src[a.tail.Start:a.tail.End]))
					return sexp.Replace(src, node.Start, node.End, []byte(tail)), nil
				}
				return removeNode(src, a.node, target)
			}
			return nil, fmt.Errorf("要移除的项所在的锚点不能编辑: %w", errs.ErrUnsupportedShape)
		}
	}
	return nil, fmt.Errorf("要移除的项不在集合的锚定列表里: %w", errs.ErrUnsupportedShape)
}

// listSet 改写锚定列表一个条目的原文。条目被替换为恰好一个平衡的
// Scheme 形式；用于内核参数这类顺序与拼写都重要的字符串清单的行内编辑。
func (m *Model) listSet(fieldID string, anchor, item int, text string) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	validated, err := listItemText(text)
	if err != nil {
		return nil, err
	}
	c := compoundOf(f.Node)
	if c == nil {
		return nil, fmt.Errorf("字段 %s 的值不是 append/cons/cons* 复合值: %w", fieldID, errs.ErrUnsupportedShape)
	}
	a, err := c.anchorAt(anchor)
	if err != nil {
		return nil, err
	}
	if !a.editable {
		return nil, fmt.Errorf("字段 %s 的第 %d 个锚点不能编辑条目: %w", fieldID, anchor, errs.ErrUnsupportedShape)
	}
	if item < 0 || item >= len(a.items) {
		return nil, fmt.Errorf("字段 %s 第 %d 个锚点没有第 %d 项（共 %d 项）: %w",
			fieldID, anchor, item, len(a.items), errs.ErrNotFound)
	}
	data := m.Files[f.File].Data
	target := a.items[item]
	old := itemTexts(data, a.items)
	if old[item] == validated {
		return nil, nil // 无变化，幂等
	}
	updated := sexp.Replace(data, target.Start, target.End, []byte(validated))
	want := append([]string{}, old...)
	want[item] = validated
	if err := verifyListItems(updated, f, anchor, want, ""); err != nil {
		return nil, err
	}
	change, err := m.change(f.File, updated, "改写条目 "+validated, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// listMove 把锚定列表的第 item 项移到第 to 位（其余项相对顺序不变）。
// 实现上取出该项原文、删除、在目标位置前插入，保留其余项的注释与排版。
// to 与 item 相同或是其后一位时没有变化。
func (m *Model) listMove(fieldID string, anchor, item, to int) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	c := compoundOf(f.Node)
	if c == nil {
		return nil, fmt.Errorf("字段 %s 的值不是 append/cons/cons* 复合值: %w", fieldID, errs.ErrUnsupportedShape)
	}
	a, err := c.anchorAt(anchor)
	if err != nil {
		return nil, err
	}
	if !a.editable {
		return nil, fmt.Errorf("字段 %s 的第 %d 个锚点不能排序条目: %w", fieldID, anchor, errs.ErrUnsupportedShape)
	}
	n := len(a.items)
	if item < 0 || item >= n {
		return nil, fmt.Errorf("字段 %s 第 %d 个锚点没有第 %d 项（共 %d 项）: %w",
			fieldID, anchor, item, n, errs.ErrNotFound)
	}
	if to < 0 {
		to = 0
	}
	if to > n-1 {
		to = n - 1
	}
	if to == item {
		return nil, nil
	}
	if a.spec != nil || a.head != "list" {
		// cons 链与 specifications 锚点的排版假设不足，排序只支持
		// 字面 (list …)；其余形状失败关闭。
		return nil, fmt.Errorf("字段 %s 的第 %d 个锚点不是字面列表，不能排序: %w", fieldID, anchor, errs.ErrUnsupportedShape)
	}
	data := m.Files[f.File].Data
	old := itemTexts(data, a.items)
	target := a.items[item]
	text := strings.TrimSpace(string(data[target.Start:target.End]))

	// 先删除该项。
	removed, err := removeNode(data, a.node, target)
	if err != nil {
		return nil, err
	}
	// 删除后列表节点区间变化，重新解析定位。
	src2, err := sexp.Parse(removed)
	if err != nil {
		return nil, err
	}
	node := nodeStartingAt(src2.Root, f.Node.Start)
	if node == nil {
		return nil, fmt.Errorf("删除后找不到值节点: %w", errs.ErrValidation)
	}
	c2 := compoundOf(node)
	if c2 == nil {
		return nil, fmt.Errorf("删除后不是复合值: %w", errs.ErrValidation)
	}
	a2, err := c2.anchorAt(anchor)
	if err != nil {
		return nil, err
	}

	// 目标位置（删除后的索引）：前移时删除点之前少了一项，目标位
	// 不变；后移时同样按删除后序列的序号理解，insertAt == to。
	insertAt := to
	var updated []byte
	remaining := a2.items
	switch {
	case len(remaining) == 0:
		// 只剩这一项：用通用追加写回。
		updated, err = appendElement(removed, a2.node, text)
		if err != nil {
			return nil, err
		}
	case insertAt < len(remaining):
		// 插到第 insertAt 项之前。目标项独占一行时按行插入并沿用其
		// 缩进；与相邻元素同行（单行列表）时行内加空格插入。
		anchor2 := remaining[insertAt]
		lineStart := lineStartAt(removed, anchor2.Start)
		// 行首到该元素之间全是空白才算独占一行，按行插入并沿用缩进；
		// 否则（单行列表元素挤在一行）行内加空格插入。
		if strings.TrimRight(string(removed[lineStart:anchor2.Start]), " \t") == "" {
			indent := lineIndentAt(removed, anchor2.Start)
			updated = sexp.Insert(removed, lineStart, []byte(indent+text+"\n"))
		} else {
			updated = sexp.Insert(removed, anchor2.Start, []byte(text+" "))
		}
	default:
		// 移到末尾：追加。
		updated, err = appendElement(removed, a2.node, text)
		if err != nil {
			return nil, err
		}
	}

	// 期望顺序：old 去掉 item 后在 insertAt 处放回。
	rest := append([]string{}, old[:item]...)
	rest = append(rest, old[item+1:]...)
	want := append([]string{}, rest[:insertAt]...)
	want = append(want, old[item])
	want = append(want, rest[insertAt:]...)
	if err := verifyListItems(updated, f, anchor, want, ""); err != nil {
		return nil, err
	}
	change, err := m.change(f.File, updated, "移动条目 "+text, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
