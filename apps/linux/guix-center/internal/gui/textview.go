// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"
	"unicode/utf8"

	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/locales"
)

// 本文件是全部多行文本展示与编辑的唯一出处：代码编辑、git/配置对比、
// 作业日志都走这里的构造器，禁止在别处手工拼等宽文本行（ui.Text 排
// 版 + ui.Scroll 的旧日志面板就是这么长出 [K 残片与不齐换行的）。
//
// 多行文本的构造入口：
//
//	newCodeEditor(text)      编辑一个 Scheme 文本：高亮、行号、单行横滚
//	newPlainPreview(text)    只读纯文本与 Git 补丁
//	newSourcePreview(text)   只读原文预览：高亮、无行号、单行横滚
//	newLogView()             只读日志流：软换行、无行号、跟随末尾
//	diffStateFor(old, new)   git/配置对比：高亮、行号、单行横滚
//
// 行号与否、换行、字体都是这里的预设，调用点不得自行调整；需要新形态
// 时在这里加构造器，而不是在调用点拼新控件。除日志外一律单行显示加
// 横向滚动：软换行把 Scheme 的缩进结构换碎，源码可读性靠的是原样缩进。
// 日志是阅读场景，长行横滚体验差，保留软换行。

// newCodeEditor 构造编辑一个 Scheme 文本的编辑器：语法高亮、绝对行号、
// 单行显示加横向滚动（不换行）。缓冲归调用方持有（保存时读回、格式化
// 时整体替换）。
func newCodeEditor(text string) *editor.State {
	buf := editor.NewBuffer(text)
	buf.SetLanguage(schemeLanguage())
	return &editor.State{
		Buffer:         buf,
		LineNumbers:    editor.LineNumbersOn,
		KeepScrollbars: true,
	}
}

// editorSource reads the bytes for saving. Buffer.String presents every
// line break as LF for display, while WriteTo retains individual endings.
func editorSource(st *editor.State) string {
	var text strings.Builder
	_, _ = st.Buffer.WriteTo(&text)
	return text.String()
}

// newSourcePreview 构造一段配置原文的只读预览：Scheme 高亮、无行号、
// 单行显示加横向滚动、无折叠与缩进参考线，随外层给定的高度自滚动。
// 用于形状无法解析时展示原文（serviceRawConfig）；不是编辑入口，编辑
// 走片段对话框。
func newSourcePreview(text string) *editor.State {
	state := newPlainPreview(text)
	state.Buffer.SetLanguage(schemeLanguage())
	return state
}

func newPlainPreview(text string) *editor.State {
	return &editor.State{
		Buffer:          editor.NewBuffer(text),
		ReadOnly:        true,
		LineNumbers:     editor.LineNumbersOff,
		KeepScrollbars:  true,
		NoActiveLine:    true,
		NoScrollPastEnd: true,
		NoFolding:       true,
		NoIndentGuides:  true,
	}
}

// diffStateFor 为 Git 和配置对比构造相同的双栏编辑器。
func diffStateFor(oldText, newText string) *editor.DiffState {
	old, next := editor.NewBuffer(oldText), editor.NewBuffer(newText)
	lang := schemeLanguage()
	old.SetLanguage(lang)
	next.SetLanguage(lang)
	return &editor.DiffState{Old: old, New: next, KeepScrollbars: true}
}

// 字段草稿跟随模型原值。切换页面保留输入，重载到新值时重建缓冲。
type schemeDraft struct {
	source string
	single string
	multi  *editor.State
}

