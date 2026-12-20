// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package cli is the command line front end of guix-center: the same
// binary that opens the window runs deployment, channel and maintenance
// commands without a display. Commands are the ones blueprint.scm
// carried before this tool replaced it; everything the core does not
// model stays a plugin action, invoked as `guix-center <plugin> <action>`.
//
// The package imports internal/app directly and hardcodes Chinese
// output: the command line is for the repository owner's terminal, the
// ICU catalog belongs to the window.
package cli

import (
	"errors"
	"fmt"
	"io"

	"github.com/shinebreaker/guix-center/internal/cmdline"
)

// command is one native subcommand: help text, option declarations and
// the function that runs it live in one entry, so --help and the parser
// cannot drift apart.
type command struct {
	name    string
	usage   string
	summary string
	flags   []cmdline.Spec
	run     func(*env, cmdline.Parsed) error
}

// repoFlag lets every deploy-adjacent command open a repository other
// than the configured one.
func repoFlag() cmdline.Spec {
	return cmdline.Spec{Name: "repo", Kind: cmdline.Value, Value: "DIR", Help: "配置仓库目录，默认用设置里的路径"}
}

var commandTable []*command

func init() {
	commandTable = []*command{
		{
			name:    "rebuild",
			usage:   "[--dry-run] [--tree MODE] [--repo DIR]",
			summary: "应用 Guix System 配置（含内嵌 Home）",
			flags: []cmdline.Spec{
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令，不构建不提权"},
				{Name: "tree", Kind: cmdline.Value, Value: "MODE", Help: "构建树显示：auto（默认，终端实时树）、always、never"},
				{Name: "no-tree", Kind: cmdline.Bool, Help: "关闭实时构建树（等同 --tree=never）"},
				{Name: "ask", Kind: cmdline.Bool, Help: "先显示将执行的命令并询问确认"},
				repoFlag(),
			},
			run: runRebuild,
		},
		{
			name:    "prebuild",
			usage:   "[--dry-run] [--tree MODE] [--repo DIR]",
			summary: "只构建系统，不激活",
			flags: []cmdline.Spec{
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令"},
				{Name: "tree", Kind: cmdline.Value, Value: "MODE", Help: "构建树显示：auto（默认，终端实时树）、always、never"},
				{Name: "no-tree", Kind: cmdline.Bool, Help: "关闭实时构建树（等同 --tree=never）"},
				{Name: "ask", Kind: cmdline.Bool, Help: "先显示将执行的命令并询问确认"},
				repoFlag(),
			},
			run: runPrebuild,
		},
		{
			name:    "home",
			usage:   "[--dry-run] [--tree MODE] [--ask] [--repo DIR]",
			summary: "以当前用户应用 Guix Home 配置，不提权",
			flags: []cmdline.Spec{
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令"},
				{Name: "tree", Kind: cmdline.Value, Value: "MODE", Help: "构建树显示：auto（默认，终端实时树）、always、never"},
				{Name: "no-tree", Kind: cmdline.Bool, Help: "关闭实时构建树（等同 --tree=never）"},
				{Name: "ask", Kind: cmdline.Bool, Help: "先显示将执行的命令并询问确认"},
				repoFlag(),
			},
			run: runHome,
		},
		{
			name:    "init",
			usage:   "[挂载点] [--dry-run] [--repo DIR]",
			summary: "将系统配置安装到挂载点（默认 /mnt，必须是挂载点）",
			flags: []cmdline.Spec{
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令"},
				repoFlag(),
			},
			run: runInit,
		},
		{
			name:    "pull",
			usage:   "[--dry-run] [--repo DIR]",
			summary: "以 channel.lock 为频道清单执行 guix pull，对齐用户 profile",
			flags: []cmdline.Spec{
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令"},
				repoFlag(),
			},
			run: runPull,
		},
		{
			name:    "update",
			usage:   "[--guix [-c 频道名 [-C 提交]]] [--sub] [--dry-run] [--repo DIR]",
			summary: "更新 channel.lock 与子模块并提交，然后对齐用户 profile",
			flags: []cmdline.Spec{
				{Name: "guix", Kind: cmdline.Bool, Help: "只刷新 guix 频道"},
				{Name: "channel", Alias: "c", Kind: cmdline.Repeat, Value: "NAME", Help: "只刷新该频道，可重复选多个并行解析；其余保持 channel.lock 锁定（需搭配 --guix）"},
				{Name: "commit", Alias: "C", Kind: cmdline.Value, Value: "COMMIT", Help: "搭配单个 -c：目标频道钉到指定提交而非刷新到最新"},
				{Name: "sub", Kind: cmdline.Bool, Help: "只更新子模块（经 submodules 插件）"},
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令，并校验频道锁"},
				repoFlag(),
			},
			run: runUpdate,
		},
		{
			name:    "gc",
			usage:   "[--dry-run] [--repo DIR]",
			summary: "删除超出保留数的世代并执行 guix gc",
			flags: []cmdline.Spec{
				{Name: "free-space", Kind: cmdline.Value, Value: "SIZE", Help: "传给 guix gc --free-space，省略则完整回收"},
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令"},
				repoFlag(),
			},
			run: runGC,
		},
		{
			name:    "info",
			usage:   "[--json] [--repo DIR]",
			summary: "查看当前系统/Home 世代与频道概览",
			flags: []cmdline.Spec{
				{Name: "json", Kind: cmdline.Bool, Help: "输出 JSON"},
				repoFlag(),
			},
			run: runInfo,
		},
		{
			name:    "rollback",
			usage:   "[system|home] [世代号] [--dry-run] [--repo DIR]",
			summary: "回滚到上一代或指定世代（缺省 system，省略世代号取上一代）",
			flags: []cmdline.Spec{
				{Name: "dry-run", Kind: cmdline.Bool, Help: "只打印将执行的命令"},
				repoFlag(),
			},
			run: runRollback,
		},
		{
			name:    "diff",
			usage:   "[system|home] [A [B]] [--repo DIR]",
			summary: "比较两代保存的配置（缺省比较最新两代）",
			flags:   []cmdline.Spec{repoFlag()},
			run:     runDiff,
		},
		{
			name:    "list",
			usage:   "[--repo DIR]",
			summary: "列出全部原生命令与可用的插件动作",
			flags:   []cmdline.Spec{repoFlag()},
			run:     runList,
		},
	}
}

