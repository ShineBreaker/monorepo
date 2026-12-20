// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"context"
	"fmt"
	"strconv"
	"strings"
	"time"
)

var generationTimeLayouts = []string{
	"Jan 2 2006 15:04:05",
	"Jan 2 2006 15:04:05 MST",
	"2006-01-02 15:04:05",
}

func generations(ctx context.Context, layer Layer) ([]Generation, error) {
	if layer != System && layer != Home {
		return nil, fmt.Errorf("未知的世代层 %q", layer)
	}
	out, err := runCommand(ctx, guixBinary(), string(layer), "list-generations")
	if err != nil {
		return nil, err
	}
	return parseGenerations(layer, out)
}

func parseGenerations(layer Layer, data []byte) ([]Generation, error) {
	var generations []Generation
	var current *Generation
	inChannels := false
	for lineNo, raw := range strings.Split(string(data), "\n") {
		line := strings.TrimRight(raw, "\r")
		trimmed := strings.TrimSpace(line)
		if strings.HasPrefix(trimmed, "Generation ") {
			generation, err := parseGenerationHeader(layer, trimmed)
			if err != nil {
				return nil, fmt.Errorf("第 %d 行: %w", lineNo+1, err)
			}
			generations = append(generations, generation)
			current = &generations[len(generations)-1]
			inChannels = false
			continue
		}
		if current == nil {
			continue
		}
		key, value, hasField := splitField(trimmed)
		if hasField {
			switch key {
			case "channels":
				inChannels = true
				continue
			case "label":
				current.Label = value
				continue
			case "kernel":
				current.Kernel = value
				continue
			case "configuration file", "config file":
				current.ConfigFile = value
				inChannels = false
				continue
			}
		}
		if !inChannels {
			continue
		}
		indent := len(line) - len(strings.TrimLeft(line, " \t"))
		if indent >= 2 && indent <= 4 && strings.HasSuffix(trimmed, ":") && !strings.Contains(trimmed, " ") {
			current.Channels = append(current.Channels, ChannelCommit{
				Name: strings.TrimSuffix(trimmed, ":"),
			})
			continue
		}
		if len(current.Channels) == 0 || !hasField {
			continue
		}
		channel := &current.Channels[len(current.Channels)-1]
		switch key {
		case "repository URL":
			channel.URL = value
		case "branch":
			channel.Branch = value
		case "commit":
			channel.Commit = value
		}
	}
	for i, j := 0, len(generations)-1; i < j; i, j = i+1, j-1 {
		generations[i], generations[j] = generations[j], generations[i]
	}
	return generations, nil
}

func parseGenerationHeader(layer Layer, line string) (Generation, error) {
	rest := strings.TrimPrefix(line, "Generation ")
	current := strings.Contains(rest, "(current)")
	rest = strings.ReplaceAll(rest, "(current)", "")
	fields := strings.Fields(rest)
	if len(fields) < 2 {
		return Generation{}, fmt.Errorf("世代行 %q 缺少时间", line)
	}
	number, err := strconv.Atoi(fields[0])
	if err != nil {
		return Generation{}, fmt.Errorf("世代号 %q: %w", fields[0], err)
	}
	stamp := strings.Join(fields[1:], " ")
	var when time.Time
	for _, layout := range generationTimeLayouts {
		when, err = time.ParseInLocation(layout, stamp, time.Local)
		if err == nil {
			break
		}
	}
	if err != nil {
		return Generation{}, fmt.Errorf("世代时间 %q: %w", stamp, err)
	}
	return Generation{
		Layer:   layer,
		Number:  number,
		Time:    when,
		Current: current,
	}, nil
}

func splitField(line string) (key, value string, ok bool) {
	i := strings.Index(line, ":")
	if i < 0 {
		return "", "", false
	}
	return strings.TrimSpace(line[:i]), strings.TrimSpace(line[i+1:]), true
}
