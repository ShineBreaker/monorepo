// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"fmt"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func inferCollections(m *Model, envs []*environment) {
	for _, rel := range m.LoadOrder {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		var fileCols []*Collection
		for _, form := range f.Src.Root.Forms() {
			name, value := form.VariableDefinition()
			if value == nil {
				continue
			}
			doc := docAbove(f.Src, form)
			c, ok := m.collectionFromValue(rel, name.Text, value, doc)
			if !ok {
				continue
			}
			fileCols = append(fileCols, c)
		}
		// 一个文件只载一个集合时，define 上没有 ";;;" 注释就用文件头的：
		// 模块文件的惯用写法是把集合的标题写在 define-module 之前。判定用
		// Doc 是否为空而不是 Title 是否等于 Define：titleFor 的兜底输出会
		// 随派生规则变化，Doc 为空才是「没有自己的文档」的可靠信号。
		if len(fileCols) == 1 && fileCols[0].Doc == "" {
			if head := fileLeadingDoc(f.Src); head != "" {
				fileCols[0].Title = strings.SplitN(head, "\n", 2)[0]
				fileCols[0].Doc = head
			}
		}
		for _, c := range fileCols {
			m.Collections = append(m.Collections, *c)
		}
	}
	for _, env := range envs {
		for _, head := range []string{"packages", "services", "users"} {
			field := environmentField(env, head)
			if field == nil {
				continue
			}
			value := fieldValue(field)
			c, ok := m.collectionFromField(env.file, env.define, head, value)
			if !ok {
				continue
			}
			c.Layer = env.layer
			m.Collections = append(m.Collections, *c)
		}
	}
}

func (m *Model) collectionFromField(rel, define, head string, value *sexp.Node) (*Collection, bool) {
	switch head {
	case "packages":
		if list := unwrapList(value); list != nil && list.Head() == "append" {
			c, ok := m.collectionFromAppend(rel, "", list, Packages, "")
			if !ok {
				return nil, false
			}
			c.ID = fieldCollectionID(rel, define, head)
			return c, true
		}
		if list := unwrapList(value); list != nil && len(dataNodes(list)) == 0 && (list.Head() == "list" || list.Head() == "") {
			c, ok := m.packageCollection(rel, "", list, dataNodes(list), "")
			if !ok {
				return nil, false
			}
			c.ID = fieldCollectionID(rel, define, head)
			return c, true
		}
		c, ok := m.collectionFromValue(rel, "", value, "")
		if ok && c.Kind == Strings {
			c.Kind = Packages
		}
		if ok && c.Kind != Packages {
			return nil, false
		}
		if ok {
			c.ID = fieldCollectionID(rel, define, head)
		}
		return c, ok
	case "services":
		if list := unwrapList(value); list != nil && list.Head() == "append" {
			c, ok := m.collectionFromAppend(rel, "", list, Services, "")
			if !ok {
				return nil, false
			}
			c.ID = fieldCollectionID(rel, define, head)
			return c, true
		}
		if list := unwrapList(value); list != nil && len(dataNodes(list)) == 0 && (list.Head() == "list" || list.Head() == "") {
			c := servicesCollection(rel, "", list, nil, "")
			c.ID = fieldCollectionID(rel, define, head)
			return c, true
		}
		c, ok := m.collectionFromValue(rel, "", value, "")
		if !ok && value.IsList("list") {
			scan := m.scanValue(rel, "", value, 0, nil)
			if scan != nil && !scan.conflicts(Services) && scan.hasKind(scanUnknown) {
				c, ok = scannedServices(rel, "", value, scan, ""), true
			}
		}
		if ok && c.Kind != Services {
			return nil, false
		}
		if ok {
			c.ID = fieldCollectionID(rel, define, head)
		}
		return c, ok
	case "users":
		list := unwrapList(value)
		if list == nil {
			return nil, false
		}
		items := dataNodes(list)
		var accounts []*sexp.Node
		for _, item := range items {
			if isUserAccountForm(item) {
				accounts = append(accounts, item)
				continue
			}
			if item.Kind == sexp.Symbol {
				continue
			}
			return nil, false
		}
		if len(accounts) == 0 {
			return nil, false
		}
		id := fieldCollectionID(rel, define, head)
		c := &Collection{
			ID:     id,
			Kind:   Users,
			File:   rel,
			Define: "",
			Node:   list,
			Title:  "users",
		}
		for _, item := range accounts {
			c.Items = append(c.Items, sexp.Item{Value: userAccountName(item), Node: item})
		}
		c.Groups = groupsForItems(list, accounts)
		return c, true
	}
	return nil, false
}

func fieldCollectionID(rel, define, head string) string {
	if define == "" {
		return rel + "#" + head
	}
	return rel + "#" + define + "/" + head
}

func (m *Model) collectionFromValue(rel, define string, value *sexp.Node, doc string) (*Collection, bool) {
	list := unwrapList(value)
	if list == nil {
		return nil, false
	}
	// A services define often wraps its (list …) in a let/let* that binds
	// helper values (scripts, a simple-service). Treat the body as the
	// collection and resolve body symbols against those bindings.
	if head := list.Head(); head == "let" || head == "let*" {
		return m.collectionFromLet(rel, define, list, doc)
	}
	items := dataNodes(list)
	head := list.Head()
	if head == "map" && define != "" {
		if c, ok := replicaCollection(rel, define, list, doc); ok {
			return c, true
		}
	}
	if len(items) == 0 && (head == "list" || head == "") {
		lower := strings.ToLower(define)
		switch {
		case define == "":
			return nil, false
		case strings.HasSuffix(lower, "-services"):
			return servicesCollection(rel, define, list, nil, doc), true
		case strings.HasSuffix(lower, "-packages"):
			return m.packageCollection(rel, define, list, dataNodes(list), doc)
		default:
			c := &Collection{
				ID:     defineID(rel, define),
				Kind:   Strings,
				File:   rel,
				Define: define,
				Node:   list,
				Title:  titleFor(doc, define),
				Doc:    doc,
			}
			return c, true
		}
	}
	if head == "modify-services" && define != "" {
		return modifyServicesCollection(rel, define, list, doc)
	}
	if head == "append" {
		return m.collectionFromAppend(rel, define, list, "", doc)
	}
	if head == "specifications->packages" || head == "specifications->manifest" {
		forms := list.Forms()
		if len(forms) < 2 {
			return nil, false
		}
		inner := unwrapList(forms[1])
		if inner == nil {
			return nil, false
		}
		return m.packageCollection(rel, define, inner, dataNodes(inner), doc)
	}
	if head == "cons*" && allKind(items, isUserAccountForm) {
		return usersCollection(rel, define, list, items, doc), true
	}
	if head == "cons*" {
		var accounts []*sexp.Node
		for _, item := range items {
			if isUserAccountForm(item) {
				accounts = append(accounts, item)
				continue
			}
			if item.Kind == sexp.Symbol {
				continue
			}
			accounts = nil
			break
		}
		if len(accounts) > 0 {
			return usersCollection(rel, define, list, accounts, doc), true
		}
	}
	if head == "user-account" {
		return nil, false
	}
	switch {
	case value.Kind == sexp.List && head == "list" && allKind(items, func(n *sexp.Node) bool { return singleSpecification(n) != nil }):
		return m.packageCollection(rel, define, list, items, doc)
	case allStrings(items):
		c := stringsCollection(rel, define, list, items, doc)
		return c, true
	case allPairs(items):
		return m.alistCollection(rel, define, list, doc)
	case allKind(items, isFileSystemForm):
		return m.fileSystemsCollection(rel, define, list, doc), true
	case m.allFileSystemSymbols(rel, items):
		return m.fileSystemsCollection(rel, define, list, doc), true
	case allSymbols(items):
		// A list of package variables is a package collection only under a
		// -packages define; else it is plain data, such as the firmware
		// symbols of (firmware %system-firmware). A list whose symbols all
		// name collection defines of its own kind is wiring instead: the
		// entries live in those defines.
		if anchorReadsPackages(define) {
			c, ok := m.packageSymbolCollection(rel, define, list, doc)
			if ok && value.Kind != sexp.Quote {
				c.IsAssembly = m.listAssembly(rel, define, list, c.Kind)
			}
			return c, ok
		}
		c := stringsCollection(rel, define, list, items, doc)
		if value.Kind != sexp.Quote {
			c.IsAssembly = m.listAssembly(rel, define, list, c.Kind)
		}
		return c, true
	case allKind(items, isServiceForm):
		return servicesCollection(rel, define, list, items, doc), true
	case allKind(items, isUserAccountForm):
		return usersCollection(rel, define, list, items, doc), true
	}
	return nil, false
}

