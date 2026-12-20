// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package cli

import (
	"fmt"
	"io"
	"os"
	"strings"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"github.com/shinebreaker/guix-center/internal/buildtree"
)

// treeTerminal 把作业输出与构建树快照合成一个终端界面：构建期间在
// 底部动态重绘构建树，普通日志行打印在树的上方；作业结束后保留最
// 后一帧。非 TTY 或 --tree=never 时退化为直通写入，行为与原命令行
// 完全一致（逐事件日志仍由作业行给出）。
type treeTerminal struct {
	out       io.Writer
	mu        sync.Mutex
	live      bool // 允许实时树：always 或 auto+TTY
	color     bool
	active    bool // 当前有正在显示的树块
	jobID     string
	snap      *buildtree.Snapshot
	overrides map[string]bool
	pending   string
	lastLines int
	closed    bool
}

// newTreeTerminal builds the terminal adapter for mode auto|always|never.
func newTreeTerminal(out io.Writer, mode string) *treeTerminal {
	t := &treeTerminal{out: out, color: os.Getenv("NO_COLOR") == ""}
	switch mode {
	case "never":
		t.live = false
	case "always":
		t.live = true
	default:
		t.live = isTerminalWriter(out)
	}
	return t
}

func isTerminalWriter(w io.Writer) bool {
	f, ok := w.(*os.File)
	if !ok {
		return false
	}
	fi, err := f.Stat()
	return err == nil && fi.Mode()&os.ModeCharDevice != 0
}

