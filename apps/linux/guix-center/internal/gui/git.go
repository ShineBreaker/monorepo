// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"os"
	"path/filepath"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/locales"
)

// 本文件是文件页 Git 工作区的机制：变更清单的读取与选择、差异与语义
// 摘要的展示、暂存/丢弃/储藏动作、提交对话框。应用确认对话框在
// deploy.go，语义对比在 internal/config/semdiff.go。

// gitState 是文件页 Git 工作区的视图状态。选中一项用路径与侧边标识；
// 两侧的文本加载进 texts，差异编辑器与语义摘要都从这里取。
type gitState struct {
	rev           *ui.Signal[int]
	root          string
	entriesSig    string // 上次看到的变更清单指纹；变了重新校验选择并重载文本
	selectedPath  string
	selectedStage bool
	loading       bool
	loadRevision  uint64
	texts         deploy.Comparison
	textsErr      error
	diff          *editor.DiffState
	diffOld       string
	diffNew       string
	semKey        string // 语义摘要的缓存键：old + "\x00" + new
	semEntries    []config.SemEntry
	discardOpen   *ui.Signal[bool]
	busy          bool
	commitOpen    *ui.Signal[bool]
	commitMsg     *ui.Signal[string]
	commitTexts   []gitCommitFile // 提交对话框里的已暂存文件文本
	commitSem     []config.SemEntry
	commitLoading bool
}

func newGitState() gitState {
	return gitState{
		rev:         ui.NewSignal(0),
		discardOpen: ui.NewSignal(false),
		commitOpen:  ui.NewSignal(false),
		commitMsg:   ui.NewSignal(""),
	}
}

// touch 发布数据字段的变化，见 PLAN-migration.md P1。
func (g *gitState) touch() {
	if g.rev != nil {
		g.rev.Update(func(n int) int { return n + 1 })
	}
}

// gitCommitFile 是提交对话框逐文件列出的已暂存文本。
type gitCommitFile struct {
	entry deploy.GitStatusEntry
	pair  deploy.Comparison
	err   error
}

// semCache 是 Pending 双层语义摘要的缓存：按层与两侧文本缓存结果，
// 同一份文本只算一次（字符串相等比较几乎是零成本）。
type semCache struct {
	slots map[string]semCacheSlot
}

type semCacheSlot struct {
	key     string
	entries []config.SemEntry
}

func semCacheOf(cache *semCache, scope, oldText, newText string) []config.SemEntry {
	if cache.slots == nil {
		cache.slots = map[string]semCacheSlot{}
	}
	key := oldText + "\x00" + newText
	slot := cache.slots[scope]
	if slot.key != key {
		slot.key = key
		slot.entries = config.SemDiff(oldText, newText)
		cache.slots[scope] = slot
	}
	return slot.entries
}

// entriesFingerprint 是变更清单的轻量签名：路径、标志与行数统计，再拼上
// 工作树文件的 mtime 与大小——等长改写不动行数统计，靠文件时间兜底。任何
// 一项变化（操作完成、外部修改）都会让工作区重新校验选择并重载文本。
func entriesFingerprint(root string, entries []deploy.GitStatusEntry) string {
	var b strings.Builder
	for _, e := range entries {
		b.WriteString(e.Path)
		b.WriteByte(0)
		for _, v := range []bool{e.Staged, e.Unstaged, e.Untracked, e.Deleted} {
			if v {
				b.WriteByte('1')
			} else {
				b.WriteByte('0')
			}
		}
		b.WriteByte(0)
		for _, n := range []int{e.StagedAdds, e.StagedDels, e.WtAdds, e.WtDels} {
			b.WriteString(fmtInt(n))
			b.WriteByte(',')
		}
		if info, err := os.Stat(filepath.Join(root, e.Path)); err == nil {
			b.WriteString(fmtInt(int(info.ModTime().UnixNano())))
			b.WriteByte(',')
			b.WriteString(fmtInt(int(info.Size())))
		}
		b.WriteByte(1)
	}
	return b.String()
}

// gitGroups 把变更清单分成已暂存、未暂存、未跟踪三段；同时在暂存区
// 与工作树的文件两段都出现。
func gitGroups(entries []deploy.GitStatusEntry) (staged, unstaged, untracked []deploy.GitStatusEntry) {
	for _, e := range entries {
		if e.Untracked {
			untracked = append(untracked, e)
			continue
		}
		if e.Staged {
			staged = append(staged, e)
		}
		if e.Unstaged {
			unstaged = append(unstaged, e)
		}
	}
	return staged, unstaged, untracked
}

