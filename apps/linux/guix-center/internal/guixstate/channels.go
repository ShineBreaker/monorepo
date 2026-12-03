// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package guixstate

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"
)

type describedChannel struct {
	Name   string `json:"name"`
	URL    string `json:"url"`
	Branch string `json:"branch"`
	Commit string `json:"commit"`
}

func channels(ctx context.Context) ([]ChannelCommit, error) {
	out, jsonErr := runCommand(ctx, guixBinary(), "describe", "-f", "json")
	if jsonErr == nil {
		commits, err := parseChannelsJSON(out)
		if err == nil {
			return commits, nil
		}
		jsonErr = err
	}
	out, textErr := runCommand(ctx, guixBinary(), "describe")
	if textErr != nil {
		if jsonErr != nil {
			return nil, fmt.Errorf("guix describe -f json: %v; guix describe: %w", jsonErr, textErr)
		}
		return nil, textErr
	}
	return parseChannelsText(out)
}

func parseChannelsJSON(data []byte) ([]ChannelCommit, error) {
	if strings.TrimSpace(string(data)) == "" {
		return nil, nil
	}
	var items []describedChannel
	if err := json.Unmarshal(data, &items); err != nil {
		return nil, fmt.Errorf("解析 guix describe JSON: %w", err)
	}
	commits := make([]ChannelCommit, 0, len(items))
	for _, item := range items {
		commits = append(commits, ChannelCommit{
			Name:   item.Name,
			URL:    item.URL,
			Branch: item.Branch,
			Commit: item.Commit,
		})
	}
	return commits, nil
}

func parseChannelsText(data []byte) ([]ChannelCommit, error) {
	var commits []ChannelCommit
	current := -1
	for _, raw := range strings.Split(string(data), "\n") {
		line := strings.TrimRight(raw, "\r")
		trimmed := strings.TrimSpace(line)
		if trimmed == "" || strings.HasPrefix(trimmed, "Generation ") {
			continue
		}
		indent := len(line) - len(strings.TrimLeft(line, " \t"))
		if indent == 2 && !strings.Contains(trimmed, ":") {
			fields := strings.Fields(trimmed)
			commit := ""
			if len(fields) > 1 {
				commit = fields[1]
			}
			commits = append(commits, ChannelCommit{Name: fields[0], Commit: commit})
			current = len(commits) - 1
			continue
		}
		if current < 0 {
			continue
		}
		key, value, ok := splitField(trimmed)
		if !ok {
			continue
		}
		switch key {
		case "repository URL":
			commits[current].URL = value
		case "branch":
			commits[current].Branch = value
		case "commit":
			commits[current].Commit = value
		}
	}
	return commits, nil
}
