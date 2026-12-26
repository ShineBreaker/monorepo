// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// inheritDepth is the number of ancestor records an (inherit …) chain may
// cross. Deeper chains stop at this many parents: the remaining fields stay
// on the base records' own pages.
const inheritDepth = 3

// systemFieldHeads are the operating-system fields the system page shows.
var systemFieldHeads = map[string]bool{
	"host-name": true, "timezone": true, "locale": true,
	"kernel": true, "kernel-arguments": true, "firmware": true,
	"bootloader": true,
}

// inheritedEnv is one ancestor record reached through (inherit <sym>).
type inheritedEnv struct {
	sym     string
	file    string
	define  string
	envNode *sexp.Node
}

// inheritSymbol returns the symbol of the record's first (inherit <sym>)
// form, "" when it has none or when the form is not a bare symbol.
func inheritSymbol(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	for _, form := range n.Forms() {
		if form.Head() != "inherit" {
			continue
		}
		forms := form.Forms()
		if len(forms) == 2 && forms[1].Kind == sexp.Symbol {
			return forms[1].Text
		}
		return ""
	}
	return ""
}

// inheritChain follows (inherit <sym>) from env through at most
// inheritDepth ancestors of the same record kind. A symbol that does not
// resolve, a target that is not the same kind of record, and a cycle all
// stop the walk: the chain is what the repository proves, never a guess.
func inheritChain(m *Model, env *environment) []inheritedEnv {
	if m == nil || env == nil || env.envNode == nil {
		return nil
	}
	visited := map[string]bool{env.file + "\x00" + env.define: true}
	cur := env
	var out []inheritedEnv
	for len(out) < inheritDepth {
		sym := inheritSymbol(cur.envNode)
		if sym == "" {
			break
		}
		site, ok := m.resolveSite(cur.file, sym)
		if !ok {
			break
		}
		key := site.file + "\x00" + sym
		if visited[key] {
			break
		}
		visited[key] = true
		if site.value == nil || site.value.Head() != env.envNode.Head() {
			break
		}
		out = append(out, inheritedEnv{sym: sym, file: site.file, define: site.name, envNode: site.value})
		cur = &environment{file: site.file, define: site.name, envNode: site.value, layer: env.layer}
	}
	return out
}

// inheritedFieldValue resolves one system field of an ancestor the way
// inferFields resolves it for its own environment: a symbol value stands for
// the define it names, and an unresolvable symbol stays opaque unless it is a
// kernel.
func inheritedFieldValue(m *Model, anc inheritedEnv, form *sexp.Node) (file string, node *sexp.Node, data []byte, opaque bool, ok bool) {
	node = fieldValue(form)
	if node == nil || m.Files[anc.file] == nil {
		return "", nil, nil, false, false
	}
	file, data = anc.file, m.Files[anc.file].Data
	if node.Kind == sexp.Symbol {
		if site, resolved := m.resolveSite(anc.file, node.Text); resolved && m.Files[site.file] != nil {
			file, node, data = site.file, site.value, m.Files[site.file].Data
		} else if form.Head() != "kernel" {
			opaque = true
		}
	}
	return file, node, data, opaque, true
}