func (s *Shell) schemeValueEditor(c *ui.Context, key, value string, editable bool, commit func(string)) {
	if s.config.schemeDrafts == nil {
		s.config.schemeDrafts = make(map[string]*schemeDraft)
	}
	draft := s.config.schemeDrafts[key]
	if draft == nil || draft.source != value {
		draft = &schemeDraft{source: value}
		if strings.ContainsAny(value, "\r\n") {
			draft.multi = newCodeEditor(value)
		} else {
			draft.single = value
		}
		s.config.schemeDrafts[key] = draft
	}
	if draft.multi == nil {
		input := ui.TextInput(c.Key(key), &draft.single).FillWidth().Grow(1).MinWidth(0).Disabled(!editable)
		if editable && input.Submitted() && draft.single != value {
			commit(draft.single)
		}
		return
	}
	st := draft.multi
	st.ReadOnly = !editable
	st.OnInput = func(ev ui.InputEvent) bool {
		if ev.Kind != ui.InputKeyDown || ev.Mods != ui.Ctrl || ev.Key != ui.KeyEnter {
			return false
		}
		if text := editorSource(st); editable && value != text {
			commit(text)
		}
		return true
	}
	ui.Column(c).Key(key).FillWidth().Grow(1).MinWidth(0).Gap(2).Children(func() {
		height := float32(min(st.Buffer.LineCount(), 12)*20 + 12)
		editor.View(c, st).FillWidth().Height(height).Disabled(!editable)
		ui.Text(c, locales.HintCtrlEnterCommit()).FontSize(11).TextColor(c.Theme().TextMuted)
	})
}

// commentEditor 编辑纯文本条目说明。Ctrl+Enter 提交，普通 Enter 插入换行。
func commentEditor(c *ui.Context, draft *string) bool {
	area := ui.TextArea(c, draft).FillWidth().Lines(3, 12)
	area.KeyShortcuts(ui.Ctrl, ui.KeyEnter)
	return area.Shortcut(ui.Ctrl, ui.KeyEnter)
}

// docBodyEditor 是集合文档正文的行内编辑控件：软换行、随内容长高的
// 多行文本。fresh 表示进入编辑的第一帧，这一帧交焦点并把光标移到末尾，
// 用户双击后可以直接接着写。Ctrl+Enter 提交，Escape 放弃。
func docBodyEditor(c *ui.Context, value *string, placeholder string, size float32, fresh bool) (changed, submitted, cancelled bool) {
	base := ui.TextAreaBase(c, value).FillWidth().Lines(1, 12).FontSize(size)
	area := editFrame(c, base)
	area.TextColor(c.Theme().TextMuted).Placeholder(placeholder)
	if fresh {
		end := utf8.RuneCountInString(*value)
		area.Focus()
		area.SetTextSelection(end, end)
	}
	changed = area.Changed()
	submitted = area.Shortcut(ui.Ctrl, ui.KeyEnter)
	area.KeyShortcuts(ui.Ctrl, ui.KeyEnter)
	cancelled = area.Shortcut(0, ui.KeyEscape)
	ui.Text(c, locales.HintCtrlEnterCommit()).FontSize(11).TextColor(c.Theme().TextMuted)
	return
}

// logView 是作业日志的展示状态：一个只读编辑器，内容由 syncLines 按
// 作业的行流增量追加。与面板逐行重建文本不同，编辑器只排版可见行，
// 且滚动位置在行被截断时不乱跳。
type logView struct {
	state   *editor.State
	job     string // 行流所属的作业；空串表示还没接过任何作业
	lines   int    // 缓冲里行流的行数（不含行尾空行）
	atTail  bool   // 上一次渲染时滚动停在末尾
	started bool   // state 已在框架里渲染过（滚动值可信）
}

// newLogView 构造日志视图：只读、软换行、无行号、不越底滚动。
func newLogView() *logView {
	return &logView{state: &editor.State{
		Buffer:          editor.NewBuffer(""),
		ReadOnly:        true,
		SoftWrap:        true,
		LineNumbers:     editor.LineNumbersOff,
		NoActiveLine:    true,
		NoScrollPastEnd: true,
		NoFolding:       true,
		NoIndentGuides:  true,
	}}
}

