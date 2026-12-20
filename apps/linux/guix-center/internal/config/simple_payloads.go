// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// simpleServicePayloadOf parses common non-record service payloads such as
// guix-extension, shepherd-timer, hosts-service-type, profile-service-type,
// udev-rules-service and extra-special-file. It returns nil for every shape
// it does not fully understand, so the page falls back to the source snippet
// instead of guessing.
func simpleServicePayloadOf(src *sexp.Source, entry *sexp.Node) *ServiceConfig {
	if src == nil || entry == nil || entry.Kind != sexp.List {
		return nil
	}
	switch entry.Head() {
	case "extra-special-file":
		return payloadSpecialFile(src, entry)
	case "udev-rules-service":
		return payloadUdevRules(src, entry)
	case "service":
		forms := entry.Forms()
		if len(forms) == 3 && forms[1].Kind == sexp.Symbol && forms[1].Text == "guix-service-type" {
			return payloadGuixExtension(src, forms[2])
		}
	case "simple-service":
		forms := entry.Forms()
		if len(forms) < 4 || forms[2].Kind != sexp.Symbol {
			return nil
		}
		switch forms[2].Text {
		case "guix-service-type":
			if cfg := payloadGuixExtension(src, forms[3]); cfg != nil {
				return cfg
			}
		case "hosts-service-type":
			if cfg := payloadHosts(src, forms[3]); cfg != nil {
				return cfg
			}
		case "profile-service-type", "home-profile-service-type", "udev-service-type":
			if cfg := payloadProfilePackages(src, forms[3]); cfg != nil {
				return cfg
			}
		}
		return payloadShepherdTimers(src, forms[3])
	}
	return nil
}

// payloadNodeText is the verbatim source text of a node.
func payloadNodeText(src *sexp.Source, n *sexp.Node) string {
	if n == nil {
		return ""
	}
	if src != nil && n.Start >= 0 && n.Start < n.End && n.End <= len(src.Data) {
		return string(src.Data[n.Start:n.End])
	}
	return n.Text
}

// payloadDataList reads a literal data list: a quoted list or a (list …)
// constructor. A computed value is nil.
func payloadDataList(n *sexp.Node) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind == sexp.Quote && len(n.Children) == 1 {
		return unwrapList(n)
	}
	if n.Kind == sexp.List && n.Head() == "list" {
		return n
	}
	return nil
}

// payloadSpecialFile reads (extra-special-file PATH TARGET).
func payloadSpecialFile(src *sexp.Source, entry *sexp.Node) *ServiceConfig {
	forms := entry.Forms()
	if len(forms) != 3 || forms[1].Kind != sexp.String {
		return nil
	}
	path, ok := forms[1].Value()
	if !ok {
		return nil
	}
	target := payloadNodeText(src, forms[2])
	if target == "" {
		return nil
	}
	return &ServiceConfig{
		Kind: ServiceSpecialFile,
		SpecialFile: &SpecialFileConfig{
			Path:       path,
			PathNode:   forms[1],
			Target:     target,
			TargetNode: forms[2],
		},
	}
}

// payloadUdevRules reads (udev-rules-service NAME RULES [#:groups '("…")]).
func payloadUdevRules(src *sexp.Source, entry *sexp.Node) *ServiceConfig {
	forms := entry.Forms()
	if len(forms) < 3 {
		return nil
	}
	name := unquoteSymbol(forms[1])
	if name == "" || forms[2] == nil {
		return nil
	}
	rule := &UdevRuleConfig{
		Name:     name,
		RuleExpr: payloadNodeText(src, forms[2]),
		RuleNode: forms[2],
	}
	for i := 3; i < len(forms); i += 2 {
		key := forms[i]
		if key.Kind != sexp.Symbol || !strings.HasPrefix(key.Text, "#:") || i+1 >= len(forms) {
			return nil
		}
		if key.Text != "#:groups" {
			continue
		}
		list := payloadDataList(forms[i+1])
		if list == nil {
			return nil
		}
		for _, item := range dataNodes(list) {
			if item.Kind != sexp.String {
				return nil
			}
			value, ok := item.Value()
			if !ok {
				return nil
			}
			rule.Groups = append(rule.Groups, value)
		}
	}
	return &ServiceConfig{Kind: ServiceUdevRules, UdevRule: rule}
}

