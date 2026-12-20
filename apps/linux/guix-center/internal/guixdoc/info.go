// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixdoc

import (
	"compress/gzip"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"sync"
	"unicode"
	"unicode/utf8"
)

// manual is one loaded Info manual in one language.
type manual struct {
	mu      sync.RWMutex
	nodes   map[string]*rawNode
	headers map[string]nodeHeader
	order   []string // node names in document order
	prog    []IndexEntry
	concept []IndexEntry
	progBy  map[string]IndexEntry // lowercase term → first entry
	concBy  map[string]IndexEntry
	toc     []*TOCItem
}

// rawNode is the untouched text of one node: raw includes the header
// line, body starts after it.
type rawNode struct {
	raw  string
	body string
}

type nodeHeader struct {
	next string
	prev string
	up   string
}

// loadManual reads and parses one manual. The part files are looked up
// in the directory of the main file.
func loadManual(dirs []string, manualName, lang string) *manual {
	lib := &Library{dirs: dirs}
	mainPath, gzipped := lib.findMainFile(manualName, lang)
	if mainPath == "" {
		return nil
	}
	content, err := readInfoFile(mainPath, gzipped)
	if err != nil {
		return nil
	}
	dir := filepath.Dir(mainPath)
	texts := []string{content}
	for _, part := range indirectParts(content) {
		var data string
		for _, ext := range []string{".gz", ""} {
			if blob, err := readInfoFile(filepath.Join(dir, part+ext), ext == ".gz"); err == nil {
				data = blob
				break
			}
		}
		if data != "" {
			texts = append(texts, data)
		}
	}

	m := &manual{
		nodes:   map[string]*rawNode{},
		headers: map[string]nodeHeader{},
		progBy:  map[string]IndexEntry{},
		concBy:  map[string]IndexEntry{},
	}
	for _, text := range texts {
		for _, seg := range splitSegments(text) {
			name, hdr, ok := parseNodeHeader(seg)
			if !ok {
				continue
			}
			if _, dup := m.nodes[name]; dup {
				continue
			}
			body := seg
			if i := strings.IndexByte(seg, '\n'); i >= 0 {
				body = seg[i+1:]
			}
			m.nodes[name] = &rawNode{raw: seg, body: body}
			m.headers[name] = hdr
			m.order = append(m.order, name)
		}
	}
	m.parseIndexes()
	return m
}

// readInfoFile reads a plain or gzipped Info file.
func readInfoFile(path string, gzipped bool) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	var r io.Reader = f
	if gzipped {
		gz, err := gzip.NewReader(f)
		if err != nil {
			return "", err
		}
		defer gz.Close()
		r = gz
	}
	blob, err := io.ReadAll(r)
	if err != nil {
		return "", err
	}
	return string(blob), nil
}

// indirectParts returns the split part file names listed in the
// main file's "Indirect:" section, nil for single-file manuals.
func indirectParts(content string) []string {
	i := strings.Index(content, "\x1f\nIndirect:\n")
	if i < 0 {
		return nil
	}
	rest := content[i+len("\x1f\nIndirect:\n"):]
	var parts []string
	for _, line := range strings.Split(rest, "\n") {
		if line == "" || strings.HasPrefix(line, "\x1f") {
			break
		}
		name, _, ok := strings.Cut(line, ": ")
		if !ok || !strings.Contains(name, ".info") {
			break
		}
		parts = append(parts, name)
	}
	return parts
}

// splitSegments splits Info content at the node separators. The first
// chunk is the preamble and never starts a node.
func splitSegments(content string) []string {
	chunks := strings.Split(content, "\x1f\n")
	if len(chunks) == 0 {
		return nil
	}
	segments := chunks[1:]
	for i := range segments {
		segments[i] = strings.TrimPrefix(segments[i], "\n")
	}
	return segments
}

