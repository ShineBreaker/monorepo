// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// manifestFile is the optional repository manifest, relative to the root.
// It declares the entry points, the repository-wide -L directories and the
// selectable hosts; see docs/design/STRUCTURE.md.
const manifestFile = "guix-center/repo.scm"

// manifest is one parse of guix-center/repo.scm. Paths are validated
// repository-relative POSIX paths. HomeSet, ChannelsSet and LockSet tell a
// declared empty value ("no home entry", "no channels file") from an absent
// key, which falls back to the default probe.
type manifest struct {
	Entry       string
	HomeEntry   string
	HomeSet     bool
	LoadPaths   []string
	Channels    string
	ChannelsSet bool
	Lock        string
	LockSet     bool
	Hosts       []manifestHost
}

// manifestHost is one (hosts …) element: the public RepoHost plus the keys
// it declared, so an empty home-entry stays different from an absent one.
type manifestHost struct {
	Host    RepoHost
	HomeSet bool
}

// manifestForm is one element of a manifest table: the key and the forms
// that carry its value. Both (KEY . VALUE) and (KEY VALUE …) are read, so a
// one-value key may be written either way and a list-valued key does not
// need the dot.
type manifestForm struct {
	Key    string
	Values []*sexp.Node
}

// readManifest parses guix-center/repo.scm under the repository root, which
// the caller already resolved with EvalSymlinks. A missing manifest is not an
// error: it returns nil, and the layout falls back to the default probe.
func readManifest(root string) (*manifest, error) {
	path := filepath.Join(root, filepath.FromSlash(manifestFile))
	info, err := os.Stat(path)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, nil
		}
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	if !info.Mode().IsRegular() {
		return nil, fmt.Errorf("%s 不是普通文件: %w", path, errs.ErrValidation)
	}
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w: %v", path, errs.ErrValidation, err)
	}
	// 一个清单文件就是一张表；多写一个顶层表单说明作者理解错了形状，
	// 静默取第一个会掩盖错误。
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return nil, fmt.Errorf("%s 顶层必须是单个清单表: %w", path, errs.ErrValidation)
	}
	table, err := manifestTable(path, forms[0])
	if err != nil {
		return nil, err
	}
	m := &manifest{}
	if err := m.read(path, root, table); err != nil {
		return nil, err
	}
	return m, nil
}

// read fills the manifest from its table. An unknown or repeated key is
// refused rather than ignored: a typo such as home-enty would otherwise
// silently disable the home entry.
func (m *manifest) read(path, root string, table []manifestForm) error {
	seen := make(map[string]bool, len(table))
	for _, form := range table {
		key := form.Key
		if seen[key] {
			return fmt.Errorf("%s: 清单键 %s 重复: %w", path, key, errs.ErrValidation)
		}
		seen[key] = true
		switch key {
		case "entry", "home-entry":
			node, err := manifestScalar(path, form)
			if err != nil {
				return err
			}
			rel, err := manifestFileIn(path, root, key, node)
			if err != nil {
				return err
			}
			if key == "entry" {
				if rel == "" {
					return fmt.Errorf("%s: entry 不能为空: %w", path, errs.ErrValidation)
				}
				m.Entry = rel
				break
			}
			m.HomeEntry, m.HomeSet = rel, true
		case "load-paths":
			paths, err := manifestDirs(path, root, key, form.Values)
			if err != nil {
				return err
			}
			m.LoadPaths = paths
		case "channels", "lock":
			node, err := manifestScalar(path, form)
			if err != nil {
				return err
			}
			rel, err := manifestMaybeFile(path, root, key, node)
			if err != nil {
				return err
			}
			if key == "channels" {
				m.Channels, m.ChannelsSet = rel, true
				break
			}
			m.Lock, m.LockSet = rel, true
		case "hosts":
			hosts, err := manifestHosts(path, root, form.Values)
			if err != nil {
				return err
			}
			m.Hosts = hosts
		default:
			return fmt.Errorf("%s: 无法识别的清单键 %s: %w", path, key, errs.ErrValidation)
		}
	}
	return nil
}

