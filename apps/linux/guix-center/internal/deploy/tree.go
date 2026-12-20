// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"bufio"
	"bytes"
	"compress/bzip2"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"slices"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
)

// RunBuildTree runs the Build step as a watched derivation build when it
// can: it evaluates the system derivation with `--derivation`, reads the
// pending closure from the .drv files, then drives `guix repl` with the
// embedded runner that turns Guix's build traces into JSON events. When
// any prerequisite is missing (not a system build, old Guix without
// (guix status), unreadable derivation) it falls back to the plain
// command so the deployment never depends on the tree.
func (a *Adapter) RunBuildTree(ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	start := time.Now()
	out, err := a.runBuildTree(ctx, title, dir, argv)
	if out.Err == nil && err != nil {
		out.Err = err
	}
	finalize(ctx, start, &out)
	return out, failure(title, out)
}

func (a *Adapter) runBuildTree(ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	evalArgv, needsActivate, ok := treeArgv(argv)
	if !ok || a == nil || a.exec == nil {
		return a.Run(ctx, title, dir, argv)
	}
	var lastEmit time.Time
	emit := func(snap *buildtree.Snapshot, force bool) {
		if a.Tree == nil || snap == nil {
			return
		}
		now := time.Now()
		if !force && now.Sub(lastEmit) < 80*time.Millisecond {
			return
		}
		lastEmit = now
		a.Tree(snap)
	}
	// 求值先于构建：先发一个空快照，界面与终端立刻切到构建树页并显示
	// 「正在求值派生…」，不再让作业面板空着日志页等求值结束。
	placeholder := buildtree.NewTracker(nil)
	emit(placeholder.Snapshot(), true)
	stdout, evalOut, evalErr := a.Capture(ctx, "求值派生", dir, evalArgv)
	if evalOut.ExitCode != 0 || evalOut.Err != nil || evalErr != nil {
		e := evalErr
		if e == nil {
			e = evalOut.Err
		}
		if e == nil {
			e = fmt.Errorf("求值退出码 %d", evalOut.ExitCode)
		}
		emit(placeholder.Finish(e), true)
		return evalOut, evalErr
	}
	drvs := parseDerivations(stdout)
	if len(drvs) == 0 {
		emit(placeholder.Finish(nil), true)
		return a.Run(ctx, title, dir, argv)
	}
	plan, err := buildtree.LoadPlan(drvs)
	if err != nil {
		a.write(exec.Line{Stream: "out", Text: "构建树不可用，回退普通构建: " + err.Error()})
		emit(placeholder.Finish(nil), true)
		return a.Run(ctx, title, dir, argv)
	}
	tracker := buildtree.NewTracker(plan)
	emit(tracker.Snapshot(), true)
	if len(plan.Nodes) == 0 {
		snap := tracker.Finish(nil)
		emit(snap, true)
		a.write(exec.Line{Stream: "out", Text: "没有需要构建的派生包。"})
		return Outcome{}, nil
	}
	scriptPath, err := writeRunnerScript()
	if err != nil {
		a.write(exec.Line{Stream: "out", Text: "构建树运行器不可用，回退普通构建: " + err.Error()})
		emit(tracker.Finish(nil), true)
		return a.Run(ctx, title, dir, argv)
	}
	defer os.Remove(scriptPath)

	env := append(slices.Clone(a.Env), a.UnprivilegedEnv...)
	env = append(env, "GC_TREE_DRVS="+strings.Join(drvs, ":"))
	env = append(env, buildTreeEnv(argv)...)
	job := exec.Job{
		Title: title,
		Dir:   dir,
		Argv:  []string{argv[0], "repl", scriptPath},
		Env:   env,
	}
	// 每一趟运行器重启都是新的进程：事件计数与日志去重表一起重来。
	// 上一趟未完成的节点在决定重试时由 onRetry 立刻重置回等待并清空进度；
	// 已完成节点保留，树快照反映的是当前这一趟的最新状态。
	seenBuildEvent := false
	run := func(ctx context.Context) (Outcome, string, error) {
		seenBuildEvent = false
		announced := map[string]bool{}
		finished := map[string]bool{}
		tail := &tailBuffer{limit: 64 << 10}
		consume := func(line exec.Line) {
			_, _ = tail.Write([]byte(line.Text + "\n"))
			if line.Stream == "err" {
				a.write(line)
				return
			}
			text := strings.TrimSpace(line.Text)
			if strings.HasPrefix(text, "{") {
				var ev buildtree.Event
				if err := json.Unmarshal([]byte(text), &ev); err != nil {
					a.write(exec.Line{Stream: "out", Text: "构建树事件无法解析: " + err.Error()})
					return
				}
				if ev.Event != "state" {
					seenBuildEvent = true
				}
				a.noteTreeEvent(ev, announced, finished)
				snap, changed := tracker.Apply(ev)
				if ev.Event == "build-failed" {
					if n, ok := snap.Node(ev.DRV); ok {
						a.noteBuildFailure(n)
					}
				}
				if changed {
					force := ev.Event != "state" && ev.Event != "download-progress"
					emit(snap, force)
				}
				return
			}
			if text != "" {
				a.write(exec.Line{Stream: "out", Text: line.Text})
			}
		}
		result, streamErr := a.exec.Stream(ctx, job, consume)
		outcome := Outcome{ExitCode: result.ExitCode, Err: result.Err}
		if streamErr != nil && outcome.Err == nil {
			outcome.Err = streamErr
		}
		if !seenBuildEvent && (outcome.ExitCode != 0 || outcome.Err != nil) {
			// 运行器启动失败或一条构建事件都没发出（旧 Guix 没有 (guix
			// status)、运行器脚本语法不兼容）：不消耗重试预算，外层回退普通命令。
			return outcome, "", outcome.Err
		}
		evidence := tail.String()
		if outcome.ExitCode != 0 || outcome.Err != nil {
			evidence += failedBuildLogs(tracker.Snapshot())
		}
		return outcome, evidence, outcome.Err
	}
	outcome, runErr := a.retryRun(ctx, title, run, func() {
		if snap, changed := tracker.Restart(); changed {
			emit(snap, true)
		}
	})
	if outcome.Err == nil && runErr != nil {
		outcome.Err = runErr
	}
	// 运行器启动失败或一条构建事件都没发出（旧 Guix 没有 (guix
	// status)、运行器脚本语法不兼容）：回退普通命令，构建照常完成。
	if !seenBuildEvent && (outcome.ExitCode != 0 || outcome.Err != nil) && !errors.Is(outcome.Err, errs.ErrCancelled) && ctx.Err() == nil {
		a.write(exec.Line{Stream: "out", Text: "构建树运行器没有产出事件，回退普通构建"})
		emit(tracker.Finish(nil), true)
		return a.Run(ctx, title, dir, argv)
	}
	var finishErr error
	if outcome.Err != nil {
		finishErr = outcome.Err
	} else if outcome.ExitCode != 0 {
		finishErr = fmt.Errorf("构建退出码 %d", outcome.ExitCode)
	}
	// Home 的树只覆盖构建：构建成功后仍执行原来的 home reconfigure 完成
	// 激活。已构建的派生让这一步只做求值与激活；它的输出行打印在树上方。
	if finishErr == nil && needsActivate && ctx.Err() == nil {
		actOut, actErr := a.Run(ctx, title, dir, argv)
		outcome.ExitCode = actOut.ExitCode
		if actErr != nil {
			outcome.Err = actErr
			finishErr = actErr
		} else if actOut.Err != nil {
			outcome.Err = actOut.Err
			finishErr = actOut.Err
		} else if actOut.ExitCode != 0 {
			finishErr = fmt.Errorf("激活退出码 %d", actOut.ExitCode)
		}
	}
	snap := tracker.Finish(finishErr)
	emit(snap, true)
	if outcome.Err == nil && outcome.ExitCode == 0 && finishErr == nil {
		return outcome, nil
	}
	return outcome, finishErr
}

