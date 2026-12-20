// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// serviceConfigScan accumulates the fragments of one service entry's list
// configuration: every quoted alist or string list, in document order.
type serviceConfigScan struct {
	kind      ServiceConfigKind
	pairs     []sexp.Pair
	items     []sexp.Item
	fragments []*sexp.Node // 每个分片的数据列表节点（去掉引号后）
	elems     []*sexp.Node // 与 pairs（键值表、文件映射）或 items（字符串清单）平行的元素节点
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
	case ServicePairs, ServiceFileMap:
		if len(scan.pairs) == 0 {
			return nil
		}
		return &ServiceConfig{Kind: scan.kind, Pairs: scan.pairs, Fragments: scan.fragments, Elems: scan.elems}
	case ServiceStrings:
		if len(scan.items) == 0 {
			return nil
		}
		return &ServiceConfig{Kind: ServiceStrings, Items: scan.items, Fragments: scan.fragments, Elems: scan.elems}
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
	s.fragments = append(s.fragments, list)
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
		s.elems = append(s.elems, forms...)
	case ServiceFileMap:
		for _, form := range forms {
			pair, ok := fileMapPairOf(src, form)
			if !ok {
				return false
			}
			s.pairs = append(s.pairs, pair)
			s.elems = append(s.elems, form)
		}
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
			s.elems = append(s.elems, item)
		}
	}
	return true
}

// fileMapPairOf reads one (PATH TARGET) two-element list, its
// (list PATH TARGET) constructor, or its quasiquoted `(PATH ,TARGET)
// entry as a pair. The key must be a string; the value can be any form.
// A quasiquoted entry that unquotes its target pairs the inner
// expression, so the pair value is the target itself and a value edit
// rewrites only the bytes after the comma, leaving the comma in place.
// The value item keeps the node's source text (read from src, falling
// back to the atom text), not an unquoted value, so a structured value
// round-trips unchanged when only the key is edited.
func fileMapPairOf(src *sexp.Source, n *sexp.Node) (sexp.Pair, bool) {
	if n == nil {
		return sexp.Pair{}, false
	}
	quasi := n.Kind == sexp.Quote && n.Prefix == "`" && len(n.Children) == 1
	if quasi {
		n = n.Children[0]
	}
	if n.Kind != sexp.List || n.Prefix != "" {
		return sexp.Pair{}, false
	}
	forms := n.Forms()
	var key, value *sexp.Node
	switch {
	case len(forms) == 3 && forms[0].Kind == sexp.Symbol && forms[0].Text == "list":
		key, value = forms[1], forms[2]
	case len(forms) == 2:
		key, value = forms[0], forms[1]
	default:
		return sexp.Pair{}, false
	}
	if key.Kind != sexp.String {
		return sexp.Pair{}, false
	}
	kv, ok := key.Value()
	if !ok {
		return sexp.Pair{}, false
	}
	if quasi && value.Kind == sexp.Quote && value.Prefix == "," && len(value.Children) == 1 {
		value = value.Children[0]
	}
	text := value.Text
	if text == "" && src != nil && value.Start >= 0 && value.End <= len(src.Data) && value.Start < value.End {
		text = string(src.Data[value.Start:value.End])
	}
	return sexp.Pair{
		Key:   sexp.Item{Value: kv, Node: key},
		Value: sexp.Item{Value: text, Node: value},
	}, true
}

