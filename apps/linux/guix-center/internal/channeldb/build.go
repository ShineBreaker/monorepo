// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package channeldb

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

type sourceFile struct {
	abs string
	rel string
}

func defaultCacheDir() (string, error) {
	base, err := os.UserCacheDir()
	if err != nil {
		return "", fmt.Errorf("定位缓存目录: %w", err)
	}
	return filepath.Join(base, "guix-center", "index"), nil
}

func build(ctx context.Context, checkout Checkout, channel, cacheDir string) (*Index, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	if checkout.Dir == "" {
		return nil, errors.New("checkout 目录为空")
	}
	if channel == "" {
		channel = channelName(checkout.URL)
	}
	if cacheDir == "" {
		dir, err := defaultCacheDir()
		if err != nil {
			return nil, err
		}
		cacheDir = dir
	}
	if err := os.MkdirAll(cacheDir, 0o755); err != nil {
		return nil, fmt.Errorf("创建索引缓存目录: %w", err)
	}

	target := filepath.Join(cacheDir, cacheFileName(checkout.URL, checkout.Commit))
	if idx, ok := loadIndex(target, checkout.Commit); ok && idx.Channel == channel &&
		normalizeURL(idx.URL) == normalizeURL(checkout.URL) {
		return idx, nil
	}

	files, err := sourceFiles(checkout.Dir)
	if err != nil {
		return nil, err
	}
	previous := previousIndex(cacheDir, checkout.URL, target)
	idx := &Index{
		Channel: channel,
		URL:     checkout.URL,
		Commit:  checkout.Commit,
		BuiltAt: time.Now().UTC(),
	}

	for _, file := range files {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		info, err := os.Stat(file.abs)
		if err != nil {
			idx.Skipped++
			continue
		}
		stamp := FileStamp{
			Path:    file.rel,
			Size:    info.Size(),
			ModTime: info.ModTime().UnixNano(),
		}
		if reuse(previous, idx, stamp) {
			continue
		}

		data, err := os.ReadFile(file.abs)
		if err != nil {
			stamp.Skipped = 1
			idx.Skipped++
			idx.Files = append(idx.Files, stamp)
			continue
		}
		src, err := sexp.Parse(data)
		if err != nil {
			stamp.Skipped = 1
			idx.Skipped++
			idx.Files = append(idx.Files, stamp)
			continue
		}

		module := moduleOf(file.rel)
		packages, services, skipped := extractFile(src, file.rel, module, channel)
		stamp.PackagesStart = len(idx.Packages)
		stamp.PackagesCount = len(packages)
		stamp.ServicesStart = len(idx.Services)
		stamp.ServicesCount = len(services)
		stamp.Skipped = skipped
		idx.Packages = append(idx.Packages, packages...)
		idx.Services = append(idx.Services, services...)
		idx.Skipped += skipped
		idx.Files = append(idx.Files, stamp)
	}

	if err := writeIndex(target, idx); err != nil {
		return nil, err
	}
	cleanupOld(cacheDir, checkout.URL, target)
	return idx, nil
}

func reuse(previous, idx *Index, stamp FileStamp) bool {
	if previous == nil {
		return false
	}
	for _, old := range previous.Files {
		if old.Path != stamp.Path || old.Size != stamp.Size || old.ModTime != stamp.ModTime {
			continue
		}
		if !validRange(old.PackagesStart, old.PackagesCount, len(previous.Packages)) ||
			!validRange(old.ServicesStart, old.ServicesCount, len(previous.Services)) {
			return false
		}
		stamp.PackagesStart = len(idx.Packages)
		stamp.PackagesCount = old.PackagesCount
		stamp.ServicesStart = len(idx.Services)
		stamp.ServicesCount = old.ServicesCount
		stamp.Skipped = old.Skipped
		idx.Packages = append(idx.Packages, previous.Packages[old.PackagesStart:old.PackagesStart+old.PackagesCount]...)
		idx.Services = append(idx.Services, previous.Services[old.ServicesStart:old.ServicesStart+old.ServicesCount]...)
		idx.Skipped += old.Skipped
		idx.Files = append(idx.Files, stamp)
		return true
	}
	return false
}

func validRange(start, count, size int) bool {
	return start >= 0 && count >= 0 && start <= size && count <= size-start
}

func sourceFiles(root string) ([]sourceFile, error) {
	var files []sourceFile
	err := filepath.WalkDir(root, func(path string, entry os.DirEntry, err error) error {
		if err != nil {
			if path == root {
				return err
			}
			return nil
		}
		if entry.IsDir() {
			switch entry.Name() {
			case ".git", "node_modules":
				return filepath.SkipDir
			}
			return nil
		}
		if !strings.HasSuffix(entry.Name(), ".scm") {
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return nil
		}
		rel = filepath.ToSlash(rel)
		if !sourcePath(rel) {
			return nil
		}
		files = append(files, sourceFile{abs: path, rel: rel})
		return nil
	})
	if err != nil {
		return nil, fmt.Errorf("扫描 checkout: %w", err)
	}
	sort.Slice(files, func(i, j int) bool { return files[i].rel < files[j].rel })
	return files, nil
}

