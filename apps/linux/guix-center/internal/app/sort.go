package app

import (
	"bytes"
	"context"
	"fmt"
	osexec "os/exec"
	"strconv"
	"time"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// sort.go: the introduction-time key for item sorting. The model rewrites
// the bytes; this layer owns the Git lookup because config stays stdlib-
// only. git blame's author time of the item's first line approximates its
// introduction time: honest for untouched lines, drifting for edited ones.
// Uncommitted lines count as now, matching blame's own convention.

// blameTimes returns one unix-seconds entry per line of the file
// (1-based index = line number). A non-Git repository or missing file
// yields nil without error: unknown times sort last.
func blameTimes(ctx context.Context, root, rel string) []int64 {
	cmd := osexec.CommandContext(ctx, "git", "blame", "--porcelain", "--", rel)
	cmd.Dir = root
	cmd.Env = append(cmd.Environ(), "LC_ALL=C")
	out, err := cmd.Output()
	if err != nil {
		return nil
	}
	// --porcelain 为每一行重复提交头；按行号推进，作者时间戳取每行第一次
	// 出现的 author-time。行号来自 porcelain 的 final lineno 头字段。
	var times []int64
	lines := bytes.Split(out, []byte("\n"))
	var curTime int64
	var curLine int
	for _, ln := range lines {
		fields := bytes.Fields(ln)
		if len(fields) == 4 && len(fields[0]) == 40 {
			// 头行：<sha> <orig> <final> <nlines>
			if n, err := strconv.Atoi(string(fields[2])); err == nil {
				curLine = n
			}
			curTime = 0
			continue
		}
		if bytes.HasPrefix(ln, []byte("author-time ")) {
			if t, err := strconv.ParseInt(string(bytes.TrimPrefix(ln, []byte("author-time "))), 10, 64); err == nil {
				curTime = t
			}
			continue
		}
		if len(ln) > 0 && ln[0] == '\t' && curLine > 0 {
			for len(times) < curLine {
				times = append(times, 0)
			}
			times[curLine-1] = curTime
			curLine++
		}
	}
	return times
}

// lineOfByte counts newlines before pos: the 1-based line of a byte offset.
func lineOfByte(data []byte, pos int) int {
	line := 1
	for i := 0; i < pos && i < len(data); i++ {
		if data[i] == '\n' {
			line++
		}
	}
	return line
}

// SortCollection reorders a services or packages collection within its
// groups. For config.SortByTime the introduction times come from git
// blame of the item's first line; repositories without Git treat every
// item as unknown-time (stable no-op-ish ordering).
func (a *App) SortCollection(collID string, kind config.SortKeyKind, descending bool) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	var times []int64
	if kind == config.SortByTime {
		col, err := collectionOf(m, collID)
		if err != nil {
			return err
		}
		n := len(col.Services)
		if col.Kind == config.Packages {
			n = len(col.Items)
		}
		fm := m.Files[col.File]
		if fm == nil {
			return errs.ErrNotFound
		}
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		blame := blameTimes(ctx, m.Repo.Root, col.File)
		times = make([]int64, n)
		for i := 0; i < n; i++ {
			var start int
			if col.Kind == config.Services {
				start = col.Services[i].Start
			} else {
				start = col.Items[i].Node.Start
			}
			line := lineOfByte(fm.Data, start)
			if blame != nil && line-1 < len(blame) {
				times[i] = blame[line-1]
			}
		}
	}
	return a.apply(m.SortItems(collID, kind, descending, times))
}

// collectionOf 按 ID 找集合。
func collectionOf(m *config.Model, id string) (*config.Collection, error) {
	for i := range m.Collections {
		if m.Collections[i].ID == id {
			return &m.Collections[i], nil
		}
	}
	return nil, fmt.Errorf("%s: %w", id, errs.ErrNotFound)
}
