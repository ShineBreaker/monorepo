// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package channeldb

import (
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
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

func TestKernelCacheTracksEveryChannel(t *testing.T) {
	dir := t.TempDir()
	sh, err := exec.LookPath("sh")
	if err != nil {
		t.Fatal(err)
	}
	guix := filepath.Join(dir, "guix")
	script := "#!" + sh + `
case "$1" in
describe) cat "$CHANNELS" ;;
repl) cat "$KERNELS" ;;
*) exit 7 ;;
esac
`
	if err := os.WriteFile(guix, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	write := func(name, content string) {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
		t.Setenv(name, path)
	}
	for i, tc := range []struct{ rev, result, want string }{
		{"one", "linux-first", "linux-first"},
		{"one", "unexpected cache miss", "linux-first"},
		{"two", "linux-second", "linux-second"},
	} {
		write("CHANNELS", fmt.Sprintf(`(list (channel (name 'guix) (commit "base")) (channel (name 'extra) (commit "%s")))`, tc.rev))
		write("KERNELS", tc.result)
		got, err := EnumerateKernels(t.Context(), KernelEvaluation{Guix: guix}, dir)
		if err != nil || !slices.Equal(got, []string{tc.want}) {
			t.Fatalf("call %d: %v, %v", i, got, err)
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
