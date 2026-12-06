package app

import (
	"os"
	osexec "os/exec"
	"path/filepath"
	"testing"
	"time"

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
	gitRun(t, root, "add", ".")
	gitRun(t, root, "-c", "user.email=t@t", "-c", "user.name=t", "commit", "--no-verify", "-m", "test: init")
	time.Sleep(1100 * time.Millisecond)
	writeTestFile(t, root, "svc.scm", `(define-module (svc))

;; 演示集合。
;; 测试用。
(define-public %demo-services
  (list
    (service alpha-service-type)
    (service zeta-service-type)
    ))
`)
	gitRun(t, root, "add", ".")
	gitRun(t, root, "-c", "user.email=t@t", "-c", "user.name=t", "commit", "--no-verify", "-m", "test: add zeta")
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	if err := a.SortCollection("svc.scm#%demo-services", config.SortByTime, false); err != nil {
		t.Fatal(err)
	}
	// 读回文件：alpha 仍在 zeta 前（zeta 更新，排后）。
	data, _ := os.ReadFile(filepath.Join(root, "svc.scm"))
	ai := indexOf(string(data), "alpha-service-type")
	zi := indexOf(string(data), "zeta-service-type")
	if ai < 0 || zi < 0 || ai > zi {
		t.Errorf("升序后 alpha=%d zeta=%d", ai, zi)
	}
	// 提交落盘，让 blame 能看到行龄；否则未提交行都算「现在」，时间键无区分度。
	gitRun(t, root, "add", ".")
	gitRun(t, root, "-c", "user.email=t@t", "-c", "user.name=t", "commit", "--no-verify", "-m", "test: sorted")
	// 逆序：zeta（新）在前。
	a2 := New()
	if err := a2.Open(root); err != nil {
		t.Fatal(err)
	}
	if err := a2.SortCollection("svc.scm#%demo-services", config.SortByTime, true); err != nil {
		t.Fatal(err)
	}
	data, _ = os.ReadFile(filepath.Join(root, "svc.scm"))
	ai = indexOf(string(data), "alpha-service-type")
	zi = indexOf(string(data), "zeta-service-type")
	if zi > ai {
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

func indexOf(s, sub string) int {
	for i := 0; i+len(sub) <= len(s); i++ {
		if s[i:i+len(sub)] == sub {
			return i
		}
	}
	return -1
}
