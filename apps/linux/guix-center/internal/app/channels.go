// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"errors"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const defaultChannelsRef = "%default-channels"

// PullChannels runs guix pull -C channels.scm as a job: it fetches and
// builds the channels the repository declares. The current guix pulls, not
// the lock's time-machine: the point of the action is a newer guix. It is
// per-user, unprivileged. Deployments keep using the lock until the user
// locks again.
//
// With names empty every floating channel moves to its branch head. With
// names set only those channels float: the job synthesizes a temporary
// channels file in which every other floating channel is pinned at the
// commit guix describe reports for the currently deployed guix, so a
// partial update advances exactly the selection. The pulled guix then
// feeds the index rebuild, because the checkouts under
// ~/.cache/guix/checkouts change with every pull.
func (a *App) PullChannels(names ...string) (string, error) {
	repo := a.Repo()
	if repo == nil {
		return "", errs.ErrNotFound
	}
	if repo.Channels == "" {
		return "", fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	if a.PullRunning() {
		return "", fmt.Errorf("已有频道更新作业在运行: %w", errs.ErrValidation)
	}
	selected, err := normalizeChannelSelection(names)
	if err != nil {
		return "", err
	}
	if len(selected) > 0 {
		if err := validateChannelSelection(a.Model(), selected); err != nil {
			return "", err
		}
	}
	title := "更新频道"
	if len(selected) > 0 {
		title = "更新频道（" + strings.Join(selected, "、") + "）"
	}
	return a.start(title, false, func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("channels", "正在准备更新频道…",
				stageDef("resolve", "同步频道源码"),
				stageDef("pull-build", "构建频道环境"),
				stageDef("lock", "锁定频道版本"),
				stageDef("index", "刷新本地索引"),
			))
			jb.updateProgress(func(p *JobProgress) {
				p.startStage("resolve", "正在检查待更新的频道清单…")
			})
		}
		channelsFile := repo.Abs(repo.Channels)
		if len(selected) == 0 {
			// 全量更新：先枚举 channels.scm 里的全部浮动频道，再并行解析
			// 预取；枚举失败（不可求值的 channels 文件）回退原串行 pull。
			names, err := a.FloatingChannels(ctx, out)
			if err != nil {
				fmt.Fprintf(out, "! 频道枚举失败，回退串行解析: %v\n", err)
			} else if len(names) > 0 {
				commits, err := a.resolveChannelsParallel(ctx, channelsFile, repo.Root, names, out)
				if err != nil {
					return err
				}
				pinned, err := synthesizePartialChannels(ctx, a, repo, names, commits)
				if err != nil {
					return err
				}
				if pinned != "" {
					channelsFile = pinned
					defer os.Remove(pinned)
				}
			}
		} else if len(selected) > 1 {
			// 多频道：每个频道一个 Guile worker 并行解析、认证并预取
			// 提交，随后把它们都钉进合成的 channels 文件，让 guix pull
			// 只做一次本地解析与一次共享的 Guix 构建。
			commits, err := a.resolveChannelsParallel(ctx, channelsFile, repo.Root, selected, out)
			if err != nil {
				return err
			}
			pinned, err := synthesizePartialChannels(ctx, a, repo, selected, commits)
			if err != nil {
				return err
			}
			if pinned != "" {
				channelsFile = pinned
				defer os.Remove(pinned)
			}
		} else if len(selected) > 0 {
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					p.upsertItem(JobItem{
						ID:       "ch:" + selected[0],
						Kind:     "channel",
						Label:    selected[0],
						Status:   StageRunning,
						Detail:   "拉取最新提交",
						Progress: -1,
					})
					p.Summary = "正在同步频道 " + selected[0] + "…"
				})
			}
			pinned, err := synthesizePartialChannels(ctx, a, repo, selected, nil)
			if err != nil {
				return err
			}
			if pinned != "" {
				channelsFile = pinned
				defer os.Remove(pinned)
			}
		}
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("resolve", StageDone, "", 0)
				p.startStage("pull-build", "正在构建并切换新频道环境…")
			})
		}
		argv := []string{guixstate.GuixPath(), "pull", "-C", channelsFile}
		if _, err := deploy.RunCommand(ctx, a.deployRunner(out, repo.Root), false, title, repo.Root, argv); err != nil {
			return err
		}
		// 更新成功后自动锁定：部署走 channel.lock，不重新锁定的话
		// 刚拉到的包能搜到却装不上。锁定失败不掩盖已经成功的更新，
		// 返回组合错误让两个事实都出现在作业输出里。
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("pull-build", StageDone, "", 0)
				p.startStage("lock", "正在写入 channel.lock 锁定当前版本…")
			})
		}
		a.RefreshSnapshot()
		if err := a.lockChannelsInline(ctx, out, repo); err != nil {
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					p.finishStage("lock", StageFailed, "自动锁定失败", 0)
				})
			}
			fmt.Fprintf(out, "自动锁定失败: %v（更新本身已成功，可手动锁定）\n", err)
		} else if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("lock", StageDone, "已锁定", 0)
			})
		}
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.startStage("index", "正在触发本地频道索引更新…")
			})
		}
		a.RefreshIndexes()
		a.GitStatus()
		return nil
	}), nil
}

