// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

// 配置页的动作：都转发给 Actions；没有 Actions（假数据源）时什么都不做。

// LandingQuerier 是数据源可选的接口：为一次添加建议落点。
type LandingQuerier interface {
	SuggestLanding(kind, module string) (options []LandingOption, suggested int, err error)
}

// LandingOption 是落点对话框里的一行。
type LandingOption struct {
	CollectionID string
	Title        string
	Layer        string
	Channel      string
	Category     string
}

func (s *Shell) addFromCatalog(kind string, r CatalogResult) {
	a := s.act()
	if a == nil {
		return
	}
	if kind == "channels" {
		_ = a.AddChannel(r.Snippet)
		return
	}
	// 有焦点集合时直接落入；否则问落点。
	focus := s.config.softwareFocus
	if kind == "services" {
		focus = s.config.serviceFocus
	}
	if focus != "" {
		s.addToCollection(kind, focus, r)
		return
	}
	if lq, ok := s.src.(LandingQuerier); ok {
		module := r.ChannelModule()
		if kind == "packages" {
			module = r.Module
		}
		options, suggested, err := lq.SuggestLanding(kind, module)
		if err == nil && len(options) > 0 {
			s.landing = landingState{open: true, kind: kind, result: r, options: options, pick: -1}
			if suggested >= 0 && suggested < len(options) {
				s.landing.pick = suggested
			}
			if len(options) == 1 {
				s.addToCollection(kind, options[0].CollectionID, r)
				s.landing.open = false
			}
			return
		}
	}
	// 没有建议可选时落入第一个同类集合。
	for _, c := range s.src.Collections() {
		if c.Kind == kind || (kind == "services" && c.Kind == "services") {
			s.addToCollection(kind, c.ID, r)
			return
		}
	}
}

func (s *Shell) addToCollection(kind, collID string, r CatalogResult) {
	a := s.act()
	if a == nil {
		return
	}
	if kind == "services" {
		_ = a.AddService(collID, r.ChannelModule(), r.Name, r.NeedsConfig)
	} else {
		_ = a.AddPackage(collID, r.Name)
	}
}

// ChannelModule is the catalog's module path of a result; the catalog
// page fills it from the result's module.
func (r CatalogResult) ChannelModule() string {
	if r.Module != "" {
		return r.Module
	}
	return r.Channel
}

func (s *Shell) setToggle(coll, item string, on bool) {
	if a := s.act(); a != nil {
		_ = a.SetToggle(coll+"/"+item, on)
	}
}

func (s *Shell) removeItem(coll, item string) {
	if a := s.act(); a != nil {
		for _, c := range s.src.Collections() {
			if c.ID != coll {
				continue
			}
			for _, g := range c.Groups {
				for i, it := range g.Items {
					if it.Text == item {
						_ = a.RemoveItem(coll, i)
						return
					}
				}
			}
		}
	}
}

func (s *Shell) setField(id string, on bool) {
	if a := s.act(); a != nil {
		_ = a.SetField(id, ofBool(on))
	}
}

func (s *Shell) setFieldText(id, value string) {
	if a := s.act(); a != nil {
		_ = a.SetField(id, value)
	}
}
