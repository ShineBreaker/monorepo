// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package guixdoc is the offline GNU Info documentation engine. Guix
// ships complete manuals under the profile's share/info directory; this
// package discovers, parses and indexes them lazily, converts nodes to
// Markdown with stable symbol anchors, resolves Scheme symbols and
// concepts through the manuals' indices, maps nodes between the English
// and Chinese manuals and answers full-text search. It depends only on
// the Go standard library.
package guixdoc

import "sync"

// Known manuals and languages.
const (
	ManualGuix     = "guix"
	ManualCookbook = "guix-cookbook"
	LangZhCN       = "zh_CN"
	LangEn         = "en"
)

// MenuItem is one entry of a node's "* Menu:" section. Manual is set
// for cross-manual targets (the "(guix-cookbook)…" form) and empty for
// nodes of the same manual.
type MenuItem struct {
	Label       string
	NodeName    string
	Manual      string
	Description string
}

// TOCItem is a node of the manual's topic tree, built from the Top
// node's menu downwards. Index and license appendix nodes are present
// as leaves but never expanded.
type TOCItem struct {
	NodeName    string
	Title       string
	Description string
	Children    []*TOCItem
}

// IndexEntry is one line of a manual's programming or concept index.
// Kind is "prog" for the programming index (Scheme variables, data
// types, procedures) and "concept" for the concept index.
type IndexEntry struct {
	Term     string
	NodeName string
	Line     int
	Kind     string
}

// Node is one Info node with its navigation links, the verbatim text
// (RawText, header and menu included, for source viewing) and the
// Markdown rendering (menus stripped, links rewritten as info:// URLs).
type Node struct {
	Manual      string
	Lang        string
	Name        string
	Title       string
	Next        string
	Prev        string
	Up          string
	Breadcrumbs []string
	RawText     string
	Markdown    string
	Menu        []MenuItem
}

// SearchHit is one match of Search. MatchKind is "symbol" for a
// programming index term, "concept" for a concept index term, "title"
// for a node title or name, "body" for node text. Anchor is the
// Markdown anchor of the defining heading for symbol hits.
type SearchHit struct {
	Manual    string
	Lang      string
	NodeName  string
	Title     string
	Snippet   string
	MatchKind string
	Anchor    string
	Score     int
}

// QuickGuide is a curated beginner guide entry. Manual and NodeName
// name the resolved node (already validated against the loaded
// manuals); FallbackEn is the English node name, useful when the
// localized manual does not have the node.
type QuickGuide struct {
	ID         string
	Title      string
	Summary    string
	Manual     string
	NodeName   string
	FallbackEn string
}

// Library is a set of Info directories with lazily loaded manuals.
// Open is instant; the first query of a (manual, lang) pair loads and
// indexes it. The zero value is not usable; construct with Open.
// Library is safe for concurrent use.
type Library struct {
	dirs    []string
	mu      sync.RWMutex
	manuals map[manualKey]*manual
	exist   map[manualKey]bool
}

type manualKey struct {
	manual string
	lang   string
}

// DefaultDirs returns the Info directories to read manuals from, in
// priority order: every existing $INFOPATH entry, the user's Guix
// checkout profile, the system profile and /usr/share/info. Missing or
// duplicate directories are dropped.
func DefaultDirs() []string {
	return defaultDirs()
}

// Open returns a Library reading the given directories in priority
// order, or DefaultDirs when none are given. It performs no I/O beyond
// directory discovery: manuals load on first use.
func Open(dirs ...string) *Library {
	if len(dirs) == 0 {
		dirs = DefaultDirs()
	}
	return &Library{
		dirs:    dirs,
		manuals: map[manualKey]*manual{},
		exist:   map[manualKey]bool{},
	}
}

// Available reports whether any Guix manual (English or Chinese,
// reference or cookbook) is present in the library's directories.
func (l *Library) Available() bool {
	for _, manual := range []string{ManualGuix, ManualCookbook} {
		for _, lang := range []string{LangZhCN, LangEn} {
			if l.HasManual(manual, lang) {
				return true
			}
		}
	}
	return false
}

// HasManual reports whether the main file of the manual in the given
// language exists in any of the library's directories.
func (l *Library) HasManual(manual, lang string) bool {
	key := manualKey{manual, lang}
	l.mu.RLock()
	if ok, done := l.exist[key]; done {
		l.mu.RUnlock()
		return ok
	}
	l.mu.RUnlock()

	path, _ := l.findMainFile(manual, lang)
	ok := path != ""

	l.mu.Lock()
	l.exist[key] = ok
	l.mu.Unlock()
	return ok
}

