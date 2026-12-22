// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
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
var monoFont = editor.Font{Size: fontCode}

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

// newSemDetailPreview 构造语义变更摘要的只读查看器：结构化细节行的
// 首列是符号（+ 新增、- 删除、~ 变更、空格上下文），符号入文本保证
// 等宽对齐与选择复制；Scheme 高亮照旧，符号列被当成普通符号着色。
// 背景用卡片色半透叠底，查看器融进所在卡片，不呈突兀的深色块。
// 无行号、横向滚动、高度由调用方按行数封顶，
// 超出在块内自滚动，绝不像排版的 ui.Text 那样无界生长把差异编辑器
// 挤出栏外。符号用 ASCII：等宽字体的 dash 宽度不可靠。
func newSemDetailPreview(text string) *editor.State {
	state := newPlainPreview(text)
	state.Buffer.SetLanguage(schemeLanguage())
	state.Theme = &editor.Theme{Background: semDetailBg()}
	return state
}

// semDetailViewHeight 是语义摘要块的高度：内容少则贴内容，封顶六行，
// 更多行进块内滚动。
func semDetailViewHeight(lines int) float32 {
	if lines > 6 {
		lines = 6
	}
	return float32(lines)*20 + 12
}

// newFileViewer 构造文件页的全文件只读代码查看器：带行号、当前行高亮与
// Scheme 语法着色，支持按 1-based 行号精准滚动定位。
func newFileViewer(text string) *editor.State {
	return newRepoFileEditor("file.scm", text, true)
}

// newRepoFileEditor 构造仓库任意文本/脚本文件的查看器或编辑器：.scm 与 .lock
// 启用 Scheme 语法高亮，其余脚本/规则/配置文件走等宽纯文本；带行号与当前行高亮。
func newRepoFileEditor(path, text string, readOnly bool) *editor.State {
	buf := editor.NewBuffer(text)
	if strings.HasSuffix(path, ".scm") || strings.HasSuffix(path, ".lock") {
		buf.SetLanguage(schemeLanguage())
	}
	return &editor.State{
		Buffer:          buf,
		Font:            monoFont,
		ReadOnly:        readOnly,
		LineNumbers:     editor.LineNumbersOn,
		KeepScrollbars:  true,
		NoActiveLine:    false,
		NoScrollPastEnd: true,
	}
}

// newPlainTextEditor 构造无语法着色的可编辑等宽文本编辑器，供 plain-file 内嵌正文弹窗使用。
func newPlainTextEditor(text string) *editor.State {
	return &editor.State{
		Buffer:         editor.NewBuffer(text),
		Font:           monoFont,
		LineNumbers:    editor.LineNumbersOn,
		KeepScrollbars: true,
	}
}

// mountDialogEditor mounts an editor.View inside a DialogBase and moves focus
// off the editor before MyGo's editor detach cleanup runs on dialog close.
// Workaround for mygo v1.0.0-beta.11 where popLayer disposes l.owner (setting
// ed.c = nil) before setFocus fires ed.onFocus(false) -> ed.c.Post(...).
func mountDialogEditor(panel ui.Element, st *editor.State) ui.Element {
	el := editor.View(st).Style(style.Width(style.Fill), style.Height(style.Fill))
	ui.OnCleanup(func() {
		if st != nil && st.Focused() {
			panel.Focus(ui.FocusOptions{PreventScroll: true})
		}
	})
	return el
}

// scrollEditorToLine 把编辑器光标与视口滚动定位到 1-based 目标行，并选中
// 该行首以便在只读查看器里清晰标出落点。
func scrollEditorToLine(st *editor.State, line int) {
	if st == nil || st.Buffer == nil {
		return
	}
	total := st.Buffer.LineCount()
	if total <= 0 {
		return
	}
	if line < 1 {
		line = 1
	}
	if line > total {
		line = total
	}
	idx := line - 1
	st.GoTo(editor.Pos{Line: idx, Col: 0})
	st.ScrollTo(idx)
	st.Refresh()
}

// diffStateFor 为 Git 和配置对比构造相同的双栏编辑器。
func diffStateFor(oldText, newText string) *editor.DiffState {
	old, next := editor.NewBuffer(oldText), editor.NewBuffer(newText)
	lang := schemeLanguage()
	old.SetLanguage(lang)
	next.SetLanguage(lang)
	return &editor.DiffState{
		Old:             old,
		New:             next,
		KeepScrollbars:  true,
		RenderSeparator: renderDiffSeparator,
	}
}

