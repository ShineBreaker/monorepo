// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package channeldb

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
	"time"
)

func TestParseKernelLines(t *testing.T) {
	got := parseKernelLines([]byte("linux\nlinux-libre\n\nlinux\nlinux-lts\n"))
	want := []string{"linux", "linux-libre", "linux-lts"}
	if len(got) != len(want) {
		t.Fatalf("got %v, want %v", got, want)
	}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("got %v, want %v", got, want)
		}
	}
}

// TestEnumerateKernelsReal 用机器上真实的 guix 与配置仓库的锁跑一遍
// 完整枚举：结果必须含 linux 与 linux-libre，且不含 linux-pam 与
// linux-libre-documentation。机器上没有 guix 或仓库时跳过。
func TestEnumerateKernelsReal(t *testing.T) {
	if _, err := exec.LookPath("guix"); err != nil {
		t.Skip("没有 guix")
	}
	lock := os.ExpandEnv("$HOME/Projects/dotfiles/guix/Guix-configs/source/channel.lock")
	if _, err := os.Stat(lock); err != nil {
		t.Skip("没有配置仓库的锁")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	kernels, err := EnumerateKernels(ctx, KernelEvaluation{Lock: lock}, filepath.Join(t.TempDir(), "cache"))
	if err != nil {
		t.Fatal(err)
	}
	has := func(name string) bool {
		for _, k := range kernels {
			if k == name {
				return true
			}
		}
		return false
	}
	if !has("linux") || !has("linux-libre") {
		t.Errorf("候选缺少 linux 或 linux-libre: %v", kernels)
	}
	if has("linux-pam") || has("linux-libre-documentation") {
		t.Errorf("候选混入非内核包: %v", kernels)
	}
	// 第二次调用命中同一缓存目录，结果一致且是缓存读取。
	cache := filepath.Join(t.TempDir(), "cache2")
	first, err := EnumerateKernels(ctx, KernelEvaluation{Lock: lock}, cache)
	if err != nil {
		t.Fatal(err)
	}
	second, err := EnumerateKernels(ctx, KernelEvaluation{Lock: lock}, cache)
	if err != nil {
		t.Fatal(err)
	}
	if len(first) != len(second) {
		t.Fatalf("缓存读取结果不一致: %d vs %d", len(first), len(second))
	}
}