// syncGitWorkspace 每帧核对变更清单：清单签名变了（操作完成、外部修改、
// 首次加载）就重新校验选择，选择仍在就重载两侧文本。
func (s *Shell) syncGitWorkspace() {
	git := s.src.GitState()
	g := &s.git
	if git.Root != g.root {
		*g = gitState{root: git.Root}
	}
	sig := entriesFingerprint(git.Root, git.Entries)
	if sig == g.entriesSig {
		return
	}
	g.entriesSig = sig
	if g.selectedPath == "" {
		return
	}
	var keep bool
	var entry deploy.GitStatusEntry
	for _, e := range git.Entries {
		if e.Path != g.selectedPath {
			continue
		}
		if g.selectedStage && e.Staged || !g.selectedStage && (e.Unstaged || e.Untracked) {
			keep, entry = true, e
			break
		}
		// 这一侧没了但文件还在另一侧：暂存与取消暂存操作后跟随文件走。
		if e.Staged || e.Unstaged || e.Untracked {
			g.selectedStage = e.Staged
			keep, entry = true, e
			break
		}
	}
	if !keep {
		g.selectedPath = ""
		g.texts = deploy.Comparison{}
		g.textsErr = nil
		g.diff = nil
		return
	}
	s.loadGitTexts(git.Root, entry, g.selectedStage)
}

// selectGitChange 选中一个变更并加载它的两侧文本。
func (s *Shell) selectGitChange(root string, entry deploy.GitStatusEntry, staged bool) {
	g := &s.git
	g.selectedPath, g.selectedStage = entry.Path, staged
	// 选中浏览的文件与选中一个变更互斥：右栏同一时刻只展示一份内容。
	s.config.codePath = ""
	s.config.code = nil
	s.loadGitTexts(root, entry, staged)
}

func (s *Shell) loadGitTexts(root string, entry deploy.GitStatusEntry, staged bool) {
	g := &s.git
	g.loadRevision++
	rev := g.loadRevision
	g.loading = true
	g.textsErr = nil
	src := s.src
	updateAfter(func() func() {
		pair, err := src.GitChangeTexts(root, entry, staged)
		return func() {
			if g.loadRevision != rev {
				return
			}
			g.loading = false
			g.texts, g.textsErr = pair, err
		}
	})
}

// semEntriesOf 是两个 Scheme 文本语义摘要的缓存计算；缓存键是文本本身，
// 同一份文本只算一次。
func (g *gitState) semEntriesOf(oldText, newText string) []config.SemEntry {
	key := oldText + "\x00" + newText
	if g.semKey != key {
		g.semKey = key
		g.semEntries = config.SemDiff(oldText, newText)
	}
	return g.semEntries
}

// changeLetter 是清单行首的单字母状态标记：M 修改、A 新增、D 删除、
// R 改名、? 未跟踪。
func changeLetter(e deploy.GitStatusEntry, staged bool) string {
	switch {
	case e.Untracked:
		return "?"
	case staged && e.IndexFrom != "" || !staged && e.WorktreeFrom != "":
		return "R"
	case e.Deleted:
		return "D"
	case e.HeadMissing || e.IndexMissing:
		return "A"
	default:
		return "M"
	}
}

// changeCounts 格式化行尾的行数统计：+12 −3；两侧都没有时不显示，
// 二进制文件（-1）按未知处理。
func changeCounts(adds, dels int) string {
	if adds <= 0 && dels <= 0 {
		return ""
	}
	var b strings.Builder
	if adds > 0 {
		b.WriteString("+")
		b.WriteString(fmtInt(adds))
	}
	if dels > 0 {
		if b.Len() > 0 {
			b.WriteString(" ")
		}
		b.WriteString("−")
		b.WriteString(fmtInt(dels))
	}
	return b.String()
}

