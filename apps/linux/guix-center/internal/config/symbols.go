// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// defineSite is one top-level (define NAME VALUE) form of a loaded file.
type defineSite struct {
	file  string
	name  string
	value *sexp.Node
}

// defineRef names the top-level define one file holds.
type defineRef struct {
	file string
	name string
}

// symbolDepthLimit stops a chain of symbol references. Guile has no such
// limit, but a repository that nests collections deeper than this is not
// a shape the model edits.
const symbolDepthLimit = 8

// symScope is a persistent lexical scope: a linked frame that never
// mutates after construction, so entering a lambda or let body and
// coming back out costs nothing and keeps the outer chain intact.
type symScope struct {
	names map[string]int
}

func scopeBind(sc *symScope, name string) *symScope {
	next := &symScope{names: make(map[string]int, 1)}
	if sc != nil {
		for key, count := range sc.names {
			next.names[key] = count
		}
	}
	next.names[name]++
	return next
}

func scopeBound(sc *symScope, name string) bool {
	return sc != nil && sc.names[name] > 0
}

// symVisit is the one callback of the unified walker: every host-code
// symbol at a reference position arrives here, with the lexical scope of
// its position.
type symVisit struct {
	Node  *sexp.Node
	Scope *symScope
}

// symWalker is the repository's single lexical traversal: symbols.go,
// rename.go and the free-symbol scan all run on it. It honors lexical
// scope and the quote/quasiquote/gexp depth rules rename.go established:
//
//   - depth 0 is host code; only depth-0 symbols reach visit.
//   - a quote at depth 0 hides its datum; quasiquote raises depth and a
//     matching unquote lowers it, only inside quasiquote data.
//   - #~ enters gexp data (negative depth) from host code or quasiquote
//     data; #$ and #$@ ungexp back toward host code, only inside gexp data.
//
// Binding forms introduce their names where they are visible: the let
// family (named let included, Guile […] pairs parse identically), do,
// lambda/lambda*, case-lambda, guard, a match clause pattern and
// define-family procedure parameters. Bodies scan their immediate forms
// for internal defines first, the letrec-ish visibility the rename
// walker established.
type symWalker struct {
	visit func(*symVisit)
}

func (w *symWalker) walkScope(node *sexp.Node, sc *symScope) {
	w.walk(node, sc, 0)
}

func (w *symWalker) walk(node *sexp.Node, sc *symScope, depth int) {
	if node == nil {
		return
	}
	switch node.Kind {
	case sexp.Symbol:
		if depth == 0 {
			v := &symVisit{Node: node, Scope: sc}
			w.visit(v)
		}
	case sexp.Quote:
		w.walkQuote(node, sc, depth)
	case sexp.List:
		w.walkList(node, sc, depth)
	default:
		for _, child := range node.Children {
			w.walk(child, sc, depth)
		}
	}
}

// walkList dispatches binding forms at host depth. A vector or other
// prefixed list is data at depth 0 and walks only inside quasiquote or
// gexp data; inside data everything walks plain. (quote x) and family
// are the same read macro as 'x, at every depth.
func (w *symWalker) walkList(node *sexp.Node, sc *symScope, depth int) {
	forms := node.Forms()
	if len(forms) == 0 {
		return
	}
	if node.Prefix != "" && depth == 0 {
		return
	}
	head := forms[0]
	if head.Kind != sexp.Symbol {
		for _, child := range node.Children {
			w.walk(child, sc, depth)
		}
		return
	}
	switch head.Text {
	case "quote", "quasiquote", "unquote", "unquote-splicing":
		if len(forms) == 2 {
			w.walkQuoteForm(forms[1], sc, depth, head.Text)
		}
		return
	}
	if depth != 0 {
		for _, child := range node.Children {
			w.walk(child, sc, depth)
		}
		return
	}
	switch head.Text {
	case "let", "let*":
		w.walkLet(forms, sc, false)
	case "letrec", "letrec*":
		w.walkLet(forms, sc, true)
	case "do":
		w.walkDo(forms, sc)
	case "lambda", "lambda*":
		if len(forms) >= 2 {
			w.walkBody(forms[2:], scopeBindTarget(sc, forms[1]))
		}
	case "case-lambda":
		for _, clause := range forms[1:] {
			cf := clause.Forms()
			if len(cf) >= 1 {
				w.walkBody(cf[1:], scopeBindTarget(sc, cf[0]))
			}
		}
	case "define", "define*", "define-public", "define-syntax":
		w.walkDefine(forms, sc)
	case "define-syntax-rule":
		if len(forms) >= 2 {
			w.walkBody(forms[2:], scopeBindTarget(sc, forms[1]))
		}
	case "guard":
		if len(forms) >= 2 {
			w.walkGuard(forms, sc)
		}
	case "match":
		if len(forms) >= 3 {
			w.walk(forms[1], sc, 0)
			for _, clause := range forms[2:] {
				cf := clause.Forms()
				if len(cf) >= 2 {
					w.walkBody(cf[1:], scopeBindPattern(sc, cf[0]))
				}
			}
		} else {
			for _, child := range node.Children {
				w.walk(child, sc, depth)
			}
		}
	default:
		for _, child := range node.Children {
			w.walk(child, sc, depth)
		}
	}
}