// noteTreeEvent writes short, human-readable progress lines into the job
// log (the GUI log tab and the terminal's scrollback above the live
// tree). The tree itself carries the detail.
func (a *Adapter) noteTreeEvent(ev buildtree.Event, announced, finished map[string]bool) {
	switch ev.Event {
	case "build-started":
		a.write(exec.Line{Stream: "out", Text: "构建 " + buildtree.DisplayName(ev.DRV) + "…"})
	case "build-succeeded":
		a.write(exec.Line{Stream: "out", Text: "✓ 完成 " + buildtree.DisplayName(ev.DRV)})
	case "build-failed":
		a.write(exec.Line{Stream: "out", Text: "✗ 失败 " + buildtree.DisplayName(ev.DRV)})
	case "build-remote":
		a.write(exec.Line{Stream: "out", Text: "远程构建 " + buildtree.DisplayName(ev.DRV) + " → " + ev.Host})
	case "download-started", "substituter-started":
		if ev.Item == "" || announced[ev.Item] {
			return
		}
		announced[ev.Item] = true
		a.write(exec.Line{Stream: "out", Text: "下载 " + buildtree.DisplayName(ev.Item) + "…"})
	case "download-succeeded", "substituter-succeeded":
		if ev.Item == "" || finished[ev.Item] {
			return
		}
		finished[ev.Item] = true
		a.write(exec.Line{Stream: "out", Text: "✓ 下载 " + buildtree.DisplayName(ev.Item)})
	}
}

