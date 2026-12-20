// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package catalog

import "strings"

func channelOf(module string) string {
	parts := strings.Fields(module)
	if len(parts) == 0 {
		return ""
	}
	if parts[0] == "gnu" {
		return "guix"
	}
	return parts[0]
}

func categoryOf(module string) string {
	parts := strings.Fields(module)
	if len(parts) == 0 {
		return ""
	}
	return parts[len(parts)-1]
}

func isHomeModule(module string) bool {
	parts := strings.Fields(module)
	for i := 0; i+1 < len(parts); i++ {
		if parts[i] == "home" && parts[i+1] == "services" {
			return true
		}
	}
	return false
}

func serviceType(name string) string {
	name = strings.TrimSpace(name)
	if name == "" || strings.HasSuffix(name, "-service-type") {
		return name
	}
	return name + "-service-type"
}

func configurationType(name string) string {
	name = strings.TrimSpace(name)
	name = strings.TrimSuffix(name, "-service-type")
	return configTypes[name]
}
