// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package guixdoc

import (
	"fmt"
	"net/url"
	"regexp"
	"strings"
	"unicode"
	"unicode/utf8"
)

// slugify reduces a symbol to a Markdown anchor: lowercase ASCII
// letters and digits kept, everything else collapsed to single
// hyphens, hyphens trimmed at the ends. It is the anchor scheme of
// definition headings, so LookupSymbol can point at them exactly.
func slugify(s string) string {
	var b strings.Builder
	pending := false
	for _, r := range strings.ToLower(s) {
		switch {
		case r >= 'a' && r <= 'z' || r >= '0' && r <= '9':
			if pending && b.Len() > 0 {
				b.WriteByte('-')
			}
			pending = false
			b.WriteRune(r)
		default:
			pending = true
		}
	}
	return b.String()
}

// defLine matches a Texinfo definition line: " -- Data Type: foo",
// " — Scheme 变量: foo", " -- dovecot-configuration parameter: x".
var defLine = regexp.MustCompile(`^ ?(--|—) ([^:：\n]{1,60}?):[ \t]+(.*)$`)

// footnoteSep matches the "---------- Footnotes ----------" banner.
var footnoteSep = regexp.MustCompile(`^\s*-+\s*Footnotes\s*-+\s*$`)

// fieldEntry matches an indented data type field line:
// "     ‘pid-file’ (default: ‘x’)" or with ASCII quotes.
var fieldEntry = regexp.MustCompile(`^ {5,}[‘'\x60]([^’'\x60]+)[’'](.*)$`)

// listItem matches a list bullet or number at the start of a line.
var listItem = regexp.MustCompile(`^ {0,3}([-*+•] |\d+[.)] |\(\d+\) )`)

// indentOf counts the leading whitespace of a line, tabs as one.
func indentOf(line string) int {
	n := 0
	for n < len(line) && (line[n] == ' ' || line[n] == '\t') {
		n++
	}
	return n
}

