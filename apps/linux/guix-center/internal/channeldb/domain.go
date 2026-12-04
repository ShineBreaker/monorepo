// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package channeldb

import (
	"strings"
)

// moduleSegments splits a Guile module path on the separators that
// channeldb, the catalog and Scheme source use: spaces, dots and slashes.
// "gnu services networking", "gnu.services.networking" and
// "gnu/services/networking" all give the same three segments.
func moduleSegments(module string) []string {
	return strings.FieldsFunc(module, func(r rune) bool {
		switch r {
		case ' ', '\t', '\n', '\r', '.', '/':
			return true
		}
		return false
	})
}

func domainOf(module string) string {
	segments := moduleSegments(module)
	if len(segments) == 0 {
		return ""
	}
	best := ""
	bestLen := 0
	for _, rule := range DomainRules {
		prefix := moduleSegments(rule.Module)
		if rule.Domain == "" || len(prefix) == 0 || len(prefix) > len(segments) {
			continue
		}
		match := true
		for i := range prefix {
			if !strings.EqualFold(prefix[i], segments[i]) {
				match = false
				break
			}
		}
		if !match || len(prefix) < bestLen {
			continue
		}
		// 同长度时先定义者优先，长前缀总是压过短前缀。
		if len(prefix) > bestLen {
			best = rule.Domain
			bestLen = len(prefix)
		}
	}
	return best
}

func domainOfKeyword(name string) string {
	lower := strings.ToLower(strings.TrimSpace(name))
	if lower == "" {
		return ""
	}
	for _, keyword := range DomainKeywords {
		if keyword.Domain == "" || keyword.Word == "" {
			continue
		}
		if strings.Contains(lower, strings.ToLower(keyword.Word)) {
			return keyword.Domain
		}
	}
	return ""
}

func domainOfServiceType(idx []*Index, typeName string) string {
	name := strings.TrimSpace(typeName)
	if name == "" {
		return ""
	}
	if svc, ok := lookupService(idx, name); ok {
		if domain := domainOf(svc.Module); domain != "" {
			return domain
		}
	}
	return domainOfKeyword(name)
}
