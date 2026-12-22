// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"archive/tar"
	"bytes"
	"context"
	"crypto/sha256"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"time"
)

type cachedEntry struct {
	mode    string
	sha256  [32]byte
	size    int64
	modTime time.Time
}

type diskEntry struct {
	mode    string
	sha256  [32]byte
	size    int64
	modTime time.Time
	data    []byte // nil when unchanged and not read from disk
}

// isHexOID reports whether s looks like a Git object hash (SHA-1 or SHA-256).
func isHexOID(s string) bool {
	if len(s) != 40 && len(s) != 64 {
		return false
	}
	for i := 0; i < len(s); i++ {
		c := s[i]
		if !((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')) {
			return false
		}
	}
	return true
}

// readHistoryTipFast reads .git/refs/guix-center/history directly when the
// repository has a standard .git directory and loose ref file, avoiding a
// git rev-parse subprocess on the hot path.
func readHistoryTipFast(g Git, ctx context.Context) (string, error) {
	refPath := filepath.Join(g.Dir, ".git", filepath.FromSlash(historyRef))
	if data, err := os.ReadFile(refPath); err == nil {
		tip := strings.TrimSpace(string(data))
		if isHexOID(tip) {
			return tip, nil
		}
	}
	return readHistoryTip(g, ctx)
}

func fastImportEnv() []string {
	return []string{
		"GIT_CONFIG_COUNT=1",
		"GIT_CONFIG_KEY_0=core.hooksPath",
		"GIT_CONFIG_VALUE_0=" + os.DevNull,
	}
}

// quoteFastImportPath C-quotes any path containing whitespace, quotes,
// backslashes, control characters, or non-ASCII bytes for git fast-import.
func quoteFastImportPath(p string) string {
	needsQuote := false
	for i := 0; i < len(p); i++ {
		c := p[i]
		if c <= ' ' || c == '"' || c == '\\' || c >= 0x7f {
			needsQuote = true
			break
		}
	}
	if !needsQuote {
		return p
	}
	var b strings.Builder
	b.Grow(len(p) + 8)
	b.WriteByte('"')
	for i := 0; i < len(p); i++ {
		c := p[i]
		switch c {
		case '\\':
			b.WriteString(`\\`)
		case '"':
			b.WriteString(`\"`)
		case '\n':
			b.WriteString(`\n`)
		case '\r':
			b.WriteString(`\r`)
		case '\t':
			b.WriteString(`\t`)
		default:
			if c < 0x20 || c >= 0x7f {
				fmt.Fprintf(&b, `\%03o`, c)
			} else {
				b.WriteByte(c)
			}
		}
	}
	b.WriteByte('"')
	return b.String()
}

func modeString(m fs.FileMode) string {
	if m&0o100 != 0 {
		return "100755"
	}
	return "100644"
}

func loadTipEntries(g Git, ctx context.Context, tip string) (map[string]cachedEntry, error) {
	if tip == "" {
		return map[string]cachedEntry{}, nil
	}
	treeFiles, err := historyTreeFiles(g, ctx, tip)
	if err != nil {
		return nil, err
	}
	entries := make(map[string]cachedEntry, len(treeFiles))
	for name, tf := range treeFiles {
		entries[name] = cachedEntry{
			mode:   modeString(tf.Mode),
			sha256: sha256.Sum256(tf.Data),
			size:   int64(len(tf.Data)),
		}
	}
	return entries, nil
}

func scanWorktreeEntries(g Git, files []string, known map[string]KnownFile, prev map[string]cachedEntry, loadAllBytes bool) (map[string]diskEntry, error) {
	root, err := os.OpenRoot(g.Dir)
	if err != nil {
		return nil, err
	}
	defer root.Close()
	out := make(map[string]diskEntry, len(files))
	for _, p := range files {
		p = path.Clean(p)
		if _, dup := out[p]; dup {
			continue
		}
		info, err := root.Lstat(p)
		if os.IsNotExist(err) {
			continue
		}
		if err != nil {
			return nil, err
		}
		if !info.Mode().IsRegular() {
			return nil, fmt.Errorf("%s 不是普通文件", p)
		}
		mode := modeString(info.Mode())
		size := info.Size()
		modTime := info.ModTime()
		var de diskEntry
		de.mode = mode
		de.size = size
		de.modTime = modTime

		if kf, ok := known[p]; ok && kf.Data != nil && int64(len(kf.Data)) == size && (kf.ModTime.IsZero() || kf.ModTime.Equal(modTime)) {
			de.sha256 = kf.SHA256
			if loadAllBytes {
				de.data = kf.Data
			}
			out[p] = de
			continue
		}
		if prev != nil {
			if pe, ok := prev[p]; ok && pe.mode == mode && pe.size == size && !pe.modTime.IsZero() && pe.modTime.Equal(modTime) {
				de.sha256 = pe.sha256
				if loadAllBytes {
					data, err := root.ReadFile(p)
					if err != nil {
						return nil, err
					}
					de.sha256 = sha256.Sum256(data)
					de.data = data
				}
				out[p] = de
				continue
			}
		}
		data, err := root.ReadFile(p)
		if err != nil {
			return nil, err
		}
		de.sha256 = sha256.Sum256(data)
		de.data = data
		out[p] = de
	}
	return out, nil
}

func entriesMatch(cur map[string]diskEntry, prev map[string]cachedEntry) bool {
	if prev == nil || len(cur) != len(prev) {
		return false
	}
	for p, de := range cur {
		pe, ok := prev[p]
		if !ok || pe.mode != de.mode || pe.sha256 != de.sha256 {
			return false
		}
	}
	return true
}

func recordSnapshotCached(g Git, ctx context.Context, cache *SnapshotCache, files []string, known map[string]KnownFile, summary string, onlyChanges bool) (string, error) {
	if cache != nil && cache.dir != g.Dir {
		cache.Reset()
		cache.dir = g.Dir
	}
	tip, err := readHistoryTipFast(g, ctx)
	if err != nil {
		return "", err
	}
	warm := cache != nil && cache.entries != nil && cache.tip == tip
	var prev map[string]cachedEntry
	if warm {
		prev = cache.entries
	} else if onlyChanges && tip != "" {
		loaded, err := loadTipEntries(g, ctx, tip)
		if err != nil {
			return "", err
		}
		prev = loaded
		if cache != nil {
			cache.tip = tip
			cache.entries = loaded
			warm = true
		}
	}

	cur, err := scanWorktreeEntries(g, files, known, prev, !warm)
	if err != nil {
		return "", err
	}
	if onlyChanges && tip != "" && entriesMatch(cur, prev) {
		return "", nil
	}

	// Ensure bytes are present for any path we will emit to fast-import.
	var root *os.Root
	readMissing := func(p string, de *diskEntry) error {
		if de.data != nil {
			return nil
		}
		if kf, ok := known[p]; ok && kf.Data != nil && sha256.Sum256(kf.Data) == de.sha256 {
			de.data = kf.Data
			return nil
		}
		if root == nil {
			var err error
			root, err = os.OpenRoot(g.Dir)
			if err != nil {
				return err
			}
		}
		data, err := root.ReadFile(p)
		if err != nil {
			return err
		}
		de.data = data
		return nil
	}
	defer func() {
		if root != nil {
			root.Close()
		}
	}()

	now := time.Now()
	var stream bytes.Buffer
	fmt.Fprintf(&stream, "commit %s\n", historyRef)
	fmt.Fprintf(&stream, "committer Guix Center <guix-center@localhost> %d +0000\n", now.Unix())
	fmt.Fprintf(&stream, "data %d\n%s\n", len(summary), summary)
	if tip != "" {
		fmt.Fprintf(&stream, "from %s\n", tip)
	}
	if !warm {
		stream.WriteString("deleteall\n")
	} else {
		var dels []string
		for p := range prev {
			if _, ok := cur[p]; !ok {
				dels = append(dels, p)
			}
		}
		slices.Sort(dels)
		for _, p := range dels {
			fmt.Fprintf(&stream, "D %s\n", quoteFastImportPath(p))
		}
	}

	paths := make([]string, 0, len(cur))
	for p := range cur {
		paths = append(paths, p)
	}
	slices.Sort(paths)
	for _, p := range paths {
		de := cur[p]
		if warm {
			if pe, ok := prev[p]; ok && pe.mode == de.mode && pe.sha256 == de.sha256 {
				continue
			}
		}
		if err := readMissing(p, &de); err != nil {
			return "", err
		}
		fmt.Fprintf(&stream, "M %s inline %s\n", de.mode, quoteFastImportPath(p))
		fmt.Fprintf(&stream, "data %d\n", len(de.data))
		stream.Write(de.data)
		stream.WriteByte('\n')
		cur[p] = de
	}
	stream.WriteString("done\n")

	if _, err := g.runEnv(ctx, &stream, fastImportEnv(), "fast-import", "--quiet", "--done"); err != nil {
		return "", err
	}
	hash, err := readHistoryTipFast(g, ctx)
	if err != nil {
		return "", err
	}
	if hash == "" {
		return "", errors.New("fast-import 后读不到快照引用")
	}
	if cache != nil {
		nextEntries := make(map[string]cachedEntry, len(cur))
		for p, de := range cur {
			nextEntries[p] = cachedEntry{
				mode:    de.mode,
				sha256:  de.sha256,
				size:    de.size,
				modTime: de.modTime,
			}
		}
		cache.dir = g.Dir
		cache.tip = hash
		cache.entries = nextEntries
		if cache.historyLoaded {
			c := Commit{Hash: hash, Subject: summary, When: time.Unix(now.Unix(), 0)}
			cache.history = append([]Commit{c}, cache.history...)
		}
	}
	return hash, nil
}

func historyListCached(g Git, ctx context.Context, cache *SnapshotCache) ([]Commit, error) {
	if cache == nil {
		return historyList(g, ctx, -1)
	}
	if cache.dir != g.Dir {
		cache.Reset()
		cache.dir = g.Dir
	}
	tip, err := readHistoryTipFast(g, ctx)
	if err != nil {
		return nil, err
	}
	if tip == "" {
		cache.tip = ""
		cache.history = nil
		cache.historyLoaded = true
		return nil, nil
	}
	if cache.historyLoaded && cache.tip == tip {
		return slices.Clone(cache.history), nil
	}
	commits, err := historyList(g, ctx, -1)
	if err != nil {
		return nil, err
	}
	cache.tip = tip
	cache.history = commits
	cache.historyLoaded = true
	return slices.Clone(commits), nil
}

func historyTreeFiles(g Git, ctx context.Context, commit string) (map[string]TreeFile, error) {
	out, err := g.run(ctx, nil, "archive", "--format=tar", commit)
	if err != nil {
		return nil, err
	}
	files := map[string]TreeFile{}
	tr := tar.NewReader(bytes.NewReader(out))
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, fmt.Errorf("读取 %s 的树: %w", commit, err)
		}
		if hdr.Typeflag != tar.TypeReg {
			continue
		}
		data, err := io.ReadAll(io.LimitReader(tr, 16<<20))
		if err != nil {
			return nil, err
		}
		mode := fs.FileMode(0o644)
		if hdr.Mode&0o100 != 0 {
			mode = 0o755
		}
		files[path.Clean(hdr.Name)] = TreeFile{Data: data, Mode: mode}
	}
	return files, nil
}