// treeArgv 给出树模式要先求值的派生命令：
//   - system build ENTRY …       → 同 argv 加 --derivation，构建后不另激活
//   - home reconfigure ENTRY …   → home build --derivation ENTRY …，构建后
//     还需执行原 reconfigure 完成激活
//
// 其他命令返回 ok=false，适配器回退普通执行。
func treeArgv(argv []string) (evalArgv []string, needsActivate, ok bool) {
	if evalArgv, ok := derivationArgv(argv); ok {
		return evalArgv, false, true
	}
	for i := 0; i+1 < len(argv); i++ {
		if argv[i] != "home" || argv[i+1] != "reconfigure" {
			continue
		}
		out := make([]string, 0, len(argv)+1)
		out = append(out, argv[:i+1]...)
		out = append(out, "build", "--derivation")
		out = append(out, argv[i+2:]...)
		return out, true, true
	}
	return nil, false, false
}

// derivationArgv turns `guix [time-machine … --] system build ENTRY …`
// into the same command with `--derivation` after `build`, which prints
// the system derivation without building it.
func derivationArgv(argv []string) ([]string, bool) {
	for i := 0; i+1 < len(argv); i++ {
		if argv[i] != "system" || argv[i+1] != "build" {
			continue
		}
		out := make([]string, 0, len(argv)+1)
		out = append(out, argv[:i+2]...)
		out = append(out, "--derivation")
		out = append(out, argv[i+2:]...)
		return out, true
	}
	return nil, false
}

// parseDerivations extracts the .drv paths printed by `guix system build
// --derivation`. Guix prints one path per line; extra noise lines are
// ignored.
func parseDerivations(stdout []byte) []string {
	var out []string
	seen := map[string]bool{}
	sc := bufio.NewScanner(bytes.NewReader(stdout))
	sc.Buffer(make([]byte, 0, 64*1024), 4*1024*1024)
	for sc.Scan() {
		for _, field := range strings.Fields(sc.Text()) {
			if !strings.HasPrefix(field, "/") || !strings.HasSuffix(field, ".drv") {
				continue
			}
			if seen[field] {
				continue
			}
			seen[field] = true
			out = append(out, field)
		}
	}
	return out
}

// buildTreeEnv maps the build options in argv onto the runner's GC_TREE_*
// variables. Evaluation-only flags stay out; set-build-options accepts
// the rest. Unknown flags are ignored rather than failing the build: the
// evaluation already happened with the complete command line.
func buildTreeEnv(argv []string) []string {
	var env []string
	set := func(key, value string) { env = append(env, key+"="+value) }
	takeValue := func(i *int) string {
		if *i+1 < len(argv) {
			*i++
			return argv[*i]
		}
		return ""
	}
	start := 0
	for i := 0; i+1 < len(argv); i++ {
		if argv[i] == "system" && argv[i+1] == "build" {
			start = i + 2
			break
		}
	}
	for i := start; i < len(argv); i++ {
		tok := argv[i]
		key, val, hasVal := strings.Cut(tok, "=")
		switch key {
		case "--fallback":
			set("GC_TREE_FALLBACK", "1")
		case "--no-substitutes":
			set("GC_TREE_NO_SUBSTITUTES", "1")
		case "--no-offload":
			set("GC_TREE_NO_OFFLOAD", "1")
		case "--keep-failed", "-K":
			set("GC_TREE_KEEP_FAILED", "1")
		case "--keep-going", "-k":
			set("GC_TREE_KEEP_GOING", "1")
		case "--substitute-urls":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_SUBSTITUTE_URLS", val)
			}
		case "--cores", "-c":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_CORES", val)
			}
		case "--max-jobs", "-M":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_MAX_JOBS", val)
			}
		case "--timeout":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_TIMEOUT", val)
			}
		case "--max-silent-time":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_MAX_SILENT_TIME", val)
			}
		case "--rounds":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_ROUNDS", val)
			}
		case "--max-log-size":
			if !hasVal {
				val = takeValue(&i)
			}
			if val != "" {
				set("GC_TREE_MAX_LOG_SIZE", val)
			}
		}
	}
	return env
}

