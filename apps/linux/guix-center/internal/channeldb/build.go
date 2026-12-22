// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package channeldb

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const indexSchemaVersion = 2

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
	if idx, ok := readIndex(target); ok && idx.Version == indexSchemaVersion &&
		idx.Commit == checkout.Commit &&
		normalizeURL(idx.URL) == normalizeURL(checkout.URL) {
		idx.setChannel(channel)
		return idx, nil
	}

	files, err := sourceFiles(checkout.Dir)
	if err != nil {
		return nil, err
	}
	previous, obsolete := previousIndex(cacheDir, checkout.URL, target)
	var stamps map[string]FileStamp
	if previous != nil {
		stamps = make(map[string]FileStamp, len(previous.Files))
		for _, stamp := range previous.Files {
			stamps[stamp.Path] = stamp
		}
	}
	idx := &Index{
		Version: indexSchemaVersion,
		URL:     checkout.URL,
		Commit:  checkout.Commit,
		BuiltAt: time.Now().UTC(),
		lookup:  &indexLookup{},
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
		if old, ok := stamps[file.rel]; ok && reuse(previous, idx, old, stamp) {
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
		packages, services, skipped := extractFile(src, file.rel, module)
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

	idx.setChannel(channel)
	if err := writeIndex(target, idx); err != nil {
		return nil, err
	}
	obsolete.remove()
	return idx, nil
}

func reuse(previous, idx *Index, old, stamp FileStamp) bool {
	if old.Size != stamp.Size || old.ModTime != stamp.ModTime ||
		!validRange(old.PackagesStart, old.PackagesCount, len(previous.Packages)) ||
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

// The name belongs to the repository opening the index. Apply it equally
// to fresh entries, reused entries and caches written under an older alias.
func (idx *Index) setChannel(channel string) {
	idx.Channel = channel
	for i := range idx.Packages {
		idx.Packages[i].Channel = channel
	}
	for i := range idx.Services {
		idx.Services[i].Channel = channel
	}
}

// A build may retire cache files it observed before parsing. A concurrent
// build can publish a different commit while this one is still parsing.
type oldCacheFiles map[string]os.FileInfo

func (files oldCacheFiles) remove() {
	for path, old := range files {
		if now, err := os.Lstat(path); err == nil && os.SameFile(old, now) {
			_ = os.Remove(path)
		}
	}
}

func previousIndex(cacheDir, url, target string) (*Index, oldCacheFiles) {
	entries, err := os.ReadDir(cacheDir)
	if err != nil {
		return nil, nil
	}
	prefix := sanitizeURL(url) + "-"
	old := oldCacheFiles{}
	var newest *Index
	var newestTime time.Time
	for _, entry := range entries {
		name := entry.Name()
		if !entry.Type().IsRegular() || name == filepath.Base(target) ||
			!strings.HasPrefix(name, prefix) || !strings.HasSuffix(name, ".json") {
			continue
		}
		info, err := entry.Info()
		if err != nil {
			continue
		}
		path := filepath.Join(cacheDir, name)
		idx, ok := readIndex(path)
		if !ok || normalizeURL(idx.URL) != normalizeURL(url) {
			continue
		}
		old[path] = info
		// 旧 schema 的缓存缺少当前解析器写入的字段，不能复用它的文件戳。
		if idx.Version != indexSchemaVersion {
			continue
		}
		if newest == nil || info.ModTime().After(newestTime) {
			newest, newestTime = idx, info.ModTime()
		}
	}
	return newest, old
}

func readIndex(path string) (*Index, bool) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, false
	}
	var idx Index
	if err := json.Unmarshal(data, &idx); err != nil {
		return nil, false
	}
	idx.lookup = &indexLookup{}
	return &idx, true
}

func writeIndex(path string, idx *Index) error {
	return atomicfile.Write(path, 0o600, func(w io.Writer) error {
		return json.NewEncoder(w).Encode(idx)
	})
}