// walkDefine walks a define-family form: the target never reaches visit
// (it is not a reference), a procedure target binds its parameter names
// for the body, and the target name itself is bound inside the value the
// way rename.go established.
func (w *symWalker) walkDefine(forms []*sexp.Node, sc *symScope) {
	if len(forms) < 3 {
		for _, form := range forms[1:] {
			w.walk(form, sc, 0)
		}
		return
	}
	target := forms[1]
	if name, ok := defineTargetSymbol(target); ok {
		sc = scopeBind(sc, name)
	}
	if target.Kind == sexp.List {
		w.walkBody(forms[2:], scopeBindTarget(sc, target))
		return
	}
	w.walkBody(forms[2:], sc)
}

// walkGuard mirrors the rename walker exactly: the variable of
// (VAR clause…) is never walked (it is not a reference), the rest of the
// spec and the clauses see the binding and the body does not. The
// binding test uses the spec's first form verbatim, recursing into lists
// the way bindingHasName did.
func (w *symWalker) walkGuard(forms []*sexp.Node, sc *symScope) {
	clause := forms[1].Forms()
	inner := sc
	if len(clause) > 0 {
		inner = scopeBindTarget(sc, clause[0])
		w.walkAll(clause[1:], inner)
	}
	w.walkBody(forms[2:], sc)
}

// walkAll walks forms in order at host depth.
func (w *symWalker) walkAll(forms []*sexp.Node, sc *symScope) {
	for _, form := range forms {
		w.walk(form, sc, 0)
	}
}

// walkLet walks the let family exactly the way the rename walker does:
// the initializers run first in the initializer scope (outer for let,
// accumulating for let*, the bindings themselves for letrec/letrec*) and
// only then do all names scope the body at once. A plain let's named-loop
// symbol is a body binding only.
func (w *symWalker) walkLet(forms []*sexp.Node, sc *symScope, recursive bool) {
	kind := forms[0].Text
	i := 1
	loop := ""
	if kind == "let" && len(forms) > 2 && forms[1].Kind == sexp.Symbol {
		loop = forms[1].Text
		i = 2
	}
	if len(forms) <= i {
		return
	}
	pairs := letPairs(forms[i])
	init := sc
	body := sc
	if loop != "" {
		body = scopeBind(body, loop)
	}
	if recursive {
		for _, pair := range pairs {
			if name := letPairName(pair); name != "" {
				init = scopeBind(init, name)
			}
		}
		body = init
	}
	for _, pair := range pairs {
		pf := pair.Forms()
		if len(pf) >= 2 {
			w.walk(pf[1], init, 0)
		}
		name := letPairName(pair)
		if name == "" {
			continue
		}
		if kind == "let*" {
			init = scopeBind(init, name)
		}
		body = scopeBind(body, name)
	}
	w.walkBody(forms[i+1:], body)
}

