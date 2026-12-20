// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

package app

import (
	"bytes"
	"strings"
	"testing"
	"time"
)

// TestJobWriteThrottlesEvents 钉住 JobLines 的频率上限与到点补发：间隔
// 内的输出块并入一次事件，只排定一个补发，到点补发后重新计时，到点
// 后的下一块当场发，行一行不丢。窗口只在出帧时回收页面样式，密集
// 输出每块都发事件会把样式表填满（4M 上限后 panic）。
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
	var flushes []func() // 排定的到点补发，按排定顺序
	var delay time.Duration
	j.term.now = func() time.Time { return now }
	j.term.after = func(d time.Duration, fn func()) { delay, flushes = d, append(flushes, fn) }
	write := func(chunk string) {
		t.Helper()
		if _, err := j.Write([]byte(chunk)); err != nil {
			t.Fatal(err)
		}
	}
	const blocks = 300 // 作业只留最近 400 行，块数留在这以内才能逐行核对
	for i := 0; i < blocks; i++ {
		write("progress\n")
	}
	if emitted != 1 || len(flushes) != 1 || delay != jobEventInterval {
		t.Fatalf("间隔内 %d 块输出：%d 条 JobLines，%d 个补发，首个延迟 %v", blocks, emitted, len(flushes), delay)
	}
	now = start.Add(jobEventInterval - time.Millisecond)
	write("early\n")
	if emitted != 1 || len(flushes) != 1 {
		t.Fatalf("间隔未到：又发了事件或重复排定补发：%d 条，%d 个", emitted, len(flushes))
	}
	// 到点补发先于下一块输出：面板这时才看到压下的 early。
	now = start.Add(jobEventInterval)
	flushes[0]()
	if emitted != 2 {
		t.Fatalf("到点补发没有发事件：%d 条", emitted)
	}
	// 补发后重新计时：紧随其后的输出再次压下。
	now = start.Add(jobEventInterval + time.Millisecond)
	write("after flush\n")
	if emitted != 2 || len(flushes) != 2 || delay != jobEventInterval-time.Millisecond {
		t.Fatalf("补发后的输出：%d 条 JobLines，%d 个补发，延迟 %v", emitted, len(flushes), delay)
	}
	now = start.Add(2 * jobEventInterval)
	write("on time\n")
	if emitted != 3 {
		t.Fatalf("到点后的输出没有当场发事件：%d 条", emitted)
	}
	lines := j.job.Lines
	if len(lines) != blocks+3 || lines[len(lines)-1] != "on time" {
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

// TestJobWriteFlushesAfterQuietOutput 钉住真实定时器路径：一块输出后作业
// 静默，压下的那块在一个间隔后补发，面板不必等到作业结束才看到它。
func TestJobWriteFlushesAfterQuietOutput(t *testing.T) {
	a := New()
	got := make(chan struct{}, 4)
	a.Notify = func(e Event) {
		if e.Kind == JobLines {
			got <- struct{}{}
		}
	}
	j := a.beginJob("t", false)
	<-got // beginJob 自己的那条
	for _, chunk := range []string{"first\n", "quiet\n"} {
		if _, err := j.Write([]byte(chunk)); err != nil {
			t.Fatal(err)
		}
	}
	<-got // first 当场发
	select {
	case <-got:
	case <-time.After(5 * time.Second):
		t.Fatal("输出后静默的作业没有补发 JobLines")
	}
}
