// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"os"
	"path/filepath"
	"strings"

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
	discardOpen   bool
	busy          bool
	commitOpen    bool
	commitMsg     string
	commitTexts   []gitCommitFile // 提交对话框里的已暂存文件文本
	commitSem     []config.SemEntry
	commitLoading bool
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
func (s *Shell) changeRow(c *ui.Context, root string, e deploy.GitStatusEntry, staged bool) {
	t := c.Theme()
	p := paletteOf(c)
	selected := s.git.selectedPath == e.Path && s.git.selectedStage == staged
	adds, dels := e.WtAdds, e.WtDels
	if staged {
		adds, dels = e.StagedAdds, e.StagedDels
	}
	letter := changeLetter(e, staged)
	letterColor := t.TextMuted
	switch letter {
	case "A", "?":
		letterColor = t.Success
	case "D":
		letterColor = t.Danger
	}
	row := ui.ButtonBase(c).FillWidth().Padding(4, 8).Radius(controlRadius).OnClick(func() {
		s.selectGitChange(root, e, staged)
	})
	if selected {
		row.Background(p.PrimaryContainer)
	}
	row.Children(func() {
		ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
			ui.Text(c, letter).Width(14).FontSize(12).Bold().TextColor(letterColor)
			ui.Text(c, e.Path).FontSize(13).Grow(1).MinWidth(0).SingleLine()
			if counts := changeCounts(adds, dels); counts != "" {
				ui.Text(c, counts).FontSize(11).TextColor(t.TextMuted).NoWrap()
			}
		})
	})
}

// changeGroup 是一组变更的标题与行：已暂存、未暂存或未跟踪。
func (s *Shell) changeGroup(c *ui.Context, root string, title string, entries []deploy.GitStatusEntry, staged bool) {
	if len(entries) == 0 {
		return
	}
	t := c.Theme()
	ui.Text(c, title+" "+fmtInt(len(entries))).FontSize(12).Bold().TextColor(t.TextMuted).Padding(2, 8, 2, 8)
	for _, e := range entries {
		c.Key(e.Path + "\x00" + map[bool]string{true: "s", false: "w"}[staged])
		s.changeRow(c, root, e, staged)
	}
}

