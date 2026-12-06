// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/app"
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
		if _, err := a.Apply(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionApply())
}
func (s *Shell) applyHome() {
	if a := s.act(); a != nil {
		if _, err := a.ApplyHome(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionApplyHome())
}
func (s *Shell) commit() {
	if a := s.act(); a != nil {
		if _, err := a.Commit(s.deploy.commitMsg); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionCommit())
}
func (s *Shell) discard() {
	if a := s.act(); a != nil {
		if err := a.Discard(); err != nil {
			s.eventErr = err
		}
	}
}

func (s *Shell) compare() {}

// rollback 先弹确认框；confirmRollback 是确认后的动作。
func (s *Shell) rollback(to int) {
	s.rollbackJob = app.PreparedJob{}
	if a := s.act(); a != nil {
		job, err := a.PrepareRollBack(s.deploy.layer, to)
		if err != nil {
			s.eventErr = err
			return
		}
		s.rollbackJob = job
	}
	s.rollbackTo = to
	s.rollbackOpen = true
}

// confirmRestore 是恢复确认后的动作：同步写，几十毫秒量级，
// 出错上横幅。
func (s *Shell) confirmRestore() {
	if a := s.act(); a != nil {
		s.deploy.restoreErr = nil
		if err := a.RestoreTo(s.deploy.restoreHash); err != nil {
			s.deploy.restoreErr = err
		}
	}
}

func (s *Shell) confirmRollback() {
	if s.rollbackJob.Start != nil {
		s.rollbackJob.Start()
		s.rollbackJob = app.PreparedJob{}
		return
	}
	s.startJob(locales.ActionRollback())
}

// pull / lockChannels / locateUpdate 的返回错误上事件横幅；作业错误
// 在作业面板。
func (s *Shell) pull() {
	if a := s.act(); a != nil {
		if _, err := a.PullChannels(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionPull())
}
func (s *Shell) lockChannels() {
	if a := s.act(); a != nil {
		if err := a.LockChannels(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionLockChannels())
}
func (s *Shell) gc() {
	if a := s.act(); a != nil {
		if _, err := a.GC(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionGC())
}
func (s *Shell) prune() {
	if a := s.act(); a != nil {
		if _, err := a.Prune(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionPrune())
}

// formatAll 是维护页「格式化所有文件」的执行：重写全部受管文件，
// 逐文件入快照链；跳过的文件在事件里点名。
func (s *Shell) formatAll() {
	a := s.act()
	if a == nil {
		return
	}
	fa, ok := a.(interface {
		FormatFiles() ([]string, error)
	})
	if !ok {
		return
	}
	skipped, err := fa.FormatFiles()
	if err != nil {
		s.eventErr = err
		return
	}
	if len(skipped) > 0 {
		s.eventErr = fmt.Errorf("%s", locales.FormatSkipped(strings.Join(skipped, ", ")))
	}
}

func (s *Shell) locateUpdate() {
	if a := s.act(); a != nil {
		if _, err := a.LocateUpdate(); err != nil {
			s.eventErr = err
		}
		return
	}
	s.startJob(locales.ActionLocateUpdate())
}
func (s *Shell) searchNow(kind string) {
	if a := s.act(); a != nil {
		q := s.config.softwareQuery
		if kind == "services" {
			q = s.config.serviceQuery
		}
		if err := a.RunSearch(kind, q); err != nil {
			s.eventErr = err
		}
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