// walkDo mirrors the rename walker: initializers are outer-scope code,
// a step expression is body-scope code, then every bound variable scopes
// the test, the result and the body.
func (w *symWalker) walkDo(forms []*sexp.Node, sc *symScope) {
	if len(forms) < 2 {
		return
	}
	pairs := letPairs(forms[1])
	body := sc
	for _, pair := range pairs {
		if name := letPairName(pair); name != "" {
			body = scopeBind(body, name)
		}
	}
	for _, pair := range pairs {
		pf := pair.Forms()
		if len(pf) >= 2 {
			w.walk(pf[1], sc, 0)
			for _, step := range pf[2:] {
				w.walk(step, body, 0)
			}
		}
	}
	for _, form := range forms[2:] {
		w.walk(form, body, 0)
	}
}

// walkBody scans the immediate forms for internal defines before walking
// them, replicating the rename walker's letrec-ish visibility. The scan
// is shallow: a nested lambda's own scan handles its body.
func (w *symWalker) walkBody(forms []*sexp.Node, sc *symScope) {
	for _, form := range forms {
		children := form.Forms()
		if len(children) < 2 || !isDefineHead(children[0]) {
			continue
		}
		if name, ok := defineTargetSymbol(children[1]); ok {
			sc = scopeBind(sc, name)
		}
	}
	for _, form := range forms {
		w.walk(form, sc, 0)
	}
}

// walkQuote applies the depth transitions rename.go established. A quote
// at depth 0 hides its datum entirely; the quote family prefixes raise
// or lower the nesting depth inside quasiquote or gexp data.
func (w *symWalker) walkQuote(node *sexp.Node, sc *symScope, depth int) {
	if len(node.Children) == 0 {
		return
	}
	child := node.Children[0]
	switch node.Prefix {
	case "'", "quote":
		if depth == 0 {
			return
		}
	case "`", "quasiquote":
		if depth >= 0 {
			depth++
		}
	case ",", ",@", "unquote", "unquote-splicing":
		if depth > 0 {
			depth--
		}
	case "#~":
		if depth <= 0 {
			depth--
		}
	case "#$", "#$@":
		if depth < 0 {
			depth++
		}
	default:
		return
	}
	w.walk(child, sc, depth)
}

// walkQuoteForm applies the depth rule of a quote-family head spelled
// out as a form, (quote x) for 'x.
func (w *symWalker) walkQuoteForm(arg *sexp.Node, sc *symScope, depth int, head string) {
	switch head {
	case "quote":
		if depth == 0 {
			return
		}
	case "quasiquote":
		if depth >= 0 {
			depth++
		}
	case "unquote", "unquote-splicing":
		if depth > 0 {
			depth--
		}
	default:
		return
	}
	w.walk(arg, sc, depth)
}

// --- binding-shape helpers shared by the walker, the index and the
// query methods: the single implementation of what counts as a binding.

func isDefineHead(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.Symbol {
		return false
	}
	switch n.Text {
	case "define", "define*", "define-public", "define-syntax", "define-syntax-rule":
		return true
	}
	return false
}

// defineTargetSymbol is the symbol a define target names: the symbol
// itself, or the first symbol of a procedure target list.
func defineTargetSymbol(n *sexp.Node) (string, bool) {
	if n == nil {
		return "", false
	}
	if n.Kind == sexp.Symbol {
		return n.Text, true
	}
	if n.Kind == sexp.List && n.Prefix == "" {
		if forms := n.Forms(); len(forms) > 0 && forms[0].Kind == sexp.Symbol {
			return forms[0].Text, true
		}
	}
	return "", false
}

// scopeBindTarget binds every symbol of a binding target: a plain
// symbol, or every symbol inside a parameter list including the names
// behind #:optional/#:key default wrappers. Keywords are not names.
func scopeBindTarget(sc *symScope, n *sexp.Node) *symScope {
	if n == nil {
		return sc
	}
	if n.Kind == sexp.Symbol {
		if strings.HasPrefix(n.Text, "#:") {
			return sc
		}
		return scopeBind(sc, n.Text)
	}
	if n.Kind != sexp.List {
		return sc
	}
	for _, form := range n.Forms() {
		sc = scopeBindTarget(sc, form)
	}
	return sc
}

