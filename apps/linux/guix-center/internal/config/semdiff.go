// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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
		olds, news = semCancelAlike(olds, news)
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

// semCancelAlike takes out of both sides the instances that are alike,
// each side keeping the order of the rest: among several instances of
// one name, adding or removing one must not pair every later instance
// with its neighbor and report them all as changed.
func semCancelAlike(olds, news []semFact) (restOld, restNew []semFact) {
	open := map[string]int{}
	for _, f := range news {
		open[f.norm]++
	}
	for _, f := range olds {
		if open[f.norm] > 0 {
			open[f.norm]--
			continue
		}
		restOld = append(restOld, f)
	}
	// What is left in open is the number of unmatched new instances of
	// each shape.
	for _, f := range news {
		if open[f.norm] > 0 {
			open[f.norm]--
			restNew = append(restNew, f)
		}
	}
	return restOld, restNew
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
		if len(forms) < 3 {
			return nil
		}
		// 一个实例的身份是它的名字，不是它挂载的服务类型：(simple-service
		// 'a shepherd-root-service-type …) 与 (simple-service 'b …) 是两个
		// 服务。名字取不出的实例退回用类型。
		key := semName(forms[1])
		if key == "" {
			if forms[2].Kind != sexp.Symbol {
				return nil
			}
			key = forms[2].Text
		}
		return []semFact{{kind: SemService, key: key, norm: semNorm(n), carrier: carrier}}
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

// semName is the name an instance is given by: the symbol a quote
// carries, a bare symbol, or a string's value. "" when it is none of
// these.
func semName(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	switch n.Kind {
	case sexp.Symbol:
		return n.Text
	case sexp.Quote:
		if quoted := n.Forms(); len(quoted) == 1 && quoted[0].Kind == sexp.Symbol {
			return quoted[0].Text
		}
	case sexp.String:
		name, _ := n.Value()
		return name
	}
	return ""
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

// SemDetailLine is one rendered line of the leaf-level structural diff.
// Sign tells the GUI how the line may be colored: '+' is an addition,
// '-' a removal, anything else shared context or an in-place change.
type SemDetailLine struct {
	Text string
	Sign rune
}

// semDetailBudget caps one entry's detail: beyond it the structure
// would turn back into the wall of text this display exists to avoid.
const semDetailBudget = 64

// semDetailFlat is the widest one-line rendering of a changed form.
const semDetailFlat = 100

// SemDetailLines renders e at the leaf level instead of whole-form:
// the two trees are aligned element by element, unchanged parts are
// elided with … and only the changed atoms appear, in place. Small
// forms render as one inline line with the change inside, large forms
// show just the spine down to every change. Added and removed entries
// print their form signed, so the shape stays visible. The bool
// reports truncation by the line budget.
func SemDetailLines(e SemEntry) ([]SemDetailLine, bool) {
	d := semDetailer{budget: semDetailBudget}
	switch e.Change {
	case SemAdded:
		if n := semParseOne(e.New); n != nil {
			d.renderSigned(n, 0, '+')
			return d.lines, d.overflow > 0
		}
	case SemRemoved:
		if o := semParseOne(e.Old); o != nil {
			d.renderSigned(o, 0, '-')
			return d.lines, d.overflow > 0
		}
	case SemChanged:
		o, n := semParseOne(e.Old), semParseOne(e.New)
		if o != nil && n != nil {
			d.renderChange(o, n, 0)
			if len(d.lines) > 0 {
				return d.lines, d.overflow > 0
			}
		}
	}
	// 解析失败或形状意外时退化为整行箭头，与旧的展示等价。
	lines := []SemDetailLine{}
	if e.Old != "" {
		lines = append(lines, SemDetailLine{Text: semClipRunes(e.Old, semDetailFlat), Sign: '-'})
	}
	if e.New != "" {
		lines = append(lines, SemDetailLine{Text: semClipRunes(e.New, semDetailFlat), Sign: '+'})
	}
	return lines, false
}

// semParseOne parses one normalized form; whitespace around it is
// trivia, anything beyond the first form is ignored.
func semParseOne(text string) *sexp.Node {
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

// semDetailer carries the emission state of one entry's rendering:
// the lines so far, the remaining budget and the count of element
// positions the budget cut off.
type semDetailer struct {
	lines    []SemDetailLine
	budget   int
	overflow int
}

// emit appends one line; the budget spent turns content into the
// overflow count instead.
func (d *semDetailer) emit(indent int, sign rune, text string) {
	if len(d.lines) >= d.budget {
		d.overflow++
		return
	}
	d.lines = append(d.lines, SemDetailLine{Text: strings.Repeat(" ", indent) + text, Sign: sign})
}

// closeLast appends closing parens to the last line the list itself
// opened; an empty list body leaves the parens on the opening line.
func (d *semDetailer) closeLast(parens int) {
	if len(d.lines) == 0 {
		return
	}
	last := &d.lines[len(d.lines)-1]
	last.Text += strings.Repeat(")", parens)
}

// renderChange renders the difference of two nodes in place: equal
// atoms are the caller's context, differing atoms one arrow line,
// lists a recursive spine down to the changed leaves. Nodes of
// incompatible shape print as removal plus addition.
func (d *semDetailer) renderChange(o, n *sexp.Node, indent int) {
	if semNorm(o) == semNorm(n) {
		return
	}
	oElems, oPrefix, oList := semListish(o)
	nElems, nPrefix, nList := semListish(n)
	switch {
	case oList && nList && oPrefix == nPrefix && semHeadNorm(oElems) == semHeadNorm(nElems):
		if flat, ok := semFlatPair(o, n); ok {
			d.emit(indent, '~', flat)
			return
		}
		d.renderListChange(oElems, nElems, oPrefix, indent)
	case !oList && !nList:
		d.emit(indent, '~', semClipRunes(semNorm(o), semDetailFlat)+" → "+semClipRunes(semNorm(n), semDetailFlat))
	default:
		d.renderSigned(o, indent, '-')
		d.renderSigned(n, indent, '+')
	}
}

// semFlatPair renders a changed pair inline, unchanged elements verbatim
// and the change inside, e.g. (openssh-configuration (port 22 → 2222)).
// It fails when the pairing is not element-for-element or the result
// outgrows the inline budget.
// SemInline 是一行内的紧凑变更表示，给折叠态的摘要行用。只取变更
// 行（符号非空格的）：整表扁平行即使单行也带全部未变更元素，折叠
// 行不能泄露它们。单行叶子内联 "(key old → new)"；多行与整体增删
// 返回空串，调用方只显示头行。
func SemInline(e SemEntry) string {
	lines, _ := SemDetailLines(e)
	var changed []SemDetailLine
	for _, l := range lines {
		if l.Sign != ' ' {
			changed = append(changed, l)
		}
	}
	if len(changed) == 1 {
		return changed[0].Text
	}
	return ""
}

func semFlatPair(o, n *sexp.Node) (string, bool) {
	var b strings.Builder
	if !writeSemFlat(&b, o, n) {
		return "", false
	}
	return b.String(), true
}

// writeSemFlat writes the flat rendering; over-budget output aborts
// early by the false result. The byte length is the budget's measure:
// it errs on the safe side for CJK values.
func writeSemFlat(b *strings.Builder, o, n *sexp.Node) bool {
	if semNorm(o) == semNorm(n) {
		writeSemNorm(b, o)
		return b.Len() <= semDetailFlat*2
	}
	oElems, oPrefix, oList := semListish(o)
	nElems, _, nList := semListish(n)
	if !oList || !nList || len(oElems) != len(nElems) || semHeadNorm(oElems) != semHeadNorm(nElems) {
		// 形状不同的改动一律写成原子级箭头；嵌套形状变化交给多行模式。
		if !oList && !nList {
			writeSemNorm(b, o)
			b.WriteString(" → ")
			writeSemNorm(b, n)
			return b.Len() <= semDetailFlat*2
		}
		return false
	}
	b.WriteString(oPrefix)
	b.WriteByte('(')
	for i := range oElems {
		if i > 0 {
			b.WriteByte(' ')
		}
		if !writeSemFlat(b, oElems[i], nElems[i]) {
			return false
		}
	}
	b.WriteByte(')')
	return b.Len() <= semDetailFlat*2
}

// renderListChange renders the spine of a changed list: leading
// unchanged atoms stay on the opening line, runs of unchanged elements
// collapse into one … and every change, addition and removal is one
// line of its own.
func (d *semDetailer) renderListChange(oElems, nElems []*sexp.Node, prefix string, indent int) {
	pairs := alignElements(oElems, nElems)
	opener := prefix + "("
	start := 0
	for start < len(pairs) {
		p := pairs[start]
		if p.o == nil || p.n == nil || semListishNode(p.o) || semListishNode(p.n) || semNorm(p.o) != semNorm(p.n) {
			break
		}
		if len(opener)+len(semNorm(p.o)) > semDetailFlat {
			break
		}
		if start > 0 {
			opener += " "
		}
		opener += semNorm(p.o)
		start++
	}
	before := len(d.lines)
	d.emit(indent, ' ', opener)
	pending := 0
	// 首个省略号并到开括号行；之后省略号各占一行。判断在 flush 时做：
	// 只有开括号行存在时才并，否则省略号会粘到中间的内容行上。
	flush := func() {
		if pending == 0 {
			return
		}
		if len(d.lines) == before+1 && len(d.lines) > 0 {
			last := &d.lines[len(d.lines)-1]
			last.Text += " …"
		} else {
			d.emit(indent+2, ' ', "…")
		}
		pending = 0
	}
	for _, p := range pairs[start:] {
		switch {
		case p.o != nil && p.n != nil && semNorm(p.o) == semNorm(p.n):
			pending++
		case p.o == nil:
			flush()
			d.renderSigned(p.n, indent+2, '+')
		case p.n == nil:
			flush()
			d.renderSigned(p.o, indent+2, '-')
		default:
			flush()
			d.renderChange(p.o, p.n, indent+2)
		}
	}
	flush()
	// 闭合括号并到本列表自己发出的最后一行；列表一行未发（预算耗尽）
	// 时不动别人的行。
	if len(d.lines) > before {
		d.closeLast(1)
	}
}

// renderSigned prints one added or removed subtree, every line signed.
// Small forms are one inline line; larger ones open up the same spine
// a changed list would, with the sign on every line.
func (d *semDetailer) renderSigned(n *sexp.Node, indent int, sign rune) {
	if elems, prefix, ok := semListish(n); ok {
		if flat, small := semFlatOne(n); small {
			d.emit(indent, sign, flat)
			return
		}
		d.renderListSigned(elems, prefix, indent, sign)
		return
	}
	d.emit(indent, sign, semClipRunes(semNorm(n), semDetailFlat))
}

// semFlatOne is the verbatim inline rendering of one form, bounded by
// the inline budget; vectors and quotes keep their prefixes.
func semFlatOne(n *sexp.Node) (string, bool) {
	s := semNorm(n)
	if len([]rune(s)) > semDetailFlat {
		return "", false
	}
	return s, true
}

func (d *semDetailer) renderListSigned(elems []*sexp.Node, prefix string, indent int, sign rune) {
	opener := prefix + "("
	start := 0
	for start < len(elems) && !semListishNode(elems[start]) {
		if len(opener)+len(semNorm(elems[start])) > semDetailFlat {
			break
		}
		if start > 0 {
			opener += " "
		}
		opener += semNorm(elems[start])
		start++
	}
	before := len(d.lines)
	d.emit(indent, sign, opener)
	// 原子连续段打包进共享行：新增与删除的表单里每个值都是信息，
	// 不能像变更对比那样省略；列表元素仍递归逐行。
	var pack strings.Builder
	flush := func() {
		if pack.Len() == 0 {
			return
		}
		d.emit(indent+2, sign, pack.String())
		pack.Reset()
	}
	for _, el := range elems[start:] {
		if semListishNode(el) {
			flush()
			d.renderSigned(el, indent+2, sign)
			continue
		}
		text := semClipRunes(semNorm(el), semDetailFlat)
		if pack.Len() > 0 && pack.Len()+len(text) > semDetailFlat {
			flush()
		}
		if pack.Len() > 0 {
			pack.WriteByte(' ')
		}
		pack.WriteString(text)
	}
	flush()
	if len(d.lines) > before {
		d.closeLast(1)
	}
}

// semElemPair matches one old element to one new element; a nil side is
// an addition or a removal.
type semElemPair struct {
	o, n *sexp.Node
}

// alignElements pairs the elements of two lists: structurally equal
// elements anchor the longest common subsequence, and the gaps between
// anchors pair positionally. A move reads as removal plus addition,
// which is what the edit literally is.
func alignElements(oElems, nElems []*sexp.Node) []semElemPair {
	oNorms := make([]string, len(oElems))
	for i, el := range oElems {
		oNorms[i] = semNorm(el)
	}
	nNorms := make([]string, len(nElems))
	for j, el := range nElems {
		nNorms[j] = semNorm(el)
	}
	// LCS 动态规划，两端一般不足百，O(n²) 足够。
	rows, cols := len(oElems)+1, len(nElems)+1
	dp := make([]int, rows*cols)
	at := func(i, j int) *int { return &dp[i*cols+j] }
	for i := len(oElems) - 1; i >= 0; i-- {
		for j := len(nElems) - 1; j >= 0; j-- {
			switch {
			case oNorms[i] == nNorms[j]:
				*at(i, j) = *at(i+1, j+1) + 1
			case *at(i+1, j) >= *at(i, j+1):
				*at(i, j) = *at(i+1, j)
			default:
				*at(i, j) = *at(i, j+1)
			}
		}
	}
	type anchor struct{ i, j int }
	var anchors []anchor
	for i, j := 0, 0; i < len(oElems) && j < len(nElems); {
		switch {
		case oNorms[i] == nNorms[j]:
			anchors = append(anchors, anchor{i, j})
			i, j = i+1, j+1
		case *at(i+1, j) >= *at(i, j+1):
			i++
		default:
			j++
		}
	}
	// 缺口是相邻锚点之间的区间，里面不会有锚点，未匹配的元素按
	// 下标顺序配对，多余的留在单侧。
	pairInGap := func(oi, oj, ni, nj int) []semElemPair {
		var out []semElemPair
		var freeO, freeN []int
		for i := oi; i < oj; i++ {
			freeO = append(freeO, i)
		}
		for j := ni; j < nj; j++ {
			freeN = append(freeN, j)
		}
		for k := 0; k < len(freeO) || k < len(freeN); k++ {
			var p semElemPair
			if k < len(freeO) {
				p.o = oElems[freeO[k]]
			}
			if k < len(freeN) {
				p.n = nElems[freeN[k]]
			}
			out = append(out, p)
		}
		return out
	}
	var pairs []semElemPair
	prevO, prevN := 0, 0
	for _, a := range anchors {
		pairs = append(pairs, pairInGap(prevO, a.i, prevN, a.j)...)
		pairs = append(pairs, semElemPair{o: oElems[a.i], n: nElems[a.j]})
		prevO, prevN = a.i+1, a.j+1
	}
	pairs = append(pairs, pairInGap(prevO, len(oElems), prevN, len(nElems))...)
	return pairs
}

// semListish unwraps one node to the elements of its list: a plain list
// or a quote of one, the prefix included. Quoted atoms are atoms.
func semListish(n *sexp.Node) (elems []*sexp.Node, prefix string, ok bool) {
	switch n.Kind {
	case sexp.List:
		return n.Forms(), n.Prefix, true
	case sexp.Quote:
		forms := n.Forms()
		if len(forms) == 1 && forms[0].Kind == sexp.List {
			return forms[0].Forms(), n.Prefix + forms[0].Prefix, true
		}
	}
	return nil, "", false
}

// semListishNode reports whether the node opens as a list for the
// structural walk, the same condition semListish uses.
func semListishNode(n *sexp.Node) bool {
	_, _, ok := semListish(n)
	return ok
}

// semHeadNorm is the normalized head symbol of a list's elements, "" when
// there is none or the form does not start with one. Only symbol heads
// mark a constructor: two listish nodes of different constructors render
// as a replacement rather than a fake in-place edit. Data structures
// (pairs, alists) start with their content, which may itself be the
// change, so they always compare element by element.
func semHeadNorm(elems []*sexp.Node) string {
	if len(elems) == 0 || elems[0].Kind != sexp.Symbol {
		return ""
	}
	return semNorm(elems[0])
}

// semClipRunes shortens s to limit runes with an ellipsis, rune-aware
// because configuration values carry CJK text.
func semClipRunes(s string, limit int) string {
	runes := []rune(s)
	if len(runes) <= limit {
		return s
	}
	return string(runes[:limit-1]) + "…"
}
