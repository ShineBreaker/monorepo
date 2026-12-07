// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"
	"unicode/utf8"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/locales"
)

// 横向滚动：软换行把 Scheme 的缩进结构换碎，源码可读性靠的是原样缩进。
// 日志是阅读场景，长行横滚体验差，保留软换行。

// monoFont 为代码编辑器与查看器的统一字体：系统默认等宽放大到 15pt。
// 零值是 13pt，按终端语义调的编辑器在桌面比例下偏小。
var monoFont = editor.Font{Size: 15}

// newCodeEditor 构造编辑一个 Scheme 文本的编辑器：语法高亮、绝对行号、
// 单行显示加横向滚动（不换行）。缓冲归调用方持有（保存时读回、格式化
// 时整体替换）。编辑器是长寿控件：State 在持有方构造一次，View 挂载一次，
// 之后经 Buffer/Refresh 更新，不在渲染体里重建。
func newCodeEditor(text string) *editor.State {
	buf := editor.NewBuffer(text)
	buf.SetLanguage(schemeLanguage())
	return &editor.State{
		Buffer:         buf,
		Font:           monoFont,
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
		Font:            monoFont,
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

// schemeDraft 字段草稿跟随模型原值。切换页面保留输入，重载到新值时重建缓冲。
// single 是单行草稿的信号（1.0 的 TextInput 走信号）；multi 是多行的 editor 状态。
type schemeDraft struct {
	source string
	single *ui.Signal[string]
	multi  *editor.State
}

// schemeValueEditor 挂载配置项的值编辑控件：单行值用 TextInput（Enter 提交），
// 多行值用代码编辑器（Ctrl+Enter 提交）。调用方必须处在随数据重建的 Dynamic/For
// 行内：草稿 source 与模型值不一致时重建控件，这正是 0.11 逐帧比对的语义在
// 保留模式下的落点。commit 在控件自己的提交事件里触发。
func (s *Shell) schemeValueEditor(key, value string, editable bool, commit func(string)) {
	if s.config.schemeDrafts == nil {
		s.config.schemeDrafts = make(map[string]*schemeDraft)
	}
	draft := s.config.schemeDrafts[key]
	if draft == nil || draft.source != value {
		draft = &schemeDraft{source: value}
		if strings.ContainsAny(value, "\r\n") {
			draft.multi = newCodeEditor(value)
		} else {
			draft.single = ui.NewSignal(value)
		}
		s.config.schemeDrafts[key] = draft
	}
	if draft.multi == nil {
		input := ui.TextInput(draft.single).
			Style(style.Width(style.Fill), style.Grow(1), style.MinWidth(0)).
			Disabled(!editable).
			Key(key)
		if editable {
			input.OnSubmit(func() {
				if v := draft.single.Peek(); v != value {
					commit(v)
				}
			})
		}
		return
	}
	st := draft.multi
	st.ReadOnly = !editable
	height := float32(min(st.Buffer.LineCount(), 12)*20 + 12)
	col := ui.Column().Style(
		style.Width(style.Fill), style.Grow(1), style.MinWidth(0), style.Gap(2),
	).Key(key)
	col.Children(func() {
		editor.View(st).Style(style.Width(style.Fill), style.Height(height)).Disabled(!editable)
		ui.Text(locales.HintCtrlEnterCommit()).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
	})
	if editable {
		col.OnShortcut(ui.Ctrl, ui.KeyEnter, func() {
			// OnKey 先于元素自身按键处理，返回 true 吃掉事件：
			// Ctrl+Enter 不会落进编辑器变成换行。
			if text := editorSource(st); text != value {
				commit(text)
			}
		})
	}
}

// commentEditor 编辑纯文本条目说明。Ctrl+Enter 提交，普通 Enter 插入换行。
// 返回值语义在 1.0 消失，改为 onSubmit 回调。
func commentEditor(draft *ui.Signal[string], onSubmit func()) ui.Element {
	area := ui.TextArea(draft).Style(style.Width(style.Fill)).Lines(3, 12)
	area.KeyShortcuts(ui.Ctrl, ui.KeyEnter)
	area.OnShortcut(ui.Ctrl, ui.KeyEnter, onSubmit)
	return area
}

// docBodyEditor 是集合文档正文的行内编辑控件：软换行显示、随内容长高。
// fresh 表示进入编辑的首次挂载，这一次交焦点并把光标移到末尾，用户双击后
// 可以直接接着写。正文在文件里只有一行，Enter 提交而不是插入换行；
// Escape 放弃。onSubmit/onEscape 在按键时触发，文本从 value 信号读取。
func docBodyEditor(value *ui.Signal[string], placeholder string, size float32, fresh bool, onSubmit func(string), onEscape func()) ui.Element {
	base := ui.TextArea(value).Lines(1, 12).Style(style.Width(style.Fill), style.FontSize(size))
	base.Placeholder(placeholder).Style(style.TextColor(style.Palette.TextMuted))
	if fresh {
		end := utf8.RuneCountInString(value.Peek())
		base.AutoFocus()
		base.SetTextSelection(end, end)
	}
	base.OnTextKey(func(k ui.TextKey) bool {
		if k.Key == ui.KeyEnter && k.Mods == 0 {
			onSubmit(k.Text())
			return true
		}
		if k.Key == ui.KeyEscape {
			onEscape()
			return true
		}
		return false
	})
	return editFrame(base)
}


// ---------- 日志查看器（作业流式输出） ----------

// logView 是作业日志的等宽查看器。内容流式追加时跟随滚动：用户向上滚离尾部后
// 不再强拉，回到尾部恢复跟随。内部用 editor 的只读状态承载。
// 1.0 的编辑器内容在 Buffer，同步=buf.Set 加 Refresh，由 view() 里的 Effect 驱动。
type logView struct {
	st     *editor.State
	atTail bool
	jobID  string
	len    int
}

func newLogView() *logView {
	st := &editor.State{Buffer: editor.NewBuffer(""), SoftWrap: true, ReadOnly: true}
	st.Font = monoFont
	lv := &logView{st: st, atTail: true}
	st.OnInput = func(ev editor.InputEvent) bool {
		if ev.Kind == editor.InputScroll && ev.DY < 0 {
			lv.atTail = false
		}
		return false
	}
	return lv
}

// syncJob 把 job 的行序列写进缓冲。同一份内容只写一次（len 前缀判定）；
// 换作业时清缓冲从头来。日志行只增不减，与 0.11 一致。
func (l *logView) syncJob(job *JobLine) {
	if job == nil {
		return
	}
	if job.ID != l.jobID {
		l.jobID = job.ID
		l.len = 0
		l.atTail = true
		l.st.Buffer.Set("")
	}
	if len(job.Lines) == l.len {
		return
	}
	l.len = len(job.Lines)
	l.st.Buffer.Set(strings.Join(job.Lines, "\n") + "\n")
	if l.atTail {
		l.scrollToEnd()
	}
	l.st.Refresh()
}

func (l *logView) scrollToEnd() {
	lines := l.st.Buffer.LineCount()
	if lines > 0 {
		l.st.SetScrollY(l.st.LineTop(lines))
	}
}

// view 挂载日志编辑器，并用 Effect 把作业行的增长同步进缓冲。
// Effect 跟踪 srcRev：事件循环 OnEvent 在窗口线程 bump 它，行追加、状态翻转
// 都经这条链进编辑器，渲染体不做任何每帧工作。
func (s *Shell) viewLogFor(job *JobLine) ui.Element {
	if s.logs == nil {
		s.logs = newLogView()
	}
	lv := s.logs
	return ui.Box().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Effect(func() {
			_ = s.srcRev.Get()
			ui.Untrack(func() struct{} {
				lv.syncJob(job)
				return struct{}{}
			})
		})
		editor.View(lv.st).Style(style.Width(style.Fill), style.Height(style.Fill))
	})
}