// scopeBindPattern binds the variables of a basic match pattern: symbols
// other than the wildcard and ellipsis, recursing into subpatterns.
func scopeBindPattern(sc *symScope, n *sexp.Node) *symScope {
	if n == nil {
		return sc
	}
	if n.Kind == sexp.Symbol {
		switch n.Text {
		case "_", "...":
			return sc
		}
		if strings.HasPrefix(n.Text, "#:") {
			return sc
		}
		return scopeBind(sc, n.Text)
	}
	if n.Kind != sexp.List {
		return sc
	}
	for _, form := range n.Forms() {
		sc = scopeBindPattern(sc, form)
	}
	return sc
}

// letPairs returns the (NAME EXPR…) pairs of a binding list. Guile […]
// pairs parse as List nodes exactly like (…), so both shapes land here.
func letPairs(n *sexp.Node) []*sexp.Node {
	if n == nil || n.Kind != sexp.List {
		return nil
	}
	var pairs []*sexp.Node
	for _, form := range n.Forms() {
		if form.Kind == sexp.List {
			pairs = append(pairs, form)
		}
	}
	return pairs
}

func letPairName(pair *sexp.Node) string {
	forms := pair.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
		return ""
	}
	return forms[0].Text
}

// --- persistent symbol index

// symbolIndex holds every top-level definition of the loaded files and
// every reference site that resolves to one of them.
type symbolIndex struct {
	// defs[name] is the define sites in file-walk and document order.
	defs map[string][]SymbolInfo
	// refs[name] is the reference sites in file-walk and document order.
	refs map[string][]SymbolRef
	// fileOrder maps a file to its LoadOrder position for sorting.
	fileOrder map[string]int
}

// indexDefines builds m.defines (variable sites, the collection
// resolution input) and m.symbols (the full definition and reference
// index) in the same pass.
func indexDefines(m *Model) {
	m.defines = make(map[string][]defineSite)
	m.symbols = buildSymbolIndex(m)
}

func buildSymbolIndex(m *Model) *symbolIndex {
	index := &symbolIndex{
		defs:      make(map[string][]SymbolInfo),
		refs:      make(map[string][]SymbolRef),
		fileOrder: make(map[string]int),
	}
	for i, rel := range m.LoadOrder {
		index.fileOrder[rel] = i
	}
	files := append([]string(nil), m.LoadOrder...)
	var extra []string
	for rel := range m.Files {
		if _, ok := index.fileOrder[rel]; !ok {
			extra = append(extra, rel)
		}
	}
	sort.Strings(extra)
	files = append(files, extra...)

	for _, rel := range files {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		for _, form := range f.Src.Root.Forms() {
			index.indexTopDefine(f, form)
			if name, value := form.VariableDefinition(); value != nil {
				m.defines[name.Text] = append(m.defines[name.Text], defineSite{file: rel, name: name.Text, value: value})
			}
		}
	}
	for _, rel := range files {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		index.indexFileRefs(f)
	}
	return index
}

// indexTopDefine classifies one top-level form: variable, procedure or
// syntax. A variable define whose target is a symbol also feeds
// m.defines (the caller records it): a procedure target names no value a
// collection reference could stand for.
func (ix *symbolIndex) indexTopDefine(f *File, form *sexp.Node) {
	forms := form.Forms()
	if len(forms) < 2 || !isDefineHead(forms[0]) {
		return
	}
	head := forms[0].Text
	target := forms[1]
	name, ok := defineTargetSymbol(target)
	if !ok {
		return
	}
	kind := SymbolVariable
	switch {
	case head == "define-syntax" || head == "define-syntax-rule":
		kind = SymbolSyntax
	case target.Kind == sexp.List:
		kind = SymbolProcedure
	}
	line, _ := f.Src.LineCol(form.Start)
	endLine, _ := f.Src.LineCol(form.End)
	start := form.Start
	if docs := f.Src.Root.LeadingComments(form, nil); len(docs) > 0 {
		start = docs[0].Start
	}
	info := SymbolInfo{
		Name:    name,
		Kind:    kind,
		File:    f.Path,
		Line:    line,
		EndLine: endLine,
		Start:   form.Start,
		End:     form.End,
		Snippet: strings.TrimRight(string(f.Data[start:form.End]), "\n") + "\n",
	}
	if kind == SymbolProcedure {
		info.Params = procedureParams(target)
	}
	ix.defs[name] = append(ix.defs[name], info)
}

