package app

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"time"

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
// the chain. Files the chain tip carries and the target does not are
// deleted (they were created after that point); managed external files
// that never entered the chain are kept and enter the restore snapshot.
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
	trackedAtTip := make(map[string]bool, len(tipFiles))
	for _, path := range tipFiles {
		trackedAtTip[path] = true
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
			// 只删除链顶快照追踪过而目标快照没有的文件；只在当前模型受管、
			// 从未入链的外部新文件保留在盘上，并随恢复快照入链。
			if trackedAtTip[path] {
				if err := root.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
					return err
				}
			}
			continue
		}
		if dir := filepath.Dir(path); dir != "." {
			if err := root.MkdirAll(dir, 0o755); err != nil {
				return err
			}
		}
		// 快照只存字节与执行位：文件还在时保留工作树的权限，文件已不在时
		// 按快照里的 100755/100644 重建，脚本恢复后仍是可执行的。
		mode := fs.FileMode(0)
		if info, err := root.Stat(path); err == nil && info.Mode().IsRegular() {
			mode = info.Mode().Perm()
		}
		if mode == 0 {
			mode = snapshotMode(ctx, m.Repo.Root, point.Hash, path)
		}
		if err := writeFileInMode(root, path, data, mode); err != nil {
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

// snapshotMode 读快照里 path 的权限位：快照的 git 树只区分 100755 与
// 100644，与快照记录的执行位一致。
func snapshotMode(ctx context.Context, dir, hash, path string) fs.FileMode {
	cmd := exec.CommandContext(ctx, "git", "ls-tree", hash, "--", path)
	cmd.Dir = dir
	cmd.Env = []string{"LC_ALL=C", "PATH=" + os.Getenv("PATH"), "HOME=" + os.Getenv("HOME")}
	out, err := cmd.Output()
	if err != nil {
		return 0o644
	}
	if fields := strings.Fields(string(out)); len(fields) > 0 && fields[0] == "100755" {
		return 0o755
	}
	return 0o644
}