// changeRow 是变更清单的一行：状态字母、路径、行数统计。选中的行
// 用 primary_container 底色标出，与侧栏导航同一套语义。
func (s *Shell) changeRow(root string, e deploy.GitStatusEntry, staged bool) {
	p := paletteOf()
	selected := s.git.selectedPath == e.Path && s.git.selectedStage == staged
	adds, dels := e.WtAdds, e.WtDels
	if staged {
		adds, dels = e.StagedAdds, e.StagedDels
	}
	letter := changeLetter(e, staged)
	letterColor := style.Palette.TextMuted
	switch letter {
	case "A", "?":
		letterColor = style.Palette.Success
	case "D":
		letterColor = style.Palette.Danger
	}
	row := ui.ButtonBase().Style(style.Width(style.Fill), style.Padding(4, 8), style.Radius(controlRadius)).OnClick(func() {
		s.selectGitChange(root, e, staged)
	})
	if selected {
		// TODO(mygo 1.0): .Background is an attribute now: put s.Background(…) in the element's Style, given a signal or a function of the state
		row.Background(p.PrimaryContainer)
	}
	row.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Text(letter).Style(style.Width(14), style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(letterColor))
			ui.Text(e.Path).Style(style.FontSize(13), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if counts := changeCounts(adds, dels); counts != "" {
				ui.Text(counts).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.NoWrap(true))
			}
		})
	})
}

// changeGroup 是一组变更的标题与行：已暂存、未暂存或未跟踪。
func (s *Shell) changeGroup(root string, title string, entries []deploy.GitStatusEntry, staged bool) {
	c := ui.Current()
	if len(entries) == 0 {
		return
	}

	ui.Text(title+" "+fmtInt(len(entries))).Style(style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(style.Palette.TextMuted), style.Padding(2, 8, 2, 8))
	for _, e := range entries {
		// TODO(mygo 1.0): c.Key is gone: give an element its key with .Key(k), and keyed rows with ui.For
		c.Key(e.Path + "\x00" + map[bool]string{true: "s", false: "w"}[staged])
		s.changeRow(root, e, staged)
	}
}

// gitChangesList 是文件页左栏的变更区：三段分组的清单、批量操作菜单、
// 提交按钮。没有变更时一行「干净」说明。
func (s *Shell) gitChangesList(gitRoot string) {
	git := s.src.GitState()
	staged, unstaged, untracked := gitGroups(git.Entries)

	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center)).Children(func() {
		ui.Text(locales.SectionGitChanges()).Style(style.FontSize(13), style.FontWeight(style.Bold))
		ui.Row().Style(style.Grow(1))
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if git.StashCount > 0 {
			ui.Text(locales.GitStashCount(fmtInt(git.StashCount))).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
		}
		ui.PopoverMenuButton("⋯", func(m *ui.Menu) {
			a := s.act()
			hasStaged := len(staged) > 0
			hasWork := len(unstaged)+len(untracked) > 0
			if a == nil {
				return
			}
			if m.Item(locales.GitStageAll()).Disabled(!hasWork).Chosen() {
				s.gitOp(func() error { return a.GitStageAll(gitRoot) })
			}
			if m.Item(locales.GitUnstageAll()).Disabled(!hasStaged).Chosen() {
				s.gitOp(func() error { return a.GitUnstageAll(gitRoot) })
			}
			m.Separator()
			if m.Item(locales.GitStashPush()).Disabled(!hasWork && !hasStaged).Chosen() {
				s.gitOp(func() error { return a.GitStashPush(gitRoot) })
			}
			if m.Item(locales.GitStashPop()).Disabled(git.StashCount == 0).Chosen() {
				s.gitOp(func() error { return a.GitStashPop(gitRoot) })
			}
		})
	})
	// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	if len(git.Entries) == 0 {
		ui.Text(locales.GitClean()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Padding(2, 8, 2, 8))
	} else {
		s.changeGroup(gitRoot, locales.GitStaged(), staged, true)
		s.changeGroup(gitRoot, locales.GitUnstaged(), unstaged, false)
		s.changeGroup(gitRoot, locales.GitUntracked(), untracked, false)
	}
	filledButton(locales.ActionCommit()).Disabled(len(staged) == 0).OnClick(func() {
		s.openGitCommit(gitRoot, staged)
	})
}

// gitOp 运行一个批量 Git 动作：清单刷新经 GitStatusEvent 回来，
// 错误上事件横幅。
func (s *Shell) gitOp(op func() error) {
	updateAfter(func() func() {
		err := op()
		return func() {
			if err != nil {
				s.eventErr = err
			}
		}
	})
}

