// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package sexp reads Scheme with positions and edits it by the smallest
// possible text change. It never re-serializes a form: every edit is an
// insertion, a removal or a replacement of a byte range of the source,
// so comments, indentation and quoting style survive untouched.
//
// The reader keeps whitespace and comments as nodes, so that a form's
// surroundings can be edited too (removing an item takes the comment that
// trailed it). It knows lists, vectors and bytevectors, strings, characters,
// booleans, numbers, symbols, the quote read macros (' ` , ,@) and the
// Guix ones (#~ #$ #$@ $#), line and block comments and #; datum comments.
package sexp

// Kind tells what a Node is.
type Kind uint8

const (
	File       Kind = iota // the root; its Children are the top-level forms
	List                   // (…) with any prefix, including vectors #(…) and #vu8(…)
	Symbol                 // foo, %bar, ..., a keyword #:baz, the dot of pairs
	String                 // "…" with Scheme escapes
	Number                 // 42, -1.5e3, 1/2, #x1f
	Bool                   // #t #f #true #false
	Char                   // #\a #\space #\( #\x41
	Quote                  // 'x  `x  ,x  ,@x  #~(…)  #$…  #$@…  $#
	Comment                // ; … to the end of the line, or #| … |#
	Whitespace             // a run of blanks, tabs and newlines
)

// Node is one form or one piece of trivia of the source, with the byte
// range it occupies. Start is inclusive, End exclusive.
type Node struct {
	Kind     Kind
	Text     string // atoms, comments and whitespace verbatim; empty otherwise
	Start    int
	End      int
	Children []*Node // List: elements; Quote: [the prefixed form]; File: forms and trivia
	Open     int     // List: offset of the "("; Quote: offset of the prefix
	Close    int     // List: offset of the ")"; Quote: same as Open
	Prefix   string  // List: "", "#", "#vu8"; Quote: "'", "`", ",", ",@", "#~", "#$", "#$@", "$#"
	forms    []*Node // non-trivia children populated at parse time (immutable)
}

// Source is a parsed file.
type Source struct {
	Data  []byte
	Root  *Node
	lines []int // the offset of each line's first byte
}

// ParseError locates a reader failure at a one-based line and column.
type ParseError struct {
	Line, Col int
	Message   string
}

// Parse reads src. An unterminated string, comment or list is an error
// naming its line and column.
func Parse(src []byte) (*Source, error) { return parseSource(src) }

// LineCol gives the 1-based line and column of a byte offset.
func (s *Source) LineCol(off int) (line, col int) { return sourceLineCol(s, off) }

// Pairs is Node.Pairs with the source text of a nested list or quoted
// value in Value.Value: the file's bytes are what the value cell shows.
func (s *Source) Pairs(n *Node) ([]Pair, error) { return pairsOf(n, s.Data) }

// Offset is the byte offset of a 1-based line and column, or len(Data).
func (s *Source) Offset(line, col int) int { return sourceOffset(s, line, col) }

// Forms returns the node's children that are forms, without trivia.
func (n *Node) Forms() []*Node { return formsOf(n) }

// LeadingComments returns the contiguous standalone documentation comments
// above a direct child in source order. Blank lines and single-semicolon
// comments end the block. accept may further limit which comments belong.
func (n *Node) LeadingComments(child *Node, accept func(string) bool) []*Node {
	return leadingComments(n, child, accept)
}

// Head is the head symbol of a list, "" when its first form is not a
// symbol.
func (n *Node) Head() string { return headOf(n) }

// IsList reports whether n is a list whose head is head.
func (n *Node) IsList(head string) bool { return isList(n, head) }

// SingleArgument returns x in (head x). Vectors and other arities return nil.
func (n *Node) SingleArgument(head string) *Node {
	if !n.IsList(head) || n.Prefix != "" {
		return nil
	}
	forms := n.Forms()
	if len(forms) != 2 {
		return nil
	}
	return forms[1]
}

// WithHead returns the direct children that are lists with the head.
func (n *Node) WithHead(head string) []*Node { return withHead(n, head) }

// Find descends by heads: the first child list with path[0], inside it
// the first with path[1], and so on. It returns nil when none is found.
func (n *Node) Find(path ...string) *Node { return findPath(n, path...) }

// Define returns the top-level (define name …) of a File node.
func (n *Node) Define(name string) *Node { return defineOf(n, name) }

// DefineName returns the declared symbol of a variable, procedure or syntax definition.
func (n *Node) DefineName() (string, bool) {
	forms := n.definitionForms()
	if len(forms) < 2 {
		return "", false
	}
	target := forms[1]
	if target.Kind == Symbol {
		return target.Text, true
	}
	if target.Kind == List && target.Prefix == "" {
		if head := formsOf(target); len(head) > 0 && head[0].Kind == Symbol {
			return head[0].Text, true
		}
	}
	return "", false
}

