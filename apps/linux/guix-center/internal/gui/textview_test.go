// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// TestLogSyncAppends 同一作业的行流只追加新增行，缓冲不重建：
// 编辑器的滚动与排版状态因此保留。
func TestLogSyncAppends(t *testing.T) {
	v := newLogView()
	v.syncLines("j1", []string{"one", "two"})
	if got := v.lines; got != 2 {
		t.Fatalf("lines = %d, want 2", got)
	}
	first := v.state.Buffer.Version()
	v.syncLines("j1", []string{"one", "two", "three"})
	if got := v.lines; got != 3 {
		t.Fatalf("lines = %d, want 3", got)
	}
	if v.state.Buffer.Line(0) != "one" || v.state.Buffer.Line(2) != "three" {
		t.Fatalf("buffer = %q", v.state.Buffer.String())
	}
	v.syncLines("j1", []string{"one", "two", "three"})
	if v.state.Buffer.Version() == first {
		t.Fatal("追加后版本应前进")
	}
}

// TestLogSyncResetOnTruncation 行流头部被截断（变短）时整体重建，
// 缓冲与行流保持同一份内容，不留截断前的旧行。
func TestLogSyncResetOnTruncation(t *testing.T) {
	v := newLogView()
	lines := make([]string, 0, 10)
	for i := 0; i < 10; i++ {
		lines = append(lines, strings.Repeat("x", 1)+string(rune('a'+i)))
	}
	v.syncLines("j1", lines)
	v.syncLines("j1", lines[4:]) // 头部丢了四行
	if got := v.state.Buffer.String(); got != strings.Join(lines[4:], "\n")+"\n" {
		t.Fatalf("截断后缓冲应是行流本身，得 %q", got)
	}
	if v.lines != 6 {
		t.Fatalf("lines = %d, want 6", v.lines)
	}
}

// TestLogSyncJobSwitch 换作业时缓冲换成新作业的行流。
func TestLogSyncJobSwitch(t *testing.T) {
	v := newLogView()
	v.syncLines("j1", []string{"old job"})
	v.syncLines("j2", []string{"new job"})
	if got := v.state.Buffer.String(); got != "new job\n" {
		t.Fatalf("换作业后缓冲 = %q", got)
	}
}

// TestLogPanelRendersLines 作业面板把行流写进日志视图并渲染编辑器。
// 沙箱没有字体服务，编辑器内的文本不进 Tester.Texts，断言落在状态
// 层：缓冲内容、追加增量与跟随末尾。
func TestLogPanelRendersLines(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh.jobOpen = true
	job := &JobLine{ID: "j1", Title: "check", State: "running",
		Lines: []string{"Updating channel 'guix' from Git repository", "done"}}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel(job)
		})
	}, 900, 400)
	if !tt.HasText("check") {
		t.Fatalf("面板标题没渲染: %v", tt.Texts())
	}
	if sh.logs == nil {
		t.Fatal("日志视图没有构造")
	}
	if got := sh.logs.state.Buffer.String(); got != "Updating channel 'guix' from Git repository\ndone\n" {
		t.Fatalf("缓冲 = %q", got)
	}
	if !sh.logs.atTail {
		t.Fatal("应处于跟随末尾状态")
	}
	// 再推一行，走追加路径而不是重建。
	ver := sh.logs.state.Buffer.Version()
	job.Lines = append(job.Lines, "exit 0")
	tt.Frame()
	if got := sh.logs.state.Buffer.String(); got != "Updating channel 'guix' from Git repository\ndone\nexit 0\n" {
		t.Fatalf("追加后缓冲 = %q", got)
	}
	if sh.logs.state.Buffer.Version() == ver {
		t.Fatal("追加应前进缓冲版本")
	}
}

// logProbe 把日志视图渲染在一个 220 高的框里，返回测试器与行流：滚轮要
// 落在日志区域内才能滚。
func logProbe(t *testing.T, n int) (*ui.Tester, *logView, []string) {
	t.Helper()
	v := newLogView()
	lines := make([]string, n)
	for i := range lines {
		lines[i] = "line " + itoa(i)
	}
	v.syncJob(&JobLine{ID: "j", Title: "job", State: "running", Lines: lines})
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill)).Children(func() {
			ui.Box().Style(s.Width(s.Fill), s.Height(220), s.Padding(4, 12, 4, 20)).Children(func() {
				v.view().Style(s.Width(s.Fill), s.Height(s.Fill))
			})
		})
	}, 700, 400)
	return tt, v, lines
}