// parseNodeHeader parses the "File: …,  Node: …,  Next: …" line of a
// segment. Segments without one (the Indirect and Tag Table pseudo
// nodes) are rejected.
func parseNodeHeader(seg string) (string, nodeHeader, bool) {
	var hdr nodeHeader
	if !strings.HasPrefix(seg, "File: ") {
		return "", hdr, false
	}
	line := seg
	if i := strings.IndexByte(seg, '\n'); i >= 0 {
		line = seg[:i]
	}
	nodeMark := strings.Index(line, ",  Node: ")
	if nodeMark < 0 {
		return "", hdr, false
	}
	rest := line[nodeMark+len(",  Node: "):]
	// Field values run to the next ",  Key: " marker; keys appear in
	// any combination and order.
	type marker struct {
		pos int
		key string
	}
	var marks []marker
	for _, key := range []string{"Next", "Prev", "Up"} {
		if at := strings.Index(rest, ",  "+key+": "); at >= 0 {
			marks = append(marks, marker{at, key})
		}
	}
	sort.Slice(marks, func(a, b int) bool { return marks[a].pos < marks[b].pos })
	end := len(rest)
	if len(marks) > 0 {
		end = marks[0].pos
	}
	name := strings.TrimSpace(rest[:end])
	for i, mark := range marks {
		stop := len(rest)
		if i+1 < len(marks) {
			stop = marks[i+1].pos
		}
		value := strings.TrimSpace(rest[mark.pos+len(",  "+mark.key+": ") : stop])
		switch mark.key {
		case "Next":
			hdr.next = value
		case "Prev":
			hdr.prev = value
		case "Up":
			hdr.up = value
		}
	}
	if name == "" {
		return "", hdr, false
	}
	return name, hdr, true
}

// langSuffix matches the locale part of Info file names like
// "guix.zh_CN" or "guix-cookbook.pt_BR".
var langSuffix = regexp.MustCompile(`\.[a-z]{2}(_[A-Z]{2})?$`)

// normalizeManual strips the locale suffix from a cross-reference
// manual name: "(guix.zh_CN)Top" points at the "guix" manual.
func normalizeManual(name string) string {
	return langSuffix.ReplaceAllString(name, "")
}

// parseMenu extracts the entries of the "* Menu:" section of a node
// body. It returns the items and the byte offset at which the menu
// starts (for the Markdown converter to strip it), -1 when the node
// has no menu. The detailed node listing after the banner is part of
// the same menu section but repeats the whole tree; its entries are
// not collected.
func parseMenu(body string) ([]MenuItem, int) {
	lines := strings.Split(body, "\n")
	offset := 0
	menuLine := -1
	menuOffset := -1
	for i, line := range lines {
		if strings.TrimRight(line, " \t") == "* Menu:" {
			menuLine = i
			menuOffset = offset
			break
		}
		offset += len(line) + 1
	}
	if menuLine < 0 {
		return nil, -1
	}

	var items []MenuItem
	var entryLines []string
	flush := func() {
		if len(entryLines) == 0 {
			return
		}
		if item, ok := parseMenuEntry(entryLines); ok {
			items = append(items, item)
		}
		entryLines = nil
	}
	for _, line := range lines[menuLine+1:] {
		trimmed := strings.TrimSpace(line)
		switch {
		case trimmed == "":
			// Blank lines separate entries inside menus.
			continue
		case strings.Contains(line, "Detailed Node Listing") || strings.Contains(line, "详细的章节列表"):
			// The detailed listing repeats the tree; the entries
			// collected so far are the node's own menu.
			flush()
			return items, menuOffset
		case strings.HasPrefix(line, "* "):
			flush()
			entryLines = []string{line}
		case len(entryLines) > 0 && unicode.IsSpace(firstRune(line)):
			// Continuation of the current entry: a wrapped target or
			// the rest of a wrapped description. zh_CN continuations
			// use fullwidth ideographic spaces, so test Unicode
			// whitespace, not just ASCII.
			entryLines = append(entryLines, line)
		default:
			// A bare line at column zero ends the menu.
			flush()
			return items, menuOffset
		}
	}
	flush()
	return items, menuOffset
}

