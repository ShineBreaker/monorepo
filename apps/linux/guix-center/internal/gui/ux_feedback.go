// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"
	"sync"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/transfer"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// undoEntry 记录最近一次可通过快照链撤销的配置编辑。
// PrevHash 是本次编辑前的快照链顶端提交；执行撤销时调用 RestoreTo(PrevHash)，
// 恢复动作本身也会入快照链，保证任何撤销都无损可逆。
type undoEntry struct {
	Summary  string
	PrevHash string
	At       time.Time
}

// editDispatcher runs slow repository writes sequentially on a single worker
// goroutine while the UI stays completely responsive. When Shell.post is nil
// (offscreen shots and ui.NewTester unit tests), calls run synchronously.
type editDispatcher struct {
	mu       sync.Mutex
	nextID   uint64
	settled  uint64
	inFlight int
	queue    []func()
	running  bool
}

func (d *editDispatcher) allocID() uint64 {
	d.mu.Lock()
	d.nextID++
	id := d.nextID
	d.inFlight++
	d.mu.Unlock()
	return id
}

func (d *editDispatcher) markSettled(id uint64) {
	d.mu.Lock()
	if id > d.settled {
		d.settled = id
	}
	if d.inFlight > 0 {
		d.inFlight--
	}
	d.mu.Unlock()
}

func (d *editDispatcher) hasInFlight() bool {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.inFlight > 0
}

func (d *editDispatcher) settledID() uint64 {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.settled
}

func (d *editDispatcher) enqueue(fn func()) {
	d.mu.Lock()
	d.queue = append(d.queue, fn)
	if !d.running {
		d.running = true
		go d.loop()
	}
	d.mu.Unlock()
}

func (d *editDispatcher) loop() {
	for {
		d.mu.Lock()
		if len(d.queue) == 0 {
			d.running = false
			d.mu.Unlock()
			return
		}
		fn := d.queue[0]
		d.queue[0] = nil
		d.queue = d.queue[1:]
		d.mu.Unlock()
		fn()
	}
}

func (s *Shell) ensureEdits() *editDispatcher {
	if s.edits == nil {
		s.edits = &editDispatcher{}
	}
	return s.edits
}

// runAsync runs a repository/settings mutation off the UI thread when Shell.post
// is wired, and synchronously in headless unit tests.
func (s *Shell) runAsync(work func() error, onDone func(error)) {
	if s.post == nil {
		err := work()
		if onDone != nil {
			onDone(err)
		}
		return
	}
	d := s.ensureEdits()
	opID := d.allocID()
	post := s.post
	d.enqueue(func() {
		err := work()
		d.markSettled(opID)
		if onDone != nil {
			post(func() { onDone(err) })
		}
	})
}

// optimisticState 保存写入落盘并重新解析前的短暂乐观叠加状态：
// 点击移除或添加后当帧立即反映在界面上，ModelLoaded 重载完成仅清除已结算
// 的 opID（防止快速连点时第 1 次完成误清第 2 次在途操作），若失败则立即回滚。
type optimisticState struct {
	rev         *ui.Signal[int]
	removedKeys map[string]bool   // key: collID + "#" + itoa(index)
	removedOps  map[string]uint64 // key -> opID
	addedKeys   map[string]bool   // key: kind + ":" + name
	addedOps    map[string]uint64 // key -> opID
}

func newOptimisticState() optimisticState {
	return optimisticState{
		rev:         ui.NewSignal(0),
		removedKeys: map[string]bool{},
		removedOps:  map[string]uint64{},
		addedKeys:   map[string]bool{},
		addedOps:    map[string]uint64{},
	}
}

func (o *optimisticState) touch() {
	if o.rev != nil {
		o.rev.Update(func(n int) int { return n + 1 })
	}
}

func (o *optimisticState) markRemoved(keys ...string) {
	o.markRemovedOp(0, keys...)
}

func (o *optimisticState) markRemovedOp(opID uint64, keys ...string) {
	if len(keys) == 0 {
		return
	}
	if o.removedKeys == nil {
		o.removedKeys = map[string]bool{}
	}
	if o.removedOps == nil {
		o.removedOps = map[string]uint64{}
	}
	for _, k := range keys {
		o.removedKeys[k] = true
		o.removedOps[k] = opID
	}
	o.touch()
}

func (o *optimisticState) unmarkRemoved(keys ...string) {
	if len(keys) == 0 || len(o.removedKeys) == 0 {
		return
	}
	for _, k := range keys {
		delete(o.removedKeys, k)
		delete(o.removedOps, k)
	}
	o.touch()
}

func (o *optimisticState) markAdded(kind, name string) {
	o.markAddedOp(0, kind, name)
}

