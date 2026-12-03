// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package errs holds the sentinel errors that cross package boundaries.
// Wrap them with %w and add the position or the name in the message.
package errs

import "errors"

// ErrNotImplemented is returned by the stubs of packages whose task is
// still open. Nothing in a released build may return it.
var ErrNotImplemented = errors.New("尚未实现")

// ErrNotSupportedShape says a form did not have the shape a setting
// declared, so the edit was refused rather than guessed.
var ErrUnsupportedShape = errors.New("配置的形状与声明不符")

// ErrValidation says an edit failed a check: unbalanced parentheses, a
// value outside an enum, an empty item.
var ErrValidation = errors.New("编辑未通过校验")

// ErrNotFound says a file, define, field, service or generation is absent.
var ErrNotFound = errors.New("未找到")

// ErrChangedExternally says a file changed on disk since it was loaded;
// the caller reloads and asks the user what to keep.
var ErrChangedExternally = errors.New("文件已被外部修改")

// ErrStagedConflict says a staged edit touches text that changed on disk.
var ErrStagedConflict = errors.New("暂存的改动与外部修改冲突")

// ErrNotWhitelisted says a command asked for privilege the helper never
// grants.
var ErrNotWhitelisted = errors.New("命令不在特权白名单内")

// ErrNoAuthAgent says polkit could not prompt because no authentication
// agent is registered in the session.
var ErrNoAuthAgent = errors.New("polkit 认证代理不可用")

// ErrElevationDenied says the user cancelled the polkit dialog or the
// password was rejected three times.
var ErrElevationDenied = errors.New("提权被拒绝或取消")

// ErrCancelled says a job was cancelled before it ended.
var ErrCancelled = errors.New("已取消")

// ErrNoGit says the config repository is not a git repository; the Git
// page stays empty.
var ErrNoGit = errors.New("配置仓库不是 Git 仓库")
