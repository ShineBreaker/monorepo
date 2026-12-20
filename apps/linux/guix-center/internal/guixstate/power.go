// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"context"
	"fmt"
	"strings"
)

func powerProfile(ctx context.Context) (string, error) {
	out, err := runCommand(ctx, "powerprofilesctl", "get")
	if err != nil {
		return "", err
	}
	profile := strings.TrimSpace(string(out))
	if profile == "" {
		return "", fmt.Errorf("powerprofilesctl 没有返回档位")
	}
	return profile, nil
}
