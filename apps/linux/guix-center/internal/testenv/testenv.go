// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package testenv builds the controlled machine end-to-end tests run
// against: a temporary HOME whose guix is a shell script, a fake store
// the privilege whitelist accepts, and fake sudo/pkexec/helper programs
// that complete the elevation chain without root, without polkit and
// without touching the real system. Everything a fake guix prints or
// fails on is driven by files under the fixture, so a test steers the
// machine by writing fixture files instead of recompiling anything.
//
// The fakes are coarse on purpose: they log every invocation, print
// canned answers and exit zero. Tests assert which commands ran and in
// which order, not the commands' real effects.
package testenv

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/priv"
)

// Env is one controlled machine.
type Env struct {
	Home   string // the fake HOME; guix lives under .config/guix/current/bin
	Bin    string // directory of fake programs, first on PATH
	Store  string // the fabricated /gnu/store the whitelist accepts
	Repo   string // the configuration repository
	Fake   string // steering directory of the fake guix
	Helper string // path of the fake privileged helper
	Sudo   string // path of the fake sudo

	invocations string // append-only log of every fake program call
}

// Log returns every fake program invocation so far, one per line, in
// order. The guix lines keep the time-machine wrapping verbatim; use
// LogLines for assertions.
func (e *Env) Log() string {
	data, err := os.ReadFile(e.invocations)
	if err != nil {
		return ""
	}
	return string(data)
}

// LogLines is Log split into lines, dropping empties.
func (e *Env) LogLines() []string {
	var out []string
	for line := range strings.Lines(e.Log()) {
		if line = strings.TrimRight(line, "\n"); line != "" {
			out = append(out, line)
		}
	}
	return out
}

// Ran reports whether some invocation contains the substring.
func (e *Env) Ran(sub string) bool {
	return strings.Contains(e.Log(), sub)
}

// New builds the controlled machine: fixture repository, fake HOME with
// a script guix, fake store, fake elevation chain. It rewrites HOME,
// PATH, XDG_CONFIG_HOME, XDG_CACHE_HOME and priv.StoreRoot, so tests
// using it must not be parallel.
func New(t testing.TB) *Env {
	t.Helper()
	root := t.TempDir()
	e := &Env{
		Home:        filepath.Join(root, "home"),
		Bin:         filepath.Join(root, "bin"),
		Store:       filepath.Join(root, "store"),
		Repo:        filepath.Join(root, "repo"),
		Fake:        filepath.Join(root, "home", ".testenv", "fake"),
		invocations: filepath.Join(root, "home", ".testenv", "invocations.log"),
	}
	for _, dir := range []string{e.Home, e.Bin, e.Store, e.Repo, e.Fake} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	e.writeFakes(t)
	WriteRepo(t, e.Repo)
	e.WriteLock(DefaultLock)
	t.Setenv("HOME", e.Home)
	t.Setenv("PATH", e.Bin+string(os.PathListSeparator)+os.Getenv("PATH"))
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(e.Home, ".config"))
	t.Setenv("XDG_CACHE_HOME", filepath.Join(e.Home, ".cache"))
	t.Setenv("GUIX_CENTER_HELPER", e.Helper)
	t.Setenv("GUIX_CENTER_SUDO", e.Sudo)
	// 白名单的程序根指向伪造 store；测试结束还原。根目录在测试进程
	// 内是进程级状态，并行测试会互相覆盖，所以用本包的测试不得并行。
	old := priv.StoreRoot
	priv.StoreRoot = e.Store + "/"
	t.Cleanup(func() { priv.StoreRoot = old })
	// 密码模式提权：polkit 在测试机上的行为不可预测（可能真的弹窗），
	// 设置文件钉死 password，链是 假sudo → 假helper → 假guix。
	e.writeHomeFile(filepath.Join(".config", "guix-center", "settings.json"), `{"elevation":"password"}`+"\n")
	// 假 HOME 里 git 读不到用户全局配置：仓库内的提交需要身份。
	// 作业里跑的 git 进程读 HOME，不读 GIT_CONFIG_*。
	e.writeHomeFile(".gitconfig", "[user]\n\tname = test\n\temail = test@test\n[commit]\n\tgpgsign = false\n")
	return e
}