// syncLines 把作业的行流写进缓冲：同一份行流只追加新增的行；换作业
// 或行流变短（头部被截断，行数有上限）时整体重建。缓冲保留被截断
// 前的行没有语义收益（磁盘日志才是全量），重建保证所见即行流本身。
func (v *logView) syncLines(id string, lines []string) {
	if v.job != id || v.lines > len(lines) {
		v.reset(id, lines)
		return
	}
	if len(lines) == v.lines {
		return
	}
	buf := v.state.Buffer
	text := strings.Join(lines[v.lines:], "\n") + "\n"
	if v.lines == 0 {
		buf.Set(text)
	} else {
		buf.Edit(editor.Edit{Start: buf.Len(), End: buf.Len(), Text: text})
	}
	v.lines = len(lines)
}

// reset 丢弃缓冲重建：换作业，或行流头部被截断导致对不齐。
func (v *logView) reset(id string, lines []string) {
	v.job = id
	v.lines = len(lines)
	text := ""
	if len(lines) > 0 {
		text = strings.Join(lines, "\n") + "\n"
	}
	if v.state.Buffer == nil {
		v.state.Buffer = editor.NewBuffer(text)
	} else {
		v.state.Buffer.Set(text)
	}
	v.atTail = true
}

// view 渲染日志视图：渲染前把滚动钉到末尾（用户在末尾附近时），
// 渲染后记住已渲染。编辑器自滚动，高度由外层容器给定。
func (v *logView) view(c *ui.Context) ui.Element {
	v.follow()
	v.started = true
	return editor.View(c, v.state)
}

// syncJob 把作业面板展示的作业写进日志视图。无作业时清空。
func (v *logView) syncJob(job *JobLine) {
	if job == nil {
		v.reset("", nil)
		return
	}
	v.syncLines(jobKey(job), job.Lines)
}

// jobKey 用 App 分配的作业 ID 区分并发日志流。页面本地动作以标题标识。
func jobKey(job *JobLine) string {
	if job.ID != "" {
		return job.ID
	}
	return "title:" + job.Title
}

// follow 把滚动钉在末尾：渲染前滚动值还不可信（未渲染过）或用户本就
// 在末尾时才跟随；用户向上翻过后不打扰，翻回末尾（一行高的容差内）
// 恢复跟随。
func (v *logView) follow() {
	st := v.state
	if st.Buffer == nil {
		return
	}
	if !v.started {
		v.scrollToEnd()
		v.atTail = true
		return
	}
	contentEnd := st.LineTop(st.Buffer.LineCount()) + 24
	maxScroll := contentEnd - st.ViewportHeight()
	if maxScroll < 0 {
		maxScroll = 0
	}
	if v.atTail || maxScroll-st.ScrollY() <= 24 {
		v.scrollToEnd()
		v.atTail = true
		return
	}
	v.atTail = false
}

// scrollToEnd 用 SetScrollY 直接钉到内容末尾；ScrollTo 行滚动会把行
// 放在视口中间而不是贴底。
func (v *logView) scrollToEnd() {
	st := v.state
	end := st.LineTop(st.Buffer.LineCount()) + 24
	if h := st.ViewportHeight(); h > 0 {
		end -= h
	}
	if end < 0 {
		end = 0
	}
	st.SetScrollY(end)
}

// previewRowsHeight is about six lines of Scheme source.
const previewRowsHeight = 120

// sourcePreview retains editor state across frames until the underlying bytes change.
func (s *Shell) sourcePreview(c *ui.Context, key, raw string) {
	p := paletteOf(c)
	if s.config.previews == nil {
		s.config.previews = map[string]*editor.State{}
		s.config.previewRaw = map[string]string{}
	}
	if s.config.previews[key] == nil || s.config.previewRaw[key] != raw {
		s.config.previews[key] = newSourcePreview(raw)
		s.config.previewRaw[key] = raw
	}
	ui.Box(c).FillWidth().Padding(8).Radius(controlRadius).Background(p.SurfaceContainerLow).Children(func() {
		editor.View(c, s.config.previews[key]).FillWidth().Height(previewRowsHeight)
	})
}
