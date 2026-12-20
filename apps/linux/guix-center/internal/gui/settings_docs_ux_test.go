// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
)

// settingsFake 是可读写的设置数据源：嵌真实的 AppSource 以满足 Actions，
// 覆写设置与仓库打开，让设置页的交互不必启动真实应用。
type settingsFake struct {
	AppSource
	settings app.Settings
	opened   []string
}

func newSettingsFake() *settingsFake {
	return &settingsFake{
		AppSource: AppSource{App: app.New()},
		settings:  app.Settings{RepoPath: "/srv/guix-config", Elevation: "auto"},
	}
}

func (f *settingsFake) Settings() app.Settings { return f.settings }

func (f *settingsFake) UpdateSettings(mutate func(app.Settings) app.Settings) error {
	f.settings = mutate(f.settings)
	return nil
}

func (f *settingsFake) Overview() Overview { return Overview{RepoPath: f.settings.RepoPath} }

func (f *settingsFake) OpenRepo(path string) error {
	f.opened = append(f.opened, path)
	f.settings.RepoPath = path
	return nil
}

// TestSettingsErrorBannerShownAndDismissed 钉住设置页的页级错误横幅：
// setPageErr 后立即显示，点关闭后消失且 lastErr 清空。
func TestSettingsErrorBannerShownAndDismissed(t *testing.T) {
	sh := New(newSettingsFake())
	sh.gitInitDismissed.Set(true)
	sh.Navigate("/settings")
	sh.setPageErr(errors.New("无法读取配置仓库"))
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	if !tt.HasText("设置或仓库操作失败") {
		t.Fatalf("settings error banner missing; texts=%v", tt.Texts())
	}
	if !tt.HasText("无法读取配置仓库") {
		t.Fatalf("settings error detail missing; texts=%v", tt.Texts())
	}
	var dismiss ui.Rect
	for _, info := range tt.AccessAll() {
		if info.Name == "×" {
			dismiss = info.Bounds
		}
	}
	if dismiss.W == 0 {
		t.Fatalf("settings error banner has no dismiss button; texts=%v", tt.Texts())
	}
	tt.ClickAt(ui.Point{X: dismiss.X + dismiss.W/2, Y: dismiss.Y + dismiss.H/2})
	tt.Frame()
	if sh.lastErr != nil {
		t.Fatalf("lastErr = %v after dismiss, want nil", sh.lastErr)
	}
	if tt.HasText("设置或仓库操作失败") {
		t.Fatal("settings error banner still shown after dismiss")
	}
}

// TestSettingsRepoPathEnterOpensRepo 路径输入框回车即打开仓库，不用再找按钮。
func TestSettingsRepoPathEnterOpensRepo(t *testing.T) {
	src := newSettingsFake()
	sh := New(src)
	sh.gitInitDismissed.Set(true)
	sh.Navigate("/settings")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	var field ui.AccessInfo
	found := false
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && info.Placeholder != "" {
			field, found = info, true
			break
		}
	}
	if !found {
		t.Fatalf("repo path text field not found; texts=%v", tt.Texts())
	}
	tt.ClickAt(ui.Point{X: field.Bounds.X + field.Bounds.W/2, Y: field.Bounds.Y + field.Bounds.H/2})
	tt.Frame()
	tt.Key(0, ui.KeyEnter)
	tt.Frame()

	if len(src.opened) != 1 || src.opened[0] != "/srv/guix-config" {
		t.Fatalf("opened repos = %v, want [/srv/guix-config]", src.opened)
	}
}

// TestFirstRunGuideCardsAndErrorBanner 首启页两张引导卡各有定位徽标，
// 打开仓库失败时显示可关闭的错误横幅。
func TestFirstRunGuideCardsAndErrorBanner(t *testing.T) {
	sh := New(firstRunFake{})
	sh.Navigate("/deploy")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	if !tt.HasText("推荐 · 已有配置") {
		t.Fatalf("open-existing guide badge missing; texts=%v", tt.Texts())
	}
	if !tt.HasText("快速体验 · 示例模板") {
		t.Fatalf("create-sample guide badge missing; texts=%v", tt.Texts())
	}

	sh.setPageErr(errors.New("仓库目录不存在"))
	tt.Frame()
	if !tt.HasText("未能打开或创建仓库") {
		t.Fatalf("first-run error banner missing; texts=%v", tt.Texts())
	}
	if !tt.HasText("仓库目录不存在") {
		t.Fatalf("first-run error detail missing; texts=%v", tt.Texts())
	}
}

