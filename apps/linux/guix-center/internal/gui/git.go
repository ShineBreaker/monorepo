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
// 1.0 语义见 PLAN-migration.md P1：数据字段是普通字段，改后 touch()
// 发布；绑定控件与对话框开关是信号。diff 是按两侧文本新建的查看器
// 状态，加载落地时换新，查看器随之重挂载。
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
	diffGen       uint64 // 换过几次 DiffState：查看器按它重挂载
	semKey        string // 语义摘要的缓存键：old + "\x00" + new
	semEntries    []config.SemEntry
	discardEntry  deploy.GitStatusEntry // 丢弃对话框的目标：确认时丢弃它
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

// reset 在换仓库或工作区根变化时清空工作区数据，但保留信号实例：
// 提交对话框、丢弃对话框与输入框都在挂载时捕获这一批信号，整批替换
// 会让它们永久失去绑定（点了没反应）。数据字段清零后 rev 递增一次，
// 已挂载的绑定读到空状态。
func (g *gitState) reset() {
	g.entriesSig = ""
	g.selectedPath, g.selectedStage = "", false
	g.loading = false
	g.texts = deploy.Comparison{}
	g.textsErr = nil
	g.diff, g.diffOld, g.diffNew = nil, "", ""
	g.diffGen++
	g.semKey, g.semEntries = "", nil
	g.discardEntry = deploy.GitStatusEntry{}
	g.busy = false
	g.commitTexts, g.commitSem = nil, nil
	g.commitLoading = false
	g.commitOpen.Set(false)
	g.discardOpen.Set(false)
	g.commitMsg.Set("")
	g.touch()
}

// touch 发布数据字段的变化，见 PLAN-migration.md P1。
func (g *gitState) touch() {
	if g.rev != nil {
		g.rev.Update(func(n int) int { return n + 1 })
	}
}

// selectedRow 报告某个清单行是否被选中，随 rev 跟踪：行元素跨 rev
// 存活，选中底色由绑定按 rev 重算。
func (g *gitState) selectedRow(path string, staged bool) bool {
	_ = g.rev.Get()
	return g.selectedPath == path && g.selectedStage == staged
}

// syncDiff 按当前两侧文本换一个差异查看器状态；文本没变就留着，
// 已经挂载的查看器不重挂载、不丢滚动位置。换新时 diffGen 递增，
// 查看器按那一代重挂载。
func (g *gitState) syncDiff() {
	if g.textsErr != nil {
		return
	}
	oldText, newText := g.texts.Old.Text, g.texts.New.Text
	if g.diff != nil && g.diffOld == oldText && g.diffNew == newText {
		return
	}
	g.diff = diffStateFor(oldText, newText)
	g.diffOld, g.diffNew = oldText, newText
	g.diffGen++
}