// manifestHosts parses the (hosts …) tables. Every host needs a unique name
// and an entry inside the repository; existence of that entry is checked when
// the host is selected, so one half-written machine does not block the rest.
func manifestHosts(path, root string, values []*sexp.Node) ([]manifestHost, error) {
	var hosts []manifestHost
	names := make(map[string]bool)
	for _, item := range manifestTableList(values) {
		table, err := manifestTable(path, item)
		if err != nil {
			return nil, err
		}
		h := manifestHost{}
		seen := make(map[string]bool, len(table))
		for _, form := range table {
			key := form.Key
			if seen[key] {
				return nil, fmt.Errorf("%s: 主机键 %s 重复: %w", path, key, errs.ErrValidation)
			}
			seen[key] = true
			switch key {
			case "name", "title":
				node, err := manifestScalar(path, form)
				if err != nil {
					return nil, err
				}
				text, err := manifestText(path, key, node)
				if err != nil {
					return nil, err
				}
				if key == "name" {
					h.Host.Name = text
				} else {
					h.Host.Title = text
				}
			case "entry", "home-entry":
				node, err := manifestScalar(path, form)
				if err != nil {
					return nil, err
				}
				rel, err := manifestMaybeFile(path, root, key, node)
				if err != nil {
					return nil, err
				}
				if key == "entry" {
					h.Host.Entry = rel
					break
				}
				h.Host.HomeEntry, h.HomeSet = rel, true
			case "load-paths":
				paths, err := manifestDirs(path, root, key, form.Values)
				if err != nil {
					return nil, err
				}
				h.Host.LoadPaths = paths
			default:
				return nil, fmt.Errorf("%s: 无法识别的主机键 %s: %w", path, key, errs.ErrValidation)
			}
		}
		if h.Host.Name == "" {
			return nil, fmt.Errorf("%s: 主机缺少 name: %w", path, errs.ErrValidation)
		}
		if names[h.Host.Name] {
			return nil, fmt.Errorf("%s: 主机 %s 重复: %w", path, h.Host.Name, errs.ErrValidation)
		}
		names[h.Host.Name] = true
		if h.Host.Entry == "" {
			return nil, fmt.Errorf("%s: 主机 %s 缺少 entry: %w", path, h.Host.Name, errs.ErrValidation)
		}
		hosts = append(hosts, h)
	}
	return hosts, nil
}

// publicHosts is the Repo.Hosts view of a manifest.
func publicHosts(m *manifest) []RepoHost {
	if m == nil || len(m.Hosts) == 0 {
		return nil
	}
	hosts := make([]RepoHost, 0, len(m.Hosts))
	for _, h := range m.Hosts {
		hosts = append(hosts, h.Host)
	}
	return hosts
}

// manifestTable reads a list of (KEY . VALUE) and (KEY VALUE …) elements.
func manifestTable(path string, n *sexp.Node) ([]manifestForm, error) {
	list := unwrapList(n)
	if list == nil {
		return nil, fmt.Errorf("%s: 清单必须是 (键 . 值) 表: %w", path, errs.ErrValidation)
	}
	var table []manifestForm
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List || item.Prefix != "" {
			return nil, fmt.Errorf("%s: 清单项必须是 (键 . 值) 列表: %w", path, errs.ErrValidation)
		}
		parts := dataNodes(item)
		if len(parts) < 2 {
			return nil, fmt.Errorf("%s: 清单项缺少值: %w", path, errs.ErrValidation)
		}
		key, ok := manifestKey(parts[0])
		if !ok {
			return nil, fmt.Errorf("%s: 清单键必须是字符串或符号: %w", path, errs.ErrValidation)
		}
		values := parts[1:]
		// 点对 (KEY . VALUE) 的第二个表单是点本身，值在它后面。
		if len(values) == 2 && values[0].Kind == sexp.Symbol && values[0].Text == "." {
			values = values[1:]
		}
		for _, value := range values {
			if value.Kind == sexp.Symbol && value.Text == "." {
				return nil, fmt.Errorf("%s: 清单项 %s 的点写错了位置: %w", path, key, errs.ErrValidation)
			}
		}
		table = append(table, manifestForm{Key: key, Values: values})
	}
	return table, nil
}

// manifestTableList is the data of a key that holds tables: the values of a
// proper list, or the tables inside the single list of a dotted pair.
func manifestTableList(values []*sexp.Node) []*sexp.Node {
	if len(values) == 1 {
		if list := unwrapList(values[0]); list != nil && holdsTables(list) {
			return dataNodes(list)
		}
	}
	return values
}

// holdsTables reports whether every element of list is itself a table of
// (KEY VALUE) forms, the shape of the manifest's hosts.
func holdsTables(list *sexp.Node) bool {
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List {
			return false
		}
		if inner := dataNodes(item); len(inner) == 0 || inner[0].Kind != sexp.List {
			return false
		}
	}
	return true
}

// manifestKey reads the key of a manifest element: a string or a symbol.
func manifestKey(n *sexp.Node) (string, bool) {
	switch n.Kind {
	case sexp.String:
		return n.Value()
	case sexp.Symbol:
		return n.Text, true
	}
	return "", false
}

// manifestScalar reads the single value of a scalar key.
func manifestScalar(path string, form manifestForm) (*sexp.Node, error) {
	if len(form.Values) != 1 {
		return nil, fmt.Errorf("%s: %s 需要且只有一个值: %w", path, form.Key, errs.ErrValidation)
	}
	return form.Values[0], nil
}

// manifestFileIn reads a path that must exist as a regular file. An empty
// value returns "", which the callers read as "declared, but none".
func manifestFileIn(path, root, key string, n *sexp.Node) (string, error) {
	rel, err := manifestMaybeFile(path, root, key, n)
	if err != nil || rel == "" {
		return rel, err
	}
	if !isFile(filepath.Join(root, filepath.FromSlash(rel))) {
		return "", fmt.Errorf("%s: %s 不是普通文件: %s: %w", path, key, rel, errs.ErrNotFound)
	}
	return rel, nil
}