// TestLogScrollUpStays 用户往上滚之后不被钉回末尾：一格滚轮约 15 DIP，
// 旧实现把「离末尾不到 24 DIP」当作仍在末尾，当场回弹，日志翻不上去。
func TestLogScrollUpStays(t *testing.T) {
	tt, v, _ := logProbe(t, 60)
	end := v.state.ScrollY()
	if end <= 0 || !v.atTail {
		t.Fatalf("首帧应钉在末尾：scroll=%v atTail=%v", end, v.atTail)
	}
	tt.Wheel(350, 110, 0, -15)
	tt.Frame()
	if v.state.ScrollY() >= end {
		t.Fatalf("滚轮上滚被钉回末尾：scroll=%v end=%v", v.state.ScrollY(), end)
	}
	if v.atTail {
		t.Fatal("上滚后仍在跟随末尾")
	}
	// 再滚一格继续往上，不会被拉回。
	before := v.state.ScrollY()
	tt.Wheel(350, 110, 0, -15)
	tt.Frame()
	if v.state.ScrollY() >= before {
		t.Fatalf("第二次上滚没有前进：scroll=%v before=%v", v.state.ScrollY(), before)
	}
	// 拖滚动条（精确滚动）同样不被夹回。
	before = v.state.ScrollY()
	tt.Scroll(350, 110, 0, -100)
	tt.Frame()
	if v.state.ScrollY() != before-100 {
		t.Fatalf("精确滚动被改动：scroll=%v before=%v", v.state.ScrollY(), before)
	}
}

// TestLogScrollUpSurvivesAppend 作业继续输出时，上滚看热内容不被拖回
// 末尾；滚回末尾后恢复跟随。
func TestLogScrollUpSurvivesAppend(t *testing.T) {
	tt, v, lines := logProbe(t, 60)
	tt.Wheel(350, 110, 0, -15)
	tt.Frame()
	held := v.state.ScrollY()
	if v.atTail {
		t.Fatal("上滚后仍在跟随")
	}
	// 作业又输出三行：位置不动。
	lines = append(lines, "more 1", "more 2", "more 3")
	v.syncJob(&JobLine{ID: "j", Title: "job", State: "running", Lines: lines})
	tt.Frame()
	if v.state.ScrollY() != held {
		t.Fatalf("追加行拖动了阅读位置：scroll=%v held=%v", v.state.ScrollY(), held)
	}
	// 滚回末尾：恢复跟随，下一行到来继续跟到底。
	tt.Scroll(350, 110, 0, 1e6)
	tt.Frame()
	if !v.atTail {
		t.Fatal("滚回末尾后没有恢复跟随")
	}
	lines = append(lines, "more 4")
	v.syncJob(&JobLine{ID: "j", Title: "job", State: "running", Lines: lines})
	tt.Frame()
	end := v.scrollEnd()
	if v.state.ScrollY() < end-0.5 {
		t.Fatalf("跟随时没有落到新末尾：scroll=%v end=%v", v.state.ScrollY(), end)
	}
}

// TestLogPanelCollapses 收起日志时编辑器不渲染，行流状态保留在视图
// 里，展开后原样回来。
func TestLogPanelCollapses(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	job := &JobLine{ID: "j1", Title: "check", State: "done", Lines: []string{"some output"}}
	open := true
	tt := ui.NewTester(func() {
		sh.jobOpen = open
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel(job)
		})
	}, 900, 400)
	if sh.logs == nil || sh.logs.lines != 1 {
		t.Fatalf("初始同步不对: %+v", sh.logs)
	}
	open = false
	tt.Frame()
	if sh.logs.lines != 1 {
		t.Fatalf("收起后行流状态被丢: %d", sh.logs.lines)
	}
	open = true
	tt.Frame()
	if got := sh.logs.state.Buffer.String(); got != "some output\n" {
		t.Fatalf("再展开缓冲 = %q", got)
	}
}

// TestSnippetDialogEditsBuffer 片段对话框的文本权威在编辑器缓冲里：
// 打开时以 snippetText 为初值，「应用」读回的是编辑后的缓冲内容。
func TestSnippetDialogEditsBuffer(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh.config.snippetOpen = true
	sh.config.snippetColl = "c#%x"
	sh.config.snippetTitle = "x-service"
	sh.config.snippetText = "(define-public %x 1)"
	tt := ui.NewTester(func() {
		sh.snippetDialog()
	}, 900, 700)
	if sh.config.snippetEd == nil {
		t.Fatal("编辑器没有构造")
	}
	if got := sh.snippetDraft(); got != "(define-public %x 1)" {
		t.Fatalf("初值 = %q", got)
	}
	// 用户编辑的等价路径：缓冲变了，读回跟着变。
	sh.config.snippetEd.Buffer.Set("(define-public %x 2)")
	tt.Frame()
	if got := sh.snippetDraft(); got != "(define-public %x 2)" {
		t.Fatalf("编辑后读回 = %q", got)
	}
	// 关闭对话框丢弃编辑器，重开时重新取 snippetText。
	sh.config.snippetOpen = false
	tt.Frame()
	if sh.config.snippetEd != nil {
		t.Fatal("关闭后编辑器应丢弃")
	}
	_ = tt
}