// renderDiffSeparator 用 MD3E 胶囊条渲染 DiffView 折叠分隔栏，给展开/收起动作加弹簧按压与悬停反馈。
func renderDiffSeparator(sep ui.Element, ds *editor.DiffSeparator) {
	c := ui.Current()
	sep.Style(style.Padding(padControlY, padBadgeX), fadeMotion())
	bar := ui.Row().Style(
		style.Grow(1),
		style.Height(style.Fill),
		style.Align(style.Center),
		style.Gap(gapAtom),
		style.Padding(space0, padControlX),
		style.Radius(controlRadius),
		style.Background(fillTint),
	)
	bar.Children(func() {
		if ds.Lines == 0 {
			ui.Text(ds.Header).Style(
				style.Font(ds.Font().Family),
				style.FontSize(ds.Font().Size-1),
				style.TextColor(textSecondary),
				style.SingleLine(true),
			)
			return
		}
		expand := func(fn func()) func() {
			return func() {
				if c.Modifiers()&ui.Shift != 0 {
					fn = ds.ExpandAll
				}
				fn()
			}
		}
		chevron := func(iconFn func() *ui.SVG, tip string, fn func()) {
			btn := ui.ButtonBase().Label(tip).Tooltip(tip).Style(
				style.Width(22),
				style.Height(20),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(buttonPillRadius),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Radius(pressRadius), style.Scale(0.92)),
				ui.Animate(trButton),
			).OnClick(expand(fn))
			btn.Children(func() {
				ui.Icon(iconFn).Style(iconSize(iconSM), style.TextColor(textSecondary))
			})
		}
		switch {
		case ds.First:
			chevron(iconChevronUp, "向上展开", ds.ExpandUp)
		case ds.Last:
			chevron(iconChevron, "向下展开", ds.ExpandDown)
		case ds.Lines <= ds.Step:
			chevron(iconChevron, "全部展开", ds.ExpandAll)
		default:
			chevron(iconChevron, "向下展开", ds.ExpandDown)
			chevron(iconChevronUp, "向上展开", ds.ExpandUp)
		}
		label := fmt.Sprintf("%d 行未修改", ds.Lines)
		btn := ui.ButtonBase().Label(label).Style(
			style.Padding(padControlY, padBadgeX),
			style.Radius(buttonPillRadius),
			style.Hover(style.Background(stateHover)),
			style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
			ui.Animate(trButton),
		).OnClick(ds.ExpandAll)
		btn.Children(func() {
			ui.Text(label).Style(textStyleLabelMuted())
		})
	})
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
		input := valueInput(draft.single)
		input.Style(style.Width(style.Fill), style.Grow(1), style.MinWidth(0)).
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
		style.Width(style.Fill), style.Grow(1), style.MinWidth(0), style.Gap(segGap),
	).Key(key)
	col.Children(func() {
		editor.View(st).Style(style.Width(style.Fill), style.Height(height)).Disabled(!editable)
		ui.Text(locales.HintCtrlEnterCommit()).Style(textStyleCaption())
	})
	if editable {
		// 祖先列的 OnShortcut 收不到：编辑器的键位表先把 Ctrl+Enter
		// 当 NewlineBelow 吃掉。State.OnInput 的 offer 先于键位表求值，
		// 返回 true 事件不再下落，换行不会发生。
		st.OnInput = func(ev editor.InputEvent) bool {
			if ev.Kind == editor.InputKeyDown && ev.Key == ui.KeyEnter && ev.Mods == ui.Ctrl {
				if text := editorSource(st); text != value {
					commit(text)
				}
				return true
			}
			return false
		}
	} else {
		st.OnInput = nil
	}
}

// commentEditor 编辑纯文本条目说明。Ctrl+Enter 提交，普通 Enter 插入换行。
// 返回值语义在 1.0 消失，改为 onSubmit 回调。
func commentEditor(draft *ui.Signal[string], onSubmit func()) ui.Element {
	area := ui.TextArea(draft)
	area.Lines(3, 12).Style(style.Width(style.Fill))
	area.KeyShortcuts(ui.Ctrl, ui.KeyEnter)
	area.OnShortcut(ui.Ctrl, ui.KeyEnter, onSubmit)
	return area.Element
}

