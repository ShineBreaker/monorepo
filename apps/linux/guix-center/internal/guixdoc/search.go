// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixdoc

import (
	"sort"
	"strings"
	"unicode/utf8"
)

// search implements Library.Search. Index matches rank above title
// matches, title matches above body matches. Each node contributes at
// most one hit, keeping the best kind it matched. Index hits deduplicate
// across languages on the term: the same Scheme symbol or concept names
// the same entry in both manuals, and the preferred language wins
// because it is scanned first.
func (l *Library) search(lang, query string, limit int) []SearchHit {
	if limit <= 0 {
		limit = 20
	}
	query = strings.ToLower(strings.TrimSpace(query))
	if query == "" {
		return nil
	}

	seen := map[string]bool{}
	var hits []SearchHit
	add := func(hit SearchHit) {
		key := hit.Lang + "/" + hit.Manual + "/" + hit.NodeName
		if hit.MatchKind == "symbol" || hit.MatchKind == "concept" {
			key = hit.MatchKind + "/" + strings.ToLower(hit.Snippet)
		}
		if seen[key] {
			return
		}
		seen[key] = true
		hits = append(hits, hit)
	}

	for _, key := range l.lookupOrder(lang) {
		m := l.load(key.manual, key.lang)
		if m == nil {
			continue
		}
		m.mu.RLock()
		nodes := m.nodes
		order := append([]string(nil), m.order...)
		prog := append([]IndexEntry(nil), m.prog...)
		concept := append([]IndexEntry(nil), m.concept...)
		m.mu.RUnlock()

		// Index matches.
		for _, entry := range prog {
			score := termScore(entry.Term, query)
			if score == 0 {
				continue
			}
			raw, ok := nodes[entry.NodeName]
			if !ok {
				continue
			}
			add(SearchHit{
				Manual:    key.manual,
				Lang:      key.lang,
				NodeName:  entry.NodeName,
				Title:     nodeTitle(raw.body),
				Snippet:   entry.Term,
				MatchKind: "symbol",
				Anchor:    slugify(entry.Term),
				Score:     100 + score,
			})
		}
		for _, entry := range concept {
			score := termScore(entry.Term, query)
			if score == 0 {
				continue
			}
			raw, ok := nodes[entry.NodeName]
			if !ok {
				continue
			}
			add(SearchHit{
				Manual:    key.manual,
				Lang:      key.lang,
				NodeName:  entry.NodeName,
				Title:     nodeTitle(raw.body),
				Snippet:   entry.Term,
				MatchKind: "concept",
				Score:     80 + score,
			})
		}

		// Title and body matches in document order.
		for _, name := range order {
			raw, ok := nodes[name]
			if !ok {
				continue
			}
			title := nodeTitle(raw.body)
			score := termScore(title, query)
			if score == 0 {
				score = termScore(name, query)
			}
			if score > 0 {
				add(SearchHit{
					Manual:    key.manual,
					Lang:      key.lang,
					NodeName:  name,
					Title:     title,
					Snippet:   firstSentence(raw.body),
					MatchKind: "title",
					Score:     60 + score,
				})
				continue
			}
			body := indexableText(raw.body)
			count := strings.Count(body, query)
			if count == 0 {
				continue
			}
			add(SearchHit{
				Manual:    key.manual,
				Lang:      key.lang,
				NodeName:  name,
				Title:     title,
				Snippet:   snippet(body, query),
				MatchKind: "body",
				Score:     min(10+count*3, 50),
			})
		}
	}

	sort.SliceStable(hits, func(a, b int) bool {
		if hits[a].Score != hits[b].Score {
			return hits[a].Score > hits[b].Score
		}
		// Equal scores: the requested language outranks the fallback.
		if hits[a].Lang != hits[b].Lang {
			return hits[a].Lang == lang
		}
		return hits[a].NodeName < hits[b].NodeName
	})
	if len(hits) > limit {
		hits = hits[:limit]
	}
	return hits
}

// termScore scores how well a term matches the lowercase query:
// 30 for an exact match, 15 for a prefix, 8 for a substring.
func termScore(term, query string) int {
	term = strings.ToLower(term)
	switch {
	case term == query:
		return 30
	case strings.HasPrefix(term, query):
		return 15
	case strings.Contains(term, query):
		return 8
	}
	return 0
}

// indexableText is the node body lowercased with whitespace runs
// collapsed, for counting and locating matches.
func indexableText(body string) string {
	return strings.ToLower(strings.Join(strings.Fields(body), " "))
}