// payloadGuixExtension reads a (guix-extension …) record: its
// substitute-urls and authorized-keys lists stay editable when they are
// literal, and its channels value is kept as a node.
func payloadGuixExtension(src *sexp.Source, node *sexp.Node) *ServiceConfig {
	ext := unwrapList(node)
	if ext == nil || ext.Head() != "guix-extension" {
		return nil
	}
	cfg := &GuixExtensionConfig{Node: ext}
	seen := make(map[string]bool)
	for _, form := range ext.Forms()[1:] {
		if form == nil || form.Kind != sexp.List {
			return nil
		}
		field := form.Forms()
		if len(field) != 2 || field[0].Kind != sexp.Symbol {
			return nil
		}
		name := strings.TrimPrefix(field[0].Text, "#:")
		if seen[name] {
			return nil
		}
		seen[name] = true
		value := field[1]
		switch name {
		case "substitute-urls":
			cfg.SubstituteURLs, cfg.URLList = payloadStringItems(value)
		case "authorized-keys":
			cfg.AuthorizedKeys, cfg.KeyList = payloadKeyItems(src, value)
		case "channels":
			cfg.Channels = value
		}
	}
	if cfg.URLList == nil && cfg.KeyList == nil && cfg.Channels == nil {
		return nil
	}
	return &ServiceConfig{Kind: ServiceGuixExt, GuixExt: cfg}
}

// payloadStringItems reads a literal list of strings as items and returns
// the list node that edits them; a computed value returns nil for both.
func payloadStringItems(value *sexp.Node) ([]sexp.Item, *sexp.Node) {
	list := payloadDataList(value)
	if list == nil {
		return nil, nil
	}
	var items []sexp.Item
	for _, n := range dataNodes(list) {
		if n.Kind != sexp.String {
			return nil, nil
		}
		text, ok := n.Value()
		if !ok {
			return nil, nil
		}
		items = append(items, sexp.Item{Value: text, Node: n})
	}
	return items, list
}

// payloadKeyItems reads a literal list of authorized keys. A key is any
// form: a string keeps its decoded text, everything else its source text.
func payloadKeyItems(src *sexp.Source, value *sexp.Node) ([]sexp.Item, *sexp.Node) {
	list := payloadDataList(value)
	if list == nil {
		return nil, nil
	}
	var items []sexp.Item
	for _, n := range dataNodes(list) {
		text := payloadNodeText(src, n)
		if n.Kind == sexp.String {
			if v, ok := n.Value(); ok {
				text = v
			}
		}
		items = append(items, sexp.Item{Value: text, Node: n})
	}
	return items, list
}

// payloadShepherdTimers reads (list (shepherd-timer …) …). Every element
// must be a shepherd-timer: a shepherd-service record is left to
// shepherdFields.
func payloadShepherdTimers(src *sexp.Source, value *sexp.Node) *ServiceConfig {
	list := unwrapList(value)
	if list == nil {
		return nil
	}
	elems := dataNodes(list)
	if len(elems) == 0 {
		return nil
	}
	timers := make([]ShepherdTimerEntry, 0, len(elems))
	for _, elem := range elems {
		timer, ok := payloadTimerEntry(src, elem)
		if !ok {
			return nil
		}
		timers = append(timers, timer)
	}
	return &ServiceConfig{Kind: ServiceShepherdTimer, Timers: timers, Elems: elems}
}

