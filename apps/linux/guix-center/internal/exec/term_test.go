// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package exec

import (
	"strings"
	"testing"
)

// cleanOf runs a script through one streamWriter and returns the emitted
// lines. sh -c writes them as a process would.
func linesOf(t *testing.T, script string) []Line {
	t.Helper()
	r := runner(t)
	h, err := r.Start(t.Context(), sh(script))
	if err != nil {
		t.Fatal(err)
	}
	lines, _ := collect(h)
	return lines
}

func textOf(lines []Line) string {
	var out []string
	for _, l := range lines {
		out = append(out, l.Text)
	}
	return strings.Join(out, "\n")
}

func TestTermCROverwritesLine(t *testing.T) {
	lines := linesOf(t, `printf 'abc\rxy\n'`)
	if got := textOf(lines); got != "xyc" {
		t.Fatalf(`printf 'abc\rxy\n' 应得 xyc，得 %q`, got)
	}
}

func TestTermCSIKErasesTail(t *testing.T) {
	// guix 的进度更新：同一行先写满，再 \r 重写并 \033[K 擦尾巴。
	// 用 \033 而不是 \x1b：POSIX printf 只有八进制转义，/bin/sh 是 dash 时 \x1b 原样打出。
	lines := linesOf(t, `printf 'updating channel xx\rupdating\033[K\n'`)
	if got := textOf(lines); got != "updating" {
		t.Fatalf("CSI K 应擦掉行尾，得 %q", got)
	}
}

func TestTermNoEscapeFragments(t *testing.T) {
	// 截图里的症状：\x1b[K 碎成 [K 显示出来。任何行都不该再含 ESC 或 [K。
	lines := linesOf(t, `printf 'a\033[Kb\033[2Kc\033[0Jd\nplain\n'`)
	for _, l := range lines {
		if strings.Contains(l.Text, "\x1b") || strings.Contains(l.Text, "[K") {
			t.Fatalf("行里还有转义残片: %q", l.Text)
		}
	}
}

func TestTermBackspace(t *testing.T) {
	lines := linesOf(t, `printf 'ab\bcd\n'`)
	if got := textOf(lines); got != "acd" {
		t.Fatalf(`printf 'ab\bcd\n' 应得 acd，得 %q`, got)
	}
}

func TestTermSplitEscape(t *testing.T) {
	// ESC [ 与 K 分两次 write 到达：序列补全后整体生效，不留残片。
	var c TermCleaner
	c.Write([]byte("abc\x1b"))
	c.Write([]byte("[K"))
	if got := c.Finish(); got != "abc" {
		t.Fatalf("跨 write 的 CSI 应完整生效，得 %q", got)
	}
}

func TestTermSplitEscapeAcrossNewlineIsDropped(t *testing.T) {
	// 进程死在转义序列中间：半截序列随行结束丢弃，不进显示。
	var c TermCleaner
	c.Write([]byte("abc\x1b["))
	if got := c.Finish(); got != "abc" {
		t.Fatalf("半截转义应丢弃，得 %q", got)
	}
}

func TestTermUTF8Survives(t *testing.T) {
	lines := linesOf(t, `printf '更新频道 guix\n'`)
	if got := textOf(lines); got != "更新频道 guix" {
		t.Fatalf("UTF-8 应原样通过，得 %q", got)
	}
}

func TestTermCRLFIsOneEnding(t *testing.T) {
	lines := linesOf(t, `printf 'one\r\ntwo\n'`)
	if len(lines) != 2 || lines[0].Text != "one" || lines[1].Text != "two" {
		t.Fatalf("CRLF 应按一个行尾处理，得 %q", textOf(lines))
	}
}

func TestTermTrailingPadTrimmed(t *testing.T) {
	lines := linesOf(t, `printf 'abc\rxyz   \n'`)
	if got := textOf(lines); got != "xyz" {
		t.Fatalf("覆写留下的尾部空格应裁掉，得 %q", got)
	}
}

func TestTermRealisticGuixProgress(t *testing.T) {
	// guix pull 的典型输出形状：行首 \r、行内 \x1b[K 覆写，最后一条留下。
	lines := linesOf(t, `printf '\033[KUpdating channel %s from Git repository...\r\033[Kdone\n' guix`)
	for _, l := range lines {
		if strings.Contains(l.Text, "\x1b") {
			t.Fatalf("还有 ESC: %q", l.Text)
		}
	}
	if got := textOf(lines); got != "done" {
		t.Fatalf("覆写后只剩最后一版，得 %q", got)
	}
}
