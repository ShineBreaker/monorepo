// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// format.go: a comment-preserving Scheme formatter ported from Guix's
// (guix read-print), the formatter behind 'guix style'. The method is
// syntax-level: the source is parsed into the node tree, whitespace and
// comments become first-class blanks inside the form sequence, and a
// width-aware printer decides all horizontal layout from declarative
// rules. Atoms are emitted byte-verbatim from the source rather than
// re-serialized, so quoting, escaping and dotted-pair style survive
// untouched; only whitespace layout is canonicalized. Comments keep
// their exact text and semicolon count, because the configuration
// documentation contract distinguishes ;; from ;;;.
//
// The control flow transliterates pretty-print-with-comments: special
// forms carry the number of lead arguments printed on the head line
// (Emacs' scheme-indent-function, minus one as in read-print), newline
// forms force a line break after the head, keywords keep their value on
// the same line by resetting the first-item flag, and sequences break
// before nested lists once the first element is out.

package sexp

import (
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// pform is one printable item: a form or a blank.
type pform struct {
	kind     pfkind
	text     string   // atom: verbatim source bytes; comment: verbatim without trailing newline
	sym      bool     // atom is a symbol (rather than string/number/char/bool)
	prefix   string   // list: "" "#" "#vu8"; quote: ' ` , ,@ #~ #$ #$@ $#
	bracket  byte     // list: '(' or '['
	children []*pform // list elements and blanks; quote: exactly one child
	height   int      // vspace: blank line count
	margin   bool     // comment: trailing on a code line
}

type pfkind uint8

const (
	pfAtom pfkind = iota
	pfList
	pfQuote
	pfComment
	pfVspace
)

// specialForms mirrors %special-forms of (guix read-print): the number is
// the count of lead arguments on the head line after read-print's minus
// one adjustment; entries with a context apply only when the innermost
// surrounding heads start with that prefix.
var specialForms = map[string][]struct {
	lead    int
	context []string
}{
	"begin":                        {{lead: 0}},
	"case":                         {{lead: 1}},
	"cond":                         {{lead: 0}},
	"lambda":                       {{lead: 1}},
	"lambda*":                      {{lead: 1}},
	"match-lambda":                 {{lead: 0}},
	"match-lambda*":                {{lead: 0}},
	"define":                       {{lead: 1}},
	"define*":                      {{lead: 1}},
	"define-public":                {{lead: 1}},
	"define*-public":               {{lead: 1}},
	"define-syntax":                {{lead: 1}},
	"define-syntax-rule":           {{lead: 1}},
	"define-module":                {{lead: 1}},
	"define-gexp-compiler":         {{lead: 1}},
	"define-record-type":           {{lead: 1}},
	"define-record-type*":          {{lead: 3}},
	"define-configuration":         {{lead: 1}},
	"package/inherit":              {{lead: 1}},
	"let":                          {{lead: 1}},
	"let*":                         {{lead: 1}},
	"letrec":                       {{lead: 1}},
	"letrec*":                      {{lead: 1}},
	"match":                        {{lead: 1}},
	"match-record":                 {{lead: 2}},
	"match-record-lambda":          {{lead: 1}},
	"when":                         {{lead: 1}},
	"unless":                       {{lead: 1}},
	"package":                      {{lead: 0}},
	"origin":                       {{lead: 0}},
	"channel":                      {{lead: 0}},
	"modify-inputs":                {{lead: 1}},
	"modify-phases":                {{lead: 1}},
	"add-after":                    {{lead: 2, context: []string{"modify-phases"}}},
	"add-before":                   {{lead: 2, context: []string{"modify-phases"}}},
	"replace":                      {{lead: 1, context: []string{"modify-phases"}}},
	"parameterize":                 {{lead: 1}},
	"substitute*":                  {{lead: 1}},
	"substitute-keyword-arguments": {{lead: 1}},
	"call-with-input-file":         {{lead: 1}},
	"call-with-output-file":        {{lead: 1}},
	"with-output-to-file":          {{lead: 1}},
	"with-input-from-file":         {{lead: 1}},
	"with-directory-excursion":     {{lead: 1}},
	"wrap-program":                 {{lead: 1}},
	"wrap-script":                  {{lead: 1}},
	"operating-system":             {{lead: 0}},
	"bootloader-configuration":     {{lead: 0}},
	"mapped-device":                {{lead: 0}},
	"file-system":                  {{lead: 0}},
	"swap-space":                   {{lead: 0}},
	"user-account":                 {{lead: 0}},
	"user-group":                   {{lead: 0}},
	"privileged-program":           {{lead: 0}},
	"modify-services":              {{lead: 1}},
	"home-environment":             {{lead: 0}},
}

// newlineContexts mirrors %newline-forms: pairs of a list head and the
// innermost context head it must appear in for a newline to follow the
// head; an empty context applies everywhere.
var newlineContexts = [][2]string{
	{"source", "package"},
	{"git-reference", "uri"},
	{"git-reference", "origin"},
	{"snippet", "origin"},
	{"sha256", "origin"},
	{"sha256", "source"},
	{"sha256", "package"},
	{"arguments", "package"},
	{"list", "arguments"},
	{"search-paths", "package"},
	{"native-search-paths", "package"},
	{"search-path-specification", ""},
	{"define-cargo-inputs", ""},
	{"services", "operating-system"},
	{"set-xorg-configuration", ""},
	{"services", "home-environment"},
	{"home-bash-configuration", "service"},
	{"introduction", "channel"},
}

// quotePrefix extracts the reader macro at the start of text: ' ` , ,@
// or the Guix ones #~ #$ #$@ $#. Anything else is not a quote prefix.
func quotePrefix(text []byte) string {
	for _, p := range []string{"#$@", "#~", "#$", "$#", ",@", "'", "`", ","} {
		if strings.HasPrefix(string(text), p) {
			return p
		}
	}
	return ""
}

// convertForms turns the children of a list or file node into printable
// items. Whitespace runs of two or more newlines become vertical space of
// one canonical blank line, comments become comment blanks with their
// text verbatim, everything else is a form.
func convertForms(src []byte, children []*Node) []*pform {
	out := make([]*pform, 0, len(children))
	for _, n := range children {
		switch n.Kind {
		case Whitespace:
			nl := 0
			for _, b := range src[n.Start:n.End] {
				if b == '\n' {
					nl++
				}
			}
			if nl >= 2 {
				out = append(out, &pform{kind: pfVspace, height: 1})
			}
		case Comment:
			out = append(out, &pform{
				kind:   pfComment,
				text:   strings.TrimRight(string(src[n.Start:n.End]), "\n"),
				margin: marginComment(src, n.Start),
			})
		default:
			out = append(out, convertNode(src, n))
		}
	}
	return out
}

// marginComment reports whether the comment at off follows code on its
// line rather than sitting in leading whitespace.
func marginComment(src []byte, off int) bool {
	for i := off - 1; i >= 0 && src[i] != '\n'; i-- {
		if src[i] != ' ' && src[i] != '\t' {
			return true
		}
	}
	return false
}

func convertNode(src []byte, n *Node) *pform {
	switch n.Kind {
	case List:
		// A dotted list is improper in Scheme: the reader keeps it as a
		// pair that matches no list pattern, and read-print emits it as
		// one atom. Doing the same also preserves the author's bracket
		// and dot style byte for byte.
		for _, c := range n.Children {
			if c.Kind == Symbol && c.Text == "." {
				return &pform{kind: pfAtom, text: string(src[n.Start:n.End])}
			}
		}
		bracket := byte('(')
		if n.Open < len(src) && src[n.Open] == '[' {
			bracket = '['
		}
		return &pform{
			kind:     pfList,
			prefix:   n.Prefix,
			bracket:  bracket,
			children: convertForms(src, n.Children),
		}
	case Quote:
		// The prefix is one of the reader macros at the node start.
		// Trivia between the prefix and the datum (a split quote) is
		// layout the formatter owns: it is dropped, so a quote broken by
		// a width overflow re-canonicalizes instead of degrading into a
		// verbatim atom.
		child := n.Children[0]
		prefix := quotePrefix(src[n.Start:child.Start])
		if prefix == "" {
			return &pform{kind: pfAtom, text: string(src[n.Start:n.End])}
		}
		return &pform{
			kind:     pfQuote,
			prefix:   prefix,
			children: []*pform{convertNode(src, child)},
		}
	default:
		return &pform{
			kind: pfAtom,
			text: string(src[n.Start:n.End]),
			sym:  n.Kind == Symbol,
		}
	}
}

// prefixOf reports whether pre is a prefix of ctx.
func prefixOf(pre []string, ctx []string) bool {
	if len(pre) > len(ctx) {
		return false
	}
	for i := range pre {
		if pre[i] != ctx[i] {
			return false
		}
	}
	return true
}

// specialFormLead returns the lead argument count of symbol in context,
// or -1 when the symbol is not a special form here. context is the stack
// of surrounding head symbols, innermost first.
func specialFormLead(symbol string, context []string) int {
	entries, ok := specialForms[symbol]
	if !ok {
		return -1
	}
	for _, e := range entries {
		if len(e.context) == 0 || prefixOf(e.context, context) {
			return e.lead
		}
	}
	return -1
}

// newlineForm reports whether a list starting with head must put a
// newline right after the head in this context.
func newlineForm(head string, context []string) bool {
	for _, pair := range newlineContexts {
		if pair[0] != head {
			continue
		}
		if pair[1] == "" || (len(context) > 0 && context[0] == pair[1]) {
			return true
		}
	}
	return false
}

// printer is the width-aware layout engine.
type printer struct {
	buf      strings.Builder
	maxWidth int
	longList int
}

// atomWidth is the width of the longest line of an atom's verbatim text.
func atomWidth(text string) int {
	w := 0
	for _, line := range strings.Split(text, "\n") {
		if len(line) > w {
			w = len(line)
		}
	}
	return w
}

func (p *printer) newlineIndent(indent int) {
	p.buf.WriteByte('\n')
	if indent > 0 {
		p.buf.WriteString(strings.Repeat(" ", indent))
	}
}

func isBlank(f *pform) bool {
	return f.kind == pfComment || f.kind == pfVspace
}

func isKeyword(f *pform) bool {
	return f.kind == pfAtom && f.sym && strings.HasPrefix(f.text, "#:")
}

func closeBracket(open byte) byte {
	if open == '[' {
		return ']'
	}
	return ')'
}

// print writes f and returns the column after it, transliterating the
// recursive loop of pretty-print-with-comments. indent is the enclosing
// sequence's indent, column the current column, delimited reports that f
// comes right after a delimiter (line start or an opening parenthesis),
// context is the stack of enclosing head symbols, innermost first.
func (p *printer) print(indent, column int, delimited bool, context []string, f *pform) int {
	switch f.kind {
	case pfComment:
		if f.margin {
			p.buf.WriteByte(' ')
			p.printComment(f.text, indent)
		} else {
			if column != indent {
				p.newlineIndent(indent)
			}
			p.printComment(f.text, indent)
		}
		p.newlineIndent(indent)
		return indent
	case pfVspace:
		if !delimited {
			p.buf.WriteByte('\n')
		}
		for i := 0; i < f.height; i++ {
			p.buf.WriteByte('\n')
		}
		if indent > 0 {
			p.buf.WriteString(strings.Repeat(" ", indent))
		}
		return indent
	case pfQuote:
		if !delimited {
			p.buf.WriteByte(' ')
		}
		p.buf.WriteString(f.prefix)
		col := column + len(f.prefix)
		if !delimited {
			col++
		}
		return p.print(indent, col, true, context, f.children[0])
	case pfList:
		return p.printList(indent, column, delimited, context, f)
	default: // pfAtom
		w := atomWidth(f.text)
		if column+1+w > p.maxWidth && !delimited {
			p.newlineIndent(indent)
			p.buf.WriteString(f.text)
			return indent + w
		}
		if !delimited {
			p.buf.WriteByte(' ')
		}
		p.buf.WriteString(f.text)
		col := column + w
		if !delimited {
			col++
		}
		return col
	}
}

// printComment writes a possibly multi-line comment, reindenting the
// lines after the first. The comment text itself is verbatim.
func (p *printer) printComment(text string, indent int) {
	lines := strings.Split(text, "\n")
	for i, line := range lines {
		if i > 0 {
			p.newlineIndent(indent)
		}
		p.buf.WriteString(strings.TrimRight(line, " \t"))
	}
}

// printSequence transliterates print-sequence: elements are separated by
// spaces, except that nested lists, long lists and keywords break to a
// fresh line once the first element is out. A keyword resets the first
// flag so its value stays on the same line, with the gexp exception of
// package arguments.
func (p *printer) printSequence(context []string, indent, column int, lst []*pform, delimited bool) int {
	long := len(lst) > p.longList
	first := true
	delim := delimited
	col := column
	for i, item := range lst {
		breakKeyword := isKeyword(item) && item.text != "#:allow-other-keys"
		newline := (item.kind == pfList || item.kind == pfQuote || long || breakKeyword) && !first && !delim && !isBlank(item)
		if newline {
			p.newlineIndent(indent)
			col = indent
		}
		col = p.print(indent, col, newline || delim, context, item)
		// first drops after the first element and stays false, except that
		// a keyword resets it so its value does not break away. A gexp
		// value in package arguments is the exception: it breaks as usual.
		first = isKeyword(item)
		if first && i+1 < len(lst) && lst[i+1].kind == pfQuote && lst[i+1].prefix == "#~" {
			if prefixOf([]string{"list", "arguments", "package"}, context) {
				first = false
			}
		}
		delim = isBlank(item)
	}
	return col
}

// sequenceProtrudes is the cheap max-width test of read-print: any atom
// wide enough to overflow when printed at indent.
func (p *printer) sequenceProtrudes(indent int, lst []*pform) bool {
	for _, f := range lst {
		if f.kind == pfAtom && atomWidth(f.text)+indent >= p.maxWidth {
			return true
		}
	}
	return false
}

func (p *printer) printList(indent, column int, delimited bool, context []string, f *pform) int {
	var head *pform
	if len(f.children) > 0 {
		head = f.children[0]
	}
	if head != nil && head.kind == pfAtom && head.sym {
		if lead := specialFormLead(head.text, context); lead >= 0 {
			return p.printSpecialForm(indent, column, delimited, context, f, head.text, lead)
		}
	}
	return p.printGeneralList(indent, column, delimited, context, f)
}

// printSpecialForm transliterates the special-form clause: lead arguments
// share the head line, then the body starts on a fresh line at the form's
// body indent.
func (p *printer) printSpecialForm(indent, column int, delimited bool, context []string, f *pform, head string, lead int) int {
	ctx := append([]string{head}, context...)
	if !delimited {
		p.buf.WriteByte(' ')
	}
	p.buf.WriteByte(f.bracket)
	p.buf.WriteString(f.prefix)
	p.buf.WriteString(head)
	if lead != 0 {
		p.buf.WriteByte(' ')
	}
	bodyIndent := column + 2
	if !delimited {
		bodyIndent++
	}
	col := column + 1 + len(head)
	if lead != 0 {
		col++
	}
	if !delimited {
		col++
	}
	initialIndent := col

	// The first lead arguments print on the head line; the countdown runs
	// over raw elements past the head, blanks included, as in read-print.
	elems := f.children[1:]
	take := lead
	if take > len(elems) {
		take = len(elems)
	}
	leadElems := elems[:take]
	rest := elems[take:]
	newColumn := col
	n := lead
	printed := 0
	for _, e := range leadElems {
		if n == 0 {
			break
		}
		newColumn = p.print(initialIndent, newColumn, printed == 0, ctx, e)
		printed++
		n--
	}
	// The inner loop of read-print ends with a newline at the body indent
	// as soon as the lead runs out, even when the lead is zero.
	p.newlineIndent(bodyIndent)
	newColumn = bodyIndent
	newColumn = p.printSequence(ctx, bodyIndent, newColumn, rest, true)
	p.buf.WriteByte(closeBracket(f.bracket))
	return newColumn + 1
}

// printGeneralList transliterates the ordinary-list clause: the list
// stays on one line while it fits, otherwise elements go one per line.
// Lists of lists, newline forms and sequences starting with a line
// comment break right after the head.
func (p *printer) printGeneralList(indent, column int, delimited bool, context []string, f *pform) int {
	overflow := column >= p.maxWidth
	col := column + 1
	if !delimited {
		col = column + 2
	}
	if overflow {
		p.newlineIndent(indent)
		col = indent + 1
	} else if !delimited {
		p.buf.WriteByte(' ')
	}
	p.buf.WriteByte(f.bracket)
	p.buf.WriteString(f.prefix)

	var head *pform
	if len(f.children) > 0 {
		head = f.children[0]
	}
	headText := ""
	if head != nil && head.kind == pfAtom && head.sym {
		headText = head.text
	}
	ctx := append([]string{headText}, context...)

	// Print the first element, whatever it is.
	newColumn := col
	rest := []*pform{}
	if head != nil {
		newColumn = p.print(col, col, true, ctx, head)
		rest = f.children[1:]
	}

	breakAfterHead := false
	if headText != "" && newlineForm(headText, context) {
		breakAfterHead = true
	}
	if listOfLists(head, rest) || startsWithLineComment(rest) {
		breakAfterHead = true
	}
	bodyIndent := newColumn + 1
	if headText == "" || newColumn >= p.maxWidth || p.sequenceProtrudes(newColumn+1, rest) || breakAfterHead {
		bodyIndent = col
	}
	if breakAfterHead {
		p.newlineIndent(bodyIndent)
		newColumn = bodyIndent
	}
	finalColumn := p.printSequence(ctx, bodyIndent, newColumn, rest, breakAfterHead)
	p.buf.WriteByte(closeBracket(f.bracket))
	return finalColumn + 1
}

// listOfLists reports whether head is a proper list and more elements
// follow, like the bindings of a let. A dotted pair is improper in
// Scheme and never matches, though the node tree stores it as a list.
func listOfLists(head *pform, rest []*pform) bool {
	return head != nil && head.kind == pfList && properList(head) && len(rest) > 0
}

// properList reports whether a list has no dot in it.
func properList(f *pform) bool {
	for _, c := range f.children {
		if c.kind == pfAtom && c.sym && c.text == "." {
			return false
		}
	}
	return true
}

// startsWithLineComment reports whether the sequence's first item is a
// line comment.
func startsWithLineComment(lst []*pform) bool {
	for _, f := range lst {
		if f.kind == pfVspace {
			continue
		}
		return f.kind == pfComment && !f.margin
	}
	return false
}

// formatSequence prints top-level items like
// pretty-print-with-comments/splice: every item prints from column indent
// as a fresh delimited form, and non-blank items are followed by one
// newline. Blanks carry their own newlines.
func formatSequence(forms []*pform, indent, maxWidth int) string {
	p := &printer{maxWidth: maxWidth, longList: 5}
	for i, f := range forms {
		p.print(indent, indent, true, nil, f)
		if !isBlank(f) && i+1 < len(forms) {
			p.buf.WriteByte('\n')
		}
	}
	return p.buf.String()
}

// FormatRange reformats the source in src[start:end], which must hold a
// sequence of complete forms and trivia, and returns the replacement
// text. indent is the display column of the range's first byte, so the
// output fits the hole it came from. The output carries no framing
// newlines beyond what the canonical layout produces: separation from
// surrounding code stays the caller's bytes. Formatting is idempotent:
// formatting twice yields the same text.
func FormatRange(src []byte, start, end, indent int) ([]byte, error) {
	if start < 0 || end > len(src) || start >= end {
		return nil, fmt.Errorf("格式化区间 [%d,%d) 超出范围: %w", start, end, errs.ErrValidation)
	}
	region := src[start:end]
	sub, err := parseSource(region)
	if err != nil {
		return nil, fmt.Errorf("区间无法解析，格式化拒绝改动: %v: %w", err, errs.ErrValidation)
	}
	forms := convertForms(region, sub.Root.Children)
	hasForm := false
	for _, f := range forms {
		if !isBlank(f) {
			hasForm = true
			break
		}
	}
	if !hasForm {
		return nil, fmt.Errorf("区间内没有可格式化的 form: %w", errs.ErrValidation)
	}
	return []byte(formatSequence(forms, indent, 78)), nil
}

// FormatFile reformats an entire file, preserving the trailing newline
// convention of the input. This is the whole-file operation the
// maintenance page exposes; everything else formats regions.
func FormatFile(src []byte) ([]byte, error) {
	parsed, err := parseSource(src)
	if err != nil {
		return nil, fmt.Errorf("文件无法解析，格式化拒绝改动: %v: %w", err, errs.ErrValidation)
	}
	forms := convertForms(src, parsed.Root.Children)
	out := formatSequence(forms, 0, 78)
	if len(src) > 0 && src[len(src)-1] == '\n' && !strings.HasSuffix(out, "\n") {
		out += "\n"
	}
	return []byte(out), nil
}