// lockChannelsInline 是 LockChannels 的作业内联版本：读 guix describe
// 的频道锁原子写进 lock 文件并进快照链，不开新作业。调用前必须已
// 持有仓库一致性（同一作业内），写锁在 writeChanges 内部拿。
func (a *App) lockChannelsInline(ctx context.Context, out io.Writer, repo *config.Repo) error {
	rel := repo.Lock
	if rel == "" {
		rel = "channel.lock"
	}
	old, err := os.ReadFile(repo.Abs(rel))
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	fmt.Fprintln(out, "自动锁定当前频道…")
	describeOut, _, err := a.runner.Run(ctx, exec.Job{
		Title: "锁定频道",
		Dir:   repo.Root,
		Argv:  []string{guixstate.GuixPath(), "describe", "-f", "channels"},
		Env:   a.unprivilegedEnv(),
	})
	if err != nil {
		return err
	}
	if _, err := guixstate.ParseChannelLock(describeOut); err != nil {
		return fmt.Errorf("guix describe 的频道锁无效: %w", err)
	}
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	return a.writeChanges(m, []config.Change{{File: rel, Old: old, New: describeOut, Summary: "锁定频道"}})
}

// PullRunning reports whether a channel pull job is still running: guix
// pull is global to the user's guix, so concurrent pulls make no sense.
func (a *App) PullRunning() bool {
	for _, j := range a.Jobs() {
		if strings.HasPrefix(j.Title, "更新频道") && j.State == "running" {
			return true
		}
	}
	return false
}

// normalizeChannelSelection 去重并按字母序，空名是输入错误。
func normalizeChannelSelection(names []string) ([]string, error) {
	if len(names) == 0 {
		return nil, nil
	}
	set := map[string]bool{}
	for _, name := range names {
		if name == "" {
			return nil, fmt.Errorf("频道名为空: %w", errs.ErrValidation)
		}
		set[name] = true
	}
	out := slices.Sorted(maps.Keys(set))
	return out, nil
}

// validateChannelSelection 拒绝不在声明里或已写死提交的频道：前者无可
// 浮动的声明，后者被 (commit …) 固定，钉住其余的文件改不动它。
func validateChannelSelection(m *config.Model, selected []string) error {
	if m == nil {
		return errs.ErrNotFound
	}
	declared := map[string]config.Channel{}
	for _, ch := range m.Channels {
		if ch.Name != "" {
			declared[ch.Name] = ch
		}
	}
	var undeclared, pinned []string
	for _, name := range selected {
		ch, ok := declared[name]
		if !ok {
			undeclared = append(undeclared, name)
			continue
		}
		if ch.Node != nil && ch.Node.Find("commit") != nil {
			pinned = append(pinned, name)
		}
	}
	switch {
	case len(undeclared) > 0:
		return fmt.Errorf("%s 未在 channels.scm 声明，不能单独更新: %w", strings.Join(undeclared, "、"), errs.ErrValidation)
	case len(pinned) > 0:
		return fmt.Errorf("%s 已用 commit 锁定，先解除锁定再更新: %w", strings.Join(pinned, "、"), errs.ErrValidation)
	}
	return nil
}

// channelPin 是一个频道钉住的基线提交。
type channelPin struct {
	Name, URL, Branch, Commit string
}

// PartialChannelsFile 把仓库的 channels.scm 改写成部分更新的临时副
// 本，落在仓库 tmp/ 下：selected 里的频道保持浮动（pinCommits 里在列
// 的钉到给定提交），其余浮动的频道钉在 guix describe 报告的当前提交。
// 不需要任何编辑时返回空串，调用方直接用原文件。调用方负责删除返回
// 的临时文件。
func (a *App) PartialChannelsFile(ctx context.Context, selected []string, pinCommits map[string]string) (string, error) {
	repo := a.Repo()
	if repo == nil {
		return "", errs.ErrNotFound
	}
	return synthesizePartialChannels(ctx, a, repo, selected, pinCommits)
}