// parseMenuEntry parses one menu entry assembled from its possibly
// wrapped lines: either "* Name::  description" or
// "* Label: Target.  description" with an optional "(manual)" prefix
// on the target.
func parseMenuEntry(lines []string) (MenuItem, bool) {
	var item MenuItem
	joined := strings.TrimPrefix(lines[0], "* ")
	for _, cont := range lines[1:] {
		joined += " " + strings.TrimSpace(cont)
	}
	joined = strings.TrimSpace(joined)
	if joined == "" {
		return item, false
	}

	if i := strings.Index(joined, "::"); i >= 0 {
		// Double-colon form: the name is the node.
		name := strings.TrimSpace(joined[:i])
		item.NodeName, item.Manual = splitManualRef(name)
		item.Label = item.NodeName
		item.Description = strings.TrimSpace(joined[i+2:])
		return item, item.NodeName != ""
	}

	// Single-colon form: "* Label: Target.  description". The label
	// never contains ": " in practice; the target ends at the first
	// period followed by whitespace or the end of the line.
	ci := strings.Index(joined, ": ")
	if ci < 0 {
		return item, false
	}
	item.Label = strings.TrimSpace(joined[:ci])
	rest := strings.TrimSpace(joined[ci+2:])
	end := len(rest)
	for i := 0; i < len(rest); i++ {
		if rest[i] == '.' && (i+1 == len(rest) || rest[i+1] == ' ' || rest[i+1] == '\t') {
			end = i
			break
		}
	}
	target := strings.TrimSpace(rest[:end])
	item.Description = ""
	if end+1 < len(rest) {
		item.Description = strings.TrimSpace(rest[end+1:])
	}
	item.NodeName, item.Manual = splitManualRef(target)
	if item.NodeName == "" && item.Manual != "" {
		// The "(manual)." form points at the manual's Top node.
		item.NodeName = "Top"
	}
	return item, item.NodeName != ""
}

// splitManualRef splits the "(manual)Node" cross-reference form.
func splitManualRef(target string) (node, manual string) {
	if strings.HasPrefix(target, "(") {
		if close := strings.Index(target, ")"); close >= 0 {
			manual = normalizeManual(target[1:close])
			node = strings.TrimSpace(target[close+1:])
			return node, manual
		}
	}
	return target, ""
}

// indexNodeNames are the node names of the two indices, English and
// Chinese. They are excluded from TOC expansion.
var indexNodeNames = map[string]string{
	"Programming Index": "prog",
	"Concept Index":     "concept",
	"编程索引":              "prog",
	"概念索引":              "concept",
}

// parseIndexes fills the manual's index slices and lookup maps from
// the index nodes' menu entries.
func (m *manual) parseIndexes() {
	for name, kind := range indexNodeNames {
		raw, ok := m.nodes[name]
		if !ok {
			continue
		}
		items, _ := parseMenu(raw.body)
		for _, item := range items {
			entry, ok := parseIndexEntry(item)
			if !ok {
				continue
			}
			entry.Kind = kind
			// Repair colons inside the term: when the supposed node
			// does not exist, the term probably ran further.
			if _, ok := m.nodes[entry.NodeName]; !ok {
				if fixed, ok := m.repairIndexEntry(item, entry); ok {
					entry = fixed
				}
			}
			if kind == "prog" {
				m.prog = append(m.prog, entry)
				lower := strings.ToLower(entry.Term)
				if _, dup := m.progBy[lower]; !dup {
					m.progBy[lower] = entry
				}
			} else {
				m.concept = append(m.concept, entry)
				lower := strings.ToLower(entry.Term)
				if _, dup := m.concBy[lower]; !dup {
					m.concBy[lower] = entry
				}
			}
		}
	}
}

// indexSuffix extracts the trailing "(line N)" of an index entry.
var indexSuffix = regexp.MustCompile(`\(line\s+(\d+)\)\s*$`)

// parseIndexEntry interprets a menu item of an index node:
// "* term: Node Name.  (line 42)" arrives as Label=term,
// NodeName=node, Description="(line 42)". Index entries additionally
// carry a "<N>" suffix on duplicate terms.
func parseIndexEntry(item MenuItem) (IndexEntry, bool) {
	var entry IndexEntry
	if item.Manual != "" {
		return entry, false
	}
	term := item.Label
	if i := strings.Index(term, " <"); i >= 0 {
		if n := term[i+2:]; strings.HasSuffix(n, ">") {
			if _, err := strconv.Atoi(strings.TrimSuffix(n, ">")); err == nil {
				term = term[:i]
			}
		}
	}
	term = strings.TrimSpace(term)
	if term == "" || item.NodeName == "" {
		return entry, false
	}
	entry.Term = term
	entry.NodeName = item.NodeName
	if match := indexSuffix.FindStringSubmatch(item.Description); match != nil {
		entry.Line, _ = strconv.Atoi(match[1])
	}
	return entry, true
}

