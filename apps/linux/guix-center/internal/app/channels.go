// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// PullChannels runs guix pull -C channels.scm as a job: it fetches and
// builds the channels the repository declares. The current guix pulls, not
// the lock's time-machine: the point of the action is a newer guix. It is
// per-user, unprivileged. Deployments keep using the lock until the user
// locks again.
func (a *App) PullChannels() (string, error) {
	repo := a.Repo()
	if repo == nil {
		return "", errs.ErrNotFound
	}
	if repo.Channels == "" {
		return "", fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	argv := []string{guixstate.GuixPath(), "pull", "-C", repo.Channels}
	return a.start("更新频道", false, func(ctx context.Context, out io.Writer) error {
		if _, err := deploy.RunCommand(ctx, a.deployRunner(out, repo.Root), false, "更新频道", repo.Root, argv); err != nil {
			return err
		}
		a.GitStatus()
		return nil
	}), nil
}

// LockChannels writes guix describe -f channels into the lock file,
// atomically, as the user. The write joins the edit history chain like any
// edit: baseline first, snapshot after; undo reaches the previous lock.
// Without a channels.scm in the repository there is nothing meaningful to
// lock against: the describe would capture the user's current guix, which
// the lock is supposed to replace.
func (a *App) LockChannels() error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	repo := a.Repo()
	if repo == nil {
		return errs.ErrNotFound
	}
	if repo.Channels == "" {
		return fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	rel := repo.Lock
	if rel == "" {
		rel = "channel.lock"
	}
	old, err := os.ReadFile(repo.Abs(rel))
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return a.beginJob("锁定频道", false).run(func(ctx context.Context, _ io.Writer) error {
		out, _, err := a.runner.Run(ctx, exec.Job{
			Title: "锁定频道",
			Dir:   repo.Root,
			Argv:  []string{guixstate.GuixPath(), "describe", "-f", "channels"},
		})
		if err != nil {
			return err
		}
		if _, err := guixstate.ParseChannelLock(out); err != nil {
			return fmt.Errorf("guix describe 的频道锁无效: %w", err)
		}
		m := a.Model()
		if m == nil {
			return errs.ErrNotFound
		}
		if err := a.writeChanges(m, []config.Change{{File: rel, Old: old, New: out, Summary: "锁定频道"}}); err != nil {
			return err
		}
		a.RefreshIndexes()
		return nil
	})
}

// LocateUpdate runs guix locate --update: the locate database refreshes so
// the file search finds freshly installed files. Per-user, unprivileged.
func (a *App) LocateUpdate() (string, error) {
	root := a.Plan().Dir
	return a.start("更新 locate 数据库", false, func(ctx context.Context, out io.Writer) error {
		_, err := deploy.RunCommand(ctx, a.deployRunner(out, root), false, "更新 locate 数据库", "", []string{guixstate.GuixPath(), "locate", "--update"})
		return err
	}), nil
}
