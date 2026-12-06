// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	"fmt"
	"slices"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/config"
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
	return a.start("更新频道", false, func(ctx context.Context) error {
		out, err := a.deployRunner().Run(ctx, "更新频道", repo.Root, argv)
		if err := firstErr(err, out.Err); err != nil {
			return err
		}
		if out.ExitCode != 0 {
			return fmt.Errorf("guix pull 退出码 %d", out.ExitCode)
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
	return a.startSync("锁定频道", func(ctx context.Context) error {
		out, result, err := a.runner.Run(ctx, exec.Job{
			Title: "锁定频道",
			Dir:   repo.Root,
			Argv:  []string{guixstate.GuixPath(), "describe", "-f", "channels"},
		})
		if err := firstErr(err, result.Err); err != nil {
			return err
		}
		if result.ExitCode != 0 {
			return fmt.Errorf("guix describe 退出码 %d", result.ExitCode)
		}
		if len(out) == 0 {
			return fmt.Errorf("guix describe 输出为空: %w", errs.ErrValidation)
		}
		m := a.Model()
		if m == nil {
			return errs.ErrNotFound
		}
		abs := repo.Abs(rel)
		files := snapshotFilesOf(m, nil)
		// 锁文件不在模型里：快照必须额外带上它，否则撤销锁更新恢复不了旧锁。
		if !slices.Contains(files, rel) {
			files = append(files, rel)
			slices.Sort(files)
		}
		a.ensureBaseline(m, files)
		if err := atomicfile.WriteFile(abs, out, 0o600); err != nil {
			return fmt.Errorf("写入 %s: %w", rel, err)
		}
		a.snapshotAfterWrite(m, files, []config.Change{{File: rel, Summary: "锁定频道"}})
		a.GitStatus()
		return nil
	})
}

// LocateUpdate runs guix locate --update: the locate database refreshes so
// the file search finds freshly installed files. Per-user, unprivileged.
func (a *App) LocateUpdate() (string, error) {
	return a.start("更新 locate 数据库", false, func(ctx context.Context) error {
		out, err := a.deployRunner().Run(ctx, "更新 locate 数据库", "", []string{guixstate.GuixPath(), "locate", "--update"})
		if err := firstErr(err, out.Err); err != nil {
			return err
		}
		if out.ExitCode != 0 {
			return fmt.Errorf("guix locate 退出码 %d", out.ExitCode)
		}
		return nil
	}), nil
}

// startSync runs fn on a goroutine like start but returns after it ends.
// Short actions whose result is a file write use it: the caller gets the
// real error instead of a fire-and-forget job id.
func (a *App) startSync(title string, fn func(ctx context.Context) error) error {
	ctx, cancel := context.WithCancel(context.Background())
	j := a.startJob(title, false, cancel)
	err := fn(ctx)
	state := "done"
	if err != nil {
		state = "failed"
	}
	a.finishJob(j, state, err, "")
	return err
}
