// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Command gcmigrate is the mechanical migration toolchain for Guix
// configuration repositories: audit inventories a repository without
// dropping a single form, verify gates every transformation stage on an
// identical derivation, and the later waves rewrite structure.
//
// A subcommand must be registered in commandTable before it exists: the
// table feeds --help and the parser, so the two cannot drift apart.
package main

import (
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"strings"

	"github.com/shinebreaker/guix-center/internal/cmdline"
)

func main() {
	os.Exit(runCLI(os.Args[1:], os.Stdout, os.Stderr, execRunner{}))
}

// env is the process boundary of a subcommand: where its output goes and how
// it runs external commands. Tests build one with a fake runner, so no verify
// path needs a Guix daemon.
type env struct {
	out    io.Writer
	errOut io.Writer
	runner cmdRunner
}

// cmdRunner runs an external command in dir and returns its standard output.
type cmdRunner interface {
	Run(dir, name string, args ...string) ([]byte, error)
}

// execRunner runs the real thing. External commands always run with LC_ALL=C
// so their messages parse the same on every host locale.
type execRunner struct{}

func (execRunner) Run(dir, name string, args ...string) ([]byte, error) {
	cmd := exec.Command(name, args...)
	cmd.Dir = dir
	cmd.Env = localeEnv(os.Environ())
	out, err := cmd.Output()
	if err != nil {
		var exit *exec.ExitError
		if errors.As(err, &exit) && len(exit.Stderr) > 0 {
			return out, fmt.Errorf("%s: %w: %s", commandLine(name, args), err, strings.TrimSpace(string(exit.Stderr)))
		}
		return out, fmt.Errorf("%s: %w", commandLine(name, args), err)
	}
	return out, nil
}

// localeEnv drops any inherited LC_ALL and appends LC_ALL=C. The duplicate
// would otherwise win, since getenv returns the first match.
func localeEnv(base []string) []string {
	out := make([]string, 0, len(base)+1)
	for _, kv := range base {
		if strings.HasPrefix(kv, "LC_ALL=") {
			continue
		}
		out = append(out, kv)
	}
	return append(out, "LC_ALL=C")
}

// commandLine is the copyable form of an invocation, shared by the printed
// command and error messages.
func commandLine(name string, args []string) string {
	return strings.Join(append([]string{name}, args...), " ")
}

// 参数解析的定义在 internal/cmdline，本文件用别名沿用短名字，命令表
// 与各 run 函数照旧书写；解析行为与 guix-center 的命令行一致。
type usageError = cmdline.UsageError

func usagef(format string, args ...any) error { return cmdline.Usagef(format, args...) }

type flagSpec = cmdline.Spec

type parsed = cmdline.Parsed

const (
	flagBool   = cmdline.Bool
	flagValue  = cmdline.Value
	flagRepeat = cmdline.Repeat
)

func parseArgs(specs []flagSpec, args []string) (parsed, error) {
	return cmdline.ParseArgs(specs, args)
}

// command is one subcommand: help text, option declarations and the function
// that runs it live in one entry. A nil run means a later M5 wave.
type command struct {
	name    string
	usage   string
	summary string
	note    string
	flags   []flagSpec
	run     func(*env, parsed) error
}