// repairIndexEntry reparses an index entry whose supposed node does
// not exist, assuming the term itself contained ": ". It walks the
// raw line's colons until the trailing part resolves to a node.
func (m *manual) repairIndexEntry(item MenuItem, entry IndexEntry) (IndexEntry, bool) {
	full := item.Label + ": " + item.NodeName
	for i := 0; i < len(full); i++ {
		if full[i] != ':' || i+1 >= len(full) || full[i+1] != ' ' {
			continue
		}
		term := strings.TrimSpace(full[:i])
		node := strings.TrimSpace(full[i+2:])
		// The parse already consumed the trailing period; try the
		// remaining text as a node name.
		if _, ok := m.nodes[node]; ok && term != "" {
			return IndexEntry{Term: term, NodeName: node, Line: entry.Line, Kind: entry.Kind}, true
		}
	}
	return entry, false
}

// nodeTitle extracts the first underlined heading of a node body,
// with leading section numbers stripped.
func nodeTitle(body string) string {
	lines := strings.Split(body, "\n")
	for i := 0; i+1 < len(lines) && i < 30; i++ {
		text := strings.TrimSpace(lines[i])
		if text == "" {
			continue
		}
		if strings.HasPrefix(text, "*") {
			return ""
		}
		if isUnderline(lines[i+1]) {
			return stripSectionNumber(text)
		}
		return ""
	}
	return ""
}

// firstRune decodes the first rune of s.
func firstRune(s string) rune {
	r, _ := utf8.DecodeRuneInString(s)
	return r
}

var sectionNumber = regexp.MustCompile(`^\d+(\.\d+)*\.?\s+`)

func stripSectionNumber(title string) string {
	return sectionNumber.ReplaceAllString(title, "")
}

// isUnderline reports whether the line consists of a repeated single
// Texinfo underline character.
func isUnderline(line string) bool {
	trimmed := strings.TrimRight(line, " \t")
	if len(trimmed) < 2 {
		return false
	}
	c := trimmed[0]
	if c != '*' && c != '=' && c != '-' && c != '.' {
		return false
	}
	for i := 1; i < len(trimmed); i++ {
		if trimmed[i] != c {
			return false
		}
	}
	return true
}

// breadcrumbs walks the Up chain from the node to Top.
func breadcrumbs(m *manual, name string) []string {
	var chain []string
	seen := map[string]bool{}
	for cur := name; cur != "" && !seen[cur]; {
		seen[cur] = true
		chain = append([]string{cur}, chain...)
		if cur == "Top" {
			break
		}
		hdr, ok := m.headers[cur]
		if !ok {
			break
		}
		up := hdr.up
		if _, ok := m.nodes[up]; !ok {
			break
		}
		cur = up
	}
	return chain
}

// leafOnly matches nodes that stay in the TOC but are never expanded:
// the indices, the license appendix and footnote anchors.
func leafOnly(name string) bool {
	if _, isIndex := indexNodeNames[name]; isIndex {
		return true
	}
	if strings.Contains(name, "Documentation License") || strings.Contains(name, "自由文档许可证") {
		return true
	}
	if strings.Contains(name, "-Footnote-") || strings.Contains(name, "Footnotes") {
		return true
	}
	return false
}

// buildTOC builds the topic tree from the Top node's menu.
func buildTOC(m *manual) []*TOCItem {
	expanded := map[string]bool{}
	var expand func(nodeName, description string, depth int) *TOCItem
	expand = func(nodeName, description string, depth int) *TOCItem {
		raw, ok := m.nodes[nodeName]
		if !ok {
			return nil
		}
		item := &TOCItem{
			NodeName:    nodeName,
			Title:       nodeTitle(raw.body),
			Description: description,
		}
		if item.Title == "" {
			item.Title = nodeName
		}
		if depth >= 8 || leafOnly(nodeName) || expanded[nodeName] {
			return item
		}
		expanded[nodeName] = true
		items, _ := parseMenu(raw.body)
		for _, entry := range items {
			if entry.Manual != "" && entry.Manual != ManualGuix && entry.Manual != ManualCookbook {
				continue
			}
			child := expand(entry.NodeName, entry.Description, depth+1)
			if child != nil {
				item.Children = append(item.Children, child)
			}
		}
		return item
	}
	top := expand("Top", "", 0)
	if top == nil {
		return nil
	}
	return top.Children
}