// procedureParams extracts the parameter names of a procedure define
// target: positional symbols plus the names behind #:optional and #:key
// default wrappers; keywords, the dot and literals are skipped.
func procedureParams(target *sexp.Node) []string {
	if target == nil || target.Kind != sexp.List {
		return nil
	}
	var params []string
	for _, form := range target.Forms()[1:] {
		switch {
		case form.Kind == sexp.Symbol:
			if strings.HasPrefix(form.Text, "#:") || form.Text == "." {
				continue
			}
			params = append(params, form.Text)
		case form.Kind == sexp.List:
			if inner := form.Forms(); len(inner) > 0 && inner[0].Kind == sexp.Symbol {
				params = append(params, inner[0].Text)
			}
		}
	}
	return params
}

// indexFileRefs walks one file with the unified walker and records every
// depth-0 symbol occurrence that is free (not bound by any enclosing
// local scope) and resolves to a top-level define of the repository. The
// enclosing top-level define becomes the reference context.
func (ix *symbolIndex) indexFileRefs(f *File) {
	for _, form := range f.Src.Root.Forms() {
		context := ""
		if name, ok := form.DefineName(); ok {
			context = name
		} else if isDefineHead(firstForm(form)) {
			if name, ok := defineTargetSymbol(secondForm(form)); ok {
				context = name
			}
		}
		walker := &symWalker{visit: func(v *symVisit) {
			name := v.Node.Text
			if strings.HasPrefix(name, "#:") || scopeBound(v.Scope, name) {
				return
			}
			if len(ix.defs[name]) == 0 {
				return
			}
			line, col := f.Src.LineCol(v.Node.Start)
			ix.refs[name] = append(ix.refs[name], SymbolRef{
				File:    f.Path,
				Line:    line,
				Col:     col,
				Start:   v.Node.Start,
				End:     v.Node.End,
				Context: context,
			})
		}}
		walker.walkScope(form, nil)
	}
}

func firstForm(n *sexp.Node) *sexp.Node {
	forms := n.Forms()
	if len(forms) == 0 {
		return nil
	}
	return forms[0]
}

func secondForm(n *sexp.Node) *sexp.Node {
	forms := n.Forms()
	if len(forms) < 2 {
		return nil
	}
	return forms[1]
}

// resolveSite is Resolve with the defining file: a define in file wins,
// otherwise the last define of the load order does.
func (m *Model) resolveSite(file, symbol string) (defineSite, bool) {
	if m == nil || symbol == "" {
		return defineSite{}, false
	}
	sites := m.defines[symbol]
	var local defineSite
	ok := false
	for _, site := range sites {
		if site.file == file {
			local = site
			ok = true
		}
	}
	if ok {
		return local, true
	}
	if len(sites) == 0 {
		return defineSite{}, false
	}
	return sites[len(sites)-1], true
}

func (m *Model) resolve(file, symbol string) *sexp.Node {
	site, ok := m.resolveSite(file, symbol)
	if !ok {
		return nil
	}
	return site.value
}

// --- query and local-edit methods

// lookupSymbol prefers a define in the querying file, then the last
// define of the load order.
func (m *Model) lookupSymbol(file, name string) (SymbolInfo, bool) {
	if m == nil || m.symbols == nil || name == "" {
		return SymbolInfo{}, false
	}
	sites := m.symbols.defs[name]
	for _, site := range sites {
		if site.File == file {
			return site, true
		}
	}
	if len(sites) == 0 {
		return SymbolInfo{}, false
	}
	return sites[len(sites)-1], true
}

func (m *Model) symbolReferences(name string) []SymbolRef {
	if m == nil || m.symbols == nil {
		return nil
	}
	refs := append([]SymbolRef(nil), m.symbols.refs[name]...)
	sortSymbolRefs(refs, m.symbols.fileOrder)
	return refs
}

// sortSymbolRefs orders by LoadOrder position, then source offset. The
// index already appends in that order, so the sort is a no-op unless
// files outside the load order contributed.
func sortSymbolRefs(refs []SymbolRef, order map[string]int) {
	rank := func(file string) int {
		if i, ok := order[file]; ok {
			return i
		}
		return len(order) + 1
	}
	sort.SliceStable(refs, func(i, j int) bool {
		ri, rj := rank(refs[i].File), rank(refs[j].File)
		if ri != rj {
			return ri < rj
		}
		return refs[i].Start < refs[j].Start
	})
}

