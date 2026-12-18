package app

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/guixstate"
)

func TestCreateRepoEndToEnd(t *testing.T) {
	fakeGuix(t, "") // 隔离 Open 的后台采集，不访问用户当前的 guix。
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	dir := filepath.Join(t.TempDir(), "configs")
	a := New()
	if err := a.CreateRepo(dir); err != nil {
		t.Fatalf("create: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "config.scm")); err != nil {
		t.Fatalf("config.scm missing: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, ".git")); err != nil {
		t.Fatalf("git not initialized: %v", err)
	}
	a.WaitIdle()
	if a.Model() == nil {
		t.Fatalf("model not loaded after create")
	}
	if lock := a.Plan().Lock; lock != "" {
		t.Fatalf("新仓库没有频道锁，计划却指向 %q", lock)
	}
	script := filepath.Join(dir, "apply.scm")
	if info, err := os.Stat(script); err != nil || info.Mode()&0o100 == 0 {
		t.Fatalf("兜底脚本不可执行：%v", err)
	}
	if _, err := exec.LookPath("guile"); err != nil {
		t.Skip("没有 guile，跳过脚本运行测试")
	}
	testScaffoldApply(t, dir, script)
}

// 用生成出的脚本，从仓库外调用。PATH 只留 Guile 和记录参数的 guix；测试不能提权。
func testScaffoldApply(t *testing.T, dir, script string) {
	t.Helper()
	bin := t.TempDir()
	guile, err := exec.LookPath("guile")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(guile, filepath.Join(bin, "guile")); err != nil {
		t.Fatal(err)
	}
	log := filepath.Join(bin, "argv")
	t.Setenv("SAVED_ARGV", log)
	if err := os.WriteFile(filepath.Join(bin, "guix"), []byte(shellHeader(t)+"printf '%s\\n' \"$PWD\" \"$@\" > \"$SAVED_ARGV\"\nexit \"${MOCK_RC:-0}\"\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	// 仅脚本子进程使用此 PATH，不能与 Open 的后台状态采集共用记录器。
	run := func(code int, args ...string) string {
		t.Helper()
		cmd := exec.Command(script, args...)
		cmd.Dir = bin
		cmd.Env = append(os.Environ(), "PATH="+bin)
		out, err := cmd.CombinedOutput()
		var ex *exec.ExitError
		if code == 0 && err != nil || code != 0 && (!errors.As(err, &ex) || ex.ExitCode() != code) {
			t.Fatalf("%v: want %d, got %v: %s", args, code, err, out)
		}
		return string(out)
	}
	// 既不锁当前频道，也不替用户假造可部署的 Home。
	run(0, "--help")
	run(1, "build")
	lock := "(list (channel (name 'guix) (commit \"" + strings.Repeat("a", 40) + "\")))\n"
	for _, broken := range []string{"", "(list (channel (branch \"main\")))", "(list", lock + "42"} {
		if _, err := guixstate.ParseChannelLock([]byte(broken)); err == nil {
			t.Fatalf("describe accepted %q", broken)
		}
		writeOldLock(t, dir, broken)
		run(1, "build")
	}
	writeOldLock(t, dir, lock)
	run(1, "home")
	run(1, "build", "--unknown")
	run(2, "--unknown")
	if s := run(0, "--print", "reconfigure"); !strings.Contains(s, "\"system\" \"reconfigure\" \"config.scm\"") {
		t.Fatal(s)
	}
	if _, err := os.Stat(log); !os.IsNotExist(err) {
		t.Fatalf("预演或无效输入启动了 Guix：%v", err)
	}
	if err := os.WriteFile(filepath.Join(dir, "home.scm"), []byte("(home-environment)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ args, want []string }{
		{[]string{"build"}, []string{"system", "build", "config.scm"}},
		{[]string{"dry-run", "home"}, []string{"home", "build", "home.scm", "--dry-run"}},
		{[]string{"home"}, []string{"home", "reconfigure", "home.scm"}},
	} {
		run(0, tc.args...)
		got, err := os.ReadFile(log)
		want := strings.Join(append([]string{dir, "time-machine", "-C", "channel.lock", "--"}, tc.want...), "\n") + "\n"
		if err != nil || string(got) != want {
			t.Fatalf("%v: argv=%q, err=%v", tc.args, got, err)
		}
	}
	// SHA-256 仓库的频道提交是 64 位，少一位仍要拒绝。
	writeOldLock(t, dir, "(list (channel (name 'guix) (commit \""+strings.Repeat("b", 64)+"\")))\n")
	run(0, "dry-run", "home")
	writeOldLock(t, dir, "(list (channel (name 'guix) (commit \""+strings.Repeat("b", 63)+"\")))\n")
	run(1, "dry-run", "home")
	writeOldLock(t, dir, lock)
	t.Setenv("MOCK_RC", "37")
	run(37, "build")
}
