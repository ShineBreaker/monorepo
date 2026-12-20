// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixdoc

import (
	"strings"
	"testing"
)

func TestSlugify(t *testing.T) {
	cases := []struct{ in, want string }{
		{"openssh-service-type", "openssh-service-type"},
		{"%base-services", "base-services"},
		{"<operating-system>", "operating-system"},
		{"file-system?", "file-system"},
		{"extra-special-file file target", "extra-special-file-file-target"},
		{"#~", ""},
		{"a.b/c", "a-b-c"},
	}
	for _, c := range cases {
		if got := slugify(c.in); got != c.want {
			t.Errorf("slugify(%q) = %q, want %q", c.in, got, c.want)
		}
	}
}

func TestDiscoveryAndLoading(t *testing.T) {
	lib := openFixture(t)
	if !lib.Available() {
		t.Fatal("library not available with fixture manuals")
	}
	if !lib.HasManual(ManualGuix, LangEn) {
		t.Error("missing gzipped split English manual")
	}
	if !lib.HasManual(ManualGuix, LangZhCN) {
		t.Error("missing plain single-file Chinese manual")
	}
	if lib.HasManual(ManualCookbook, LangEn) {
		t.Error("cookbook reported present but was never installed")
	}
}

func TestEmptyLibrary(t *testing.T) {
	lib := Open(t.TempDir())
	if lib.Available() {
		t.Error("empty directory reported as available")
	}
	if lib.TOC(ManualGuix, LangEn) != nil {
		t.Error("TOC of a missing manual is not nil")
	}
	if _, ok := lib.Node(ManualGuix, LangEn, "Top"); ok {
		t.Error("missing node resolved")
	}
	if hits := lib.Search(LangEn, "openssh", 10); len(hits) != 0 {
		t.Error("search in an empty library returned hits")
	}
	if guides := lib.QuickGuides(LangEn); len(guides) != 0 {
		t.Error("empty library produced quick guides")
	}
}

func TestNodeParsing(t *testing.T) {
	lib := openFixture(t)
	n, ok := lib.Node(ManualGuix, LangEn, "Networking Services")
	if !ok {
		t.Fatal("Networking Services not found")
	}
	if n.Next != "" || n.Prev != "System Configuration" || n.Up != "Services" {
		t.Errorf("header links: next=%q prev=%q up=%q", n.Next, n.Prev, n.Up)
	}
	if n.Title != "Networking Services" {
		t.Errorf("title %q, want section number stripped", n.Title)
	}
	want := []string{"Top", "System Configuration", "Services", "Networking Services"}
	if len(n.Breadcrumbs) != len(want) {
		t.Fatalf("breadcrumbs %v, want %v", n.Breadcrumbs, want)
	}
	for i := range want {
		if n.Breadcrumbs[i] != want[i] {
			t.Fatalf("breadcrumbs %v, want %v", n.Breadcrumbs, want)
		}
	}
	if !strings.Contains(n.RawText, "File: guix.info") {
		t.Error("raw text lacks the header line")
	}
}

func TestMenuParsing(t *testing.T) {
	lib := openFixture(t)
	top, ok := lib.Node(ManualGuix, LangEn, "Top")
	if !ok {
		t.Fatal("Top not found")
	}
	if len(top.Menu) != 4 {
		t.Fatalf("Top menu has %d items, want 4 (detailed listing must be cut off): %+v", len(top.Menu), top.Menu)
	}
	first := top.Menu[0]
	if first.NodeName != "Introduction" || first.Description != "What is Guix about?" {
		t.Errorf("first menu item %+v", first)
	}
	// Chinese menus keep their translations and cut at the fullwidth banner.
	zh, ok := lib.Node(ManualGuix, LangZhCN, "Top")
	if !ok {
		t.Fatal("zh Top not found")
	}
	if len(zh.Menu) != 4 {
		t.Fatalf("zh Top menu has %d items, want 4", len(zh.Menu))
	}
	last := zh.Menu[len(zh.Menu)-1]
	if last.NodeName != "编程索引" {
		t.Errorf("last zh menu item %q", last.NodeName)
	}
	if strings.Contains(last.Description, "详细") {
		t.Errorf("detailed listing banner leaked into the description: %q", last.Description)
	}
}