// localBindingsAt walks file for binder forms enclosing offset and
// collects the visible (NAME EXPR) pairs, innermost scope first. let
// bindings are visible in the body only, let* additionally in the
// initializers of later pairs, letrec/letrec* in their own initializer.
func (m *Model) localBindingsAt(file string, offset int) []SymbolInfo {
	f := m.Files[file]
	if f == nil || f.Src == nil || offset < 0 || offset > len(f.Data) {
		return nil
	}
	var chain []binderInfo
	var find func(n *sexp.Node, scope string)
	find = func(n *sexp.Node, scope string) {
		if n == nil || n.Kind != sexp.List || offset < n.Start || offset >= n.End {
			return
		}
		forms := n.Forms()
		if len(forms) > 0 && forms[0].Kind == sexp.Symbol {
			switch forms[0].Text {
			case "let", "let*", "letrec", "letrec*":
				if info, ok := localBinderInfo(f, forms, offset, scope); ok {
					chain = append(chain, info)
				}
			}
		}
		for _, child := range n.Forms() {
			find(child, scope)
		}
	}
	for _, form := range f.Src.Root.Forms() {
		scope := ""
		if name, ok := form.DefineName(); ok {
			scope = name
		} else if isDefineHead(firstForm(form)) {
			if name, ok := defineTargetSymbol(secondForm(form)); ok {
				scope = name
			}
		}
		find(form, scope)
	}
	// The chain was collected outermost-in; the contract reads innermost first.
	var out []SymbolInfo
	for i := len(chain) - 1; i >= 0; i-- {
		out = append(out, chain[i].bindings...)
	}
	return out
}

// binderInfo is one enclosing binder form's visible bindings.
type binderInfo struct {
	bindings []SymbolInfo
}

// localBinderInfo reads one enclosing let-family form at offset and
// returns the pairs whose visibility covers it.
func localBinderInfo(f *File, forms []*sexp.Node, offset int, outerScope string) (binderInfo, bool) {
	i := 1
	loop := ""
	if len(forms) > 2 && forms[1].Kind == sexp.Symbol {
		loop = forms[1].Text
		i = 2
	}
	if len(forms) <= i {
		return binderInfo{}, false
	}
	bindingsNode := forms[i]
	pairs := letPairs(bindingsNode)
	if len(pairs) == 0 {
		return binderInfo{}, false
	}
	kind := forms[0].Text
	recursive := kind == "letrec" || kind == "letrec*"
	star := kind == "let*"

	inBody := offset >= bindingsNode.End
	initIndex := -1
	if !inBody {
		for pi, pair := range pairs {
			pf := pair.Forms()
			if len(pf) >= 2 && offset >= pf[1].Start && offset < pf[1].End {
				initIndex = pi
				break
			}
		}
	}

	var visible []*sexp.Node
	switch {
	case inBody || recursive:
		visible = pairs
	case star && initIndex >= 0:
		visible = pairs[:initIndex]
	}
	info := binderInfo{}
	if loop != "" {
		line, _ := f.Src.LineCol(forms[1].Start)
		endLine, _ := f.Src.LineCol(forms[1].End)
		info.bindings = append(info.bindings, SymbolInfo{
			Name:       loop,
			Kind:       SymbolLocal,
			File:       f.Path,
			Line:       line,
			EndLine:    endLine,
			Start:      forms[1].Start,
			End:        forms[1].End,
			Snippet:    loop,
			LocalScope: outerScope,
		})
	}
	// Within one form a later pair shadows an earlier one: reversed order.
	for vi := len(visible) - 1; vi >= 0; vi-- {
		pair := visible[vi]
		pf := pair.Forms()
		if len(pf) == 0 || pf[0].Kind != sexp.Symbol {
			continue
		}
		line, _ := f.Src.LineCol(pair.Start)
		endLine, _ := f.Src.LineCol(pair.End)
		info.bindings = append(info.bindings, SymbolInfo{
			Name:       pf[0].Text,
			Kind:       SymbolLocal,
			File:       f.Path,
			Line:       line,
			EndLine:    endLine,
			Start:      pair.Start,
			End:        pair.End,
			Snippet:    strings.TrimSpace(string(f.Data[pair.Start:pair.End])),
			LocalScope: outerScope,
		})
	}
	return info, true
}

