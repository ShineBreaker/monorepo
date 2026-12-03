// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strconv"

	"github.com/shinebreaker/guix-center/locales"
)

// 页面动作：Source 实现了 Actions 时转发给它，否则启动作业条里的一个
// 假作业，以便在 app 层接入前验证面板与状态流转。

func (s *Shell) act() Actions {
	if a, ok := s.src.(Actions); ok {
		return a
	}
	return nil
}

func (s *Shell) startJob(title string) {
	s.job = &JobLine{Title: title, State: "running", Detail: locales.JobPreparing()}
	s.jobOpen = true
}

func (s *Shell) fake() bool {
	if s.act() == nil {
		s.startJob(locales.JobPreparing())
		return true
	}
	return false
}

func (s *Shell) apply() {
	if a := s.act(); a != nil {
		_, _ = a.Apply()
		return
	}
	s.startJob(locales.ActionApply())
}
func (s *Shell) applyHome() {
	if a := s.act(); a != nil {
		_, _ = a.ApplyHome()
		return
	}
	s.startJob(locales.ActionApplyHome())
}
func (s *Shell) commit() {
	if a := s.act(); a != nil {
		_, _ = a.Commit(s.deploy.commitMsg)
		return
	}
	s.startJob(locales.ActionCommit())
}
func (s *Shell) discard() {
	if a := s.act(); a != nil {
		_ = a.Discard()
	}
}

// writeStaged 写入全部暂存；discardStaged 撤销一条。
func (s *Shell) writeStaged() {
	if a := s.act(); a != nil {
		if err := a.Write(); err != nil {
			s.lastErr = err
		}
	}
}

func (s *Shell) discardStaged(key string) {
	if a := s.act(); a != nil {
		a.DiscardStaged(key)
	}
}
func (s *Shell) compare() {}

// rollback 先弹确认框；confirmRollback 是确认后的动作。
func (s *Shell) rollback() {
	rows := s.src.History(s.deploy.layer)
	if s.deploy.compareB >= 0 && s.deploy.compareB < len(rows) {
		s.rollbackTo = rows[s.deploy.compareB].Number
		s.rollbackOpen = true
	}
}

func (s *Shell) confirmRollback() {
	if a := s.act(); a != nil {
		_, _ = a.RollBack(s.deploy.layer, s.rollbackTo)
		return
	}
	s.startJob(locales.ActionRollback())
}
func (s *Shell) pull()         { s.fake() }
func (s *Shell) lockChannels() { s.fake() }
func (s *Shell) gc() {
	if a := s.act(); a != nil {
		_, _ = a.GC()
		return
	}
	s.startJob(locales.ActionGC())
}
func (s *Shell) prune() {
	if a := s.act(); a != nil {
		_, _ = a.Prune()
		return
	}
	s.startJob(locales.ActionPrune())
}
func (s *Shell) locateUpdate() { s.fake() }
func (s *Shell) searchNow(kind string) {
	if a := s.act(); a != nil {
		q := s.config.softwareQuery
		if kind == "services" {
			q = s.config.serviceQuery
		}
		_ = a.RunSearch(kind, q)
	}
}
func (s *Shell) refresh() {
	if a := s.act(); a != nil {
		a.Refresh()
	}
}

func fmtInt(n int) string { return strconv.Itoa(n) }

func layerKey(name string) string {
	if name == locales.LayerName("home") {
		return "home"
	}
	return "system"
}