// payloadTimerEntry reads one (shepherd-timer PROVISION SCHEDULE COMMAND
// [#:documentation DOC] …).
func payloadTimerEntry(src *sexp.Source, n *sexp.Node) (ShepherdTimerEntry, bool) {
	if n == nil || n.Kind != sexp.List || n.Head() != "shepherd-timer" {
		return ShepherdTimerEntry{}, false
	}
	forms := n.Forms()
	if len(forms) < 4 || (len(forms)-4)%2 != 0 {
		return ShepherdTimerEntry{}, false
	}
	name := payloadProvisionName(forms[1])
	if name == "" {
		return ShepherdTimerEntry{}, false
	}
	timer := ShepherdTimerEntry{
		Name:     name,
		Schedule: payloadNodeText(src, forms[2]),
		Command:  payloadNodeText(src, forms[3]),
		Node:     n,
	}
	for i := 4; i < len(forms); i += 2 {
		key := forms[i]
		if key.Kind != sexp.Symbol || !strings.HasPrefix(key.Text, "#:") {
			return ShepherdTimerEntry{}, false
		}
		if key.Text != "#:documentation" {
			continue
		}
		doc, ok := forms[i+1].Value()
		if !ok {
			return ShepherdTimerEntry{}, false
		}
		timer.Doc = doc
	}
	return timer, true
}

// payloadProvisionName joins the provision symbols of a shepherd-timer:
// '(a b) and (list 'a 'b) give "a b".
func payloadProvisionName(n *sexp.Node) string {
	list := unwrapList(n)
	if list == nil {
		return ""
	}
	var names []string
	for _, item := range dataNodes(list) {
		name := item
		if name.Kind == sexp.Quote && len(name.Children) == 1 {
			name = name.Children[0]
		}
		if name.Kind != sexp.Symbol || name.Text == "" {
			return ""
		}
		names = append(names, name.Text)
	}
	return strings.Join(names, " ")
}

// payloadFragments splits a value into its data-list fragments: one literal
// list, or every argument of (append …). Elements are in document order.
func payloadFragments(value *sexp.Node) (fragments, elems []*sexp.Node) {
	if value == nil {
		return nil, nil
	}
	if value.Kind == sexp.List && value.Head() == "append" {
		args := dataNodes(value)
		if len(args) == 0 {
			return nil, nil
		}
		for _, arg := range args {
			list := payloadDataList(arg)
			if list == nil {
				return nil, nil
			}
			fragments = append(fragments, list)
			elems = append(elems, dataNodes(list)...)
		}
		return fragments, elems
	}
	list := payloadDataList(value)
	if list == nil {
		return nil, nil
	}
	return []*sexp.Node{list}, dataNodes(list)
}

// payloadHosts reads (host IP CANONICAL [ALIASES]) entries.
func payloadHosts(src *sexp.Source, value *sexp.Node) *ServiceConfig {
	fragments, elems := payloadFragments(value)
	if len(fragments) == 0 || len(elems) == 0 {
		return nil
	}
	hosts := make([]HostEntry, 0, len(elems))
	for _, elem := range elems {
		host, ok := payloadHostEntry(elem)
		if !ok {
			return nil
		}
		hosts = append(hosts, host)
	}
	return &ServiceConfig{Kind: ServiceHosts, Hosts: hosts, Fragments: fragments, Elems: elems}
}

// payloadHostEntry reads one (host IP CANONICAL [ALIASES]) form.
func payloadHostEntry(n *sexp.Node) (HostEntry, bool) {
	if n == nil || n.Kind != sexp.List || n.Head() != "host" {
		return HostEntry{}, false
	}
	forms := n.Forms()
	if len(forms) < 3 || len(forms) > 4 {
		return HostEntry{}, false
	}
	if forms[1].Kind != sexp.String || forms[2].Kind != sexp.String {
		return HostEntry{}, false
	}
	ip, ok := forms[1].Value()
	if !ok {
		return HostEntry{}, false
	}
	canonical, ok := forms[2].Value()
	if !ok {
		return HostEntry{}, false
	}
	entry := HostEntry{IP: ip, Canonical: canonical, Node: n}
	if len(forms) == 4 {
		list := payloadDataList(forms[3])
		if list == nil {
			return HostEntry{}, false
		}
		for _, item := range dataNodes(list) {
			if item.Kind != sexp.String {
				return HostEntry{}, false
			}
			alias, ok := item.Value()
			if !ok {
				return HostEntry{}, false
			}
			entry.Aliases = append(entry.Aliases, alias)
		}
	}
	return entry, true
}