// docBodyEditor 是集合文档正文的行内编辑控件：软换行显示、随内容长高。
// fresh 表示进入编辑的首次挂载，这一次交焦点并把光标移到末尾，用户双击后
// 可以直接接着写。正文在文件里只有一行，Enter 提交而不是插入换行；
// Escape 放弃。onSubmit/onEscape 在按键时触发，文本从 value 信号读取。
func docBodyEditor(value *ui.Signal[string], placeholder string, size float32, fresh bool, onSubmit func(string), onEscape func()) ui.Element {
	base := ui.TextArea(value)
	base.Lines(1, 12)
	base.Style(style.Width(style.Fill), style.FontSize(size))
	base.Placeholder(placeholder)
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
	return editFrame(base.Element)
}

// ---------- 日志查看器（作业流式输出） ----------

// logView 是作业日志的等宽查看器。内容流式追加时跟随滚动：用户向上滚离尾部后
// 不再强拉，回到尾部恢复跟随。内部用 editor 的只读状态承载。
// 1.0 的编辑器内容在 Buffer，同步=buf.Set 加 Refresh，由 view() 里的 Effect 驱动。
type logView struct {
	st     *editor.State
	atTail bool    // 上一次同步时滚动停在末尾
	pinned float64 // 上一次跟随钉到的滚动值，用来分辨用户的滚动
	jobID  string
	len    int
	seq    uint64
}

func newLogView() *logView {
	st := &editor.State{Buffer: editor.NewBuffer(""), SoftWrap: true, ReadOnly: true,
		LineNumbers: editor.LineNumbersOff, NoScrollPastEnd: true}
	st.Font = monoFont
	lv := &logView{st: st, atTail: true}
	st.OnInput = func(ev editor.InputEvent) bool {
		// offer 先于编辑器应用滚动求值，此刻读到的位置还是滚动前的。
		// 判定因此用方向而不是位置差：向上滚（DY<0）一定是用户主动离开
		// 末尾（程序钉底不产滚轮事件），向下滚滚进末尾位置带则恢复跟随。
		if ev.Kind != editor.InputScroll {
			return false
		}
		if ev.DY < 0 {
			lv.atTail = false
		} else if ev.DY > 0 && lv.st.ScrollY()+float64(ev.DY) >= lv.scrollEnd()-0.5 {
			// 落点进入末尾：用户自己滚回来了，恢复跟随。offer 在编辑器
			// 应用滚动前求值，此刻的位置要加上增量才是落点。
			lv.atTail = true
		}
		return false
	}
	return lv
}

// scrollEnd 是内容末尾的滚动值：最后一行的底部减去视口高度。跟随与
// 「是否停在末尾」的判定共用它，不各写一份公式；内容比视口短时是 0，
// 与 0.11 的裁决一致（曾有多留 DIP 的版本被编辑器夹位坑死跟随）。
func (l *logView) scrollEnd() float64 {
	st := l.st
	end := st.LineTop(st.Buffer.LineCount())
	// heights.n 按编辑器自己的同步节奏更新，比缓冲晚一步：刚追加的行
	// 在 LineTop 里被夹掉一行。NoScrollPastEnd 下钉值过了末尾会被夹回，
	// 加一行做上限是真正的末尾；短内容下 clamps 到 0，无副作用。
	end += st.LineTop(1) - st.LineTop(0)
	if h := st.ViewportHeight(); h > 0 {
		end -= h
	}
	if end < 0 {
		end = 0
	}
	return end
}

// scrollToEnd 钉到内容末尾并记住钉下的位置：随后 OnInput 拿这个值
// 分辨「程序钉的」和「用户滚的」。
func (l *logView) scrollToEnd() {
	l.st.SetScrollY(l.scrollEnd())
	l.pinned = l.st.ScrollY()
}

