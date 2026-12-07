package app

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// Snapshots lists the change history chain, newest first. It is empty
// before the first edit.
func (a *App) Snapshots() ([]deploy.Commit, error) {
	m := a.Model()
	if m == nil {
		return nil, errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	return g.History(ctx, -1)
}

// RestoreTo returns the repository's managed files to the state one
// snapshot carries. The restore itself is written and snapshotted like
// every edit, so nothing is ever lost: restoring back and forth walks
// the chain. Files the snapshot does not carry are deleted (they were
// created after that point); the deletion is recoverable through the
// snapshot the restore itself leaves behind.
func (a *App) RestoreTo(hash string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}

	history, err := g.History(ctx, -1)
	if err != nil {
		return err
	}
	var point deploy.Commit
	for _, c := range history {
		if len(hash) >= 4 && strings.HasPrefix(c.Hash, hash) {
			if point.Hash != "" {
				return fmt.Errorf("快照缩写不唯一: %w", errs.ErrValidation)
			}
			point = c
		}
	}
	if point.Hash == "" {
		return fmt.Errorf("编辑历史中没有该快照: %w", errs.ErrNotFound)
	}
	files, err := g.HistoryFiles(ctx, point.Hash)
	if err != nil {
		return fmt.Errorf("读取快照: %w", err)
	}
	tipFiles, err := g.HistoryFiles(ctx, history[0].Hash)
	if err != nil {
		return err
	}
	managed := append(snapshotFilesOf(m, nil), tipFiles...)
	managed = append(managed, files...)
	slices.Sort(managed)
	managed = slices.Compact(managed)

	// 先读出全部内容再动盘：读失败时盘上一个字节都没改。
	target := make(map[string][]byte, len(files))
	for _, f := range files {
		data, err := g.HistoryFile(ctx, point.Hash, f)
		if err != nil {
			return fmt.Errorf("读取 %s: %w", f, err)
		}
		target[f] = data
	}

	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return err
	}
	defer root.Close()
	if _, err := g.EnsureBaseline(ctx, managed, "外部改动"); err != nil {
		return fmt.Errorf("恢复前基线快照失败，已中止（未改动任何文件）: %w", err)
	}
	for _, path := range managed {
		data, keep := target[path]
		if !keep {
			if err := root.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
				return err
			}
			continue
		}
		if err := root.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			return err
		}
		if err := atomicfile.WriteFileIn(root, path, data, 0o600); err != nil {
			return fmt.Errorf("写入 %s: %w", path, err)
		}
	}

	subject := fmt.Sprintf("恢复到 %.8s（%s）", point.Hash, point.Subject)
	if _, err := g.Snapshot(ctx, managed, subject); err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: fmt.Errorf("恢复快照失败（文件已恢复）: %w", err)})
	}
	a.rereadAll()
	a.RefreshPending()
	a.GitStatus()
	a.RefreshIndexes()
	return nil
}