// diffShown 报告差异查看器这一帧该不该显示：加载中、读失败、两侧同一
// 份文本都不显示，只留状态行。
func (g *gitState) diffShown() bool {
	_ = g.rev.Get()
	return g.diff != nil && g.textsErr == nil && !g.loading && g.texts.Old.Text != g.texts.New.Text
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

// gitSide 是变更清单的一段：已暂存、未暂存、未跟踪。
type gitSide string

const (
	sideStaged    gitSide = "s"
	sideUnstaged  gitSide = "w"
	sideUntracked gitSide = "?"
)

// gitEntriesOn 取清单里属于某一段的条目；同时在暂存区与工作树有改动的
// 文件出现在前两段。
func gitEntriesOn(entries []deploy.GitStatusEntry, side gitSide) []deploy.GitStatusEntry {
	var out []deploy.GitStatusEntry
	for _, e := range entries {
		switch side {
		case sideStaged:
			if e.Staged {
				out = append(out, e)
			}
		case sideUnstaged:
			if !e.Untracked && e.Unstaged {
				out = append(out, e)
			}
		default:
			if e.Untracked {
				out = append(out, e)
			}
		}
	}
	return out
}

// sideEntries 是当前清单的一段，随数据版本信号跟踪。
func (s *Shell) sideEntries(side gitSide) []deploy.GitStatusEntry {
	_ = s.srcRev.Get()
	return gitEntriesOn(s.src.GitState().Entries, side)
}

// syncGitWorkspace 每帧核对变更清单：清单签名变了（操作完成、外部修改、
// 首次加载）就重新校验选择，选择仍在就重载两侧文本。
func (s *Shell) syncGitWorkspace() {
	git := s.src.GitState()
	g := &s.git
	if git.Root != g.root {
		// 数据清零、信号保留：对话框与控件绑定的实例全程不换。
		g.reset()
		g.root = git.Root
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
		// 选择没了：右栏回到默认视图。这里不 touch：本函数只在数据源
		// 重载后的页面重建里跑，渲染体直接读到新值。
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
	s.config.touch()
	s.loadGitTexts(root, entry, staged)
	g.touch()
}

// gitSelectedEntry 是清单里与选中路径同一个文件的最新条目：暂存与未
// 暂存两侧的标志以清单为准，不以点击当时为准。
func (s *Shell) gitSelectedEntry() (deploy.GitStatusEntry, bool) {
	for _, e := range s.src.GitState().Entries {
		if e.Path == s.git.selectedPath {
			return e, true
		}
	}
	return deploy.GitStatusEntry{}, false
}

// loadGitTexts 加载两侧文本。发布 loading 的变化由调用方做：处理器里
// 走 selectGitChange 的 touch，页面重建路径由渲染体直接读到新值。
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
			g.syncDiff()
			g.touch()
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
// 用 primary_container 底色标出，与侧栏导航同一套语义；底色是绑定，
// 选中变化由 rev 重算，行不重建。
func (s *Shell) changeRow(root string, e deploy.GitStatusEntry, staged bool) {
	g := &s.git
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
	row := ui.ButtonBase().Style(
		style.Width(style.Fill),
		style.MinHeight(30),
		style.Padding(4, 10),
		style.Radius(buttonPillRadius),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.98)),
		style.Dynamic(func() style.Attr {
			if g.selectedRow(e.Path, staged) {
				return style.Of(
					style.Background(palSecondaryContainer),
					style.Hover(style.Background(style.Palette.Selection)),
				)
			}
			return style.Of(
				style.Background(style.Transparent),
				style.Hover(style.Background(style.Palette.SurfaceHover)),
			)
		}),
		ui.Animate(trNav),
	).OnClick(func() {
		s.selectGitChange(root, e, staged)
	})
	row.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Text(letter).Style(style.Width(14), style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(letterColor))
			ui.Text(e.Path).Style(style.FontSize(13), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
			if counts := changeCounts(adds, dels); counts != "" {
				ui.Text(counts).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.NoWrap(true))
			}
		})
	})
}

// changeGroup 是一组变更的标题与行：已暂存、未暂存或未跟踪。整段空了
// 就连标题一起不显示；行以路径为 key，清单变化时只重排不重建的行留下。
func (s *Shell) changeGroup(root, title string, side gitSide) {
	ui.Show(func() bool { return len(s.sideEntries(side)) > 0 }, func() {
		ui.Text(func() string {
			return title + " " + fmtInt(len(s.sideEntries(side)))
		}).Style(style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(style.Palette.TextMuted), style.Padding(2, 8, 2, 8))
		ui.For(func() []deploy.GitStatusEntry {
			return s.sideEntries(side)
		}, func(e deploy.GitStatusEntry) string {
			return e.Path + "\x00" + string(side)
		}, func(e deploy.GitStatusEntry) {
			s.changeRow(root, e, side == sideStaged)
		})
	})
}

