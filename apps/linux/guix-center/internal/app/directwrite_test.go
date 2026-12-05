package app

import (
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/deploy"
)

// TestDirectWriteSnapshots 是直写架构的端到端验收：编辑立即落盘、
// 每次编辑在历史链上多一个快照、快照内容可读回、连续编辑互不覆盖。
func TestDirectWriteSnapshots(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline {
			collID = c.ID
		}
	}
	if collID == "" {
		t.Fatal("no collection")
	}

	// 连续三次编辑。
	for _, pkg := range []string{"ripgrep", "bat", "fd"} {
		if err := a.AddPackage(collID, pkg); err != nil {
			t.Fatalf("AddPackage %s: %v", pkg, err)
		}
	}

	// 盘上立即全部可见。
	data, err := os.ReadFile(filepath.Join(root, "modules/packages/base.scm"))
	if err != nil {
		t.Fatal(err)
	}
	for _, pkg := range []string{"ripgrep", "bat", "fd"} {
		if !strings.Contains(string(data), `"`+pkg+`"`) {
			t.Errorf("disk lacks %s after direct write", pkg)
		}
	}

	// 历史链有三个快照，链式链接。
	g := deploy.Git{Dir: root}
	history, err := g.History(context.Background(), -1)
	if err != nil {
		t.Fatalf("History: %v", err)
	}
	if len(history) < 3 {
		t.Fatalf("history has %d snapshots, want >= 3", len(history))
	}

	// 链尾是初始基线（编辑前的状态）；其上一节是首个编辑快照
	//（只有 ripgrep 没有 fd）——逐点可恢复。
	baseline := history[len(history)-1]
	content, err := g.HistoryFile(context.Background(), baseline.Hash, "modules/packages/base.scm")
	if err != nil {
		t.Fatalf("HistoryFile baseline: %v", err)
	}
	if strings.Contains(string(content), "ripgrep") {
		t.Error("baseline should predate every edit")
	}
	first := history[len(history)-2]
	content, err = g.HistoryFile(context.Background(), first.Hash, "modules/packages/base.scm")
	if err != nil {
		t.Fatalf("HistoryFile first: %v", err)
	}
	if !strings.Contains(string(content), "ripgrep") {
		t.Error("first edit snapshot lacks ripgrep")
	}
	if strings.Contains(string(content), `"fd"`) {
		t.Error("first edit snapshot should not have fd yet")
	}
}

// TestRemoveItemConsecutive 回归 B3：连续移除两项都生效。
func TestRemoveItemConsecutive(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	before := 0
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline {
			collID = c.ID
			before = len(c.Items)
		}
	}
	if collID == "" {
		t.Fatal("no collection")
	}
	if err := a.RemoveItem(collID, 0); err != nil {
		t.Fatalf("RemoveItem 1: %v", err)
	}
	if err := a.RemoveItem(collID, 0); err != nil {
		t.Fatalf("RemoveItem 2: %v", err)
	}
	// 模型重读后少了两项——两次移除都活了。
	for _, c := range a.Model().Collections {
		if c.ID == collID {
			if len(c.Items) != before-2 {
				t.Fatalf("items = %d, want %d after two removals", len(c.Items), before-2)
			}
		}
	}
}
