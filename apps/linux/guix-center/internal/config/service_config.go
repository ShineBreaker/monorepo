// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// serviceConfigScan accumulates the fragments of one service entry's list
// configuration: every quoted alist or string list, in document order.
type serviceConfigScan struct {
	kind  ServiceConfigKind
	pairs []sexp.Pair
	items []sexp.Item
}

// serviceConfigOf reads the configuration value of a service entry as an
// alist or a string list, possibly an (append …) of several quoted
// fragments. It returns nil for any other shape, a configuration record
// included, so the page falls back to the source snippet instead of
// guessing.
func serviceConfigOf(src *sexp.Source, node *sexp.Node) *ServiceConfig {
	if node == nil {
		return nil
	}
	var scan serviceConfigScan
	if !scan.add(src, node) {
		return nil
	}
	switch scan.kind {
	case ServicePairs:
		if len(scan.pairs) == 0 {
			return nil
		}
		return &ServiceConfig{Kind: ServicePairs, Pairs: scan.pairs}
	case ServiceStrings:
		if len(scan.items) == 0 {
			return nil
		}
		return &ServiceConfig{Kind: ServiceStrings, Items: scan.items}
	}
	return nil
}

// add reads the value or the arguments of an (append …).
func (s *serviceConfigScan) add(src *sexp.Source, node *sexp.Node) bool {
	list := unwrapList(node)
	if list == nil {
		return false
	}
	if list.Head() == "append" {
		args := dataNodes(list)
		if len(args) == 0 {
			return false
		}
		for _, arg := range args {
			if !s.fragment(src, arg) {
				return false
			}
		}
		return true
	}
	return s.fragment(src, node)
}

// fragment reads one quoted list: an alist of dotted pairs or a list of
// strings. An empty fragment adds nothing; the kind is fixed by the first
// non-empty fragment and every later one must agree.
func (s *serviceConfigScan) fragment(src *sexp.Source, node *sexp.Node) bool {
	list := unwrapList(node)
	if list == nil {
		return false
	}
	forms := dataNodes(list)
	if len(forms) == 0 {
		return true
	}
	kind := serviceFragmentKind(forms)
	if kind == "" {
		return false
	}
	if s.kind != "" && s.kind != kind {
		return false
	}
	s.kind = kind
	switch kind {
	case ServicePairs:
		var pairs []sexp.Pair
		var err error
		if src != nil {
			pairs, err = src.Pairs(list)
		} else {
			pairs, err = list.Pairs()
		}
		if err != nil {
			return false
		}
		s.pairs = append(s.pairs, pairs...)
	case ServiceStrings:
		for _, item := range forms {
			text := ""
			if item.Kind == sexp.String {
				v, ok := item.Value()
				if !ok {
					return false
				}
				text = v
			} else if src != nil && item.Start >= 0 && item.Start < item.End && item.End <= len(src.Data) {
				text = string(src.Data[item.Start:item.End])
			} else {
				text = item.Text
			}
			s.items = append(s.items, sexp.Item{Value: text, Node: item})
		}
	}
	return true
}

// serviceFragmentKind classifies one quoted list. A list of dotted pairs is
// an alist; a list of strings or computed values (unquotes) is a string
// list. Anything else, a configuration record included, is not a shape the
// model reads.
func serviceFragmentKind(forms []*sexp.Node) ServiceConfigKind {
	allPairs := true
	for _, form := range forms {
		if !isPairForm(form) {
			allPairs = false
			break
		}
	}
	if allPairs {
		return ServicePairs
	}
	for _, form := range forms {
		if form.Kind != sexp.String && form.Kind != sexp.Quote {
			return ""
		}
	}
	return ServiceStrings
}

// isPairForm reports whether n is a (key . value) dotted pair whose key is a
// string or a symbol.
func isPairForm(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.List {
		return false
	}
	forms := n.Forms()
	if len(forms) != 3 || forms[1].Kind != sexp.Symbol || forms[1].Text != "." {
		return false
	}
	return forms[0].Kind == sexp.String || forms[0].Kind == sexp.Symbol
}

// serviceConfigNode is the configuration value of a service entry: the third
// argument of simple-service, or the one argument of (service TYPE …).
func serviceConfigNode(entry *sexp.Node) *sexp.Node {
	forms := entry.Forms()
	switch entry.Head() {
	case "simple-service":
		if len(forms) >= 4 {
			return forms[3]
		}
	case "service":
		if len(forms) == 3 {
			return forms[2]
		}
	}
	return nil
}