// equivalentNode maps a node name between two language variants of one
// manual family, see Library.EquivalentNode. The strategies run from
// the most reliable (the same name, the same Scheme symbols) to the
// weakest (the position in the document), and the weak ones only fire
// with corroboration: structural paths must traverse equally wide
// menus and the sequence ratio is meaningless in small manuals.
func equivalentNode(from, to *manual, name string) (string, bool) {
	// Untranslated nodes keep their English name in both manuals.
	to.mu.RLock()
	_, direct := to.nodes[name]
	to.mu.RUnlock()
	if direct {
		return name, true
	}

	// Scheme symbols are identical across languages; the nodes they
	// point at are the translations of each other.
	votes := map[string]int{}
	for _, entry := range from.prog {
		if entry.NodeName != name {
			continue
		}
		if other, ok := to.progBy[strings.ToLower(entry.Term)]; ok {
			votes[other.NodeName]++
		}
	}
	if best := bestVote(votes); best != "" {
		return best, true
	}

	// Menu overlap: chapter nodes share most of their children across
	// languages, since leaf nodes often stay untranslated.
	if overlap := menuOverlap(from, to, name); overlap != "" {
		return overlap, true
	}

	// Structural position: walk the same child indices down both
	// trees, but only as long as the sibling counts agree at every
	// level; an untranslated sibling shifts the indices, so a mismatch
	// disqualifies the guess.
	if path, ok := tocPath(buildTOC(from), name); ok {
		if node, ok := followCorroboratedPath(buildTOC(from), buildTOC(to), path); ok {
			return node, true
		}
	}

	// Last resort: relative position in the node sequence. Ratios are
	// noise in small documents; below fifty nodes this guess hurts
	// more than it helps.
	if len(from.order) >= 50 && len(to.order) >= 50 {
		if ratio, ok := sequenceRatio(from.order, name); ok {
			at := int(ratio*float64(len(to.order)-1) + 0.5)
			if at >= 0 && at < len(to.order) {
				return to.order[at], true
			}
		}
	}
	return "", false
}

// bestVote returns the node with the most votes, empty on ties or
// no votes.
func bestVote(votes map[string]int) string {
	best, count, tied := "", 0, false
	for node, n := range votes {
		if n > count {
			best, count, tied = node, n, false
		} else if n == count {
			tied = true
		}
	}
	if tied {
		return ""
	}
	return best
}

// menuOverlap finds the target manual's node whose menu overlaps the
// source node's menu best. Half of the source menu's entries must be
// covered, and the winner must be unique.
func menuOverlap(from, to *manual, name string) string {
	raw, ok := from.nodes[name]
	if !ok {
		return ""
	}
	source := menuNodeSet(raw.body)
	if len(source) == 0 {
		return ""
	}
	best, bestScore, tied := "", 0, false
	for _, candidate := range to.order {
		if candidate == name {
			continue
		}
		raw, ok := to.nodes[candidate]
		if !ok {
			continue
		}
		target := menuNodeSet(raw.body)
		if len(target) == 0 {
			continue
		}
		score := 0
		for node := range source {
			if target[node] {
				score++
			}
		}
		if score > bestScore {
			best, bestScore, tied = candidate, score, false
		} else if score == bestScore {
			tied = true
		}
	}
	if tied || bestScore*2 < len(source) || bestScore < 2 {
		// A single shared child is not enough evidence.
		return ""
	}
	return best
}

// menuNodeSet is the set of same-manual node names of a node's menu.
func menuNodeSet(body string) map[string]bool {
	items, _ := parseMenu(body)
	set := map[string]bool{}
	for _, item := range items {
		if item.Manual == "" {
			set[item.NodeName] = true
		}
	}
	return set
}

