// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package catalog

import (
	"regexp"
	"strings"
)

var markdownLink = regexp.MustCompile(`\[([^\]]*)\]\([^)]*\)`)

var listDirectives = map[string]bool{
	"itemize":    true,
	"enumerate":  true,
	"table":      true,
	"vtable":     true,
	"ftable":     true,
	"multitable": true,
}

func stripMarkdownLinks(s string) string {
	return markdownLink.ReplaceAllString(s, "$1")
}

func stripTexinfo(s string) string {
	lines := strings.Split(s, "\n")
	out := make([]string, 0, len(lines))
	for _, line := range lines {
		trimmed := strings.TrimSpace(line)
		if isListBoundary(trimmed) {
			continue
		}
		if body, ok := itemBody(trimmed); ok {
			lead := line[:len(line)-len(strings.TrimLeft(line, " \t"))]
			out = append(out, lead+"- "+stripTexinfoInline(body))
			continue
		}
		out = append(out, stripTexinfoInline(line))
	}
	return strings.Join(out, "\n")
}

func isListBoundary(line string) bool {
	name, rest, ok := commandAt(line)
	if !ok {
		return false
	}
	if name == "end" {
		word := strings.TrimSpace(rest)
		if i := strings.IndexAny(word, " \t"); i >= 0 {
			word = word[:i]
		}
		return listDirectives[word]
	}
	if !listDirectives[name] {
		return false
	}
	return rest == "" || strings.HasPrefix(rest, " ") || strings.HasPrefix(rest, "\t")
}

func itemBody(line string) (string, bool) {
	name, rest, ok := commandAt(line)
	if !ok || (name != "item" && name != "itemx") {
		return "", false
	}
	if rest != "" && !strings.HasPrefix(rest, " ") && !strings.HasPrefix(rest, "\t") {
		return "", false
	}
	return strings.TrimLeft(rest, " \t"), true
}

func commandAt(s string) (name, rest string, ok bool) {
	if len(s) < 2 || s[0] != '@' || !isCommandLetter(s[1]) {
		return "", s, false
	}
	i := 1
	for i < len(s) && (isCommandLetter(s[i]) || s[i] == '-') {
		i++
	}
	return s[1:i], s[i:], true
}

func isCommandLetter(c byte) bool {
	return c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z'
}

func stripTexinfoInline(s string) string {
	var b strings.Builder
	for i := 0; i < len(s); {
		if s[i] != '@' {
			b.WriteByte(s[i])
			i++
			continue
		}
		if i+1 >= len(s) {
			b.WriteByte('@')
			i++
			continue
		}
		if s[i+1] == '@' {
			b.WriteByte('@')
			i += 2
			continue
		}
		if !isCommandLetter(s[i+1]) {
			b.WriteByte('@')
			i++
			continue
		}
		j := i + 1
		for j < len(s) && (isCommandLetter(s[j]) || s[j] == '-') {
			j++
		}
		name := s[i+1 : j]
		if j < len(s) && s[j] == '{' {
			end, ok := matchingBrace(s, j)
			if !ok {
				b.WriteString(s[i:])
				break
			}
			b.WriteString(commandText(name, s[j+1:end]))
			i = end + 1
			continue
		}
		if name == "end" {
			k := j
			for k < len(s) && (s[k] == ' ' || s[k] == '\t') {
				k++
			}
			for k < len(s) && (isCommandLetter(s[k]) || s[k] == '-') {
				k++
			}
			i = k
			continue
		}
		b.WriteString(noArgCommand(name))
		i = j
	}
	return b.String()
}

func matchingBrace(s string, open int) (int, bool) {
	depth := 0
	for i := open; i < len(s); i++ {
		switch s[i] {
		case '{':
			depth++
		case '}':
			depth--
			if depth == 0 {
				return i, true
			}
		}
	}
	return 0, false
}

func commandText(name, content string) string {
	if content == "" {
		if text, ok := knownNoArg(name); ok {
			return text
		}
	}
	switch name {
	case "footnote", "image", "anchor":
		return ""
	case "uref", "email", "xref", "pxref", "ref":
		first, second, hasSecond := splitComma(content)
		if hasSecond && strings.TrimSpace(second) != "" {
			return stripTexinfoInline(strings.TrimSpace(second))
		}
		return stripTexinfoInline(strings.TrimSpace(first))
	case "acronym", "abbr":
		first, _, _ := splitComma(content)
		return stripTexinfoInline(strings.TrimSpace(first))
	default:
		return stripTexinfoInline(content)
	}
}

func splitComma(s string) (string, string, bool) {
	depth := 0
	for i := 0; i < len(s); i++ {
		switch s[i] {
		case '{':
			depth++
		case '}':
			if depth > 0 {
				depth--
			}
		case ',':
			if depth == 0 {
				return s[:i], s[i+1:], true
			}
		}
	}
	return s, "", false
}

func noArgCommand(name string) string {
	if text, ok := knownNoArg(name); ok {
		return text
	}
	return "@" + name
}

func knownNoArg(name string) (string, bool) {
	switch name {
	case "point":
		return ".", true
	case "bullet":
		return "•", true
	case "minus":
		return "-", true
	case "dots", "ldots":
		return "...", true
	case "enddots":
		return "....", true
	case "result":
		return "=>", true
	case "expansion":
		return "->", true
	case "equiv":
		return "==", true
	case "print":
		return "~", true
	case "error":
		return "error", true
	case "copyright":
		return "(C)", true
	case "registeredsign":
		return "(R)", true
	case "pounds":
		return "£", true
	case "euro":
		return "€", true
	case "tie":
		return " ", true
	case "item", "itemx":
		return "- ", true
	case "TeX":
		return "TeX", true
	case "LaTeX":
		return "LaTeX", true
	case "today":
		return "today", true
	case "click":
		return "", true
	default:
		return "", false
	}
}