// snippet returns the text around the first occurrence of query,
// trimmed to about 160 runes on word boundaries.
func snippet(text, query string) string {
	at := strings.Index(text, query)
	if at < 0 {
		return ""
	}
	start := at - 60
	if start < 0 {
		start = 0
	}
	for start > 0 && text[start] != ' ' {
		start--
	}
	end := at + len(query) + 90
	if end > len(text) {
		end = len(text)
	}
	for end < len(text) && text[end-1] != ' ' {
		end++
	}
	out := strings.TrimSpace(text[start:end])
	if start > 0 {
		out = "…" + out
	}
	if end < len(text) {
		out += "…"
	}
	return out
}

// firstSentence returns the first prose line of a node body, for
// hits that matched the title.
func firstSentence(body string) string {
	for _, line := range strings.Split(body, "\n") {
		trimmed := strings.TrimSpace(line)
		if trimmed == "" || isUnderline(line) || strings.HasPrefix(line, "*") {
			continue
		}
		if utf8.RuneCountInString(trimmed) > 160 {
			runes := []rune(trimmed)
			return string(runes[:160]) + "…"
		}
		return trimmed
	}
	return ""
}

func min(a, b int) int {
	if a < b {
		return a
	}
	return b
}

// quickGuideDefs are the curated beginner guides, in display order.
// zhNode/enNode name the node in each language; the resolution uses
// whatever exists.
var quickGuideDefs = []struct {
	id      string
	zhTitle string
	enTitle string
	zhSum   string
	enSum   string
	manual  string
	zhNode  string
	enNode  string
}{
	{
		id:      "concepts",
		zhTitle: "核心概念",
		enTitle: "Core Concepts",
		zhSum:   "Guix 是什么、函数式包管理的基本思想",
		enSum:   "What Guix is and the functional packaging idea",
		manual:  ManualGuix,
		zhNode:  "简介",
		enNode:  "Introduction",
	},
	{
		id:      "system-configuration",
		zhTitle: "安装器与系统配置",
		enTitle: "System Configuration",
		zhSum:   "用 operating-system 声明整台机器",
		enSum:   "Declaring the whole machine with operating-system",
		manual:  ManualGuix,
		zhNode:  "使用配置系统",
		enNode:  "Using the Configuration System",
	},
	{
		id:      "package-management",
		zhTitle: "软件包管理",
		enTitle: "Package Management",
		zhSum:   "安装、升级、回滚用户软件包",
		enSum:   "Installing, upgrading and rolling back packages",
		manual:  ManualGuix,
		zhNode:  "软件包管理",
		enNode:  "Package Management",
	},
	{
		id:      "services",
		zhTitle: "系统服务",
		enTitle: "System Services",
		zhSum:   "服务的声明方式与常用服务参考",
		enSum:   "How services are declared, with the service reference",
		manual:  ManualGuix,
		zhNode:  "服务",
		enNode:  "Services",
	},
	{
		id:      "guix-home",
		zhTitle: "Guix Home 环境",
		enTitle: "Guix Home",
		zhSum:   "用 Guix Home 管理用户环境",
		enSum:   "Managing the user environment with Guix Home",
		manual:  ManualGuix,
		zhNode:  "Home Configuration",
		enNode:  "Home Configuration",
	},
	{
		id:      "channels",
		zhTitle: "世代回滚与频道",
		enTitle: "Channels & Generations",
		zhSum:   "定制软件包集合，固定与回滚版本",
		enSum:   "Customizing the package collection, pinning and rolling back",
		manual:  ManualGuix,
		zhNode:  "频道",
		enNode:  "Channels",
	},
}

// quickGuides implements Library.QuickGuides.
func (l *Library) quickGuides(lang string) []QuickGuide {
	var guides []QuickGuide
	for _, def := range quickGuideDefs {
		preferred := def.enNode
		title, summary := def.enTitle, def.enSum
		if lang == LangZhCN {
			preferred = def.zhNode
			title, summary = def.zhTitle, def.zhSum
		}
		// The node must resolve, otherwise the guide is useless.
		resolved := ""
		if _, ok := l.Node(def.manual, lang, preferred); ok {
			resolved = preferred
		} else if _, ok := l.Node(def.manual, LangEn, def.enNode); ok {
			resolved = def.enNode
		}
		if resolved == "" {
			continue
		}
		guides = append(guides, QuickGuide{
			ID:         def.id,
			Title:      title,
			Summary:    summary,
			Manual:     def.manual,
			NodeName:   resolved,
			FallbackEn: def.enNode,
		})
	}
	return guides
}
