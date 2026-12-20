// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"os/exec"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/priv"
	"github.com/shinebreaker/guix-center/locales"
)

// passwordFake 是提权密码框的数据源：PasswordRequest 挂着一个预置请求，
// AnswerPassword 只记答案。app 层的回复通道不参与，脱屏测试不会被挂住。
type passwordFake struct {
	fakeSource
	req     *app.PasswordRequest
	answers []string
}

func (f *passwordFake) PasswordRequest() *app.PasswordRequest { return f.req }

func (f *passwordFake) AnswerPassword(_ *app.PasswordRequest, password string) {
	f.answers = append(f.answers, password)
}

// TestPasswordDialogEnterSubmits 钉住密码框的键盘路径：输完密码按 Enter 就
// 提交，不必再用鼠标点确认按钮；键位提示就在按钮行旁边。
func TestPasswordDialogEnterSubmits(t *testing.T) {
	src := &passwordFake{req: &app.PasswordRequest{Prompt: priv.Prompt{Reason: "polkit 不可用，改用 sudo 密码"}}}
	sh := New(src)
	tt := ui.NewTester(sh.passwordDialog, 720, 460)
	tt.Frame()
	if !sh.passwordOpen.Get() {
		t.Fatal("有未答的密码请求时对话框应打开")
	}
	if !tt.HasText("Enter") || !tt.HasText("Esc") {
		t.Fatalf("密码框缺少键位提示: %v", tt.Texts())
	}
	tt.Type("hunter2")
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if len(src.answers) != 1 || src.answers[0] != "hunter2" {
		t.Fatalf("Enter 没有提交密码: %v", src.answers)
	}
	if sh.passwordOpen.Get() {
		t.Fatal("提交后密码框应关闭")
	}
}

// inConfigFake 让「已在配置中」这一分支可测：只有 packages 里的 ripgrep 在册。
type inConfigFake struct{ fakeSource }

func (f inConfigFake) InConfig(kind string) map[string]bool {
	if kind != "packages" {
		return nil
	}
	return map[string]bool{"ripgrep": true}
}

// TestPackageDialogIntentActionsAndInputs 钉住包详情的意图分流与渐进披露：
// 不在配置中的包给「添加」不给「移除」，依赖默认只给一行数量，展开后才列名字。
func TestPackageDialogIntentActionsAndInputs(t *testing.T) {
	sh := New(fakeSource{})
	sh.config.detailPackage = "ripgrep"
	sh.config.detailOpen.Set(true)
	tt := ui.NewTester(sh.packageDialog, 760, 620)
	tt.Frame()
	for _, label := range []string{"查看手册", "关闭", locales.ActionAdd()} {
		if !tt.HasText(label) {
			t.Fatalf("包详情缺少 %q: %v", label, tt.Texts())
		}
	}
	if tt.HasText(locales.ActionRemove()) {
		t.Error("不在配置中的包不该给移除按钮")
	}
	if !tt.HasText("构建依赖 (2)") {
		t.Fatalf("依赖行没有可展开的入口: %v", tt.Texts())
	}
	if tt.HasText("pcre2") {
		t.Fatal("依赖默认收起，不该直接列出包名")
	}
	if err := tt.Click("构建依赖 (2) ▾"); err != nil {
		t.Fatalf("展开依赖: %v", err)
	}
	tt.Frame()
	if !tt.HasText("pcre2") || !tt.HasText("rust-regex") {
		t.Fatalf("展开后应列出依赖包名: %v", tt.Texts())
	}
}

// TestPackageDialogRemoveWhenConfigured 已在配置中的包给移除与状态胶囊，
// 移除入口转入已有的删除确认流程。
func TestPackageDialogRemoveWhenConfigured(t *testing.T) {
	sh := New(inConfigFake{})
	sh.config.detailPackage = "ripgrep"
	sh.config.detailOpen.Set(true)
	tt := ui.NewTester(sh.packageDialog, 760, 620)
	tt.Frame()
	if !tt.HasText("已在配置中") || !tt.HasText(locales.ActionRemove()) {
		t.Fatalf("已在配置中的包应给移除动作: %v", tt.Texts())
	}
	if tt.HasText(locales.ActionAdd()) {
		t.Error("已在配置中的包不该再给添加按钮")
	}
	if err := tt.Click(locales.ActionRemove()); err != nil {
		t.Fatalf("click remove: %v", err)
	}
	tt.Frame()
	if sh.config.detailOpen.Get() {
		t.Fatal("移除入口应关闭详情")
	}
	if !sh.config.removeOpen.Get() {
		t.Fatal("移除应转入删除确认框")
	}
}