// ---------- git diff 查看器 ----------

// commitDiffKey 给文件页对比区一个稳定的 key：切提交时重挂载 diff 查看器。
func commitDiffKey(commitID string) string {
	return "diff/" + commitID
}

// commitDiffView 构建一次提交的并排 diff 查看器。布局随初始宽度定，
// 窄于 760 时 unified；宽窄变化后的重建由行级 Dynamic 负责。用户拖动
// 分隔条改变 SplitPercent，经 OnView 写回普通字段（非信号，不驱动界面）。
func commitDiffView(s *Shell, commitID string, width float32) ui.Element {
	st, ok := s.git.commitDiffs[commitID]
	if !ok || st == nil {
		return ui.Text(locales.DiffNotLoaded()).Style(style.TextColor(style.Palette.TextMuted))
	}
	d := diffStateFor(st.OldText, st.NewText)
	d.Inline = editor.DiffInlineWord
	d.Indicators = editor.DiffBars
	d.ContextLines = 3
	if width < 760 {
		d.Layout = editor.DiffUnified
	} else {
		d.Layout = editor.DiffSplit
		if s.git.splitPct > 0 && s.git.splitPct < 100 {
			d.SplitPercent = s.git.splitPct
		}
	}
	d.OnView = func() {
		if d.SplitPercent != s.git.splitPct {
			s.git.splitPct = d.SplitPercent
		}
	}
	return editor.DiffView(d).Style(style.Width(style.Fill)).Key(commitDiffKey(commitID))
}

// ---------- 说明书注册对话框的原文预览 ----------

// previewRowsHeight 预览块的固定高度。
const previewRowsHeight = 180

// sourcePreviewBox 给说明书注册对话框的原文预览一个统一的容器。
func sourcePreviewBox(s *Shell, key string) ui.Element {
	return ui.Box().Style(
		style.Width(style.Fill),
		style.Padding(8),
		style.Radius(controlRadius),
		style.Background(palSurfaceContainerLow),
	).Children(func() {
		if st, ok := s.config.previews[key]; ok && st != nil {
			editor.View(st).Style(
				style.Width(style.Fill),
				style.Height(previewRowsHeight),
			)
		} else {
			ui.Text(locales.SourceLoading()).Style(style.TextColor(style.Palette.TextMuted))
		}
	})
}