func (m *Model) packageCollection(rel, define string, list *sexp.Node, items []*sexp.Node, doc string) (*Collection, bool) {
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   Packages,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
	}
	var refs []bool
	for _, item := range items {
		switch item.Kind {
		case sexp.List:
			arg := singleSpecification(item)
			v, ok := arg.Value()
			if !ok {
				return nil, false
			}
			c.Items = append(c.Items, sexp.Item{Value: v, Node: item})
			refs = append(refs, false)
		case sexp.String:
			v, ok := item.Value()
			// The specification list is the anchor, so its entries are
			// packages as written; a string with whitespace is not one.
			if !ok || strings.ContainsAny(v, " \t\r\n") {
				return nil, false
			}
			c.Items = append(c.Items, sexp.Item{Value: v, Node: item})
			refs = append(refs, false)
		case sexp.Symbol:
			c.Items = append(c.Items, sexp.Item{Value: item.Text, Node: item})
			refs = append(refs, m.packageVarRef(rel, item))
		default:
			return nil, false
		}
	}
	if slices.Contains(refs, true) {
		c.VarRefs = refs
	}
	c.Groups = groupsFor(list)
	return c, true
}

// listAssembly reports that every element of a plain (list …) value is a
// symbol that names another collection define of the same kind. It is the
// list-shaped form of assembly: (list %system-firmware) references the
// firmware collection, while (list bluez-firmware …) holds values and
// stays a collection of its own. A quoted list is data and never counts.
func (m *Model) listAssembly(rel, define string, list *sexp.Node, kind Kind) bool {
	if kind != Packages && kind != Services && kind != Strings {
		return false
	}
	want := scanKindOfKind(kind)
	if want == scanUnknown {
		return false
	}
	items := dataNodes(list)
	if len(items) == 0 {
		return false
	}
	for _, item := range items {
		if item.Kind != sexp.Symbol {
			return false
		}
		sub, ok := m.scanSymbol(rel, define, item, 0, nil)
		if !ok || sub.singleKind() != want {
			return false
		}
	}
	return true
}

// packageVarRef reports whether a symbol item of a packages collection is a
// package variable rather than a specification string: a symbol that is not
// shaped like a specification (a %-prefixed variable), or one the
// repository itself defines, as the replacement packages of a converged
// repository are. A specification-shaped symbol no define names is a
// channel package, and the channel index is not needed to tell them apart.
func (m *Model) packageVarRef(rel string, item *sexp.Node) bool {
	if item == nil || item.Kind != sexp.Symbol {
		return false
	}
	name := item.Text
	if strings.HasPrefix(name, "%") || !packageSpecText(name) {
		return true
	}
	_, ok := m.resolveSite(rel, name)
	return ok
}

// stringsCollection is a list of plain data the model reads one entry per
// line: the strings of (list "a" …) and the symbols of (list a b), which
// the interface shows by name.
func stringsCollection(rel, define string, list *sexp.Node, items []*sexp.Node, doc string) *Collection {
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   Strings,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
	}
	for _, item := range items {
		if item == nil {
			continue
		}
		value := item.Text
		if v, ok := item.Value(); ok {
			value = v
		}
		switch item.Kind {
		case sexp.String, sexp.Symbol:
			c.Items = append(c.Items, sexp.Item{Value: value, Node: item})
		}
	}
	c.Groups = groupsFor(list)
	return c
}

func (m *Model) packageSymbolCollection(rel, define string, list *sexp.Node, doc string) (*Collection, bool) {
	return m.packageCollection(rel, define, list, dataNodes(list), doc)
}

// collectionFromAppend reads an (append …) value into a collection. Each
// (list …) argument gives its elements, each simple-service argument is a
// service entry, a specifications->packages argument gives its specs, and
// a symbol argument is resolved across the repository and read by the
// same rules, up to symbolDepthLimit deep. An unresolved symbol, a
// (map …) or a (let …) argument stays a read-only part. kind names the
// collection a caller already knows, "" to infer it from the elements or,
// when they are none, from the define name. Elements that are plain data
// instead of services or packages make a strings collection. A value the
// model cannot read at all is not a collection.
func (m *Model) collectionFromAppend(rel, define string, list *sexp.Node, kind Kind, doc string) (*Collection, bool) {
	scan := m.scanAppendValue(rel, appendAnchor(define, kind), list, 0, make(map[string]bool))
	if scan == nil || !scan.readable {
		return nil, false
	}
	if kind == "" {
		kind = scan.collectionKind(define)
	}
	if kind == "" || scan.conflicts(kind) {
		return nil, false
	}
	var col *Collection
	switch kind {
	case Services:
		col = scannedServices(rel, define, list, scan, doc)
	case Packages:
		c, ok := m.packageCollection(rel, define, list, scan.elements(Packages), doc)
		if !ok {
			return nil, false
		}
		col = c
	case FileSystems:
		col = m.fileSystemsCollection(rel, define, list, doc)
	case Strings:
		col = stringsCollection(rel, define, list, scan.elements(Strings), doc)
	default:
		return nil, false
	}
	col.Groups = nil
	col.foreign = scan.foreign
	col.linked = scan.linked
	col.IsAssembly = scan.isAssembly(col.Kind)
	if len(scan.machineSlices) > 0 {
		col.MachineSlices = make([]MachineSlice, len(scan.machineSlices))
		for i, ref := range scan.machineSlices {
			col.MachineSlices[i] = MachineSlice{Key: ref.key, Required: ref.required}
		}
	}
	return col, true
}