// infoToMarkdown converts the body of one Info node (header line
// already removed) to Markdown. The menu section starting at
// menuStart (-1 when the node has none) is stripped; menus are
// exposed structurally in Node.Menu instead. Cross-references become
// info:// links, definitions become anchored headings and indented
// examples become fenced code blocks.
//
// Indentation of the source carries the structure: prose paragraphs
// start at columns 0-3 inside chapters and at column 5 inside
// definition bodies, with examples one step deeper. A run of lines
// indented at least 5 (10 inside definitions) is a code example.
func infoToMarkdown(manual, body string, menuStart int) string {
	if menuStart >= 0 && menuStart <= len(body) {
		body = body[:menuStart]
	}
	body = convertDirectives(body)
	lines := strings.Split(body, "\n")
	lines = joinWrappedRefs(lines)
	// Pre-scan heading pairs: a bare text line followed by an
	// underline of a single repeated character.
	heading := map[int]int{} // line index → markdown level
	underlined := map[int]bool{}
	for i := 0; i+1 < len(lines); i++ {
		text := lines[i]
		if strings.TrimSpace(text) == "" || indentOf(text) > 3 || strings.HasPrefix(text, "*") {
			continue
		}
		if defLine.MatchString(text) || footnoteSep.MatchString(text) {
			continue
		}
		ul := strings.TrimRight(lines[i+1], " \t")
		// The underline is at least as wide as the heading text;
		// compare display widths, not bytes: CJK headings use fullwidth
		// characters but underline them one character per column.
		if !isUnderline(ul) || displayWidth(ul) < displayWidth(strings.TrimSpace(text))-2 {
			continue
		}
		switch ul[0] {
		case '*':
			heading[i] = 1
		case '=':
			heading[i] = 2
		case '-':
			heading[i] = 3
		case '.':
			heading[i] = 4
		}
		underlined[i+1] = true
	}

	// Pre-scan table entries: a short option-like term at the margin
	// whose indented continuation is prose. Texinfo @table prints like
	// a definition without the " -- kind:" prefix; the indented body is
	// prose, never code, so it must not fall into the example detector.
	// The indented continuation must not itself look like the start of
	// an example, or a colon-terminated sentence followed by code would
	// count as a table term.
	tableEntry := map[int]bool{}
	for i := 0; i < len(lines); i++ {
		term := looksLikeTableTerm(lines[i])
		indentedTerm := false
		if !term {
			// Entries of a nested table carry the indent of the
			// surrounding description: a bare quoted word by itself
			// on the line.
			inner := strings.Trim(strings.TrimSpace(lines[i]), "‘’`'")
			indentedTerm = indentOf(lines[i]) == 5 && inner != "" &&
				!strings.ContainsAny(inner, " \t") && len(inner) < 30 &&
				inner == strings.TrimRight(inner, ".:;,")
		}
		if !term && !indentedTerm {
			continue
		}
		wantIndent := 5
		if indentedTerm {
			wantIndent = 10
		}
		for j := i + 1; j < len(lines) && j < i+8; j++ {
			if strings.TrimSpace(lines[j]) == "" {
				continue
			}
			if indentOf(lines[j]) < 3 && looksLikeTableTerm(lines[j]) {
				// Another spelling of the same option group.
				continue
			}
			trimmed := strings.TrimSpace(lines[j])
			codeStart := strings.HasPrefix(trimmed, "(") || strings.HasPrefix(trimmed, ";;") ||
				strings.HasPrefix(trimmed, "`(") || strings.HasPrefix(trimmed, "'(") || looksLikeShell(trimmed)
			if indentOf(lines[j]) >= wantIndent && !codeStart {
				tableEntry[i] = true
			}
			break
		}
	}

	var out strings.Builder
	var para []string // prose lines awaiting unwrapping
	var code []string // fenced code lines
	codeIndent := 0   // strip this much indentation from code lines
	defMode := false  // inside a definition body
	inCode := false   // inside a code run

	flushPara := func() {
		if len(para) == 0 {
			return
		}
		out.WriteString(inline(manual, unwrap(para)))
		out.WriteString("\n\n")
		para = nil
	}
	flushCode := func() {
		if len(code) == 0 {
			return
		}
		lang := "scheme"
		first := ""
		for _, l := range code {
			if strings.TrimSpace(l) != "" {
				first = strings.TrimSpace(l)
				break
			}
		}
		// Scheme examples start with a parenthesis, a quasiquote or a
		// comment; anything else (shell commands, plain text) gets sh.
		if !strings.HasPrefix(first, "(") && !strings.HasPrefix(first, "`(") &&
			!strings.HasPrefix(first, "'(") && !strings.HasPrefix(first, "#(") &&
			!strings.HasPrefix(first, ";;") {
			lang = "sh"
		}
		out.WriteString("```" + lang + "\n")
		for _, l := range code {
			if len(l) >= codeIndent {
				out.WriteString(l[codeIndent:])
			} else {
				out.WriteString(strings.TrimLeft(l, " \t"))
			}
			out.WriteByte('\n')
		}
		out.WriteString("```\n\n")
		code = nil
		inCode = false
	}
	afterColon := false // the paragraph just flushed introduced an example
	paraOpen := false   // prose is flowing; indented lines are continuations
	var item []string   // list item lines awaiting unwrapping
	flushItem := func() {
		if len(item) == 0 {
			return
		}
		out.WriteString(inline(manual, unwrap(item)))
		out.WriteString("\n")
		item = nil
	}
	flush := func() {
		flushPara()
		flushItem()
		flushCode()
	}

	for i := 0; i < len(lines); i++ {
		raw := strings.TrimRight(lines[i], " \t")

		if underlined[i] {
			continue
		}
		if raw == "" {
			if inCode && i+1 < len(lines) && strings.TrimRight(lines[i+1], " \t") != "" {
				// A blank line inside an example block unless what
				// follows is prose that quotes the example: an
				// uppercase or CJK opening never starts a line of
				// code here. Neither can the example continue at a
				// shallower indentation: that is the surrounding
				// definition body resuming.
				next := strings.TrimSpace(lines[i+1])
				first := []rune(next)[0]
				if indentOf(lines[i+1]) >= codeIndent && !unicode.IsUpper(first) &&
					!unicode.Is(unicode.Han, first) {
					code = append(code, "")
					continue
				}
			}
			if len(para) > 0 {
				joined := strings.Join(para, " ")
				afterColon = strings.HasSuffix(strings.TrimSpace(joined), ":")
				if !afterColon {
					// Prose introducing an example continues across the
					// blank line only through the colon; anything else
					// starts fresh.
					paraOpen = false
				}
			} else if !inCode {
				// A second blank line without intervening prose ends
				// the colon's introduction: the example it announced
				// has been read.
				afterColon = false
			}
			flush()
			continue
		}

		if level, ok := heading[i]; ok {
			flush()
			defMode, paraOpen = false, false
			out.WriteString(strings.Repeat("#", level) + " ")
			out.WriteString(inline(manual, strings.TrimSpace(raw)))
			out.WriteString("\n\n")
			continue
		}

		if footnoteSep.MatchString(raw) {
			flush()
			defMode, paraOpen = false, false
			out.WriteString("---\n\n**Footnotes**\n\n")
			continue
		}

		if match := defLine.FindStringSubmatch(raw); match != nil {
			flush()
			defMode = true
			kind, symbol := match[2], strings.TrimSpace(match[3])
			// The anchor must match slugify() of the index term, so
			// the heading carries an explicit HTML anchor: Markdown
			// renderers disagree on how to slug punctuation.
			anchor := slugify(firstWord(symbol))
			out.WriteString("<a id=\"" + anchor + "\"></a>\n\n")
			out.WriteString("#### `" + symbol + "` — " + kind + "\n\n")
			afterColon, paraOpen = false, false
			continue
		}

		if tableEntry[i] && !inCode {
			flush()
			defMode = true
			paraOpen = false
			term := strings.Trim(strings.TrimSpace(raw), "‘’`'")
			if indentOf(raw) == 5 {
				// An indented term is a field of the surrounding
				// definition or a nested entry: both read as list
				// items, only margin terms get headings.
				out.WriteString("- `" + term + "`\n\n")
			} else {
				out.WriteString("**`" + inline(manual, term) + "`**\n\n")
			}
			continue
		}

		indent := indentOf(lines[i])
		if defMode && indent < 5 && !inCode {
			// The definition body is always indented; a line closer
			// to the margin ends it.
			defMode = false
		}

		// Data type field entries become list items. A quoted symbol
		// at the body indentation is a field only when followed by its
		// "(default: …)"-style annotation or by nothing; a cross
		// reference in parentheses is prose.
		if defMode && !inCode && indent == 5 {
			if match := fieldEntry.FindStringSubmatch(lines[i]); match != nil {
				rest := strings.TrimSpace(match[2])
				annotation := strings.HasPrefix(rest, "(default") || strings.HasPrefix(rest, "(type") ||
					strings.HasPrefix(rest, "(默认")
				if rest == "" || annotation {
					flush()
					paraOpen = false
					out.WriteString("- `" + match[1] + "`")
					if text := inline(manual, rest); text != "" {
						out.WriteString(" " + text)
					}
					out.WriteString("\n\n")
					continue
				}
			}
		}

		// List items keep their lines; indented continuation lines
		// join the open item, which keeps line-wrapped cross
		// references whole. The continuation must be checked before
		// example detection: wrapped item text is indented too.
		// Standalone cross references at the margin ("*Note X::,")
		// behave like items for the same reason.
		if listItem.MatchString(raw) || indent == 0 &&
			(strings.HasPrefix(raw, "*note ") || strings.HasPrefix(raw, "*Note ")) {
			flushPara()
			flushItem()
			item = append(item, strings.TrimSpace(raw))
			continue
		}
		if len(item) > 0 && indent >= 2 && !defMode {
			item = append(item, strings.TrimSpace(raw))
			continue
		}
		flushItem()

		// Inside a code run, indented lines continue it regardless of
		// their shape: the run was classified by its first line. One
		// exception: standalone cross references are never part of an
		// example.
		if inCode && indent >= codeIndent && !strings.Contains(raw, "*note ") &&
			!strings.Contains(raw, "*Note ") {
			code = append(code, raw)
			continue
		}

		// Indented runs are classified as a unit by their first line:
		// a run of lines indented at least 5 (10 inside a definition
		// body) is either one code example or one prose paragraph.
		// Code opens with a parenthesis, a comment, a quote or a shell
		// command; everything else — admonitions like "Note:", wrapped
		// descriptions, quotation blocks — is prose and joins the
		// paragraph flow.
		trimmed := strings.TrimSpace(raw)
		threshold := 5
		if defMode {
			threshold = 10
		}
		if indent >= threshold {
			// The decision rests on context first: inside flowing
			// prose indented lines continue the paragraph unless they
			// clearly open an example. A colon's introduction is good
			// for exactly one line: the first content line after the
			// blank line either is the example or it is not.
			colon := afterColon
			afterColon = false
			startsCode := false
			if !strings.HasPrefix(trimmed, "(*note") && !strings.HasPrefix(trimmed, "(*Note") &&
				!strings.HasPrefix(trimmed, "(http://") && !strings.HasPrefix(trimmed, "(https://") {
				startsCode = strings.HasPrefix(trimmed, "(") || strings.HasPrefix(trimmed, "`(") ||
					strings.HasPrefix(trimmed, "'(") || strings.HasPrefix(trimmed, "#(") ||
					strings.HasPrefix(trimmed, ";;") || strings.HasPrefix(trimmed, "$") ||
					looksLikeShell(trimmed)
			}
			// Scheme-shape openings are unambiguous; shell-like starts
			// also appear when a reference wraps across a line and must
			// not break a flowing paragraph.
			// Scheme openings in parentheses, but not URLs and not
			// prose parentheticals, both of which texinfo wraps in
			// parentheses mid-sentence.
			schemeParen := strings.HasPrefix(trimmed, "(") && !strings.HasPrefix(trimmed, "(*note") &&
				!strings.HasPrefix(trimmed, "(*Note") && !strings.HasPrefix(trimmed, "(http://") &&
				!strings.HasPrefix(trimmed, "(https://") && !strings.HasPrefix(trimmed, "(a ") &&
				!strings.HasPrefix(trimmed, "(an ") && !strings.HasPrefix(trimmed, "(the ")
			startsScheme := schemeParen || strings.HasPrefix(trimmed, "`(") ||
				strings.HasPrefix(trimmed, "'(") || strings.HasPrefix(trimmed, "#(") ||
				strings.HasPrefix(trimmed, ";;")
			// A block opening with a cross reference is prose quoting
			// or following the example, never an example itself.
			opensRef := strings.HasPrefix(trimmed, "*note ") || strings.HasPrefix(trimmed, "*Note ") ||
				strings.HasPrefix(trimmed, "(*note ") || strings.HasPrefix(trimmed, "(*Note ")
			isCode := false
			switch {
			case opensRef:
			case startsScheme:
				isCode = true
			case colon && startsCode:
				// A colon introduced this block; shell-shaped openings
				// are examples here even inside flowing prose.
				isCode = true
			case paraOpen:
			case startsCode:
				isCode = true
			case defMode:
			case looksLikeProse(trimmed):
			case strings.Contains(trimmed, "*note ") || strings.Contains(trimmed, "*Note "):
				// A line quoting a cross reference mid-sentence is
				// wrapped prose; annotations inside examples start
				// with a parenthesis and were classified above.
			default:
				isCode = true
			}
			if isCode {
				flushPara()
				paraOpen = false
				if !inCode {
					inCode = true
					codeIndent = indent
				}
				code = append(code, raw)
				continue
			}
		}
		flushCode()
		afterColon = false

		// Inside definition bodies, rebase the prose indentation.
		text := raw
		if defMode && indent >= 5 {
			text = strings.TrimSpace(raw)
		}
		para = append(para, strings.TrimSpace(text))
		paraOpen = true
	}
	flush()

	return strings.TrimRight(out.String(), "\n") + "\n"
}

