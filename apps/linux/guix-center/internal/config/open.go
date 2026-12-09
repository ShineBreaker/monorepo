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

func openWithHost(root, host string) (*Repo, error) {
	if host != "" {
		return nil, fmt.Errorf("未找到主机 %q: %w", host, errs.ErrNotFound)
	}
	return open(root)
}

func open(root string) (*Repo, error) {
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
	entry := filepath.Join(abs, "config.scm")
	if !isFile(entry) {
		return nil, fmt.Errorf("%s: %w", entry, errs.ErrNotFound)
	}
	repo := &Repo{Root: abs, Entry: "config.scm"}
	if isFile(filepath.Join(abs, "home.scm")) {
		repo.HomeEntry = "home.scm"
	}
	switch {
	case isFile(filepath.Join(abs, "channels.scm")):
		repo.Channels = "channels.scm"
	case isFile(filepath.Join(abs, "channel.scm")):
		repo.Channels = "channel.scm"
	case isFile(filepath.Join(abs, "source", "channels.scm")):
		repo.Channels = "source/channels.scm"
	case isFile(filepath.Join(abs, "source", "channel.scm")):
		repo.Channels = "source/channel.scm"
	}
	switch {
	case isFile(filepath.Join(abs, "channel.lock")):
		repo.Lock = "channel.lock"
	case isFile(filepath.Join(abs, "source", "channel.lock")):
		repo.Lock = "source/channel.lock"
	}
	if isDir(filepath.Join(abs, "modules")) {
		repo.ModulesDir = "modules"
	}
	if isDir(filepath.Join(abs, "guix-center", "modules")) {
		repo.DescriptorDir = "guix-center/modules"
	}
	return repo, nil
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
