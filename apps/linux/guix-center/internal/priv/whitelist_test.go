// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package priv

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// store makes a temporary stand-in for /gnu/store with a guix binary and
// a lock file, and points the whitelist at it.
func store(t *testing.T) (string, string) {
	t.Helper()
	dir := t.TempDir()
	old := StoreRoot
	StoreRoot = dir + "/"
	t.Cleanup(func() { StoreRoot = old })
	guix := filepath.Join(dir, "guix")
	if err := os.WriteFile(guix, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	lock := filepath.Join(dir, "channel.lock")
	if err := os.WriteFile(lock, []byte("()"), 0o644); err != nil {
		t.Fatal(err)
	}
	return guix, lock
}

func TestWhitelist(t *testing.T) {
	guix, lock := store(t)
	cases := []struct {
		name string
		argv []string
		ok   bool
	}{
		{"empty", nil, false},
		{"reconfigure with lock", []string{guix, "time-machine", "-C", lock, "--", "system", "reconfigure", lock, "--no-kexec", "--fallback"}, true},
		{"reconfigure bare", []string{guix, "system", "reconfigure", lock}, true},
		{"build dry-run", []string{guix, "system", "build", lock, "--dry-run", "-d"}, true},
		{"init", []string{guix, "system", "init", lock, "/tmp"}, true},
		{"roll back", []string{guix, "system", "roll-back"}, true},
		{"switch to generation", []string{guix, "system", "switch-generation", "3"}, true},
		{"switch without a number", []string{guix, "system", "switch-generation"}, false},
		{"switch without a target", []string{guix, "system", "switch-generation", "0"}, false},
		{"switch multiple targets", []string{guix, "system", "switch-generation", "1,3"}, false},
		{"number with rollback", []string{guix, "system", "roll-back", "3"}, false},
		{"home runs as user", []string{guix, "home", "switch-generation", "3"}, false},
		{"delete generations", []string{guix, "system", "delete-generations", "30d"}, true},
		{"gc", []string{guix, "gc", "-F", "20G", "-d", "14d"}, true},
		{"locate update", []string{guix, "locate", "--update"}, true},
		{"locate update stats", []string{guix, "locate", "--update", "--stats"}, true},
		{"locate update short", []string{guix, "locate", "-u"}, true},
		{"locate without update", []string{guix, "locate"}, false},
		{"locate search refused", []string{guix, "locate", "--update", "bash"}, false},
		{"locate database refused", []string{guix, "locate", "--update", "--database=/tmp/db.sqlite"}, false},
		{"locate clear refused", []string{guix, "locate", "--update", "--clear"}, false},
		{"expression refused", []string{guix, "system", "reconfigure", "-e", "(@ (gnu) …)"}, false},
		{"expression refused before file", []string{guix, "system", "build", "--expression=(", lock}, false},
		{"guix shell refused", []string{guix, "shell", "python"}, false},
		{"relative program", []string{"guix", "gc"}, false},
		{"relative file", []string{guix, "system", "reconfigure", "config.scm"}, false},
		{"two files", []string{guix, "system", "build", lock, lock}, false},
		{"herd status", []string{guix, "-s", "/var/run/shepherd/socket", "status"}, false},           // not herd
		{"nft list", []string{guix, "-j", "list", "set", "inet", "filter", "trusted_ifaces"}, false}, // program base is guix
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			err := Request{Argv: tc.argv}.Validate()
			if tc.ok && err != nil {
				t.Fatalf("want allowed, got %v", err)
			}
			if !tc.ok && err == nil {
				t.Fatalf("want refused")
			}
		})
	}
}

