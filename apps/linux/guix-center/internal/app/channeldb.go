// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/errs"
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
	a.mu.Lock()
	a.indexes = indexes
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

var errNoIndex = errs.ErrNotImplemented // 占位：索引未建时搜索为空而不是错误