// scannedServices retains source expressions outside the editable index.
func scannedServices(rel, define string, list *sexp.Node, scan *appendScan, doc string) *Collection {
	c := servicesCollection(rel, define, list, scan.elements(Services), doc)
	c.ServiceFiles = c.ServiceFiles[:0]
	for i, k := range scan.kinds {
		switch k {
		case scanService:
			c.ServiceFiles = append(c.ServiceFiles, scan.origins[i])
		case scanUnknown:
			c.Expressions = append(c.Expressions, SourceExpression{File: scan.origins[i], Node: scan.items[i]})
		}
	}
	c.Groups = groupsForItems(list, c.Services)
	return c
}

// collectionFromLet reads a (let/let* bindings body) whose body is a list
// of service entries. Body symbols resolve to service forms bound in the
// same let, so a helper simple-service and the daemon records around it
// become one collection instead of disappearing. Other body elements retain their source location for display.
func (m *Model) collectionFromLet(rel, define string, list *sexp.Node, doc string) (*Collection, bool) {
	forms := list.Forms()
	if len(forms) < 3 {
		return nil, false
	}
	bindings := make(map[string]*sexp.Node)
	if forms[1].Kind == sexp.List {
		for _, binding := range forms[1].Forms() {
			parts := binding.Forms()
			if len(parts) == 2 && parts[0].Kind == sexp.Symbol {
				bindings[parts[0].Text] = parts[1]
			}
		}
	}
	body := unwrapList(forms[len(forms)-1])
	if body == nil {
		return nil, false
	}
	var services []*sexp.Node
	var expressions []SourceExpression
	seen := make(map[*sexp.Node]bool)
	for _, item := range dataNodes(body) {
		entry := item
		if item.Kind == sexp.Symbol && bindings[item.Text] != nil {
			entry = bindings[item.Text]
		}
		if !isServiceForm(entry) {
			expressions = append(expressions, SourceExpression{File: rel, Node: item})
		} else if !seen[entry] {
			seen[entry] = true
			services = append(services, entry)
		}
	}
	if len(services) == 0 {
		return nil, false
	}
	col := servicesCollection(rel, define, body, services, doc)
	col.Expressions = expressions
	col.Groups = groupsForItems(body, services)
	return col, true
}

// appendAnchor is the name that decides whether a bare string reads as a
// package. A collection a field holds has no define name: the environment
// (packages …) entry is the specification anchor itself, so it takes the
// field head.
func appendAnchor(define string, kind Kind) string {
	if define != "" || kind != Packages {
		return define
	}
	return "packages"
}

// collectionKindFromName reads the kind out of the conventional define
// suffixes, for an (append …) whose literal lists are still empty.
func collectionKindFromName(define string) Kind {
	lower := strings.ToLower(define)
	switch {
	case define == "":
		return ""
	case strings.HasSuffix(lower, "-services"):
		return Services
	case strings.HasSuffix(lower, "-packages"):
		return Packages
	}
	return ""
}

func servicesCollection(rel, define string, list *sexp.Node, items []*sexp.Node, doc string) *Collection {
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   Services,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
	}
	c.Services = append(c.Services, items...)
	c.ServiceFiles = make([]string, len(items))
	for i := range c.ServiceFiles {
		c.ServiceFiles[i] = rel
	}
	c.Groups = groupsFor(list)
	return c
}

// fileSystemsCollection is the mount table a define holds. It keeps no
// Items because its editable objects are the fields of the file-system
// records; FileSystems lists one entry per record, including records
// statically expanded from a literal (map …).
func (m *Model) fileSystemsCollection(rel, define string, list *sexp.Node, doc string) *Collection {
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   FileSystems,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
	}
	index := 0
	m.collectFileSystems(rel, define, list, make(map[string]bool), &c.FileSystems, &index)
	c.Groups = groupsFor(list)
	return c
}

// allFileSystemSymbols reports whether every element is a symbol that
// resolves to a (file-system …) record of the repository.
func (m *Model) allFileSystemSymbols(rel string, items []*sexp.Node) bool {
	if len(items) == 0 || m == nil {
		return false
	}
	for _, item := range items {
		if item.Kind != sexp.Symbol || !isFileSystemForm(m.resolve(rel, item.Text)) {
			return false
		}
	}
	return true
}

func usersCollection(rel, define string, list *sexp.Node, items []*sexp.Node, doc string) *Collection {
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   Users,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
	}
	for _, item := range items {
		c.Items = append(c.Items, sexp.Item{Value: userAccountName(item), Node: item})
	}
	c.Groups = groupsForItems(list, items)
	return c
}

// alistCollection reads a list of (KEY . VALUE) pairs. The key is a string
// or a symbol; the value is any data element, so a machine archive's
// numbers, symbols, booleans and nested lists all keep their node, and a
// nested value keeps its source text for the read-only cell.
func (m *Model) alistCollection(rel, define string, list *sexp.Node, doc string) (*Collection, bool) {
	var pairs []sexp.Pair
	var err error
	if f := m.Files[rel]; f != nil && f.Src != nil {
		pairs, err = f.Src.Pairs(list)
	} else {
		pairs, err = list.Pairs()
	}
	if err != nil {
		return nil, false
	}
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   Alist,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
		Pairs:  pairs,
	}
	c.Groups = groupsFor(list)
	return c, true
}

func defineID(rel, define string) string {
	if define == "" {
		return rel + "#"
	}
	return rel + "#" + define
}

func userAccountName(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	form := n.Find("name")
	if form == nil {
		return ""
	}
	forms := form.Forms()
	if len(forms) < 2 {
		return ""
	}
	return unquoteSymbol(forms[1])
}

func inferChannels(m *Model) {
	if m.Repo.Channels == "" {
		return
	}
	f := m.Files[m.Repo.Channels]
	if f == nil || f.Src == nil {
		return
	}
	list := findChannelList(f.Src.Root)
	if list == nil {
		return
	}
	items := dataNodes(list)
	c := &Collection{
		ID:    m.Repo.Channels + "#channels",
		Kind:  Channels,
		File:  m.Repo.Channels,
		Node:  list,
		Title: "频道",
	}
	for _, item := range items {
		if !isChannelForm(item) {
			continue
		}
		name := stringField(item, "name")
		c.Items = append(c.Items, sexp.Item{Value: name, Node: item})
		m.Channels = append(m.Channels, channelOf(item))
	}
	c.Groups = groupsFor(list)
	m.Collections = append(m.Collections, *c)
}

func findChannelList(n *sexp.Node) *sexp.Node {
	if n != nil && n.Kind == sexp.File {
		for _, form := range n.Forms() {
			if found := findChannelList(form); found != nil {
				return found
			}
		}
		return nil
	}
	list := unwrapList(n)
	if list == nil {
		return nil
	}
	items := dataNodes(list)
	if allKind(items, isChannelForm) || isChannelTailList(list, items) {
		return list
	}
	for _, item := range items {
		if found := findChannelList(item); found != nil {
			return found
		}
	}
	return nil
}