// payloadProfilePackages reads a package list of profile-service-type,
// home-profile-service-type or udev-service-type: (list …), '(…),
// (specifications->packages '(…)) or an (append …) of them.
func payloadProfilePackages(src *sexp.Source, value *sexp.Node) *ServiceConfig {
	var cfg ServiceConfig
	cfg.Kind = ServiceProfilePkgs
	add := func(list *sexp.Node) bool {
		for _, elem := range dataNodes(list) {
			item, ok := payloadPackageItem(elem)
			if !ok {
				return false
			}
			cfg.Items = append(cfg.Items, item)
			cfg.Elems = append(cfg.Elems, elem)
		}
		cfg.Fragments = append(cfg.Fragments, list)
		return true
	}
	var visit func(n *sexp.Node) bool
	visit = func(n *sexp.Node) bool {
		if n == nil {
			return false
		}
		if n.Kind == sexp.List && n.Head() == "append" {
			args := dataNodes(n)
			if len(args) == 0 {
				return false
			}
			for _, arg := range args {
				if !visit(arg) {
					return false
				}
			}
			return true
		}
		if n.Kind == sexp.List && (n.Head() == "specifications->packages" || n.Head() == "specifications->manifest") {
			list := specificationsDataList(n)
			if list == nil {
				return false
			}
			return add(list)
		}
		list := payloadDataList(n)
		if list == nil {
			return false
		}
		return add(list)
	}
	if !visit(value) || len(cfg.Items) == 0 {
		return nil
	}
	return &cfg
}

// payloadPackageItem reads one package element: a symbol, a string or a
// (specification->package "…") lookup.
func payloadPackageItem(n *sexp.Node) (sexp.Item, bool) {
	if n == nil {
		return sexp.Item{}, false
	}
	switch n.Kind {
	case sexp.Symbol:
		return sexp.Item{Value: n.Text, Node: n}, true
	case sexp.String:
		text, ok := n.Value()
		if !ok {
			return sexp.Item{}, false
		}
		return sexp.Item{Value: text, Node: n}, true
	case sexp.List:
		if n.Head() != "specification->package" {
			return sexp.Item{}, false
		}
		forms := n.Forms()
		if len(forms) != 2 || forms[1].Kind != sexp.String {
			return sexp.Item{}, false
		}
		text, ok := forms[1].Value()
		if !ok {
			return sexp.Item{}, false
		}
		return sexp.Item{Value: text, Node: forms[1]}, true
	}
	return sexp.Item{}, false
}

// payloadFragmentOf is the fragment holding target as a direct element.
func payloadFragmentOf(fragments []*sexp.Node, target *sexp.Node) *sexp.Node {
	for _, fragment := range fragments {
		for _, item := range dataNodes(fragment) {
			if item == target {
				return fragment
			}
		}
	}
	return nil
}

// payloadText validates a value that lands inside a Scheme string literal.
func payloadText(name, value string) error {
	if strings.TrimSpace(value) == "" {
		return fmt.Errorf("%s 为空: %w", name, errs.ErrValidation)
	}
	if strings.ContainsAny(value, "\r\n") {
		return fmt.Errorf("%s 含换行: %w", name, errs.ErrValidation)
	}
	return nil
}