// gitChangesList 是文件页左栏的变更区：回摘要的固定入口、三段分组的清单、
// 批量操作菜单。没有变更时给一张干净的卡片；提交按钮在清单区外
// 的 gitCommitBar，不随清单滚动。
func (s *Shell) gitChangesList(gitRoot string) {
	s.gitSummaryEntry()
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center)).Children(func() {
		ui.Text(locales.SectionGitChanges()).Style(style.FontSize(13), style.FontWeight(style.Bold))
		ui.Row().Style(style.Grow(1))
		ui.Show(func() bool {
			_ = s.srcRev.Get()
			return s.src.GitState().StashCount > 0
		}, func() {
			ui.Text(func() string {
				_ = s.srcRev.Get()
				return locales.GitStashCount(fmtInt(s.src.GitState().StashCount))
			}).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
		})
		ui.PopoverMenuButton("⋯", func(m *ui.Menu) {
			styleMenu(m)
			a := s.act()
			if a == nil {
				return
			}
			git := s.src.GitState()
			hasStaged := len(gitEntriesOn(git.Entries, sideStaged)) > 0
			hasWork := len(gitEntriesOn(git.Entries, sideUnstaged))+len(gitEntriesOn(git.Entries, sideUntracked)) > 0
			m.Item(locales.GitStageAll()).Disabled(!hasWork).OnClick(func() {
				s.gitOpToast("已暂存全部改动", func() error { return a.GitStageAll(gitRoot) })
			})
			m.Item(locales.GitUnstageAll()).Disabled(!hasStaged).OnClick(func() {
				s.gitOpToast("已取消暂存全部改动", func() error { return a.GitUnstageAll(gitRoot) })
			})
			m.Separator()
			m.Item(locales.GitStashPush()).Disabled(!hasWork && !hasStaged).OnClick(func() {
				s.gitOpToast("已储藏当前工作区", func() error { return a.GitStashPush(gitRoot) })
			})
			m.Item(locales.GitStashPop()).Disabled(git.StashCount == 0).OnClick(func() {
				s.gitOpToast("已恢复储藏", func() error { return a.GitStashPop(gitRoot) })
			})
		}).Style(
			style.Padding(4, 10),
			style.Radius(buttonPillRadius),
			style.Background(fillWell),
			style.BorderWidth(0),
			style.BorderColor(style.Transparent),
			style.Hover(style.Background(style.Palette.SurfaceHover)),
			style.Pressed(style.Radius(pressRadius), style.Scale(0.95)),
			ui.Animate(trButton),
		)
	})
	ui.Show(func() bool {
		_ = s.srcRev.Get()
		return len(s.src.GitState().Entries) == 0
	}, func() {
		s.gitCleanRow()
	}, func() {
		s.changeGroup(gitRoot, locales.GitStaged(), sideStaged)
		s.changeGroup(gitRoot, locales.GitUnstaged(), sideUnstaged)
		s.changeGroup(gitRoot, locales.GitUntracked(), sideUntracked)
	})
}

// gitCommitBar 是钉在变更清单区底部的提交按钮：清单滚动它不滚动，
// 有暂存才可用。位置恒定是因为「保存到 Git」是文件页最常用的动作，
// 变更一多就不该让用户先滚到底。
func (s *Shell) gitCommitBar(gitRoot string) {
	filledButton(locales.ActionCommit()).Style(style.Width(style.Fill)).Disabled(func() bool {
		return len(s.sideEntries(sideStaged)) == 0
	}).OnClick(func() {
		s.openGitCommit(gitRoot, gitEntriesOn(s.src.GitState().Entries, sideStaged))
	})
}

// gitOp 运行一个批量 Git 动作：清单刷新经 GitStatusEvent 回来，
// 错误上事件横幅。
func (s *Shell) gitOp(op func() error) {
	s.gitOpToast("", op)
}

// gitOpToast 是带反馈的 Git 动作：动作期间置 busy 让逐文件按钮显示忙态，
// 完成后恢复并给一条结果 Toast（success 为空则只报错）。
func (s *Shell) gitOpToast(success string, op func() error) {
	g := &s.git
	g.busy = true
	g.touch()
	updateAfter(func() func() {
		err := op()
		return func() {
			g.busy = false
			g.touch()
			if err != nil {
				s.eventErr.Set(err.Error())
				return
			}
			if success != "" {
				s.toastInfo(success, "")
			}
		}
	})
}

