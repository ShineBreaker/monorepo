// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

// 配置页的动作：都转发给 Actions；没有 Actions（假数据源）时什么都不做。

func (s *Shell) addFromCatalog(kind string, r CatalogResult) {
	a := s.act()
	if a == nil {
		return
	}
	switch kind {
	case "services":
		_ = a.AddService(s.config.serviceFocus, r.ChannelModule(), r.Name, r.NeedsConfig)
	case "channels":
		_ = a.AddChannel(r.Snippet)
	default:
		_ = a.AddPackage(s.config.softwareFocus, r.Name)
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