// symbolsInNode walks host-code symbol occurrences inside n (including
// ,unquote and #$ungexp re-entries) and resolves each through the local
// bindings enclosing it in file, then the repository defines. Symbols an
// inner binding of n shadows never arrive; the first occurrence wins the
// dedupe.
func (m *Model) symbolsInNode(file string, n *sexp.Node) []SymbolInfo {
	if n == nil {
		return nil
	}
	var out []SymbolInfo
	seen := make(map[string]bool)
	walker := &symWalker{visit: func(v *symVisit) {
		name := v.Node.Text
		if strings.HasPrefix(name, "#:") || scopeBound(v.Scope, name) || seen[name] {
			return
		}
		if info, ok := resolveLocalAt(m, file, v.Node.Start, name); ok {
			seen[name] = true
			out = append(out, info)
			return
		}
		if info, ok := m.lookupSymbol(file, name); ok {
			seen[name] = true
			out = append(out, info)
		}
	}}
	walker.walkScope(n, nil)
	return out
}

// resolveLocalAt is the innermost visible local binding of name at
// offset in file. LocalBindingsAt already orders innermost first.
func resolveLocalAt(m *Model, file string, offset int, name string) (SymbolInfo, bool) {
	for _, binding := range m.localBindingsAt(file, offset) {
		if binding.Name == name {
			return binding, true
		}
	}
	return SymbolInfo{}, false
}