// serviceConfigSource is the source text of the configuration arguments of a
// service entry, "" when it has none. The page shows it when the model cannot
// parse the shape.
func (m *Model) serviceConfigSource(collID string, index int) (string, error) {
	c, err := m.collection(collID)
	if err != nil {
		return "", err
	}
	if c.Kind != Services {
		return "", fmt.Errorf("%s 不是服务集合: %w", collID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(c.Services) {
		return "", fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", index, len(c.Services), errs.ErrNotFound)
	}
	c, index, err = m.serviceOwnerIndex(c, index)
	if err != nil {
		return "", err
	}
	f := m.Files[c.File]
	if f == nil {
		return "", errs.ErrNotFound
	}
	forms := c.Services[index].Forms()
	start := -1
	switch c.Services[index].Head() {
	case "service":
		if len(forms) > 2 {
			start = 2
		}
	case "simple-service":
		if len(forms) > 3 {
			start = 3
		}
	}
	if start < 0 {
		return "", nil
	}
	parts := make([]string, 0, len(forms)-start)
	for _, form := range forms[start:] {
		if form.Start < 0 || form.End > len(f.Data) {
			return "", errs.ErrNotFound
		}
		parts = append(parts, string(f.Data[form.Start:form.End]))
	}
	return strings.Join(parts, " "), nil
}

func (m *Model) setServiceConfigPair(collID string, index, pair int, key, value string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Services {
		return nil, fmt.Errorf("%s 不是服务集合: %w", collID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(c.Services) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", index, len(c.Services), errs.ErrNotFound)
	}
	c, index, err = m.serviceOwnerIndex(c, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServicePairs {
		return nil, fmt.Errorf("服务条目 %d 的配置不是键值表: %w", index, errs.ErrUnsupportedShape)
	}
	if pair < 0 || pair >= len(cfg.Pairs) {
		return nil, fmt.Errorf("第 %d 对不存在（共 %d 对）: %w", pair, len(cfg.Pairs), errs.ErrNotFound)
	}
	p := cfg.Pairs[pair]
	if key == "" {
		key = p.Key.Value
	}
	if key != p.Key.Value {
		for j, other := range cfg.Pairs {
			if j != pair && other.Key.Value == key {
				return nil, fmt.Errorf("键 %q 重复（跨所有分片检查）: %w", key, errs.ErrValidation)
			}
		}
	}
	data := m.Files[c.File].Data
	// Replace the value first: it is to the right of the key.
	if value != p.Value.Value {
		text, err := renderPairValue(p.Value.Node.Kind, value)
		if err != nil {
			return nil, fmt.Errorf("键 %s 的值: %w", key, err)
		}
		data = sexp.Replace(data, p.Value.Node.Start, p.Value.Node.End, []byte(text))
	}
	if key != p.Key.Value {
		text, err := renderPairKey(p.Key.Node.Kind, key)
		if err != nil {
			return nil, err
		}
		data = sexp.Replace(data, p.Key.Node.Start, p.Key.Node.End, []byte(text))
	}
	change, err := m.change(c.File, data, "设置 "+key, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) setServiceConfigString(collID string, index, item int, value string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Services {
		return nil, fmt.Errorf("%s 不是服务集合: %w", collID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(c.Services) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", index, len(c.Services), errs.ErrNotFound)
	}
	c, index, err = m.serviceOwnerIndex(c, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceStrings {
		return nil, fmt.Errorf("服务条目 %d 的配置不是字符串清单: %w", index, errs.ErrUnsupportedShape)
	}
	if item < 0 || item >= len(cfg.Items) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", item, len(cfg.Items), errs.ErrNotFound)
	}
	entry := cfg.Items[item]
	text, err := renderPairValue(entry.Node.Kind, value)
	if err != nil {
		return nil, fmt.Errorf("第 %d 项: %w", item, err)
	}
	data := sexp.Replace(m.Files[c.File].Data, entry.Node.Start, entry.Node.End, []byte(text))
	change, err := m.change(c.File, data, "设置第 "+fmt.Sprint(item+1)+" 项", c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// serviceOwnerIndex resolves a foreign service entry to the collection and
// index that actually hold its bytes.
func (m *Model) serviceOwnerIndex(c *Collection, index int) (*Collection, int, error) {
	entry := c.Services[index]
	if !c.foreignNode(entry) {
		return c, index, nil
	}
	target := serviceOwner(m, c, entry)
	if target == "" {
		return nil, 0, fmt.Errorf("第 %d 个服务条目来自符号引用的模块集合，请在该 define 里编辑: %w", index, errs.ErrUnsupportedShape)
	}
	inner, err := m.collection(target)
	if err != nil {
		return nil, 0, err
	}
	for i, se := range inner.Services {
		if se == entry {
			return inner, i, nil
		}
	}
	return nil, 0, fmt.Errorf("第 %d 个服务条目在 %s 里定位失败: %w", index, target, errs.ErrUnsupportedShape)
}