func writeRunnerScript() (string, error) {
	f, err := os.CreateTemp("", "guix-center-tree-*.scm")
	if err != nil {
		return "", err
	}
	name := f.Name()
	if _, err := f.Write(buildtree.RunnerScript()); err != nil {
		f.Close()
		os.Remove(name)
		return "", err
	}
	if err := f.Close(); err != nil {
		os.Remove(name)
		return "", err
	}
	if err := os.Chmod(name, 0o644); err != nil {
		os.Remove(name)
		return "", err
	}
	return name, nil
}

// buildLogReportLines 是构建失败后写进作业的日志尾部行数，logLineMax
// 是其中每行的字符上限：这是报错摘要，全文在日志文件里。
const (
	buildLogReportLines = 30
	logLineMax          = 200
)

// noteBuildFailure 说 guix 在构建失败时说的后半句：构建日志在哪（前半句
// 是 noteTreeEvent 的失败行）。随后附上日志尾部的报错，原因不必再开
// 文件去找。
func (a *Adapter) noteBuildFailure(n buildtree.NodeView) {
	if n.LogFile == "" {
		a.write(exec.Line{Stream: "out", Text: "  构建日志：未找到"})
		return
	}
	a.write(exec.Line{Stream: "out", Text: "  构建日志：" + n.LogFile})
	for _, line := range buildLogTailLines(n.LogFile) {
		a.write(exec.Line{Stream: "out", Text: "  │ " + line})
	}
}

// buildLogTailLines 是一份 Guix 构建日志末尾的至多 buildLogReportLines
// 行，每行截到 logLineMax 个字符。
func buildLogTailLines(path string) []string {
	tail := strings.TrimRight(buildLogTail(path), "\n")
	if tail == "" {
		return nil
	}
	lines := strings.Split(tail, "\n")
	if len(lines) > buildLogReportLines {
		lines = lines[len(lines)-buildLogReportLines:]
	}
	for i, line := range lines {
		lines[i] = clipRunes(strings.TrimRight(line, "\r"), logLineMax)
	}
	return lines
}

// clipRunes 把一行截到至多 max 个字符，超出时以省略号收尾。
func clipRunes(s string, max int) string {
	r := []rune(s)
	if len(r) <= max {
		return s
	}
	return string(r[:max]) + "…"
}

// failedBuildLogs 汇总失败节点的构建日志尾部。构造期的下载在 Guix
// daemon / substitute 里发生，原因只写进派生物日志（build-started 给
// 出的路径），运行器输出里看不到；重试判定必须把这里也读进来。
// 读取失败或日志不可压缩都当作没有印记，不影响原错误。
func failedBuildLogs(snap *buildtree.Snapshot) string {
	if snap == nil {
		return ""
	}
	var b strings.Builder
	seen := map[string]bool{}
	for _, n := range snap.Nodes {
		if n.Status != buildtree.Failed || n.LogFile == "" || seen[n.LogFile] {
			continue
		}
		seen[n.LogFile] = true
		b.WriteString(buildLogTail(n.LogFile))
	}
	return b.String()
}

// buildLogTail 读一份 Guix 构建日志的末尾（支持 .gz、.bz2 与纯文本）。
// 压缩流从头解压，内存里只留末尾：大日志的末尾才是报错所在，读到
// 一半就当尾部会报出不相关的行。
func buildLogTail(path string) string {
	f, err := os.Open(path)
	if err != nil {
		return ""
	}
	defer f.Close()
	var r io.Reader = f
	switch {
	case strings.HasSuffix(path, ".gz"):
		gz, err := gzip.NewReader(f)
		if err != nil {
			return ""
		}
		defer gz.Close()
		r = gz
	case strings.HasSuffix(path, ".bz2"):
		r = bzip2.NewReader(f)
	}
	tail := &tailBuffer{limit: 64 << 10}
	_, _ = io.Copy(tail, r)
	return tail.String()
}