// writeInfoFixture 写一份最小 Info 手册，足够让 guixdoc 发现、解析并检索。
func writeInfoFixture(t *testing.T, dir, manual, lang, body string) {
	t.Helper()
	name := manual + ".info"
	if lang != guixdoc.LangEn {
		name = manual + "." + lang + ".info"
	}
	content := "This is " + name + ", produced by makeinfo version 6.8 from test.\n\n" +
		"Copyright text.\n\n" +
		"\x1f\nFile: " + name + ",  Node: Top,  Up: (dir)\n\n" +
		"GNU Guix\n********\n\n" + body + "\n\n" +
		"* Menu:\n\n" +
		"* Features::  Features.\n\n" +
		"\x1f\nFile: " + name + ",  Node: Features,  Prev: Top,  Up: Top\n\n" +
		"Features\n********\n\nSome detail.\n" +
		"\x1f\nTag Table:\nNode: Top\x7f0\n\x1f\nEnd Tag Table\n"
	if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func guixFixtureDir(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeInfoFixture(t, dir, guixdoc.ManualGuix, guixdoc.LangZhCN, "这份中文手册用于测试离线文档中心。")
	writeInfoFixture(t, dir, guixdoc.ManualGuix, guixdoc.LangEn, "This English manual backs the language switch.")
	return dir
}

// TestDocsEmptySearchOffersLanguageSwitch 中文手册搜不到时，若英文手册存在，
// 空状态主按钮直接切换到英文重试，而不是只留一行干瘪的提示。
func TestDocsEmptySearchOffersLanguageSwitch(t *testing.T) {
	sh := New(fakeSource{})
	sh.docs.lib = guixdoc.Open(guixFixtureDir(t))
	sh.docs.lang.Set(guixdoc.LangZhCN)
	sh.docs.query.Set("zzzz-not-a-symbol")
	sh.Navigate("/docs")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	if !tt.HasText("切换英文手册重试") {
		t.Fatalf("language switch recovery missing; texts=%v", tt.Texts())
	}
	if err := tt.Click("切换英文手册重试"); err != nil {
		t.Fatalf("click language switch recovery: %v", err)
	}
	tt.Frame()
	if got := sh.docs.lang.Get(); got != guixdoc.LangEn {
		t.Fatalf("doc lang = %q after switch, want %q", got, guixdoc.LangEn)
	}
	if !tt.HasText("返回目录总览") {
		t.Fatalf("English empty state lacks back-to-TOC action; texts=%v", tt.Texts())
	}
}

// TestDocsOfflineManualMissing 没有本地 Info 手册时给出自解释空态，
// 而不是一片留白；按钮把用户带到设置页。
func TestDocsOfflineManualMissing(t *testing.T) {
	sh := New(fakeSource{})
	sh.docs.lib = guixdoc.Open(t.TempDir())
	sh.Navigate("/docs")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	if !tt.HasText("未检测到本地 GNU Info 手册文件") {
		t.Fatalf("offline manual empty state missing; texts=%v", tt.Texts())
	}
	if !tt.HasText("/run/current-system/profile/share/info") {
		t.Fatalf("empty state does not explain where manuals live; texts=%v", tt.Texts())
	}
	if err := tt.Click("前往设置"); err != nil {
		t.Fatalf("click go-to-settings: %v", err)
	}
	tt.Frame()
	if got := sh.router.Path(); got != "/settings" {
		t.Fatalf("route = %q after go-to-settings, want /settings", got)
	}
}

// TestDocDrawerOfflineManualMissing 抽屉同样给出空态，且头部「关闭」保持可用。
func TestDocDrawerOfflineManualMissing(t *testing.T) {
	sh := New(fakeSource{})
	sh.docs.lib = guixdoc.Open(t.TempDir())
	sh.Navigate("/config/services")
	sh.docs.drawerOpen.Set(true)
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	if !tt.HasText("未检测到本地 GNU Info 手册文件") {
		t.Fatalf("drawer offline manual empty state missing; texts=%v", tt.Texts())
	}
	if err := tt.Click("关闭"); err != nil {
		t.Fatalf("click drawer close: %v", err)
	}
	tt.Frame()
	if sh.docs.drawerOpen.Get() {
		t.Fatal("drawer stayed open after close")
	}
}