// manifestMaybeFile reads a declared path without requiring it to exist; a
// declared lock file is created by the first guix pull, not by hand.
func manifestMaybeFile(path, root, key string, n *sexp.Node) (string, error) {
	raw, err := manifestText(path, key, n)
	if err != nil || strings.TrimSpace(raw) == "" {
		return "", err
	}
	return manifestPath(path, root, key, raw)
}

// manifestDirs reads the -L directories of a key. Each one must exist and be
// a directory; the result is deduplicated in declared order.
func manifestDirs(path, root, key string, values []*sexp.Node) ([]string, error) {
	items := values
	if len(values) == 1 {
		if list := unwrapList(values[0]); list != nil {
			items = dataNodes(list)
		}
	}
	var dirs []string
	for _, item := range items {
		rel, err := manifestRel(path, root, key, item)
		if err != nil {
			return nil, err
		}
		abs := filepath.Join(root, filepath.FromSlash(rel))
		if !isDir(abs) {
			if isFile(abs) {
				return nil, fmt.Errorf("%s: %s %s 不是目录: %w", path, key, rel, errs.ErrValidation)
			}
			return nil, fmt.Errorf("%s: %s 目录 %s 不存在: %w", path, key, rel, errs.ErrNotFound)
		}
		dirs = append(dirs, rel)
	}
	return dedupePaths(dirs), nil
}

// manifestText reads a declared string or symbol value.
func manifestText(path, key string, n *sexp.Node) (string, error) {
	if n == nil {
		return "", fmt.Errorf("%s: %s 缺少值: %w", path, key, errs.ErrValidation)
	}
	switch n.Kind {
	case sexp.String:
		if value, ok := n.Value(); ok {
			return value, nil
		}
	case sexp.Symbol:
		return n.Text, nil
	}
	return "", fmt.Errorf("%s: %s 必须是字符串: %w", path, key, errs.ErrValidation)
}

// manifestRel validates one declared path: it must be relative, must not
// climb out of the root, and must still be inside the root once symlinks
// resolve. The caller reports the returned POSIX path, not the raw value, so
// entry and load path names share one spelling.
func manifestRel(path, root, key string, n *sexp.Node) (string, error) {
	raw, err := manifestText(path, key, n)
	if err != nil {
		return "", err
	}
	return manifestPath(path, root, key, raw)
}

// manifestPath is manifestRel on the text of a declared path. It returns the
// POSIX relative form, not the raw value, so entry and load path names share
// one spelling.
func manifestPath(path, root, key, raw string) (string, error) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return "", fmt.Errorf("%s: %s 为空: %w", path, key, errs.ErrValidation)
	}
	if filepath.IsAbs(raw) {
		return "", fmt.Errorf("%s: %s 必须是仓库相对路径: %s: %w", path, key, raw, errs.ErrValidation)
	}
	clean := filepath.Clean(filepath.FromSlash(raw))
	if clean == ".." || strings.HasPrefix(clean, ".."+string(filepath.Separator)) {
		return "", fmt.Errorf("%s: %s 越过仓库根: %s: %w", path, key, raw, errs.ErrValidation)
	}
	abs := filepath.Join(root, clean)
	real, err := filepath.EvalSymlinks(abs)
	if err != nil {
		if !errors.Is(err, fs.ErrNotExist) {
			return "", fmt.Errorf("%s: %s %s 无法解析: %w: %v", path, key, raw, errs.ErrValidation, err)
		}
		// 路径还不存在时它本身无害，但最近的已存在祖先若是通往仓库外的
		// 符号链接，后续写入就会落在仓库外。
		real, ok := resolvePrefix(abs)
		if !ok {
			return "", fmt.Errorf("%s: %s %s 无法解析: %w", path, key, raw, errs.ErrValidation)
		}
		if _, err := relativePath(root, real); err != nil {
			return "", fmt.Errorf("%s: %s %s: %w", path, key, raw, errs.ErrValidation)
		}
		return filepath.ToSlash(clean), nil
	}
	if _, err := relativePath(root, real); err != nil {
		return "", fmt.Errorf("%s: %s %s: %w", path, key, raw, errs.ErrValidation)
	}
	return filepath.ToSlash(clean), nil
}

// resolvePrefix resolves the longest existing ancestor of abs, so a path that
// does not exist yet can still be checked for where it would land.
func resolvePrefix(abs string) (string, bool) {
	for p := filepath.Clean(abs); ; p = filepath.Dir(p) {
		if real, err := filepath.EvalSymlinks(p); err == nil {
			return real, true
		}
		if parent := filepath.Dir(p); parent == p {
			return "", false
		}
	}
}

// dedupePaths drops empty items and repeats, keeping the declared order.
func dedupePaths(paths []string) []string {
	if len(paths) == 0 {
		return nil
	}
	seen := make(map[string]bool, len(paths))
	var out []string
	for _, p := range paths {
		if p == "" || seen[p] {
			continue
		}
		seen[p] = true
		out = append(out, p)
	}
	return out
}
