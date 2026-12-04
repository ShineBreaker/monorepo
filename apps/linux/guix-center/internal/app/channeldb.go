// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	"strings"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/channeldb"
)

// RefreshIndexes builds the local channel indexes on a goroutine: the
// channels of the opened repository (else the machine's) paired with
// the checkouts under ~/.cache/guix/checkouts. The result arrives as a
// SnapshotReady event.
func (a *App) RefreshIndexes() {
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
		defer cancel()
		if err := a.refreshIndexes(ctx); err != nil {
			a.emit(Event{Kind: SnapshotReady, Err: err})
		}
	}()
}

func (a *App) refreshIndexes(ctx context.Context) error {
	checkouts, err := channeldb.Discover()
	if err != nil {
		return err
	}
	channels := a.wantedChannels()
	matched, _, unmatched := channeldb.MatchCheckouts(checkouts, channels)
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
	var mu sync.Mutex
	var indexes []*channeldb.Index
	var wg sync.WaitGroup
	sem := make(chan struct{}, 2) // 一次建两个，磁盘与内存都缓和一些
	for _, j := range jobs {
		wg.Add(1)
		go func(j todo) {
			defer wg.Done()
			sem <- struct{}{}
			defer func() { <-sem }()
			idx, err := channeldb.BuildFor(ctx, j.co, j.name, cache)
			if err != nil {
				return
			}
			mu.Lock()
			indexes = append(indexes, idx)
			mu.Unlock()
		}(j)
	}
	wg.Wait()
	if len(unmatched) > 0 {
		// 配置里有但没有本地 checkout 的频道：索引自然缺它们，
		// 待应用提示以后会用到这个名单；先记着。
	}
	kernels, firmwares := candidatesOf(indexes)
	a.mu.Lock()
	a.indexes = indexes
	a.kernels, a.firmwares = kernels, firmwares
	a.mu.Unlock()
	a.emit(Event{Kind: SnapshotReady})
	return nil
}

// wantedChannels 是要索引的频道：配置仓库频道文件里的优先，其次是机器的。
func (a *App) wantedChannels() []channeldb.Channel {
	m := a.Model()
	if m != nil && len(m.Channels) > 0 {
		out := make([]channeldb.Channel, 0, len(m.Channels))
		for _, ch := range m.Channels {
			out = append(out, channeldb.Channel{Name: ch.Name, URL: ch.URL})
		}
		return out
	}
	snap := a.Snapshot()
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
