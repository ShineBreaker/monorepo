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

// setToggle 收到的是条目在集合里的全局索引编码；真正的 toggle id
// 由 collectionCard 传进来（见调用处）。
func (s *Shell) setToggle(toggleID string, on bool) {
	if a := s.act(); a != nil {
		_ = a.SetToggle(toggleID, on)
	}
}

func (s *Shell) removeItem(coll string, index int) {
	if a := s.act(); a != nil {
		_ = a.RemoveItem(coll, index)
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

// editServiceField 编辑服务展开区的字段：按字段归属走 SetServiceField，
// 值换回 Scheme 原文。
func (s *Shell) editServiceField(f Field, value string) {
	a := s.act()
	if a == nil {
		return
	}
	_ = a.SetServiceField(f.ServiceColl, f.ServiceIndex, f.ConfigType, f.Title, writeValueOf(value, f.Kind))
}

// setForkexecArg 修改 forkexec start 的一个字符串参数。
func (s *Shell) setForkexecArg(fieldID string, index int, value string) {
	if a := s.act(); a != nil {
		_ = a.SetForkexecArg(fieldID, index, value)
	}
}

// setAlistValue 修改键值表一对的值（键不动）。
func (s *Shell) setAlistValue(collID string, i int, value string) {
	if a := s.act(); a != nil {
		_ = a.SetPair(collID, i, "", value)
	}
}

// listInsert/listRemove 编辑 append 字段的锚定列表；item 加引号成字符串。
func (s *Shell) listInsert(fieldID string, anchor int, item string) {
	if a := s.act(); a != nil {
		_ = a.ListInsert(fieldID, anchor, "\""+item+"\"")
	}
}

func (s *Shell) listRemove(fieldID string, anchor, item int) {
	if a := s.act(); a != nil {
		_ = a.ListRemove(fieldID, anchor, item)
	}
}

func (s *Shell) stowPackage(name string) {
	if a := s.act(); a != nil {
		_ = a.StowPackage(name)
	}
}

func (s *Shell) unstowPackage(name string) {
	if a := s.act(); a != nil {
		_ = a.UnstowPackage(name)
	}
}