// gitChangesList 是文件页左栏的变更区：三段分组的清单、批量操作菜单、
// 提交按钮。没有变更时一行「干净」说明。
func (s *Shell) gitChangesList(c *ui.Context, gitRoot string) {
	git := s.src.GitState()
	staged, unstaged, untracked := gitGroups(git.Entries)
	t := c.Theme()
	ui.Row(c).FillWidth().AlignItems(ui.Center).Children(func() {
		ui.Text(c, locales.SectionGitChanges()).FontSize(13).Bold()
		ui.Row(c).Grow(1)
		if git.StashCount > 0 {
			ui.Text(c, locales.GitStashCount(fmtInt(git.StashCount))).FontSize(11).TextColor(t.TextMuted)
		}
		ui.PopoverMenuButton(c, "⋯", func(m *ui.Menu) {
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
	if len(git.Entries) == 0 {
		ui.Text(c, locales.GitClean()).FontSize(12).TextColor(t.TextMuted).Padding(2, 8, 2, 8)
	} else {
		s.changeGroup(c, gitRoot, locales.GitStaged(), staged, true)
		s.changeGroup(c, gitRoot, locales.GitUnstaged(), unstaged, false)
		s.changeGroup(c, gitRoot, locales.GitUntracked(), untracked, false)
	}
	if filledButton(c, locales.ActionCommit()).Disabled(len(staged) == 0).Clicked() {
		s.openGitCommit(gitRoot, staged)
	}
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
func (s *Shell) gitDiffPane(c *ui.Context, gitRoot string) {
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
		desc(c, locales.GitDiffLoading())
		return
	}
	// 头部：路径、状态、两侧切换（同一文件两边都有改动时）、逐文件操作。
	ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
		ui.Text(c, entry.Path).FontSize(14).Bold().Grow(1).MinWidth(0).SingleLine()
		bothSides := entry.Staged && entry.Unstaged
		if bothSides {
			label := locales.GitIndexDiff()
			if g.selectedStage {
				label = locales.GitWorktreeDiff()
			}
			if tonalButton(c, label).Clicked() {
				s.selectGitChange(gitRoot, entry, !g.selectedStage)
			}
		}
		if a := s.act(); a != nil {
			label := locales.GitStage()
			stage := true
			if g.selectedStage && !entry.Unstaged {
				label = locales.GitUnstage()
				stage = false
			}
			if tonalButton(c, label).Disabled(g.busy).Clicked() {
				s.gitOp(func() error { return a.GitSetStaged(gitRoot, entry, stage) })
			}
			if !g.selectedStage && !entry.Untracked {
				if dangerTextButton(c, locales.ActionDiscard()).Disabled(g.busy).Clicked() {
					g.discardOpen = true
				}
			}
		}
	})
	if g.discardOpen {
		if ui.AlertDialogWith(c, &g.discardOpen, locales.ActionDiscard(), locales.GitDiscardMessage(entry.Path),
			ui.AlertButton{Label: locales.ActionCancel()}, ui.AlertButton{Label: locales.GitDiscardConfirm(), Destructive: true}) == 1 {
			s.discardGitChange(gitRoot, entry)
		}
	}
	if g.textsErr != nil {
		desc(c, g.textsErr.Error())
		return
	}
	if g.loading {
		desc(c, locales.GitDiffLoading())
		return
	}
	pair := g.texts
	isScheme := strings.HasSuffix(entry.Path, ".scm")
	if isScheme {
		if entries := g.semEntriesOf(pair.Old.Text, pair.New.Text); len(entries) > 0 {
			semSummaryLines(c, entries, 8)
		}
	}
	if pair.Old.Text == pair.New.Text && !g.loading && pair.New.Text != "" {
		desc(c, locales.GitNoDiff())
		return
	}
	if g.diff == nil || g.diffOld != pair.Old.Text || g.diffNew != pair.New.Text {
		g.diff = diffStateFor(pair.Old.Text, pair.New.Text)
		g.diffOld, g.diffNew = pair.Old.Text, pair.New.Text
	}
	editor.DiffView(c, g.diff).Grow(1).FillWidth()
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
func semSummaryLines(c *ui.Context, entries []config.SemEntry, limit int) {
	t := c.Theme()
	ui.Column(c).FillWidth().Gap(2).Children(func() {
		shown := len(entries)
		if shown > limit {
			shown = limit
		}
		for i := 0; i < shown; i++ {
			e := entries[i]
			ui.Row(c).FillWidth().AlignItems(ui.Start).Gap(8).Padding(1, 0, 1, 0).Children(func() {
				symbol, color := "~", t.Warning
				switch e.Change {
				case config.SemAdded:
					symbol, color = "+", t.Success
				case config.SemRemoved:
					symbol, color = "−", t.Danger
				}
				ui.Text(c, symbol).Width(12).Bold().TextColor(color)
				ui.Text(c, semKindLabel(e.Kind)).FontSize(12).TextColor(t.TextMuted).Width(44)
				ui.Text(c, e.Key).FontSize(12).Grow(1).MinWidth(0).SingleLine()
			})
			if e.Change == config.SemChanged {
				// 变更对比行允许换行：截断的对比看不到改了什么，等于没摘要。
				ui.Text(c, oneLine(e.Old)+" → "+oneLine(e.New)).FontSize(11).TextColor(t.TextMuted).Wrap().Padding(0, 20, 0, 20)
			}
		}
		if rest := len(entries) - shown; rest > 0 {
			ui.Text(c, locales.SemMore(fmtInt(rest))).FontSize(12).TextColor(t.TextMuted).Padding(2, 20, 0, 20)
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
func (s *Shell) gitCommitDialog(c *ui.Context) {
	g := &s.git
	if !g.commitOpen {
		return
	}
	t := c.Theme()
	p := paletteOf(c)
	ui.DialogBase(c, &g.commitOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(p.Scrim)
		panel.Width(560).MaxHeight(560).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(c, locales.GitCommitTitle()).Bold().FontSize(15)
		ui.Scroll(c).FillWidth().MaxHeight(360).Children(func() {
			ui.Column(c).FillWidth().Gap(6).Children(func() {
				if g.commitLoading {
					desc(c, locales.GitDiffLoading())
				}
				for _, f := range g.commitTexts {
					ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
						ui.Text(c, changeLetter(f.entry, true)).Width(14).FontSize(12).Bold().TextColor(t.TextMuted)
						ui.Text(c, f.entry.Path).FontSize(13).Grow(1).MinWidth(0).SingleLine()
						if counts := changeCounts(f.entry.StagedAdds, f.entry.StagedDels); counts != "" {
							ui.Text(c, counts).FontSize(11).TextColor(t.TextMuted).NoWrap()
						}
					})
					if f.err != nil {
						desc(c, f.err.Error())
					}
				}
				if len(g.commitSem) > 0 {
					ui.Divider(c)
					semSummaryLines(c, g.commitSem, 10)
				}
			})
		})
		ui.TextInput(c, &g.commitMsg).FillWidth().Placeholder(locales.GitCommitHint())
		ui.Row(c).FillWidth().Justify(ui.End).Gap(8).Children(func() {
			if textButton(c, locales.ActionCancel()).Clicked() {
				g.commitOpen = false
			}
			empty := strings.TrimSpace(g.commitMsg) == ""
			if filledButton(c, locales.ActionCommit()).Disabled(empty).Clicked() {
				g.commitOpen = false
				s.commit(s.git.root)
			}
		})
	})
}