// tableTerm matches the entry line of a Texinfo @table: a term at the
// margin — a quoted option like ‘--cores=N’, a bare option like
// --no-substitutes or a short Titlecase name.
var tableTerm = regexp.MustCompile(`^ {0,3}[‘\x60'a-zA-Z0-9%$<-][^\n]{0,60}[’']?$`)

// looksLikeTableTerm reports whether the line can open a @table
// entry: a short term-shaped line without sentence punctuation.
func looksLikeTableTerm(line string) bool {
	if !tableTerm.MatchString(line) {
		return false
	}
	trimmed := strings.TrimSpace(line)
	if strings.HasSuffix(trimmed, ".") || strings.HasSuffix(trimmed, ":") ||
		strings.HasSuffix(trimmed, "。") || strings.HasSuffix(trimmed, ";") {
		return false
	}
	inner := strings.Trim(trimmed, "‘’`'")
	if inner == "" {
		return false
	}
	// Emphasis at the start of a sentence is quoted lowercase prose;
	// terms are options, identifiers or Titlecase names.
	if strings.Contains(inner, " ") && !strings.Contains(inner, "=") &&
		!strings.HasPrefix(inner, "-") {
		first := strings.Fields(inner)[0]
		if first == strings.ToLower(first) {
			return false
		}
	}
	return true
}

