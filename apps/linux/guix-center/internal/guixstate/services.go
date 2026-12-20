// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"context"
	"fmt"
	"strings"
)

func userServices(ctx context.Context) ([]Service, error) {
	out, err := runCommand(ctx, "herd", "status")
	if err != nil {
		return nil, err
	}
	return parseServices(out, Home, false), nil
}

func systemServicesOf(ctx context.Context, runner Runner) ([]Service, error) {
	if runner == nil {
		return nil, fmt.Errorf("没有可用的特权运行器")
	}
	out, err := runner.Run(ctx, []string{"herd", "-s", "/var/run/shepherd/socket", "status"})
	if err != nil {
		return nil, err
	}
	return parseServices(out, System, true), nil
}

func parseServices(data []byte, layer Layer, privileged bool) []Service {
	var services []Service
	status := ""
	for _, raw := range strings.Split(string(data), "\n") {
		line := strings.TrimRight(raw, "\r")
		trimmed := strings.TrimSpace(line)
		if trimmed == "" {
			continue
		}
		if strings.HasSuffix(trimmed, ":") && !strings.ContainsAny(trimmed[:1], "+-*") {
			status = statusForHeading(strings.TrimSuffix(trimmed, ":"))
			continue
		}
		if len(trimmed) < 2 {
			continue
		}
		marker := trimmed[0]
		if marker != '+' && marker != '-' && marker != '*' {
			continue
		}
		if trimmed[1] != ' ' && trimmed[1] != '\t' {
			continue
		}
		name := strings.TrimSpace(trimmed[1:])
		if name == "" {
			continue
		}
		fields := strings.Fields(name)
		services = append(services, Service{
			Layer:      layer,
			Name:       fields[0],
			Status:     statusFromMarker(marker, status),
			Privileged: privileged,
		})
	}
	return services
}

func statusForHeading(heading string) string {
	lower := strings.ToLower(heading)
	switch {
	case strings.Contains(lower, "starting"):
		return "starting"
	case strings.Contains(lower, "stopping"):
		return "stopping"
	case strings.Contains(lower, "started"), strings.Contains(lower, "running"):
		return "started"
	case strings.Contains(lower, "stopped"):
		return "stopped"
	case strings.Contains(lower, "one-shot"):
		return "one-shot"
	case strings.Contains(lower, "failed"):
		return "failed"
	default:
		return ""
	}
}

func statusFromMarker(marker byte, heading string) string {
	switch marker {
	case '+':
		if heading == "starting" {
			return "starting"
		}
		return "started"
	case '-':
		if heading == "stopping" {
			return "stopping"
		}
		return "stopped"
	case '*':
		return "one-shot"
	default:
		return heading
	}
}