// guix is one self-contained file at the store root, named after the
// store hash, so the whitelist has to read it as guix and nothing else.
func TestWhitelistGuixCommand(t *testing.T) {
	dir := t.TempDir()
	old := StoreRoot
	StoreRoot = dir + "/"
	t.Cleanup(func() { StoreRoot = old })
	const hash = "qylpgx874vmzzaqwcprdaakdk8sczzd5"
	command := filepath.Join(dir, hash+"-guix-command")
	if err := os.WriteFile(command, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := (Request{Argv: []string{command, "gc", "--free-space"}}).Validate(); err != nil {
		t.Errorf("gc: want allowed, got %v", err)
	}
	if err := (Request{Argv: []string{command, "system", "roll-back"}}).Validate(); err != nil {
		t.Errorf("roll-back: want allowed, got %v", err)
	}
	refused := [][]string{
		{command, "shell", "python"},
		{command, "gc", "-e", "(begin)"},
	}
	for _, argv := range refused {
		if err := (Request{Argv: argv}).Validate(); err == nil {
			t.Errorf("%v: want refused", argv)
		}
	}
	// the same file name inside a store item is not a guix
	item := filepath.Join(dir, hash+"-guix", "bin", "guix-command")
	if err := os.MkdirAll(filepath.Dir(item), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(item, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := (Request{Argv: []string{item, "gc"}}).Validate(); err == nil {
		t.Error("guix-command inside a store item: want refused")
	}
	// and neither a store file that only ends like it
	near := filepath.Join(dir, hash+"-not-guix-command")
	if err := os.WriteFile(near, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := (Request{Argv: []string{near, "gc"}}).Validate(); err == nil {
		t.Error("not-guix-command: want refused")
	}
}

func TestWhitelistHerdAndNft(t *testing.T) {
	dir := t.TempDir()
	old := StoreRoot
	StoreRoot = dir + "/"
	t.Cleanup(func() { StoreRoot = old })
	for _, name := range []string{"herd", "nft"} {
		if err := os.WriteFile(filepath.Join(dir, name), []byte("#!/bin/sh\n"), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	herd := filepath.Join(dir, "herd")
	nft := filepath.Join(dir, "nft")
	allowed := [][]string{
		{herd, "-s", "/var/run/shepherd/socket", "status"},
		{herd, "-s", "/var/run/shepherd/socket", "restart", "mihomo-daemon"},
		{nft, "-j", "list", "set", "inet", "filter", "trusted_ifaces"},
		{nft, "list", "ruleset"},
	}
	refused := [][]string{
		{herd, "-s", "/var/run/shepherd/socket", "load", "root", "x.scm"},
		{herd, "-s", "/var/run/shepherd/socket", "start", "foo;rm -rf /"},
		{nft, "add", "element", "inet", "filter", "trusted_ifaces", "{", "wlan0", "}"},
		{nft, "flush", "ruleset"},
		{nft, "-f", "/etc/nftables.conf"},
	}
	for _, argv := range allowed {
		if err := (Request{Argv: argv}).Validate(); err != nil {
			t.Errorf("%v: want allowed, got %v", argv, err)
		}
	}
	for _, argv := range refused {
		if err := (Request{Argv: argv}).Validate(); err == nil {
			t.Errorf("%v: want refused", argv)
		}
	}
}

// loadPathRepo 造一个配置仓库：repo/modules、repo/src、仓库外目录、与仓库
// 同前缀的兄弟目录，以及仓库内指向仓库外的符号链接。
type loadPathRepo struct {
	root, modules, src, outside, sibling, escape, config string
}

func newLoadPathRepo(t *testing.T) loadPathRepo {
	t.Helper()
	base := t.TempDir()
	p := loadPathRepo{
		root:    filepath.Join(base, "repo"),
		outside: filepath.Join(base, "outside"),
		sibling: filepath.Join(base, "repo2"),
	}
	p.modules = filepath.Join(p.root, "modules")
	p.src = filepath.Join(p.root, "src")
	p.escape = filepath.Join(p.root, "escape")
	p.config = filepath.Join(p.root, "config.scm")
	for _, dir := range []string{p.modules, p.src, p.outside, p.sibling} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(p.config, []byte("(use-modules (gnu))\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(p.outside, p.escape); err != nil {
		t.Fatal(err)
	}
	return p
}

// TestWhitelistLoadPath 覆盖 -L/--load-path 的仓库根约束：只在 reconfigure、
// build、init 上放行，且目录必须解析符号链接后严格落在仓库根内。
func TestWhitelistLoadPath(t *testing.T) {
	guix, lock := store(t)
	p := newLoadPathRepo(t)
	rootEnv := []string{"GUIX_CONFIG_ROOT=" + p.root}
	missing := filepath.Join(p.root, "missing")
	cases := []struct {
		name  string
		dir   string
		env   []string
		argv  []string
		ok    bool
		wraps bool   // 拒绝时错误必须包装 errs.ErrNotWhitelisted
		want  string // 拒绝时错误必须包含的理由
	}{
		{"load path at the repository root", "", rootEnv, []string{guix, "system", "reconfigure", "-L", p.root, p.config}, true, false, ""},
		{"load path in modules", p.root, nil, []string{guix, "system", "reconfigure", p.config, "-L", p.modules}, true, false, ""},
		{"load path long form", "", rootEnv, []string{guix, "system", "build", "--load-path=" + p.src, p.config}, true, false, ""},
		{"load path long form separate", p.root, nil, []string{guix, "system", "build", "--load-path", p.modules, p.config}, true, false, ""},
		{"several load paths", "", rootEnv, []string{guix, "system", "build", "-L", p.root, "-L", p.modules, "--load-path=" + p.src, p.config, "--dry-run"}, true, false, ""},
		{"load path with time machine", p.root, nil, []string{guix, "time-machine", "-C", lock, "--", "system", "reconfigure", "-L", p.modules, p.config}, true, false, ""},
		{"load path with config root", "", rootEnv, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, true, false, ""},
		{"load path with working directory", p.root, nil, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, true, false, ""},
		{"config root and working directory", p.root, rootEnv, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, true, false, ""},
		{"system init with load path", "", rootEnv, []string{guix, "system", "init", "-L", p.modules, p.config, "/tmp"}, true, false, ""},

		{"no repository root", "", nil, []string{guix, "system", "reconfigure", "-L", p.root, p.config}, false, true, "-L 需要仓库根"},
		{"relative load path", "", rootEnv, []string{guix, "system", "reconfigure", "-L", "modules", p.config}, false, true, "-L 目录 必须是绝对路径"},
		{"load path outside the repository", "", rootEnv, []string{guix, "system", "reconfigure", "-L", p.outside, p.config}, false, true, "不在仓库根"},
		{"load path with the repository prefix", "", rootEnv, []string{guix, "system", "reconfigure", "-L", p.sibling, p.config}, false, true, "不在仓库根"},
		{"load path through a symlink out", "", rootEnv, []string{guix, "system", "reconfigure", "-L", p.escape, p.config}, false, true, "不在仓库根"},
		{"load path to a file", "", rootEnv, []string{guix, "system", "reconfigure", "-L", p.config, p.config}, false, true, "-L 目录 不存在或不是目录"},
		{"load path without an argument", "", rootEnv, []string{guix, "system", "reconfigure", p.config, "-L"}, false, true, "-L 缺少目录参数"},
		{"load path before a flag", "", rootEnv, []string{guix, "system", "build", "-L", "--dry-run", p.config}, false, true, "-L 缺少目录参数"},
		{"empty load path", "", rootEnv, []string{guix, "system", "build", "--load-path=", p.config}, false, true, "--load-path= 缺少目录"},
		{"load path with roll-back", "", nil, []string{guix, "system", "roll-back", "-L", p.root}, false, true, "不在特权白名单内"},
		{"load path with delete-generations", "", nil, []string{guix, "system", "delete-generations", "-L", p.root}, false, false, "不允许的参数: -L"},
		{"load path with switch-generation", "", nil, []string{guix, "system", "switch-generation", "3", "-L", p.root}, false, true, "不在特权白名单内"},
		{"load path with gc", "", nil, []string{guix, "gc", "-L", p.root}, false, false, "不允许的 gc 选项: -L"},
		{"load path with locate", "", nil, []string{guix, "locate", "--update", "-L", p.root}, false, false, "locate 只接受 --update 与 --stats: -L"},
		{"load path before time machine", "", nil, []string{guix, "-L", p.root, "time-machine", "-C", lock, "--", "system", "reconfigure", p.config}, false, true, "不在特权白名单内"},
		{"load path inside time machine", "", nil, []string{guix, "time-machine", "-C", lock, "-L", p.root, "--", "system", "reconfigure", p.config}, false, false, "time-machine 之后必须是 -- 命令"},
		{"load from a file", "", nil, []string{guix, "system", "reconfigure", "--load=" + p.config, p.config}, false, false, "不允许执行代码的选项: --load="},
		{"relative config root", "", []string{"GUIX_CONFIG_ROOT=repo"}, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, false, true, "GUIX_CONFIG_ROOT 必须是绝对路径"},
		{"empty config root", "", []string{"GUIX_CONFIG_ROOT="}, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, false, true, "GUIX_CONFIG_ROOT 为空"},
		{"missing config root", "", []string{"GUIX_CONFIG_ROOT=" + missing}, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, false, true, "仓库根 不存在或不是目录"},
		{"repeated config root", "", []string{"GUIX_CONFIG_ROOT=" + p.root, "GUIX_CONFIG_ROOT=" + p.root}, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, false, true, "GUIX_CONFIG_ROOT 重复"},
		{"missing working directory", missing, nil, []string{guix, "system", "reconfigure", "-L", p.modules, p.config}, false, false, "工作目录不存在"},
		{"config root wins over working directory", p.outside, rootEnv, []string{guix, "system", "reconfigure", "-L", p.outside, p.config}, false, true, "不在仓库根"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			err := Request{Argv: tc.argv, Dir: tc.dir, Env: tc.env}.Validate()
			if tc.ok {
				if err != nil {
					t.Fatalf("want allowed, got %v", err)
				}
				return
			}
			if err == nil {
				t.Fatal("want refused")
			}
			if tc.wraps && !errors.Is(err, errs.ErrNotWhitelisted) {
				t.Fatalf("want wrapped errs.ErrNotWhitelisted, got %v", err)
			}
			if !strings.Contains(err.Error(), tc.want) {
				t.Fatalf("want reason %q, got %v", tc.want, err)
			}
		})
	}
}