// gitDiffPane 是右栏的变更内容：文件头、语义摘要、双栏高亮差异、
// 逐文件操作。多行展示一律走 textview 的构造器。
func (s *Shell) gitDiffPane(gitRoot string) {
	g := &s.git
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Gap(6)).Children(func() {
		// 头部与状态行随清单和加载进度重建；栏内没有输入控件，重建无损。
		ui.Dynamic(func() {
			_ = s.srcRev.Get()
			_ = g.rev.Get()
			entry, found := s.gitSelectedEntry()
			if !found {
				desc(locales.GitDiffLoading())
				return
			}
			s.gitDiffHeader(gitRoot, entry)
			if g.textsErr != nil {
				// 读失败是可重试的边缘态：给重试入口，不把错误当成说明文字。
				textsErr := g.textsErr
				inlineBanner("danger", "读取文件差异失败", textsErr.Error(), "重试", func() {
					s.loadGitTexts(gitRoot, entry, g.selectedStage)
					g.touch()
				}, nil)
				return
			}
			if g.loading {
				desc(locales.GitDiffLoading())
				return
			}
			if g.texts.Old.Text == g.texts.New.Text && g.texts.New.Text != "" {
				desc(locales.GitNoDiff())
			}
		})
		// 每次加载落地都换一个 DiffState，diffGen 跟着变；查看器按那一代
		// 重挂载，显示与否由 diffShown 绑定，加载中与读失败不画差异。
		// 语义摘要在同一代里：查看器状态按文本缓存，天然跨重建存活。
		ui.DynamicOn(func() uint64 {
			_ = g.rev.Get()
			return g.diffGen
		}, func(uint64) {
			if g.diff == nil {
				return
			}
			entry, found := s.gitSelectedEntry()
			if found && strings.HasSuffix(entry.Path, ".scm") {
				// 显示与否与差异编辑器同一绑定：加载中两侧都退下，不留过期摘要。
				s.semSummaryLines(g.semEntriesOf(g.texts.Old.Text, g.texts.New.Text), 8, func() bool {
					return !g.diffShown()
				})
			}
			editor.DiffView(g.diff).Style(style.Width(style.Fill), style.Grow(1), style.Height(style.Fill)).Hidden(func() bool {
				return !g.diffShown()
			})
		})
		ui.AlertDialog(g.discardOpen, locales.ActionDiscard(), func() string {
			_ = g.rev.Get()
			return locales.GitDiscardMessage(g.discardEntry.Path)
		}, ui.AlertButton{Label: locales.ActionCancel()}, ui.AlertButton{
			Label:       locales.GitDiscardConfirm(),
			Destructive: true,
			OnClick: func() {
				s.discardGitChange(gitRoot, g.discardEntry)
			},
		})
	})
}

// gitDiffHeader 是变更内容的头部：路径、两侧切换（同一文件两边都有
// 改动时）、逐文件操作。
func (s *Shell) gitDiffHeader(gitRoot string, entry deploy.GitStatusEntry) {
	g := &s.git
	busy := func() bool {
		_ = g.rev.Get()
		return g.busy
	}
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
		ui.Text(entry.Path).Style(style.FontSize(14), style.FontWeight(style.Bold), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
		ui.Show(busy, func() {
			ui.Text("处理中…").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
		})
		if entry.Staged && entry.Unstaged {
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
			// 动作的反馈带上文件名与方向：暂存与取消暂存是一条 Toast 之隔。
			message := "已暂存 " + entry.Path
			if !stage {
				message = "已取消暂存 " + entry.Path
			}
			tonalButton(label).Disabled(busy).OnClick(func() {
				s.gitOpToast(message, func() error { return a.GitSetStaged(gitRoot, entry, stage) })
			})
			if !g.selectedStage && !entry.Untracked {
				dangerTextButton(locales.ActionDiscard()).Disabled(busy).OnClick(func() {
					g.discardEntry = entry
					g.discardOpen.Set(true)
				})
			}
		}
	})
}

