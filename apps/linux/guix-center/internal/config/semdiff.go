// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// SemKind is what one semantic change is about.
type SemKind string

const (
	SemService SemKind = "service" // (service <type> …) and bare <type> atoms
	SemPackage SemKind = "package" // names inside specifications->packages and specification->package
	SemConfig  SemKind = "config"  // operating-system and home-environment fields, top-level defines and other forms
	SemImport  SemKind = "import"  // module imports of use-modules
)

// SemChange is the direction of one semantic change.
type SemChange int

const (
	SemAdded SemChange = iota + 1
	SemRemoved
	SemChanged
)

// SemEntry is one change of the structural comparison: a thing added,
// removed or changed, with its normalized old and new text for the
// display, empty on the side it does not have.
type SemEntry struct {
	Kind     SemKind
	Change   SemChange
	Key      string
	Old, New string
}

// semFact is one instance of a thing: what it is, how it is named, its
// shape with whitespace and comments collapsed, and the top-level define
// that carries it (carrier, "" at the top level itself).
type semFact struct {
	kind    SemKind
	key     string
	norm    string
	carrier string
}

// SemDiff compares two Scheme texts structurally rather than by lines:
// services, packages, fields and imports are matched by name across the
// two sides, so a move or a reformat is no change at all. A define
// carrying services or packages reports its entries alone; the container
// itself is no residual, as long as it carries them on either side. A
// text that does not parse yields no entries of its side; the caller
// keeps the raw diff for that case.
func SemDiff(oldText, newText string) []SemEntry {
	oldFacts := semFacts(oldText)
	newFacts := semFacts(newText)
	carriers := map[string]bool{}
	for _, list := range [][]semFact{oldFacts, newFacts} {
		for _, f := range list {
			if f.carrier != "" {
				carriers[f.carrier] = true
			}
		}
	}
	strip := func(facts []semFact) []semFact {
		out := facts[:0]
		for _, f := range facts {
			// 残差的键是 "define 名字"，字段的键是裸名；载体在任一侧
			// 携带事实时丢弃。
			if f.kind != SemConfig {
				out = append(out, f)
				continue
			}
			if strings.HasPrefix(f.key, "define ") && carriers[f.key[len("define "):]] {
				continue
			}
			if carriers["field "+f.key] {
				continue
			}
			out = append(out, f)
		}
		return out
	}
	oldFacts, newFacts = strip(oldFacts), strip(newFacts)
	var entries []SemEntry
	seen := map[string]bool{}
	var keys []string
	for _, list := range [][]semFact{oldFacts, newFacts} {
		for _, f := range list {
			id := string(f.kind) + "\x00" + f.key
			if !seen[id] {
				seen[id] = true
				keys = append(keys, id)
			}
		}
	}
	for _, id := range keys {
		i := strings.IndexByte(id, 0)
		kind, key := SemKind(id[:i]), id[i+1:]
		olds := semKeyFacts(oldFacts, kind, key)
		news := semKeyFacts(newFacts, kind, key)
		for k := 0; k < max(len(olds), len(news)); k++ {
			switch {
			case k >= len(news):
				entries = append(entries, SemEntry{Kind: kind, Change: SemRemoved, Key: key, Old: olds[k].norm})
			case k >= len(olds):
				entries = append(entries, SemEntry{Kind: kind, Change: SemAdded, Key: key, New: news[k].norm})
			case olds[k].norm != news[k].norm:
				entries = append(entries, SemEntry{Kind: kind, Change: SemChanged, Key: key, Old: olds[k].norm, New: news[k].norm})
			}
		}
	}
	return entries
}

func semKeyFacts(facts []semFact, kind SemKind, key string) []semFact {
	var out []semFact
	for _, f := range facts {
		if f.kind == kind && f.key == key {
			out = append(out, f)
		}
	}
	return out
}

// semFacts extracts the facts of one text: the named things first, then
// one residual for every top-level form that carries none of them.
func semFacts(text string) []semFact {
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return nil
	}
	var facts []semFact
	forms := src.Root.Forms()
	for _, form := range forms {
		carrier := ""
		if form.Head() == "define" {
			if name, ok := form.DefineName(); ok {
				carrier = name
			}
		}
		facts = append(facts, semWalk(form, carrier)...)
	}
	// 残差：不含已识别事实的顶层 define 与其他顶层形式。use-modules、
	// operating-system 与 (service …) 自身就是事实载体，谈不上残差；
	// 携带事实的 define 由调用方在双边联合判定后剔除。
	for _, form := range forms {
		switch form.Head() {
		case "use-modules", "operating-system", "home-environment", "service", "simple-service", "modify-services":
		case "define":
			if name, ok := form.DefineName(); ok {
				facts = append(facts, semFact{kind: SemConfig, key: "define " + name, norm: semNorm(form)})
			}
		default:
			head := form.Head()
			if head == "" {
				head = semHeadText(form)
			}
			facts = append(facts, semFact{kind: SemConfig, key: "form " + head, norm: semNorm(form)})
		}
	}
	return facts
}

func semHeadText(form *sexp.Node) string {
	text := strings.TrimSpace(form.Text)
	if text == "" {
		if forms := form.Forms(); len(forms) > 0 {
			text = forms[0].Text
		}
	}
	if len(text) > 32 {
		text = text[:32]
	}
	return text
}