// inferInheritedFields projects operating-system fields inherited through
// (inherit <sym>) chains. A field the child overrides stays the child's own;
// an inherited field that no nearer record overrides is annotated on the
// field of its defining record, or appended when that record has no field
// yet. The shadow copy of an overridden ancestor field is removed so the
// system page lists each field once.
func inferInheritedFields(m *Model, envs []*environment) {
	if m == nil {
		return
	}
	chains := make(map[*environment][]inheritedEnv)
	for _, env := range envs {
		if env.layer != System || env.envNode == nil {
			continue
		}
		chain := inheritChain(m, env)
		if len(chain) == 0 {
			continue
		}
		chains[env] = chain
	}
	if len(chains) == 0 {
		return
	}
	// Pass 1: an ancestor field the child declares itself is shadowed.
	shadowed := make(map[*sexp.Node]bool)
	for env, chain := range chains {
		own := map[string]bool{}
		for _, form := range env.envNode.Forms() {
			if systemFieldHeads[form.Head()] {
				own[form.Head()] = true
			}
		}
		for _, anc := range chain {
			for _, form := range anc.envNode.Forms() {
				head := form.Head()
				if !systemFieldHeads[head] || !own[head] {
					continue
				}
				if _, node, _, _, ok := inheritedFieldValue(m, anc, form); ok && node != nil {
					shadowed[node] = true
				}
			}
		}
	}
	if len(shadowed) > 0 {
		kept := m.Fields[:0]
		for _, f := range m.Fields {
			if shadowed[f.Node] {
				continue
			}
			kept = append(kept, f)
		}
		m.Fields = kept
	}
	// Pass 2: annotate or append the inherited fields, nearest record first.
	for _, env := range envs {
		chain := chains[env]
		if len(chain) == 0 {
			continue
		}
		covered := map[string]bool{}
		for _, form := range env.envNode.Forms() {
			if systemFieldHeads[form.Head()] {
				covered[form.Head()] = true
			}
		}
		for _, anc := range chain {
			for _, form := range anc.envNode.Forms() {
				head := form.Head()
				if !systemFieldHeads[head] || covered[head] {
					continue
				}
				covered[head] = true
				file, node, data, opaque, ok := inheritedFieldValue(m, anc, form)
				if !ok || node == nil {
					continue
				}
				if head == "bootloader" {
					if nested := bootloaderSetting(file, anc.define, node, data); nested != nil {
						annotateInheritedField(m, *nested, anc.sym, env, chain)
						continue
					}
				}
				path := []string{"define", anc.define, head}
				field := newField(file, path, node, data, nil)
				if opaque {
					field.Opaque = true
				}
				if head == "kernel" && isSymbolValue(node) {
					field.Type = Enum
				}
				annotateInheritedField(m, field, anc.sym, env, chain)
			}
		}
	}
	dedupeFieldIDs(m.Fields)
}

// annotateInheritedField points an existing field of the same node at child,
// or appends field when the node has no field yet. A field another sibling
// already claims is left alone and the child gets its own copy.
func annotateInheritedField(m *Model, field Field, parentSym string, child *environment, chain []inheritedEnv) {
	for i := range m.Fields {
		existing := &m.Fields[i]
		if existing.File != field.File || existing.Node != field.Node {
			continue
		}
		if existing.InheritChildNode != nil && existing.InheritChildNode != child.envNode &&
			!inInheritChain(chain, existing.InheritChildNode) {
			continue
		}
		if existing.InheritedFrom == "" {
			existing.InheritedFrom = parentSym
		}
		existing.InheritChildFile = child.file
		existing.InheritChildNode = child.envNode
		return
	}
	field.InheritedFrom = parentSym
	field.InheritChildFile = child.file
	field.InheritChildNode = child.envNode
	m.Fields = append(m.Fields, field)
}

func inInheritChain(chain []inheritedEnv, node *sexp.Node) bool {
	for _, anc := range chain {
		if anc.envNode == node {
			return true
		}
	}
	return false
}

// inferInheritedCollections projects the packages, services and users
// collections of inherited records. A child that declares its own
// collection keeps it; when that collection extends an ancestor
// (append/modify-services over <sym>) it is marked as inherited so the page
// can say where the rest comes from.
func inferInheritedCollections(m *Model, envs []*environment) {
	if m == nil {
		return
	}
	for _, env := range envs {
		chain := inheritChain(m, env)
		if len(chain) == 0 {
			continue
		}
		for _, head := range []string{"packages", "services", "users"} {
			if env.envNode.Find(head) != nil {
				ancSym := nearestInheritedHead(chain, head)
				if ancSym == "" {
					continue
				}
				i := m.collectionIndex(fieldCollectionID(env.file, env.define, head))
				if i < 0 {
					continue
				}
				c := &m.Collections[i]
				if c.InheritedFrom == "" && nodeReferencesSymbol(c.Node, ancSym) {
					c.InheritedFrom = ancSym
				}
				continue
			}
			for _, anc := range chain {
				field := anc.envNode.Find(head)
				if field == nil {
					continue
				}
				if i := m.collectionIndex(fieldCollectionID(anc.file, anc.define, head)); i >= 0 {
					c := &m.Collections[i]
					if c.InheritedFrom == "" {
						c.InheritedFrom = anc.sym
					}
				} else if c, ok := m.collectionFromField(anc.file, anc.define, head, fieldValue(field)); ok {
					c.Layer = env.layer
					c.InheritedFrom = anc.sym
					m.Collections = append(m.Collections, *c)
				}
				break
			}
		}
	}
}

