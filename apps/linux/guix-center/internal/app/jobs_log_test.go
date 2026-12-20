// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestJobLogKeepsWhatThePanelShows 作业日志留下面板看到的一切，不分输
// 出来自特权命令、插件动作还是作业体自己：每一行与最后的错误都在里
// 面，作业的路径唯一指向这一个文件。
func TestJobLogKeepsWhatThePanelShows(t *testing.T) {
	a := New()
	res := a.runSync(context.Background(), "回滚 system", true, func(ctx context.Context, w io.Writer) error {
		fmt.Fprintln(w, "── 回滚 结束 (退出码 1, 3 秒)")
		return errors.New("激活失败")
	})
	if res.LogPath == "" {
		t.Fatal("失败的作业没有日志")
	}
	data, err := os.ReadFile(res.LogPath)
	if err != nil {
		t.Fatal(err)
	}
	got := string(data)
	for _, want := range []string{`job "回滚 system"`, "── 回滚 结束 (退出码 1, 3 秒)", "! 激活失败", "# failed exit 1 "} {
		if !strings.Contains(got, want) {
			t.Errorf("job log lacks %q:\n%s", want, got)
		}
	}
	if jobs := a.Jobs(); len(jobs) != 1 || jobs[0].LogPath != res.LogPath {
		t.Errorf("job log path = %q, want the one file %q", jobs[0].LogPath, res.LogPath)
	}

	// 顺利结束的作业同样有日志，尾行记结局。
	res = a.runSync(context.Background(), "检查", false, func(ctx context.Context, w io.Writer) error {
		fmt.Fprint(w, "没有尾换行的最后一行")
		return nil
	})
	data, err = os.ReadFile(res.LogPath)
	if err != nil {
		t.Fatal(err)
	}
	if got := string(data); !strings.Contains(got, "没有尾换行的最后一行") || !strings.Contains(got, "# done exit 0 ") {
		t.Errorf("job log = %q, want the last line and the outcome", got)
	}
}

// TestJobLogFailureDoesNotBlockTheJob 日志建不出来时作业照跑：回滚这类
// 救火操作不能因为写不了日志而拒绝执行，面板留一行说明，路径为空。
func TestJobLogFailureDoesNotBlockTheJob(t *testing.T) {
	a := New()
	// 目录的位置被一个文件占着，建不出日志目录。
	blocked := filepath.Join(t.TempDir(), "jobs")
	if err := os.WriteFile(blocked, []byte("not a directory"), 0o644); err != nil {
		t.Fatal(err)
	}
	a.runner.LogDir = blocked
	res := a.runSync(context.Background(), "回滚 system", true, func(ctx context.Context, w io.Writer) error {
		fmt.Fprintln(w, "作业体照常运行")
		return nil
	})
	if res.Err != nil || res.LogPath != "" {
		t.Fatalf("result = %+v, want the job to run without a log", res)
	}
	jobs := a.Jobs()
	if lines := strings.Join(jobs[0].Lines, "\n"); !strings.Contains(lines, "作业日志未落盘") || !strings.Contains(lines, "作业体照常运行") {
		t.Errorf("panel lines = %q, want the notice and the job's own output", lines)
	}
}