// VariableDefinition returns the name and expression of a variable definition.
// Procedures, syntax definitions and data have no variable value here.
func (n *Node) VariableDefinition() (name, value *Node) {
	forms := n.definitionForms()
	if len(forms) != 3 || forms[0].Text == "define-syntax" || forms[1].Kind != Symbol {
		return nil, nil
	}
	return forms[1], forms[2]
}

func (n *Node) definitionForms() []*Node {
	if n == nil || n.Kind != List || n.Prefix != "" {
		return nil
	}
	switch n.Head() {
	case "define", "define*", "define-public", "define-syntax":
		return n.Forms()
	}
	return nil
}

// Defines lists the names of a File node's top-level defines, in order.
func (n *Node) Defines() []string { return definesOf(n) }

// Value is the string content of a String node, escapes resolved.
func (n *Node) Value() (string, bool) { return stringValue(n) }

// Item is a string element of a list with its node, so it can be replaced.
type Item struct {
	Value string
	Node  *Node
}

// Pair is one (KEY . VALUE) element of an association list. KEY is a
// string or a symbol; VALUE is any data element, and its Node carries the
// kind. Value.Value is the decoded text of a string, the atom text of a
// symbol, number or boolean, and the source text of a nested list or
// quoted value when the pairs were read through Source.Pairs.
type Pair struct {
	Key   Item
	Value Item
}

// Strings returns the String elements of a list, in order, past a
// leading `list` constructor. A list whose data elements are not all
// strings returns ErrUnsupportedShape; the quote prefix of the list, if
// any, is irrelevant.
func (n *Node) Strings() ([]Item, error) { return stringsOf(n) }

// Pairs returns the data elements of a list of (KEY . VALUE) pairs, past a
// leading `list` constructor. The key is a string or a symbol; the value
// is any data element, and Value.Node says which. A nested list or quoted
// value has no text here: read the pairs through Source.Pairs for that.
func (n *Node) Pairs() ([]Pair, error) { return pairsOf(n, nil) }

// QuoteString makes a Scheme string literal of s, escaping only `"` and `\`.
func QuoteString(s string) string { return quoteString(s) }

// Insert returns src with text inserted at off.
func Insert(src []byte, off int, text []byte) []byte { return insertBytes(src, off, text) }

// Remove returns src without the bytes of [start, end).
func Remove(src []byte, start, end int) []byte { return removeBytes(src, start, end) }

// Replace returns src with the bytes of [start, end) replaced by text.
func Replace(src []byte, start, end int, text []byte) []byte {
	return replaceBytes(src, start, end, text)
}

// AppendItem adds item before the list's closing parenthesis, on a new
// line indented like its last element when the elements are on separate
// lines, or after one space when they share a line. A comment that ends
// the last element's line stays above the new item. Items are the list's
// data elements: a leading `list` constructor is not one, as in Strings.
func AppendItem(src []byte, list *Node, item string) ([]byte, error) {
	return appendItem(src, list, item)
}

// RemoveItem takes out the list's data element at index i together with
// the whitespace and comments that follow it (those that precede it,
// when it is the last).
func RemoveItem(src []byte, list *Node, i int) ([]byte, error) { return removeItem(src, list, i) }

// ReplaceItem substitutes the list's element at index i by text.
func ReplaceItem(src []byte, list *Node, i int, text string) ([]byte, error) {
	return replaceItem(src, list, i, text)
}

// SetString replaces a String node by the literal of value.
func SetString(src []byte, node *Node, value string) ([]byte, error) {
	return setString(src, node, value)
}

// CommentOut disables the form n. When n owns whole lines (blanks only
// before it on its first line, blanks or a comment after it on its
// last), each of its lines gets ";;" after its indentation, the style of
// the configuration's toggles; otherwise n is wrapped in a #| … |# block
// comment. The result parses with a Comment node in n's place whose Start
// and End are the span Uncomment takes. A node that is already commented
// is ErrValidation.
func CommentOut(src []byte, n *Node) ([]byte, error) { return commentOut(src, n) }

// Uncomment reverses CommentOut on the commented span [start, end) of
// src: a #| … |# block loses its delimiters, or every line of the span
// loses its ";;" and one following blank after its indentation. Any
// other span is ErrValidation.
func Uncomment(src []byte, start, end int) ([]byte, error) { return uncomment(src, start, end) }

// Imbalance is one unbalanced parenthesis or bracket of a file.
type Imbalance struct {
	Line, Col int
	Message   string
}

// Balance scans Scheme the way `blue check` does: ( with ) and [ with ],
// skipping strings, characters, and `;` and #| |# comments. An empty
// result means balance. It does not report unterminated strings.
func Balance(src []byte) []Imbalance { return balance(src) }