// synthesizePartialChannels 把仓库的 channels.scm 改写成部分更新的临时
// 副本：选中的频道保持浮动，其余浮动的频道钉在 guix describe 报告的当
// 前提交。钉子插进原文件的副本，位置与字段文本分毫不动。引用
// %default-channels 且 guix 不在选中集时，符号替换成钉住的 (list …)。
// 不需要任何编辑时返回空串，调用方直接用原文件。
func synthesizePartialChannels(ctx context.Context, a *App, repo *config.Repo, selected []string, pinCommits map[string]string) (string, error) {
	data, err := os.ReadFile(repo.Abs(repo.Channels))
	if err != nil {
		return "", err
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return "", fmt.Errorf("解析 channels.scm 失败: %w", err)
	}
	out, _, err := a.runner.Run(ctx, exec.Job{
		Title: "读取当前频道提交",
		Dir:   repo.Root,
		Argv:  []string{guixstate.GuixPath(), "describe", "-f", "channels"},
		Env:   a.unprivilegedEnv(),
	})
	if err != nil {
		return "", fmt.Errorf("部分更新需要当前部署的频道提交: %w", err)
	}
	commits, err := guixstate.ParseChannelLock(out)
	if err != nil {
		return "", err
	}
	baseline := make([]channelPin, 0, len(commits))
	for _, c := range commits {
		baseline = append(baseline, channelPin{Name: c.Name, URL: c.URL, Branch: c.Branch, Commit: c.Commit})
	}
	edited, needed, err := synthesizePinnedChannels(src.Data, baseline, selected, pinCommits)
	if err != nil {
		return "", err
	}
	if !needed {
		return "", nil
	}
	if err := os.MkdirAll(filepath.Join(repo.Root, "tmp"), 0o755); err != nil {
		return "", err
	}
	tmp, err := os.CreateTemp(filepath.Join(repo.Root, "tmp"), "channels-*.scm")
	if err != nil {
		return "", err
	}
	defer tmp.Close()
	if _, err := tmp.Write(edited); err != nil {
		os.Remove(tmp.Name())
		return "", err
	}
	return tmp.Name(), nil
}

type channelEdit struct{ start, end int }

// synthesizePinnedChannels 是合成逻辑本身，纯函数便于测试：walk 一遍
// channels.scm，收集钉住未选中频道的插入与 %default-channels 的替换。
// pinCommits 给选中频道里的显式钉子：在列的频道不保持浮动，钉到给定
// 提交（命令行 -C）。位置倒序应用，字节偏移保持指向原文。返回是否
// 需要编辑：全部频道都在选中集或已锁定时原文件就够。
func synthesizePinnedChannels(data []byte, baseline []channelPin, selected []string, pinCommits map[string]string) ([]byte, bool, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, false, err
	}
	set := map[string]bool{}
	for _, name := range selected {
		set[name] = true
	}
	var inserts []channelEdit
	texts := map[channelEdit][]byte{}
	var missing []string
	guixDeclared := false
	var walk func(n *sexp.Node)
	walk = func(n *sexp.Node) {
		switch {
		case n.IsList("channel"):
			name := config.ChannelName(n)
			if name == "guix" {
				guixDeclared = true
			}
			if commit, pinned := pinCommits[name]; pinned && commit != "" {
				// 显式钉：已有 commit 字段替换其值，没有在闭括号前插。
				if c := n.Find("commit"); c != nil && len(c.Forms()) > 1 {
					val := c.Forms()[1]
					ed := channelEdit{val.Start, val.End}
					inserts = append(inserts, ed)
					texts[ed] = []byte(sexp.QuoteString(commit))
				} else {
					ed := channelEdit{n.Close, n.Close}
					inserts = append(inserts, ed)
					texts[ed] = []byte(" (commit " + sexp.QuoteString(commit) + ")")
				}
				return
			}
			if name == "" || set[name] || n.Find("commit") != nil {
				return
			}
			pin, ok := findBaseline(baseline, name)
			if !ok {
				missing = append(missing, name)
				return
			}
			ed := channelEdit{n.Close, n.Close}
			inserts = append(inserts, ed)
			texts[ed] = []byte(channelPinSnippet(pin))
		case n.Kind == sexp.Symbol && n.Text == defaultChannelsRef:
			if commit, pinned := pinCommits["guix"]; pinned && commit != "" {
				// 选中的隐式 guix 已解析到提交：钉住，但保留 default 频道
				// 自带的 URL、分支与 introduction，不重写定义。
				ed := channelEdit{n.Start, n.End}
				inserts = append(inserts, ed)
				texts[ed] = []byte(defaultInheritedPinned(commit))
				return
			}
			if set["guix"] {
				return
			}
			pin, ok := findBaseline(baseline, "guix")
			if !ok {
				return
			}
			ed := channelEdit{n.Start, n.End}
			inserts = append(inserts, ed)
			texts[ed] = []byte(defaultPinnedList(pin))
		case n.Kind == sexp.List || n.Kind == sexp.File:
			for _, child := range n.Children {
				walk(child)
			}
		}
	}
	walk(src.Root)
	if len(missing) > 0 {
		return nil, false, fmt.Errorf("未选中的 %s 没有已部署的提交可钉住，先全量更新一次: %w", strings.Join(missing, "、"), errs.ErrValidation)
	}
	// guix 已用 (channel …) 显式声明时，%default-channels 里的 guix 是重复：
	// 替换为空列表，让显式声明（已被钉住或选中浮动）单独决定它的版本。
	if guixDeclared {
		for ed, text := range texts {
			if ed.start != ed.end && strings.HasPrefix(string(text), "(list (channel") {
				texts[ed] = []byte("(list)")
			}
		}
	}
	slices.SortStableFunc(inserts, func(x, y channelEdit) int { return y.start - x.start })
	out := data
	for _, ed := range inserts {
		if ed.start == ed.end {
			out = sexp.Insert(out, ed.start, texts[ed])
		} else {
			out = sexp.Replace(out, ed.start, ed.end, texts[ed])
		}
	}
	if len(inserts) == 0 {
		return out, false, nil
	}
	return out, true, nil
}