func (o *optimisticState) markAddedOp(opID uint64, kind, name string) {
	if name == "" {
		return
	}
	if o.addedKeys == nil {
		o.addedKeys = map[string]bool{}
	}
	if o.addedOps == nil {
		o.addedOps = map[string]uint64{}
	}
	k := kind + ":" + name
	o.addedKeys[k] = true
	o.addedOps[k] = opID
	o.touch()
}

func (o *optimisticState) unmarkAdded(kind, name string) {
	if name == "" || len(o.addedKeys) == 0 {
		return
	}
	k := kind + ":" + name
	delete(o.addedKeys, k)
	delete(o.addedOps, k)
	o.touch()
}

func (o *optimisticState) clearSettled(settledID uint64) {
	changed := false
	for k, id := range o.removedOps {
		if id <= settledID {
			delete(o.removedKeys, k)
			delete(o.removedOps, k)
			changed = true
		}
	}
	for k, id := range o.addedOps {
		if id <= settledID {
			delete(o.addedKeys, k)
			delete(o.addedOps, k)
			changed = true
		}
	}
	if changed {
		o.touch()
	}
}

func (o *optimisticState) clear() {
	if len(o.removedKeys) == 0 && len(o.addedKeys) == 0 {
		return
	}
	o.removedKeys = map[string]bool{}
	o.removedOps = map[string]uint64{}
	o.addedKeys = map[string]bool{}
	o.addedOps = map[string]uint64{}
	o.touch()
}

func (s *Shell) isOptimisticallyRemoved(collID string, index int) bool {
	if s.optimistic.rev != nil {
		_ = s.optimistic.rev.Get()
	}
	return s.optimistic.removedKeys[collID+"#"+itoa(index)]
}

func (s *Shell) isOptimisticallyAdded(kind, name string) bool {
	if s.optimistic.rev != nil {
		_ = s.optimistic.rev.Get()
	}
	return s.optimistic.addedKeys[kind+":"+name]
}

func (s *Shell) canSnapshotUndo() bool {
	if s.act() == nil {
		return false
	}
	gb, ok := s.src.(GitBacked)
	return ok && gb.RepoIsGit()
}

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

func (s *Shell) canUndo() bool {
	if s.undoRev != nil {
		_ = s.undoRev.Get()
	}
	return s.lastUndo.PrevHash != ""
}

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

