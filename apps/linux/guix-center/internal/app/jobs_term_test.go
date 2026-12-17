// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

package app

import (
	"bytes"
	"strings"
	"testing"
	"time"
)

// TestJobWriteThrottlesEvents 钉住 JobLines 的频率上限：间隔内的输出块
// 并入一次事件，到点后的下一块再发，行一行不丢。窗口只在出帧时回收
// 页面样式，密集输出每块都发事件会把样式表填满（4M 上限后 panic）。
func TestJobWriteThrottlesEvents(t *testing.T) {
	a := New()
	emitted := 0
	a.Notify = func(e Event) {
		if e.Kind == JobLines {
			emitted++
		}
	}
	j := a.beginJob("t", false)
	emitted = 0 // beginJob 自己的那条不算
	start := time.Unix(0, 0)
	now := start
	j.term.now = func() time.Time { return now }
	const blocks = 300 // 作业只留最近 400 行，块数留在这以内才能逐行核对
	for i := 0; i < blocks; i++ {
		if _, err := j.Write([]byte("progress\n")); err != nil {
			t.Fatal(err)
		}
	}
	if got := emitted; got != 1 {
		t.Fatalf("间隔内 %d 块输出发了 %d 条 JobLines，want 1", blocks, got)
	}
	now = start.Add(jobEventInterval - 1)
	if _, err := j.Write([]byte("early\n")); err != nil {
		t.Fatal(err)
	}
	if got := emitted; got != 1 {
		t.Fatalf("间隔未到又发了事件: %d", got)
	}
	now = start.Add(jobEventInterval)
	if _, err := j.Write([]byte("due\n")); err != nil {
		t.Fatal(err)
	}
	if got := emitted; got != 2 {
		t.Fatalf("到点后的输出没有发事件: %d", got)
	}
	lines := j.job.Lines
	if len(lines) != blocks+2 || lines[len(lines)-1] != "due" {
		t.Fatalf("限频不得丢行: %d 行，末行 %q", len(lines), lines[len(lines)-1])
	}
}

// writeJob 喂字节给作业输出模型，返回作业 Lines 的副本与命令行镜像输出。
func writeJob(t *testing.T, chunks ...string) ([]string, string) {
	t.Helper()
	a := New()
	var mirror bytes.Buffer
	a.Output = &mirror
	j := a.beginJob("t", false)
	for _, chunk := range chunks {
		if _, err := j.Write([]byte(chunk)); err != nil {
			t.Fatal(err)
		}
	}
	return append([]string(nil), j.job.Lines...), mirror.String()
}

func TestJobWriteAnsiErasure(t *testing.T) {
	lines, _ := writeJob(t, "updating\x1b[K\n")
	if len(lines) != 1 || lines[0] != "updating" {
		t.Fatalf("CSI K 残渣: %q", lines)
	}
	for _, l := range lines {
		if strings.ContainsRune(l, 0x1b) || strings.Contains(l, "[K") {
			t.Errorf("转义序列泄漏: %q", l)
		}
	}
}

func TestJobWriteCarriageOverwrite(t *testing.T) {
	// 终端上这是一行被覆盖三次：面板里也应该只有一行，内容是最后一次。
	lines, _ := writeJob(t, "\r10%", "\r52%", "\r99%")
	if len(lines) != 1 {
		t.Fatalf("覆盖进度不该产生多行: %q", lines)
	}
	if lines[0] != "99%" {
		t.Errorf("末行 = %q, want 99%%", lines[0])
	}
	lines, _ = writeJob(t, "\r10%", "\r52%", "\r99%\n")
	if len(lines) != 1 || lines[0] != "99%" {
		t.Errorf("提交后的覆盖进度: %q", lines)
	}
}

func TestJobWritePartialLineContinues(t *testing.T) {
	lines, _ := writeJob(t, "hel", "lo wo", "rld\n")
	if len(lines) != 1 || lines[0] != "hello world" {
		t.Fatalf("半行被切碎: %q", lines)
	}
}

func TestJobWriteCommittedLinesStay(t *testing.T) {
	lines, mirror := writeJob(t, "first\nsecond\n")
	if len(lines) != 2 || lines[0] != "first" || lines[1] != "second" {
		t.Fatalf("lines: %q", lines)
	}
	if !strings.Contains(mirror, "first\nsecond\n") {
		t.Errorf("mirror: %q", mirror)
	}
}

func TestJobWriteLiveMirrorUsesCarriageReturn(t *testing.T) {
	_, mirror := writeJob(t, "\r10%", "\r42%")
	// 未完成行在命令行镜像里用 \r 原位刷新，终端进度条由同样的字节驱动。
	if !strings.Contains(mirror, "\r") {
		t.Errorf("live mirror 缺少覆盖字节: %q", mirror)
	}
	if strings.Contains(mirror, "10%\n") {
		t.Errorf("未完成行不该换行落地: %q", mirror)
	}
}

func TestJobWriteOverwriteThenCommit(t *testing.T) {
	// guix 的序列：擦除行、覆盖、再换行提交。
	lines, _ := writeJob(t, "checking...\n", "\r\x1b[Kdone\n")
	want := []string{"checking...", "done"}
	if len(lines) != 2 || lines[0] != want[0] || lines[1] != want[1] {
		t.Fatalf("lines = %q, want %q", lines, want)
	}
	for _, l := range lines {
		if strings.ContainsRune(l, 0x1b) {
			t.Errorf("ESC 泄漏: %q", l)
		}
	}
}