// channelName 是 (channel …) 的名字：显式 (name 'x) 直读，没有名字
// 但 (inherit (car %default-channels)) 的继承声明按 Guix 惯例是 guix。
// 模型推理与部分更新合成共用这一处识别，两处口径不会漂移。
func channelName(n *sexp.Node) string {
	if name := stringField(n, "name"); name != "" {
		return name
	}
	if inheritsDefaultChannels(n) {
		return "guix"
	}
	return ""
}

func channelOf(n *sexp.Node) Channel {
	ch := Channel{
		Name:         channelName(n),
		URL:          stringField(n, "url"),
		Branch:       stringField(n, "branch"),
		Introduction: channelIntroduction(n),
		Node:         n,
	}
	return ch
}

// inheritsDefaultChannels 识别 (channel (inherit (car %default-channels)) …)
// 这类继承默认 guix 频道、不给显式名字的声明。
func inheritsDefaultChannels(n *sexp.Node) bool {
	inherit := n.Find("inherit")
	if inherit == nil {
		return false
	}
	found := false
	var walk func(node *sexp.Node)
	walk = func(node *sexp.Node) {
		if node == nil || found {
			return
		}
		if node.Kind == sexp.Symbol && node.Text == "%default-channels" {
			found = true
			return
		}
		for _, child := range node.Children {
			walk(child)
		}
	}
	walk(inherit)
	return found
}

func channelIntroduction(n *sexp.Node) string {
	intro := n.Find("introduction")
	if intro == nil {
		return ""
	}
	var first string
	var walk func(*sexp.Node)
	walk = func(node *sexp.Node) {
		if node == nil || first != "" {
			return
		}
		if node.Kind == sexp.String {
			if v, ok := node.Value(); ok {
				first = v
			}
			return
		}
		for _, child := range node.Children {
			walk(child)
		}
	}
	walk(intro)
	return first
}

func assignLayers(m *Model, envs []*environment) {
	for _, env := range envs {
		for _, spec := range []struct {
			head string
			kind Kind
		}{
			{"packages", Packages},
			{"services", Services},
		} {
			field := environmentField(env, spec.head)
			if field == nil {
				continue
			}
			for _, ref := range fieldRefs(fieldValue(field)) {
				for i := range m.Collections {
					c := &m.Collections[i]
					if c.Kind == spec.kind && c.Define == ref {
						c.Layer = env.layer
					}
				}
			}
			// A literal (list …) in the environment is a field
			// collection, not a top-level define. Its value node sits
			// inside this environment's field, which tells the layer
			// apart when a file holds both system and home.
			value := fieldValue(field)
			for i := range m.Collections {
				c := &m.Collections[i]
				if c.File != env.file || c.Define != "" || c.Kind != spec.kind || c.Node == nil || value == nil {
					continue
				}
				if value.Start <= c.Node.Start && c.Node.End <= value.End {
					c.Layer = env.layer
				}
			}
		}
	}
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Layer == "" {
			c.Layer = inferLayer(c.File, c.Define, c.Kind)
		}
		if c.Kind == Packages || c.Kind == Services {
			c.Channel, c.Category = channelCategory(c.File)
		}
	}
}

// markInline marks the module defines that an environment-level
// (packages …) or (services …) collection includes through symbol
// references: the environment entry already shows their items, so the
// interface hides the copies. The environment's layer carries down the
// reference chain.
func markInline(m *Model, envs []*environment) {
	for _, env := range envs {
		for _, head := range []string{"packages", "services"} {
			if environmentField(env, head) == nil {
				continue
			}
			i := m.collectionIndex(fieldCollectionID(env.file, env.define, head))
			if i < 0 {
				continue
			}
			entry := &m.Collections[i]
			for _, ref := range entry.linked {
				for j := range m.Collections {
					c := &m.Collections[j]
					if c.File != ref.file || c.Define != ref.name || c.Kind != entry.Kind {
						continue
					}
					c.Layer = env.layer
					showMembers := false
					if entry.IsAssembly {
						if entry.Kind == Services {
							// 逐条目覆盖：成员集合自己有页面，即使装配整体仍可见。
							showMembers = len(entry.ServiceCovered) == len(entry.Services)
						} else {
							showMembers = entry.AssemblyCovered
						}
					}
					if showMembers {
						if !c.Inline {
							c.InlineAssembly = true
						}
					} else {
						c.InlineAssembly = false
					}
					c.Inline = true
				}
			}
		}
	}
}

func inferLayer(rel, define string, kind Kind) Layer {
	// 频道定义是仓库级数据，不分层；lib/shared/ 下的集合明确共享，
	// 不按内容猜。其余种类按路径与名字推断：modify-services 与
	// strings 这类集合同样落在 system 或 home 模块里，空 Layer 会
	// 在界面渲染成空白徽章。
	if kind == Channels || strings.Contains(rel, "/shared/") {
		return Shared
	}
	name := strings.ToLower(strings.TrimPrefix(define, "%"))
	base := strings.ToLower(fileBase(rel))
	if strings.Contains(rel, "/home/") || strings.HasPrefix(base, "home") || strings.HasPrefix(name, "home") {
		return Home
	}
	return System
}

func channelCategory(rel string) (string, string) {
	parts := pathParts(rel)
	for i, part := range parts {
		if part != "packages" && part != "services" {
			continue
		}
		tail := parts[i+1:]
		switch len(tail) {
		case 0:
			return "", ""
		case 1:
			return "", strings.TrimSuffix(tail[0], ".scm")
		default:
			return tail[0], strings.TrimSuffix(tail[1], ".scm")
		}
	}
	return "", ""
}

func fieldRefs(value *sexp.Node) []string {
	if value == nil {
		return nil
	}
	if value.Kind == sexp.Symbol {
		return []string{value.Text}
	}
	list := unwrapList(value)
	if list == nil {
		return nil
	}
	items := list.Forms()
	if len(items) == 0 || !(items[0].Kind == sexp.Symbol && items[0].Text == "append") {
		return nil
	}
	var refs []string
	for _, item := range items[1:] {
		if item.Kind == sexp.Symbol {
			refs = append(refs, item.Text)
		}
	}
	return refs
}

func markBase(m *Model, envs []*environment) {
	for _, env := range envs {
		for _, spec := range []struct {
			head string
			kind Kind
			base string
		}{
			{"packages", Packages, "%system-packages"},
			{"services", Services, "%system-services"},
		} {
			baseName := spec.base
			if env.layer == Home {
				if spec.kind == Packages {
					baseName = "%home-packages"
				} else {
					baseName = "%home-services"
				}
			}
			field := environmentField(env, spec.head)
			if field == nil {
				continue
			}
			value := fieldValue(field)
			// A literal collection in the environment itself is a base.
			for i := range m.Collections {
				c := &m.Collections[i]
				if c.File == env.file && c.Define == "" && c.Kind == spec.kind {
					if value != nil && c.Node != nil && value.Start <= c.Node.Start && c.Node.End <= value.End {
						c.Base = true
					}
				}
			}
			refs := fieldRefs(value)
			if len(refs) == 0 {
				continue
			}
			pick := ""
			for _, ref := range refs {
				if ref == baseName {
					pick = ref
					break
				}
			}
			if pick == "" {
				for _, ref := range refs {
					if strings.Contains(strings.ToLower(ref), "base") {
						pick = ref
						break
					}
				}
			}
			if pick == "" {
				pick = refs[0]
			}
			for i := range m.Collections {
				c := &m.Collections[i]
				if c.Kind == spec.kind && c.Define == pick {
					c.Base = true
					break
				}
			}
		}
	}
}

