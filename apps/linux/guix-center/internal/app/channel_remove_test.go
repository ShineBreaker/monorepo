// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// TestRemoveChannelWritesSnapshotsAndRestores 端到端：从 channels.scm 删除
// 一个频道声明，写入进快照链，其余定义与文件字节不动，恢复到基线拿回原文。
func TestRemoveChannelWritesSnapshotsAndRestores(t *testing.T) {
	root := writeFixture(t)
	const channels = `(append (list (channel
               (inherit (car %default-channels))
               (name "guix")
               (branch "master"))
              (channel
               (name "nonguix")
               (url "https://gitlab.com/nonguix/nonguix")
               (branch "master")))
        %default-channels)
`
	if err := os.WriteFile(filepath.Join(root, "channels.scm"), []byte(channels), 0o644); err != nil {
		t.Fatal(err)
	}
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.RemoveChannel("nonguix"); err != nil {
		t.Fatalf("RemoveChannel: %v", err)
	}
	got, err := os.ReadFile(filepath.Join(root, "channels.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(got), `"nonguix"`) {
		t.Fatalf("nonguix 声明没有移除:\n%s", got)
	}
	if !strings.Contains(string(got), `"guix"`) || !strings.Contains(string(got), "%default-channels") {
		t.Fatalf("其余频道或尾巴被误删:\n%s", got)
	}
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	if len(snaps) != 2 {
		t.Fatalf("snapshots = %d, want 2（基线 + 移除频道）: %+v", len(snaps), snaps)
	}
	if snaps[0].Subject != "移除频道 nonguix" {
		t.Errorf("tip = %q, want 移除频道 nonguix", snaps[0].Subject)
	}
	if err := a.RestoreTo(snaps[1].Hash); err != nil {
		t.Fatalf("restore: %v", err)
	}
	restored, err := os.ReadFile(filepath.Join(root, "channels.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if string(restored) != channels {
		t.Fatalf("restored channels.scm changed:\n%s", restored)
	}
}

// TestRemoveChannelMissingFailsClosed 删除不存在的频道失败关闭，文件不变。
func TestRemoveChannelMissingFailsClosed(t *testing.T) {
	root := writeFixture(t)
	before, err := os.ReadFile(filepath.Join(root, "channels.scm"))
	if err != nil {
		t.Fatal(err)
	}
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.RemoveChannel("nope"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("RemoveChannel(nope) = %v, want ErrNotFound", err)
	}
	after, err := os.ReadFile(filepath.Join(root, "channels.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if string(after) != string(before) {
		t.Fatalf("channels.scm changed on failed removal:\n%s", after)
	}
}
