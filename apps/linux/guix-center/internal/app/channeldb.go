// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"errors"
	"fmt"
	"io"
	"log"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// RefreshIndexes builds the local channel indexes on a goroutine: the
// channels of the opened repository (else the machine's) paired with
// the checkouts under ~/.cache/guix/checkouts. The result arrives as a
// SnapshotReady event. 重建单飞：进行中收到的新请求只推进索引版本，
// 当前这趟结束后用最新的模型与快照补跑一趟，多个请求合并成一次。
func (a *App) RefreshIndexes() {
	a.mu.Lock()
	a.indexRevision++
	if a.indexBuilding {
		a.mu.Unlock()
		return
	}
	a.indexBuilding = true
	a.mu.Unlock()
	a.wg.Go(a.indexBuildLoop)
}

// RefreshIndexesJob 把索引重建放进作业流：用户在界面上按下「刷新缓存」
// 时能看到进度的载体，而不是后台静默刷新。自动刷新不经过这里；后台
// 重建进行中时拒绝新作业（界面按钮此刻也禁用）。
func (a *App) RefreshIndexesJob() (string, error) {
	a.mu.Lock()
	if a.indexBuilding {
		a.mu.Unlock()
		return "", fmt.Errorf("频道索引正在重建: %w", errs.ErrValidation)
	}
	a.indexBuilding = true
	a.mu.Unlock()
	return a.start("重建频道索引", false, func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("index", "正在重建本地频道索引…",
				stageDef("scan", "扫描频道定义"),
				stageDef("apply", "更新搜索索引"),
			))
			jb.updateProgress(func(p *JobProgress) { p.startStage("scan", "正在读取本地频道并解析软件包与服务…") })
		}
		r := a.buildIndexes(ctx)
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("scan", StageDone, fmt.Sprintf("%d 个频道", len(r.data.indexes)), 0)
				p.startStage("apply", "正在更新本地目录索引…")
			})
		}
		a.mu.Lock()
		if a.indexRevision != r.rev {
			// 重建期间又来了请求或模型重载：交给后台循环接着跑最新
			// 一趟，占用保持到那趟结束。
			a.mu.Unlock()
			a.wg.Go(a.indexBuildLoop)
		} else {
			a.indexBuilding = false
			a.mu.Unlock()
		}
		a.applyIndexes(r)
		return r.err
	}), nil
}

// IndexesBuilding 报告本地频道索引是否正在重建。
func (a *App) IndexesBuilding() bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.indexBuilding
}

// indexBuildLoop 在单飞占用里重建索引，直到没有更新的请求。结果落地
// 前先释放占用再发 SnapshotReady，界面按事件重读 IndexesBuilding 时
// 已经是可再次刷新。
func (a *App) indexBuildLoop() {
	for {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
		r := a.buildIndexes(ctx)
		cancel()
		a.mu.Lock()
		if a.indexRevision != r.rev {
			a.mu.Unlock()
			continue
		}
		a.indexBuilding = false
		a.mu.Unlock()
		a.applyIndexes(r)
		return
	}
}

// indexData 是一趟索引重建的产物；failures 是非致命失败（个别频道建
// 不出索引、锁物化失败），已建好的索引仍然发布，错误随事件上浮。
type indexData struct {
	indexes   []*channeldb.Index
	kernels   []string
	firmwares []string
	failures  []error
}

// indexResult 绑定一趟重建的产物与它开始时对应的索引版本。
type indexResult struct {
	rev  uint64
	data indexData
	err  error
}

// buildIndexes 捕获当前模型与快照跑一趟重建，不改 App 状态，由调用方
// 决定是否落地。
func (a *App) buildIndexes(ctx context.Context) indexResult {
	a.mu.Lock()
	rev, model, snap := a.indexRevision, a.model, a.snapshot
	a.mu.Unlock()
	var ev channeldb.KernelEvaluation
	if model != nil && model.Repo.Lock != "" {
		ev.Lock = model.Repo.Abs(model.Repo.Lock)
	}
	data, err := a.refreshIndexes(ctx, model, wantedChannels(model, snap), ev)
	return indexResult{rev: rev, data: data, err: err}
}

// applyIndexes 在结果仍是最新版本时落地并发布 SnapshotReady；过期结果
// 丢弃，更新的一趟会发布。
func (a *App) applyIndexes(r indexResult) {
	if r.err != nil {
		a.publishRefresh(&a.indexRevision, r.rev, Event{Kind: SnapshotReady, Err: r.err}, nil)
		return
	}
	a.publishRefresh(&a.indexRevision, r.rev, Event{Kind: SnapshotReady, Err: errors.Join(r.data.failures...)}, func() {
		a.indexes, a.kernels, a.firmwares = r.data.indexes, r.data.kernels, r.data.firmwares
	})
}

// lockPins 读 channel.lock 的钉子：频道名到提交。没有模型或没有锁时
// 返回空表，所有频道按本体 HEAD 索引。
func lockPins(m *config.Model) map[string]string {
	out := map[string]string{}
	if m == nil {
		return out
	}
	for _, ch := range m.LockedChannels {
		if ch.Name != "" {
			out[ch.Name] = ch.Commit
		}
	}
	return out
}