func (t *treeTerminal) OnTree(id string, snap *buildtree.Snapshot) {
	if t == nil {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.live || snap == nil {
		return
	}
	if t.active && t.jobID != "" && t.jobID != id {
		t.finishLocked()
	}
	if !t.active {
		// 新树块开始：隐藏光标，后续每帧重绘。
		t.closed = false
		fmt.Fprint(t.out, "\x1b[?25l")
	}
	t.active = true
	t.jobID = id
	t.snap = snap
	t.drawLocked()
}

func (t *treeTerminal) OnDone(id string) {
	if t == nil {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.active || (t.jobID != "" && id != "" && t.jobID != id) {
		return
	}
	if t.pending != "" {
		t.pending = ""
	}
	t.drawLocked()
	t.finishLocked()
}

func (t *treeTerminal) finishLocked() {
	if t.closed {
		return
	}
	fmt.Fprint(t.out, "\x1b[?25h")
	t.closed = true
	t.active = false
	t.lastLines = 0
}

// Close restores the terminal cursor if a tree is still on screen (for
// example after a signal ended the process before JobDone).
func (t *treeTerminal) Close() {
	if t == nil {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.active {
		t.finishLocked()
	}
}

func (t *treeTerminal) clearLocked() {
	if t.lastLines > 0 {
		fmt.Fprintf(t.out, "\x1b[%dA\r\x1b[J", t.lastLines)
		t.lastLines = 0
	}
}

func (t *treeTerminal) drawLocked() {
	if t.snap == nil {
		return
	}
	width, height := terminalSize(t.out)
	lines := renderTerminalTree(t.snap, t.overrides, t.color, width, height)
	if t.lastLines > 0 {
		fmt.Fprintf(t.out, "\x1b[%dA\r\x1b[J", t.lastLines)
	}
	for _, line := range lines {
		fmt.Fprintln(t.out, line)
	}
	t.lastLines = len(lines)
}

// Write 实现 io.Writer：活动树块存在时把完整行打印到树上方，不完整
// 的行（进度条的 \r 片段）暂存到换行再落盘；树始终保持在最下方。
func (t *treeTerminal) Write(p []byte) (int, error) {
	if t == nil {
		return 0, nil
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.active {
		return t.out.Write(p)
	}
	t.pending += string(p)
	for {
		i := strings.IndexByte(t.pending, '\n')
		if i < 0 {
			break
		}
		line := t.pending[:i]
		t.pending = t.pending[i+1:]
		// 终端进度片段用 \r 覆盖同一行：保留最后一段并去掉擦除序列。
		if j := strings.LastIndexByte(line, '\r'); j >= 0 {
			line = line[j+1:]
		}
		line = strings.ReplaceAll(line, "\x1b[K", "")
		t.clearLocked()
		fmt.Fprintln(t.out, line)
	}
	t.drawLocked()
	return len(p), nil
}

// renderTerminalTree returns the full block the live view prints: a
// header line, the visible tree window and optional elision markers. All
// lines fit width so cursor-up redraws stay line-accurate.
func renderTerminalTree(snap *buildtree.Snapshot, overrides map[string]bool, color bool, width, height int) []string {
	if width < 24 {
		width = 24
	}
	if height < 4 {
		height = 4
	}
	summary := snap.Summary
	head := fmt.Sprintf("构建树 · 构建 %d · 下载 %d · 完成 %d · 等待 %d",
		summary.Building, summary.Downloading, summary.Done, summary.Pending)
	if summary.Failed > 0 {
		head += fmt.Sprintf(" · 失败 %d", summary.Failed)
	}
	if snap.Elapsed > 0 || snap.Done {
		head += " · " + formatDuration(snap.Elapsed)
	}
	if snap.Done {
		if snap.Err != "" {
			head += " · 已失败"
		} else {
			head += " · 完成"
		}
	}
	lines := []string{paint(head, ansiBold, color)}

	rows := buildtree.Rows(snap, overrides)
	if len(rows) == 0 {
		msg := "没有待构建的派生包"
		if !snap.Done {
			msg = "正在求值派生…"
		}
		lines = append(lines, paint(msg, ansiDim, color))
		return fitLines(lines, width, height)
	}
	maxRows := height - 1
	if len(rows) > maxRows {
		visible := maxRows
		start := 0
		ellipsis := 0
		if maxRows >= 3 {
			visible = maxRows - 2
			active := buildtree.ActiveRow(rows)
			start = active - visible/2
			if start < 0 {
				start = 0
			}
			if start+visible > len(rows) {
				start = len(rows) - visible
			}
			if start > 0 {
				ellipsis++
			}
			if start+visible < len(rows) {
				ellipsis++
			}
		}
		_ = ellipsis
		end := start + visible
		if end > len(rows) {
			end = len(rows)
		}
		if start > 0 {
			lines = append(lines, paint(fmt.Sprintf("  … 上方 %d 项", start), ansiDim, color))
		}
		for _, r := range rows[start:end] {
			lines = append(lines, renderTreeRow(r, color, width))
		}
		if end < len(rows) {
			lines = append(lines, paint(fmt.Sprintf("  … 下方 %d 项", len(rows)-end), ansiDim, color))
		}
	} else {
		for _, r := range rows {
			lines = append(lines, renderTreeRow(r, color, width))
		}
	}
	return fitLines(lines, width, height)
}

func fitLines(lines []string, width, height int) []string {
	if len(lines) > height {
		lines = lines[:height]
	}
	for i, l := range lines {
		lines[i] = truncateANSI(l, width)
	}
	return lines
}

func renderTreeRow(r buildtree.Row, color bool, width int) string {
	indent := strings.Repeat("  ", r.Depth)
	chev := "  "
	if r.HasChildren {
		if r.Expanded {
			chev = "▾ "
		} else {
			chev = "▸ "
		}
	}
	glyph, code := statusGlyph(r.Node.Status)
	suffix := statusDetail(r.Node)
	plainPrefix := indent + chev + glyph + " "
	name := r.Node.Name
	if r.HasChildren && !r.Expanded {
		name += fmt.Sprintf(" (%d 项)", r.ChildCount)
	}
	avail := width - displayWidth(plainPrefix) - 1 - displayWidth(suffix)
	if avail < 4 {
		avail = 4
	}
	name = truncateWidth(name, avail)
	line := paint(indent+chev, ansiDim, color) + paint(glyph, code, color) + " " + name
	if suffix != "" {
		line += " " + paint(suffix, code, color)
	}
	return line
}

func statusGlyph(s buildtree.Status) (glyph, code string) {
	switch s {
	case buildtree.Building:
		return "◐", ansiCyan
	case buildtree.Downloading:
		return "↓", ansiCyan
	case buildtree.Done:
		return "✓", ansiGreen
	case buildtree.Failed:
		return "✗", ansiRed
	default:
		return "○", ansiDim
	}
}

func statusDetail(n buildtree.NodeView) string {
	switch n.Status {
	case buildtree.Building:
		s := "构建中"
		if n.Percent >= 0 {
			s += fmt.Sprintf(" %d%%", n.Percent)
		}
		if n.Phase != "" {
			s += " · " + n.Phase
		}
		return s
	case buildtree.Downloading:
		if n.Size > 0 {
			pct := int(n.Progress*100 + 0.5)
			return fmt.Sprintf("下载 %s/%s %d%%", formatBytes(n.Transferred), formatBytes(n.Size), pct)
		}
		return "下载中"
	case buildtree.Done:
		return "完成"
	case buildtree.Failed:
		return "失败"
	default:
		return "等待"
	}
}

const (
	ansiReset = "\x1b[0m"
	ansiBold  = "\x1b[1m"
	ansiDim   = "\x1b[2m"
	ansiRed   = "\x1b[31m"
	ansiGreen = "\x1b[32m"
	ansiCyan  = "\x1b[36m"
	ansiBlue  = "\x1b[34m"
)

func paint(s, code string, color bool) string {
	if !color || code == "" || s == "" {
		return s
	}
	return code + s + ansiReset
}

func formatDuration(d time.Duration) string {
	if d < 0 {
		d = 0
	}
	total := int(d.Seconds())
	if total < 60 {
		return fmt.Sprintf("%ds", total)
	}
	return fmt.Sprintf("%d:%02d", total/60, total%60)
}

func formatBytes(n int64) string {
	if n < 1024 {
		return fmt.Sprintf("%d B", n)
	}
	const unit = 1024.0
	val := float64(n)
	for _, suffix := range []string{"KB", "MB", "GB", "TB"} {
		val /= unit
		if val < unit {
			return fmt.Sprintf("%.1f %s", val, suffix)
		}
	}
	return fmt.Sprintf("%.1f PB", val/unit)
}

// displayWidth is a pragmatic cell width: East Asian wide runes count
// two, combining marks count zero, everything else one.
func displayWidth(s string) int {
	w := 0
	for _, r := range s {
		w += runeWidth(r)
	}
	return w
}

func runeWidth(r rune) int {
	if r == 0 {
		return 0
	}
	switch {
	case r < 0x20 || r == 0x7f:
		return 0
	case r >= 0x0300 && r <= 0x036F:
		return 0
	case r >= 0x1100 && (r <= 0x115F || r == 0x2329 || r == 0x232A ||
		(r >= 0x2E80 && r <= 0xA4CF && r != 0x303F) ||
		(r >= 0xAC00 && r <= 0xD7A3) || (r >= 0xF900 && r <= 0xFAFF) ||
		(r >= 0xFE30 && r <= 0xFE6F) || (r >= 0xFF00 && r <= 0xFF60) ||
		(r >= 0xFFE0 && r <= 0xFFE6) || (r >= 0x1F300 && r <= 0x1FAFF)):
		return 2
	}
	return 1
}

func truncateWidth(s string, max int) string {
	if max <= 0 {
		return ""
	}
	if displayWidth(s) <= max {
		return s
	}
	if max == 1 {
		return "…"
	}
	var b strings.Builder
	w := 0
	for _, r := range s {
		rw := runeWidth(r)
		if w+rw > max-1 {
			break
		}
		b.WriteRune(r)
		w += rw
	}
	b.WriteString("…")
	return b.String()
}

// truncateANSI cuts a rendered line to width while keeping escape
// sequences intact and appending a reset when it dropped anything.
func truncateANSI(s string, width int) string {
	if displayWidthVisible(s) <= width {
		return s
	}
	var b strings.Builder
	w := 0
	state := 0
	for _, r := range s {
		if esc, next := ansiRune(r, state); esc {
			state = next
			b.WriteRune(r)
			continue
		}
		rw := runeWidth(r)
		if w+rw > width-1 {
			break
		}
		b.WriteRune(r)
		w += rw
	}
	b.WriteString("…")
	b.WriteString(ansiReset)
	return b.String()
}

// ansiRune advances the tiny ANSI CSI state machine: 0 normal, 1 after
// ESC, 2 inside a CSI sequence until its final byte. It reports whether
// r belongs to an escape sequence.
func ansiRune(r rune, state int) (bool, int) {
	switch state {
	case 0:
		if r == '\x1b' {
			return true, 1
		}
		return false, 0
	case 1:
		if r == '[' {
			return true, 2
		}
		return true, 0
	default:
		if r >= 0x40 && r <= 0x7e {
			return true, 0
		}
		return true, 2
	}
}

func displayWidthVisible(s string) int {
	w := 0
	state := 0
	for _, r := range s {
		if esc, next := ansiRune(r, state); esc {
			state = next
			continue
		}
		w += runeWidth(r)
	}
	return w
}

// terminalSize reads the window size of an *os.File; a non-file writer
// or a failed ioctl yields the conventional 80x24.
func terminalSize(w io.Writer) (width, height int) {
	width, height = 80, 24
	f, ok := w.(*os.File)
	if !ok {
		return
	}
	type winsize struct {
		Row, Col, Xpixel, Ypixel uint16
	}
	var ws winsize
	_, _, errno := syscall.Syscall(syscall.SYS_IOCTL, f.Fd(), uintptr(syscall.TIOCGWINSZ), uintptr(unsafe.Pointer(&ws)))
	if errno == 0 && ws.Col > 0 && ws.Row > 0 {
		return int(ws.Col), int(ws.Row)
	}
	return
}
