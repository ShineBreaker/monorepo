// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"context"
	"strings"
)

func installed(ctx context.Context, profile string) ([]InstalledPackage, error) {
	out, err := runCommand(ctx, guixBinary(), "package", "-p", profile, "-I")
	if err != nil {
		return nil, err
	}
	return parseInstalled(profile, out), nil
}

func parseInstalled(profile string, data []byte) []InstalledPackage {
	var packages []InstalledPackage
	for _, raw := range strings.Split(string(data), "\n") {
		line := strings.TrimRight(raw, "\r")
		if strings.TrimSpace(line) == "" {
			continue
		}
		fields := strings.Split(line, "\t")
		if len(fields) < 4 {
			continue
		}
		name := strings.TrimSpace(fields[0])
		version := strings.TrimSpace(fields[1])
		output := strings.TrimSpace(fields[2])
		if name == "" {
			continue
		}
		packages = append(packages, InstalledPackage{
			Name:    name,
			Version: version,
			Output:  output,
			Profile: profile,
		})
	}
	return packages
}
