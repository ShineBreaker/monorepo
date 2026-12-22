package app

import (
	"context"
	"crypto/sha256"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// Snapshots lists the change history chain, newest first, using SnapshotCache
// so repeated calls take zero git subprocesses when the ref has not moved.
func (a *App) Snapshots() ([]deploy.Commit, error) {
	m := a.Model()
	if m == nil {
		return nil, errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	a.snapshotCacheMu.Lock()
	defer a.snapshotCacheMu.Unlock()
	return g.HistoryCached(ctx, &a.snapshotCache)
}

// RestoreTo returns the repository's managed files to the state one
// snapshot carries using one git archive read and cached fast-import snapshots.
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

	a.snapshotCacheMu.Lock()
	history, err := g.HistoryCached(ctx, &a.snapshotCache)
	a.snapshotCacheMu.Unlock()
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
	targetTree, err := g.HistoryTreeFiles(ctx, point.Hash)
	if err != nil {
		return fmt.Errorf("读取快照: %w", err)
	}
	tipFiles, err := g.HistoryFiles(ctx, history[0].Hash)
	if err != nil {
		return err
	}
	files := make([]string, 0, len(targetTree))
	for p := range targetTree {
		files = append(files, p)
	}
	trackedAtTip := make(map[string]bool, len(tipFiles))
	for _, p := range tipFiles {
		trackedAtTip[p] = true
	}
	managed := append(snapshotFilesOf(m, nil), tipFiles...)
	managed = append(managed, files...)
	slices.Sort(managed)
	managed = slices.Compact(managed)

	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return err
	}
	defer root.Close()
	beforeTip := g.HistoryTipFast(ctx)
	known := knownFilesOf(m, nil)
	a.snapshotCacheMu.Lock()
	baselineHash, err := g.EnsureBaselineCached(ctx, &a.snapshotCache, managed, known, "外部改动")
	a.snapshotCacheMu.Unlock()
	if err != nil {
		return fmt.Errorf("恢复前基线快照失败，已中止（未改动任何文件）: %w", err)
	}
	postKnown := make(map[string]deploy.KnownFile, len(targetTree))
	for _, p := range managed {
		tf, keep := targetTree[p]
		if !keep {
			if trackedAtTip[p] {
				if err := root.Remove(p); err != nil && !errors.Is(err, os.ErrNotExist) {
					return err
				}
			}
			continue
		}
		if dir := filepath.Dir(p); dir != "." {
			if err := root.MkdirAll(dir, 0o755); err != nil {
				return err
			}
		}
		mode := fs.FileMode(0)
		if info, err := root.Stat(p); err == nil && info.Mode().IsRegular() {
			mode = info.Mode().Perm()
		}
		if mode == 0 {
			mode = tf.Mode
			if mode == 0 {
				mode = 0o644
			}
		}
		if err := writeFileInMode(root, p, tf.Data, mode); err != nil {
			return fmt.Errorf("写入 %s: %w", p, err)
		}
		postKnown[p] = deploy.KnownFile{Data: tf.Data, SHA256: sha256.Sum256(tf.Data)}
	}

	subject := fmt.Sprintf("恢复到 %.8s（%s）", point.Hash, point.Subject)
	a.snapshotCacheMu.Lock()
	if _, err := g.SnapshotCached(ctx, &a.snapshotCache, managed, postKnown, subject); err != nil {
		a.snapshotCacheMu.Unlock()
		a.emit(Event{Kind: ModelLoaded, Err: fmt.Errorf("恢复快照失败（文件已恢复）: %w", err)})
	} else {
		a.snapshotCacheMu.Unlock()
	}
	undoHash := beforeTip
	if baselineHash != "" {
		undoHash = baselineHash
	}
	a.mu.Lock()
	a.lastUndoHash = undoHash
	a.mu.Unlock()
	a.rereadAllCached(nil, true)
	a.RefreshPending()
	a.GitStatus()
	a.RefreshIndexes()
	return nil
}