func TestIndexParsing(t *testing.T) {
	lib := openFixture(t)
	// Exact lookup in English.
	manual, node, anchor, ok := lib.LookupSymbol(LangEn, "openssh-service-type")
	if !ok {
		t.Fatal("openssh-service-type not found")
	}
	if manual != ManualGuix || node != "Networking Services" {
		t.Errorf("resolved to %s/%q", manual, node)
	}
	if anchor != "openssh-service-type" {
		t.Errorf("anchor %q", anchor)
	}
	// Multiline wrapped entries with continuation lines parse.
	if _, node, _, ok := lib.LookupSymbol(LangEn, "%base-services"); !ok || node != "Networking Services" {
		t.Errorf("wrapped %%base-services entry: node=%q ok=%v", node, ok)
	}
	// zh_CN preferred: the zh index wins even though the term is ASCII.
	_, node, _, ok = lib.LookupSymbol(LangZhCN, "openssh-service-type")
	if !ok || node != "Networking Services" {
		t.Errorf("zh lookup: node=%q ok=%v", node, ok)
	}
	// Concept lookup.
	if _, node, _, ok := lib.LookupConcept(LangEn, "transactional upgrades"); !ok || node != "Introduction" {
		t.Errorf("concept lookup: node=%q ok=%v", node, ok)
	}
	if _, node, _, ok := lib.LookupConcept(LangZhCN, "回滚"); !ok || node != "简介" {
		t.Errorf("zh concept lookup: node=%q ok=%v", node, ok)
	}
}

func TestLookupSymbolVariants(t *testing.T) {
	lib := openFixture(t)
	cases := []struct{ sym, wantNode string }{
		{"openssh", "Networking Services"},                 // adds -service-type
		{"openssh-service-type", "Networking Services"},    // exact
		{"OPENSSH-SERVICE-TYPE", "Networking Services"},    // case insensitive
		{"`openssh-service-type'", "Networking Services"},  // quotes stripped
		{"<openssh-configuration>", "Networking Services"}, // brackets stripped
		{"openssh-configuration", "Networking Services"},   // exact
		{"extra-special-file", "Networking Services"},      // procedure
		{"no-such-symbol-anywhere", ""},                    // missing
	}
	for _, c := range cases {
		_, node, _, ok := lib.LookupSymbol(LangEn, c.sym)
		if c.wantNode == "" {
			if ok {
				t.Errorf("LookupSymbol(%q) unexpectedly resolved to %q", c.sym, node)
			}
			continue
		}
		if !ok || node != c.wantNode {
			t.Errorf("LookupSymbol(%q) = %q, %v; want %q", c.sym, node, ok, c.wantNode)
		}
	}
}

func TestTOC(t *testing.T) {
	lib := openFixture(t)
	toc := lib.TOC(ManualGuix, LangEn)
	if len(toc) == 0 {
		t.Fatal("empty TOC")
	}
	byName := map[string]*TOCItem{}
	for _, item := range toc {
		byName[item.NodeName] = item
	}
	intro := byName["Introduction"]
	if intro == nil {
		t.Fatal("Introduction missing from TOC")
	}
	if intro.Description != "What is Guix about?" {
		t.Errorf("Introduction description %q", intro.Description)
	}
	if len(intro.Children) != 1 || intro.Children[0].NodeName != "Features" {
		t.Errorf("Introduction children %+v", intro.Children)
	}
	sysconf := byName["System Configuration"]
	if sysconf == nil || len(sysconf.Children) != 2 {
		t.Fatalf("System Configuration children %+v", sysconf)
	}
	services := sysconf.Children[1]
	if services.NodeName != "Services" || len(services.Children) != 2 {
		t.Errorf("Services subtree %+v", services)
	}
	// The indices are leaves: present but never expanded.
	for _, name := range []string{"Concept Index", "Programming Index"} {
		idx := byName[name]
		if idx == nil {
			t.Errorf("%s missing from TOC", name)
			continue
		}
		if len(idx.Children) != 0 {
			t.Errorf("%s was expanded despite being an index", name)
		}
	}
}

