// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package cli

import (
	"context"
	"errors"
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/cmdline"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// 部署命令共享的形状：打开仓库，dry-run 打印步骤的命令行（检查步
// 是进程内的配置读取，没有命令），否则把管线作为一件作业跑到结束。
// 返回打开的 App 供调用方续跑后续作业（如 rebuild 的 locate）。
func (e *env) deployPipeline(p cmdline.Parsed, steps []deploy.Step) (*app.App, error) {
	a, err := e.openApp(p)
	if err != nil {
		return nil, err
	}
	plan := a.Plan()
	if p.Given("dry-run") {
		return a, e.printDryRun(plan, steps)
	}
	return a, e.runJob(a, a.PipelineJob(plan, steps))
}

// printDryRun 列出管线每一步的 argv：与真实运行同一来源（Plan 的
// 命令构造），但什么都不启动。需要世代清单的修剪命令在 dry-run 下
// 也真列：它是只读查询。
func (e *env) printDryRun(plan deploy.Plan, steps []deploy.Step) error {
	for _, step := range steps {
		if step == deploy.Check {
			fmt.Fprintf(e.out, "[检查] 读取配置、打包、括号平衡（进程内，无命令）\n")
			continue
		}
		if step == deploy.System {
			cmds, err := plan.SystemCommands(context.Background())
			if err != nil {
				return err
			}
			for _, c := range cmds {
				e.printArgv(c.Title, c.Argv, c.Privileged)
			}
			continue
		}
		if argv := plan.Command(step); argv != nil {
			e.printArgv(stepTitle(step), argv, false)
		}
	}
	return nil
}

func (e *env) printArgv(title string, argv []string, privileged bool) {
	mark := "  "
	if privileged {
		mark = "# " // 提权运行的命令
	}
	fmt.Fprintf(e.out, "%s[%s] %s\n", mark, title, strings.Join(argv, " "))
}

func stepTitle(s deploy.Step) string {
	switch s {
	case deploy.DryRun:
		return "预演"
	case deploy.Build:
		return "构建"
	case deploy.Home:
		return "应用 Home"
	case deploy.System:
		return "重建系统"
	}
	return string(s)
}

func runRebuild(e *env, p cmdline.Parsed) error {
	// 重建系统含 Home 内嵌的场景：System 步内部修剪世代、reconfigure
	// 与后置动作。成功后更新 locate 数据库，与界面一致。
	a, err := e.deployPipeline(p, []deploy.Step{deploy.Check, deploy.System})
	if err != nil || p.Given("dry-run") {
		return err
	}
	fmt.Fprintln(e.out, "更新 locate 数据库…")
	return e.runJob(a, a.LocateJob())
}

func runPrebuild(e *env, p cmdline.Parsed) error {
	_, err := e.deployPipeline(p, []deploy.Step{deploy.Check, deploy.Build})
	return err
}

func runHome(e *env, p cmdline.Parsed) error {
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	plan := a.Plan()
	if plan.HomeEntry == "" {
		return errors.New("仓库没有独立的 Home 入口（Home 内嵌在系统配置里？用 rebuild）")
	}
	if p.Given("dry-run") {
		return e.printDryRun(plan, []deploy.Step{deploy.Check, deploy.Home})
	}
	return e.runJob(a, a.PipelineJob(plan, []deploy.Step{deploy.Check, deploy.Home}))
}

func runInit(e *env, p cmdline.Parsed) error {
	mountpoint := "/mnt"
	if len(p.Positional) > 0 {
		mountpoint = p.Positional[0]
	}
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	plan := a.Plan()
	if p.Given("dry-run") {
		e.printArgv("安装到 "+mountpoint, plan.Timemachine("system", "init", plan.Entry, mountpoint), true)
		return nil
	}
	spec, err := a.InitJob(mountpoint)
	if err != nil {
		return err
	}
	return e.runJob(a, spec)
}

func runPull(e *env, p cmdline.Parsed) error {
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	if p.Given("dry-run") {
		plan := a.Plan()
		if plan.Lock == "" {
			return fmt.Errorf("仓库没有 channel.lock: %w", errs.ErrValidation)
		}
		e.printArgv("对齐到频道锁", plan.Timemachine("pull", "--channels="+plan.Lock, "--allow-downgrades", "--fallback"), false)
		return nil
	}
	spec, err := a.PullToLockJob()
	if err != nil {
		return err
	}
	return e.runJob(a, spec)
}

func runGC(e *env, p cmdline.Parsed) error {
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	prunes, err := a.PruneJobs(context.Background())
	if err != nil {
		return err
	}
	freeSpace := p.Str("free-space")
	if p.Given("dry-run") {
		for _, spec := range prunes {
			fmt.Fprintf(e.out, "  [%s]（argv 由助手白名单给定）\n", spec.Title)
		}
		fmt.Fprintf(e.out, "# [垃圾回收] guix gc")
		if freeSpace != "" {
			fmt.Fprintf(e.out, " --free-space %s", freeSpace)
		} else {
			fmt.Fprintf(e.out, " -C")
		}
		fmt.Fprintln(e.out)
		return nil
	}
	for _, spec := range prunes {
		fmt.Fprintf(e.out, "--- %s ---\n", spec.Title)
		if err := e.runJob(a, spec); err != nil {
			return err
		}
	}
	spec, err := a.GarbageJob(freeSpace)
	if err != nil {
		return err
	}
	return e.runJob(a, spec)
}

func runList(e *env, p cmdline.Parsed) error {
	fmt.Fprintln(e.out, "原生命令:")
	for _, cmd := range commandTable {
		fmt.Fprintf(e.out, "  %-10s %s\n", cmd.name, cmd.summary)
	}
	fmt.Fprintln(e.out, "\n插件动作（guix-center <插件> <动作>）:")
	a, err := e.openApp(p)
	if err != nil {
		fmt.Fprintf(e.out, "  （仓库未打开，只列原生命令：%v）\n", err)
		return nil
	}
	plugins := a.DeclaredPlugins()
	if len(plugins) == 0 {
		fmt.Fprintln(e.out, "  （没有发现插件）")
		return nil
	}
	for _, pl := range plugins {
		if pl.Err != "" {
			fmt.Fprintf(e.out, "  %-14s 声明失败: %s\n", pl.ID, pl.Err)
			continue
		}
		for _, act := range pl.Actions {
			fmt.Fprintf(e.out, "  %-14s %-12s %s\n", pl.ID, act.ID, act.Title.Text(""))
		}
	}
	return nil
}