var (
	imageAttr = regexp.MustCompile(`src="([^"]*)"`)
	imageAlt  = regexp.MustCompile(`alt="([^"]*)"`)
)

// joinWrappedRefs merges lines so that no cross reference spans a
// line boundary: when a "*note" opening has no terminator on its
// line, the following lines join it with a space until the reference
// closes. This preprocessing keeps wrapped references whole no matter
// which structural element (paragraph, list item, table entry) they
// sit in.
func joinWrappedRefs(lines []string) []string {
	var out []string
	for i := 0; i < len(lines); i++ {
		line := lines[i]
		for i+1 < len(lines) && len(line) < 500 && hasUnclosedRef(line) {
			next := strings.TrimSpace(lines[i+1])
			line = strings.TrimRight(line, " \t") + " " + next
			i++
		}
		out = append(out, line)
	}
	return out
}

// hasUnclosedRef reports whether the line opens a cross reference
// that does not close on it.
func hasUnclosedRef(line string) bool {
	pos := 0
	for {
		at := refStart(line, pos)
		if at < 0 {
			return false
		}
		_, end, _ := scanRef(line, at)
		if end < 0 {
			return true
		}
		pos = end
		if pos >= len(line) {
			return false
		}
	}
}

// convertDirectives replaces the info reader's embedded image
// directives with Markdown images and drops the ones with no rendered
// form, like the index marker. Directives may span line boundaries, so
// this runs before the line loop.
func convertDirectives(body string) string {
	var out strings.Builder
	for len(body) > 0 {
		i := strings.Index(body, "\x00\x08[")
		if i < 0 {
			out.WriteString(body)
			break
		}
		out.WriteString(body[:i])
		rest := body[i+3:]
		end := strings.Index(rest, "\x00\x08]")
		if end < 0 {
			break
		}
		content := rest[:end]
		body = rest[end+3:]
		if !strings.HasPrefix(content, "image") {
			continue
		}
		var src, alt string
		if m := imageAttr.FindStringSubmatch(content + " "); m != nil {
			src = m[1]
		}
		if m := imageAlt.FindStringSubmatch(content + " "); m != nil {
			alt = m[1]
		}
		if alt == "" {
			alt = src
		}
		out.WriteString("![" + alt + "](" + src + ")")
	}
	return out.String()
}