// refreshIndexes 计算一趟索引重建的结果，不改 App 状态。
func (a *App) refreshIndexes(ctx context.Context, model *config.Model, channels []channeldb.Channel, ev channeldb.KernelEvaluation) (indexData, error) {
	checkouts, err := channeldb.Discover()
	if err != nil {
		return indexData{}, err
	}
	matched, unmatched, _ := channeldb.MatchCheckouts(checkouts, channels)
	// 无配置的频道只要有 checkout 也索引：搜索应该覆盖本地已有的全部内容。
	type todo struct {
		name   string
		co     channeldb.Checkout
		locked channeldb.Checkout // 物化的锁定提交工作树，非空时索引它而不是本体
		base   channeldb.Checkout // locked 所属的本体，cleanup 用
	}
	var jobs []todo
	// 索引对齐 channel.lock：锁里有钉子的频道物化到钉住的提交再索引，
	// 搜到的包就是能部署的包。物化失败（锁提交不在本地克隆）记为
	// 该频道的失败并退回本体 HEAD，错误随事件上浮，不静默蒙混。
	pins := lockPins(model)
	var lockErrs []error
	for _, m := range matched {
		j := todo{name: m.Channel.Name, co: m.Checkout}
		if pin, ok := pins[m.Channel.Name]; ok && pin != "" && pin != m.Checkout.Commit {
			locked, err := channeldb.LockedCheckout(ctx, m.Checkout, pin)
			if err != nil {
				lockErrs = append(lockErrs, fmt.Errorf("%s: %w", m.Channel.Name, err))
			} else {
				j.locked, j.base = locked, m.Checkout
			}
		}
		jobs = append(jobs, j)
	}
	for _, co := range unmatched {
		jobs = append(jobs, todo{name: "", co: co})
	}
	cache, err := channeldb.DefaultCacheDir()
	if err != nil {
		return indexData{}, err
	}
	indexes := make([]*channeldb.Index, len(jobs))
	failures := make([]error, len(jobs))
	var wg sync.WaitGroup
	sem := make(chan struct{}, 2)
	for i, j := range jobs {
		wg.Go(func() {
			sem <- struct{}{}
			defer func() { <-sem }()
			co := j.co
			if j.locked.Dir != "" {
				co = j.locked
				defer channeldb.CleanupLockedCheckout(ctx, j.base, j.locked)
			}
			indexes[i], failures[i] = channeldb.BuildFor(ctx, co, j.name, cache)
		})
	}
	wg.Wait()
	failures = append(failures, lockErrs...)
	indexes = slices.DeleteFunc(indexes, func(idx *channeldb.Index) bool { return idx == nil })
	kernels, firmwares := candidatesOf(indexes)
	// 内核候选改用事实枚举：与部署同一把锁的频道求值，判据是包的
	// base-initrd-modules 属性。静态索引看不到宏与别名定义的内核，
	// 前缀过滤又会收进 linux-pam 这类非内核；枚举失败退回静态候选，
	// 字段本身始终允许自由输入，枚举只是补全清单。
	if evaluated, err := channeldb.EnumerateKernels(ctx, ev, cache); err == nil {
		kernels = evaluated
	} else {
		log.Printf("guix-center: 内核枚举失败，退回静态索引: %v", err)
	}
	return indexData{indexes: indexes, kernels: kernels, firmwares: firmwares, failures: failures}, nil
}

// wantedChannels prefers declarations from the repository over the running Guix.
func wantedChannels(m *config.Model, snap *guixstate.Snapshot) []channeldb.Channel {
	if m != nil && len(m.Channels) > 0 {
		out := make([]channeldb.Channel, 0, len(m.Channels))
		for _, ch := range m.Channels {
			out = append(out, channeldb.Channel{Name: ch.Name, URL: ch.URL})
		}
		return out
	}
	if snap == nil {
		return nil
	}
	out := make([]channeldb.Channel, 0, len(snap.Channels))
	for _, ch := range snap.Channels {
		out = append(out, channeldb.Channel{Name: ch.Name, URL: ch.URL})
	}
	return out
}

// Indexes 是建好的频道索引；没建好前是 nil。
func (a *App) Indexes() []*channeldb.Index {
	a.mu.Lock()
	defer a.mu.Unlock()
	return append([]*channeldb.Index(nil), a.indexes...)
}

// SearchLocal 在本地索引里搜包或服务。
func (a *App) SearchLocal(kind, query string) []channeldb.Hit {
	return channeldb.Search(a.Indexes(), query, kind, 40)
}

// LookupServiceSchema 找一个服务类型的完整 schema。
func (a *App) LookupServiceSchema(name string) (*channeldb.Service, bool) {
	return channeldb.LookupService(a.Indexes(), name)
}

// DomainOfServiceType 把一个服务类型名归到网络页、桌面页或系统页：先查
// 已建好的频道索引里的 schema 模块，再退到内置关键词表。返回 "" 表示
// 两边都归不了类，界面放系统页。
func (a *App) DomainOfServiceType(typeName string) string {
	return channeldb.DomainOfServiceType(a.Indexes(), typeName)
}

// candidatesOf 预筛内核与固件候选，界面不必每帧扫全量索引。
func candidatesOf(indexes []*channeldb.Index) (kernels, firmwares []string) {
	kseen, fseen := map[string]bool{}, map[string]bool{}
	for _, idx := range indexes {
		for _, p := range idx.Packages {
			if (p.Name == "linux" || strings.HasPrefix(p.Name, "linux-")) && !strings.Contains(p.Name, "firmware") && !strings.Contains(p.Name, "module") && !strings.Contains(p.Name, "headers") && !kseen[p.Name] {
				kseen[p.Name] = true
				kernels = append(kernels, p.Name)
			}
			if strings.Contains(p.Name, "firmware") && !fseen[p.Name] {
				fseen[p.Name] = true
				firmwares = append(firmwares, p.Name)
			}
		}
	}
	return kernels, firmwares
}

// KernelCandidates 与 FirmwareCandidates 是索引建好后的候选清单。
func (a *App) KernelCandidates() []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return append([]string(nil), a.kernels...)
}
func (a *App) FirmwareCandidates() []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return append([]string(nil), a.firmwares...)
}
