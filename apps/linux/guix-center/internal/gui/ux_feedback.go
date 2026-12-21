// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/transfer"
	"github.com/egoist/mygo/ui"
)

// undoEntry 记录最近一次可通过快照链撤销的配置编辑。
// PrevHash 是本次编辑前的快照链顶端提交；执行撤销时调用 RestoreTo(PrevHash)，
// 恢复动作本身也会入快照链，保证任何撤销都无损可逆。
type undoEntry struct {
	Summary  string
	PrevHash string
	At       time.Time
}

// optimisticState 保存写入落盘并重新解析前的短暂乐观叠加状态：
// 点击移除或添加后当帧立即反映在界面上，ModelLoaded 重载完成即清空，
// 若写入失败则立刻回滚，消除「点了没反应」的滞涩感。
type optimisticState struct {
	rev         *ui.Signal[int]
	removedKeys map[string]bool // key: collID + "#" + itoa(index)
	addedKeys   map[string]bool // key: kind + ":" + name
}

func newOptimisticState() optimisticState {
	return optimisticState{
		rev:         ui.NewSignal(0),
		removedKeys: map[string]bool{},
		addedKeys:   map[string]bool{},
	}
}

func (o *optimisticState) touch() {
	if o.rev != nil {
		o.rev.Update(func(n int) int { return n + 1 })
	}
}

func (o *optimisticState) markRemoved(keys ...string) {
	if len(keys) == 0 {
		return
	}
	if o.removedKeys == nil {
		o.removedKeys = map[string]bool{}
	}
	for _, k := range keys {
		o.removedKeys[k] = true
	}
	o.touch()
}

func (o *optimisticState) unmarkRemoved(keys ...string) {
	if len(keys) == 0 || len(o.removedKeys) == 0 {
		return
	}
	for _, k := range keys {
		delete(o.removedKeys, k)
	}
	o.touch()
}

func (o *optimisticState) markAdded(kind, name string) {
	if name == "" {
		return
	}
	if o.addedKeys == nil {
		o.addedKeys = map[string]bool{}
	}
	o.addedKeys[kind+":"+name] = true
	o.touch()
}

func (o *optimisticState) unmarkAdded(kind, name string) {
	if name == "" || len(o.addedKeys) == 0 {
		return
	}
	delete(o.addedKeys, kind+":"+name)
	o.touch()
}

func (o *optimisticState) clear() {
	if len(o.removedKeys) == 0 && len(o.addedKeys) == 0 {
		return
	}
	o.removedKeys = map[string]bool{}
	o.addedKeys = map[string]bool{}
	o.touch()
}

// isOptimisticallyRemoved 报告某个集合条目是否已在当前帧被乐观标记为移除。
// 视图调用它会订阅 optimistic.rev，点击移除后无需等待后台重载即可隐藏该条目。
func (s *Shell) isOptimisticallyRemoved(collID string, index int) bool {
	if s.optimistic.rev != nil {
		_ = s.optimistic.rev.Get()
	}
	return s.optimistic.removedKeys[collID+"#"+itoa(index)]
}

// isOptimisticallyAdded 报告目录搜索中的某项是否已在当前帧被乐观标记为已添加。
func (s *Shell) isOptimisticallyAdded(kind, name string) bool {
	if s.optimistic.rev != nil {
		_ = s.optimistic.rev.Get()
	}
	return s.optimistic.addedKeys[kind+":"+name]
}

// canSnapshotUndo 报告当前数据源是否支持基于 Git 快照链的即时撤销。
// 仅在存在可执行 Actions 且仓库已启用 Git 快照链时返回 true；
// 非 Git 仓库或离线假数据源返回 false，删除等动作自动回退到确认对话框，保证安全。
func (s *Shell) canSnapshotUndo() bool {
	if s.act() == nil {
		return false
	}
	gb, ok := s.src.(GitBacked)
	return ok && gb.RepoIsGit()
}

// currentSnapshotTip 读取当前编辑快照链的顶端提交哈希；ok 报告读取是否成功，
// 空链成功时返回空串。
func (s *Shell) currentSnapshotTip() (tip string, ok bool) {
	snaps, err := s.src.Snapshots()
	if err != nil {
		return "", false
	}
	if len(snaps) == 0 {
		return "", true
	}
	return snaps[0].Hash, true
}