// gitDiffPane 是右栏的变更内容：文件头、语义摘要、双栏高亮差异、
// 逐文件操作。多行展示一律走 textview 的构造器。
func (s *Shell) gitDiffPane(gitRoot string) {
	g := &s.git
	var entry deploy.GitStatusEntry
	var found bool
	for _, e := range s.src.GitState().Entries {
		if e.Path == g.selectedPath {
			entry, found = e, true
			break
		}
	}
	if !found {
		desc(locales.GitDiffLoading())
		return
	}
	// 头部：路径、状态、两侧切换（同一文件两边都有改动时）、逐文件操作。
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
		ui.Text(entry.Path).Style(style.FontSize(14), style.FontWeight(style.Bold), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
		bothSides := entry.Staged && entry.Unstaged
		if bothSides {
			label := locales.GitIndexDiff()
			if g.selectedStage {
				label = locales.GitWorktreeDiff()
			}
			tonalButton(label).OnClick(func() {
				s.selectGitChange(gitRoot, entry, !g.selectedStage)
			})
		}
		if a := s.act(); a != nil {
			label := locales.GitStage()
			stage := true
			if g.selectedStage && !entry.Unstaged {
				label = locales.GitUnstage()
				stage = false
			}
			tonalButton(label).Disabled(g.busy).OnClick(func() {
				s.gitOp(func() error { return a.GitSetStaged(gitRoot, entry, stage) })
			})
			if !g.selectedStage && !entry.Untracked {
				// TODO(mygo 1.0): this handler changes g.discardOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
				dangerTextButton(locales.ActionDiscard()).Disabled(g.busy).OnClick(func() {
					g.discardOpen = true
				})
			}
		}
	})
	// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	if g.discardOpen {
		// TODO(mygo 1.0): ui.AlertDialogWith takes a signal in 1.0, not a pointer: keep g.discardOpen in a *ui.Signal and pass it
		// TODO(mygo 1.0): ui.AlertDialogWith is gone: ui.AlertDialog(open, title, message, ui.AlertButton{Label: …, Destructive: true, OnClick: …})
		if ui.AlertDialogWith(&g.discardOpen, locales.ActionDiscard(), locales.GitDiscardMessage(entry.Path),
			ui.AlertButton{Label: locales.ActionCancel()}, ui.AlertButton{Label: locales.GitDiscardConfirm(), Destructive: true}) == 1 {
			s.discardGitChange(gitRoot, entry)
		}
	}
	if g.textsErr != nil {
		desc(g.textsErr.Error())
		return
	}
	if g.loading {
		desc(locales.GitDiffLoading())
		return
	}
	pair := g.texts
	isScheme := strings.HasSuffix(entry.Path, ".scm")
	if isScheme {
		if entries := g.semEntriesOf(pair.Old.Text, pair.New.Text); len(entries) > 0 {
			semSummaryLines(entries, 8)
		}
	}
	if pair.Old.Text == pair.New.Text && !g.loading && pair.New.Text != "" {
		desc(locales.GitNoDiff())
		return
	}
	if g.diff == nil || g.diffOld != pair.Old.Text || g.diffNew != pair.New.Text {
		g.diff = diffStateFor(pair.Old.Text, pair.New.Text)
		g.diffOld, g.diffNew = pair.Old.Text, pair.New.Text
	}
	editor.DiffView(g.diff).Grow(1).FillWidth()
}

// discardGitChange 确认后的丢弃：校验对象就是用户在工作区看到的
// 工作树文本。
func (s *Shell) discardGitChange(gitRoot string, entry deploy.GitStatusEntry) {
	a := s.act()
	if a == nil {
		return
	}
	g := &s.git
	g.busy = true
	expected := g.texts.New.Text
	updateAfter(func() func() {
		err := a.Discard(gitRoot, entry, expected)
		return func() {
			g.busy = false
			if err != nil {
				s.eventErr = err
			}
		}
	})
}