func (m *Model) addServiceHost(collID string, index int, ip, canonical string, aliases []string) ([]Change, error) {
	if err := payloadText("主机地址", ip); err != nil {
		return nil, err
	}
	if err := payloadText("主机名", canonical); err != nil {
		return nil, err
	}
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceHosts {
		return nil, fmt.Errorf("服务条目 %d 的配置不是 hosts 表: %w", index, errs.ErrUnsupportedShape)
	}
	if len(cfg.Fragments) == 0 {
		return nil, fmt.Errorf("hosts 表没有可插入的分片: %w", errs.ErrUnsupportedShape)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	item := "(host " + strconv.Quote(ip) + " " + strconv.Quote(canonical)
	if len(aliases) > 0 {
		quoted := make([]string, len(aliases))
		for i, alias := range aliases {
			quoted[i] = strconv.Quote(alias)
		}
		item += " '(" + strings.Join(quoted, " ") + ")"
	}
	item += ")"
	fragment := cfg.Fragments[len(cfg.Fragments)-1]
	updated, err := appendElement(f.Data, fragment, item)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "添加主机 "+canonical, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) removeServiceHost(collID string, index, hostIndex int) ([]Change, error) {
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceHosts {
		return nil, fmt.Errorf("服务条目 %d 的配置不是 hosts 表: %w", index, errs.ErrUnsupportedShape)
	}
	if hostIndex < 0 || hostIndex >= len(cfg.Hosts) {
		return nil, fmt.Errorf("第 %d 个主机不存在（共 %d 个）: %w", hostIndex, len(cfg.Hosts), errs.ErrNotFound)
	}
	host := cfg.Hosts[hostIndex]
	fragment := payloadFragmentOf(cfg.Fragments, host.Node)
	if fragment == nil {
		return nil, fmt.Errorf("主机 %s 不属于任何可编辑分片: %w", host.Canonical, errs.ErrUnsupportedShape)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	updated, err := removeNode(f.Data, fragment, host.Node)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "移除主机 "+host.Canonical, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) addGuixSubstituteURL(collID string, index int, url string) ([]Change, error) {
	if strings.TrimSpace(url) == "" {
		return nil, fmt.Errorf("镜像地址为空: %w", errs.ErrValidation)
	}
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceGuixExt || cfg.GuixExt == nil {
		return nil, fmt.Errorf("服务条目 %d 的配置不是 guix-extension: %w", index, errs.ErrUnsupportedShape)
	}
	if cfg.GuixExt.URLList == nil {
		return nil, fmt.Errorf("substitute-urls 是计算形式，不能追加: %w", errs.ErrUnsupportedShape)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	updated, err := appendElement(f.Data, cfg.GuixExt.URLList, strconv.Quote(url))
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "添加镜像源 "+url, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) removeGuixSubstituteURL(collID string, index, urlIndex int) ([]Change, error) {
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceGuixExt || cfg.GuixExt == nil {
		return nil, fmt.Errorf("服务条目 %d 的配置不是 guix-extension: %w", index, errs.ErrUnsupportedShape)
	}
	if cfg.GuixExt.URLList == nil {
		return nil, fmt.Errorf("substitute-urls 是计算形式，不能移除: %w", errs.ErrUnsupportedShape)
	}
	if urlIndex < 0 || urlIndex >= len(cfg.GuixExt.SubstituteURLs) {
		return nil, fmt.Errorf("第 %d 个镜像源不存在（共 %d 个）: %w", urlIndex, len(cfg.GuixExt.SubstituteURLs), errs.ErrNotFound)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	url := cfg.GuixExt.SubstituteURLs[urlIndex]
	updated, err := removeNode(f.Data, cfg.GuixExt.URLList, url.Node)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "移除镜像源 "+url.Value, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) setSpecialFilePath(collID string, index int, path string) ([]Change, error) {
	if strings.TrimSpace(path) == "" {
		return nil, fmt.Errorf("目标路径为空: %w", errs.ErrValidation)
	}
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceSpecialFile || cfg.SpecialFile == nil || cfg.SpecialFile.PathNode == nil {
		return nil, fmt.Errorf("服务条目 %d 的配置不是 extra-special-file: %w", index, errs.ErrUnsupportedShape)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	updated := sexp.Replace(f.Data, cfg.SpecialFile.PathNode.Start, cfg.SpecialFile.PathNode.End, []byte(strconv.Quote(path)))
	change, err := m.change(c.File, updated, "设置特殊文件路径 "+path, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
