// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

package cli

import (
	"bytes"
	"context"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/cmdline"
	"github.com/shinebreaker/guix-center/internal/testenv"
)

// 端到端：命令行在受控假机器上跑完整作业链。假 guix 应答一切、假
// sudo/helper 完成提权链，断言落在调用日志、提交与退出码上。改写
// 进程级环境，全部测试串行。

// e2e 在假机器上跑一条命令行，返回退出码与两侧输出。
func e2e(t *testing.T, e *testenv.Env, args ...string) (int, string, string) {
	t.Helper()
	var out, errOut bytes.Buffer
	full := append([]string{}, args...)
	full = append(full, "--repo", e.Repo)
	code := Run(full, &out, &errOut)
	return code, out.String(), errOut.String()
}

// allowPassword 让密码问答直接回答给定密码；空密码即取消。
func allowPassword(t *testing.T, password string) {
	t.Helper()
	old := readPassword
	readPassword = func(io.Writer) (string, error) { return password, nil }
	t.Cleanup(func() { readPassword = old })
}

func TestE2EPull(t *testing.T) {
	e := testenv.New(t)
	code, out, errOut := e2e(t, e, "pull")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !e.Ran("pull --channels=") {
		t.Errorf("guix pull never ran:\n%s", e.Log())
	}
	// pull 不带特权：链上没有 sudo 与 helper。
	if e.Ran("sudo ") || e.Ran("helper ") {
		t.Errorf("pull must not elevate:\n%s", e.Log())
	}
	if strings.Contains(e.Log(), "--allow-downgrades") == false {
		t.Errorf("pull should carry --allow-downgrades:\n%s", e.Log())
	}
}

func TestE2ERebuild(t *testing.T) {
	e := testenv.New(t)
	allowPassword(t, "test-password")
	code, out, errOut := e2e(t, e, "rebuild")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !e.Ran("system reconfigure") {
		t.Errorf("reconfigure never ran:\n%s", e.Log())
	}
	// 系统步是特权的：经 sudo 进助手会话。
	if !e.Ran("sudo ") {
		t.Errorf("rebuild should elevate through sudo:\n%s", e.Log())
	}
	// 成功后 locate 数据库更新跟上。
	if !e.Ran("locate --update") {
		t.Errorf("locate --update missing after rebuild:\n%s", e.Log())
	}
	// 部署基线快照写进了历史链：refs/guix-center/history 带部署标记。
	tip := gitLog(t, e.Repo, "refs/guix-center/history")
	if !strings.Contains(tip, "部署基线: system") {
		t.Errorf("deployed baseline mark missing in history:\n%s", tip)
	}
}

