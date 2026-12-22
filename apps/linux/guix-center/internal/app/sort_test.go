package app

import (
	"context"
	"os"
	osexec "os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
)

// TestSortCollectionByTime 用真实 git 历史验证引入时间排序：
// alpha 先进仓库，zeta 后进——升序应 alpha 在前。
func TestSortCollectionByTime(t *testing.T) {
	root := t.TempDir()
	writeTestFile(t, root, "config.scm", `(use-modules (gnu))

(load "svc.scm")

(define %system
  (operating-system
   (host-name "example")))
`)
	writeTestFile(t, root, "svc.scm", `(define-module (svc))

;; 演示集合。
;; 测试用。
(define-public %demo-services
  (list
    (service alpha-service-type)
    ))
`)
	gitRun(t, root, "init")
	commit := func(date, message string) {
		t.Helper()
		t.Setenv("GIT_AUTHOR_DATE", date)
		t.Setenv("GIT_COMMITTER_DATE", date)
		gitRun(t, root, "add", "--", "config.scm", "svc.scm")
		gitRun(t, root, "-c", "commit.gpgsign=false", "-c", "user.email=t@t", "-c", "user.name=t", "commit", "--allow-empty", "--no-verify", "-m", message)
	}
	commit("2020-01-01T00:00:00Z", "test: init")
	writeTestFile(t, root, "svc.scm", `(define-module (svc))

;; 演示集合。
;; 测试用。
(define-public %demo-services
  (list
    (service alpha-service-type)
    (service zeta-service-type)
    ))
`)
	commit("2020-01-02T00:00:00Z", "test: add zeta")
	// The final line and the unchanged block above the insertion share a commit.
	const first, second int64 = 1577836800, 1577923200
	if got := blameTimes(context.Background(), root, "svc.scm"); !slices.Equal(got, []int64{first, first, first, first, first, first, first, second, first}) {
		t.Fatalf("per-line author times: %v", got)
	}
	a := New()
	defer a.WaitIdle()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	if err := a.SortCollection("svc.scm#%demo-services", config.SortByTime, false); err != nil {
		t.Fatal(err)
	}
	// 读回文件：alpha 仍在 zeta 前（zeta 更新，排后）。
	data, _ := os.ReadFile(filepath.Join(root, "svc.scm"))
	ai := strings.Index(string(data), "alpha-service-type")
	zi := strings.Index(string(data), "zeta-service-type")
	if ai < 0 || zi < 0 || ai > zi {
		t.Errorf("升序后 alpha=%d zeta=%d", ai, zi)
	}
	// 提交落盘，让 blame 能看到行龄；否则未提交行都算「现在」，时间键无区分度。
	a.WaitIdle()
	commit("2020-01-03T00:00:00Z", "test: sorted")
	a2 := New()
	defer a2.WaitIdle()
	if err := a2.Open(root); err != nil {
		t.Fatal(err)
	}
	if err := a2.SortCollection("svc.scm#%demo-services", config.SortByTime, true); err != nil {
		t.Fatal(err)
	}
	data, _ = os.ReadFile(filepath.Join(root, "svc.scm"))
	ai = strings.Index(string(data), "alpha-service-type")
	zi = strings.Index(string(data), "zeta-service-type")
	if ai < 0 || zi < 0 || zi > ai {
		t.Errorf("逆序后 zeta=%d alpha=%d", zi, ai)
	}
}

func writeTestFile(t *testing.T, root, rel, content string) {
	t.Helper()
	path := filepath.Join(root, rel)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func gitRun(t *testing.T, dir string, args ...string) {
	t.Helper()
	cmd := osexec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "GIT_CONFIG_NOSYSTEM=1")
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v: %v\n%s", args, err, out)
	}
}