// TestFormatSnippetInEditor 「格式化」作用于编辑器缓冲而不是旧文本字段：
// 规整后的文本读得回来。
func TestFormatSnippetInEditor(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh.config.snippetOpen = true
	sh.config.snippetText = "(define-public %x\n1)"
	tt := ui.NewTester(func() {
		sh.snippetDialog()
	}, 900, 700)
	_ = tt
	sh.formatSnippetDraft()
	if sh.config.snippetErr != "" {
		t.Fatalf("格式化报错: %s", sh.config.snippetErr)
	}
	if got := sh.snippetDraft(); !strings.Contains(got, "%x") {
		t.Fatalf("格式化后文本 = %q", got)
	}
	if got := sh.config.snippetEd.Buffer.String(); !strings.HasSuffix(got, ")") {
		t.Fatalf("缓冲 = %q", got)
	}
}

// TestPreviewViewRenders 形状无法解析时的原文预览走统一只读预览：
// 高亮编辑器的文本出现在帧里。
func TestPreviewViewRenders(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	col := Collection{ID: "c#%x", Title: "x"}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(700)).Children(func() {
			sh.serviceRawConfig(col, "无法解析", "(service x-service-type)")
		})
	}, 740, 300)
	if !tt.HasText("无法解析") {
		t.Fatalf("说明文字没渲染: %v", tt.Texts())
	}
	if sh.config.previews[col.ID] == nil {
		t.Fatal("预览状态没有构造")
	}
}

// TestNewCodeEditorDefaults 统一构造器的预设是契约：行号开、单行横滚
// （不换行）、滚动条常驻、Scheme 语言挂上。调用点不调这些项，这里
// 挡住回归。
func TestNewCodeEditorDefaults(t *testing.T) {
	ed := newCodeEditor("(define x 1)")
	if ed.LineNumbers != 0 { // LineNumbersOn 是零值
		t.Fatal("行号应开")
	}
	if ed.SoftWrap {
		t.Fatal("应单行显示不软换行")
	}
	if !ed.KeepScrollbars {
		t.Fatal("滚动条应常驻，横向滚动的可见性靠它")
	}
	if ed.Buffer.Language() == nil || ed.Buffer.Language().Name != "Scheme" {
		t.Fatal("Scheme 语言应挂上")
	}
}

func TestSchemeFieldCommitKeys(t *testing.T) {
	var sh Shell
	value := "one\ntwo"
	editable := true
	var writes []string
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.schemeValueEditor("field", value, editable, func(v string) { writes = append(writes, v) })
		})
	}, 500, 200)
	tt.ClickAt(150, 10)
	tt.Key(0, ui.KeyEnter)
	tt.Type("more")
	draft := sh.config.schemeDrafts["field"].multi.Buffer.String()
	if !strings.Contains(draft, "more") || strings.Count(draft, "\n") != 2 || len(writes) != 0 {
		t.Fatalf("ordinary input = %q, writes %v", draft, writes)
	}
	tt.Key(ui.Ctrl, ui.KeyEnter)
	if len(writes) != 1 || writes[0] != draft || sh.config.schemeDrafts["field"].multi.Buffer.String() != draft {
		t.Fatalf("Ctrl+Enter changed the draft or saved the wrong text: %v", writes)
	}
	editable = false
	tt.Frame()
	tt.Key(ui.Ctrl, ui.KeyEnter)
	if len(writes) != 1 {
		t.Fatal("read-only field submitted")
	}
	value = "reloaded"
	editable = true
	tt.Frame()
	tt.ClickAt(150, 12)
	tt.Type("!")
	tt.Key(0, ui.KeyEnter)
	if len(writes) != 2 || !strings.Contains(writes[1], "reloaded") || !strings.Contains(writes[1], "!") {
		t.Fatalf("single line after reload = %v", writes)
	}
}

func TestSchemeEditorsPreserveSourceLineEndings(t *testing.T) {
	const source = "(list\r\n  a\n  b\r\n  c)"
	sh := &Shell{config: defaultConfigState()}
	sh.config.snippetText = source
	sh.snippetEditor()
	if got := sh.snippetDraft(); got != source {
		t.Errorf("untouched snippet = %q", got)
	}
	var writes []string
	tt := ui.NewTester(func() {
		sh.schemeValueEditor("field", source, true, func(v string) { writes = append(writes, v) })
	}, 600, 240)
	tt.ClickAt(70, 10)
	tt.Key(ui.Ctrl, ui.KeyEnter)
	if len(writes) != 0 {
		t.Errorf("untouched field was written: %q", writes)
	}
	tt.Type("x")
	tt.Key(ui.Ctrl, ui.KeyEnter)
	if len(writes) == 0 || !strings.Contains(writes[len(writes)-1], "x") || strings.Count(writes[len(writes)-1], "\r\n") != 2 {
		t.Errorf("edited field lost original endings: %q", writes)
	}
}