// serviceFragmentKind classifies one quoted list. A list of dotted pairs is
// an alist; a list of two-element (PATH TARGET) entries, their list
// constructors or their quasiquoted `(PATH ,TARGET) form is a file map;
// a list of strings or computed values (unquotes) is a string list. The
// file-map pass runs before the string fallback, so a quasiquoted entry
// reads as a file map instead of as a bare quoted value. Anything else, a
// configuration record included, is not a shape the model reads.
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
	allFileMap := true
	for _, form := range forms {
		if _, ok := fileMapPairOf(nil, form); !ok {
			allFileMap = false
			break
		}
	}
	if allFileMap {
		return ServiceFileMap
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
	c, index, err := m.ServiceOwner(collID, index)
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
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || (cfg.Kind != ServicePairs && cfg.Kind != ServiceFileMap) {
		return nil, fmt.Errorf("服务条目 %d 的配置不是键值表或文件映射: %w", index, errs.ErrUnsupportedShape)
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
	c, cfg, err := m.serviceStringConfig(collID, index)
	if err != nil {
		return nil, err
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

// ServiceOwner resolves a collection index to the collection and index
// holding the entry's bytes, through any number of assembly references.
func (m *Model) ServiceOwner(collID string, index int) (*Collection, int, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, 0, err
	}
	if c.Kind != Services {
		return nil, 0, fmt.Errorf("%s 不是服务集合: %w", collID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(c.Services) {
		return nil, 0, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", index, len(c.Services), errs.ErrNotFound)
	}
	entry := c.Services[index]
	if !c.foreignNode(entry) {
		return c, index, nil
	}
	for _, ref := range c.linked {
		inner := m.collectionOf(ref.file, ref.name, Services)
		if inner != nil && !inner.foreignNode(entry) {
			if i := slices.Index(inner.Services, entry); i >= 0 {
				return inner, i, nil
			}
		}
	}
	return nil, 0, fmt.Errorf("第 %d 个服务条目缺少所属集合: %w", index, errs.ErrUnsupportedShape)
}

// servicePairConfig resolves the collection (foreign redirection applied)
// and the pair-list configuration of entry index: ServicePairs or
// ServiceFileMap. It is the shared preamble of the file-map edit
// operations.
func (m *Model) servicePairConfig(collID string, index int) (*Collection, *ServiceConfig, error) {
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || (cfg.Kind != ServicePairs && cfg.Kind != ServiceFileMap) {
		return nil, nil, fmt.Errorf("服务条目 %d 的配置不是键值表或文件映射: %w", index, errs.ErrUnsupportedShape)
	}
	return c, cfg, nil
}

// servicePair bounds-checks pair against cfg.
func servicePair(cfg *ServiceConfig, pair int) (sexp.Pair, error) {
	if pair < 0 || pair >= len(cfg.Pairs) {
		return sexp.Pair{}, fmt.Errorf("第 %d 对不存在（共 %d 对）: %w", pair, len(cfg.Pairs), errs.ErrNotFound)
	}
	return cfg.Pairs[pair], nil
}

// addServiceConfigPair appends a minimal two-element entry to a key-value or
// file-map configuration, mimicking the syntax of the last existing element:
// a (list "" "") constructor, a literal ("" "") entry, a quasiquoted
// `("" ,"") entry, or a ("" . "") dotted pair. The user edits both cells
// in place afterwards. Insertion goes into the last fragment in document
// order.
func (m *Model) addServiceConfigPair(collID string, index int) ([]Change, error) {
	c, cfg, err := m.servicePairConfig(collID, index)
	if err != nil {
		return nil, err
	}
	if len(cfg.Elems) == 0 {
		return nil, fmt.Errorf("配置没有可参照的项: %w", errs.ErrUnsupportedShape)
	}
	last := cfg.Elems[len(cfg.Elems)-1]
	item, summary := pairSkeleton(last), "添加键值对"
	if cfg.Kind == ServiceFileMap {
		item, summary = fileMapSkeleton(last), "添加映射对"
	}
	return m.appendServiceConfigElement(c, cfg, item, summary)
}

// fileMapSkeleton is the minimal file-map entry that matches the syntax of
// the last existing element.
func fileMapSkeleton(elem *sexp.Node) string {
	if elem == nil {
		return `("" "")`
	}
	if elem.Kind == sexp.Quote && elem.Prefix == "`" {
		return "`(\"\" ,\"\")"
	}
	if len(elem.Forms()) == 3 {
		return `(list "" "")`
	}
	return `("" "")`
}

// pairSkeleton is the minimal dotted pair that matches the syntax of the
// last existing key-value element.
func pairSkeleton(elem *sexp.Node) string {
	if elem != nil && elem.Kind == sexp.List {
		if forms := elem.Forms(); len(forms) == 3 && forms[0].Kind == sexp.Symbol && forms[0].Text == "cons" {
			return `(cons "" "")`
		}
	}
	return `("" . "")`
}

// appendServiceConfigElement inserts item into the last fragment of a
// list-shaped service configuration, in document order.
func (m *Model) appendServiceConfigElement(c *Collection, cfg *ServiceConfig, item, summary string) ([]Change, error) {
	if len(cfg.Fragments) == 0 {
		return nil, fmt.Errorf("配置没有可插入的分片: %w", errs.ErrUnsupportedShape)
	}
	data, err := appendElement(m.Files[c.File].Data, cfg.Fragments[len(cfg.Fragments)-1], item)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, data, summary, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// removeServiceConfigElement removes one element node of a list-shaped
// service configuration from the fragment that holds it.
func (m *Model) removeServiceConfigElement(c *Collection, cfg *ServiceConfig, elem *sexp.Node, summary string) ([]Change, error) {
	var container *sexp.Node
	for _, fragment := range cfg.Fragments {
		if elem.Start >= fragment.Start && elem.End <= fragment.End {
			container = fragment
			break
		}
	}
	if container == nil {
		return nil, fmt.Errorf("元素不在任何分片里: %w", errs.ErrUnsupportedShape)
	}
	data, err := removeNode(m.Files[c.File].Data, container, elem)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, data, summary, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// removeServiceConfigPair removes one entry of a key-value or file-map
// configuration from its containing fragment.
func (m *Model) removeServiceConfigPair(collID string, index, pair int) ([]Change, error) {
	c, cfg, err := m.servicePairConfig(collID, index)
	if err != nil {
		return nil, err
	}
	if _, err := servicePair(cfg, pair); err != nil {
		return nil, err
	}
	if pair >= len(cfg.Elems) {
		return nil, fmt.Errorf("第 %d 对没有元素节点: %w", pair, errs.ErrNotFound)
	}
	summary := "移除键值对"
	if cfg.Kind == ServiceFileMap {
		summary = "移除映射对"
	}
	return m.removeServiceConfigElement(c, cfg, cfg.Elems[pair], summary)
}

// replaceServiceConfigPairValue replaces the value of one pair with text:
// the text must parse as exactly one form. Unlike SetServiceConfigPair it
// accepts any shape, so a file-append target or another computed value is
// editable; the caller is the snippet editor, which shows the original
// source before the edit.
func (m *Model) replaceServiceConfigPairValue(collID string, index, pair int, text string) ([]Change, error) {
	c, cfg, err := m.servicePairConfig(collID, index)
	if err != nil {
		return nil, err
	}
	p, err := servicePair(cfg, pair)
	if err != nil {
		return nil, err
	}
	trimmed := strings.TrimSpace(text)
	if trimmed == "" {
		return nil, fmt.Errorf("值为空: %w", errs.ErrValidation)
	}
	parsed, err := sexp.Parse([]byte(trimmed))
	if err != nil {
		return nil, fmt.Errorf("片段解析失败: %w", errs.ErrValidation)
	}
	if forms := parsed.Root.Forms(); len(forms) != 1 {
		return nil, fmt.Errorf("文本必须是恰好一个 form: %w", errs.ErrValidation)
	}
	data := m.Files[c.File].Data
	data = sexp.Replace(data, p.Value.Node.Start, p.Value.Node.End, []byte(trimmed))
	change, err := m.change(c.File, data, "编辑映射值 "+p.Key.Value, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// fileAppendParts implements FileAppendParts.
func fileAppendParts(n *sexp.Node) (string, []string, bool) {
	if n == nil || n.Kind != sexp.List || n.Head() != "file-append" {
		return "", nil, false
	}
	forms := n.Forms()
	if len(forms) < 2 {
		return "", nil, false
	}
	base := forms[1].Text
	var subs []string
	for _, sub := range forms[2:] {
		if sub.Kind != sexp.String {
			return "", nil, false
		}
		v, ok := sub.Value()
		if !ok {
			return "", nil, false
		}
		subs = append(subs, v)
	}
	return base, subs, true
}

// serviceStringConfig resolves the collection (foreign redirection applied)
// and the string-list configuration of entry index: ServiceStrings or
// ServiceProfilePkgs.
func (m *Model) serviceStringConfig(collID string, index int) (*Collection, *ServiceConfig, error) {
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || (cfg.Kind != ServiceStrings && cfg.Kind != ServiceProfilePkgs) {
		return nil, nil, fmt.Errorf("服务条目 %d 的配置不是字符串清单: %w", index, errs.ErrUnsupportedShape)
	}
	return c, cfg, nil
}

// serviceConfigStringItem renders one new element of a string-list
// configuration: a Scheme string literal for ServiceStrings (or a
// ServiceProfilePkgs fragment whose existing entries are strings, such as
// inside specifications->packages), and the package reference as written
// for symbol-based ServiceProfilePkgs fragments.
func serviceConfigStringItem(cfg *ServiceConfig, value string) (string, error) {
	text := strings.TrimSpace(value)
	if text == "" {
		return "", fmt.Errorf("值为空: %w", errs.ErrValidation)
	}
	if cfg.Kind != ServiceProfilePkgs {
		return sexp.QuoteString(text), nil
	}
	if fragmentHoldsStrings(cfg) {
		if strings.ContainsAny(text, " \t\r\n\"()'") {
			return "", fmt.Errorf("%q 不是合法的包规格: %w", value, errs.ErrValidation)
		}
		return sexp.QuoteString(text), nil
	}
	if validSymbolToken(text) {
		return text, nil
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return "", fmt.Errorf("%q 不是合法的 Scheme 值: %w", value, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 || forms[0].Start != 0 || forms[0].End != len(text) {
		return "", fmt.Errorf("%q 不是一个 Scheme 值: %w", value, errs.ErrValidation)
	}
	node := forms[0]
	if node.Kind != sexp.List || node.Prefix != "" || node.Head() != "specification->package" {
		return "", fmt.Errorf("%q 不是包符号或 (specification->package \"…\"): %w", value, errs.ErrValidation)
	}
	if spec := node.Forms(); len(spec) != 2 || spec[1].Kind != sexp.String {
		return "", fmt.Errorf("%q 不是包符号或 (specification->package \"…\"): %w", value, errs.ErrValidation)
	}
	return text, nil
}

// fragmentHoldsStrings reports whether the last fragment of cfg stores string
// literals (for example the quoted spec list inside specifications->packages).
func fragmentHoldsStrings(cfg *ServiceConfig) bool {
	if cfg == nil || len(cfg.Fragments) == 0 {
		return false
	}
	last := cfg.Fragments[len(cfg.Fragments)-1]
	elems := dataNodes(last)
	if len(elems) == 0 {
		return false
	}
	for _, el := range elems {
		if el.Kind != sexp.String {
			return false
		}
	}
	return true
}

// addServiceConfigString appends one item to a ServiceStrings or a
// ServiceProfilePkgs configuration, into the last fragment in document
// order.
func (m *Model) addServiceConfigString(collID string, index int, value string) ([]Change, error) {
	c, cfg, err := m.serviceStringConfig(collID, index)
	if err != nil {
		return nil, err
	}
	item, err := serviceConfigStringItem(cfg, value)
	if err != nil {
		return nil, err
	}
	return m.appendServiceConfigElement(c, cfg, item, "添加项")
}

// removeServiceConfigString removes one item of a ServiceStrings or a
// ServiceProfilePkgs configuration from its containing fragment.
func (m *Model) removeServiceConfigString(collID string, index, item int) ([]Change, error) {
	c, cfg, err := m.serviceStringConfig(collID, index)
	if err != nil {
		return nil, err
	}
	if item < 0 || item >= len(cfg.Items) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", item, len(cfg.Items), errs.ErrNotFound)
	}
	if item >= len(cfg.Elems) {
		return nil, fmt.Errorf("第 %d 项没有元素节点: %w", item, errs.ErrNotFound)
	}
	return m.removeServiceConfigElement(c, cfg, cfg.Elems[item], "移除第 "+fmt.Sprint(item+1)+" 项")
}

// serviceEntrySource is the verbatim source of one service entry, the
// bytes the snippet editor shows and rewrites.
func (m *Model) serviceEntrySource(collID string, index int) (string, error) {
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return "", err
	}
	f := m.Files[c.File]
	if f == nil {
		return "", errs.ErrNotFound
	}
	entry := c.Services[index]
	if entry.Start < 0 || entry.Start >= entry.End || entry.End > len(f.Data) {
		return "", fmt.Errorf("第 %d 个服务条目没有源码区间: %w", index, errs.ErrNotFound)
	}
	return string(f.Data[entry.Start:entry.End]), nil
}

// replaceServiceEntrySnippet replaces only the bytes of one service entry.
// text must parse as exactly one form, so an unbalanced or multi-form
// snippet never reaches the file.
func (m *Model) replaceServiceEntrySnippet(collID string, index int, text string) ([]Change, error) {
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	trimmed := strings.TrimSpace(text)
	if trimmed == "" {
		return nil, fmt.Errorf("片段为空: %w", errs.ErrValidation)
	}
	parsed, err := sexp.Parse([]byte(trimmed))
	if err != nil {
		return nil, fmt.Errorf("片段解析失败: %w", errs.ErrValidation)
	}
	if forms := parsed.Root.Forms(); len(forms) != 1 || forms[0].Start != 0 || forms[0].End != len(trimmed) {
		return nil, fmt.Errorf("片段必须是恰好一个 form: %w", errs.ErrValidation)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, errs.ErrNotFound
	}
	entry := c.Services[index]
	if entry.Start < 0 || entry.Start >= entry.End || entry.End > len(f.Data) {
		return nil, fmt.Errorf("第 %d 个服务条目没有源码区间: %w", index, errs.ErrNotFound)
	}
	data := sexp.Replace(f.Data, entry.Start, entry.End, []byte(trimmed))
	change, err := m.change(c.File, data, "替换服务条目 "+ServiceInstanceName(entry), c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