func TestEquivalentNode(t *testing.T) {
	lib := openFixture(t)
	// Exact match: untranslated nodes keep their English name.
	if eq, ok := lib.EquivalentNode(ManualGuix, LangEn, "Networking Services", LangZhCN); !ok || eq != "Networking Services" {
		t.Errorf("exact match: %q %v", eq, ok)
	}
	// Index-symbol voting: 服务 is the translation of Services, the
	// programming index proves it through shared Scheme symbols.
	if eq, ok := lib.EquivalentNode(ManualGuix, LangEn, "Services", LangZhCN); !ok || eq != "服务" {
		t.Errorf("index voting: %q %v", eq, ok)
	}
	// Reverse direction.
	if eq, ok := lib.EquivalentNode(ManualGuix, LangZhCN, "服务", LangEn); !ok || eq != "Services" {
		t.Errorf("reverse voting: %q %v", eq, ok)
	}
	// Structural path: Features and 特性 are the first child of the
	// first chapter in both manuals.
	if eq, ok := lib.EquivalentNode(ManualGuix, LangEn, "Features", LangZhCN); !ok || eq != "特性" {
		t.Errorf("structural path: %q %v", eq, ok)
	}
	// Missing source node.
	if _, ok := lib.EquivalentNode(ManualGuix, LangEn, "No Such Node", LangZhCN); ok {
		t.Error("nonexistent node mapped")
	}
}

func TestNodeFallback(t *testing.T) {
	lib := openFixture(t)
	// An English name asked in zh_CN resolves to the zh content
	// through equivalence.
	n, ok := lib.Node(ManualGuix, LangZhCN, "Services")
	if !ok {
		t.Fatal("English node name did not resolve in zh_CN")
	}
	if n.Lang != LangZhCN || n.Name != "服务" {
		t.Errorf("resolved to %s/%q, want zh_CN/服务", n.Lang, n.Name)
	}
	// A node missing in zh_CN entirely falls back to English content.
	n, ok = lib.Node(ManualGuix, LangZhCN, "Using the Configuration System")
	if !ok {
		t.Fatal("untranslated node did not fall back")
	}
	if n.Lang != LangEn {
		t.Errorf("expected English fallback, got lang %q", n.Lang)
	}
}

func TestMarkdownConversion(t *testing.T) {
	lib := openFixture(t)
	n, ok := lib.Node(ManualGuix, LangEn, "Networking Services")
	if !ok {
		t.Fatal("node missing")
	}
	md := n.Markdown
	checks := []struct {
		what string
		want string
	}{
		{"heading level of a subsection", "### 11.10.4 Networking Services"},
		{"definition heading", "#### `openssh-service-type` — Variable"},
		{"definition anchor", "#### `openssh-service-type` — Variable"},
		{"procedure anchor uses the bare name", "#### `extra-special-file file target` — Scheme Procedure"},
		{"data type", "#### `openssh-configuration` — Data Type"},
		{"field entry", "- `port-number` (default: `22`)"},
		{"scheme code fence", "```scheme\n(service openssh-service-type"},
		{"cross manual reference", "[make-inetd-constructor](info://shepherd/"},
		{"inline code from unicode quotes", "`x11-forwarding?`"},
	}
	for _, c := range checks {
		if !strings.Contains(md, c.want) {
			t.Errorf("%s missing: want %q in\n%s", c.what, c.want, md)
		}
	}
	if strings.Contains(md, "* Menu:") {
		t.Error("menu section was not stripped")
	}
	if strings.Contains(md, " -- Variable:") {
		t.Error("raw definition line survived")
	}
	if strings.Contains(md, "\x00") {
		t.Error("unresolved reference placeholder")
	}
}