// TestGitSummaryEntryReturnsToPendingOverview 钉住空间连续性：从变更视图回
// 「待应用配置摘要」只需点清单顶部那一行。
func TestGitSummaryEntryReturnsToPendingOverview(t *testing.T) {
	core, s, tt, _, _ := setupGitWorkspace(t)
	defer core.WaitIdle()
	tt.Frame()
	if err := tt.Click("config.scm"); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	tt.Frame()
	if s.git.selectedPath != "config.scm" {
		t.Fatalf("选中变更失败: %q", s.git.selectedPath)
	}
	if err := tt.Click("待应用配置摘要"); err != nil {
		t.Fatalf("click summary entry: %v", err)
	}
	tt.Frame()
	if s.git.selectedPath != "" || s.config.codePath != "" {
		t.Fatalf("回到摘要后应清空选择: git=%q code=%q", s.git.selectedPath, s.config.codePath)
	}
	if !tt.HasText(locales.SectionConfigDiff()) {
		t.Fatalf("右栏应回到待应用配置摘要: %v", tt.Texts())
	}
}

// TestGitCommitDialogExplainsSaveAndAppliesEnter 钉住提交框的自解释与键盘优先：
// 保存与生效的分界写在输入框下方，输入完按 Enter 直接提交。
func TestGitCommitDialogExplainsSaveAndAppliesEnter(t *testing.T) {
	core, s, tt, root, _ := setupGitWorkspace(t)
	defer core.WaitIdle()
	committed := make(chan error, 1)
	tt.observe = func(e app.Event) {
		if e.Kind == app.JobDone {
			committed <- e.Err
		}
	}
	tt.Frame()
	if err := tt.Click("config.scm"); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	tt.Frame()
	if err := tt.Click(locales.GitStage()); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	tt.Frame()
	if err := tt.Click(locales.ActionCommit()); err != nil {
		t.Fatal(err)
	}
	tt.Frame()
	if !s.git.commitOpen.Get() {
		t.Fatal("提交对话框没有打开")
	}
	if !tt.HasText("提交仅记录到 Git 版本库") {
		t.Fatalf("提交框缺少保存与生效的语义说明: %v", tt.Texts())
	}
	tt.Type("enter 提交")
	tt.Key(0, ui.KeyEnter)
	core.WaitIdle()
	tt.Frame()
	if s.git.commitOpen.Get() {
		t.Fatal("Enter 没有提交")
	}
	if err := <-committed; err != nil {
		t.Fatal(err)
	}
	out, err := exec.Command("git", "-C", root, "log", "-1", "--pretty=%s").Output()
	if err != nil || strings.TrimSpace(string(out)) != "enter 提交" {
		t.Fatalf("提交信息没写进版本库: %q %v", out, err)
	}
}

// TestGitDiffErrorBannerRetry 钉住 diff 的边缘态：读失败是一张可重试的横幅，
// 而不是一行只能看的错误文字。
func TestGitDiffErrorBannerRetry(t *testing.T) {
	core, s, tt, _, _ := setupGitWorkspace(t)
	defer core.WaitIdle()
	tt.Frame()
	if err := tt.Click("config.scm"); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	tt.Frame()
	s.git.textsErr = errors.New("blob 读取失败")
	s.git.touch()
	tt.Frame()
	if !tt.HasText("读取文件差异失败") || !tt.HasText("重试") {
		t.Fatalf("读失败应给可重试的横幅: %v", tt.Texts())
	}
	if err := tt.Click("重试"); err != nil {
		t.Fatalf("click retry: %v", err)
	}
	core.WaitIdle()
	tt.Frame()
	if s.git.textsErr != nil {
		t.Fatalf("重试后应重新加载: %v", s.git.textsErr)
	}
	if tt.HasText("读取文件差异失败") {
		t.Fatal("重试成功后横幅应消失")
	}
}

// TestGitCleanRowWithCheck 干净工作区给带对勾的卡片：说明文字在，且页面里
// 不再只有干瘪的一行灰字。
func TestGitCleanRowWithCheck(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	tt := ui.NewTester(sh.gitCleanRow, 420, 120)
	tt.Frame()
	if !tt.HasText(locales.GitClean()) {
		t.Fatalf("干净态缺少说明文字: %v", tt.Texts())
	}
}

// TestSnippetDialogCtrlSApplies 钉住片段对话框的键盘路径：焦点在编辑器里
// 时 Ctrl+S 同样走应用（编辑器自己的键位表不认这个组合）。
func TestSnippetDialogCtrlSApplies(t *testing.T) {
	sh := New(fakeSource{})
	sh.config.snippetTitle = "终端集合"
	sh.config.snippetText = "(define %terminal-packages\n  (list kitty))\n"
	sh.config.snippetOpen.Set(true)
	tt := ui.NewTester(sh.snippetDialog, 760, 620)
	tt.Frame()
	if !tt.HasText("Ctrl+S") || !tt.HasText("Ctrl+Shift+F") {
		t.Fatalf("片段对话框缺少快捷键提示: %v", tt.Texts())
	}
	// 点进编辑器给焦点：编辑器在面板底部，高度收满。
	tt.ClickAt(ui.Point{X: 380, Y: 420})
	tt.Key(ui.Ctrl, ui.KeyS)
	tt.Frame()
	if got := sh.config.snippetErr.Get(); got != locales.SnippetNoSource() {
		t.Fatalf("Ctrl+S 没有触发应用: %q", got)
	}
	if !sh.config.snippetOpen.Get() {
		t.Fatal("应用失败时对话框应留在原地")
	}
}