// formatErrBanner converts raw error strings into structured What + Why + Next
// Step copy per docs/DESIGN.md §10.
func (s *Shell) formatErrBanner(fallbackTitle, raw string, dismiss func()) (title, body, actionLabel string, onAction func()) {
	low := strings.ToLower(raw)
	switch {
	case strings.Contains(raw, errs.ErrChangedExternally.Error()) || strings.Contains(raw, "sha256") || strings.Contains(raw, "外部"):
		return "文件已在外部被修改", "为避免覆盖外部改动，本次写入已安全中止（" + raw + "）。重新加载后可继续操作。", "重新加载", func() {
			dismiss()
			s.refreshWithFeedback()
		}
	case strings.Contains(raw, errs.ErrUnsupportedShape.Error()):
		return "当前结构暂不支持可视化编辑", "该表达式包含动态或复杂 Scheme 语法，请直接编辑源码以避免破坏结构。", "前往文件页", func() {
			dismiss()
			s.navigateTo("/config/files")
		}
	case strings.Contains(raw, errs.ErrNoGit.Error()):
		return "当前目录尚未启用 Git", "启用 Git 后可自动保留编辑快照、查看差异并支持一键撤销。", "前往设置", func() {
			dismiss()
			s.navigateTo("/settings")
		}
	case strings.Contains(low, "timeout") || strings.Contains(low, "connection refused") || strings.Contains(low, "no such host") || strings.Contains(low, "dial tcp"):
		return "网络请求失败", raw + " 请检查网络连接或设置页中的代理配置后重试。", "重试", func() {
			dismiss()
			s.refreshWithFeedback()
		}
	default:
		if fallbackTitle == "后台事件异常" {
			return fallbackTitle, raw, "刷新重试", func() {
				dismiss()
				s.refreshWithFeedback()
			}
		}
		return fallbackTitle, raw, "刷新状态", func() {
			dismiss()
			s.refreshWithFeedback()
		}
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
		icColor := textSuccess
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
					ui.Text(t.Description).Style(textStyleLabel(), style.TextColor(subFg), style.Wrap(true))
				}
			})
			if t.Action != "" {
				t.ActionButton().Style(
					style.MinHeight(minHeightControl),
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
			t.CloseButton().Label("关闭").Tooltip("关闭").Style(
				style.MinWidth(minHeightControl),
				style.MinHeight(minHeightControl),
				style.Align(style.Center),
				style.Justify(style.Center),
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

var copyText = func(text string) error {
	return mygo.Clipboard.Write(transfer.TextData(text))
}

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

type lastUndoProvider interface {
	LastWriteUndoHash() string
}

// recordUndoable runs a reversible configuration mutation and attaches an 8s
// Undo Toast pointing at the exact pre-edit snapshot. When the source provides
// LastWriteUndoHash (AppSource), zero git log calls occur; mocks fall back to
// Snapshots().
func (s *Shell) atomicUndoProvider() (lastUndoProvider, bool) {
	switch v := s.src.(type) {
	case AppSource:
		if v.App != nil {
			return v, true
		}
	case *AppSource:
		if v != nil && v.App != nil {
			return v, true
		}
	}
	return nil, false
}

func (s *Shell) recordUndoable(summary string, fn func() error) error {
	undoCapable := s.canSnapshotUndo()
	lp, hasAtomicUndo := s.atomicUndoProvider()
	var before string
	beforeKnown := false
	if undoCapable && !hasAtomicUndo {
		before, beforeKnown = s.currentSnapshotTip()
	}
	if err := fn(); err != nil {
		return err
	}
	if undoCapable {
		if hasAtomicUndo {
			if prev := lp.LastWriteUndoHash(); prev != "" {
				s.toastUndo(summary, prev)
				return nil
			}
		} else if beforeKnown {
			if prev := s.undoPointBefore(before); prev != "" {
				s.toastUndo(summary, prev)
				return nil
			}
		}
	}
	s.toastInfo(summary, "")
	return nil
}

// recordUndoableAsync runs a reversible config edit off the UI thread when
// Shell.post is wired, keeping optimistic feedback instant and reporting errors
// via rollback + top banner. In headless unit tests it executes synchronously.
func (s *Shell) recordUndoableAsync(summary string, rollback func(), fn func() error) {
	s.recordUndoableOptimistic(summary, nil, rollback, fn)
}

// recordUndoableOptimistic assigns a monotonic opID before calling mark on the
// UI thread, runs fn on the serialized background edit worker, and guarantees
// settled optimistic overlays are cleared even when ModelLoaded arrives before
// markSettled runs.
func (s *Shell) recordUndoableOptimistic(summary string, mark func(opID uint64), rollback func(), fn func() error) {
	if s.post == nil {
		if mark != nil {
			mark(0)
		}
		err := s.recordUndoable(summary, fn)
		if err != nil {
			if rollback != nil {
				rollback()
			}
			s.runOrReport(err)
		} else {
			s.runOrReport(nil)
		}
		return
	}
	undoCapable := s.canSnapshotUndo()
	lp, hasAtomicUndo := s.atomicUndoProvider()
	d := s.ensureEdits()
	opID := d.allocID()
	if mark != nil {
		mark(opID)
	}
	post := s.post
	d.enqueue(func() {
		var before string
		beforeKnown := false
		if undoCapable && !hasAtomicUndo {
			before, beforeKnown = s.currentSnapshotTip()
		}
		err := fn()
		var prev string
		if err == nil && undoCapable {
			if hasAtomicUndo {
				prev = lp.LastWriteUndoHash()
			} else if beforeKnown {
				prev = s.undoPointBefore(before)
			}
		}
		d.markSettled(opID)
		post(func() {
			if err != nil {
				if rollback != nil {
					rollback()
				}
				s.runOrReport(err)
				return
			}
			s.optimistic.clearSettled(opID)
			s.runOrReport(nil)
			if prev != "" {
				s.toastUndo(summary, prev)
			} else {
				s.toastInfo(summary, "")
			}
		})
	})
}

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

func (s *Shell) restoreSnapshotUndo(hash, summary string) bool {
	a := s.act()
	if a == nil || hash == "" {
		return false
	}
	if s.post == nil {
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
	s.runAsync(func() error { return a.RestoreTo(hash) }, func(err error) {
		if err != nil {
			s.eventErr.Set("撤销失败：" + err.Error())
			s.toastError("撤销失败", err.Error())
			return
		}
		if s.lastUndo.PrevHash == hash {
			s.setLastUndo(undoEntry{})
		}
		if summary != "" {
			s.toastInfo("已撤销："+summary, "")
		} else {
			s.toastInfo("已撤销上次更改", "")
		}
	})
	return true
}

func (s *Shell) undoLast() bool {
	if s.lastUndo.PrevHash == "" {
		return false
	}
	return s.restoreSnapshotUndo(s.lastUndo.PrevHash, s.lastUndo.Summary)
}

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
	s.recordUndoableAsync(label, nil, func() error {
		return a.RestoreTo(hash)
	})
	s.deploy.touch()
}
