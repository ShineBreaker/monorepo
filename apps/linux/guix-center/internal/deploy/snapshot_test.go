package deploy

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

// snapshotFixture 建一个带一次提交的真实 git 仓库。
func snapshotFixture(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	env := append(os.Environ(),
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t",
		"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
	run := func(args ...string) {
		cmd := exec.Command("git", args...)
		cmd.Dir = root
		cmd.Env = env
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
	}
	run("init", "-q", ".")
	if err := os.WriteFile(filepath.Join(root, "a.scm"), []byte("v1"), 0644); err != nil {
		t.Fatal(err)
	}
	run("add", "-A")
	run("-c", "commit.gpgsign=false", "commit", "-qm", "chore: init")
	return root
}

func TestSnapshotChain(t *testing.T) {
	root := snapshotFixture(t)
	g := Git{Dir: root}
	ctx := context.Background()

	// 编辑两个文件，加一个未跟踪的新文件。
	os.WriteFile(filepath.Join(root, "a.scm"), []byte("v2"), 0644)
	os.WriteFile(filepath.Join(root, "new.scm"), []byte("new"), 0644)

	hash, err := g.Snapshot(ctx, []string{"a.scm", "new.scm"}, "编辑 a.scm")
	if err != nil {
		t.Fatalf("Snapshot: %v", err)
	}
	if hash == "" {
		t.Fatal("empty snapshot hash")
	}
	if g.HistoryTip(ctx) != hash {
		t.Fatalf("tip = %q, want %q", g.HistoryTip(ctx), hash)
	}

	// 快照内容可读。
	data, err := g.HistoryFile(ctx, hash, "a.scm")
	if err != nil || string(data) != "v2" {
		t.Fatalf("HistoryFile = %q, %v", data, err)
	}
	files, err := g.HistoryFiles(ctx, hash)
	if err != nil {
		t.Fatal(err)
	}
	if len(files) != 2 {
		t.Fatalf("files = %v", files)
	}

	// 用户索引未被污染：a.scm 的改动仍是 unstaged。
	entries, err := g.Status(ctx)
	if err != nil {
		t.Fatal(err)
	}
	for _, e := range entries {
		if e.Path == "a.scm" && e.Staged {
			t.Fatal("snapshot polluted the user's index")
		}
	}

	// 第二次快照形成链。
	os.WriteFile(filepath.Join(root, "a.scm"), []byte("v3"), 0644)
	hash2, err := g.Snapshot(ctx, []string{"a.scm"}, "再编辑")
	if err != nil {
		t.Fatal(err)
	}
	history, err := g.History(ctx, -1)
	if err != nil {
		t.Fatal(err)
	}
	if len(history) != 2 || history[0].Hash != hash2 || history[1].Hash != hash {
		t.Fatalf("chain = %+v", history)
	}

	// 未跟踪文件也能进快照。
	data, err = g.HistoryFile(ctx, hash, "new.scm")
	if err != nil || string(data) != "new" {
		t.Fatalf("untracked in snapshot = %q, %v", data, err)
	}
}

func TestSnapshotSkipsMissing(t *testing.T) {
	root := snapshotFixture(t)
	g := Git{Dir: root}
	ctx := context.Background()
	hash, err := g.Snapshot(ctx, []string{"a.scm", "gone.scm"}, "含不存在文件")
	if err != nil {
		t.Fatal(err)
	}
	files, err := g.HistoryFiles(ctx, hash)
	if err != nil {
		t.Fatal(err)
	}
	if len(files) != 1 || files[0] != "a.scm" {
		t.Fatalf("files = %v, want only a.scm", files)
	}
}

func TestHistoryEmptyRepo(t *testing.T) {
	root := snapshotFixture(t)
	g := Git{Dir: root}
	history, err := g.History(context.Background(), -1)
	if err != nil {
		t.Fatal(err)
	}
	if len(history) != 0 {
		t.Fatalf("fresh repo history = %+v", history)
	}
}