func inferFields(m *Model, envs []*environment) {
	systemFields := map[string]bool{
		"host-name": true, "timezone": true, "locale": true,
		"kernel": true, "kernel-arguments": true, "firmware": true,
		"bootloader": true,
	}
	for _, env := range envs {
		if env.layer != System {
			continue
		}
		f := m.Files[env.file]
		if f == nil || f.Src == nil {
			continue
		}
		for _, form := range env.envNode.Forms() {
			head := form.Head()
			if !systemFields[head] {
				continue
			}
			node := fieldValue(form)
			if node == nil {
				continue
			}
			// A migrated entry names its value by a variable. The field
			// belongs to the define's file, which is where its bytes are,
			// and every shape decision below reads the value it stands
			// for. A variable outside the repository keeps the symbol as
			// one opaque read-only value, except a kernel name: that is
			// always a channel package variable the interface offers.
			file, data, opaque := env.file, f.Data, false
			refName := ""
			if node.Kind == sexp.Symbol {
				if site, ok := m.resolveSite(env.file, node.Text); ok {
					refName = node.Text
					file, node, data = site.file, site.value, m.Files[site.file].Data
				} else if head != "kernel" {
					opaque = true
				}
			}
			if head == "bootloader" {
				if nested := bootloaderSetting(file, env.define, node, data); nested != nil {
					m.Fields = append(m.Fields, *nested)
					continue
				}
			}
			path := []string{"define", env.define, head}
			field := newField(file, path, node, data, nil)
			if opaque {
				field.Opaque = true
			}
			if refName != "" {
				for ci := range m.Collections {
					cc := &m.Collections[ci]
					if cc.Define == refName && cc.File == file {
						field.CollectionRef = defineID(cc.File, cc.Define)
						break
					}
				}
			}
			// (kernel linux) names the kernel by a variable; the interface
			// offers the kernels the channel index knows, so the type is an
			// enum with the options filled in by the caller.
			if head == "kernel" && isSymbolValue(node) {
				field.Type = Enum
			}
			m.Fields = append(m.Fields, field)
		}
	}
	ordinals := make(map[string]map[*sexp.Node]int)
	for ci := range m.Collections {
		c := &m.Collections[ci]
		if c.Kind != Services {
			continue
		}
		f := m.Files[c.File]
		if f == nil || f.Src == nil {
			continue
		}
		ordinal := ordinals[c.File]
		if ordinal == nil {
			ordinal = serviceEntryOrdinals(f.Src.Root)
			ordinals[c.File] = ordinal
		}
		for si, service := range c.Services {
			if c.foreignNode(service) {
				continue
			}
			// Check specialized simple-service payloads first so profile/udev
			// specifications->packages lists classify as ServiceProfilePkgs
			// instead of falling through to generic ServiceStrings.
			if cfg := simpleServicePayloadOf(f.Src, service); cfg != nil {
				if len(c.ServiceConfigs) != len(c.Services) {
					c.ServiceConfigs = make([]*ServiceConfig, len(c.Services))
				}
				c.ServiceConfigs[si] = cfg
				continue
			}
			// A configuration written as an alist or a string list (the
			// environment variables service) has no record to scan: keep
			// its pairs and items on the collection for the page.
			if cfg := serviceConfigOf(f.Src, serviceConfigNode(service)); cfg != nil {
				if len(c.ServiceConfigs) != len(c.Services) {
					c.ServiceConfigs = make([]*ServiceConfig, len(c.Services))
				}
				c.ServiceConfigs[si] = cfg
				continue
			}
			if service.Head() == "simple-service" {
				m.Fields = append(m.Fields, shepherdFields(c.File, f.Data, service, ordinal[service])...)
				continue
			}
			forms := service.Forms()
			if len(forms) < 2 || service.Head() != "service" || forms[1].Kind != sexp.Symbol {
				continue
			}
			target := forms[1].Text
			targetPath := servicePathTarget(target, ordinal[service])
			for _, form := range forms[2:] {
				if form.Kind != sexp.List || !strings.HasSuffix(form.Head(), "-configuration") {
					continue
				}
				configHead := form.Head()
				for _, setting := range form.Forms() {
					value := fieldValue(setting)
					if value == nil {
						continue
					}
					path := []string{"service", targetPath, configHead, setting.Head()}
					field := newField(c.File, path, value, f.Data, nil)
					field.ServiceType = target
					field.serviceEntry = service
					m.Fields = append(m.Fields, field)
				}
				break
			}
		}
	}
	for ci := range m.Collections {
		c := &m.Collections[ci]
		if c.Kind != ModifyServices || c.Modify == nil {
			continue
		}
		f := m.Files[c.File]
		if f == nil {
			continue
		}
		for mi := range c.Modify.Clauses {
			clause := &c.Modify.Clauses[mi]
			if clause.Kind == ModifyReplace {
				m.Fields = append(m.Fields, modifyReplaceFields(c.File, f.Data, c.ID, clause, mi)...)
			}
		}
		c.Modify.ImplicitServices = m.implicitServicesOf(c.Modify.Base)
	}
	inferReplicaFields(m)
	dedupeFieldIDs(m.Fields)
}

// serviceEntryForms visits record-bearing service constructors in document
// order. Quoted data is outside the traversal.
func serviceEntryForms(root *sexp.Node) []*sexp.Node {
	var entries []*sexp.Node
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil || (n.Kind != sexp.File && n.Kind != sexp.List) {
			return
		}
		if n.Kind == sexp.List {
			forms := n.Forms()
			if len(forms) >= 2 && (n.Head() == "simple-service" || (n.Head() == "service" && forms[1].Kind == sexp.Symbol)) {
				entries = append(entries, n)
			}
		}
		for _, child := range n.Children {
			walk(child)
		}
	}
	walk(root)
	return entries
}

// Each constructor numbers occurrences of its instance name independently.
func serviceEntryOrdinals(root *sexp.Node) map[*sexp.Node]int {
	type identity struct{ constructor, name string }
	seen := make(map[identity]int)
	ordinals := make(map[*sexp.Node]int)
	for _, entry := range serviceEntryForms(root) {
		key := identity{entry.Head(), ServiceInstanceName(entry)}
		ordinals[entry] = seen[key]
		seen[key]++
	}
	return ordinals
}

// servicePathTarget writes the service type of a field path with its
// occurrence suffix. The first occurrence keeps the bare type, the form
// field ids had before the suffix existed.
func servicePathTarget(target string, ordinal int) string {
	if ordinal <= 0 {
		return target
	}
	return fmt.Sprintf("%s[%d]", target, ordinal)
}

