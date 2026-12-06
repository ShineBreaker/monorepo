package app

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

// shellHeader points executable test fixtures at the shell of the build environment.
func shellHeader(t *testing.T) string {
	t.Helper()
	sh, err := exec.LookPath("sh")
	if err != nil {
		t.Fatal(err)
	}
	return "#!" + sh + "\n"
}

// fakeGuix 放一个假的 guix 脚本到 binDir，describe 输出 text，
// 其余子命令退出码 1 并留痕（失败路径测试用）。
func fakeGuix(t *testing.T, text string) {
	t.Helper()
	home := t.TempDir()
	t.Setenv("HOME", home)
	bin := t.TempDir()
	// 输出内容写进脚本本身：作业运行器用最小环境，注入的变量传不进去。
	script := shellHeader(t) +
		"if [ \"$1\" = \"describe\" ]; then cat '" + filepath.Join(bin, "describe.out") + "'; exit 0; fi\n" +
		"exit 1\n"
	for path, content := range map[string]string{"guix": script, "describe.out": text} {
		mode := os.FileMode(0o644)
		if path == "guix" {
			mode = 0o755
		}
		if err := os.WriteFile(filepath.Join(bin, path), []byte(content), mode); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))
}

func writeOldLock(t *testing.T, root, content string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(root, "channel.lock"), []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

// TestLockChannels 端到端：guix describe 的输出原子写进 channel.lock，
// 写入入快照链，恢复到基线拿回旧锁的字节。
func TestLockChannels(t *testing.T) {
	fakeGuix(t, "(list (channel (name 'guix) (url \"https://git.savannah.gnu.org/git/guix.git\") (commit \"abc123\")))\n")
	a := New()
	root := writeFixture(t)
	writeOldLock(t, root, "OLD LOCK CONTENT\n")
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()

	if err := a.LockChannels(); err != nil {
		t.Fatalf("LockChannels: %v", err)
	}
	got, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != "(list (channel (name 'guix) (url \"https://git.savannah.gnu.org/git/guix.git\") (commit \"abc123\")))\n" {
		t.Fatalf("lock content = %q", got)
	}

	// 快照链：初始状态基线（含旧锁）+ 锁定频道。
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	if len(snaps) != 2 {
		t.Fatalf("snapshots = %d, want 2", len(snaps))
	}
	if snaps[0].Subject != "锁定频道" {
		t.Errorf("tip = %q", snaps[0].Subject)
	}
	if snaps[1].Subject != "初始状态" {
		t.Errorf("baseline = %q", snaps[1].Subject)
	}

	// 恢复基线：旧锁逐字节回来。
	if err := a.RestoreTo(snaps[1].Hash); err != nil {
		t.Fatalf("restore: %v", err)
	}
	restored, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil {
		t.Fatal(err)
	}
	if string(restored) != "OLD LOCK CONTENT\n" {
		t.Fatalf("restored lock = %q", restored)
	}
}

// TestLockChannelsNoChannels 没有 channels.scm 时锁定失败关闭。
func TestLockChannelsNoChannels(t *testing.T) {
	fakeGuix(t, "x")
	a := New()
	root := writeFixture(t)
	if err := os.Remove(filepath.Join(root, "channels.scm")); err != nil {
		t.Fatal(err)
	}
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.LockChannels(); err == nil {
		t.Fatal("expected error without channels.scm")
	}
	// 不产生 channel.lock。
	if _, err := os.Stat(filepath.Join(root, "channel.lock")); !os.IsNotExist(err) {
		t.Error("lock file written despite missing channels.scm")
	}
}
