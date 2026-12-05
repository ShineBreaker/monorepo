package app

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// SnapshotEntry is one point of the change history chain.
type SnapshotEntry struct {
	Hash    string
	Subject string
	When    time.Time
}

// Snapshots lists the change history chain, newest first. It is empty
// before the first edit.
func (a *App) Snapshots() ([]SnapshotEntry, error) {
	m := a.Model()
	if m == nil {
		return nil, errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	commits, err := g.History(ctx, -1)
	if err != nil {
		return nil, err
	}
	out := make([]SnapshotEntry, 0, len(commits))
	for _, c := range commits {
		out = append(out, SnapshotEntry{Hash: c.Hash, Subject: c.Subject, When: c.When})
	}
	return out, nil
}

// RestoreTo returns the repository's managed files to the state one
// snapshot carries. The restore itself is written and snapshotted like
// every edit, so nothing is ever lost: restoring back and forth walks
// the chain. Files the snapshot does not carry are deleted (they were
// created after that point); the deletion is recoverable through the
// snapshot the restore itself leaves behind.
func (a *App) RestoreTo(hash string) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}

	files, err := g.HistoryFiles(ctx, hash)
	if err != nil {
		return fmt.Errorf("读取快照: %w", err)
	}

	// 当前管理的文件并集：模型文件 ∪ 链端快照文件。目标是快照没有而
	// 当前有的文件要被删掉。
	current := map[string]bool{}
	for path := range m.Files {
		current[path] = true
	}
	if tip := g.HistoryTip(ctx); tip != "" {
		if tipFiles, err := g.HistoryFiles(ctx, tip); err == nil {
			for _, f := range tipFiles {
				current[f] = true
			}
		}
	}
	target := map[string]bool{}
	for _, f := range files {
		target[f] = true
	}

	// 先读出全部内容再动盘：读失败时盘上一个字节都没改。
	type blob struct {
		path string
		data []byte
	}
	var writes []blob
	for _, f := range files {
		data, err := g.HistoryFile(ctx, hash, f)
		if err != nil {
			return fmt.Errorf("读取 %s: %w", f, err)
		}
		writes = append(writes, blob{f, data})
	}
	sort.Slice(writes, func(i, j int) bool { return writes[i].path < writes[j].path })

	var removals []string
	for f := range current {
		if !target[f] {
			removals = append(removals, f)
		}
	}

	// 写入前补基线，写入后拍快照——与 apply 同一条纪律。
	flat := make([]string, 0, len(current))
	for f := range current {
		flat = append(flat, f)
	}
	sort.Strings(flat)
	// F1 裁决：恢复是覆盖性操作，与编辑共用同一条基线纪律但失败语义
	// 收紧——盘上状态与链端不一致时先把当前状态补进链（外部手改因此
	// 可找回），补不进就中止恢复，盘上不动一个字节。编辑路径的基线
	// 失败降级为事件，是因为编辑本身合法且原子；恢复的唯一合法性
	// 来自链可逆，保护缺位就没有恢复。
	if err := strictBaseline(ctx, g, flat); err != nil {
		return fmt.Errorf("恢复前基线快照失败，已中止（未改动任何文件）: %w", err)
	}

	for _, w := range writes {
		if err := writeFileAtomic(filepath.Join(m.Repo.Root, filepath.FromSlash(w.path)), w.data); err != nil {
			return fmt.Errorf("写入 %s: %w", w.path, err)
		}
	}
	for _, f := range removals {
		abs := filepath.Join(m.Repo.Root, filepath.FromSlash(f))
		if err := os.Remove(abs); err != nil && !errors.Is(err, os.ErrNotExist) {
			return fmt.Errorf("删除 %s: %w", f, err)
		}
	}

	subject := restoreSummary(ctx, g, hash)
	// 恢复快照直接走链，summary 指名回到的点；失败降级同 apply。
	snapFiles := append(append([]string{}, flat...), files...)
	sort.Strings(snapFiles)
	dedup := snapFiles[:0]
	last := ""
	for _, f := range snapFiles {
		if f != last {
			dedup = append(dedup, f)
			last = f
		}
	}
	if _, err := g.Snapshot(ctx, dedup, subject); err != nil {
		a.emit(Event{Kind: ModelLoaded, Err: fmt.Errorf("恢复快照失败（文件已恢复）: %w", err)})
	}
	a.rereadAll()
	a.RefreshPending()
	return nil
}

// restoreSummary 给恢复快照起名：指名回到哪个点的哪条改动。
func restoreSummary(ctx context.Context, g deploy.Git, hash string) string {
	if len(hash) > 8 {
		hash = hash[:8]
	}
	out, err := g.History(ctx, -1)
	if err == nil {
		for _, c := range out {
			if strings.HasPrefix(c.Hash, hash) {
				return fmt.Sprintf("恢复到 %s（%s）", hash, c.Subject)
			}
		}
	}
	return fmt.Sprintf("恢复到 %s", hash)
}

// writeFileAtomic 是同目录临时文件加 rename 的最小原子写。
func writeFileAtomic(path string, data []byte) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(path), "."+filepath.Base(path)+".tmp-*")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		os.Remove(tmpName)
		return err
	}
	if err := tmp.Close(); err != nil {
		os.Remove(tmpName)
		return err
	}
	if err := os.Rename(tmpName, path); err != nil {
		os.Remove(tmpName)
		return err
	}
	return nil
}

// strictBaseline 是恢复的基线纪律：工作区状态与链端不一致时补进链，
// 失败返回错误而不是降级为事件——调用方据此中止覆盖性操作。
func strictBaseline(ctx context.Context, g deploy.Git, files []string) error {
	summary := "外部改动"
	if g.HistoryTip(ctx) == "" {
		summary = "初始状态"
	}
	_, err := g.EnsureBaseline(ctx, files, summary)
	return err
}