// canUndo 报告是否存在可一键撤销的最近一次配置编辑（带信号依赖，供顶栏与命令面板跟踪）。
func (s *Shell) canUndo() bool {
	if s.undoRev != nil {
		_ = s.undoRev.Get()
	}
	return s.lastUndo.PrevHash != ""
}

// undoSummary 返回最近一次可撤销编辑的人话摘要。
func (s *Shell) undoSummary() string {
	if s.undoRev != nil {
		_ = s.undoRev.Get()
	}
	return s.lastUndo.Summary
}

func (s *Shell) setLastUndo(entry undoEntry) {
	s.lastUndo = entry
	if s.undoRev != nil {
		s.undoRev.Update(func(n int) int { return n + 1 })
	}
}

// setupToastViewport 接管窗口底部 Toast 浮层，使用与画布协调的 MD3E 抬升弹层面与弹簧动效。
func (s *Shell) setupToastViewport() {
	ui.ToastViewportBase(func(v ui.Element) {
		v.Style(
			style.Position(style.Absolute),
			style.ZIndex(zLayerToast),
			style.Bottom(floatMargin),
			style.Left(style.Percent(50)),
			style.TranslatePercent(-50, 0),
			style.Align(style.Center),
			style.Gap(gapTight),
		)
	}, func(t ui.ToastParts) {
		isErr := t.Type == "error"
		bg := fillOverlay
		fg := textPrimary
		subFg := textSecondary
		border := borderHairline
		ic := iconCheck
		icColor := textAccent
		if isErr {
			bg = palErrorContainer
			fg = palOnErrorContainer
			subFg = palOnErrorContainer
			border = palError
			ic = iconAlert
			icColor = palError
		}
		t.Root.Style(
			style.Direction(style.Horizontal),
			style.Align(style.Center),
			style.Gap(cardGap),
			style.Padding(padInset, cardPadding),
			style.MaxWidth(440),
			style.Radius(popoverRadius),
			elevToast(bg, border),
			style.TextColor(fg),
			toastMotion(),
		).Children(func() {
			ui.Icon(ic).Style(iconSize(iconMD), style.TextColor(icColor))
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
				ui.Text(t.Title).Style(textStyleBodyMedium(), style.TextColor(fg))
				if t.Description != "" {
					ui.Text(t.Description).Style(style.FontSize(fontLabel), style.TextColor(subFg), style.Wrap(true))
				}
			})
			if t.Action != "" {
				t.ActionButton().Style(
					style.Padding(padControlY, padControlX),
					style.Radius(buttonPillRadius),
					style.Background(palPrimaryContainer),
					style.TextColor(palOnPrimaryContainer),
					style.Hover(style.Opacity(0.9)),
					style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
					ui.Animate(trButton),
				).Children(func() {
					ui.Text(t.Action).Style(textStyleLabel(), style.NoWrap(true))
				})
			}
			t.CloseButton().Label("关闭").Style(
				style.Padding(padControlY),
				style.Radius(buttonPillRadius),
				style.Background(style.Transparent),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Radius(pressRadius), style.Scale(0.92)),
				ui.Animate(trButton),
			).Children(func() {
				ui.Icon(iconClose).Style(iconSize(iconSM), style.TextColor(subFg))
			})
		})
	})
}

// copyText 把文本放进剪贴板。是变量为了让测试替换：没有 App.Run 时
// MyGo 的剪贴板会 panic。
var copyText = func(text string) error {
	return mygo.Clipboard.Write(transfer.TextData(text))
}

// toastInfo 弹出轻量操作反馈提示，无窗口上下文（如纯逻辑单元测试）时静默跳过。
func (s *Shell) toastInfo(title, description string) {
	if s.ctx == nil || title == "" {
		return
	}
	s.ctx.AddToast(ui.Toast{
		ID:          title,
		Title:       title,
		Description: description,
		Timeout:     4 * time.Second,
	})
}

// toastError 弹出错误提示；重要操作失败仍应配合横幅展示完整原因。
func (s *Shell) toastError(title, description string) {
	if s.ctx == nil || title == "" {
		return
	}
	s.ctx.AddToast(ui.Toast{
		ID:          title,
		Title:       title,
		Description: description,
		Type:        "error",
		Timeout:     6 * time.Second,
	})
}