// gitSummaryEntry 是变更清单顶部的固定入口：看过了某个变更或某个文件
// 之后，一键回到「待应用配置摘要」，不必再找路回来。
func (s *Shell) gitSummaryEntry() {
	active := func() bool {
		_ = s.srcRev.Get()
		_ = s.git.rev.Get()
		_ = s.config.rev.Get()
		return s.git.selectedPath == "" && s.config.codePath == ""
	}
	row := ui.ButtonBase().Style(
		style.Width(style.Fill),
		style.MinHeight(32),
		style.Padding(5, 10),
		style.Radius(buttonPillRadius),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.98)),
		style.Dynamic(func() style.Attr {
			if active() {
				return style.Of(
					style.Background(palSecondaryContainer),
					style.Hover(style.Background(style.Palette.Selection)),
				)
			}
			return style.Of(
				style.Background(style.Transparent),
				style.Hover(style.Background(style.Palette.SurfaceHover)),
			)
		}),
		ui.Animate(trNav),
	).OnClick(func() {
		s.git.selectedPath, s.git.selectedStage = "", false
		s.config.codePath, s.config.code = "", nil
		s.git.touch()
		s.config.touch()
	})
	row.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Icon(iconFiles).Style(style.Width(14), style.Height(14), style.TextColor(func() style.Color {
				if active() {
					return palOnSecondaryContainer()
				}
				return style.Palette.TextMuted
			}))
			ui.Text("待应用配置摘要").Style(
				style.FontSize(13),
				style.FontWeight(style.Medium),
				style.SingleLine(true),
				style.TextColor(func() style.Color {
					if active() {
						return palOnSecondaryContainer()
					}
					return palOnSurface()
				}),
			)
		})
	})
}

// gitCleanRow 是「没有变更」的清爽状态：绿色对勾加一行说明，
// 而不是干瘪的灰色单行。
func (s *Shell) gitCleanRow() {
	ui.Row().Style(
		style.Width(style.Fill),
		style.Align(style.Center),
		style.Gap(8),
		style.Padding(8, 12),
		style.Radius(wellRadius),
		style.Background(fillWell),
	).Children(func() {
		ui.Icon(iconCheck()).Style(style.Width(16), style.Height(16), style.TextColor(style.Palette.Success))
		ui.Text(locales.GitClean()).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
	})
}

// discardGitChange 确认后的丢弃：校验对象就是用户在工作区看到的
// 工作树文本。
func (s *Shell) discardGitChange(gitRoot string, entry deploy.GitStatusEntry) {
	a := s.act()
	if a == nil {
		return
	}
	expected := s.git.texts.New.Text
	s.gitOpToast("已丢弃 "+entry.Path+" 的改动", func() error {
		return a.Discard(gitRoot, entry, expected)
	})
}

// semDetailText 把语义变更装配成查看器文本：每条一行带符号的头（+ 新增、
// - 删除、~ 变更），下接叶子级结构细节，条目间空行。符号是 ASCII 并占
// 第 0 列：等宽字体里对齐扫描，复制出去也是可读的纯文本。limit 之后
// 的条目折叠为一行「还有 N 项」。返回文本与行数。
func semDetailText(entries []config.SemEntry, limit int) (string, int) {
	shown := len(entries)
	if shown > limit {
		shown = limit
	}
	var lines []string
	for i := 0; i < shown; i++ {
		e := entries[i]
		if len(lines) > 0 {
			lines = append(lines, "")
		}
		sign := '~'
		switch e.Change {
		case config.SemAdded:
			sign = '+'
		case config.SemRemoved:
			sign = '-'
		}
		lines = append(lines, string(sign)+" "+semKindLabel(e.Kind)+" "+e.Key)
		details, truncated := config.SemDetailLines(e)
		for _, d := range details {
			lines = append(lines, string(d.Sign)+" "+d.Text)
		}
		if truncated {
			lines = append(lines, "  …")
		}
	}
	if rest := len(entries) - shown; rest > 0 {
		if len(lines) > 0 {
			lines = append(lines, "")
		}
		lines = append(lines, "  "+locales.SemMore(fmtInt(rest)))
	}
	return strings.Join(lines, "\n"), len(lines)
}

