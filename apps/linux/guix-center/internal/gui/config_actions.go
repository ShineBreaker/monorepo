// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import "github.com/shinebreaker/guix-center/internal/sexp"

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

// runOrReport 执行配置动作并把错误放上界面；配置页的错误横幅读
// config.actionErr。静默默认（_ =）在编辑路径上禁止：用户点了按钮
// 就必须看到结果或原因。
func (s *Shell) runOrReport(err error) {
	if err != nil {
		s.config.actionErr = err.Error()
	} else {
		s.config.actionErr = ""
	}
}

func (s *Shell) addFromCatalog(kind string, r CatalogResult) {
	a := s.act()
	if a == nil {
		return
	}
	if kind == "channels" {
		s.runOrReport(a.AddChannel(r.Snippet))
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
		s.runOrReport(a.AddService(collID, r.ChannelModule(), r.Name, r.NeedsConfig))
	} else {
		s.runOrReport(a.AddPackage(collID, r.Name))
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

func (s *Shell) removeItem(coll string, index int) {
	if a := s.act(); a != nil {
		s.runOrReport(a.RemoveItem(coll, index))
	}
}

func (s *Shell) setField(id string, on bool) {
	if a := s.act(); a != nil {
		s.runOrReport(a.SetField(id, ofBool(on)))
	}
}

func (s *Shell) setFieldText(id, value string) {
	if a := s.act(); a != nil {
		s.runOrReport(a.SetField(id, value))
	}
}

// editServiceField 编辑服务展开区的字段：按字段归属走 SetServiceField，
// 值换回 Scheme 原文。
func (s *Shell) editServiceField(f Field, value string) {
	a := s.act()
	if a == nil {
		return
	}
	s.runOrReport(a.SetServiceField(f.ServiceColl, f.ServiceIndex, f.ConfigType, f.Title, writeValueOf(value, f.Kind)))
}

// setForkexecArg 修改 forkexec start 的一个字符串参数。
func (s *Shell) setForkexecArg(fieldID string, index int, value string) {
	if a := s.act(); a != nil {
		s.runOrReport(a.SetForkexecArg(fieldID, index, value))
	}
}

// addForkexecArg 在 forkexec argv 末尾添加一个字符串参数。
func (s *Shell) addForkexecArg(fieldID, value string) {
	if a := s.act(); a != nil {
		s.runOrReport(a.AddForkexecArg(fieldID, value))
	}
}

// removeForkexecArg 移除 forkexec argv 的一个参数；引用参数也能移除
// （字节区间删除，与可编辑性无关）。
func (s *Shell) removeForkexecArg(fieldID string, index int) {
	if a := s.act(); a != nil {
		s.runOrReport(a.RemoveForkexecArg(fieldID, index))
	}
}

// addFileSystem 向 file-systems 集合插入骨架记录。
func (s *Shell) addFileSystem(collID string) {
	if a := s.act(); a != nil {
		s.runOrReport(a.AddFileSystem(collID))
	}
}

// setAlistValue 修改键值表一对的值（键不动）。
func (s *Shell) setAlistValue(collID string, i int, value string) {
	if a := s.act(); a != nil {
		s.runOrReport(a.SetPair(collID, i, "", value))
	}
}

// listInsert/listRemove 编辑 append 字段的锚定列表；item 加引号成字符串。
func (s *Shell) listInsert(fieldID string, anchor int, item string) {
	if a := s.act(); a != nil {
		s.runOrReport(a.ListInsert(fieldID, anchor, "\""+item+"\""))
	}
}

func (s *Shell) listRemove(fieldID string, anchor, item int) {
	if a := s.act(); a != nil {
		s.runOrReport(a.ListRemove(fieldID, anchor, item))
	}
}

// listSet 改写锚定列表的一项。字符串条目（quoted）加引号并转义写回；
// 符号与计算形式按输入原文写回，由模型校验是恰好一个平衡形式。
func (s *Shell) listSet(fieldID string, anchor, item int, text string, quoted bool) {
	if a := s.act(); a != nil {
		if quoted {
			text = sexp.QuoteString(text)
		}
		s.runOrReport(a.ListSet(fieldID, anchor, item, text))
	}
}

// listMove 把锚定列表的一项上移或下移一位。
func (s *Shell) listMove(fieldID string, anchor, item, to int) {
	if a := s.act(); a != nil {
		s.runOrReport(a.ListMove(fieldID, anchor, item, to))
	}
}

func (s *Shell) runPluginAction(id, action string, args map[string]any) {
	if a := s.act(); a != nil {
		s.runOrReport(a.RunPluginAction(id, action, args))
	}
}
