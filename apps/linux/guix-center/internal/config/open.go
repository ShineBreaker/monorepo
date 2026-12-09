// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"os"
	"path/filepath"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// openWithHost detects the layout of root and opens the host the manifest
// declares. An empty host takes the manifest's default entry, or its first
// host when the manifest sets no default entry.
func openWithHost(root, host string) (*Repo, error) {
	abs, err := filepath.Abs(root)
	if err != nil {
		return nil, err
	}
	info, err := os.Stat(abs)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, fmt.Errorf("%s: %w", abs, errs.ErrNotFound)
		}
		return nil, err
	}
	if !info.IsDir() {
		return nil, fmt.Errorf("%s 不是目录: %w", abs, errs.ErrValidation)
	}
	// 清单里的路径按真实根校验：仓库根自己可能是软链，两侧都解析后才
	// 能整段比较。
	realRoot, err := filepath.EvalSymlinks(abs)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", abs, err)
	}
	m, err := readManifest(realRoot)
	if err != nil {
		return nil, err
	}
	repo := &Repo{Root: abs}
	if m != nil {
		repo.ManifestFile = manifestFile
		repo.Hosts = publicHosts(m)
		repo.LoadPaths = dedupePaths(m.LoadPaths)
	}
	selected, err := selectHost(m, host)
	if err != nil {
		return nil, err
	}
	if selected != nil {
		// 清单级 -L 目录与主机自己的合并，声明顺序优先。
		repo.LoadPaths = dedupePaths(append(append([]string{}, repo.LoadPaths...), selected.Host.LoadPaths...))
	}
	if err := applyEntry(repo, m, selected); err != nil {
		return nil, err
	}
	applyLayout(repo, m, abs)
	return repo, nil
}

// selectHost picks the host an open targets: the named one, no host when the
// manifest has a default entry of its own, or the first host it declares.
func selectHost(m *manifest, host string) (*manifestHost, error) {
	if host != "" {
		if m == nil {
			return nil, fmt.Errorf("未找到主机 %q: %w", host, errs.ErrNotFound)
		}
		for i := range m.Hosts {
			if m.Hosts[i].Host.Name == host {
				return &m.Hosts[i], nil
			}
		}
		return nil, fmt.Errorf("未找到主机 %q: %w", host, errs.ErrNotFound)
	}
	if m == nil || m.Entry != "" || len(m.Hosts) == 0 {
		return nil, nil
	}
	return &m.Hosts[0], nil
}

// applyEntry fills the active system and home entry. A selected host owns
// both: its own home-entry when declared, and none when it declares none, so
// an embedded Home neither inherits another machine's Home nor falls back to
// an unrelated root home.scm. Only a manifest with an entry of its own, and
// no hosts, probes the root home.scm.
func applyEntry(repo *Repo, m *manifest, selected *manifestHost) error {
	switch {
	case selected != nil:
		repo.Entry, repo.ActiveHost = selected.Host.Entry, selected.Host.Name
		repo.HomeEntry = selected.Host.HomeEntry
	case m != nil && m.Entry != "":
		repo.Entry = m.Entry
		if m.HomeSet {
			repo.HomeEntry = m.HomeEntry
		} else if len(m.Hosts) == 0 {
			repo.HomeEntry = probeHome(repo.Root)
		}
	default:
		repo.Entry = probeEntry(repo.Root)
		if repo.Entry == "" {
			return fmt.Errorf("%s: %w", repo.Root, errs.ErrNotFound)
		}
		repo.HomeEntry = probeHome(repo.Root)
	}
	if repo.Entry == "" {
		return fmt.Errorf("%s: 主机 %s 没有入口: %w", repo.Root, repo.ActiveHost, errs.ErrNotFound)
	}
	for _, rel := range []string{repo.Entry, repo.HomeEntry} {
		if rel == "" {
			continue
		}
		if !isFile(repo.Abs(rel)) {
			return fmt.Errorf("%s: %w", repo.Abs(rel), errs.ErrNotFound)
		}
	}
	return nil
}

// applyLayout fills channels, lock, modules and descriptor directories: a
// value the manifest declares wins, the default probe applies otherwise.
func applyLayout(repo *Repo, m *manifest, root string) {
	switch {
	case m != nil && m.ChannelsSet:
		repo.Channels = m.Channels
	case isFile(filepath.Join(root, "channels.scm")):
		repo.Channels = "channels.scm"
	case isFile(filepath.Join(root, "channel.scm")):
		repo.Channels = "channel.scm"
	case isFile(filepath.Join(root, "source", "channels.scm")):
		repo.Channels = "source/channels.scm"
	case isFile(filepath.Join(root, "source", "channel.scm")):
		repo.Channels = "source/channel.scm"
	}
	switch {
	case m != nil && m.LockSet:
		repo.Lock = m.Lock
	case isFile(filepath.Join(root, "channel.lock")):
		repo.Lock = "channel.lock"
	case isFile(filepath.Join(root, "source", "channel.lock")):
		repo.Lock = "source/channel.lock"
	}
	if isDir(filepath.Join(root, "modules")) {
		repo.ModulesDir = "modules"
	}
	if isDir(filepath.Join(root, "guix-center", "modules")) {
		repo.DescriptorDir = "guix-center/modules"
	}
}

// probeEntry is the default system entry of a repository without a manifest:
// config.scm first, then system.scm.
func probeEntry(root string) string {
	for _, name := range []string{"config.scm", "system.scm"} {
		if isFile(filepath.Join(root, name)) {
			return name
		}
	}
	return ""
}

// probeHome is the default home entry of a repository that declares its
// entries by hand: home.scm when it exists.
func probeHome(root string) string {
	if isFile(filepath.Join(root, "home.scm")) {
		return "home.scm"
	}
	return ""
}

func (r *Repo) abs(rel string) string {
	if r == nil {
		return ""
	}
	if filepath.IsAbs(rel) {
		return filepath.Clean(rel)
	}
	return filepath.Join(r.Root, filepath.FromSlash(rel))
}