func findBaseline(baseline []channelPin, name string) (channelPin, bool) {
	for _, pin := range baseline {
		if pin.Name == name {
			return pin, true
		}
	}
	return channelPin{}, false
}

// channelPinSnippet 是行内钉子，插进频道表的闭括号前：单行多行
// 声明都成立，不靠对缩进的猜测。defaultPinnedList 按 guix describe 的
// 频道锁格式排版，生成的临时文件能直接再当锁用。
func channelPinSnippet(pin channelPin) string {
	return " (commit " + sexp.QuoteString(pin.Commit) + ")"
}

// defaultInheritedPinned pins the implicit %default-channels guix without
// spelling out url/branch/introduction again: inherit from the default
// channel record and override only the commit.
func defaultInheritedPinned(commit string) string {
	return "(list (channel\n        (inherit (car %default-channels))\n        (commit\n         " +
		sexp.QuoteString(commit) + ")))"
}

func defaultPinnedList(pin channelPin) string {
	var b strings.Builder
	b.WriteString("(list (channel\n        (name '")
	b.WriteString(pin.Name)
	b.WriteString(")\n        (url ")
	b.WriteString(sexp.QuoteString(pin.URL))
	b.WriteString(")")
	if pin.Branch != "" {
		b.WriteString("\n        (branch ")
		b.WriteString(sexp.QuoteString(pin.Branch))
		b.WriteString(")")
	}
	b.WriteString("\n        (commit\n         ")
	b.WriteString(sexp.QuoteString(pin.Commit))
	b.WriteString(")))")
	return b.String()
}

// LockChannels writes guix describe -f channels into the lock file,
// atomically, as the user. The write joins the edit history chain like any
// edit: baseline first, snapshot after; undo reaches the previous lock.
// Without a channels.scm in the repository there is nothing meaningful to
// lock against: the describe would capture the user's current guix, which
// the lock is supposed to replace.
func (a *App) LockChannels() error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	repo := a.Repo()
	if repo == nil {
		return errs.ErrNotFound
	}
	if repo.Channels == "" {
		return fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	rel := repo.Lock
	if rel == "" {
		rel = "channel.lock"
	}
	old, err := os.ReadFile(repo.Abs(rel))
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return a.beginJob("锁定频道", false).run(func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("channels", "正在读取当前频道版本…",
				stageDef("describe", "读取当前版本"),
				stageDef("write", "写入 channel.lock"),
				stageDef("index", "刷新本地索引"),
			))
			jb.updateProgress(func(p *JobProgress) { p.startStage("describe", "正在读取当前已部署频道提交…") })
		}
		outBytes, _, err := a.runner.Run(ctx, exec.Job{
			Title: "锁定频道",
			Dir:   repo.Root,
			Argv:  []string{guixstate.GuixPath(), "describe", "-f", "channels"},
			Env:   a.unprivilegedEnv(),
		})
		if err != nil {
			return err
		}
		if _, err := guixstate.ParseChannelLock(outBytes); err != nil {
			return fmt.Errorf("guix describe 的频道锁无效: %w", err)
		}
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("describe", StageDone, "", 0)
				p.startStage("write", "正在写入 channel.lock…")
			})
		}
		m := a.Model()
		if m == nil {
			return errs.ErrNotFound
		}
		if err := a.writeChanges(m, []config.Change{{File: rel, Old: old, New: outBytes, Summary: "锁定频道"}}); err != nil {
			return err
		}
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("write", StageDone, "", 0)
				p.startStage("index", "正在刷新本地索引…")
			})
		}
		a.RefreshIndexes()
		return nil
	})
}

// LocateUpdate runs guix locate --update: the locate database refreshes so
// the file search finds freshly installed files. Per-user, unprivileged.
func (a *App) LocateUpdate() (string, error) {
	spec := a.LocateJob()
	return a.start(spec.Title, spec.Privileged, spec.Run), nil
}
