// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"testing"

	"github.com/shinebreaker/guix-center/internal/testenv"
)

// TestMain 把缓存目录指到临时目录：本包的测试会启动作业，作业日志
// 与命令日志不隔开的话每次 go test 都写进用户的 ~/.cache。
func TestMain(m *testing.M) { testenv.Main(m) }