// Run dispatches one command line and returns the process exit code:
// 0 成功，1 作业失败，2 命令行用法错误，3 提权被拒，130/143 被
// 信号打断。args 是 os.Args[1:]。
func Run(args []string, stdout, stderr io.Writer) int {
	e := &env{out: stdout, errOut: stderr}
	defer e.closeTree()
	if len(args) == 0 {
		printUsage(stderr)
		return 2
	}
	if name := args[0]; name == "-h" || name == "--help" || name == "help" {
		if len(args) == 1 {
			printUsage(stdout)
			return 0
		}
		cmd := findCommand(args[1])
		if cmd == nil {
			fmt.Fprintf(stderr, "guix-center: 没有命令 %q\n", args[1])
			return 2
		}
		printCommandHelp(stdout, cmd)
		return 0
	}
	if cmd := findCommand(args[0]); cmd != nil {
		return dispatch(e, cmd, args[1:])
	}
	// 插件动作的统一入口：guix-center <插件> <动作> [参数…]。插件名
	// 只在打开仓库后才知道，解析失败与发现失败都在 runPlugin 里报。
	e.pluginID = args[0]
	// 插件动作与其余命令共用信号语义：第一个信号取消动作，第二个直接退。
	sig := newSignals()
	defer sig.stop()
	return dispatch(e, &command{
		name:    args[0],
		summary: "插件动作",
		flags: []cmdline.Spec{
			repoFlag(),
			{Name: "arg", Kind: cmdline.Repeat, Value: "KEY=VALUE", Help: "传给动作的参数"},
		},
		run: func(e *env, p cmdline.Parsed) error { return runPlugin(e, p, sig.ctx) },
	}, args[1:])
}

func dispatch(e *env, cmd *command, args []string) int {
	p, err := cmdline.ParseArgs(cmd.flags, args)
	if err != nil {
		fmt.Fprintf(e.errOut, "guix-center %s: %v\n", cmd.name, err)
		return 2
	}
	if p.Help {
		printCommandHelp(e.out, cmd)
		return 0
	}
	if err := cmd.run(e, p); err != nil {
		if errors.Is(err, errDeclined) {
			return 0
		}
		fmt.Fprintf(e.errOut, "guix-center %s: %v\n", cmd.name, err)
		switch {
		case cmdline.IsUsage(err):
			return 2
		case errors.Is(err, errElevation):
			return 3
		case errors.Is(err, errInterrupted):
			return 130
		case errors.Is(err, errTerminated):
			return 143
		}
		return 1
	}
	return 0
}

func findCommand(name string) *command {
	for _, cmd := range commandTable {
		if cmd.name == name {
			return cmd
		}
	}
	return nil
}

func printUsage(w io.Writer) {
	fmt.Fprintln(w, "guix-center: Guix System 桌面控制中心的命令行")
	fmt.Fprintln(w)
	fmt.Fprintln(w, "用法: guix-center <命令> [参数…]")
	fmt.Fprintln(w, "      guix-center <插件> <动作> [key=value…]   插件动作")
	fmt.Fprintln(w, "      guix-center                            不带参数打开图形界面")
	fmt.Fprintln(w)
	fmt.Fprintln(w, "命令:")
	for _, cmd := range commandTable {
		fmt.Fprintf(w, "  %-10s %s\n", cmd.name, cmd.summary)
	}
	fmt.Fprintln(w)
	fmt.Fprintln(w, "单个命令的帮助: guix-center <命令> --help")
	fmt.Fprintln(w, "退出码: 0 成功，1 失败，2 用法错误，3 提权被拒，130/143 被信号打断")
}

func printCommandHelp(w io.Writer, cmd *command) {
	fmt.Fprintf(w, "用法: guix-center %s %s\n\n%s\n", cmd.name, cmd.usage, cmd.summary)
	if len(cmd.flags) == 0 {
		return
	}
	fmt.Fprintln(w, "\n选项:")
	for _, line := range cmdline.FormatFlags(cmd.flags) {
		fmt.Fprintln(w, line)
	}
}