// replaceLocalBinding rewrites exactly the [start:end] byte range, which
// must be one (NAME EXPR…) pair of a let/let*/letrec/letrec* binding
// list. The replacement must parse as exactly one form of the same shape
// with the same name; anything else is a validation failure and no
// change leaves the model.
func (m *Model) replaceLocalBinding(file string, start, end int, text string) ([]Change, error) {
	f := m.Files[file]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s 未加载: %w", file, errs.ErrNotFound)
	}
	if start < 0 || end > len(f.Data) || start >= end {
		return nil, fmt.Errorf("区间 [%d:%d] 不在文件内: %w", start, end, errs.ErrValidation)
	}
	name, err := localPairNameAt(f, start, end)
	if err != nil {
		return nil, err
	}
	if strings.TrimSpace(text) == "" {
		return nil, fmt.Errorf("片段为空: %w", errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return nil, fmt.Errorf("片段无法解析（括号或引号不平衡）: %v: %w", err, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return nil, fmt.Errorf("绑定片段必须恰好一个 form（当前 %d 个）: %w", len(forms), errs.ErrValidation)
	}
	pf := forms[0].Forms()
	if forms[0].Kind != sexp.List || len(pf) < 2 || pf[0].Kind != sexp.Symbol {
		return nil, fmt.Errorf("绑定片段需要形如 (名称 表达式) 的绑定对: %w", errs.ErrValidation)
	}
	if pf[0].Text != name {
		return nil, fmt.Errorf("绑定名 %q 与原绑定 %q 不同，改名走重命名: %w", pf[0].Text, name, errs.ErrValidation)
	}
	data := sexp.Replace(f.Data, start, end, []byte(text))
	summary := fmt.Sprintf("更新 %s 的局部绑定 %s", file, name)
	change, err := m.change(file, data, summary, "symbols")
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// localPairNameAt verifies [start:end] is exactly one binding pair of a
// let-family binding list and returns its name.
func localPairNameAt(f *File, start, end int) (string, error) {
	mismatch := func() error {
		return fmt.Errorf("区间 [%d:%d] 不是 let/let*/letrec/letrec* 的绑定对: %w", start, end, errs.ErrUnsupportedShape)
	}
	found := findNodeSpan(f.Src.Root, start, end)
	if found == nil || found.Kind != sexp.List {
		return "", mismatch()
	}
	pf := found.Forms()
	if len(pf) < 2 || pf[0].Kind != sexp.Symbol {
		return "", mismatch()
	}
	parent := findParentForm(f.Src.Root, found)
	if parent == nil {
		return "", mismatch()
	}
	grand := findParentForm(f.Src.Root, parent)
	if grand == nil {
		return "", mismatch()
	}
	gf := grand.Forms()
	if len(gf) == 0 || gf[0].Kind != sexp.Symbol {
		return "", mismatch()
	}
	switch gf[0].Text {
	case "let", "let*", "letrec", "letrec*":
	default:
		return "", mismatch()
	}
	bindingsIdx := 1
	if len(gf) > 2 && gf[1].Kind == sexp.Symbol {
		bindingsIdx = 2
	}
	if len(gf) <= bindingsIdx || gf[bindingsIdx] != parent {
		return "", mismatch()
	}
	return pf[0].Text, nil
}

// findNodeSpan is the deepest node occupying exactly [start:end).
func findNodeSpan(root *sexp.Node, start, end int) *sexp.Node {
	var found *sexp.Node
	var find func(n *sexp.Node)
	find = func(n *sexp.Node) {
		if n == nil || found != nil {
			return
		}
		if n.Start == start && n.End == end {
			found = n
			return
		}
		for _, child := range n.Children {
			if child.Start <= start && child.End >= end {
				find(child)
			}
		}
	}
	find(root)
	return found
}

// findParentForm returns the innermost node whose Forms() contain child.
func findParentForm(root, child *sexp.Node) *sexp.Node {
	var parent *sexp.Node
	var find func(n *sexp.Node)
	find = func(n *sexp.Node) {
		if n == nil || parent != nil {
			return
		}
		for _, form := range n.Forms() {
			if form == child {
				parent = n
				return
			}
			if form.Start <= child.Start && form.End >= child.End {
				find(form)
			}
		}
	}
	find(root)
	return parent
}

// --- free symbols

// schemeCoreSymbols are the special forms, macros and core procedures a
// snippet can use without any module import; they are not free symbols
// for the use-modules diagnostic.
var schemeCoreSymbols = map[string]bool{
	"define": true, "define*": true, "define-public": true, "define-syntax": true, "define-syntax-rule": true,
	"let": true, "let*": true, "letrec": true, "letrec*": true, "lambda": true, "lambda*": true,
	"if": true, "cond": true, "case": true, "and": true, "or": true, "begin": true, "set!": true,
	"when": true, "unless": true, "quote": true, "quasiquote": true, "unquote": true, "unquote-splicing": true,
	"do": true, "guard": true, "match": true, "case-lambda": true, "else": true, "=>": true,
	"list": true, "append": true, "cons": true, "cons*": true, "car": true, "cdr": true,
	"map": true, "filter": true, "for-each": true, "apply": true, "fold": true, "reverse": true, "length": true,
	"string-append": true, "string=?": true, "symbol->string": true, "string->symbol": true,
	"number->string": true, "not": true, "eq?": true, "eqv?": true, "equal?": true, "zero?": true,
	"null?": true, "pair?": true, "list?": true, "display": true, "newline": true,
	"+": true, "-": true, "*": true, "/": true, "=": true, "<": true, ">": true, "<=": true, ">=": true,
	"assoc": true, "member": true, "format": true, "values": true,
	"let-values": true, "receive": true, "parameterize": true, "dynamic-wind": true, "catch": true, "throw": true,
	"use-modules": true, "define-module": true, "load": true,
}

// freeSymbols parses text and returns the deduplicated names of
// host-code symbols bound neither inside the snippet nor by the core
// Scheme environment. A snippet that does not parse yields nil: the
// diagnostic this feeds has nothing to say about broken text.
func freeSymbols(text string) []string {
	if strings.TrimSpace(text) == "" {
		return nil
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return nil
	}
	var out []string
	seen := make(map[string]bool)
	walker := &symWalker{visit: func(v *symVisit) {
		name := v.Node.Text
		if strings.HasPrefix(name, "#:") || scopeBound(v.Scope, name) || seen[name] || schemeCoreSymbols[name] {
			return
		}
		seen[name] = true
		out = append(out, name)
	}}
	for _, form := range src.Root.Forms() {
		walker.walkScope(form, nil)
	}
	return out
}