// toastUndo 记录可撤销快照并弹出带「撤销」动作的 8 秒 Toast（悬停自动暂停倒计时）。
func (s *Shell) toastUndo(summary, prevHash string) {
	if prevHash == "" {
		s.toastInfo(summary, "")
		return
	}
	s.setLastUndo(undoEntry{
		Summary:  summary,
		PrevHash: prevHash,
		At:       time.Now(),
	})
	if s.ctx == nil {
		return
	}
	s.ctx.AddToast(ui.Toast{
		ID:      "undo-" + prevHash,
		Title:   summary,
		Action:  "撤销",
		Timeout: 8 * time.Second,
		OnAction: func() {
			s.restoreSnapshotUndo(prevHash, summary)
		},
	})
}

// recordUndoable 在执行可逆配置编辑前记下当前快照链顶端，编辑成功后
// 自动挂载撤销入口与 Toast 反馈。编辑过程可能先补拍「外部改动」基线
// 再拍写入快照，因此撤销点从编辑后的链上回推，而不是沿用编辑前的顶端。
func (s *Shell) recordUndoable(summary string, fn func() error) error {
	var before string
	beforeKnown := false
	undoCapable := s.canSnapshotUndo()
	if undoCapable {
		before, beforeKnown = s.currentSnapshotTip()
	}
	if err := fn(); err != nil {
		return err
	}
	if undoCapable && beforeKnown {
		if prev := s.undoPointBefore(before); prev != "" {
			s.toastUndo(summary, prev)
			return nil
		}
	}
	s.toastInfo(summary, "")
	return nil
}

// undoPointBefore 从编辑后的快照链回推本次编辑开始前的工作树状态。
// 编辑过程新增的最早快照是补拍的基线（外部改动或初始状态）时，撤销点
// 就是这条基线；否则撤销点是编辑前的链顶。批量编辑会产生多条写入快照，
// 不能把其中的中间快照当作撤销点。
func (s *Shell) undoPointBefore(before string) string {
	snaps, err := s.src.Snapshots()
	if err != nil || len(snaps) == 0 {
		return ""
	}
	if before == "" {
		oldest := snaps[len(snaps)-1]
		if oldest.Subject == "初始状态" {
			return oldest.Hash
		}
		return ""
	}
	idx := -1
	for i, sn := range snaps {
		if sn.Hash == before {
			idx = i
			break
		}
	}
	if idx < 0 {
		return ""
	}
	if idx == 0 {
		return before
	}
	oldestNew := snaps[idx-1]
	if oldestNew.Subject == "外部改动" {
		return oldestNew.Hash
	}
	return before
}

// restoreSnapshotUndo 执行回退到指定历史快照，并给出反馈 Toast。
func (s *Shell) restoreSnapshotUndo(hash, summary string) bool {
	a := s.act()
	if a == nil || hash == "" {
		return false
	}
	if err := a.RestoreTo(hash); err != nil {
		s.eventErr.Set("撤销失败：" + err.Error())
		s.toastError("撤销失败", err.Error())
		return false
	}
	if s.lastUndo.PrevHash == hash {
		s.setLastUndo(undoEntry{})
	}
	if summary != "" {
		s.toastInfo("已撤销："+summary, "")
	} else {
		s.toastInfo("已撤销上次更改", "")
	}
	return true
}

// undoLast 撤销最近一次通过 GUI 触发的配置编辑（绑定 Ctrl+Z 与顶栏/命令面板撤销入口）。
func (s *Shell) undoLast() bool {
	if s.lastUndo.PrevHash == "" {
		return false
	}
	return s.restoreSnapshotUndo(s.lastUndo.PrevHash, s.lastUndo.Summary)
}

// restoreDirectOrConfirm 恢复到编辑历史中的某个快照：
// 当仓库具备快照链时，恢复动作自身也会入链（完全可逆），直接执行并弹出「撤销」Toast，
// 遵循「撤销优于确认」；无快照链保护时回退到确认对话框。
func (s *Shell) restoreDirectOrConfirm(hash, subject string) {
	if hash == "" {
		return
	}
	if !s.canSnapshotUndo() {
		s.deploy.restoreHash = hash
		s.deploy.restoreOpen.Set(true)
		return
	}
	a := s.act()
	if a == nil {
		return
	}
	label := "已恢复到快照"
	if subject != "" {
		label = "已恢复：" + subject
	}
	s.deploy.restoreErr = nil
	if err := s.recordUndoable(label, func() error {
		return a.RestoreTo(hash)
	}); err != nil {
		s.deploy.restoreErr = err
		s.toastError("恢复快照失败", err.Error())
	}
	s.deploy.touch()
}