// followCorroboratedPath walks the child index path down both trees
// in parallel and returns the target node only when every level has
// the same number of children in both trees.
func followCorroboratedPath(fromTree, toTree []*TOCItem, path []int) (string, bool) {
	fromLevel, toLevel := fromTree, toTree
	name := ""
	for _, index := range path {
		if len(fromLevel) != len(toLevel) || index >= len(fromLevel) {
			return "", false
		}
		name = toLevel[index].NodeName
		fromLevel = fromLevel[index].Children
		toLevel = toLevel[index].Children
	}
	return name, name != ""
}

// tocPath returns the child index path of a node inside the tree.
func tocPath(tree []*TOCItem, name string) ([]int, bool) {
	for i, item := range tree {
		if item.NodeName == name {
			return []int{i}, true
		}
		if sub, ok := tocPath(item.Children, name); ok {
			return append([]int{i}, sub...), true
		}
	}
	return nil, false
}

// followTOCPath walks child indices down the tree.
func followTOCPath(tree []*TOCItem, path []int) (string, bool) {
	level := tree
	name := ""
	for _, index := range path {
		if index < 0 || index >= len(level) {
			return "", false
		}
		name = level[index].NodeName
		level = level[index].Children
	}
	return name, name != ""
}

// sequenceRatio returns the node's relative position in the document.
func sequenceRatio(order []string, name string) (float64, bool) {
	if len(order) < 2 {
		return 0, false
	}
	for i, n := range order {
		if n == name {
			return float64(i) / float64(len(order)-1), true
		}
	}
	return 0, false
}

// symbolVariants returns the lookup candidates for a Scheme symbol:
// the name itself, with angle brackets added or stripped, and with the
// "-service-type"/"-configuration" suffixes added or stripped.
func symbolVariants(symbol string) []string {
	symbol = strings.TrimSpace(symbol)
	symbol = strings.Trim(symbol, "`'‘’")
	variants := []string{symbol}
	add := func(v string) {
		for _, existing := range variants {
			if existing == v {
				return
			}
		}
		variants = append(variants, v)
	}
	if strings.HasPrefix(symbol, "<") && strings.HasSuffix(symbol, ">") {
		add(strings.TrimPrefix(strings.TrimSuffix(symbol, ">"), "<"))
	} else {
		add("<" + symbol + ">")
	}
	for _, suffix := range []string{"-service-type", "-configuration"} {
		if strings.HasSuffix(symbol, suffix) {
			add(strings.TrimSuffix(symbol, suffix))
		} else {
			add(symbol + suffix)
		}
	}
	return variants
}

// lookupSymbol implements Library.LookupSymbol.
func (l *Library) lookupSymbol(lang, symbol string) (string, string, string, bool) {
	for _, key := range l.lookupOrder(lang) {
		m := l.load(key.manual, key.lang)
		if m == nil {
			continue
		}
		for _, variant := range symbolVariants(symbol) {
			if entry, ok := m.progBy[strings.ToLower(variant)]; ok {
				return key.manual, entry.NodeName, slugify(entry.Term), true
			}
		}
	}
	return "", "", "", false
}

// lookupIndex implements Library.LookupConcept.
func (l *Library) lookupIndex(lang, term, kind string) (string, string, string, bool) {
	term = strings.ToLower(strings.TrimSpace(term))
	if term == "" {
		return "", "", "", false
	}
	for _, key := range l.lookupOrder(lang) {
		m := l.load(key.manual, key.lang)
		if m == nil {
			continue
		}
		if entry, ok := m.concBy[term]; ok {
			return key.manual, entry.NodeName, "", true
		}
	}
	return "", "", "", false
}

// lookupOrder is the manual preference order for index lookups: the
// guix reference in the preferred language first, then its English
// original, then the cookbook in the same order.
func (l *Library) lookupOrder(lang string) []manualKey {
	other := LangEn
	if lang == LangEn {
		other = LangZhCN
	}
	return []manualKey{
		{ManualGuix, lang},
		{ManualGuix, other},
		{ManualCookbook, lang},
		{ManualCookbook, other},
	}
}
