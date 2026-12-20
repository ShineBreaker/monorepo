// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package cli

import (
	"context"
	"encoding/json"
	"fmt"
	"strconv"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/cmdline"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// runInfo 打印机器与仓库的世代/频道概览；nh 的 `os info` 对应物。
func runInfo(e *env, p cmdline.Parsed) error {
	a, err := e.openApp(p)
	if err != nil {
		// info 面向机器本身，没有仓库也给出世代信息。
		if p.Str("repo") != "" {
			return err
		}
		a = nil
	}
	repoPath := ""
	if a != nil && a.Repo() != nil {
		repoPath = a.Repo().Root
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	snap := guixstate.Collect(ctx, guixstate.Options{})
	if p.Given("json") {
		type genJSON struct {
			Number  int    `json:"number"`
			Current bool   `json:"current"`
			Time    string `json:"time"`
			Label   string `json:"label,omitempty"`
			Kernel  string `json:"kernel,omitempty"`
		}
		type channelJSON struct {
			Name   string `json:"name"`
			Commit string `json:"commit"`
			Branch string `json:"branch,omitempty"`
			URL    string `json:"url,omitempty"`
		}
		type infoJSON struct {
			RepoPath string        `json:"repo,omitempty"`
			System   []genJSON     `json:"system"`
			Home     []genJSON     `json:"home"`
			Channels []channelJSON `json:"channels"`
			Free     uint64        `json:"free_bytes"`
			Errors   []string      `json:"errors,omitempty"`
		}
		out := infoJSON{Free: snap.FreeBytes, RepoPath: repoPath}
		toGen := func(gs []guixstate.Generation) []genJSON {
			res := make([]genJSON, 0, len(gs))
			for _, g := range gs {
				res = append(res, genJSON{Number: g.Number, Current: g.Current, Time: g.Time.Format(time.RFC3339), Label: g.Label, Kernel: g.Kernel})
			}
			return res
		}
		out.System = toGen(snap.System)
		out.Home = toGen(snap.Home)
		for _, c := range snap.Channels {
			out.Channels = append(out.Channels, channelJSON{Name: c.Name, Commit: c.Commit, Branch: c.Branch, URL: c.URL})
		}
		for name, err := range snap.Errors {
			out.Errors = append(out.Errors, name+": "+err.Error())
		}
		enc := json.NewEncoder(e.out)
		enc.SetIndent("", "  ")
		return enc.Encode(out)
	}
	if repoPath != "" {
		fmt.Fprintf(e.out, "配置仓库: %s\n", repoPath)
	}
	if len(snap.System) == 0 && len(snap.Home) == 0 {
		fmt.Fprintln(e.out, "未能读取世代信息。")
	} else {
		printLayer := func(title string, gs []guixstate.Generation) {
			if len(gs) == 0 {
				fmt.Fprintf(e.out, "%s: （无）\n", title)
				return
			}
			layer := guixstate.System
			if title == "Home" {
				layer = guixstate.Home
			}
			cur, ok := snap.CurrentGeneration(layer)
			if ok {
				fmt.Fprintf(e.out, "%s 当前: 第 %d 代  %s  %s\n", title, cur.Number, cur.Time.Format("2006-01-02 15:04"), cur.Label)
			}
			fmt.Fprintf(e.out, "%s 世代（最新在前）:\n", title)
			for _, g := range gs {
				mark := " "
				if g.Current {
					mark = "*"
				}
				fmt.Fprintf(e.out, " %s %4d  %s  %s\n", mark, g.Number, g.Time.Format("2006-01-02 15:04"), strings.TrimSpace(g.Label))
			}
		}
		printLayer("系统", snap.System)
		printLayer("Home", snap.Home)
	}
	if len(snap.Channels) > 0 {
		fmt.Fprintln(e.out, "频道:")
		for _, c := range snap.Channels {
			fmt.Fprintf(e.out, "  %-12s %s  %s\n", c.Name, shortCLICommit(c.Commit), c.Branch)
		}
	}
	for name, err := range snap.Errors {
		fmt.Fprintf(e.errOut, "! %s: %v\n", name, err)
	}
	return nil
}

func shortCLICommit(commit string) string {
	if len(commit) > 8 {
		return commit[:8]
	}
	return commit
}

// parseLayer arg 把 system|home 解析成层。
func parseLayerArg(raw string) (guixstate.Layer, bool) {
	switch raw {
	case "system", "系统":
		return guixstate.System, true
	case "home", "Home", "home-manager":
		return guixstate.Home, true
	}
	return "", false
}

// runRollback 切到指定（或缺省为上一代）世代；system 走特权助手。
func runRollback(e *env, p cmdline.Parsed) error {
	layer := guixstate.System
	rest := append([]string(nil), p.Positional...)
	if len(rest) > 0 {
		if l, ok := parseLayerArg(rest[0]); ok {
			layer = l
			rest = rest[1:]
		}
	}
	if len(rest) > 1 {
		return cmdline.Usagef("用法: guix-center rollback [system|home] [世代号]")
	}
	target := 0
	if len(rest) == 1 {
		n, err := strconv.Atoi(rest[0])
		if err != nil || n <= 0 {
			return cmdline.Usagef("世代号必须是正整数: %q", rest[0])
		}
		target = n
	}
	a, err := e.openApp(p)
	if err != nil {
		return err
	}
	plan := a.Plan()
	if target == 0 {
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		defer cancel()
		gens, err := guixstate.Generations(ctx, layer)
		if err != nil {
			return fmt.Errorf("列出 %s 世代: %w", layer, err)
		}
		cur := 0
		for _, g := range gens {
			if g.Current {
				cur = g.Number
				break
			}
		}
		for _, g := range gens {
			if g.Number < cur && (target == 0 || g.Number > target) {
				target = g.Number
			}
		}
		if target == 0 {
			return fmt.Errorf("%s 没有更早的世代可回滚", layer)
		}
	}
	argv, err := plan.SwitchGeneration(layer, target)
	if err != nil {
		return err
	}
	title := fmt.Sprintf("回滚 %s 到第 %d 代", layer, target)
	privileged := layer == guixstate.System
	if p.Given("dry-run") {
		e.printArgv(title, argv, privileged)
		return nil
	}
	spec, err := a.CommandJob(title, privileged, plan.Dir, argv)
	if err != nil {
		return err
	}
	return e.runJob(a, spec)
}

// runDiff 比较两代保存的配置；无参数比较最新两代，单参数把该代与
// 当前世代的配置对比。
func runDiff(e *env, p cmdline.Parsed) error {
	layer := guixstate.System
	var nums []int
	for _, raw := range p.Positional {
		if l, ok := parseLayerArg(raw); ok && len(nums) == 0 {
			layer = l
			continue
		}
		n, err := strconv.Atoi(raw)
		if err != nil || n <= 0 {
			return cmdline.Usagef("用法: guix-center diff [system|home] [世代号 [世代号]]")
		}
		nums = append(nums, n)
	}
	if len(nums) > 2 {
		return cmdline.Usagef("用法: guix-center diff [system|home] [世代号 [世代号]]")
	}
	if _, err := e.openApp(p); err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	gens, err := guixstate.Generations(ctx, layer)
	if err != nil {
		return fmt.Errorf("列出 %s 世代: %w", layer, err)
	}
	byNum := map[int]guixstate.Generation{}
	for _, g := range gens {
		byNum[g.Number] = g
	}
	if len(gens) == 0 {
		return fmt.Errorf("%s 没有世代", layer)
	}
	var from, to int
	switch len(nums) {
	case 2:
		from, to = nums[0], nums[1]
	case 1:
		from = nums[0]
		for _, g := range gens {
			if g.Current {
				to = g.Number
				break
			}
		}
		if to == 0 {
			to = gens[0].Number
		}
	case 0:
		if len(gens) < 2 {
			return fmt.Errorf("%s 只有一个世代，无法比较", layer)
		}
		to = gens[0].Number
		from = gens[1].Number
	}
	if from == to {
		fmt.Fprintln(e.out, "两代相同，没有差异。")
		return nil
	}
	gOld, okOld := byNum[from]
	gNew, okNew := byNum[to]
	if !okOld || !okNew {
		return fmt.Errorf("找不到指定的 %s 世代: %d / %d", layer, from, to)
	}
	if gOld.ConfigFile == "" || gNew.ConfigFile == "" {
		return fmt.Errorf("世代缺少保存的配置文件: %d / %d", from, to)
	}
	comparison, err := deploy.ReadComparison(gOld.ConfigFile, gNew.ConfigFile)
	if err != nil {
		return err
	}
	fmt.Fprintf(e.out, "--- %s 第 %d 代\n+++ %s 第 %d 代\n", layer, from, layer, to)
	if !comparison.Changed() {
		fmt.Fprintln(e.out, "两代保存的配置相同。")
		return nil
	}
	fmt.Fprint(e.out, comparison.Unified(3))
	return nil
}
