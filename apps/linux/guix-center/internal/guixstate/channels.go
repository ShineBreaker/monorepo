// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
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

func parseChannelLock(data []byte) ([]ChannelCommit, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("%w: %w", errs.ErrValidation, err)
	}
	forms := src.Root.Forms()
	if len(forms) == 0 {
		return nil, fmt.Errorf("频道锁为空: %w", errs.ErrValidation)
	}
	last := forms[len(forms)-1]
	switch last.Kind {
	case sexp.String, sexp.Number, sexp.Bool, sexp.Char:
		return nil, fmt.Errorf("频道锁末项须返回频道列表: %w", errs.ErrValidation)
	case sexp.List:
		if last.Prefix != "" || len(last.Forms()) == 0 {
			return nil, fmt.Errorf("频道锁末项须返回频道列表: %w", errs.ErrValidation)
		}
	}
	if len(forms) != 1 || !forms[0].IsList("list") {
		return nil, errs.ErrUnsupportedShape
	}
	entries := forms[0].Forms()[1:]
	if len(entries) == 0 {
		return nil, fmt.Errorf("频道锁没有频道: %w", errs.ErrValidation)
	}
	channels := make([]ChannelCommit, 0, len(entries))
	for _, entry := range entries {
		if !entry.IsList("channel") || entry.Prefix != "" {
			return nil, errs.ErrUnsupportedShape
		}
		pins := entry.WithHead("commit")
		if len(pins) == 0 && entry.Find("inherit") != nil {
			return nil, errs.ErrUnsupportedShape
		}
		if len(pins) != 1 {
			return nil, fmt.Errorf("每个频道须指定一个提交: %w", errs.ErrValidation)
		}
		value := pins[0].SingleArgument("commit")
		if value == nil {
			return nil, fmt.Errorf("commit 字段须有一个值: %w", errs.ErrValidation)
		}
		rev, literal := value.Value()
		if !literal {
			return nil, errs.ErrUnsupportedShape
		}
		// 40 位是 SHA-1 仓库，64 位是 SHA-256 仓库。
		if _, err := hex.DecodeString(rev); (len(rev) != 40 && len(rev) != 64) || err != nil {
			return nil, fmt.Errorf("频道提交须是 40 或 64 位十六进制值: %w", errs.ErrValidation)
		}
		ch := ChannelCommit{Commit: strings.ToLower(rev)}
		name := entry.Find("name").SingleArgument("name")
		if name != nil && name.Kind == sexp.Quote && name.Prefix == "'" {
			name = name.Children[0]
		} else if target := name.SingleArgument("quote"); target != nil {
			name = target
		}
		if name != nil && name.Kind == sexp.Symbol {
			ch.Name = name.Text
		}
		ch.URL, _ = entry.Find("url").SingleArgument("url").Value()
		ch.Branch, _ = entry.Find("branch").SingleArgument("branch").Value()
		channels = append(channels, ch)
	}
	return channels, nil
}