// TestE2ERebuildUsesSudoDespitePolkitSetting verifies the CLI forces sudo:
// a saved polkit-only elevation setting neither invokes pkexec nor blocks
// the terminal password prompt.
func TestE2ERebuildUsesSudoDespitePolkitSetting(t *testing.T) {
	e := testenv.New(t)
	settings := filepath.Join(e.Home, ".config", "guix-center", "settings.json")
	if err := os.WriteFile(settings, []byte(`{"elevation":"polkit"}`+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	allowPassword(t, "test-password")
	code, out, errOut := e2e(t, e, "rebuild")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !e.Ran("sudo ") {
		t.Errorf("rebuild should elevate through sudo:\n%s", e.Log())
	}
	if strings.Contains(out+errOut, "pkexec") || strings.Contains(out+errOut, "no authentication agent") {
		t.Errorf("rebuild should not try polkit:\nstdout: %s\nstderr: %s", out, errOut)
	}
}

func TestE2ERebuildDenied(t *testing.T) {
	e := testenv.New(t)
	allowPassword(t, "") // 用户取消密码框
	code, _, _ := e2e(t, e, "rebuild")
	if code != 3 {
		t.Fatalf("exit %d, want 3 (提权被拒)", code)
	}
	if e.Ran("system reconfigure") {
		t.Errorf("reconfigure must not run after denial:\n%s", e.Log())
	}
}

func TestE2ERebuildFailure(t *testing.T) {
	e := testenv.New(t)
	allowPassword(t, "test-password")
	e.Fail("system")
	code, _, errOut := e2e(t, e, "rebuild")
	if code != 1 {
		t.Fatalf("exit %d, want 1: %s", code, errOut)
	}
	// 失败时点名作业完整日志的路径；特权命令的输出只经面板，日志里
	// 留着它。
	lines := strings.Split(strings.TrimSpace(errOut), "\n")
	logPath, ok := strings.CutPrefix(lines[len(lines)-1], "完整日志: ")
	if !ok {
		t.Fatalf("stderr should end with the job's log path:\n%s", errOut)
	}
	data, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatalf("job log %s: %v", logPath, err)
	}
	if !strings.Contains(string(data), "injected failure") {
		t.Errorf("job log lacks the privileged command's output:\n%s", data)
	}
	tip := gitLog(t, e.Repo, "refs/guix-center/history")
	if strings.Contains(tip, "部署基线") {
		t.Errorf("failed deploy must not record a baseline:\n%s", tip)
	}
}

func TestE2EHome(t *testing.T) {
	e := testenv.New(t)
	e.WriteHomeEntry()
	code, out, errOut := e2e(t, e, "home")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !e.Ran("home reconfigure") {
		t.Errorf("home reconfigure never ran:\n%s", e.Log())
	}
	if e.Ran("sudo ") {
		t.Errorf("home must not elevate:\n%s", e.Log())
	}
	// 命令行是 headless：部署后不得再启动后台机器状态采集，否则命令
	// 返回后 guix 进程仍写 HOME，测试清理临时目录时撞上。
	if e.Ran("list-generations") {
		t.Errorf("headless home must not start a background state scan:\n%s", e.Log())
	}
}

func TestE2EHomeWithoutEntry(t *testing.T) {
	e := testenv.New(t)
	code, _, errOut := e2e(t, e, "home")
	if code != 1 {
		t.Fatalf("exit %d, want 1", code)
	}
	if !strings.Contains(errOut, "没有独立的 Home 入口") {
		t.Errorf("stderr should explain: %s", errOut)
	}
}

func TestE2EUpdate(t *testing.T) {
	e := testenv.New(t)
	// describe 给出比 lock 新的提交：锁必须刷新，且自动提交。
	updated := strings.Replace(testenv.DefaultLock, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 1)
	e.SteerDescribe(updated)
	code, out, errOut := e2e(t, e, "update", "--guix")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	lock := readRepoFile(t, e.Repo, "channel.lock")
	if !strings.Contains(lock, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb") {
		t.Errorf("lock not refreshed:\n%s", lock)
	}
	msg := gitLog(t, e.Repo, "HEAD")
	if !strings.Contains(msg, "build(channel.lock): bump channels") {
		t.Errorf("lock commit missing:\n%s", msg)
	}
	if !e.Ran("pull --channels=") {
		t.Errorf("update should end with the profile pull:\n%s", e.Log())
	}
	if !e.Ran("repl ") {
		t.Errorf("full update should resolve channels via parallel worker:\n%s", e.Log())
	}
	if !strings.Contains(out, "并行解析 1 个频道") {
		t.Errorf("full update should narrate parallel resolution:\n%s", out)
	}
	// --guix 选侧后不动子模块。
	if strings.Contains(out, "子模块") {
		t.Errorf("--guix must not touch submodules: %s", out)
	}
}

func TestE2EUpdateBareSkipsMissingSubmodulesPlugin(t *testing.T) {
	e := testenv.New(t)
	e.SteerDescribe(testenv.DefaultLock)
	code, out, errOut := e2e(t, e, "update")
	if code != 0 {
		t.Fatalf("exit %d: %s", code, errOut)
	}
	if !strings.Contains(out, "没有发现 submodules 插件，跳过") {
		t.Errorf("missing plugin should be narrated as skipped: %s", out)
	}
}

func TestE2EUpdateUnchanged(t *testing.T) {
	e := testenv.New(t)
	code, out, errOut := e2e(t, e, "update", "--guix")
	if code != 0 {
		t.Fatalf("exit %d: %s", code, errOut)
	}
	if !strings.Contains(out, "频道锁没有变化") {
		t.Errorf("unchanged lock should skip the commit: %s", out)
	}
	head := gitLog(t, e.Repo, "HEAD")
	if strings.Contains(head, "bump") {
		t.Errorf("no commit expected for an unchanged lock:\n%s", head)
	}
	// pull 仍然跑：profile 对齐是 update 的收尾。
	if !e.Ran("pull --channels=") {
		t.Errorf("pull missing:\n%s", e.Log())
	}
}

func TestE2EUpdatePartialPin(t *testing.T) {
	e := testenv.New(t)
	updated := strings.Replace(testenv.DefaultLock, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		"cccccccccccccccccccccccccccccccccccccccc", 1)
	e.SteerDescribe(updated)
	code, out, errOut := e2e(t, e, "update", "--guix", "-c", "guix", "-C", "dddddddddddddddddddddddddddddddddddddddd")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	msg := gitLog(t, e.Repo, "HEAD")
	if !strings.Contains(msg, "build(channel.lock): pin guix at dddddddd") {
		t.Errorf("pin commit message missing:\n%s", msg)
	}
}

func TestE2EGC(t *testing.T) {
	e := testenv.New(t)
	allowPassword(t, "test-password")
	// 25 个系统世代、3 个 Home 世代：超过默认保留数 20 的系统世代
	// 触发修剪，Home 侧不触发。
	var sys strings.Builder
	for i := 1; i <= 25; i++ {
		cur := ""
		if i == 25 {
			cur = " (current)"
		}
		sys.WriteString("Generation " + itoa(i) + " Jan 01 2026 00:00:01" + cur + "\n")
	}
	e.WriteGenerations("system", sys.String())
	e.WriteGenerations("home", "Generation 1 Jan 01 2026 00:00:01 (current)\n")
	code, out, errOut := e2e(t, e, "gc")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !e.Ran("delete-generations") {
		t.Errorf("system generations should be pruned:\n%s", e.Log())
	}
	if !e.Ran("gc -C") {
		t.Errorf("guix gc -C never ran:\n%s", e.Log())
	}
	// 修剪系统世代是特权的。
	if !e.Ran("sudo ") {
		t.Errorf("pruning should elevate:\n%s", e.Log())
	}
}

func TestE2EListPlugins(t *testing.T) {
	e := testenv.New(t)
	writePlugin(t, e.Repo)
	code, out, errOut := e2e(t, e, "list")
	if code != 0 {
		t.Fatalf("exit %d: %s", code, errOut)
	}
	for _, want := range []string{"rebuild", "update", "demoplug", "ping"} {
		if !strings.Contains(out, want) {
			t.Errorf("list output missing %q:\n%s", want, out)
		}
	}
}

func TestE2EPluginAction(t *testing.T) {
	e := testenv.New(t)
	writePlugin(t, e.Repo)
	code, out, errOut := e2e(t, e, "demoplug", "ping", "target=world")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !strings.Contains(out, "pong world") {
		t.Errorf("plugin action output missing:\n%s", out)
	}
}

// 插件动作入口把调用方的信号上下文传给动作：已取消的上下文让动作立刻
// 失败，而不是被 Background 吞掉后照常跑完。
func TestE2EPluginActionCancelledContext(t *testing.T) {
	e := testenv.New(t)
	writePlugin(t, e.Repo)
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	p, err := cmdline.ParseArgs([]cmdline.Spec{{Name: "repo", Kind: cmdline.Value, Value: "DIR"}},
		[]string{"--repo", e.Repo, "ping"})
	if err != nil {
		t.Fatal(err)
	}
	env := &env{out: io.Discard, errOut: io.Discard, pluginID: "demoplug"}
	if err := runPlugin(env, p, ctx); err == nil {
		t.Fatal("已取消的上下文应当让插件动作失败")
	}
}

func TestE2EPluginActionFailure(t *testing.T) {
	e := testenv.New(t)
	writePlugin(t, e.Repo)
	code, _, _ := e2e(t, e, "demoplug", "explode")
	if code != 1 {
		t.Fatalf("exit %d, want 1", code)
	}
}

// writePlugin 在仓库里放一个最小插件：ping 回显 target，explode 以 3 退出。
func writePlugin(t *testing.T, repo string) {
	t.Helper()
	dir := repo + "/guix-center/plugins/demoplug"
	writeFileE2E(t, dir+"/plugin.scm", `(guix-center-plugin
 (id 'demoplug)
 (version 1)
 (title (zh-CN "演示插件"))
 (scan (exec "scan"))
 (actions
  (list (action (id 'ping) (title (zh-CN "回声")) (exec "ping"))
        (action (id 'explode) (title (zh-CN "爆炸")) (exec "explode")))))
`)
	writeFileE2E(t, dir+"/ping", `#!/bin/sh
# 协议：stdin 收 {"action":"ping","args":{"target":"world"},…}
input=$(cat)
target=$(printf '%s' "$input" | sed -n 's/.*"target":"\([^"]*\)".*/\1/p')
echo "pong $target"
`)
	writeFileE2E(t, dir+"/explode", "#!/bin/sh\necho boom >&2\nexit 3\n")
	writeFileE2E(t, dir+"/scan", "#!/bin/sh\ncat >/dev/null\necho '{\"sections\":[]}'\n")
	chmodX(t, dir+"/ping")
	chmodX(t, dir+"/explode")
	chmodX(t, dir+"/scan")
}

func writeFileE2E(t *testing.T, path, text string) {
	t.Helper()
	if err := mkdirAll(path); err != nil {
		t.Fatal(err)
	}
	if err := writeFile(path, text); err != nil {
		t.Fatal(err)
	}
}

func chmodX(t *testing.T, path string) {
	t.Helper()
	if err := chmodXImpl(path); err != nil {
		t.Fatal(err)
	}
}