// semSummaryLines 把语义变更逐条画出：符号 + − ~、种类、名字。changed
// 条目补一行新旧形状的预览。limit 之后折叠为一条「还有 N 项」。
func semSummaryLines(entries []config.SemEntry, limit int) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(2)).Children(func() {
		shown := len(entries)
		if shown > limit {
			shown = limit
		}
		for i := 0; i < shown; i++ {
			e := entries[i]
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Start), style.Gap(8), style.Padding(1, 0, 1, 0)).Children(func() {
				symbol, color := "~", style.Palette.Warning
				switch e.Change {
				case config.SemAdded:
					symbol, color = "+", style.Palette.Success
				case config.SemRemoved:
					symbol, color = "−", style.Palette.Danger
				}
				ui.Text(symbol).Style(style.Width(12), style.FontWeight(style.Bold), style.TextColor(color))
				ui.Text(semKindLabel(e.Kind)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Width(44))
				ui.Text(e.Key).Style(style.FontSize(12), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
			})
			if e.Change == config.SemChanged {
				// 变更对比行允许换行：截断的对比看不到改了什么，等于没摘要。
				ui.Text(oneLine(e.Old)+" → "+oneLine(e.New)).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.Padding(0, 20, 0, 20))
			}
		}
		if rest := len(entries) - shown; rest > 0 {
			ui.Text(locales.SemMore(fmtInt(rest))).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Padding(2, 20, 0, 20))
		}
	})
}

// semKindLabel 是语义变更种类的界面名字。
func semKindLabel(kind config.SemKind) string {
	switch kind {
	case config.SemService:
		return locales.SemKindService()
	case config.SemPackage:
		return locales.SemKindPackage()
	case config.SemImport:
		return locales.SemKindImport()
	default:
		return locales.SemKindConfig()
	}
}

// openGitCommit 打开提交对话框：逐文件加载已暂存文本，语义摘要随加载
// 完成填入。文本加载慢于用户敲下提交信息也不阻塞——摘要只是参考。
func (s *Shell) openGitCommit(gitRoot string, staged []deploy.GitStatusEntry) {
	g := &s.git
	g.commitOpen = true
	g.commitLoading = true
	g.commitTexts = nil
	g.commitSem = nil
	src := s.src
	updateAfter(func() func() {
		files := make([]gitCommitFile, 0, len(staged))
		var sems []config.SemEntry
		for _, e := range staged {
			pair, err := src.GitChangeTexts(gitRoot, e, true)
			files = append(files, gitCommitFile{entry: e, pair: pair, err: err})
			if err == nil && strings.HasSuffix(e.Path, ".scm") {
				sems = append(sems, config.SemDiff(pair.Old.Text, pair.New.Text)...)
			}
		}
		return func() {
			g.commitLoading = false
			g.commitTexts, g.commitSem = files, sems
		}
	})
}

// gitCommitDialog 是「保存到 Git」的确认：已暂存的文件、语义摘要、
// 提交信息。确认才真正提交。
func (s *Shell) gitCommitDialog() {
	g := &s.git
	if !g.commitOpen {
		return
	}

	p := paletteOf()
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep g.commitOpen in a *ui.Signal and pass it
	ui.DialogBase(&g.commitOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(p.Scrim)
		panel.Width(560).MaxHeight(560).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(locales.GitCommitTitle()).Style(style.FontWeight(style.Bold), style.FontSize(15))
		ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(360)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
				if g.commitLoading {
					desc(locales.GitDiffLoading())
				}
				// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				for _, f := range g.commitTexts {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(changeLetter(f.entry, true)).Style(style.Width(14), style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(style.Palette.TextMuted))
						ui.Text(f.entry.Path).Style(style.FontSize(13), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
						if counts := changeCounts(f.entry.StagedAdds, f.entry.StagedDels); counts != "" {
							ui.Text(counts).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.NoWrap(true))
						}
					})
					if f.err != nil {
						desc(f.err.Error())
					}
				}
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if len(g.commitSem) > 0 {
					ui.Divider()
					semSummaryLines(g.commitSem, 10)
				}
			})
		})
		// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep g.commitMsg in a *ui.Signal and pass it
		ui.TextInput(&g.commitMsg).Placeholder(locales.GitCommitHint()).Style(style.Width(style.Fill))
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Gap(8)).Children(func() {
			// TODO(mygo 1.0): this handler changes g.commitOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(locales.ActionCancel()).OnClick(func() {
				g.commitOpen = false
			})
			empty := strings.TrimSpace(g.commitMsg) == ""
			filledButton(locales.ActionCommit()).Disabled(empty).OnClick(func() {
				g.commitOpen = false
				s.commit(s.git.root)
			})
		})
	})
}
