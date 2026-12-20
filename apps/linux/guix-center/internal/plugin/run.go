// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package plugin

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"strings"
	"sync"
	"time"
)

// scanTimeout is ScanTimeout, shortened by tests that check the timeout
// path without waiting ten seconds.
var scanTimeout = ScanTimeout

// Scan runs the plugin's scan executable in its own directory with
// GUI_CENTER_REPO pointing at the repository, and decodes the JSON report.
// The call is bounded by ScanTimeout and OutputLimit; a timeout, an
// over-limit output, a non-zero exit or bad JSON comes back as an error
// carrying the stderr tail, which the page shows instead of the rows.
// extraEnv overrides same-named variables of the inherited environment.
func Scan(p Plugin, repoRoot string, extraEnv ...string) (Report, error) {
	if p.Err != "" {
		return Report{}, errors.New(p.Err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), scanTimeout)
	defer cancel()
	cmd := exec.CommandContext(ctx, "./"+p.Scan)
	cmd.Dir = p.Dir
	cmd.Env = pluginEnv(repoRoot, extraEnv)
	cmd.WaitDelay = WaitDelay
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &limitedWriter{w: &stdout, limit: OutputLimit}
	cmd.Stderr = &stderr
	err := cmd.Run()
	if ctx.Err() == context.DeadlineExceeded {
		return Report{}, fmt.Errorf("scan 超时（%s）: %s", ScanTimeout, tail(stderr.String()))
	}
	if err != nil {
		return Report{}, fmt.Errorf("scan 失败: %v: %s", err, tail(stderr.String()))
	}
	if stdout.Len() >= OutputLimit {
		return Report{}, fmt.Errorf("scan 输出超过 %d 字节上限", OutputLimit)
	}
	rep, err := DecodeReport(&stdout)
	if err != nil {
		return Report{}, fmt.Errorf("scan 输出不是合法 JSON: %v: %s", err, tail(stderr.String()))
	}
	for i := range rep.Sections {
		for j := range rep.Sections[i].Rows {
			row := &rep.Sections[i].Rows[j]
			if row.Status == "" {
				row.Status = "unknown"
			}
		}
	}
	return rep, nil
}

// Run calls one declared action. The arguments travel as JSON on stdin;
// stdout and stderr are merged into out so the interface shows one job log.
// The plugin's exit code decides success and is the first result: 0 on
// success, -1 when the process ended without giving one (it could not
// start, or was killed); the output tail goes into the error so a
// failed action explains itself.
// extraEnv overrides same-named variables of the inherited environment.
func Run(ctx context.Context, p Plugin, action string, args map[string]any, repoRoot string, out io.Writer, extraEnv ...string) (int, error) {
	if p.Err != "" {
		return -1, errors.New(p.Err)
	}
	act, ok := p.Action(action)
	if !ok {
		return -1, fmt.Errorf("插件 %s 没有声明动作 %s", p.ID, action)
	}
	req := map[string]any{"action": action, "args": args, "repo": repoRoot}
	body, err := json.Marshal(req)
	if err != nil {
		return -1, err
	}
	cmd := exec.CommandContext(ctx, "./"+act.Exec)
	cmd.Dir = p.Dir
	cmd.Env = pluginEnv(repoRoot, extraEnv)
	cmd.Stdin = bytes.NewReader(body)
	// 合并输出：作业日志拿全量，错误信息只留尾部。stdout 与 stderr
	// 由两个 copier goroutine 同时写，必须串行化，否则缓冲区和作业日志
	// 都会并发写。尾部缓冲有上限，插件输出再大也只占这么多内存。
	buf := &tailBuffer{limit: tailLimit}
	merged := &lockedWriter{w: io.MultiWriter(out, buf)}
	cmd.Stdout = merged
	cmd.Stderr = merged
	cmd.WaitDelay = WaitDelay
	err = cmd.Run()
	code := -1
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		code = exit.ExitCode()
	}
	if err != nil {
		return code, fmt.Errorf("动作 %s 失败: %v: %s", action, err, tail(buf.String()))
	}
	return 0, nil
}

// pluginEnv returns the inherited environment with extraEnv overriding
// same-named entries and GUI_CENTER_REPO always pointing at repoRoot.
func pluginEnv(repoRoot string, extra []string) []string {
	override := map[string]bool{RepoEnv: true}
	for _, kv := range extra {
		key, _, _ := strings.Cut(kv, "=")
		override[key] = true
	}
	base := os.Environ()
	env := make([]string, 0, len(base)+len(extra)+1)
	for _, kv := range base {
		key, _, _ := strings.Cut(kv, "=")
		if override[key] {
			continue
		}
		env = append(env, kv)
	}
	for _, kv := range extra {
		key, _, _ := strings.Cut(kv, "=")
		if key != RepoEnv {
			env = append(env, kv)
		}
	}
	return append(env, RepoEnv+"="+repoRoot)
}

// tailLimit bounds the merged output Run keeps for the error message.
// The job log still receives every byte.
const tailLimit = 64 << 10

// tailBuffer keeps the last limit bytes written, so a plugin that prints
// a lot costs a fixed amount of memory and still explains its failure.
type tailBuffer struct {
	buf   []byte
	limit int
}

func (b *tailBuffer) Write(p []byte) (int, error) {
	if len(p) >= b.limit {
		b.buf = append(b.buf[:0], p[len(p)-b.limit:]...)
		return len(p), nil
	}
	b.buf = append(b.buf, p...)
	if len(b.buf) > b.limit {
		b.buf = append(b.buf[:0], b.buf[len(b.buf)-b.limit:]...)
	}
	return len(p), nil
}

func (b *tailBuffer) String() string { return string(b.buf) }

// lockedWriter serializes writes from the stdout and stderr copier
// goroutines into one destination.
type lockedWriter struct {
	mu sync.Mutex
	w  io.Writer
}

func (l *lockedWriter) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.w.Write(p)
}

// limitedWriter fails the write once more than limit bytes have arrived,
// so a plugin cannot make the interface buffer an unbounded report.
type limitedWriter struct {
	w     io.Writer
	limit int
	n     int
}

func (l *limitedWriter) Write(p []byte) (int, error) {
	l.n += len(p)
	if l.n > l.limit {
		return 0, fmt.Errorf("超过 %d 字节", l.limit)
	}
	return l.w.Write(p)
}

// tail keeps the last few lines of stderr for an error message.
func tail(s string) string {
	lines := strings.Split(strings.TrimRight(s, "\n"), "\n")
	if len(lines) > 6 {
		lines = lines[len(lines)-6:]
	}
	return strings.Join(lines, " | ")
}

// WaitDelay bounds how long a killed action's pipes may stay open, so a
// cancelled job does not wait on a grandchild holding the log pipe.
const WaitDelay = 2 * time.Second