// writeFakes lays down guix, sudo, helper and a pkexec that always
// reports itself unusable, so even a misconfigured test cannot reach
// the real polkit.
func (e *Env) writeFakes(t testing.TB) {
	t.Helper()
	script := func(name, body string) {
		path := filepath.Join(e.Bin, name)
		if err := os.WriteFile(path, []byte(body), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	script("sudo", fakeSudo)
	script("pkexec", "#!/bin/sh\necho 'pkexec: no authentication agent found' >&2\nexit 127\n")
	e.Helper = filepath.Join(e.Bin, "guix-center-helper")
	e.Sudo = filepath.Join(e.Bin, "sudo")
	if err := os.WriteFile(e.Helper, []byte(fakeHelper), 0o755); err != nil {
		t.Fatal(err)
	}
	// 白名单的 resolveProgram 彻底解析符号链接：guix 必须作为普通
	// 文件落在 store 根下（链接会被解析穿帮），HOME 里的路径再链它。
	storeGuix := filepath.Join(e.Store, "guix")
	if err := os.WriteFile(storeGuix, []byte(fakeGuix), 0o755); err != nil {
		t.Fatal(err)
	}
	// PATH 首位目录同样要有 guix：不带绝对路径的 LookPath 不能穿透
	// 到系统真正的 guix，那是最危险的失败模式。
	if err := os.Symlink(storeGuix, filepath.Join(e.Bin, "guix")); err != nil {
		t.Fatal(err)
	}
	homeBin := filepath.Join(e.Home, ".config", "guix", "current", "bin")
	if err := os.MkdirAll(homeBin, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(storeGuix, filepath.Join(homeBin, "guix")); err != nil {
		t.Fatal(err)
	}
}

const fakeGuix = `#!/bin/sh
# 假 guix：记录每次调用，按 GUIX_CENTER_TEST_FAKE_DIR 里的文件作答。time-machine
# 包装剥掉后只看真实子命令。fail-<子命令> 文件存在时以 1 退出。
log="$HOME/.testenv/invocations.log"
fake="$HOME/.testenv/fake"

echo "guix $*" >> "$log"

while [ $# -gt 0 ]; do
  case "$1" in
    time-machine) shift ;;
    -C) shift 2 ;;
    --channels=*) shift ;;
    --) shift; break ;;
    *) break ;;
  esac
done

if [ -f "$fake/fail-$1" ]; then
  echo "guix: $1: injected failure" >&2
  exit 1
fi

case "$1" in
  system|home)
    case "$2" in
      list-generations)
        cat "$fake/$1-generations" 2>/dev/null || echo "Generation 1 Jan 01 2026 00:00:01 (current)"
        ;;
      *) exit 0 ;;
    esac
    ;;
  repl)
    if [ -n "$GC_CHANNEL_NAME" ]; then
      echo "$GC_CHANNEL_NAME bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    else
      echo "guix floating"
    fi
    ;;
  describe)
    if [ -f "$fake/describe.out" ]; then
      cat "$fake/describe.out"
    elif [ -f "$HOME/.testenv/channel.lock" ]; then
      cat "$HOME/.testenv/channel.lock"
    else
      echo "(list)"
    fi
    ;;
  *) exit 0 ;;
esac
`

const fakeSudo = `#!/bin/sh
# 假 sudo：-v 验票直接通过；-n/-S/-k/-p "" 是客户端的固定旗标，剥掉；
# -- 之后才是真正要跑的东西。
log="$HOME/.testenv/invocations.log"
echo "sudo $*" >> "$log"
while [ $# -gt 0 ]; do
  case "$1" in
    -v) exit 0 ;;
    -n|-S|-k) shift ;;
    -p) shift 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done
exec "$@"
`

const fakeHelper = `#!/bin/sh
# 假助手：run 模式读请求文件里的 argv 直接执行（不校验；白名单的
# 客户端一侧有 priv 包自己的测试覆盖）；serve 模式逐行读 JSON，用
# 粗糙字符串提取拿 argv——字段顺序固定为 argv/dir/env，是客户端
# 编码器给出的，测试请求的参数里没有引号与括号嵌套。
log="$HOME/.testenv/invocations.log"
echo "helper $*" >> "$log"

extract_argv() {
  # {"argv":["a","b"],…} → eval 安全的词序列 "a" "b"
  line="$1"
  inner="${line#*\"argv\":[}"
  inner="${inner%%]*}"
  printf '%s' "$inner" | sed 's/","/" "/g'
}

case "$1" in
  run)
    [ -n "$2" ] || exit 2
    eval "set -- $(extract_argv "$(cat "$2")")"
    exec "$@"
    ;;
  serve)
    while IFS= read -r line; do
      case "$line" in
        *'"quit":true'*) exit 0 ;;
      esac
      eval "set -- $(extract_argv "$line")"
      out=$("$@" 2>&1)
      rc=$?
      printf '%s\n' "$out" | while IFS= read -r text; do
        [ -n "$text" ] || continue
        esc=$(printf '%s' "$text" | sed 's/\\/\\\\/g; s/"/\\"/g')
        printf '{"out":"%s"}\n' "$esc"
      done
      printf '{"exit":%s}\n' "$rc"
    done
    ;;
esac
exit 2
`

// DefaultLock is the channel lock the fixture starts with: one guix
// channel, pinned. Tests overwrite it or steer describe.out.
const DefaultLock = `(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git")
        (branch "master")
        (commit "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")))
`

// DefaultChannels is the floating channels.scm of the fixture.
const DefaultChannels = `(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git"))
       %default-channels)
`

// WriteRepo lays down the minimal pure-Scheme repository: an entry that
// loads two collections, channels.scm and a git history, so model
// loading, bundle expansion and every git operation have something real
// to bite on.
func WriteRepo(t testing.TB, root string) {
	t.Helper()
	write := func(rel, text string) {
		writeFile(t, filepath.Join(root, rel), text)
	}
	write("modules/packages/base.scm", `;;; 基础软件
(define-module (packages base))

(define %packages-base
  (specifications->packages
    (list "git"
          "curl")))
`)
	write("modules/services/base.scm", `;;; 基础服务
(define-module (services base))

(define %services-base
  (list (service openssh-service-type)))
`)
	write("config.scm", `;;; 入口
(use-modules (gnu))

(load "modules/packages/base.scm")
(load "modules/services/base.scm")

(define %system
  (operating-system
    (host-name "fixture")
    (timezone "Asia/Shanghai")
    (packages (append %packages-base %base-packages))
    (services (append %services-base %base-services))))
%system
`)
	write("channels.scm", DefaultChannels)
	git(t, root, "init", "-q", ".")
	git(t, root, "add", "-A")
	git(t, root, "-c", "commit.gpgsign=false", "commit", "-q", "-m", "初始")
}

func writeFile(t testing.TB, path, text string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func (e *Env) writeFile(rel, text string) {
	if err := os.WriteFile(filepath.Join(e.Repo, rel), []byte(text), 0o644); err != nil {
		panic(err)
	}
}

func (e *Env) writeHomeFile(rel, text string) {
	abs := filepath.Join(e.Home, rel)
	if err := os.MkdirAll(filepath.Dir(abs), 0o755); err != nil {
		panic(err)
	}
	if err := os.WriteFile(abs, []byte(text), 0o644); err != nil {
		panic(err)
	}
}

func git(t testing.TB, dir string, args ...string) {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(),
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t",
		"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t",
		// 夹具提交不受用户的常规提交信息 hook 约束：hook 的显式
		// 关闭开关，夹具的提交信息本来就不是给人看的。
		"GIT_HOOK_AGENT=0",
		"LC_ALL=C")
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %s: %v\n%s", strings.Join(args, " "), err, out)
	}
}

// WriteLock replaces the repository's channel.lock, as a refresh would,
// and the copy the fake guix's describe answers with.
func (e *Env) WriteLock(text string) {
	e.writeFile("channel.lock", text)
	writeFileEnvless(filepath.Join(e.Home, ".testenv", "channel.lock"), text)
}

// WriteHomeEntry adds an independent Guix Home entry to the repository.
func (e *Env) WriteHomeEntry() {
	e.writeFile("home.scm", `;;; Home 入口
(use-modules (gnu home))

(home-environment
  (packages (specifications->packages (list "ripgrep"))))
`)
}

// WriteGenerations steers the fake guix's list-generations answer for
// one layer ("system" or "home"). lines is the verbatim output.
func (e *Env) WriteGenerations(layer, lines string) {
	writeFileEnvless(filepath.Join(e.Fake, layer+"-generations"), lines)
}

// Fail arranges for the fake guix to fail the given subcommand (the
// first word after any time-machine wrapping) with exit 1 until
// Unfail is called.
func (e *Env) Fail(subcommand string) {
	writeFileEnvless(filepath.Join(e.Fake, "fail-"+subcommand), "")
}

// Unfail removes a failure injected with Fail.
func (e *Env) Unfail(subcommand string) {
	_ = os.Remove(filepath.Join(e.Fake, "fail-"+subcommand))
}

// SteerDescribe makes guix describe print text instead of the lock.
func (e *Env) SteerDescribe(text string) {
	writeFileEnvless(filepath.Join(e.Fake, "describe.out"), text)
}

func writeFileEnvless(path, text string) {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		panic(err)
	}
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		panic(err)
	}
}

// Main runs a test package with its cache directory kept apart: job logs
// and command logs land under XDG_CACHE_HOME, so a package whose tests
// start jobs calls this from its TestMain, or every go test writes files
// into the user's ~/.cache. A test may still point one cache elsewhere
// with t.Setenv.
func Main(m *testing.M) {
	dir, err := os.MkdirTemp("", "guix-center-test-cache-")
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	os.Setenv("XDG_CACHE_HOME", dir)
	code := m.Run()
	os.RemoveAll(dir)
	os.Exit(code)
}
