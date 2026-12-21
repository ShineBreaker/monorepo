// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// TestRemoveChannel 覆盖频道声明的删除：普通频道、继承默认频道、cons* 尾巴
// 折叠、末项删除与缺失/空名的错误语义。
func TestRemoveChannel(t *testing.T) {
	writeChannels := func(t *testing.T, text string) *Model {
		t.Helper()
		dir := t.TempDir()
		writeTestFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n")
		writeTestFile(t, filepath.Join(dir, "channels.scm"), text)
		return mustLoad(t, dir)
	}

	t.Run("remove middle channel", func(t *testing.T) {
		m := writeChannels(t, `(append (list (channel
               (inherit (car %default-channels))
               (name "guix")
               (branch "master"))
              (channel
               (name "nonguix")
               (url "https://gitlab.com/nonguix/nonguix")
               (branch "master")))
        %default-channels)
`)
		changes, err := m.RemoveChannel("guix")
		if err != nil {
			t.Fatal(err)
		}
		if len(changes) != 1 || changes[0].File != "channels.scm" {
			t.Fatalf("changes = %+v", changes)
		}
		got := string(changes[0].New)
		if strings.Contains(got, `"guix"`) {
			t.Errorf("guix 声明没有移除:\n%s", got)
		}
		if !strings.Contains(got, `"nonguix"`) {
			t.Errorf("nonguix 声明被误删:\n%s", got)
		}
		if !strings.Contains(got, "%default-channels") {
			t.Errorf("删掉中间频道不应丢掉尾巴:\n%s", got)
		}
		checkValidChange(t, changes[0])
	})

	t.Run("remove only channel keeps tail", func(t *testing.T) {
		m := writeChannels(t, `(append (list (channel
               (inherit (car %default-channels))
               (name "guix")
               (branch "master")))
        %default-channels)
`)
		changes, err := m.RemoveChannel("guix")
		if err != nil {
			t.Fatal(err)
		}
		got := string(changes[0].New)
		if strings.Contains(got, `"guix"`) {
			t.Errorf("guix 声明没有移除:\n%s", got)
		}
		if !strings.Contains(got, "%default-channels") {
			t.Errorf("删除唯一频道时不应丢掉 %%default-channels:\n%s", got)
		}
		checkValidChange(t, changes[0])
	})

	t.Run("cons* single channel collapses to tail", func(t *testing.T) {
		m := writeChannels(t, `(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git"))
       %default-channels)
`)
		changes, err := m.RemoveChannel("guix")
		if err != nil {
			t.Fatal(err)
		}
		got := string(changes[0].New)
		if strings.Contains(got, "(channel") {
			t.Errorf("guix 声明没有移除:\n%s", got)
		}
		if strings.TrimSpace(got) != "%default-channels" {
			t.Errorf("单元素 cons* 应折叠为尾巴表达式:\n%s", got)
		}
		checkValidChange(t, changes[0])
	})

	t.Run("inherits default channels has implicit guix name", func(t *testing.T) {
		m := writeChannels(t, `(cons* (channel
         (inherit (car %default-channels))
         (branch "master"))
       (channel
         (name "nonguix")
         (url "https://gitlab.com/nonguix/nonguix")
         (branch "master"))
       %default-channels)
`)
		if !m.HasChannel("guix") {
			t.Fatal("继承默认频道的声明应识别为 guix")
		}
		changes, err := m.RemoveChannel("guix")
		if err != nil {
			t.Fatal(err)
		}
		got := string(changes[0].New)
		if strings.Contains(got, "(inherit") {
			t.Errorf("guix 声明没有移除:\n%s", got)
		}
		if !strings.Contains(got, `"nonguix"`) {
			t.Errorf("nonguix 声明被误删:\n%s", got)
		}
		checkValidChange(t, changes[0])
	})

	t.Run("missing channel is not found", func(t *testing.T) {
		m := mustLoad(t, "testdata/repo")
		if _, err := m.RemoveChannel("nope"); !errors.Is(err, errs.ErrNotFound) {
			t.Errorf("RemoveChannel(nope) = %v, want ErrNotFound", err)
		}
	})

	t.Run("empty name is validation error", func(t *testing.T) {
		m := mustLoad(t, "testdata/repo")
		if _, err := m.RemoveChannel(" "); !errors.Is(err, errs.ErrValidation) {
			t.Errorf("RemoveChannel(empty) = %v, want ErrValidation", err)
		}
	})
}