// foldLogLines 折叠连续的同模板重复行供展示：键是把 /gnu/store/ 后的
// 首个路径段归一后的行文。Guix 构建后处理对 profile 里每个输入包都试找同一
// 个加载器目录，缺目录时逐个报 find-files，一次重构可刷几百行。被其他行
// 隔开的行各自保留。展示第一行原文并标注折叠行数；落盘日志不受影响，
// 仍是全量输出（internal/exec 的规则）。
func foldLogLines(lines []string) []string {
	out := make([]string, 0, len(lines))
	var key string
	started := false
	last, dup := -1, 0
	flush := func() {
		if dup > 0 {
			out[last] += " ……重复 " + itoa(dup) + " 行"
		}
	}
	for _, line := range lines {
		k := logLineKey(line)
		if started && k == key {
			dup++
			continue
		}
		flush()
		key = k
		started = true
		dup = 0
		out = append(out, line)
		last = len(out) - 1
	}
	flush()
	return out
}

// logLineKey 是折叠用的行模板键：/gnu/store/ 后的首个路径段
// （<32 位哈希>-<包名>-<版本>）整体归一占位，其余行文保持原样——
// 同一条 find-files 模板对每个包只差这一段。
func logLineKey(line string) string {
	const prefix = "/gnu/store/"
	var b strings.Builder
	for {
		i := strings.Index(line, prefix)
		if i < 0 {
			b.WriteString(line)
			return b.String()
		}
		b.WriteString(line[:i+len(prefix)])
		rest := line[i+len(prefix):]
		j := 0
		for j < len(rest) && j < 32 {
			c := rest[j]
			if (c < '0' || c > '9') && (c < 'a' || c > 'z') {
				break
			}
			j++
		}
		if j == 32 && j < len(rest) && rest[j] == '-' {
			b.WriteString("<pkg>")
			if k := strings.IndexByte(rest[j:], '/'); k >= 0 {
				line = rest[j+k:]
			} else {
				return b.String()
			}
		} else {
			b.WriteString(rest)
			return b.String()
		}
	}
}

// syncJob 把 job 的行序列写进缓冲。同一份内容只写一次（len 前缀判定）；
// 换作业时清缓冲从头来。日志行只增不减，与 0.11 一致。展示文本经
// foldLogLines 折叠连续重复行，l.len 仍按原始行数判定增量。
func (l *logView) syncJob(job *JobLine) {
	if job == nil {
		return
	}
	if job.ID != l.jobID {
		l.jobID = job.ID
		l.len = 0
		l.seq = 0
		l.atTail = true
		l.st.Buffer.Set("")
	}
	if job.LinesSeq != 0 {
		if job.LinesSeq == l.seq {
			return
		}
		l.seq = job.LinesSeq
	} else if len(job.Lines) == l.len {
		return
	}
	l.len = len(job.Lines)
	l.st.Buffer.Set(strings.Join(foldLogLines(job.Lines), "\n") + "\n")
	if l.atTail {
		l.scrollToEnd()
	}
	l.st.Refresh()
}

// viewLog 挂载日志编辑器，同时跟踪 jobsRev 与 srcRev，保证 400 行上限与
// \r 原位覆写下日志实时刷新。
func (s *Shell) viewLog() ui.Element {
	if s.logs == nil {
		s.logs = newLogView()
	}
	lv := s.logs
	return ui.Box().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Effect(func() {
			_ = s.jobsRev.Get()
			_ = s.srcRev.Get()
			_ = s.job.Get()
			ui.Untrack(func() struct{} {
				if job := s.currentJob(); job != nil {
					lv.syncJob(job)
				}
				return struct{}{}
			})
		})
		editor.View(lv.st).Style(style.Width(style.Fill), style.Height(style.Fill))
	})
}

// ---------- 说明书注册对话框的原文预览 ----------

// previewRowsHeight 预览块的固定高度。
const previewRowsHeight = 120

// sourcePreviewBox 给说明书注册对话框的原文预览一个统一的容器。
func sourcePreviewBox(s *Shell, key string) ui.Element {
	return ui.Box().Style(
		style.Width(style.Fill),
		style.Padding(gapTight),
		style.Radius(wellRadius),
		style.Background(fillWell),
		style.Overflow(style.Clip),
	).Children(func() {
		if st, ok := s.config.previews[key]; ok && st != nil {
			editor.View(st).Style(
				style.Width(style.Fill),
				style.Height(previewRowsHeight),
			)
		} else {
			ui.Text(locales.SourceLoading()).Style(style.TextColor(textSecondary))
		}
	})
}