var commandTable = []*command{
	{
		name:    "audit",
		usage:   "<repo> [--format json|markdown]",
		summary: "G0 零写入全形盘点：入口、模块拓扑、全部盲区与复杂度分级",
		flags: []flagSpec{
			{Name: "format", Kind: flagValue, Value: "json|markdown", Help: "输出格式，默认 markdown"},
		},
		run: runAudit,
	},
	{
		name:    "verify",
		usage:   "--record <baseline.json>|--check <baseline.json>|--datum <旧.scm> <新.scm> [选项]",
		summary: "全阶段 derivation 门禁：记录基线、比对漂移、沿 .drv 下钻与 datum 等价检查",
		flags: []flagSpec{
			{Name: "record", Kind: flagValue, Value: "baseline.json", Help: "记录 system/home 的 .drv 路径与内容摘要"},
			{Name: "check", Kind: flagValue, Value: "baseline.json", Help: "重新求值并与基线逐字比对，漂移时沿 .drv 输入集下钻"},
			{Name: "datum", Kind: flagBool, Help: "纯 Go 比较两个 .scm 的 datum 结构：--datum 旧.scm 新.scm"},
			{Name: "repo", Kind: flagValue, Value: "DIR", Help: "配置仓库根目录；--check 省略时用基线记录的路径"},
			{Name: "lock", Kind: flagValue, Value: "channel.lock", Help: "time-machine 频道锁文件，省略则不用 time-machine"},
			{Name: "entry", Kind: flagValue, Value: "config.scm", Help: "system 入口，默认 config.scm"},
			{Name: "home", Kind: flagValue, Value: "home.scm", Help: "home 入口，默认 home.scm"},
			{Name: "load-path", Alias: "L", Kind: flagRepeat, Value: "DIR", Help: "附加模块搜索路径，可重复"},
		},
		run: runVerify,
	},
	{
		name:    "flatten-modules",
		usage:   "<repo> [--entry config.scm] [--load-path DIR...] [--out-dir lib] [--apply]",
		summary: "G1/G7 模块展平与 local-file 相对路径重算",
		flags: []flagSpec{
			{Name: "entry", Kind: flagValue, Value: "config.scm", Help: "入口文件，默认 config.scm"},
			{Name: "home", Kind: flagValue, Value: "home.scm", Help: "可选 Home 入口"},
			{Name: "load-path", Alias: "L", Kind: flagRepeat, Value: "DIR", Help: "模块搜索路径，可重复"},
			{Name: "out-dir", Kind: flagValue, Value: "DIR", Help: "目标模块目录，默认 lib"},
			{Name: "keep-modules", Kind: flagBool, Help: "保留 define-module 声明，仅规整目录与路径"},
			{Name: "apply", Kind: flagBool, Help: "写入磁盘（默认仅预演打印计划）"},
		},
		run: runFlattenModules,
	},
	{
		name:    "gen-imports",
		usage:   "<repo> [--exports exports.json] [--files FILE...] [--apply]",
		summary: "G2 导出表归因与词法自足的 use-modules 生成",
		flags: []flagSpec{
			{Name: "exports", Kind: flagValue, Value: "exports.json", Help: "模块导出表 JSON（可选；省略时按仓库频道目录或本地扫描推断）"},
			{Name: "files", Kind: flagRepeat, Value: "FILE", Help: "仅处理指定仓库相对文件，可重复"},
			{Name: "apply", Kind: flagBool, Help: "写回第 0 列顶层 use-modules（默认仅预演 diff）"},
		},
		run: runGenImports,
	},
	{
		name:    "expand-transforms",
		usage:   "<repo> [--entry config.scm] [--flatten-inherit] [--apply]",
		summary: "展开 nonguix-transformation-* compose 管道与单层 inherit",
		flags: []flagSpec{
			{Name: "entry", Kind: flagValue, Value: "config.scm", Help: "目标入口文件，默认 config.scm"},
			{Name: "flatten-inherit", Kind: flagBool, Help: "同步展平单层 (operating-system (inherit …))"},
			{Name: "apply", Kind: flagBool, Help: "写入磁盘（默认仅预演打印 diff）"},
		},
		run: runExpandTransforms,
	},
	{
		name:    "merge-defines",
		usage:   "<repo> [--propose | --spec FILE] [--normalize-docs] [--apply]",
		summary: "G8 单文件单集合收敛 define，并自动提出合并 spec",
		flags: []flagSpec{
			{Name: "propose", Kind: flagBool, Help: "按单文件单集合与装配顺序自动生成候选合并 spec JSON"},
			{Name: "spec", Kind: flagValue, Value: "spec.json", Help: "合并规格 JSON 文件"},
			{Name: "normalize-docs", Kind: flagBool, Help: "按 ;; / ;;; 注释契约收敛文档注释"},
			{Name: "apply", Kind: flagBool, Help: "写入磁盘（默认仅预演）"},
		},
		run: runMergeDefines,
	},
}

// runCLI dispatches one command line and returns the process exit code: 0 on
// success, 1 on a real failure (drift, datum difference), 2 on a bad command
// line or an unimplemented subcommand.
func runCLI(args []string, stdout, stderr io.Writer, runner cmdRunner) int {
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
			fmt.Fprintf(stderr, "gcmigrate: 未知子命令 %q\n", args[1])
			return 2
		}
		printCommandHelp(stdout, cmd)
		return 0
	}
	cmd := findCommand(args[0])
	if cmd == nil {
		fmt.Fprintf(stderr, "gcmigrate: 未知子命令 %q（--help 看用法）\n", args[0])
		return 2
	}
	p, err := parseArgs(cmd.flags, args[1:])
	if err != nil {
		fmt.Fprintf(stderr, "gcmigrate %s: %v\n", cmd.name, err)
		return 2
	}
	if p.Help {
		printCommandHelp(stdout, cmd)
		return 0
	}
	if cmd.run == nil {
		fmt.Fprintf(stderr, "gcmigrate %s: %s（%s）\n", cmd.name, cmd.summary, cmd.note)
		return 2
	}
	if err := cmd.run(&env{out: stdout, errOut: stderr, runner: runner}, p); err != nil {
		fmt.Fprintf(stderr, "gcmigrate %s: %v\n", cmd.name, err)
		var usage *usageError
		if errors.As(err, &usage) {
			return 2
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
	fmt.Fprintln(w, "gcmigrate: Guix 配置机械化迁移工具链")
	fmt.Fprintln(w)
	fmt.Fprintln(w, "用法: gcmigrate <子命令> [参数…]")
	fmt.Fprintln(w)
	fmt.Fprintln(w, "子命令:")
	for _, cmd := range commandTable {
		state := ""
		if cmd.run == nil {
			state = "（" + cmd.note + "）"
		}
		fmt.Fprintf(w, "  %-19s %s%s\n", cmd.name, cmd.summary, state)
	}
	fmt.Fprintln(w)
	fmt.Fprintln(w, "单个子命令的帮助: gcmigrate <子命令> --help")
	fmt.Fprintln(w, "外部命令一律以 LC_ALL=C 运行。")
}

func printCommandHelp(w io.Writer, cmd *command) {
	fmt.Fprintf(w, "用法: gcmigrate %s %s\n\n%s\n", cmd.name, cmd.usage, cmd.summary)
	if cmd.note != "" {
		fmt.Fprintf(w, "\n状态: %s\n", cmd.note)
	}
	if len(cmd.flags) == 0 {
		return
	}
	fmt.Fprintln(w, "\n选项:")
	for _, line := range cmdline.FormatFlags(cmd.flags) {
		fmt.Fprintln(w, line)
	}
}
