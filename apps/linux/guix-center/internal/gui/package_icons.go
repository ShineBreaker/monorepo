// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"os"
	"slices"
	"sync"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/icons"
)

type packageIcon struct {
	image  ui.ImageSource
	origin string
}

type packageIcons struct {
	mu      sync.Mutex
	indexes []*channeldb.Index
	dir     string
	entries map[string]*packageIcon

	local *icons.Lookup
	slots chan struct{}
	ready func()
}

func newPackageIcons(ready func()) *packageIcons {
	return &packageIcons{local: icons.New(), slots: make(chan struct{}, 4), ready: ready}
}

// Each published index set is immutable. A change drops positive and negative
// results together. A worker can publish only to the entry that started it.
func (c *packageIcons) get(name string, indexes []*channeldb.Index, dir string) (ui.ImageSource, string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.entries == nil || !slices.Equal(c.indexes, indexes) || c.dir != dir {
		c.indexes, c.dir = indexes, dir
		c.entries = make(map[string]*packageIcon)
	}
	if entry := c.entries[name]; entry != nil {
		return entry.image, entry.origin
	}
	entry := &packageIcon{}
	c.entries[name] = entry
	go c.load(name, indexes, dir, entry)
	return nil, ""
}

func (c *packageIcons) load(name string, indexes []*channeldb.Index, dir string, entry *packageIcon) {
	c.slots <- struct{}{}
	defer func() { <-c.slots }()
	c.mu.Lock()
	current := c.entries[name] == entry
	c.mu.Unlock()
	if !current {
		return
	}
	hit := c.local.Lookup(name)
	if hit.Path == "" {
		if pkg, ok := channeldb.LookupPackage(indexes, name); ok {
			hit = icons.FetchFavicon(pkg.HomePage, dir)
		}
	}
	if hit.Path == "" {
		return
	}
	var image ui.ImageSource
	if data, err := os.ReadFile(hit.Path); err == nil {
		image, _ = ui.DecodeImage(data)
	}
	c.mu.Lock()
	current = c.entries[name] == entry
	if current {
		entry.image, entry.origin = image, hit.Origin
	}
	c.mu.Unlock()
	if current {
		c.ready()
	}
}