func sourcePath(rel string) bool {
	parts := strings.Split(rel, "/")
	if len(parts) < 2 {
		return false
	}
	for _, part := range parts[:len(parts)-1] {
		if part == "tests" || part == "test" {
			return false
		}
	}
	if parts[0] == "modules" {
		return true
	}
	for _, part := range parts[:len(parts)-1] {
		if part == "packages" || part == "services" {
			return true
		}
	}
	return false
}

func moduleOf(rel string) string {
	rel = strings.TrimSuffix(filepath.ToSlash(rel), ".scm")
	parts := strings.Split(rel, "/")
	if len(parts) > 0 && parts[0] == "modules" {
		parts = parts[1:]
	}
	return strings.Join(parts, " ")
}

func channelName(url string) string {
	name := normalizeURL(url)
	if i := strings.LastIndexAny(name, "/:"); i >= 0 {
		name = name[i+1:]
	}
	name = strings.TrimSpace(name)
	if name == "" {
		return "local"
	}
	return name
}

func cacheFileName(url, commit string) string {
	return sanitizeURL(url) + "-" + shortCommit(commit) + ".json"
}

func sanitizeURL(url string) string {
	url = strings.TrimSpace(url)
	var b strings.Builder
	lastDash := false
	for _, r := range url {
		switch {
		case r >= 'a' && r <= 'z', r >= 'A' && r <= 'Z', r >= '0' && r <= '9', r == '.', r == '_':
			b.WriteRune(r)
			lastDash = false
		default:
			if !lastDash {
				b.WriteByte('-')
				lastDash = true
			}
		}
	}
	name := strings.Trim(b.String(), "-")
	if name == "" {
		name = "channel"
	}
	return name
}

func shortCommit(commit string) string {
	commit = strings.TrimSpace(commit)
	if len(commit) > 12 {
		return commit[:12]
	}
	if commit == "" {
		return "unknown"
	}
	return commit
}

func loadIndex(path, commit string) (*Index, bool) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, false
	}
	var idx Index
	if err := json.Unmarshal(data, &idx); err != nil {
		return nil, false
	}
	if idx.Commit != commit {
		return nil, false
	}
	return &idx, true
}

func previousIndex(cacheDir, url, target string) *Index {
	entries, err := os.ReadDir(cacheDir)
	if err != nil {
		return nil
	}
	prefix := sanitizeURL(url) + "-"
	type candidate struct {
		path    string
		modTime time.Time
	}
	var candidates []candidate
	for _, entry := range entries {
		name := entry.Name()
		if entry.IsDir() || name == filepath.Base(target) ||
			!strings.HasPrefix(name, prefix) || !strings.HasSuffix(name, ".json") {
			continue
		}
		info, err := entry.Info()
		if err != nil {
			continue
		}
		candidates = append(candidates, candidate{
			path:    filepath.Join(cacheDir, name),
			modTime: info.ModTime(),
		})
	}
	sort.Slice(candidates, func(i, j int) bool {
		return candidates[i].modTime.After(candidates[j].modTime)
	})
	for _, candidate := range candidates {
		idx, ok := loadAnyIndex(candidate.path)
		if !ok || normalizeURL(idx.URL) != normalizeURL(url) {
			continue
		}
		return idx
	}
	return nil
}

func loadAnyIndex(path string) (*Index, bool) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, false
	}
	var idx Index
	if err := json.Unmarshal(data, &idx); err != nil {
		return nil, false
	}
	return &idx, true
}

func writeIndex(path string, idx *Index) error {
	dir := filepath.Dir(path)
	tmp, err := os.CreateTemp(dir, ".index-*.tmp")
	if err != nil {
		return fmt.Errorf("创建索引临时文件: %w", err)
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)

	enc := json.NewEncoder(tmp)
	if err := enc.Encode(idx); err != nil {
		tmp.Close()
		return fmt.Errorf("编码索引: %w", err)
	}
	if err := tmp.Close(); err != nil {
		return fmt.Errorf("写入索引: %w", err)
	}
	if err := os.Rename(tmpName, path); err != nil {
		return fmt.Errorf("替换索引文件: %w", err)
	}
	return nil
}

func cleanupOld(cacheDir, url, target string) {
	entries, err := os.ReadDir(cacheDir)
	if err != nil {
		return
	}
	targetName := filepath.Base(target)
	prefix := sanitizeURL(url) + "-"
	for _, entry := range entries {
		name := entry.Name()
		if entry.IsDir() || name == targetName || !strings.HasPrefix(name, prefix) || !strings.HasSuffix(name, ".json") {
			continue
		}
		path := filepath.Join(cacheDir, name)
		idx, ok := loadAnyIndex(path)
		if !ok || normalizeURL(idx.URL) != normalizeURL(url) {
			continue
		}
		_ = os.Remove(path)
	}
}