// nearestInheritedHead names the nearest ancestor that declares head.
func nearestInheritedHead(chain []inheritedEnv, head string) string {
	for _, anc := range chain {
		if anc.envNode.Find(head) != nil {
			return anc.sym
		}
	}
	return ""
}

// nodeReferencesSymbol walks n for a bare reference to symbol.
func nodeReferencesSymbol(n *sexp.Node, symbol string) bool {
	if n == nil || symbol == "" {
		return false
	}
	if n.Kind == sexp.Symbol && n.Text == symbol {
		return true
	}
	for _, child := range n.Children {
		if nodeReferencesSymbol(child, symbol) {
			return true
		}
	}
	return false
}

// homeTarget is one Home payload found inside a guix-home-service-type
// entry: either an inline (home-environment …) node or a symbol that may
// resolve to one.
type homeTarget struct {
	file string
	sym  string
	node *sexp.Node
}

// collectHomeTargets walks a guix-home-service-type payload. Home payloads
// are alists, list/cons constructors or dotted pairs, so every symbol and
// every inline home-environment is a candidate; a symbol that does not
// resolve to a home-environment is simply ignored later.
func collectHomeTargets(file string, n *sexp.Node, out *[]homeTarget) {
	if n == nil {
		return
	}
	switch n.Kind {
	case sexp.Symbol:
		*out = append(*out, homeTarget{file: file, sym: n.Text})
	case sexp.Quote:
		if len(n.Children) == 1 {
			collectHomeTargets(file, n.Children[0], out)
		}
	case sexp.List:
		if n.Head() == "home-environment" {
			*out = append(*out, homeTarget{file: file, node: n})
			return
		}
		for _, child := range n.Children {
			collectHomeTargets(file, child, out)
		}
	}
}

// findEmbeddedHomeEnvironments inspects system environments for
// (service guix-home-service-type …) entries and surfaces referenced
// home-environment definitions as embedded Home environments. When the
// standalone Repo.HomeEntry defines the same home-environment node(s) the
// service embeds, the model marks EmbeddedHome so a full apply skips the
// standalone Home step; Repo.HomeEntry stays intact for an explicit
// Home-only apply. An entry defining a different home environment stays
// independent and keeps its own step in the full apply too.
func findEmbeddedHomeEnvironments(m *Model, envs []*environment) []*environment {
	if m == nil {
		return nil
	}
	var out []*environment
	found := false
	type homeNode struct {
		file string
		node *sexp.Node
	}
	embedded := map[homeNode]bool{}
	seenNodes := make(map[*sexp.Node]bool)
	seenSyms := make(map[string]bool)
	addHome := func(file, define string, node *sexp.Node) {
		if node == nil || node.Head() != "home-environment" {
			return
		}
		found = true
		embedded[homeNode{file: file, node: node}] = true
		for _, env := range envs {
			if env.layer == Home && env.file == file && env.envNode == node {
				env.embedded = true
				return
			}
		}
		for _, env := range out {
			if env.file == file && env.envNode == node {
				return
			}
		}
		out = append(out, &environment{file: file, define: define, envNode: node, layer: Home, embedded: true})
	}
	var scan func(file string, n *sexp.Node, depth int)
	scan = func(file string, n *sexp.Node, depth int) {
		if n == nil || depth > 4 {
			return
		}
		switch n.Kind {
		case sexp.Symbol:
			site, ok := m.resolveSite(file, n.Text)
			if !ok {
				return
			}
			key := site.file + "\x00" + n.Text
			if seenSyms[key] {
				return
			}
			seenSyms[key] = true
			scan(site.file, site.value, depth+1)
		case sexp.List:
			if seenNodes[n] {
				return
			}
			seenNodes[n] = true
			forms := n.Forms()
			if n.Head() == "service" && len(forms) >= 3 && forms[1].Kind == sexp.Symbol &&
				forms[1].Text == "guix-home-service-type" {
				var targets []homeTarget
				collectHomeTargets(file, forms[2], &targets)
				for _, target := range targets {
					if target.node != nil {
						addHome(target.file, "", target.node)
						continue
					}
					site, ok := m.resolveSite(target.file, target.sym)
					if !ok {
						continue
					}
					addHome(site.file, site.name, site.value)
				}
				return
			}
			for _, child := range n.Children {
				scan(file, child, depth)
			}
		}
	}
	for _, env := range envs {
		if env.layer != System || env.envNode == nil {
			continue
		}
		if services := env.envNode.Find("services"); services != nil {
			scan(env.file, services, 0)
		}
	}
	if found && m.Repo != nil {
		claimed := m.Repo.HomeEntry == ""
		if !claimed {
			claimed = true
			seenEntry := false
			for _, env := range envs {
				if env.layer != Home || env.file != m.Repo.HomeEntry {
					continue
				}
				seenEntry = true
				if !embedded[homeNode{file: env.file, node: env.envNode}] {
					claimed = false
					break
				}
			}
			claimed = claimed && seenEntry
		}
		if claimed {
			m.EmbeddedHome = true
		}
	}
	return out
}

