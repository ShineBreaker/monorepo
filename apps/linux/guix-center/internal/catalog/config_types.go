// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package catalog

import (
	_ "embed"
	"strings"
)

//go:embed config-types.table
var configTypesTable string

var configTypes = parseConfigTypes(configTypesTable)

func parseConfigTypes(table string) map[string]string {
	types := make(map[string]string)
	for _, line := range strings.Split(table, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		fields := strings.Fields(line)
		if len(fields) < 2 {
			continue
		}
		types[fields[0]] = fields[1]
	}
	return types
}
