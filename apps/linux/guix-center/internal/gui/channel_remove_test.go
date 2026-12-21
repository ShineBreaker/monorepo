// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/locales"
)

// removableChannelsSource 嵌 AppSource 以获得完整 Actions 接口，覆写
// 数据读取与 RemoveChannel：无 Git 快照链，用于验收确认框流程。
type removableChannelsSource struct {
	AppSource
	removed []string
	err     error
}

func (r *removableChannelsSource) Channels() []ChannelRow { return fakeSource{}.Channels() }
func (r *removableChannelsSource) FindChannels(string) ([]catalog.Channel, error) {
	return nil, nil
}
func (r *removableChannelsSource) IndexesBuilding() bool     { return false }
func (r *removableChannelsSource) GitState() app.GitState    { return app.GitState{} }
func (r *removableChannelsSource) Collections() []Collection { return fakeSource{}.Collections() }
func (r *removableChannelsSource) Fields(g string) []Field   { return fakeSource{}.Fields(g) }
func (r *removableChannelsSource) Search(kind, q string) []CatalogResult {
	return fakeSource{}.Search(kind, q)
}
func (r *removableChannelsSource) Settings() app.Settings  { return fakeSource{}.Settings() }
func (r *removableChannelsSource) Pending() deploy.Pending { return fakeSource{}.Pending() }
func (r *removableChannelsSource) Overview() Overview      { return fakeSource{}.Overview() }
func (r *removableChannelsSource) History(layer guixstate.Layer) []HistoryRow {
	return fakeSource{}.History(layer)
}
func (r *removableChannelsSource) Snapshots() ([]deploy.Commit, error) { return nil, nil }

func (r *removableChannelsSource) RemoveChannel(name string) error {
	if r.err != nil {
		return r.err
	}
	r.removed = append(r.removed, name)
	return nil
}

// undoChannelsSource 同时实现 GitBacked 与 RemoveChannel，用于验收
// 「撤销优于确认」的直接执行与撤销点记录。
type undoChannelsSource struct {
	removableChannelsSource
	snapshots    []deploy.Commit
	restoredHash string
}

func (u *undoChannelsSource) RepoIsGit() bool { return true }

func (u *undoChannelsSource) Snapshots() ([]deploy.Commit, error) { return u.snapshots, nil }

func (u *undoChannelsSource) RestoreTo(hash string) error {
	u.restoredHash = hash
	return nil
}

// TestChannelTableShowsRemoveButtons 每个频道行都有移除按钮。
func TestChannelTableShowsRemoveButtons(t *testing.T) {
	sh := New(fakeSource{})
	tr := renderChannelsTab(t, sh)
	removes := 0
	for _, info := range tr.AccessAll() {
		if info.Role == ui.RoleButton && info.Name == locales.ActionRemove() {
			removes++
		}
	}
	// 假数据源有 5 个频道，每行一个移除入口。
	if removes != 5 {
		t.Fatalf("remove buttons = %d, want 5; texts: %q", removes, tr.Texts())
	}
}

// TestRemoveChannelConfirmFlow 无快照链时先弹确认框，确认后才调用
// Actions.RemoveChannel；名字进确认框状态、确认后关闭。
func TestRemoveChannelConfirmFlow(t *testing.T) {
	src := &removableChannelsSource{AppSource: AppSource{App: app.New()}}
	sh := New(src)
	sh.removeChannel("bluebox")
	if len(src.removed) != 0 {
		t.Fatalf("removeChannel executed before confirmation: %v", src.removed)
	}
	if !sh.deploy.chanRemoveOpen.Get() || sh.deploy.chanRemoveName != "bluebox" {
		t.Fatalf("confirm dialog state = open:%v name:%q", sh.deploy.chanRemoveOpen.Get(), sh.deploy.chanRemoveName)
	}
	sh.confirmRemoveChannel()
	if len(src.removed) != 1 || src.removed[0] != "bluebox" {
		t.Fatalf("removed = %v, want [bluebox]", src.removed)
	}
	if sh.deploy.chanRemoveOpen.Get() || sh.deploy.chanRemoveName != "" {
		t.Fatalf("dialog state not cleared: open:%v name:%q", sh.deploy.chanRemoveOpen.Get(), sh.deploy.chanRemoveName)
	}
}

// TestRemoveChannelDirectWithSnapshot 有 Git 快照链时不弹确认框，直接删
// 并记录撤销点。
func TestRemoveChannelDirectWithSnapshot(t *testing.T) {
	src := &undoChannelsSource{
		removableChannelsSource: removableChannelsSource{AppSource: AppSource{App: app.New()}},
		snapshots:               []deploy.Commit{{Hash: "abcdef123456", When: time.Now(), Subject: "之前状态"}},
	}
	sh := New(src)
	sh.removeChannel("bluebox")
	if sh.deploy.chanRemoveOpen.Get() {
		t.Fatal("Git 快照仓库下移除频道不应弹阻塞确认框")
	}
	if len(src.removed) != 1 || src.removed[0] != "bluebox" {
		t.Fatalf("removed = %v, want [bluebox]", src.removed)
	}
	if !sh.canUndo() {
		t.Fatal("频道移除成功后应记录可撤销点")
	}
	if !sh.undoLast() {
		t.Fatal("undoLast 应成功执行")
	}
	if src.restoredHash != "abcdef123456" {
		t.Fatalf("撤销应恢复至 abcdef123456，got %q", src.restoredHash)
	}
}

// TestRemoveChannelRemovesFromRenderedTable 端到端：通过移除按钮删除一个
// 已声明频道，确认框确认后调用 Actions.RemoveChannel。
func TestRemoveChannelRemovesFromRenderedTable(t *testing.T) {
	src := &removableChannelsSource{AppSource: AppSource{App: app.New()}}
	sh := New(src)
	sh.gitInitDismissed.Set(true)
	tr := renderChannelsTab(t, sh)
	if err := tr.Click(locales.ActionRemove()); err != nil {
		t.Fatalf("click remove: %v", err)
	}
	tr.Frame()
	if !sh.deploy.chanRemoveOpen.Get() {
		t.Fatal("clicking remove should open confirm dialog")
	}
	sh.confirmRemoveChannel()
	if len(src.removed) != 1 {
		t.Fatalf("removed = %v, want one channel", src.removed)
	}
}
