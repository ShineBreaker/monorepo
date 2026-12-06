// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package channeldb

import (
	"bytes"
	"context"
	"crypto/sha256"
	_ "embed"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

// 内核候选的事实枚举。静态索引看不到宏展开与别名定义的包
// （linux、linux-libre 全都不可见），按名字前缀过滤又把 linux-pam、
// linux-libre-documentation 这类非内核收进来。正确的候选只有求值频道
// 才拿得到：package 属性里带 base-initrd-modules 的是内核
// （superseded 的改名别名与 *-documentation 文档包排除）。这个判据
// 用 gnu 与 nonguix 的实际包验证过：linux-libre、linux、linux-cachyos
// 都有该属性，linux-pam 与 linux-libre-documentation 没有或带排除项。
//
// 求值走与部署相同的 guix time-machine：候选属于固定修订的频道，
// 选中的名字在部署时保证存在。锁缺失时用运行中的 guix（近似值，
// 字段仍可自由输入）。结果按锁内容（或 guix 提交）缓存，
// 重复枚举是毫秒级读文件。

//go:embed kernelenum.scm
var kernelEnumScript []byte

// KernelEvaluation is what EnumerateKernels needs to run the enumeration:
// the guix binary and the repository's lock file, empty when the
// repository has none.
type KernelEvaluation struct {
	Guix string // guix 可执行文件路径，空时从 PATH 解析
	Lock string // channel.lock 的绝对路径，空表示无锁
}

// kernelCacheEntry 是缓存文件的内容：key 锁定输入，kernels 是结果。
type kernelCacheEntry struct {
	Key     string   `json:"key"`
	Kernels []string `json:"kernels"`
}

// EnumerateKernels evaluates the channels at the lock's revision and
// returns the variable names of the kernel packages, sorted and without
// duplicates. The result is cached under the index cache directory keyed
// by the lock bytes (or the running guix's commit when there is no lock),
// so repeated calls cost one file read. A failing evaluation is an error:
// the caller falls back to the static index, never to a stale cache of a
// different revision.
func EnumerateKernels(ctx context.Context, ev KernelEvaluation, cacheDir string) ([]string, error) {
	if cacheDir == "" {
		dir, err := DefaultCacheDir()
		if err != nil {
			return nil, err
		}
		cacheDir = dir
	}
	guix := ev.Guix
	if guix == "" {
		resolved, err := exec.LookPath("guix")
		if err != nil {
			return nil, fmt.Errorf("找不到 guix: %w", err)
		}
		guix = resolved
	}

	argv := []string{guix}
	key := ""
	if ev.Lock != "" {
		lockBytes, err := os.ReadFile(ev.Lock)
		if err != nil {
			return nil, fmt.Errorf("读取频道锁: %w", err)
		}
		sum := sha256.Sum256(lockBytes)
		key = "lock-" + hex.EncodeToString(sum[:])
		argv = append(argv, "time-machine", "-C", ev.Lock, "--", "repl", "-q", "--")
	} else {
		// 无锁时用运行中的 guix：key 取它的提交，pull 后自然失效。
		commit, err := guixCommit(ctx, guix)
		if err != nil {
			return nil, err
		}
		key = "current-" + commit
		argv = append(argv, "repl", "-q", "--")
	}

	target := filepath.Join(cacheDir, "kernels-"+key+".json")
	if data, err := os.ReadFile(target); err == nil {
		var entry kernelCacheEntry
		if json.Unmarshal(data, &entry) == nil && entry.Key == key && len(entry.Kernels) > 0 {
			return append([]string(nil), entry.Kernels...), nil
		}
	}

	script, err := writeKernelScript(cacheDir)
	if err != nil {
		return nil, err
	}
	argv = append(argv, script)

	ctx, cancel := context.WithTimeout(ctx, 5*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(ctx, argv[0], argv[1:]...)
	cmd.Env = append(os.Environ(), "LC_ALL=C")
	var stdout, stderr bytes.Buffer
	cmd.Stdout, cmd.Stderr = &stdout, &stderr
	if err := cmd.Run(); err != nil {
		return nil, fmt.Errorf("枚举内核包失败: %w: %s", err, strings.TrimSpace(stderr.String()))
	}
	kernels := parseKernelLines(stdout.Bytes())
	if len(kernels) == 0 {
		return nil, fmt.Errorf("枚举内核包没有结果: %s", strings.TrimSpace(stderr.String()))
	}

	entry := kernelCacheEntry{Key: key, Kernels: kernels}
	data, err := json.Marshal(entry)
	if err != nil {
		return nil, err
	}
	tmp := target + ".tmp"
	if err := os.WriteFile(tmp, data, 0o644); err != nil {
		return nil, fmt.Errorf("写内核缓存: %w", err)
	}
	if err := os.Rename(tmp, target); err != nil {
		return nil, fmt.Errorf("落盘内核缓存: %w", err)
	}
	return kernels, nil
}

// writeKernelScript 把内嵌的枚举脚本落到缓存目录，内容不变时复用。
func writeKernelScript(cacheDir string) (string, error) {
	if err := os.MkdirAll(cacheDir, 0o755); err != nil {
		return "", fmt.Errorf("创建索引缓存目录: %w", err)
	}
	target := filepath.Join(cacheDir, "kernel-enum.scm")
	if existing, err := os.ReadFile(target); err == nil && bytes.Equal(existing, kernelEnumScript) {
		return target, nil
	}
	tmp := target + ".tmp"
	if err := os.WriteFile(tmp, kernelEnumScript, 0o644); err != nil {
		return "", fmt.Errorf("写内核枚举脚本: %w", err)
	}
	if err := os.Rename(tmp, target); err != nil {
		return "", fmt.Errorf("落盘内核枚举脚本: %w", err)
	}
	return target, nil
}

// parseKernelLines 读取脚本的输出：每行是变量名，空行跳过。
func parseKernelLines(data []byte) []string {
	seen := map[string]bool{}
	var out []string
	for _, line := range strings.Split(string(data), "\n") {
		line = strings.TrimSpace(line)
		if line == "" || seen[line] {
			continue
		}
		seen[line] = true
		out = append(out, line)
	}
	sort.Strings(out)
	return out
}

// guixCommit 是运行中的 guix 的提交，取 describe 的第一行频道提交。
func guixCommit(ctx context.Context, guix string) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, guix, "describe", "-f", "channels")
	cmd.Env = append(os.Environ(), "LC_ALL=C")
	out, err := cmd.Output()
	if err != nil {
		return "", fmt.Errorf("guix describe 失败: %w", err)
	}
	// (list (channel (name guix) … (commit "abc…") …) …)
	text := string(out)
	idx := strings.Index(text, "(commit ")
	if idx < 0 {
		return "", fmt.Errorf("guix describe 输出没有 commit 字段")
	}
	rest := text[idx+len("(commit "):]
	end := strings.IndexByte(rest, ')')
	if end <= 0 {
		return "", fmt.Errorf("guix describe 的 commit 字段不完整")
	}
	return strings.Trim(strings.TrimSpace(rest[:end]), `"`), nil
}
