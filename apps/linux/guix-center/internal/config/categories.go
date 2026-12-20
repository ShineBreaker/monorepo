// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	_ "embed"
	"strings"
)

//go:embed categories.table
var categoriesTable string

var categoryNames = parseCategoryTable(categoriesTable)

func parseCategoryTable(text string) map[string]string {
	out := make(map[string]string)
	for _, line := range strings.Split(text, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		fields := strings.Fields(line)
		if len(fields) < 2 {
			continue
		}
		out[strings.ToLower(fields[0])] = strings.Join(fields[1:], " ")
	}
	return out
}

func categoryTitle(category string) string {
	if title, ok := categoryNames[strings.ToLower(category)]; ok {
		return title
	}
	return category
}