// overrideInheritedField writes a child-local (fieldName value) form into
// the inheriting record. The base record is never touched: the inserted
// field shadows it from the next load on.
func (m *Model) overrideInheritedField(fieldID, value string) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	if f.InheritedFrom == "" || f.InheritChildFile == "" || f.InheritChildNode == nil {
		return nil, fmt.Errorf("字段 %s 不是继承字段: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if f.Opaque || f.Append || f.LoopVar || f.Machine != nil {
		return nil, fmt.Errorf("字段 %s 的形状不支持子记录覆写: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if len(f.Path) != 3 || f.Path[0] != "define" {
		return nil, fmt.Errorf("字段 %s 不是单行字段: %w", fieldID, errs.ErrUnsupportedShape)
	}
	head := f.Path[len(f.Path)-1]
	child := m.Files[f.InheritChildFile]
	if child == nil {
		return nil, fmt.Errorf("%s: %w", f.InheritChildFile, errs.ErrNotFound)
	}
	for _, form := range f.InheritChildNode.Forms() {
		if form.Head() == head {
			return nil, fmt.Errorf("子记录已声明 %s: %w", head, errs.ErrUnsupportedShape)
		}
	}
	text, err := renderFieldValue(f, value)
	if err != nil {
		return nil, err
	}
	item := "(" + head + " " + text + ")"
	updated, err := sexp.AppendItem(child.Data, f.InheritChildNode, item)
	if err != nil {
		return nil, err
	}
	if err := validateEdit(f.InheritChildFile, updated); err != nil {
		return nil, err
	}
	if err := verifyInheritedOverride(updated, f, head, value); err != nil {
		return nil, err
	}
	change, err := m.change(f.InheritChildFile, updated, "覆写继承字段 "+head, fieldID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// verifyInheritedOverride re-reads the edited child record and checks the
// inserted field holds the value the caller asked for.
func verifyInheritedOverride(data []byte, f *Field, head, want string) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	child := nodeAtStart(src.Root, f.InheritChildNode.Start)
	if child == nil {
		return fmt.Errorf("子记录 %s 写入后找不到: %w", f.InheritChildFile, errs.ErrValidation)
	}
	var form *sexp.Node
	for _, candidate := range child.Forms() {
		if candidate.Head() == head {
			form = candidate
		}
	}
	if form == nil {
		return fmt.Errorf("子记录缺少写入的 %s: %w", head, errs.ErrValidation)
	}
	expected, err := normalizedFieldValue(f.Type, want)
	if err != nil {
		return err
	}
	if got := valueText(fieldValue(form), data); got != expected {
		return fmt.Errorf("字段 %s 回读为 %q，期望 %q: %w", head, got, expected, errs.ErrValidation)
	}
	return nil
}

func nodeAtStart(n *sexp.Node, start int) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Start == start && n.Kind == sexp.List {
		return n
	}
	for _, child := range n.Children {
		if found := nodeAtStart(child, start); found != nil {
			return found
		}
	}
	return nil
}
