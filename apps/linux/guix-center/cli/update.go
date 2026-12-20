// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package cli

import (
	"context"
	"fmt"
	"os"
	"strings"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/cmdline"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// updateScope 是 blue update 的参数形状：guix 侧与 sub 侧各自独立，
// -c 可重复（多频道并行解析），需搭配 --guix；-C 需搭配单个 -c。
type updateScope struct {
	guix        bool     // 更新频道侧
	sub         bool     // 更新子模块
	channels    []string // -c 选中的频道，空即全部浮动频道
	commit      string   // -C 的显式钉，空即刷新到分支头
	givenGuix   bool
	givenSub    bool
	givenCommit bool
}

func parseUpdateScope(p cmdline.Parsed) (updateScope, error) {
	s := updateScope{
		guix:        p.Given("guix"),
		sub:         p.Given("sub"),
		commit:      p.Str("commit"),
		givenGuix:   p.Given("guix"),
		givenSub:    p.Given("sub"),
		givenCommit: p.Given("commit"),
	}
	seen := map[string]bool{}
	for _, name := range p.List("channel") {
		if name == "" {
			return s, cmdline.Usagef("-c/--channel 不能为空")
		}
		if !seen[name] {
			seen[name] = true
			s.channels = append(s.channels, name)
		}
	}
	if len(s.channels) > 0 && !s.givenGuix {
		return s, cmdline.Usagef("-c/--channel 需搭配 --guix（用法: guix-center update --guix -c 频道名 [-c 频道名…] [-C 提交]）")
	}
	if s.givenCommit && len(s.channels) != 1 {
		return s, cmdline.Usagef("-C/--commit 需搭配单个 -c/--channel")
	}
	if s.givenCommit && s.commit == "" {
		return s, cmdline.Usagef("-C/--commit 不能为空")
	}
	// 不带参数：两侧全部刷新。
	if !s.givenGuix && !s.givenSub {
		s.guix, s.sub = true, true
	}
	return s, nil
}

// lockCommitMessage 是频道锁提交的说明，沿用 blueprint 的三式。
func lockCommitMessage(scope updateScope) string {
	if len(scope.channels) == 0 {
		return "build(channel.lock): bump channels"
	}
	if len(scope.channels) > 1 {
		return "build(channel.lock): bump " + strings.Join(scope.channels, ", ")
	}
	name := scope.channels[0]
	if scope.commit == "" {
		return "build(channel.lock): bump " + name
	}
	short := scope.commit
	if len(short) > 8 {
		short = short[:8]
	}
	return fmt.Sprintf("build(channel.lock): pin %s at %s", name, short)
}

func runUpdate(e *env, p cmdline.Parsed) error {
	scope, err := parseUpdateScope(p)
	if err != nil {
		return err
	}
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	// update 的各步是直接调用而不是 runJob 的作业，信号上下文在
	// 这里建一份，Ctrl-C 能打断锁住一半的刷新。
	sig := newSignals()
	defer sig.stop()
	ctx := sig.ctx
	repo := a.Repo()
	channels := repo.Abs(repo.Channels)
	if repo.Channels == "" && scope.guix {
		return fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	// -c 部分更新：合成临时频道文件，目标浮动或按 -C 钉住，其余保持
	// channel.lock 的部署基线。选中多个频道时先并行解析各自的提交，
	// 再把它们一起钉进临时文件，后续 time-machine 只做一次本地解析。
	var synthesized string
	if scope.guix && len(scope.channels) > 0 {
		pins := map[string]string{}
		if scope.commit != "" {
			pins[scope.channels[0]] = scope.commit
		}
		if !p.Given("dry-run") && len(scope.channels) > 1 {
			commits, err := a.ResolveChannelsParallel(ctx, scope.channels, e.out)
			if err != nil {
				return err
			}
			for name, commit := range commits {
				pins[name] = commit
			}
		}
		synthesized, err = a.PartialChannelsFile(ctx, scope.channels, pins)
		if err != nil {
			return err
		}
		if synthesized != "" {
			defer os.Remove(synthesized)
			channels = synthesized
		}
	}
	if scope.guix && len(scope.channels) == 0 && !p.Given("dry-run") {
		// 全量刷新：枚举 channels.scm 中的浮动频道并并行解析提交，再把
		// 它们钉进临时文件交给一次 time-machine 刷新锁。枚举失败回退串行。
		names, err := a.FloatingChannels(ctx, e.out)
		if err != nil {
			fmt.Fprintf(e.out, "! 频道枚举失败，回退串行刷新: %v\n", err)
		} else if len(names) > 0 {
			commits, err := a.ResolveAnyChannelsParallel(ctx, names, e.out)
			if err != nil {
				return err
			}
			synthesized, err = a.PartialChannelsFile(ctx, names, commits)
			if err != nil {
				return err
			}
			if synthesized != "" {
				defer os.Remove(synthesized)
				channels = synthesized
			}
		}
	}
	if p.Given("dry-run") {
		return e.printUpdateDryRun(a, scope, channels, synthesized != "")
	}
	if scope.sub {
		fmt.Fprintln(e.out, "--- 子模块更新 ---")
		if err := e.updateSubmodules(a, ctx); err != nil {
			return err
		}
	}
	if scope.guix {
		changed, err := a.RefreshLock(ctx, channels)
		if err != nil {
			return err
		}
		message := lockCommitMessage(scope)
		if changed {
			hash, err := a.CommitLock(ctx, e.out, message, true)
			if err != nil {
				return err
			}
			if hash != "" {
				fmt.Fprintf(e.out, "已提交频道锁: %s %s\n", hash[:8], message)
			}
		} else {
			fmt.Fprintln(e.out, "频道锁没有变化，跳过提交")
		}
		fmt.Fprintln(e.out, "--- 对齐用户 profile 到新 lock ---")
		spec, err := a.PullToLockJob()
		if err != nil {
			return err
		}
		return e.runJob(a, spec)
	}
	return nil
}

// updateSubmodules 经 submodules 插件更新子模块：子模块机制在核心之
// 外，插件缺席时跳过并说明，不当作错误。ctx 是 update 自己的信号上下
// 文，插件动作与其余步骤一样可被 Ctrl-C 取消。
func (e *env) updateSubmodules(a *app.App, ctx context.Context) error {
	plugins := a.DeclaredPlugins()
	for _, pl := range plugins {
		if pl.ID != "submodules" || pl.Err != "" {
			continue
		}
		for _, act := range pl.Actions {
			if act.ID == "update" {
				code, err := a.RunPlugin(ctx, "submodules", "update", nil, e.out)
				if err != nil {
					return err
				}
				if code != 0 {
					return fmt.Errorf("子模块更新动作退出码 %d", code)
				}
				return nil
			}
		}
		fmt.Fprintln(e.out, "submodules 插件没有声明 update 动作，跳过子模块更新")
		return nil
	}
	fmt.Fprintln(e.out, "没有发现 submodules 插件，跳过子模块更新")
	return nil
}

// printUpdateDryRun 打印 update 将做的事并校验频道锁解析，不动手。
func (e *env) printUpdateDryRun(a *app.App, scope updateScope, channels string, partial bool) error {
	if scope.sub {
		fmt.Fprintln(e.out, "  [子模块] guix-center submodules update（插件动作）")
	}
	if scope.guix {
		if len(scope.channels) == 0 {
			fmt.Fprintln(e.out, "  [并行解析] 枚举 channels.scm 的浮动频道，各频道独立 worker 预取提交并钉进临时文件")
		} else if len(scope.channels) > 1 {
			fmt.Fprintln(e.out, "  [并行解析] 选中频道各自独立 worker 预取提交并钉进临时文件")
		}
		fmt.Fprintf(e.out, "  [刷新频道锁] guix time-machine --channels=%s -- describe --format=channels\n", channels)
		if partial {
			if len(scope.channels) > 1 {
				fmt.Fprintln(e.out, "    （部分更新的合成文件：多频道先并行解析提交再钉住，其余钉在当前部署提交）")
			} else {
				fmt.Fprintln(e.out, "    （部分更新的合成文件，目标频道浮动，其余钉在当前部署提交）")
			}
		}
		fmt.Fprintf(e.out, "  [提交频道锁] git commit -m %q channel.lock\n", lockCommitMessage(scope))
		fmt.Fprintln(e.out, "  [对齐 profile] guix time-machine --channels=channel.lock -- pull --channels=channel.lock --allow-downgrades --fallback")
	}
	// 校验现有频道锁能解析：锁住一个不合法的锁，部署会死在构建前。
	r := a.Repo()
	rel := r.Lock
	if rel == "" {
		rel = "channel.lock"
	}
	data, err := os.ReadFile(r.Abs(rel))
	switch {
	case err != nil:
		fmt.Fprintf(e.out, "  [检查] 尚没有 %s（首次锁定会创建）\n", rel)
	default:
		if _, err := guixstate.ParseChannelLock(data); err != nil {
			return fmt.Errorf("现有 %s 无效: %w", rel, err)
		}
		fmt.Fprintf(e.out, "  [检查] %s 可解析\n", rel)
	}
	return nil
}

// runPlugin 是插件动作的统一入口：第一个位置参数是动作名，其余与
// --arg 一起按 key=value 传给动作。ctx 是调用方的信号上下文，动作与
// 其余命令一样可被 Ctrl-C 取消。
func runPlugin(e *env, p cmdline.Parsed, ctx context.Context) error {
	if len(p.Positional) == 0 {
		return cmdline.Usagef("缺少动作名（用法: guix-center <插件> <动作> [key=value…]）")
	}
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	action := p.Positional[0]
	args := map[string]any{}
	for _, kv := range append(p.List("arg"), p.Positional[1:]...) {
		key, value, ok := strings.Cut(kv, "=")
		if !ok {
			return cmdline.Usagef("参数 %q 不是 key=value 形状", kv)
		}
		args[key] = value
	}
	code, err := a.RunPlugin(ctx, e.pluginID, action, args, e.out)
	if err != nil {
		return err
	}
	if code != 0 {
		return fmt.Errorf("动作退出码 %d", code)
	}
	return nil
}