// bootloaderOptions are the bootloader variables the enum offers, from
// the exports of (gnu bootloader) in Guix 1.4 and 1.5: the module
// re-exports gnu/bootloader/grub, extlinux, u-boot and depthcharge. The
// variants the catalog knows nothing about stay out, so the list is the
// six a desktop, a server or an embedded board picks in practice.
var bootloaderOptions = []string{
	"grub-bootloader",
	"grub-efi-bootloader",
	"grub-efi-removable-bootloader",
	"extlinux-bootloader",
	"u-boot-bootloader",
	"depthcharge-bootloader",
}

// bootloaderSetting reads the bootloader variable out of a
// (bootloader-configuration …) value: it is the one nested field the
// model infers with fixed options, because the set of bootloaders comes
// from (gnu bootloader) rather than from the repository. A value of any
// other shape is left to the caller, which then keeps the outer field
// as an opaque string.
func bootloaderSetting(file, define string, value *sexp.Node, data []byte) *Field {
	list := unwrapList(value)
	if list == nil || list.Head() != "bootloader-configuration" {
		return nil
	}
	node := fieldValue(list.Find("bootloader"))
	if node == nil || node.Kind != sexp.Symbol {
		return nil
	}
	options := bootloaderOptions
	if !containsString(options, node.Text) {
		// A channel's own bootloader (limine, for one) stays selectable.
		options = append([]string{node.Text}, options...)
	}
	path := []string{"define", define, "bootloader", "bootloader-configuration", "bootloader"}
	field := newField(file, path, node, data, append([]string(nil), options...))
	field.Title = "引导器"
	return &field
}

func newField(file string, path []string, node *sexp.Node, data []byte, options []string) Field {
	field := Field{
		ID:      file + "#" + strings.Join(path, "/"),
		File:    file,
		Path:    append([]string(nil), path...),
		Node:    node,
		Type:    inferValueType(node, options),
		Options: options,
		Value:   valueText(node, data),
		Title:   path[len(path)-1],
	}
	if anchors := listAnchorsOf(node); len(anchors) > 0 {
		field.Append = true
		field.Anchors = anchors
	}
	// 机器引用的值是档案键的透明视图：识别出来供 Load 解析、界面标注，
	// 编辑重定向到档案（见 Model.SetField）。识别不了就保持普通计算值。
	if key, required, def, ok := machineRefOf(node, data); ok {
		field.Machine = &MachineRef{Key: key, Required: required, Default: def}
	} else {
		// A composite value can still read machine keys inside itself, as
		// (string-append "resume=" (machine-required 'swap-uuid)) does.
		field.MachineRefsInComposite = machineRefsIn(node, data)
	}
	if argv := forkexecArgvOf(node, data); argv != nil {
		field.Argv = argv
	}
	// 裸符号是变量引用：词法上与剥了引号的短字符串不可区分，
	// 形状只能在这一层定，界面不许再猜。
	if node != nil && node.Kind == sexp.Symbol {
		field.Ref = true
	}
	// 计算形式（函数调用、机器引用、local-file 拼接等）与未归入纯列表的
	// 复合结构（嵌套记录列表如 (list (ntp-server …))、向量、quasiquote、
	// gexp、复杂 datum 引号等）不能当普通字符串行内改写，标只读走代码片段。
	// append 锚定与纯列表类型例外。
	if !field.Append && field.Type == String && isOpaqueValueNode(node) {
		field.Opaque = true
	}
	return field
}

// machineRefOf reads a (machine-ref 'key) or (machine-required 'key)
// value, with the optional default of machine-ref: the archive key, whether
// the key is required, and the default's text. A key that is not a quoted
// symbol, a call with another argument count and a key that is a string
// instead of a symbol do not match, so the field keeps its shape as an
// ordinary computed value.
func machineRefOf(n *sexp.Node, data []byte) (key string, required bool, def string, ok bool) {
	if n == nil || n.Kind != sexp.List {
		return "", false, "", false
	}
	head := n.Head()
	if head != "machine-ref" && head != "machine-required" {
		return "", false, "", false
	}
	forms := n.Forms()
	if len(forms) < 2 {
		return "", false, "", false
	}
	arg := forms[1]
	if arg.Kind != sexp.Quote || len(arg.Children) != 1 || arg.Children[0].Kind != sexp.Symbol {
		return "", false, "", false
	}
	key = arg.Children[0].Text
	if head == "machine-required" {
		if len(forms) != 2 {
			return "", false, "", false
		}
		return key, true, "", true
	}
	switch len(forms) {
	case 2:
		return key, false, "", true
	case 3:
		return key, false, valueText(forms[2], data), true
	}
	return "", false, "", false
}

// isOpaqueValueNode reports whether a node that inferValueType left as String
// is a computed form or compound/nested Scheme structure (a call form like
// (package …) or (bootloader-configuration …), a nested record list like
// (list (ntp-server …)), a vector, a quasiquote, a gexp, or a non-scalar
// quoted datum) rather than a plain editable string literal or quoted symbol.
// Plain string and symbol lists already classified as StringList or SymbolList
// before this runs.
func isOpaqueValueNode(n *sexp.Node) bool {
	if n == nil {
		return false
	}
	switch n.Kind {
	case sexp.List:
		return true
	case sexp.Quote:
		if n.Prefix != "'" || len(n.Children) != 1 {
			return true
		}
		return n.Children[0].Kind != sexp.Symbol
	}
	return false
}

func dedupeFieldIDs(fields []Field) {
	seen := make(map[string]int)
	for i := range fields {
		id := fields[i].ID
		seen[id]++
		if seen[id] > 1 {
			fields[i].ID = fmt.Sprintf("%s#%d", id, seen[id])
		}
	}
}

func inferValueType(n *sexp.Node, options []string) ValueType {
	if len(options) > 0 {
		return Enum
	}
	if n == nil {
		return String
	}
	switch n.Kind {
	case sexp.Bool:
		return Bool
	case sexp.Number:
		return Int
	case sexp.String:
		return String
	case sexp.Symbol:
		return String
	case sexp.Quote:
		child := n
		if len(n.Children) == 1 {
			child = n.Children[0]
		}
		if child.Kind == sexp.List {
			if _, err := n.Strings(); err == nil {
				return StringList
			}
			if _, ok := symbolListItems(n); ok {
				return SymbolList
			}
		}
		return String
	case sexp.List:
		if _, err := n.Strings(); err == nil {
			return StringList
		}
		if _, ok := symbolListItems(n); ok {
			return SymbolList
		}
	}
	return String
}

// symbolListItems returns the symbol elements of a (list …) or '(…)
// value, and whether it is one: every element a symbol, and at least
// one. A bare list of symbols is a procedure call, not data, so an
// unquoted value has to carry the `list` head; a quoted list carries its
// elements directly. A list mixing symbols with strings or numbers is
// not a symbol list.
func symbolListItems(n *sexp.Node) ([]*sexp.Node, bool) {
	if n == nil {
		return nil, false
	}
	var items []*sexp.Node
	switch n.Kind {
	case sexp.List:
		if n.Head() != "list" {
			return nil, false
		}
		items = dataNodes(n)
	case sexp.Quote:
		if len(n.Children) != 1 {
			return nil, false
		}
		list := unwrapList(n.Children[0])
		if list == nil {
			return nil, false
		}
		items = list.Forms()
	default:
		return nil, false
	}
	if len(items) == 0 {
		return nil, false
	}
	for _, item := range items {
		if item.Kind != sexp.Symbol {
			return nil, false
		}
	}
	return items, true
}

