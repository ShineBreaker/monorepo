// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"os"
	"path/filepath"

	"github.com/shinebreaker/guix-center/internal/dotfiles"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// Dotfiles 是最近一次扫描的快照，nil 表示尚未扫描或没有 dotfiles 仓库。
func (a *App) Dotfiles() *dotfiles.State {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.dotfiles
}

// RefreshDotfiles 扫描 dotfiles 仓库。根目录不存在时状态置空而不是报错：
// 没有这个仓库的用户不该看到一个错误页。
func (a *App) RefreshDotfiles() {
	go func() {
		a.mu.Lock()
		repo := a.repo
		a.mu.Unlock()
		if repo == nil {
			a.mu.Lock()
			a.dotfiles = nil
			a.mu.Unlock()
			a.emit(Event{Kind: SnapshotReady})
			return
		}
		root := dotfiles.DefaultRoot(repo.Root)
		// 链接目标记的是真实路径：根目录本身经符号链接到达时
		//（比如演示环境把 dotfiles 链进仓库）必须先解引用再比对。
		if resolved, err := filepath.EvalSymlinks(root); err == nil {
			root = resolved
		}
		if _, err := os.Stat(root); err != nil {
			a.mu.Lock()
			a.dotfiles = nil
			a.mu.Unlock()
			a.emit(Event{Kind: SnapshotReady})
			return
		}
		home, _ := os.UserHomeDir()
		state, err := dotfiles.Scan(root, home)
		a.mu.Lock()
		a.dotfiles = state
		a.mu.Unlock()
		a.emit(Event{Kind: SnapshotReady, Err: err})
	}()
}

// StowPackage 部署一个包，完成后重扫。
func (a *App) StowPackage(name string) error {
	a.mu.Lock()
	state := a.dotfiles
	a.mu.Unlock()
	if state == nil {
		return errs.ErrNotFound
	}
	for _, p := range state.Packages {
		if p.Name != name {
			continue
		}
		home, _ := os.UserHomeDir()
		if err := dotfiles.Stow(state.Root, p, home); err != nil {
			return err
		}
		a.RefreshDotfiles()
		return nil
	}
	return errs.ErrNotFound
}

// UnstowPackage 撤出一个包，完成后重扫。
func (a *App) UnstowPackage(name string) error {
	a.mu.Lock()
	state := a.dotfiles
	a.mu.Unlock()
	if state == nil {
		return errs.ErrNotFound
	}
	for _, p := range state.Packages {
		if p.Name != name {
			continue
		}
		home, _ := os.UserHomeDir()
		if err := dotfiles.Unstow(state.Root, p, home); err != nil {
			return err
		}
		a.RefreshDotfiles()
		return nil
	}
	return errs.ErrNotFound
}
