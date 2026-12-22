// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"os"
	"slices"
	"sync"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/icons"
)

// packageIcon 是一次图标解析的结果：image 为 nil 表示确认没有图标。
type packageIcon struct {
	image  ui.ImageSource
	origin string
}

// packageIcons 是包图标的取数缓存与去重加载器。图标元素的绑定在主线程
// 调 entry：命中即取，未命中登记一次后台加载；加载完成经 ready 回调
// 编组回主线程递增 iconRev，绑定按信号重评估，只有图标元素自己重绘，
// 页面不重建（SRC-03：加载结果经事件发布，发布点在这里缩到信号粒度）。
//
// 缓存代跟着频道索引的身份走：索引一换代递增，旧代结果作废；在途的
// 加载落地时发现换代就丢弃，不再触发重绘。
type packageIcons struct {
	mu            sync.Mutex
	local         *icons.Lookup
	slots         chan struct{}
	gen           int
	indexes       []*channeldb.Index
	dir           string
	entries       map[iconKey]*packageIcon
	inflight      map[iconKey]bool
	rev           *ui.Signal[int]
	post          func(func())
	repaintQueued bool
	wg            sync.WaitGroup // 测试的落地等待点：不进生产路径
}

type iconKey struct {
	gen  int
	name string
}

// newPackageIcons 构造缓存。rev 是图标代际信号，加载完成经窗口主线程
// 递增；它可以为 nil（测试与离屏渲染），此时加载结果只进缓存。
func newPackageIcons(rev *ui.Signal[int]) *packageIcons {
	return &packageIcons{
		local:    icons.New(),
		slots:    make(chan struct{}, 4),
		entries:  map[iconKey]*packageIcon{},
		inflight: map[iconKey]bool{},
		rev:      rev,
	}
}

// genOf 报告索引身份对应的缓存代：同一身份同一值，身份变了递增换值。
// 主线程经绑定调用；发布路径在 worker 上读 gen，统一走同一把锁。
func (c *packageIcons) genOf(indexes []*channeldb.Index, dir string) int {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.indexes == nil || !slices.Equal(c.indexes, indexes) || c.dir != dir {
		c.gen++
		c.indexes, c.dir = indexes, dir
		c.entries = map[iconKey]*packageIcon{}
	}
	return c.gen
}

// entry 是主线程的取数点：命中返回缓存，未命中登记后台加载并返回 nil。
func (c *packageIcons) entry(name string, indexes []*channeldb.Index, dir string) *packageIcon {
	gen := c.genOf(indexes, dir)
	key := iconKey{gen: gen, name: name}
	c.mu.Lock()
	if e, ok := c.entries[key]; ok {
		c.mu.Unlock()
		return e
	}
	if c.inflight[key] {
		c.mu.Unlock()
		return nil
	}
	c.inflight[key] = true
	c.wg.Add(1)
	c.mu.Unlock()
	go c.load(key, name, indexes, dir, gen)
	return nil
}

func (c *packageIcons) load(key iconKey, name string, indexes []*channeldb.Index, dir string, gen int) {
	defer c.wg.Done()
	c.slots <- struct{}{}
	defer func() { <-c.slots }()
	hit := c.local.Lookup(name)
	if hit.Path == "" {
		if pkg, ok := channeldb.LookupPackage(indexes, name); ok {
			hit = icons.FetchFavicon(pkg.HomePage, dir)
		}
	}
	res := &packageIcon{}
	if hit.Path != "" {
		if data, err := os.ReadFile(hit.Path); err == nil {
			image, _ := ui.DecodeImage(data)
			res.image, res.origin = image, hit.Origin
		}
	}
	c.mu.Lock()
	current := c.gen == gen
	delete(c.inflight, key)
	if current {
		c.entries[key] = res
	}
	c.mu.Unlock()
	if !current || c.rev == nil {
		return
	}
	c.scheduleRepaint()
}

func (c *packageIcons) setPost(fn func(func())) {
	c.mu.Lock()
	c.post = fn
	c.mu.Unlock()
}

// scheduleRepaint batches bursts of finished icon loads into one UI-thread
// revision bump every 50ms, eliminating per-icon repaint storms.
func (c *packageIcons) scheduleRepaint() {
	c.mu.Lock()
	if c.repaintQueued {
		c.mu.Unlock()
		return
	}
	c.repaintQueued = true
	post := c.post
	c.mu.Unlock()
	time.AfterFunc(50*time.Millisecond, func() {
		c.mu.Lock()
		c.repaintQueued = false
		c.mu.Unlock()
		if post != nil {
			post(func() { c.rev.Update(func(n int) int { return n + 1 }) })
			return
		}
		if win := mygo.FocusedWindow(); win != nil {
			win.Update(func() { c.rev.Update(func(n int) int { return n + 1 }) })
		}
	})
}

// iconImage 是卡片的图标绑定：按 iconRev 跟踪，取到了返回解码图，没取到
// 返回 nil（调用方画占位字形）。绑定里登记加载是无副作用窗口期操作：
// 同一键只登记一次。
func (s AppSource) iconImage(name string) ui.ImageSource {
	if s.iconCache == nil || s.iconCache.rev == nil {
		return nil
	}
	_ = s.iconCache.rev.Get()
	dir, _ := channeldb.DefaultCacheDir()
	if e := s.iconCache.entry(name, s.App.Indexes(), dir); e != nil {
		return e.image
	}
	return nil
}

// iconOrigin 调试用：图标来源说明，没有图标时为空。
func (s AppSource) iconOrigin(name string) string {
	if s.iconCache == nil || s.iconCache.rev == nil {
		return ""
	}
	_ = s.iconCache.rev.Get()
	dir, _ := channeldb.DefaultCacheDir()
	if e := s.iconCache.entry(name, s.App.Indexes(), dir); e != nil {
		return e.origin
	}
	return ""
}