// isSymbolValue reports whether a field value is a symbol, quoted or not.
func isSymbolValue(n *sexp.Node) bool {
	if n == nil {
		return false
	}
	if n.Kind == sexp.Symbol {
		return true
	}
	if n.Kind == sexp.Quote && len(n.Children) == 1 {
		return n.Children[0].Kind == sexp.Symbol
	}
	return false
}

func valueText(n *sexp.Node, data []byte) string {
	if n == nil {
		return ""
	}
	switch n.Kind {
	case sexp.String:
		if v, ok := n.Value(); ok {
			return v
		}
	case sexp.Symbol, sexp.Number, sexp.Bool, sexp.Char:
		return n.Text
	case sexp.Quote:
		if items, err := n.Strings(); err == nil {
			values := make([]string, 0, len(items))
			for _, item := range items {
				values = append(values, item.Value)
			}
			return strings.Join(values, "\n")
		}
		if items, ok := symbolListItems(n); ok {
			return joinSymbols(items)
		}
		if text := symbolText(n); text != "" {
			return text
		}
	case sexp.List:
		if items, err := n.Strings(); err == nil {
			values := make([]string, 0, len(items))
			for _, item := range items {
				values = append(values, item.Value)
			}
			return strings.Join(values, "\n")
		}
		if items, ok := symbolListItems(n); ok {
			return joinSymbols(items)
		}
	}
	if n.Start >= 0 && n.End <= len(data) {
		return string(data[n.Start:n.End])
	}
	return ""
}

// joinSymbols writes symbol elements one per line, the way valueText
// writes the elements of a string list.
func joinSymbols(items []*sexp.Node) string {
	values := make([]string, 0, len(items))
	for _, item := range items {
		values = append(values, item.Text)
	}
	return strings.Join(values, "\n")
}

func inferToggles(m *Model, envs []*environment) {
	seen := make(map[string]int)
	// A node reaches this list through at most one collection: a view
	// that expands a define and the define itself would otherwise both
	// offer the same entry, and a toggle that edits the wrong file is
	// worse than none. The id suffix below stays for distinct nodes that
	// happen to share a target name.
	seenNodes := make(map[*sexp.Node]bool)
	add := func(t Toggle) {
		if t.ID == "" {
			return
		}
		if t.Node != nil {
			if seenNodes[t.Node] {
				return
			}
			seenNodes[t.Node] = true
		}
		seen[t.ID]++
		if seen[t.ID] > 1 {
			t.ID = fmt.Sprintf("%s#%d", t.ID, seen[t.ID])
		}
		m.Toggles = append(m.Toggles, t)
	}
	for _, env := range envs {
		f := m.Files[env.file]
		if f == nil || f.Src == nil {
			continue
		}
		for _, head := range []string{"packages", "services"} {
			field := environmentField(env, head)
			if field == nil {
				continue
			}
			list := unwrapList(fieldValue(field))
			if list == nil || list.Head() != "append" {
				continue
			}
			for _, item := range dataNodes(list) {
				if item.Kind != sexp.Symbol || !ownsLine(f.Data, item) {
					continue
				}
				add(Toggle{
					ID:     env.file + "#toggle/" + item.Text,
					File:   env.file,
					Title:  item.Text,
					Target: item.Text,
					Node:   item,
					On:     true,
				})
			}
			for _, run := range commentRuns(list) {
				form, start, end, ok := toggleFormFromRun(run)
				if !ok || form.Kind != sexp.Symbol {
					continue
				}
				add(Toggle{
					ID:     env.file + "#toggle/" + form.Text,
					File:   env.file,
					Title:  form.Text,
					Target: form.Text,
					Node:   &sexp.Node{Kind: sexp.Comment, Start: start, End: end},
					On:     false,
				})
			}
		}
	}
	for ci := range m.Collections {
		c := &m.Collections[ci]
		if c.Kind != Services || c.Node == nil {
			continue
		}
		for _, service := range c.Services {
			if c.foreignNode(service) {
				continue
			}
			target := ServiceInstanceName(service)
			add(Toggle{
				ID:          c.File + "#toggle/" + target,
				File:        c.File,
				Title:       target,
				Target:      target,
				Node:        service,
				On:          true,
				ServiceType: ServiceTypeName(service),
			})
		}
		for _, run := range commentRuns(c.Node) {
			form, start, end, ok := toggleFormFromRun(run)
			if !ok || !isServiceForm(form) {
				continue
			}
			target := ServiceInstanceName(form)
			add(Toggle{
				ID:          c.File + "#toggle/" + target,
				File:        c.File,
				Title:       target,
				Target:      target,
				Node:        &sexp.Node{Kind: sexp.Comment, Start: start, End: end},
				On:          false,
				ServiceType: ServiceTypeName(form),
			})
		}
	}
}

type commentRun struct {
	nodes []*sexp.Node
	lines []string
	block bool
	start int
	end   int
}

func commentRuns(list *sexp.Node) []commentRun {
	if list == nil {
		return nil
	}
	children := list.Children
	var runs []commentRun
	for i := 0; i < len(children); i++ {
		n := children[i]
		if n.Kind != sexp.Comment {
			continue
		}
		if strings.HasPrefix(n.Text, "#|") {
			runs = append(runs, commentRun{nodes: []*sexp.Node{n}, block: true, start: n.Start, end: n.End})
			continue
		}
		if !isToggleLineComment(n.Text) {
			continue
		}
		if i > 0 {
			prev := children[i-1]
			if prev.Kind == sexp.Comment && isToggleLineComment(prev.Text) {
				continue
			}
		}
		run := commentRun{}
		j := i
		for j < len(children) {
			cur := children[j]
			if cur.Kind == sexp.Comment && isToggleLineComment(cur.Text) {
				run.nodes = append(run.nodes, cur)
				run.lines = append(run.lines, cleanLineComment(cur.Text))
				run.start = cur.Start
				run.end = cur.End
				j++
				if j < len(children) {
					if ws := children[j]; ws.Kind == sexp.Whitespace {
						if strings.Count(ws.Text, "\n") != 1 {
							break
						}
						j++
					} else {
						break
					}
				}
				continue
			}
			break
		}
		runs = append(runs, run)
		i = j - 1
	}
	return runs
}

func isToggleLineComment(text string) bool {
	return strings.HasPrefix(text, ";;") && !strings.HasPrefix(text, ";;;")
}

func cleanLineComment(text string) string {
	text = strings.TrimPrefix(text, ";;")
	return strings.TrimPrefix(text, " ")
}

