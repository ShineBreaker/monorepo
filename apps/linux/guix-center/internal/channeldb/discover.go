// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package channeldb

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const gitTimeout = 5 * time.Second

type gitRunner func(ctx context.Context, dir string, args ...string) (string, error)

func discover() ([]Checkout, error) {
	root, err := checkoutsDir()
	if err != nil {
		return nil, err
	}
	return discoverAt(root)
}

func discoverAt(root string) ([]Checkout, error) {
	return discoverAtWith(root, runGit)
}

func discoverAtWith(root string, run gitRunner) ([]Checkout, error) {
	entries, err := os.ReadDir(root)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, nil
		}
		return nil, fmt.Errorf("读取 Guix checkout 目录: %w", err)
	}
	ctx := context.Background()
	var checkouts []Checkout
	for _, entry := range entries {
		if !entry.IsDir() {
			continue
		}
		dir := filepath.Join(root, entry.Name())
		url, err := run(ctx, dir, "config", "--get", "remote.origin.url")
		if err != nil {
			continue
		}
		commit, err := run(ctx, dir, "rev-parse", "HEAD")
		if err != nil {
			continue
		}
		seconds, err := run(ctx, dir, "log", "-1", "--format=%ct")
		if err != nil {
			continue
		}
		when, err := strconv.ParseInt(strings.TrimSpace(seconds), 10, 64)
		if err != nil {
			continue
		}
		checkouts = append(checkouts, Checkout{
			Dir:    dir,
			URL:    strings.TrimSpace(url),
			Commit: strings.TrimSpace(commit),
			Time:   time.Unix(when, 0).UTC(),
		})
	}
	return checkouts, nil
}

// checkoutsDir 定位 Guix 的检出缓存。Guix 换成 blob 过滤的检出后
// 缓存目录从 checkouts 迁到 checkouts-v2（见 guix/git.scm 的
// %repository-cache-directory），旧的 checkouts 目录从此不再更新；
// v2 在就只扫 v2，没有 v2 才退回 v1 兼容老 Guix。
func checkoutsDir() (string, error) {
	base, err := os.UserCacheDir()
	if err != nil {
		return "", fmt.Errorf("定位缓存目录: %w", err)
	}
	v2 := filepath.Join(base, "guix", "checkouts-v2")
	if info, err := os.Stat(v2); err == nil && info.IsDir() {
		return v2, nil
	}
	return filepath.Join(base, "guix", "checkouts"), nil
}

func checkoutForRevision(commit string) string {
	if commit == "" {
		return ""
	}
	root, err := checkoutsDir()
	if err != nil {
		return ""
	}
	entries, err := os.ReadDir(root)
	if err != nil {
		return ""
	}
	for _, entry := range entries {
		dir := filepath.Join(root, entry.Name())
		if checkoutHead(dir) == commit {
			return dir
		}
	}
	return ""
}

// checkoutHead reads the commit a git checkout's HEAD points at, walking
// refs manually: a loose ref file, then packed-refs. A detached HEAD is
// the commit itself.
func checkoutHead(dir string) string {
	head, err := os.ReadFile(filepath.Join(dir, ".git", "HEAD"))
	if err != nil {
		return ""
	}
	text := strings.TrimSpace(string(head))
	if !strings.HasPrefix(text, "ref: ") {
		if len(text) >= 40 {
			return text
		}
		return ""
	}
	ref := strings.TrimPrefix(text, "ref: ")
	if data, err := os.ReadFile(filepath.Join(dir, ".git", filepath.FromSlash(ref))); err == nil {
		return strings.TrimSpace(string(data))
	}
	packed, err := os.ReadFile(filepath.Join(dir, ".git", "packed-refs"))
	if err != nil {
		return ""
	}
	for _, line := range strings.Split(string(packed), "\n") {
		if strings.HasPrefix(line, "#") || strings.HasPrefix(line, "^") {
			continue
		}
		parts := strings.Fields(line)
		if len(parts) == 2 && parts[1] == ref {
			return parts[0]
		}
	}
	return ""
}

func runGit(ctx context.Context, dir string, args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, gitTimeout)
	defer cancel()

	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "LC_ALL=C", "GIT_TERMINAL_PROMPT=0")
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		if ctx.Err() != nil {
			return "", fmt.Errorf("git %s: %w", strings.Join(args, " "), ctx.Err())
		}
		detail := strings.TrimSpace(stderr.String())
		if detail != "" {
			return "", fmt.Errorf("git %s: %w: %s", strings.Join(args, " "), err, detail)
		}
		return "", fmt.Errorf("git %s: %w", strings.Join(args, " "), err)
	}
	return string(out), nil
}

func matchCheckouts(checkouts []Checkout, channels []Channel) (matched []Match, unmatchedCheckouts []Checkout, unmatchedChannels []Channel) {
	byURL := make(map[string][]int, len(channels))
	for i, channel := range channels {
		key := normalizeURL(channel.URL)
		if key == "" {
			continue
		}
		byURL[key] = append(byURL[key], i)
	}
	used := make([]bool, len(channels))
	for _, checkout := range checkouts {
		key := normalizeURL(checkout.URL)
		paired := false
		for _, i := range byURL[key] {
			if used[i] {
				continue
			}
			used[i] = true
			matched = append(matched, Match{Channel: channels[i], Checkout: checkout})
			paired = true
			break
		}
		if !paired {
			unmatchedCheckouts = append(unmatchedCheckouts, checkout)
		}
	}
	for i, channel := range channels {
		if !used[i] {
			unmatchedChannels = append(unmatchedChannels, channel)
		}
	}
	return matched, unmatchedCheckouts, unmatchedChannels
}

func normalizeURL(url string) string {
	url = strings.TrimSpace(url)
	url = strings.TrimRight(url, "/")
	url = strings.TrimSuffix(url, ".git")
	url = strings.TrimRight(url, "/")
	return url
}
