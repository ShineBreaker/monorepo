package config

import (
	"bytes"
	"fmt"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// sortitems.go: in-group sorting of collection items. The user owns the
// order of a collection; this operation rewrites it deliberately. Sorting
// is segment-local: banner comments (—— 标题 ——) pin group boundaries and
// never move, items only permute inside their own segment. Each item
// travels with its documentation comment block. The write is one byte
// replacement of the item region: separators (whitespace, blank lines,
// banners) stay byte-identical in place, only the (doc + form) units swap
// positions.

// SortKeyKind chooses the ordering key.
type SortKeyKind int

const (
	// SortByName orders by the item's display name: the service type or
	// instance name for services, the specification or symbol for packages.
	SortByName SortKeyKind = iota
	// SortByTime orders by introduction time passed in from the caller
	// (the model does not do Git); zero means unknown and sorts last in
	// ascending order.
	SortByTime
)

// sortUnit is one item's movable text: its documentation comment run plus
// the form itself.
type sortUnit struct {
	index int
	start int
	end   int
	key   string
	time  int64
}

// sortKeyOf derives the name key of one item node, mirroring the GUI's
// service display rule: the type name for (service …), the instance name
// for simple-service and udev-rules-service.
func sortKeyOf(node *sexp.Node) string {
	if arg := singleSpecification(node); arg != nil {
		name, _ := arg.Value()
		return name
	}
	forms := node.Forms()
	if len(forms) >= 2 && forms[0].Text == "service" {
		return strings.TrimSuffix(forms[1].Text, "-service-type")
	}
	if len(forms) >= 3 && forms[0].Text == "simple-service" {
		return unquote(forms[1].Text)
	}
	if len(forms) >= 3 && forms[0].Text == "udev-rules-service" {
		return unquote(forms[1].Text)
	}
	if len(forms) >= 2 && forms[0].Text == "extra-special-file" {
		if v, ok := forms[1].Value(); ok {
			return v
		}
	}
	if node.Kind == sexp.String {
		if v, ok := node.Value(); ok {
			return v
		}
	}
	return node.Text
}

func unquote(s string) string {
	return strings.TrimPrefix(s, "'")
}

// sortItems reorders the items of a services or packages collection within
// their groups. times is required for SortByTime and must have one entry
// per item (unix seconds, 0 = unknown).
func (m *Model) sortItems(collID string, kind SortKeyKind, descending bool, times []int64) ([]Change, error) {
	col, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if col.Kind != Services && col.Kind != Packages {
		return nil, fmt.Errorf("只有服务与软件包集合支持排序: %w", errs.ErrUnsupportedShape)
	}
	n := len(col.Services)
	if col.Kind == Packages {
		n = len(col.Items)
	}
	if n < 2 {
		return nil, nil
	}
	if kind == SortByTime && len(times) != n {
		return nil, fmt.Errorf("时间键数量 %d 与条目数 %d 不一致: %w", len(times), n, errs.ErrValidation)
	}
	fm := m.Files[col.File]
	if fm == nil {
		return nil, fmt.Errorf("集合的文件 %s 不在模型里: %w", col.File, errs.ErrNotFound)
	}
	data := fm.Data
	// 树用模型加载时的解析：col.Node 与各条目节点同属一棵树，
	// 新鲜 Parse 的指针体系对不上。

	// 定位条目节点与共同父列表。
	nodes := make([]*sexp.Node, n)
	var parent *sexp.Node
	for i := 0; i < n; i++ {
		var node *sexp.Node
		if col.Kind == Services {
			if i < len(col.ServiceFiles) && col.ServiceFiles[i] != "" && col.ServiceFiles[i] != col.File {
				return nil, fmt.Errorf("第 %d 项的字节在 %s，外来条目不参与排序: %w", i, col.ServiceFiles[i], errs.ErrUnsupportedShape)
			}
			node = col.Services[i]
		} else {
			node = col.Items[i].Node
		}
		if node == nil {
			return nil, fmt.Errorf("第 %d 项没有语法树节点，集合形状不可排序: %w", i, errs.ErrUnsupportedShape)
		}
		p := parentOf(col.Node, node)
		if p == nil {
			return nil, fmt.Errorf("第 %d 项不在集合定义的语法树内（let/map 等计算形状），排序失败关闭: %w", i, errs.ErrUnsupportedShape)
		}
		if parent == nil {
			parent = p
		} else if parent != p {
			return nil, fmt.Errorf("条目分散在多个列表里，排序失败关闭: %w", errs.ErrUnsupportedShape)
		}
		nodes[i] = node
	}

	// 计算每个条目的可移动单元（文档注释块 + 本体）。
	units := make([]sortUnit, n)
	for i, node := range nodes {
		doc := scanItemDoc(parent, node)
		start := node.Start
		if doc.found {
			start = doc.start
		}
		// 回退到行首缩进：单元带走自己的缩进。
		for start > 0 && data[start-1] != '\n' && (data[start-1] == ' ' || data[start-1] == '\t') {
			start--
		}
		u := sortUnit{index: i, start: start, end: node.End, key: sortKeyOf(node)}
		if kind == SortByTime {
			u.time = times[i]
		}
		units[i] = u
	}

	// 分组分段：组标签钉住边界，排序只在连续同组段内进行。
	// 组外（0）与组内（组序号+1）不混，跨越组边界的连续段各算一段。
	gid := make([]int, n)
	next := 0
	for i := 0; i < n; i++ {
		for next < len(col.Groups) && i >= col.Groups[next].Last {
			next++
		}
		if next < len(col.Groups) && i >= col.Groups[next].First && i < col.Groups[next].Last {
			gid[i] = next + 1
		}
	}
	segments := make([]int, n)
	cur, prevGroup := -1, -2
	for i := 0; i < n; i++ {
		if gid[i] != prevGroup {
			cur++
			prevGroup = gid[i]
		}
		segments[i] = cur
	}

	// 段内排序。
	order := make([]int, n) // 位置 k 放原条目 order[k]
	for i := range order {
		order[i] = i
	}
	less := func(a, b int) bool {
		ua, ub := units[a], units[b]
		if kind == SortByName {
			if ua.key != ub.key {
				if descending {
					return ua.key > ub.key
				}
				return ua.key < ub.key
			}
			return false
		}
		ta, tb := ua.time, ub.time
		// 未知时间（0）升序排最后。
		if ta == 0 {
			ta = 1<<62 - 1
		}
		if tb == 0 {
			tb = 1<<62 - 1
		}
		if ta != tb {
			if descending {
				return ta > tb
			}
			return ta < tb
		}
		return false
	}
	// 逐段稳定排序。
	for start := 0; start < n; {
		end := start + 1
		for end < n && segments[end] == segments[start] {
			end++
		}
		seg := order[start:end]
		sort.SliceStable(seg, func(x, y int) bool { return less(seg[x], seg[y]) })
		copy(order[start:end], seg)
		start = end
	}
	identity := true
	for i := range order {
		if order[i] != i {
			identity = false
			break
		}
	}
	if identity {
		return nil, nil
	}

	// 重写：区域 = 第一单元起到最后单元末；分隔符原地不动，单元换位。
	// 单元按文档顺序本已递增；区域文本逐段重组。
	type span struct{ start, end int }
	unitText := make([][]byte, n)
	for i := range units {
		unitText[i] = bytes.Clone(data[units[i].start:units[i].end])
	}
	// 分隔符：unit_i.end 到 unit_{i+1}.start 之间的原文（含横幅、空行）。
	seps := make([][]byte, n-1)
	for i := 0; i < n-1; i++ {
		seps[i] = bytes.Clone(data[units[i].end:units[i+1].start])
	}
	var region bytes.Buffer
	for pos := 0; pos < n; pos++ {
		region.Write(unitText[order[pos]])
		if pos < n-1 {
			region.Write(seps[pos])
		}
	}
	regionStart := units[0].start
	regionEnd := units[n-1].end
	updated := sexp.Replace(data, regionStart, regionEnd, region.Bytes())
	if err := validateEdit(col.File, updated); err != nil {
		return nil, err
	}
	// round-trip：重解析必须成功，且区域外字节不变。
	if _, err := sexp.Parse(updated); err != nil {
		return nil, fmt.Errorf("写入后重新解析失败: %w", err)
	}
	if !bytes.Equal(updated[:regionStart], data[:regionStart]) || !bytes.Equal(updated[len(updated)-(len(data)-regionEnd):], data[regionEnd:]) {
		return nil, fmt.Errorf("排序改动了条目区域之外的字节: %w", errs.ErrValidation)
	}
	change, err := m.change(col.File, updated, "组内排序", col.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