func toggleFormFromRun(run commentRun) (*sexp.Node, int, int, bool) {
	if run.block {
		text := run.nodes[0].Text
		if !strings.HasPrefix(text, "#|") || !strings.HasSuffix(text, "|#") || len(text) < 4 {
			return nil, 0, 0, false
		}
		inner := text[2 : len(text)-2]
		form := parseSingleForm(inner)
		if form == nil {
			return nil, 0, 0, false
		}
		return form, run.start, run.end, true
	}
	if len(run.lines) == 0 {
		return nil, 0, 0, false
	}
	best := -1
	var bestForm *sexp.Node
	for k := len(run.lines) - 1; k >= 0; k-- {
		candidate := strings.Join(run.lines[k:], "\n")
		form := parseSingleForm(candidate)
		if form != nil {
			best = k
			bestForm = form
		}
	}
	if best < 0 || bestForm == nil {
		return nil, 0, 0, false
	}
	start := run.nodes[best].Start
	return bestForm, start, run.end, true
}

func parseSingleForm(text string) *sexp.Node {
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return nil
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return nil
	}
	return forms[0]
}

func ownsLine(src []byte, n *sexp.Node) bool {
	ls := bytes.LastIndexByte(src[:n.Start], '\n') + 1
	if !allBlankBytes(src[ls:n.Start]) {
		return false
	}
	le := bytes.IndexByte(src[n.End:], '\n')
	if le < 0 {
		le = len(src)
	} else {
		le += n.End
	}
	rest := src[n.End:le]
	return allBlankBytes(rest) || bytes.HasPrefix(rest, []byte(";"))
}

func allBlankBytes(b []byte) bool {
	for _, c := range b {
		if c != ' ' && c != '\t' && c != '\r' {
			return false
		}
	}
	return true
}

func docAbove(src *sexp.Source, form *sexp.Node) string {
	if src == nil || form == nil {
		return ""
	}
	var lines []string
	for _, comment := range src.Root.LeadingComments(form, nil) {
		lines = append(lines, cleanDocComment(comment.Text))
	}
	return strings.Join(lines, "\n")
}

func cleanDocComment(text string) string {
	text = strings.TrimLeft(text, ";")
	return strings.TrimPrefix(text, " ")
}

func titleFor(doc, define string) string {
	if doc != "" {
		if line := strings.SplitN(doc, "\n", 2)[0]; line != "" {
			return line
		}
	}
	return DeriveTitle(define)
}

// DeriveTitle 把程序维护的 define 名转成给人看的标题：剥去层前缀
// （%system-/%home-/%machine-）与种类后缀（-service/-services/-packages），
// 连字符转空格。define 名是布线不是标题（WRITE-MODEL 裁决），界面永远不
// 该把 %system-dnsmasq-service 这样的原始名字摆到卡片头上；项目的原始大
// 小写（openssh、bluez）不是配置仓库能知道的，保留小写。
func DeriveTitle(define string) string {
	name := strings.TrimPrefix(define, "%")
	// 层前缀最多剥一层：define 只属于一个层，连续剥会把 %system-home-service
	// 的 home 一并吃掉。剥到第一个匹配就停。
	for _, prefix := range []string{"system-", "home-", "machine-"} {
		if strings.HasPrefix(name, prefix) {
			name = strings.TrimPrefix(name, prefix)
			break
		}
	}
	base := name
	for _, suffix := range []string{"-services", "-service", "-packages"} {
		name = strings.TrimSuffix(name, suffix)
	}
	// suffix 剥光或剥成纯类名时这个词不属于命名约定：%system-home-service
	// 里的 -service 就是语义本体，剥掉只剩「service」是无脸标题。回退到
	// 剥 suffix 之前的形式，单词边界仍在，读者看得到 home service。
	if name == "" || name == "service" || name == "services" || name == "package" || name == "packages" {
		name = base
	}
	name = strings.ReplaceAll(name, "-", " ")
	return name
}

// fileLeadingDoc returns the ";;;" comment block at the head of a file,
// skipping the define-module form and whitespace: a module file that
// holds one collection usually carries the collection's title there.
func fileLeadingDoc(src *sexp.Source) string {
	if src == nil {
		return ""
	}
	var lines []string
	for _, child := range src.Root.Children {
		switch child.Kind {
		case sexp.Whitespace:
			if len(lines) > 0 && strings.Count(child.Text, "\n") > 1 {
				return strings.Join(lines, "\n")
			}
		case sexp.Comment:
			if !strings.HasPrefix(child.Text, ";;;") {
				return strings.Join(lines, "\n")
			}
			lines = append(lines, cleanDocComment(child.Text))
		default:
			// the define-module form ends the header; anything else too
			return strings.Join(lines, "\n")
		}
	}
	return strings.Join(lines, "\n")
}

func groupsFor(list *sexp.Node) []Group {
	return groupsForItems(list, dataNodes(list))
}

func groupsForItems(list *sexp.Node, data []*sexp.Node) []Group {
	if list == nil {
		return nil
	}
	if len(data) == 0 {
		return nil
	}
	index := make(map[*sexp.Node]int, len(data))
	for i, node := range data {
		index[node] = i
	}
	var groups []Group
	var current *Group
	pending := ""
	for i, child := range list.Children {
		if child.Kind == sexp.Comment && isToggleLineComment(child.Text) {
			label := strings.TrimSpace(cleanLineComment(child.Text))
			if !validGroupLabel(label) || !nextIsData(list.Children[i+1:], index) {
				continue
			}
			pending = stripBannerDecoration(label)
			current = nil
			continue
		}
		idx, ok := index[child]
		if !ok {
			continue
		}
		if pending != "" {
			groups = append(groups, Group{Label: pending, First: idx, Last: idx + 1})
			current = &groups[len(groups)-1]
			pending = ""
			continue
		}
		if current != nil {
			current.Last = idx + 1
		}
	}
	out := groups[:0]
	for _, g := range groups {
		if g.Last > g.First {
			out = append(out, g)
		}
	}
	return out
}

// stripBannerDecoration 剥掉横幅的装饰符号，留下展示用的标题。
func stripBannerDecoration(label string) string {
	switch {
	case strings.HasPrefix(label, "——"):
		return strings.TrimSpace(strings.TrimSuffix(strings.TrimPrefix(label, "——"), "——"))
	case strings.HasPrefix(label, "---"):
		return strings.TrimSpace(strings.TrimSuffix(strings.TrimPrefix(label, "---"), "---"))
	}
	return label
}

func validGroupLabel(label string) bool {
	// 分组标签必须是装饰横幅（—— 标题 —— 或 --- 标题 ---）：普通
	// ;; 注释一律是所属条目的文档，不当节标题。两种语法分开后，
	// 条目文档的第一行标题不会被误放大成卡片里的蓝色分节行。
	if len(label) < 6 {
		return false
	}
	cjk := strings.HasPrefix(label, "——") && strings.HasSuffix(label, "——")
	ascii := strings.HasPrefix(label, "---") && strings.HasSuffix(label, "---")
	return cjk || ascii
}

func nextIsData(children []*sexp.Node, data map[*sexp.Node]int) bool {
	// 跳过空白与注释：横幅正下方常常是条目的文档注释块，注释不
	// 影响「下面是数据」的判断。
	for _, child := range children {
		if child.Kind == sexp.Whitespace || child.Kind == sexp.Comment {
			continue
		}
		_, ok := data[child]
		return ok
	}
	return false
}