func TestMarkdownReferences(t *testing.T) {
	lib := openFixture(t)
	n, ok := lib.Node(ManualGuix, LangEn, "Introduction")
	if !ok {
		t.Fatal("node missing")
	}
	md := n.Markdown
	// Single-colon form: label, same-manual target.
	if !strings.Contains(md, "[transactional upgrades](info://guix/Features)") {
		t.Errorf("single-colon reference wrong:\n%s", md)
	}
	// Double-colon form with line wrap inside the reference.
	if !strings.Contains(md, "[Features](info://guix/Features)") {
		t.Errorf("double-colon reference wrong:\n%s", md)
	}
	// ASCII and unicode quotes both become inline code.
	if !strings.Contains(md, "`operating-system`") || !strings.Contains(md, "`guix system`") {
		t.Errorf("quote conversion wrong:\n%s", md)
	}
	// Prose unwraps into single lines.
	if strings.Contains(md, "and reproducible builds; see\n") {
		t.Error("prose was not unwrapped")
	}
}

func TestMarkdownCodeBlocks(t *testing.T) {
	lib := openFixture(t)
	n, ok := lib.Node(ManualGuix, LangEn, "Using the Configuration System")
	if !ok {
		t.Fatal("node missing")
	}
	md := n.Markdown
	if !strings.Contains(md, "```scheme\n(operating-system\n  (host-name \"komputilo\")") {
		t.Errorf("scheme block wrong:\n%s", md)
	}
	if !strings.Contains(md, "```sh\nguix system reconfigure config.scm\n```") {
		t.Errorf("shell block wrong:\n%s", md)
	}
}

func TestChineseMarkdown(t *testing.T) {
	lib := openFixture(t)
	n, ok := lib.Node(ManualGuix, LangZhCN, "Networking Services")
	if !ok {
		t.Fatal("node missing")
	}
	md := n.Markdown
	// CJK lines join without a space.
	if strings.Contains(md, "它的值必须是\n") || strings.Contains(md, "必须是 ‘") {
		t.Errorf("CJK paragraph broke:\n%s", md)
	}
	if !strings.Contains(md, "它的值必须是`openssh-configuration`记录") &&
		!strings.Contains(md, "它的值必须是 `openssh-configuration` 记录") &&
		!strings.Contains(md, "录，如这个例子") {
		t.Errorf("CJK unwrap wrong:\n%s", md)
	}
	if !strings.Contains(md, "‘sshd’") && !strings.Contains(md, "`sshd`") {
		t.Errorf("quote conversion missing:\n%s", md)
	}
}

func TestSearch(t *testing.T) {
	lib := openFixture(t)
	hits := lib.Search(LangEn, "openssh-service-type", 10)
	if len(hits) == 0 {
		t.Fatal("no hits")
	}
	first := hits[0]
	if first.MatchKind != "symbol" || first.NodeName != "Networking Services" {
		t.Errorf("top hit %+v, want a symbol hit on Networking Services", first)
	}
	if first.Anchor != "openssh-service-type" {
		t.Errorf("hit anchor %q", first.Anchor)
	}

	// Concept hits rank above body hits.
	hits = lib.Search(LangEn, "rollback", 10)
	if len(hits) == 0 || hits[0].MatchKind != "concept" {
		t.Errorf("rollback hits %+v", hits)
	}

	// zh preferred language: index hits deduplicate on the term and
	// the zh content wins.
	hits = lib.Search(LangZhCN, "openssh-service-type", 10)
	if len(hits) == 0 || hits[0].Lang != LangZhCN {
		t.Errorf("top hit %+v, want zh_CN content first", hits)
	}
	enCount := 0
	for _, h := range hits {
		if h.Lang == LangEn && h.MatchKind == "symbol" {
			enCount++
		}
	}
	if enCount != 0 {
		t.Errorf("symbol hits not deduplicated across languages: %+v", hits)
	}

	// Body matches produce snippets.
	hits = lib.Search(LangEn, "inetd", 10)
	if len(hits) == 0 {
		t.Fatal("no body hit for inetd")
	}
	if hits[0].Snippet == "" {
		t.Error("body hit without snippet")
	}

	// Limit is honored.
	if hits := lib.Search(LangEn, "service", 1); len(hits) > 1 {
		t.Errorf("limit 1 returned %d hits", len(hits))
	}
}