// semWalk collects the facts of one form and its children; carrier is
// the top-level define the walk descends from.
func semWalk(n *sexp.Node, carrier string) []semFact {
	if n == nil || n.Kind != sexp.List {
		return nil
	}
	forms := n.Forms()
	head := n.Head()
	switch head {
	case "use-modules":
		var facts []semFact
		for _, spec := range forms[1:] {
			if spec.Kind != sexp.List {
				continue
			}
			var parts []string
			ok := true
			for _, part := range spec.Forms() {
				if part.Kind != sexp.Symbol {
					ok = false
					break
				}
				parts = append(parts, part.Text)
			}
			if ok && len(parts) > 0 {
				key := strings.Join(parts, " ")
				facts = append(facts, semFact{kind: SemImport, key: key, norm: "(" + key + ")"})
			}
		}
		return facts
	case "operating-system", "home-environment":
		prefix := ""
		if head == "home-environment" {
			prefix = "home "
		}
		var facts []semFact
		for _, field := range forms[1:] {
			if field.Kind != sexp.List {
				continue
			}
			ff := field.Forms()
			if len(ff) >= 2 && ff[0].Kind == sexp.Symbol {
				key := prefix + ff[0].Text
				fact := semFact{kind: SemConfig, key: key, norm: semNorm(field)}
				facts = append(facts, fact)
				// services 与 packages 字段里的服务与包实例按名字独立报告；
				// 载体注册为字段键，字段本身随实例增删不再复述。
				for _, sub := range semWalkValue(ff[1], "field "+key) {
					facts = append(facts, sub)
				}
			}
		}
		return facts
	case "service":
		if len(forms) >= 2 && forms[1].Kind == sexp.Symbol {
			return []semFact{{kind: SemService, key: forms[1].Text, norm: semNorm(n), carrier: carrier}}
		}
		return nil
	case "simple-service":
		if len(forms) >= 3 && forms[2].Kind == sexp.Symbol {
			return []semFact{{kind: SemService, key: forms[2].Text, norm: semNorm(n), carrier: carrier}}
		}
		return nil
	case "modify-services":
		if len(forms) >= 2 {
			return []semFact{{kind: SemConfig, key: "modify-services " + forms[1].Text, norm: semNorm(n)}}
		}
		return nil
	case "specification->package":
		if len(forms) == 2 && forms[1].Kind == sexp.String {
			if name, ok := forms[1].Value(); ok {
				return []semFact{{kind: SemPackage, key: name, norm: semNorm(n), carrier: carrier}}
			}
		}
		return nil
	case "specifications->packages":
		if len(forms) == 2 {
			return semPackageFacts(forms[1], carrier)
		}
		return nil
	}
	var facts []semFact
	for _, child := range forms {
		// 命名原子：服务类型或集合引用出现在构造器的类型位之外时，
		// 就是该类型默认配置的服务实例。%base-services 这类集合引用
		// 形状相同，同样按名字入事实，改名即变更。
		if child.Kind == sexp.Symbol && (strings.HasSuffix(child.Text, "-service-type") || strings.HasSuffix(child.Text, "-services")) {
			facts = append(facts, semFact{kind: SemService, key: child.Text, norm: child.Text, carrier: carrier})
			continue
		}
		facts = append(facts, semWalk(child, carrier)...)
	}
	return facts
}

// semWalkValue is semWalk for a node's value position: the node itself
// when it is a list, or nothing when it is an atom. It carries the
// facts of the services and packages fields of operating-system and
// home-environment.
func semWalkValue(n *sexp.Node, carrier string) []semFact {
	if n == nil {
		return nil
	}
	// 值位置的裸原子同样是服务集合引用：(services %base-services)。
	if n.Kind == sexp.Symbol && (strings.HasSuffix(n.Text, "-service-type") || strings.HasSuffix(n.Text, "-services")) {
		return []semFact{{kind: SemService, key: n.Text, norm: n.Text, carrier: carrier}}
	}
	if n.Kind != sexp.List {
		return nil
	}
	return semWalk(n, carrier)
}

// semPackageFacts flattens the argument of specifications->packages,
// which is a quoted list of strings: every string is one package fact.
func semPackageFacts(n *sexp.Node, carrier string) []semFact {
	var facts []semFact
	var visit func(m *sexp.Node)
	visit = func(m *sexp.Node) {
		if m == nil {
			return
		}
		switch {
		case m.Kind == sexp.String:
			if name, ok := m.Value(); ok {
				facts = append(facts, semFact{kind: SemPackage, key: name, norm: semNorm(m), carrier: carrier})
			}
		case m.Kind == sexp.Quote || m.Kind == sexp.List:
			for _, child := range m.Forms() {
				visit(child)
			}
		}
	}
	visit(n)
	return facts
}

// semNorm writes a form without trivia: comments and whitespace runs are
// dropped, elements are one space apart. Two forms equal modulo
// formatting and comments normalize to the same text, so reformatting a
// file produces no semantic change.
func semNorm(n *sexp.Node) string {
	var b strings.Builder
	writeSemNorm(&b, n)
	return b.String()
}

func writeSemNorm(b *strings.Builder, n *sexp.Node) {
	switch n.Kind {
	case sexp.Symbol, sexp.Number, sexp.Bool, sexp.Char, sexp.String:
		b.WriteString(n.Text)
	case sexp.Quote:
		b.WriteString(n.Prefix)
		for _, child := range n.Forms() {
			writeSemNorm(b, child)
		}
	case sexp.List:
		b.WriteString(n.Prefix)
		b.WriteByte('(')
		forms := n.Forms()
		for i, child := range forms {
			if i > 0 {
				b.WriteByte(' ')
			}
			writeSemNorm(b, child)
		}
		b.WriteByte(')')
	default:
		for _, child := range n.Forms() {
			writeSemNorm(b, child)
		}
	}
}