// firstWord returns the first space-separated word of a symbol
// heading: procedures print as "name arg1 arg2" but index and
// anchor use the bare name.
func firstWord(s string) string {
	if i := strings.IndexAny(s, " \t"); i >= 0 {
		return s[:i]
	}
	return s
}

// looksLikeProse reports whether a line reads as the start of a
// sentence rather than a command: admonition keywords end in a colon
// ("Note:", "Warning:"), sentences start with a capitalized or wide
// letter, and multi-word lowercase lines with plain spacing are
// sentence continuations — commands are short tokens or start with
// punctuation.
func looksLikeProse(trimmed string) bool {
	if keywordColon.MatchString(trimmed) {
		return true
	}
	r, _ := utf8.DecodeRuneInString(trimmed)
	if isCJK(r) {
		return true
	}
	if unicode.IsUpper(r) {
		return true
	}
	if unicode.IsLower(r) && len(strings.Fields(trimmed)) >= 4 {
		// A lowercase line of several plain words is a sentence
		// continuation; a shell pipeline has operators or stays short.
		if !strings.ContainsAny(trimmed, "|&;<>={}`") {
			return true
		}
	}
	return false
}

// keywordColon matches admonition-style starts: a word followed by a
// colon within the first 25 characters.
var keywordColon = regexp.MustCompile(`^[A-Z‘’“\w][^ \t\n]{0,22}: `)

