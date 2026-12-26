// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/guixstate"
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
	s.job.Set(&JobLine{Title: title, State: "running", Detail: locales.JobPreparing()})
	s.jobOpen.Set(true)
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
			s.eventErr.Set(err.Error())
		}
		return
	}
	s.startJob(locales.ActionApply())
}
func (s *Shell) applyHome() {
	if a := s.act(); a != nil {
		if _, err := a.ApplyHome(); err != nil {
			s.eventErr.Set(err.Error())
		}
		return
	}
	s.startJob(locales.ActionApplyHome())
}
func (s *Shell) commit(root string) {
	if a := s.act(); a != nil {
		if _, err := a.Commit(root, s.git.commitMsg.Peek()); err != nil {
			s.eventErr.Set(err.Error())
			return
		}
		// 提交成功的信息是一次性的：清空输入框，下一次打开对话框
		// 看到的是空白而不是上次的草稿。失败的提交保留草稿，
		// 用户改完再交不用重敲。
		s.git.commitMsg.Set("")
		return
	}
	s.startJob(locales.ActionCommit())
}

// rollback 先弹确认框；confirmRollback 是确认后的动作。
func (s *Shell) rollback(layer guixstate.Layer, to int) {
	s.rollbackJob = app.PreparedJob{}
	if a := s.act(); a != nil {
		job, err := a.PrepareRollBack(layer, to)
		if err != nil {
			s.eventErr.Set(err.Error())
			return
		}
		s.rollbackJob = job
	}
	s.rollbackTo = to
	s.rollbackOpen.Set(true)
}

// confirmRestore 是恢复确认后的动作：同步写，几十毫秒量级，
// 出错上横幅。
func (s *Shell) confirmRestore() {
	if a := s.act(); a != nil {
		hash := s.deploy.restoreHash
		s.deploy.restoreErr = nil
		s.runAsync(func() error { return a.RestoreTo(hash) }, func(err error) {
			if err != nil {
				s.deploy.restoreErr = err
			}
			s.deploy.touch()
		})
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
// 在作业面板。勾选过的频道决定 pull 的范围：勾了几个就只更新这几个，
// 其余钉在当前部署的提交；什么都不勾是全量更新。
func (s *Shell) pull() {
	if a := s.act(); a != nil {
		if _, err := a.PullChannels(s.deploy.chanSel...); err != nil {
			s.eventErr.Set(err.Error())
		}
		return
	}
	s.startJob(locales.ActionPull())
}

// refreshChannel 是行内刷新：只更新这一个频道，其余钉住。
func (s *Shell) refreshChannel(name string) {
	if a := s.act(); a != nil {
		if _, err := a.PullChannels(name); err != nil {
			s.eventErr.Set(err.Error())
		}
		return
	}
	s.startJob(locales.ActionPull())
}

// refreshIndexCache 手动重建频道索引缓存。
func (s *Shell) refreshIndexCache() {
	if a := s.act(); a != nil {
		if _, err := a.RefreshIndexesJob(); err != nil {
			s.eventErr.Set(err.Error())
		}
	}
}

func (s *Shell) lockChannels() {
	if a := s.act(); a != nil {
		s.toastInfo("正在锁定当前频道版本…", "")
		s.recordUndoableAsync("已锁定当前频道版本（channel.lock）", nil, func() error {
			return a.LockChannels()
		})
		return
	}
	s.startJob(locales.ActionLockChannels())
}

// removeChannel 移除 channels.scm 中的一个频道声明：仓库有快照链保护时
// 直接执行并给撤销 Toast，否则先弹确认框再删。
func (s *Shell) removeChannel(name string) {
	if !s.canSnapshotUndo() {
		s.deploy.chanRemoveName = name
		s.deploy.chanRemoveOpen.Set(true)
		return
	}
	s.executeChannelRemoval(name)
}

// confirmRemoveChannel 执行确认过的频道移除。
func (s *Shell) confirmRemoveChannel() {
	s.deploy.chanRemoveOpen.Set(false)
	name := s.deploy.chanRemoveName
	s.deploy.chanRemoveName = ""
	if name == "" {
		return
	}
	s.executeChannelRemoval(name)
}

// executeChannelRemoval 从 channels.scm 删除声明并挂可撤销记录。
func (s *Shell) executeChannelRemoval(name string) {
	a := s.act()
	if a == nil {
		return
	}
	s.recordUndoableAsync("已移除频道 "+name, nil, func() error {
		return a.RemoveChannel(name)
	})
}
func (s *Shell) gc() {
	if a := s.act(); a != nil {
		if _, err := a.GC(); err != nil {
			s.eventErr.Set(err.Error())
		}
		return
	}
	s.startJob(locales.ActionGC())
}
func (s *Shell) prune() {
	if a := s.act(); a != nil {
		if _, err := a.Prune(); err != nil {
			s.eventErr.Set(err.Error())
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
	var skipped []string
	s.recordUndoableAsync("已格式化全部受管文件", nil, func() error {
		var err error
		skipped, err = fa.FormatFiles()
		if err == nil && len(skipped) > 0 {
			s.eventErr.Set(locales.FormatSkipped(strings.Join(skipped, ", ")))
		}
		return err
	})
}

func (s *Shell) locateUpdate() {
	if a := s.act(); a != nil {
		if _, err := a.LocateUpdate(); err != nil {
			s.eventErr.Set(err.Error())
		}
		return
	}
	s.startJob(locales.ActionLocateUpdate())
}
func (s *Shell) refresh() {
	s.src.RefreshFiles()
	if a := s.act(); a != nil {
		a.Refresh()
	}
}

// refreshWithFeedback 触发仓库与实时状态刷新，并弹出轻量状态反馈。
func (s *Shell) refreshWithFeedback() {
	s.refresh()
	s.toastInfo("正在刷新仓库与系统状态…", "")
}

func fmtInt(n int) string { return strconv.Itoa(n) }