func TestQuickGuides(t *testing.T) {
	lib := openFixture(t)
	guides := lib.QuickGuides(LangZhCN)
	if len(guides) == 0 {
		t.Fatal("no guides")
	}
	byID := map[string]QuickGuide{}
	for _, g := range guides {
		byID[g.ID] = g
		if _, ok := lib.Node(g.Manual, LangZhCN, g.NodeName); !ok {
			t.Errorf("guide %s points at unresolvable node %q", g.ID, g.NodeName)
		}
	}
	intro, ok := byID["concepts"]
	if !ok {
		t.Fatal("concepts guide missing")
	}
	if intro.NodeName != "简介" {
		t.Errorf("zh concepts guide points at %q, want 简介", intro.NodeName)
	}
	if intro.FallbackEn != "Introduction" {
		t.Errorf("fallback %q", intro.FallbackEn)
	}
	// Guides with nodes missing from the fixtures (Home, Channels)
	// are dropped rather than dangling.
	if _, ok := byID["guix-home"]; ok {
		t.Error("guix-home guide present although its node is missing")
	}
}

// TestLiveSystem loads the real manuals of the host when they exist.
func TestLiveSystem(t *testing.T) {
	dirs := DefaultDirs()
	lib := Open(dirs...)
	if !lib.HasManual(ManualGuix, LangEn) {
		t.Skip("no Guix manual on this system")
	}
	for _, probe := range []struct{ manual, lang string }{
		{ManualGuix, LangZhCN},
		{ManualGuix, LangEn},
		{ManualCookbook, LangZhCN},
	} {
		if !lib.HasManual(probe.manual, probe.lang) {
			t.Errorf("live system lacks %s/%s", probe.manual, probe.lang)
		}
	}
	for _, sym := range []string{"openssh-service-type", "operating-system", "file-system", "host-name"} {
		manual, node, anchor, ok := lib.LookupSymbol(LangZhCN, sym)
		if !ok {
			t.Errorf("LookupSymbol(%q) failed on the live manual", sym)
			continue
		}
		if manual != ManualGuix {
			t.Errorf("LookupSymbol(%q) resolved in %q, want guix", sym, manual)
		}
		if node == "" || anchor == "" {
			t.Errorf("LookupSymbol(%q) incomplete: node=%q anchor=%q", sym, node, anchor)
		}
	}
	eq, ok := lib.EquivalentNode(ManualGuix, LangEn, "Networking Services", LangZhCN)
	if !ok {
		t.Error("live equivalence en→zh failed")
	} else {
		// Whatever it maps to must exist in zh_CN.
		if _, ok := lib.Node(ManualGuix, LangZhCN, eq); !ok {
			t.Errorf("equivalent node %q does not exist in zh_CN", eq)
		}
		// And the round trip must come back.
		back, ok := lib.EquivalentNode(ManualGuix, LangZhCN, eq, LangEn)
		if !ok || back != "Networking Services" {
			t.Errorf("round trip: %q → %q → %q", "Networking Services", eq, back)
		}
	}
	// The rendered Markdown of a definition-heavy node has anchors.
	n, ok := lib.Node(ManualGuix, LangZhCN, "Networking Services")
	if !ok {
		t.Fatal("live node missing")
	}
	if !strings.Contains(n.Markdown, "#### `openssh-service-type`") {
		t.Error("live Markdown lacks the openssh-service-type heading")
	}
	if len(lib.QuickGuides(LangZhCN)) != 6 {
		t.Errorf("live quick guides: got %d, want 6", len(lib.QuickGuides(LangZhCN)))
	}
}

func TestConcurrentAccess(t *testing.T) {
	lib := openFixture(t)
	done := make(chan bool)
	for worker := 0; worker < 4; worker++ {
		go func(worker int) {
			for i := 0; i < 20; i++ {
				lib.TOC(ManualGuix, LangEn)
				lib.Node(ManualGuix, LangZhCN, "Networking Services")
				lib.Search(LangEn, "openssh", 3)
				lib.LookupSymbol(LangZhCN, "openssh-service-type")
				lib.EquivalentNode(ManualGuix, LangEn, "Services", LangZhCN)
				lib.HasManual(ManualGuix, LangEn)
			}
			done <- true
		}(worker)
	}
	for worker := 0; worker < 4; worker++ {
		<-done
	}
}