// looksLikeProseContinuation reports whether a line inside a code run
// is really the prose following the example: it is a full sentence of
// several lowercase words, which code examples never are.
func looksLikeProseContinuation(trimmed string) bool {
	return keywordColon.MatchString(trimmed)
}

// looksLikeShell reports whether a line reads as a shell command
// or session: a prompt, the guix command or a common shell binary.
func looksLikeShell(trimmed string) bool {
	if strings.HasPrefix(trimmed, "$") {
		return true
	}
	for _, cmd := range []string{"guix ", "sudo ", "herd ", "ls ", "cd ", "mkdir ", "cat "} {
		if strings.HasPrefix(trimmed, cmd) {
			return true
		}
	}
	return false
}

// unwrap joins hard-wrapped prose lines into one paragraph. CJK text
// wraps without spaces, so lines ending or starting with a wide
// character join directly.
func unwrap(lines []string) string {
	var b strings.Builder
	for i, line := range lines {
		if i == 0 {
			b.WriteString(line)
			continue
		}
		prev := b.String()
		join := " "
		if len(prev) > 0 && len(line) > 0 {
			last, _ := utf8.DecodeLastRuneInString(prev)
			first, _ := utf8.DecodeRuneInString(line)
			if isCJK(last) || isCJK(first) {
				join = ""
			}
		}
		b.WriteString(join)
		b.WriteString(line)
	}
	return b.String()
}

// isCJK reports whether r is a wide CJK character or fullwidth
// punctuation, across which Chinese text wraps without a space.
func isCJK(r rune) bool {
	return unicode.Is(unicode.Han, r) ||
		unicode.Is(unicode.Hiragana, r) ||
		unicode.Is(unicode.Katakana, r) ||
		unicode.Is(unicode.Hangul, r) ||
		(r >= 0x3000 && r <= 0x303F) || // CJK punctuation
		(r >= 0xFF00 && r <= 0xFFEF) // fullwidth forms
}

// inline applies the inline conversions to a piece of prose:
// cross-references become info:// links and Info quotes become
// backticks or typographic quotes.
func inline(manual, text string) string {
	text, refs := extractRefs(manual, text)
	text = convertQuotes(text)
	for i, ref := range refs {
		text = strings.Replace(text, placeholder(i), ref, 1)
	}
	return text
}

// placeholder is the temporary token of the i-th extracted reference.
func placeholder(i int) string {
	return fmt.Sprintf("\x00%d\x00", i)
}

// extractRefs replaces every "*note …" cross-reference with a
// placeholder and returns the replacement Markdown links in order.
func extractRefs(manual, text string) (string, []string) {
	var refs []string
	var out strings.Builder
	pos := 0
	for pos < len(text) {
		at := refStart(text, pos)
		if at < 0 {
			out.WriteString(text[pos:])
			break
		}
		out.WriteString(text[pos:at])
		content, end, form := scanRef(text, at)
		if end < 0 {
			// Not a complete reference: copy the marker verbatim.
			out.WriteString(text[at : at+5])
			pos = at + 5
			continue
		}
		refs = append(refs, refLink(manual, content, form))
		out.WriteString(placeholder(len(refs) - 1))
		pos = end
	}
	return out.String(), refs
}

// refStart finds the next "*note" or "*Note" reference marker at or
// after pos. The marker must be followed by whitespace.
func refStart(text string, pos int) int {
	for i := pos; i+6 <= len(text); i++ {
		if text[i] != '*' {
			continue
		}
		rest := text[i:]
		if strings.HasPrefix(rest, "*note ") || strings.HasPrefix(rest, "*note\t") ||
			strings.HasPrefix(rest, "*note\n") || strings.HasPrefix(rest, "*Note ") ||
			strings.HasPrefix(rest, "*Note\t") || strings.HasPrefix(rest, "*Note\n") {
			return i
		}
	}
	return -1
}

