package sexp

import (
	"fmt"
	"slices"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// maxDepth bounds recursion so that a hostile input cannot exhaust the
// goroutine stack. Real configuration files nest a few dozen levels.
const maxDepth = 10000

type parser struct {
	src   []byte
	pos   int
	depth int
}

// Parse reads src into a tree that covers every byte. Errors name the
// 1-based line and column of the construct that cannot be read.
func parseSource(src []byte) (*Source, error) {
	p := &parser{src: src}
	root := &Node{Kind: File, Start: 0, End: len(src)}
	children, err := p.parseFile()
	if err != nil {
		return nil, err
	}
	root.Children = children
	root.forms = filterForms(children)
	return &Source{Data: src, Root: root, lines: lineOffsets(src)}, nil
}

func (p *parser) parseFile() ([]*Node, error) {
	var nodes []*Node
	for p.pos < len(p.src) {
		if c := p.src[p.pos]; c == ')' || c == ']' {
			return nil, p.errAt(p.pos, "多余的右括号 %c", c)
		}
		n, err := p.parseNode()
		if err != nil {
			return nil, err
		}
		nodes = append(nodes, n)
	}
	return nodes, nil
}

func (p *parser) parseNode() (*Node, error) {
	if p.pos >= len(p.src) {
		return nil, p.errAt(p.pos, "意外的文件结尾")
	}
	switch c := p.src[p.pos]; {
	case isSpace(c):
		return p.parseWhitespace(), nil
	case c == ';':
		return p.parseLineComment(), nil
	case c == '"':
		return p.parseString()
	case c == '(':
		return p.parseList("", p.pos, p.pos, ')')
	case c == '[':
		return p.parseList("", p.pos, p.pos, ']')
	case c == '\'' || c == '`':
		return p.parseQuote(string(c))
	case c == ',':
		if p.pos+1 < len(p.src) && p.src[p.pos+1] == '@' {
			return p.parseQuote(",@")
		}
		return p.parseQuote(",")
	case c == '$':
		if p.pos+1 < len(p.src) && p.src[p.pos+1] == '#' {
			return p.parseQuote("$#")
		}
		return p.parseAtom()
	case c == '#':
		return p.parseHash()
	case c == ')' || c == ']':
		return nil, p.errAt(p.pos, "多余的右括号 %c", c)
	default:
		return p.parseAtom()
	}
}

func (p *parser) parseHash() (*Node, error) {
	start := p.pos
	if p.pos+1 >= len(p.src) {
		return p.parseAtom()
	}
	switch c := p.src[p.pos+1]; {
	case c == '(':
		return p.parseList("#", start, p.pos+1, ')')
	case c == '\\':
		return p.parseChar()
	case c == ';':
		return p.parseDatumComment()
	case c == '|':
		return p.parseBlockComment()
	case c == '~':
		return p.parseQuote("#~")
	case c == '$':
		if p.pos+2 < len(p.src) && p.src[p.pos+2] == '@' {
			return p.parseQuote("#$@")
		}
		return p.parseQuote("#$")
	}
	if hasPrefixFold(p.src[p.pos:], "#vu8(") {
		return p.parseList("#vu8", start, p.pos+4, ')')
	}
	return p.parseAtom()
}

func (p *parser) parseList(prefix string, start, open int, close byte) (*Node, error) {
	if err := p.enter(start); err != nil {
		return nil, err
	}
	defer func() { p.depth-- }()

	p.pos = open + 1
	var children []*Node
	for {
		if p.pos >= len(p.src) {
			return nil, p.errAt(start, "列表未闭合，缺少 %c", close)
		}
		if c := p.src[p.pos]; c == ')' || c == ']' {
			if c != close {
				return nil, p.errAt(p.pos, "括号不匹配，期望 %c，遇到 %c", close, c)
			}
			closePos := p.pos
			p.pos++
			return &Node{
				Kind:     List,
				Start:    start,
				End:      p.pos,
				Children: children,
				Open:     open,
				Close:    closePos,
				Prefix:   prefix,
				forms:    filterForms(children),
			}, nil
		}
		n, err := p.parseNode()
		if err != nil {
			return nil, err
		}
		children = append(children, n)
	}
}

func (p *parser) parseQuote(prefix string) (*Node, error) {
	start := p.pos
	if err := p.enter(start); err != nil {
		return nil, err
	}
	defer func() { p.depth-- }()
	p.pos += len(prefix)
	for p.pos < len(p.src) {
		switch c := p.src[p.pos]; {
		case isSpace(c):
			p.skipWhitespace()
		case c == ';':
			p.skipLineComment()
		case c == '#' && p.pos+1 < len(p.src) && p.src[p.pos+1] == '|':
			if _, err := p.skipBlockComment(); err != nil {
				return nil, err
			}
		case c == '#' && p.pos+1 < len(p.src) && p.src[p.pos+1] == ';':
			if _, err := p.parseDatumComment(); err != nil {
				return nil, err
			}
		default:
			goto datum
		}
	}

datum:
	if p.pos >= len(p.src) {
		return nil, p.errAt(start, "读取宏 %s 后缺少 datum", prefix)
	}
	if c := p.src[p.pos]; c == ')' || c == ']' {
		return nil, p.errAt(p.pos, "读取宏 %s 后缺少 datum", prefix)
	}
	child, err := p.parseNode()
	if err != nil {
		return nil, err
	}
	return &Node{
		Kind:     Quote,
		Start:    start,
		End:      child.End,
		Children: []*Node{child},
		Open:     start,
		Close:    start,
		Prefix:   prefix,
	}, nil
}

func (p *parser) parseWhitespace() *Node {
	start := p.pos
	for p.pos < len(p.src) && isSpace(p.src[p.pos]) {
		p.pos++
	}
	return &Node{Kind: Whitespace, Text: string(p.src[start:p.pos]), Start: start, End: p.pos}
}

func (p *parser) skipWhitespace() {
	for p.pos < len(p.src) && isSpace(p.src[p.pos]) {
		p.pos++
	}
}

func (p *parser) parseLineComment() *Node {
	start := p.pos
	for p.pos < len(p.src) && p.src[p.pos] != '\n' && p.src[p.pos] != '\r' {
		p.pos++
	}
	return &Node{Kind: Comment, Text: string(p.src[start:p.pos]), Start: start, End: p.pos}
}

func (p *parser) skipLineComment() {
	for p.pos < len(p.src) && p.src[p.pos] != '\n' && p.src[p.pos] != '\r' {
		p.pos++
	}
}

func (p *parser) parseBlockComment() (*Node, error) {
	start := p.pos
	depth := 1
	p.pos += 2
	for p.pos < len(p.src) {
		switch {
		case p.pos+1 < len(p.src) && p.src[p.pos] == '#' && p.src[p.pos+1] == '|':
			depth++
			p.pos += 2
		case p.pos+1 < len(p.src) && p.src[p.pos] == '|' && p.src[p.pos+1] == '#':
			depth--
			p.pos += 2
			if depth == 0 {
				return &Node{Kind: Comment, Text: string(p.src[start:p.pos]), Start: start, End: p.pos}, nil
			}
		default:
			p.pos++
		}
	}
	return nil, p.errAt(start, "块注释未闭合")
}

func (p *parser) skipBlockComment() (int, error) {
	n, err := p.parseBlockComment()
	if err != nil {
		return 0, err
	}
	return n.End, nil
}

func (p *parser) parseDatumComment() (*Node, error) {
	start := p.pos
	if err := p.enter(start); err != nil {
		return nil, err
	}
	defer func() { p.depth-- }()
	p.pos += 2
	for {
		if p.pos >= len(p.src) {
			return nil, p.errAt(start, "datum 注释后缺少 datum")
		}
		switch c := p.src[p.pos]; {
		case isSpace(c):
			p.skipWhitespace()
		case c == ';':
			p.skipLineComment()
		case c == '#' && p.pos+1 < len(p.src) && p.src[p.pos+1] == '|':
			if _, err := p.skipBlockComment(); err != nil {
				return nil, err
			}
		case c == '#' && p.pos+1 < len(p.src) && p.src[p.pos+1] == ';':
			if _, err := p.parseDatumComment(); err != nil {
				return nil, err
			}
		case c == ')' || c == ']':
			return nil, p.errAt(p.pos, "datum 注释后缺少 datum")
		default:
			goto datum
		}
	}

datum:
	child, err := p.parseNode()
	if err != nil {
		return nil, err
	}
	return &Node{Kind: Comment, Text: string(p.src[start:child.End]), Start: start, End: child.End}, nil
}

func (p *parser) parseString() (*Node, error) {
	start := p.pos
	p.pos++
	for p.pos < len(p.src) {
		switch p.src[p.pos] {
		case '"':
			p.pos++
			return &Node{Kind: String, Text: string(p.src[start:p.pos]), Start: start, End: p.pos}, nil
		case '\\':
			p.pos++
			if p.pos < len(p.src) {
				if p.src[p.pos] == '\r' && p.pos+1 < len(p.src) && p.src[p.pos+1] == '\n' {
					p.pos += 2
				} else {
					p.pos++
				}
			}
		default:
			p.pos++
		}
	}
	return nil, p.errAt(start, "字符串未闭合")
}

func (p *parser) parseChar() (*Node, error) {
	start := p.pos
	p.pos += 2
	if p.pos >= len(p.src) {
		return nil, p.errAt(start, "字符字面量未完成")
	}
	c := p.src[p.pos]
	if c == '\n' || c == '\r' {
		return nil, p.errAt(start, "字符字面量未完成")
	}
	if isSpace(c) || isDelimiter(c) {
		p.pos++
	} else {
		for p.pos < len(p.src) && !isDelimiter(p.src[p.pos]) {
			p.pos++
		}
	}
	return &Node{Kind: Char, Text: string(p.src[start:p.pos]), Start: start, End: p.pos}, nil
}

func (p *parser) parseAtom() (*Node, error) {
	start := p.pos
	if p.src[p.pos] == '|' {
		p.pos++
		for p.pos < len(p.src) {
			if p.src[p.pos] == '\\' && p.pos+1 < len(p.src) {
				p.pos += 2
				continue
			}
			if p.src[p.pos] == '|' {
				p.pos++
				break
			}
			p.pos++
		}
		return &Node{Kind: Symbol, Text: string(p.src[start:p.pos]), Start: start, End: p.pos}, nil
	}
	for p.pos < len(p.src) && !isDelimiter(p.src[p.pos]) {
		p.pos++
	}
	if p.pos == start {
		p.pos++
	}
	text := string(p.src[start:p.pos])
	return &Node{Kind: classifyAtom(text), Text: text, Start: start, End: p.pos}, nil
}

func classifyAtom(s string) Kind {
	switch strings.ToLower(s) {
	case "#t", "#true", "#f", "#false":
		return Bool
	}
	if isNumber(s) {
		return Number
	}
	return Symbol
}

func isNumber(s string) bool {
	radix := 10
	for strings.HasPrefix(s, "#") {
		s = s[1:]
		consumed := false
		for s != "" {
			switch s[0] {
			case 'b', 'B':
				radix = 2
			case 'o', 'O':
				radix = 8
			case 'd', 'D':
				radix = 10
			case 'x', 'X':
				radix = 16
			case 'e', 'E', 'i', 'I':
			default:
				goto prefixes
			}
			consumed = true
			s = s[1:]
		}
	prefixes:
		if !consumed {
			return false
		}
	}
	if s == "" {
		return false
	}
	if s[0] == '+' || s[0] == '-' {
		s = s[1:]
	}
	if s == "" {
		return false
	}
	switch strings.ToLower(s) {
	case "inf.0", "nan.0":
		return true
	}
	if i := strings.IndexByte(s, '/'); i >= 0 {
		return i > 0 && i < len(s)-1 && digitsRadix(s[:i], radix) && digitsRadix(s[i+1:], radix)
	}
	if radix != 10 {
		return digitsRadix(s, radix)
	}
	return isDecimal(s)
}

func digitsRadix(s string, radix int) bool {
	if s == "" {
		return false
	}
	for i := 0; i < len(s); i++ {
		c := s[i]
		var v int
		switch {
		case c >= '0' && c <= '9':
			v = int(c - '0')
		case c >= 'a' && c <= 'f':
			v = int(c-'a') + 10
		case c >= 'A' && c <= 'F':
			v = int(c-'A') + 10
		default:
			return false
		}
		if v >= radix {
			return false
		}
	}
	return true
}

func isDecimal(s string) bool {
	if i := strings.IndexAny(s, "eE"); i >= 0 {
		exp := s[i+1:]
		s = s[:i]
		if exp == "" {
			return false
		}
		if exp[0] == '+' || exp[0] == '-' {
			exp = exp[1:]
		}
		if !digitsRadix(exp, 10) {
			return false
		}
	}
	if s == "" {
		return false
	}
	if i := strings.IndexByte(s, '.'); i >= 0 {
		if strings.IndexByte(s[i+1:], '.') >= 0 {
			return false
		}
		before, after := s[:i], s[i+1:]
		if before == "" && after == "" {
			return false
		}
		if before != "" && !digitsRadix(before, 10) {
			return false
		}
		if after != "" && !digitsRadix(after, 10) {
			return false
		}
		return true
	}
	return digitsRadix(s, 10)
}

func (e *ParseError) Error() string {
	return fmt.Sprintf("第 %d 行第 %d 列: %s", e.Line, e.Col, e.Message)
}

func (p *parser) errAt(off int, format string, args ...any) error {
	line, col := offsetLineCol(lineOffsets(p.src), len(p.src), off)
	return &ParseError{Line: line, Col: col, Message: fmt.Sprintf(format, args...)}
}

func (p *parser) enter(off int) error {
	if p.depth >= maxDepth {
		return p.errAt(off, "嵌套超过 %d 层", maxDepth)
	}
	p.depth++
	return nil
}

func hasPrefixFold(src []byte, prefix string) bool {
	if len(src) < len(prefix) {
		return false
	}
	for i := 0; i < len(prefix); i++ {
		a, b := src[i], prefix[i]
		if a >= 'A' && a <= 'Z' {
			a += 'a' - 'A'
		}
		if b >= 'A' && b <= 'Z' {
			b += 'a' - 'A'
		}
		if a != b {
			return false
		}
	}
	return true
}

func isSpace(c byte) bool {
	switch c {
	case ' ', '\t', '\n', '\r', '\f', '\v':
		return true
	}
	return false
}

func isDelimiter(c byte) bool {
	switch c {
	case ' ', '\t', '\n', '\r', '\f', '\v',
		'(', ')', '[', ']', '"', ';', '\'', '`', ',', '|':
		return true
	}
	return false
}

func lineOffsets(src []byte) []int {
	lines := []int{0}
	for i, c := range src {
		if c == '\n' {
			lines = append(lines, i+1)
		}
	}
	return lines
}

func offsetLineCol(lines []int, size, off int) (line, col int) {
	if off < 0 {
		off = 0
	}
	if off > size {
		off = size
	}
	i := sort.Search(len(lines), func(i int) bool { return lines[i] > off }) - 1
	if i < 0 {
		i = 0
	}
	return i + 1, off - lines[i] + 1
}

// LineCol gives the 1-based line and column of a byte offset.
func sourceLineCol(s *Source, off int) (line, col int) {
	if s == nil {
		return 1, 1
	}
	return offsetLineCol(s.lines, len(s.Data), off)
}

// Offset is the byte offset of a 1-based line and column, or len(Data).
func sourceOffset(s *Source, line, col int) int {
	if s == nil {
		return 0
	}
	if line < 1 || line > len(s.lines) {
		return len(s.Data)
	}
	if col < 1 {
		col = 1
	}
	off := s.lines[line-1] + col - 1
	if off > len(s.Data) {
		return len(s.Data)
	}
	return off
}

// Forms returns the node's children that are forms, without trivia.
func formsOf(n *Node) []*Node {
	if n == nil {
		return nil
	}
	if n.forms != nil {
		return n.forms
	}
	return filterForms(n.Children)
}

func filterForms(children []*Node) []*Node {
	forms := make([]*Node, 0, len(children))
	for _, c := range children {
		if c.Kind == Whitespace || c.Kind == Comment {
			continue
		}
		forms = append(forms, c)
	}
	return forms
}

// Head is the head symbol of a list, "" when its first form is not a
// symbol.
func headOf(n *Node) string {
	if n == nil || n.Kind != List {
		return ""
	}
	for _, c := range n.Children {
		if c.Kind == Whitespace || c.Kind == Comment {
			continue
		}
		if c.Kind == Symbol {
			return c.Text
		}
		return ""
	}
	return ""
}

// IsList reports whether n is a list whose head is head.
func isList(n *Node, head string) bool {
	return n != nil && n.Kind == List && headOf(n) == head
}

// WithHead returns the direct children that are lists with the head.
func withHead(n *Node, head string) []*Node {
	if n == nil {
		return nil
	}
	var out []*Node
	for _, c := range formsOf(n) {
		if isList(c, head) {
			out = append(out, c)
		}
	}
	return out
}

// Find descends by heads: the first child list with path[0], inside it
// the first with path[1], and so on. It returns nil when none is found.
func findPath(n *Node, path ...string) *Node {
	cur := n
	for _, head := range path {
		if cur == nil {
			return nil
		}
		var next *Node
		for _, c := range formsOf(cur) {
			if isList(c, head) {
				next = c
				break
			}
		}
		if next == nil {
			return nil
		}
		cur = next
	}
	return cur
}

// Define returns the top-level (define name …) of a File node.
func defineOf(n *Node, name string) *Node {
	if n == nil {
		return nil
	}
	for _, c := range formsOf(n) {
		if got, ok := c.DefineName(); ok && got == name {
			return c
		}
	}
	return nil
}

// Defines lists the names of a File node's top-level defines, in order.
func definesOf(n *Node) []string {
	if n == nil {
		return nil
	}
	var names []string
	for _, c := range formsOf(n) {
		if name, ok := c.DefineName(); ok {
			names = append(names, name)
		}
	}
	return names
}

// Value is the string content of a String node, escapes resolved.
func stringValue(n *Node) (string, bool) {
	if n == nil || n.Kind != String || len(n.Text) < 2 || n.Text[0] != '"' || n.Text[len(n.Text)-1] != '"' {
		return "", false
	}
	body := n.Text[1 : len(n.Text)-1]
	var b strings.Builder
	for i := 0; i < len(body); {
		c := body[i]
		if c != '\\' {
			b.WriteByte(c)
			i++
			continue
		}
		i++
		if i >= len(body) {
			return "", false
		}
		switch body[i] {
		case '"':
			b.WriteByte('"')
			i++
		case '\\':
			b.WriteByte('\\')
			i++
		case 'n':
			b.WriteByte('\n')
			i++
		case 't':
			b.WriteByte('\t')
			i++
		case 'r':
			b.WriteByte('\r')
			i++
		case 'a':
			b.WriteByte('\a')
			i++
		case 'b':
			b.WriteByte('\b')
			i++
		case '0':
			b.WriteByte(0)
			i++
		case 'x', 'X':
			i++
			value, digits := 0, 0
			for i < len(body) && digits < 2 && isHexDigit(body[i]) {
				value = value*16 + hexValue(body[i])
				digits++
				i++
			}
			if digits == 0 {
				b.WriteByte('x')
				continue
			}
			if i < len(body) && body[i] == ';' {
				i++
			}
			b.WriteRune(rune(value))
		case '\n':
			i++
			for i < len(body) && (body[i] == ' ' || body[i] == '\t') {
				i++
			}
		case '\r':
			i++
			if i < len(body) && body[i] == '\n' {
				i++
			}
			for i < len(body) && (body[i] == ' ' || body[i] == '\t') {
				i++
			}
		default:
			b.WriteByte(body[i])
			i++
		}
	}
	return b.String(), true
}

func isHexDigit(c byte) bool {
	return c >= '0' && c <= '9' || c >= 'a' && c <= 'f' || c >= 'A' && c <= 'F'
}

func hexValue(c byte) int {
	switch {
	case c >= '0' && c <= '9':
		return int(c - '0')
	case c >= 'a' && c <= 'f':
		return int(c-'a') + 10
	default:
		return int(c-'A') + 10
	}
}

func listValue(n *Node) *Node {
	if n == nil {
		return nil
	}
	if n.Kind == List {
		return n
	}
	if n.Kind == Quote && len(n.Children) == 1 && n.Children[0].Kind == List {
		return n.Children[0]
	}
	return nil
}

// dataForms returns the list's data elements: its forms without a
// leading `list` constructor, which Strings, Pairs and the item edits
// count past.
func dataForms(list *Node) []*Node {
	forms := formsOf(list)
	if len(forms) > 0 && forms[0].Kind == Symbol && forms[0].Text == "list" {
		return forms[1:]
	}
	return forms
}

// dataStart is where the list's data begins: after a `list` head, else
// after the open parenthesis.
func dataStart(list *Node) int {
	forms := formsOf(list)
	if len(forms) > 0 && forms[0].Kind == Symbol && forms[0].Text == "list" {
		return forms[0].End
	}
	return list.Open + 1
}

// Strings returns the String elements of a list, in order. A list whose
// elements are not all strings returns ErrUnsupportedShape; the quote
// prefix of the list, if any, is irrelevant.
func stringsOf(n *Node) ([]Item, error) {
	list := listValue(n)
	if list == nil {
		return nil, fmt.Errorf("不是列表: %w", errs.ErrUnsupportedShape)
	}
	forms := dataForms(list)
	items := make([]Item, 0, len(forms))
	for i, c := range forms {
		if c.Kind != String {
			return nil, fmt.Errorf("第 %d 个元素不是字符串: %w", i+1, errs.ErrUnsupportedShape)
		}
		value, ok := stringValue(c)
		if !ok {
			return nil, fmt.Errorf("第 %d 个字符串无法解析: %w", i+1, errs.ErrUnsupportedShape)
		}
		items = append(items, Item{Value: value, Node: c})
	}
	return items, nil
}

// Pairs returns the elements of a list of (KEY . VALUE) pairs, past a
// leading `list` constructor. KEY is a string or a symbol; VALUE is any
// data element. src is the parsed file's bytes: a nested list or quoted
// value then keeps its source text in Value.Value, while a plain atom
// needs none.
func pairsOf(n *Node, src []byte) ([]Pair, error) {
	list := listValue(n)
	if list == nil {
		return nil, fmt.Errorf("不是列表: %w", errs.ErrUnsupportedShape)
	}
	forms := dataForms(list)
	pairs := make([]Pair, 0, len(forms))
	for i, c := range forms {
		if c.Kind != List {
			return nil, fmt.Errorf("第 %d 个元素不是点对: %w", i+1, errs.ErrUnsupportedShape)
		}
		parts := formsOf(c)
		if len(parts) != 3 || parts[1].Kind != Symbol || parts[1].Text != "." {
			return nil, fmt.Errorf("第 %d 个元素不是 (key . value) 点对: %w", i+1, errs.ErrUnsupportedShape)
		}
		key, ok := pairKeyText(parts[0])
		if !ok {
			return nil, fmt.Errorf("第 %d 个点对的键不是字符串或符号: %w", i+1, errs.ErrUnsupportedShape)
		}
		value, ok := pairValueText(parts[2], src)
		if !ok {
			return nil, fmt.Errorf("第 %d 个点对的值缺失: %w", i+1, errs.ErrUnsupportedShape)
		}
		pairs = append(pairs, Pair{
			Key:   Item{Value: key, Node: parts[0]},
			Value: Item{Value: value, Node: parts[2]},
		})
	}
	return pairs, nil
}

// pairKeyText is the text a pair's key carries: the decoded string, or a
// symbol's name.
func pairKeyText(n *Node) (string, bool) {
	switch n.Kind {
	case String:
		return stringValue(n)
	case Symbol:
		return n.Text, true
	}
	return "", false
}

// pairValueText is the text Pair.Value carries for a value node: decoded
// for a string, the atom text for any other atom, and the source text of
// a nested list or quoted value when src is available.
func pairValueText(n *Node, src []byte) (string, bool) {
	switch n.Kind {
	case String:
		return stringValue(n)
	case Comment, Whitespace, File:
		return "", false
	}
	if src != nil && n.Start >= 0 && n.Start < n.End && n.End <= len(src) {
		return string(src[n.Start:n.End]), true
	}
	return n.Text, true
}

// QuoteString makes a Scheme string literal of s, escaping only `"` and `\`.
func quoteString(s string) string {
	var b strings.Builder
	b.WriteByte('"')
	for i := 0; i < len(s); i++ {
		if s[i] == '"' || s[i] == '\\' {
			b.WriteByte('\\')
		}
		b.WriteByte(s[i])
	}
	b.WriteByte('"')
	return b.String()
}

func leadingComments(parent, target *Node, accept func(string) bool) []*Node {
	if parent == nil || target == nil {
		return nil
	}
	var comments []*Node
	children := parent.Children
	for i := slices.Index(children, target) - 1; i >= 0; i-- {
		n := children[i]
		if n.Kind == Whitespace && strings.Count(n.Text, "\n") <= 1 {
			continue
		}
		if n.Kind != Comment || !strings.HasPrefix(n.Text, ";;") || (accept != nil && !accept(n.Text)) {
			break
		}
		// Code to the left on this line owns its trailing comment.
		if i == 0 {
			if parent.Kind != File {
				break
			}
		} else {
			prev := children[i-1]
			if prev.Kind != Whitespace || (!strings.Contains(prev.Text, "\n") && !(i == 1 && parent.Kind == File)) {
				break
			}
		}
		comments = append(comments, n)
	}
	slices.Reverse(comments)
	return comments
}