// TOC returns the topic tree of the manual, built from the Top node's
// menu. It is nil when the manual is missing.
func (l *Library) TOC(manual, lang string) []*TOCItem {
	m := l.load(manual, lang)
	if m == nil {
		return nil
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.toc == nil {
		m.toc = buildTOC(m)
	}
	return m.toc
}

// Node returns the named node of the manual in the given language,
// rendered to Markdown. When the name does not exist in that language,
// the equivalent node of the other language is resolved (by exact name,
// shared index symbols, structure or position) and returned with the
// requested language's content, falling back to the English text when
// the translation has no counterpart at all. The boolean is false only
// when neither language can serve the node.
func (l *Library) Node(manual, lang, name string) (*Node, bool) {
	if n, ok := l.directNode(manual, lang, name); ok {
		return n, true
	}
	other := LangEn
	if lang == LangEn {
		other = LangZhCN
	}
	// The caller often passes English node names (they come from code or
	// links) for a localized UI: resolve through the other manual.
	if mapped, ok := l.EquivalentNode(manual, other, name, lang); ok {
		if n, ok := l.directNode(manual, lang, mapped); ok {
			return n, true
		}
	}
	// Last resort: the node exists only in the other language.
	return l.directNode(manual, other, name)
}

func (l *Library) directNode(manual, lang, name string) (*Node, bool) {
	m := l.load(manual, lang)
	if m == nil {
		return nil, false
	}
	m.mu.RLock()
	raw, ok := m.nodes[name]
	hdr := m.headers[name]
	m.mu.RUnlock()
	if !ok {
		return nil, false
	}
	menu, menuStart := parseMenu(raw.body)
	title := nodeTitle(raw.body)
	return &Node{
		Manual:      manual,
		Lang:        lang,
		Name:        name,
		Title:       title,
		Next:        hdr.next,
		Prev:        hdr.prev,
		Up:          hdr.up,
		Breadcrumbs: breadcrumbs(m, name),
		RawText:     raw.raw,
		Markdown:    infoToMarkdown(manual, raw.body, menuStart),
		Menu:        menu,
	}, true
}

// EquivalentNode maps a node name between the zh_CN and en manuals of
// the same manual family. It tries, in order: the identical name in the
// target manual (untranslated nodes keep English names), the shared
// programming index symbols pointing at both nodes, the structural
// position inside the Top-down menu tree and the relative position in
// the node sequence. It returns false when nothing plausible matches.
func (l *Library) EquivalentNode(manual, fromLang, name, toLang string) (string, bool) {
	from := l.load(manual, fromLang)
	to := l.load(manual, toLang)
	if from == nil || to == nil {
		return "", false
	}
	from.mu.RLock()
	_, exists := from.nodes[name]
	from.mu.RUnlock()
	if !exists {
		return "", false
	}
	return equivalentNode(from, to, name)
}

// LookupSymbol resolves a Scheme symbol (variable, data type,
// procedure) through the programming index of the guix manual in the
// preferred language, then in English. Names are matched
// case-insensitively; when the exact term is missing, the
// "-service-type"/"-configuration" suffixes and angle brackets are
// added or stripped. It returns the manual, the node documenting the
// symbol and the Markdown anchor of its definition heading.
func (l *Library) LookupSymbol(lang, symbol string) (manual, nodeName, anchor string, ok bool) {
	return l.lookupSymbol(lang, symbol)
}

// LookupConcept resolves a concept through the concept index, like
// LookupSymbol. The anchor is empty: concept entries point at nodes,
// not at definition headings.
func (l *Library) LookupConcept(lang, term string) (manual, nodeName, anchor string, ok bool) {
	return l.lookupIndex(lang, term, "concept")
}

// Search looks for query in the manuals of the given language (English
// as fallback), ranking symbol and concept index matches above title
// and body matches. At most limit hits are returned; a non-positive
// limit means 20. Hits are sorted by score, best first.
func (l *Library) Search(lang, query string, limit int) []SearchHit {
	return l.search(lang, query, limit)
}

// QuickGuides returns the curated beginner guides of the language,
// pointing at nodes verified to exist in the loaded manuals (falling
// back to the English node when the translation lacks it).
func (l *Library) QuickGuides(lang string) []QuickGuide {
	return l.quickGuides(lang)
}

// load returns the parsed manual for the key, loading it on first use,
// or nil when the manual is not present.
func (l *Library) load(manual, lang string) *manual {
	key := manualKey{manual, lang}
	l.mu.RLock()
	m, done := l.manuals[key]
	l.mu.RUnlock()
	if done {
		return m
	}

	if !l.HasManual(manual, lang) {
		l.mu.Lock()
		l.manuals[key] = nil
		l.mu.Unlock()
		return nil
	}
	loaded := loadManual(l.dirs, manual, lang)

	l.mu.Lock()
	l.manuals[key] = loaded
	l.mu.Unlock()
	return loaded
}
