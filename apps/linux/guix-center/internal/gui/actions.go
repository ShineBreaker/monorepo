// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strconv"
	"time"

	"github.com/shinebreaker/guix-center/locales"
)

// 页面动作：W6 阶段只启动作业条里的一个假作业，验证面板与状态流转；
// W7 由 app 适配器替换为真实调用。

func (s *Shell) startJob(title string) {
	s.job = &JobLine{Title: title, State: "running", Detail: locales.JobPreparing()}
	s.jobOpen = true
}

func (s *Shell) apply()        { s.startJob(locales.ActionApply()) }
func (s *Shell) applyHome()    { s.startJob(locales.ActionApplyHome()) }
func (s *Shell) commit()       { s.startJob(locales.ActionCommit()) }
func (s *Shell) discard()      {}
func (s *Shell) compare()      {}
func (s *Shell) rollback()     { s.startJob(locales.ActionRollback()) }
func (s *Shell) pull()         { s.startJob(locales.ActionPull()) }
func (s *Shell) lockChannels() { s.startJob(locales.ActionLockChannels()) }
func (s *Shell) gc()           { s.startJob(locales.ActionGC()) }
func (s *Shell) prune()        { s.startJob(locales.ActionPrune()) }
func (s *Shell) locateUpdate() { s.startJob(locales.ActionLocateUpdate()) }

func fmtInt(n int) string { return strconv.Itoa(n) }

func layerKey(name string) string {
	if name == locales.LayerName("home") {
		return "home"
	}
	return "system"
}

// tick finishes a fake job after a few seconds so the strip's states show.
func (s *Shell) tick(now time.Time) {}