// semDetailState 取一份摘要文本的查看器状态，按文本缓存：内容没变状态
// 跨重建存活，滚动位置不丢；内容变了本来就是另一份摘要，新状态是对的。
// map 有界：超量整体清空，预览状态重建无害。
func (s *Shell) semDetailState(text string) *editor.State {
	if s.semDetailStates == nil {
		s.semDetailStates = map[string]*editor.State{}
	}
	if len(s.semDetailStates) > 8 {
		s.semDetailStates = map[string]*editor.State{}
	}
	st := s.semDetailStates[text]
	if st == nil {
		st = newSemDetailPreview(text)
		s.semDetailStates[text] = st
	}
	return st
}

// semSummaryLines 把语义变更画成有界的只读查看器：高度按内容封顶六行，
// 更多行在块内滚动。摘要对布局是有界的，不会把差异编辑器挤出栏外。
// hidden 非空时按它显示与否（文件页与差异编辑器同进退）。
// semSummaryLines 挂语义变更摘要。默认折叠：每条一行紧凑文本（符号 +
// 种类 + 键，单行变更内联 "(key old → new)"），没有编辑器块；点击
// 「展开细节」换成带 Scheme 高亮的有界查看器，再点收回去。展开状态
// 按摘要文本缓存，内容没变不重置；hidden 为 nil 时始终可见。
func (s *Shell) semSummaryLines(entries []config.SemEntry, limit int, hidden func() bool) {
	if len(entries) == 0 {
		return
	}
	text, lines := semDetailText(entries, limit)
	if text == "" {
		return
	}
	expanded := s.semExpandedState(text)
	col := ui.Column().Style(style.Width(style.Fill), style.Gap(3)).Children(func() {
		// 折叠态竖向逐行：每条一行紧凑文本，封顶 limit 条，余下
		// 一条计数行。行在列里才竖排——放进 Row 会挤成一条横线
		// 互相截断。
		shown := entries
		if len(shown) > limit {
			shown = shown[:limit]
		}
		indices := make([]int, len(shown))
		for i := range indices {
			indices[i] = i
		}
		ui.For(func() []int { return indices }, func(i int) string {
			return fmtInt(i)
		}, func(i int) {
			e := shown[i]
			sign := '~'
			switch e.Change {
			case config.SemAdded:
				sign = '+'
			case config.SemRemoved:
				sign = '-'
			}
			line := string(sign) + " " + semKindLabel(e.Kind) + " " + e.Key
			if inline := config.SemInline(e); inline != "" {
				line += " " + inline
			}
			ui.Text(line).Style(
				style.Width(style.Fill), style.FontSize(12), style.SingleLine(true), style.Ellipsis("…"),
				style.TextColor(palOnSurfaceVariant),
			).Hidden(func() bool { return expanded.Get() })
		})
		if rest := len(entries) - limit; rest > 0 {
			ui.Text(locales.SemMore(fmtInt(rest))).Style(
				style.Width(style.Fill), style.FontSize(12), style.TextColor(palOnSurfaceVariant),
			).Hidden(func() bool { return expanded.Get() })
		}
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Padding(2, 0, 0, 0)).Children(func() {
			textButton(func() string {
				if expanded.Get() {
					return locales.SemCollapse()
				}
				return locales.SemExpand()
			}).OnClick(func() { expanded.Set(!expanded.Get()) })
		})
		ui.Show(func() bool { return expanded.Get() }, func() {
			ui.Box().Style(style.Width(style.Fill), style.NoShrink(true), style.Padding(4, 0, 0, 0), expandMotion()).Children(func() {
				editor.View(s.semDetailState(text)).Style(style.Width(style.Fill), style.Height(semDetailViewHeight(lines)))
			})
		})
	})
	if hidden != nil {
		col.Hidden(hidden)
	}
}

