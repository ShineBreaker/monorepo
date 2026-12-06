// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	"errors"
	"log"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// RefreshIndexes builds the local channel indexes on a goroutine: the
// channels of the opened repository (else the machine's) paired with
// the checkouts under ~/.cache/guix/checkouts. The result arrives as a
// SnapshotReady event.
func (a *App) RefreshIndexes() {
	a.mu.Lock()
	a.indexRevision++
	rev, model, snap := a.indexRevision, a.model, a.snapshot
	a.mu.Unlock()
	a.wg.Go(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
		defer cancel()
		var ev channeldb.KernelEvaluation
		if model != nil && model.Repo.Lock != "" {
			ev.Lock = model.Repo.Abs(model.Repo.Lock)
		}
		if err := a.refreshIndexes(ctx, rev, wantedChannels(model, snap), ev); err != nil {
			a.publishRefresh(&a.indexRevision, rev, Event{Kind: SnapshotReady, Err: err}, nil)
		}
	})
}

func (a *App) refreshIndexes(ctx context.Context, rev uint64, channels []channeldb.Channel, ev channeldb.KernelEvaluation) error {
	checkouts, err := channeldb.Discover()
	if err != nil {
		return err
	}
	matched, _, _ := channeldb.MatchCheckouts(checkouts, channels)
	// 无配置的频道只要有 checkout 也索引：搜索应该覆盖本地已有的全部内容。
	used := map[string]bool{}
	for _, m := range matched {
		used[m.Checkout.Dir] = true
	}
	type todo struct {
		name string
		co   channeldb.Checkout
	}
	var jobs []todo
	for _, m := range matched {
		jobs = append(jobs, todo{m.Channel.Name, m.Checkout})
	}
	for _, co := range checkouts {
		if !used[co.Dir] {
			jobs = append(jobs, todo{"", co})
		}
	}
	cache, err := channeldb.DefaultCacheDir()
	if err != nil {
		return err
	}
	indexes := make([]*channeldb.Index, len(jobs))
	failures := make([]error, len(jobs))
	var wg sync.WaitGroup
	sem := make(chan struct{}, 2)
	for i, j := range jobs {
		wg.Go(func() {
			sem <- struct{}{}
			defer func() { <-sem }()
			indexes[i], failures[i] = channeldb.BuildFor(ctx, j.co, j.name, cache)
		})
	}
	wg.Wait()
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
	a.publishRefresh(&a.indexRevision, rev, Event{Kind: SnapshotReady, Err: errors.Join(failures...)}, func() {
		a.indexes = indexes
		a.kernels, a.firmwares = kernels, firmwares
	})
	return nil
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