// scanRef reads one reference starting at the "*note" marker. It
// returns the inner content (whitespace normalized), the position
// right after the reference and its form ("::" or ":"); end is -1
// when the reference is incomplete.
func scanRef(text string, at int) (content string, end int, form string) {
	i := at + len("*note")
	for i < len(text) && (text[i] == ' ' || text[i] == '\t' || text[i] == '\n') {
		i++
	}
	start := i
	limit := len(text)
	if start+600 < limit {
		limit = start + 600
	}
	for i < limit {
		switch {
		case strings.HasPrefix(text[i:], "::"):
			return normalizeWS(text[start:i]), i + 2, "::"
		case text[i] == '.' && refTerminator(text, i):
			return normalizeWS(text[start:i]), i + 1, ":"
		case text[i] == '*' && i+1 < len(text) && (text[i+1] == 'n' || text[i+1] == 'N'):
			// Another reference starts: this one is incomplete.
			return "", -1, ""
		}
		i++
	}
	return "", -1, ""
}

// refTerminator reports whether the period at i ends a reference: it
// is followed by whitespace, a closing parenthesis, punctuation or
// the end of the text.
func refTerminator(text string, i int) bool {
	if i+1 >= len(text) {
		return true
	}
	next := text[i+1]
	switch next {
	case ' ', '\t', '\n', ')', ',', ';':
		return true
	}
	// Chinese translations close the reference with fullwidth
	// punctuation, which occupies several bytes.
	return strings.HasPrefix(text[i+1:], "）") || strings.HasPrefix(text[i+1:], "。")
}

// normalizeWS collapses the whitespace of a line-wrapped reference
// into single spaces.
func normalizeWS(s string) string {
	return strings.Join(strings.Fields(s), " ")
}

// refLink renders one reference as a Markdown link. In the
// double-colon form the content is the node itself; in the
// single-colon form it is "label: target".
func refLink(manual, content, form string) string {
	var label, target string
	if form == "::" {
		target = content
	} else {
		ci := strings.Index(content, ": ")
		if ci < 0 {
			return "`" + content + "`"
		}
		label = strings.TrimSpace(content[:ci])
		target = strings.TrimSpace(content[ci+2:])
	}
	node, targetManual := splitManualRef(target)
	if targetManual == "" {
		targetManual = manual
	}
	if node == "" {
		node = "Top"
	}
	if label == "" {
		label = node
	}
	label = stripQuotes(label)
	return "[" + label + "](info://" + targetManual + "/" + url.PathEscape(node) + ")"
}

// stripQuotes removes one pair of surrounding ASCII or Unicode
// quotes.
func stripQuotes(s string) string {
	runes := []rune(s)
	if len(runes) < 3 {
		return s
	}
	first, last := runes[0], runes[len(runes)-1]
	if first == '‘' && last == '’' || first == '`' && last == '\'' || first == '\'' && last == '\'' {
		return string(runes[1 : len(runes)-1])
	}
	return s
}

// asciiQuote matches the ASCII quoting "`foo'"; curlyQuote the
// Unicode form "‘foo’".
var (
	asciiQuote = regexp.MustCompile("`([^`'\n]{1,120})'")
	curlyQuote = regexp.MustCompile("‘([^‘’\n]{1,120})’")
)

// convertQuotes renders Info's inline quotes as Markdown backticks
// for code-like content (identifiers, flags, paths) and keeps the
// typographic quotes for plain prose.
func convertQuotes(text string) string {
	text = asciiQuote.ReplaceAllStringFunc(text, func(m string) string {
		inner := asciiQuote.FindStringSubmatch(m)[1]
		if codeLike(inner) {
			return "`" + inner + "`"
		}
		return "‘" + inner + "’"
	})
	text = curlyQuote.ReplaceAllStringFunc(text, func(m string) string {
		inner := curlyQuote.FindStringSubmatch(m)[1]
		if codeLike(inner) {
			return "`" + inner + "`"
		}
		return m
	})
	return text
}

// codeLike reports whether quoted content renders as inline code.
// Texinfo uses the single quotes exclusively for code (identifiers,
// flags, paths, commands) while prose quoting uses the double
// quotes, so everything ASCII is code. Content with wide characters
// is a translated name or quotation and keeps its quotes.
func codeLike(s string) bool {
	for _, r := range s {
		if isCJK(r) {
			return false
		}
	}
	return true
}

// displayWidth is the width of a string in terminal columns: wide
// (CJK) characters count as two columns, everything else as one.
// Texinfo underlines match the display width of their headings.
func displayWidth(s string) int {
	w := 0
	for _, r := range s {
		if isCJK(r) {
			w += 2
		} else {
			w++
		}
	}
	return w
}