// semExpandedState 取一份摘要文本的展开信号，按文本缓存：内容与折叠
// 状态同身份，新摘要回到默认折叠。map 有界，超量整体清空。
func (s *Shell) semExpandedState(text string) *ui.Signal[bool] {
	if s.semExpanded == nil {
		s.semExpanded = map[string]*ui.Signal[bool]{}
	}
	if len(s.semExpanded) > 8 {
		s.semExpanded = map[string]*ui.Signal[bool]{}
	}
	sig := s.semExpanded[text]
	if sig == nil {
		sig = ui.NewSignal(s.semExpandAll)
		s.semExpanded[text] = sig
	}
	return sig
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
	g.commitOpen.Set(true)
	g.commitLoading = true
	g.commitTexts = nil
	g.commitSem = nil
	g.touch()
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
			g.touch()
		}
	})
}

// gitCommitDialog 是「保存到 Git」的确认：已暂存的文件、语义摘要、
// 提交信息。确认才真正提交。
func (s *Shell) gitCommitDialog() {
	g := &s.git
	// 提交的唯一路径：按钮、输入框的 Enter 与 Ctrl+Enter 都经它，
	// 空信息一律不提交。
	submit := func() {
		if strings.TrimSpace(g.commitMsg.Peek()) == "" {
			return
		}
		g.commitOpen.Set(false)
		s.commit(s.git.root)
	}
	ui.DialogBase(g.commitOpen, func(backdrop, panel ui.Element) {
		styleDialog(backdrop, panel, 560, style.MaxHeight(560))
		ui.Shortcut(ui.Ctrl, ui.KeyEnter, submit)
		ui.Text(locales.GitCommitTitle()).Style(style.FontWeight(style.Bold), style.FontSize(16))
		ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(360)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
				ui.Show(func() bool {
					_ = g.rev.Get()
					return g.commitLoading
				}, func() {
					desc(locales.GitDiffLoading())
				})
				ui.For(func() []gitCommitFile {
					_ = g.rev.Get()
					return g.commitTexts
				}, func(f gitCommitFile) string {
					return f.entry.Path
				}, func(f gitCommitFile) {
					gitCommitFileRow(f)
				})
				ui.Show(func() bool {
					_ = g.rev.Get()
					return len(g.commitSem) > 0
				}, func() {
					ui.Column().Style(style.Width(style.Fill), style.Padding(8, 10), style.Radius(controlRadius), style.Background(fillWell)).Children(func() {
						s.semSummaryLines(g.commitSem, 10, nil)
					})
				})
			})
		})
		valueInput(g.commitMsg).Placeholder(locales.GitCommitHint()).OnSubmit(submit).AutoFocus().Style(style.Width(style.Fill))
		// 保存与生效的分界说在前面：提交只是版本库动作，不重建系统。
		ui.Text("提交仅记录到 Git 版本库，不会立刻重建系统（需要生效请前往「部署」应用更改）。").Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant))
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Row().Style(style.Grow(1), style.Align(style.Center), style.Gap(6)).Children(func() {
				kbdBadge("Ctrl+Enter")
				ui.Text("提交").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
				kbdBadge("Esc")
				ui.Text("取消").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			})
			textButton(locales.ActionCancel()).OnClick(func() {
				g.commitOpen.Set(false)
			})
			filledButton(locales.ActionCommit()).Disabled(func() bool {
				return strings.TrimSpace(g.commitMsg.Get()) == ""
			}).OnClick(submit)
		})
	})
}

// gitCommitFileRow 是提交对话框里的一个文件行：状态字母、路径、行数
// 统计；文本读不到时补一行错误说明。
func gitCommitFileRow(f gitCommitFile) {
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
