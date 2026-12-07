package config

import (
	"bytes"
	"cmp"
	"fmt"
	"slices"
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
	start int
	end   int
	key   string
	time  int64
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
	if kind != SortByTime && kind != SortByName {
		return nil, errs.ErrValidation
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

	// Every movable form must be a direct sibling in source order.
	units := make([]sortUnit, n)
	var parent *sexp.Node
	var siblings []*sexp.Node
	for i := range units {
		var node *sexp.Node
		var key string
		if col.Kind == Services {
			node = col.Services[i]
			if col.foreignNode(node) {
				return nil, fmt.Errorf("第 %d 个服务来自其他定义: %w", i, errs.ErrUnsupportedShape)
			}
			key = ServiceInstanceName(node)
			if node != nil && node.Head() == "service" {
				key = strings.TrimSuffix(key, "-service-type")
			}
		} else {
			node, key = col.Items[i].Node, col.Items[i].Value
		}
		if node == nil || node.Start < 0 || node.End > len(data) || node.Start >= node.End {
			return nil, fmt.Errorf("第 %d 项没有可排序的原文: %w", i, errs.ErrUnsupportedShape)
		}
		if i == 0 {
			parent = parentOf(col.Node, node)
			if parent != nil {
				forms := parent.Forms()
				if at := slices.Index(forms, node); at >= 0 {
					siblings = forms[at:]
				}
			}
		}
		if i >= len(siblings) || siblings[i] != node {
			return nil, fmt.Errorf("条目不是同一列表中连续的表单: %w", errs.ErrUnsupportedShape)
		}
		start := node.Start
		if doc := scanItemDoc(parent, node); doc.found {
			start = doc.start
		}
		for start > 0 && (data[start-1] == ' ' || data[start-1] == '\t') {
			start--
		}
		if i > 0 && start < units[i-1].end {
			return nil, fmt.Errorf("第 %d 项与前项原文重叠或逆序: %w", i, errs.ErrUnsupportedShape)
		}
		units[i] = sortUnit{start: start, end: node.End, key: key}
		if kind == SortByTime {
			units[i].time = times[i]
		}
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
	ordered := slices.Clone(units)
	compare := func(a, b sortUnit) int {
		if descending {
			a, b = b, a
		}
		if kind == SortByName {
			return cmp.Compare(a.key, b.key)
		}
		if a.time == 0 && b.time != 0 {
			return 1
		}
		if b.time == 0 && a.time != 0 {
			return -1
		}
		return cmp.Compare(a.time, b.time)
	}
	for start := 0; start < n; {
		end := start + 1
		for end < n && gid[end] == gid[start] {
			end++
		}
		slices.SortStableFunc(ordered[start:end], compare)
		start = end
	}
	if slices.Equal(units, ordered) {
		return nil, nil
	}
	var region bytes.Buffer
	for i, u := range ordered {
		if i > 0 {
			region.Write(data[units[i-1].end:units[i].start])
		}
		region.Write(data[u.start:u.end])
	}
	updated := sexp.Replace(data, units[0].start, units[n-1].end, region.Bytes())
	change, err := m.change(col.File, updated, "组内排序", col.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
