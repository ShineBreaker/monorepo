// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"sort"
	"strings"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
	"github.com/shinebreaker/guix-center/locales"
)

// 配置页的动作：都转发给 Actions；没有 Actions（假数据源）时什么都不做。

// runOrReport 执行配置动作并把错误放上界面；配置页的错误横幅读
// config.actionErr。静默默认（_ =）在编辑路径上禁止：用户点了按钮
// 就必须看到结果或原因。
func (s *Shell) runOrReport(err error) {
	if err != nil {
		s.config.actionErr.Set(err.Error())
	} else {
		s.config.actionErr.Set("")
	}
}

func (s *Shell) addFromCatalog(kind string, r CatalogResult) {
	a := s.act()
	if a == nil {
		return
	}
	// 有焦点集合时直接落入；否则问落点。
	focus := s.config.softwareFocus
	if kind == "services" {
		focus = s.config.serviceFocus
	}
	k := config.Kind(kind)
	if focus != "" {
		s.recordUndoableOptimistic("已添加 "+r.Name, func(opID uint64) {
			s.optimistic.markAddedOp(opID, kind, r.Name)
		}, func() {
			s.optimistic.unmarkAdded(kind, r.Name)
		}, func() error {
			return a.AddCatalogItem(k, config.LandingOption{CollectionID: focus}, r)
		})
		return
	}
	landing, err := a.Landing(k, r.Module)
	if err != nil {
		s.runOrReport(err)
		return
	}
	options, pick := landing.Options, landing.Suggested
	if landing.New != nil {
		if pick < 0 {
			pick = len(options)
		}
		options = append(options, *landing.New)
	}
	if len(options) == 0 {
		s.runOrReport(errors.New(locales.NoLanding()))
		return
	}
	if pick < 0 && len(options) == 1 {
		pick = 0
	}
	if s.src.Settings().LandingWithoutAsk && pick >= 0 {
		chosen := options[pick]
		s.recordUndoableOptimistic("已添加 "+r.Name, func(opID uint64) {
			s.optimistic.markAddedOp(opID, kind, r.Name)
		}, func() {
			s.optimistic.unmarkAdded(kind, r.Name)
		}, func() error {
			return a.AddCatalogItem(k, chosen, r)
		})
		return
	}
	open, pickSig := s.landingSignals()
	s.landing = landingState{open: open, kind: k, result: r, options: options, pick: pickSig, suggested: pick, hasSuggested: true}
	pickSig.Set(pick)
	open.Set(true)
}

// pendingRemoval 是一条待确认的删除：键定位，label 说人话。
type pendingRemoval struct {
	coll  string
	index int
	label string
}

// removeItem 打开删除确认框：「已在配置中」与集合行的删除共用它，
// 确认后才真的写配置。条目的显示名从集合里查，查不到就退化成坐标。
func (s *Shell) removeItem(coll string, index int) {
	s.removeItems([]pendingRemoval{{coll: coll, index: index, label: s.itemLabel(coll, index)}})
}

// itemLabel 是删除确认框里条目的人话名字。
func (s *Shell) itemLabel(coll string, index int) string {
	for _, c := range s.src.Collections() {
		if c.ID != coll {
			continue
		}
		for _, g := range c.Groups {
			for _, it := range g.Items {
				if it.Index == index {
					return it.Text
				}
			}
		}
	}
	return coll + " #" + fmtInt(index)
}

// removeItems 是 removeItem 的复数形：
// 当仓库具备 Git 快照链保护（canSnapshotUndo）时，遵循「撤销优于确认」与「乐观更新」，
// 立刻隐藏条目并写入配置，弹出带「撤销 (Ctrl+Z)」按钮的 Toast；
// 若仓库尚未启用 Git 快照链（或离线测试源），安全回退至删除确认框。
func (s *Shell) removeItems(items []pendingRemoval) {
	if len(items) == 0 {
		return
	}
	if s.canSnapshotUndo() {
		s.executeRemovals(items)
		return
	}
	s.config.removeItems = items
	s.config.removeOpen.Set(true)
}

// confirmRemove 执行确认过的删除：索引逆序，位置语义不随先删的漂移。
func (s *Shell) confirmRemove() {
	s.config.removeOpen.Set(false)
	items := s.config.removeItems
	s.config.removeItems = nil
	if len(items) == 0 {
		return
	}
	s.executeRemovals(items)
}

// executeRemovals 按集合逆序执行移除：先做乐观标记，出错立刻回滚，成功弹出可撤销 Toast。
func (s *Shell) executeRemovals(items []pendingRemoval) {
	a := s.act()
	if a == nil {
		return
	}
	keys := make([]string, 0, len(items))
	labels := make([]string, 0, len(items))
	byColl := map[string][]int{}
	for _, it := range items {
		keys = append(keys, it.coll+"#"+itoa(it.index))
		labels = append(labels, it.label)
		byColl[it.coll] = append(byColl[it.coll], it.index)
	}
	summary := "已移除 " + strings.Join(labels, "、")
	if len(labels) > 2 {
		summary = "已移除 " + labels[0] + " 等 " + itoa(len(labels)) + " 项"
	}
	type batchRemover interface {
		RemoveItems([]app.ItemTarget) error
	}
	s.recordUndoableOptimistic(summary, func(opID uint64) {
		s.optimistic.markRemovedOp(opID, keys...)
	}, func() {
		s.optimistic.unmarkRemoved(keys...)
	}, func() error {
		if br, ok := s.src.(batchRemover); ok && len(items) > 1 {
			targets := make([]app.ItemTarget, len(items))
			for i, it := range items {
				targets[i] = app.ItemTarget{CollectionID: it.coll, Index: it.index}
			}
			return br.RemoveItems(targets)
		}
		for coll, indexes := range byColl {
			sort.Sort(sort.Reverse(sort.IntSlice(indexes)))
			for _, i := range indexes {
				if err := a.RemoveItem(coll, i); err != nil {
					return err
				}
			}
		}
		return nil
	})
}

// removeConfigured 删除目录搜索结果里已在配置中的条目：按名找第一个
// 命中的集合条目，走同一条确认路径。
func (s *Shell) removeConfigured(kind string, r CatalogResult) {
	// 服务条目在集合里的显示名丢了 -service-type 后缀，两种形态都认。
	plain := strings.TrimSuffix(r.Name, "-service-type")
	for _, c := range s.src.Collections() {
		if c.Kind != kind {
			continue
		}
		for _, g := range c.Groups {
			for _, it := range g.Items {
				if it.Text == r.Name || it.Text == plain {
					s.removeItems([]pendingRemoval{{coll: c.ID, index: it.Index, label: it.Text}})
					return
				}
			}
		}
	}
	s.runOrReport(errors.New(locales.NotInConfig(r.Name)))
}

// searchOnline 点「联网搜索」才查在线目录：命中合并到本地结果后面，
// 同名的本地命中在前。查询词变了结果作废，不拿旧词的结果充数。
// onlineMaps 懒初始化联网搜索的三张状态表：Shell 的正常构造路径
// 不预填它们，第一次搜索或渲染时才建。
func (st *configState) onlineMaps() {
	if st.onlineSubmitted == nil {
		st.onlineSubmitted = map[string]string{}
	}
	if st.onlineResults == nil {
		st.onlineResults = map[string][]CatalogResult{}
	}
	if st.onlineErr == nil {
		st.onlineErr = map[string]error{}
	}
}

func (s *Shell) searchOnline(kind string) {
	var query string
	if kind == "services" {
		query = strings.TrimSpace(s.config.serviceQuery.Peek())
	} else {
		query = strings.TrimSpace(s.config.softwareQuery.Peek())
	}
	if query == "" || s.onlineBusyFor(kind).Peek() {
		return
	}
	s.config.onlineMaps()
	if s.config.onlineSeq == nil {
		s.config.onlineSeq = map[string]uint64{}
	}
	s.config.onlineSeq[kind]++
	seq := s.config.onlineSeq[kind]
	s.config.onlineSubmitted[kind] = query
	s.config.onlineResults[kind] = nil
	s.config.onlineErr[kind] = nil
	s.onlineBusyFor(kind).Set(true)
	s.config.touch()
	src := s.src
	s.updateAfter(func() func() {
		results, err := src.SearchOnline(kind, query)
		return func() {
			if s.config.onlineSeq[kind] != seq {
				return
			}
			s.config.onlineResults[kind] = results
			s.config.onlineErr[kind] = err
			s.onlineBusyFor(kind).Set(false)
			s.config.touch()
		}
	})
}

// onlineBusyFor 取或建某类的联网搜索忙碌信号。
func (s *Shell) onlineBusyFor(kind string) *ui.Signal[bool] {
	if s.config.onlineBusy == nil {
		s.config.onlineBusy = map[string]*ui.Signal[bool]{}
	}
	if sig, ok := s.config.onlineBusy[kind]; ok {
		return sig
	}
	sig := ui.NewSignal(false)
	s.config.onlineBusy[kind] = sig
	return sig
}

// catalogMerged 合并本地索引与联网命中：本地在前，同名的联网命中
// 去掉，不重复的标 Online 排后。查询词与提交的对不上时联网命中不并入。
func (s *Shell) catalogMerged(kind string) []CatalogResult {
	all, _ := s.catalogMergedWithCount(kind)
	return all
}

func (s *Shell) catalogMergedWithCount(kind string) ([]CatalogResult, int) {
	var query string
	if kind == "services" {
		query = strings.TrimSpace(s.config.serviceQuery.Get())
	} else {
		query = strings.TrimSpace(s.config.softwareQuery.Get())
	}
	s.config.onlineMaps()
	local := s.src.Search(kind, query)
	localCount := len(local)
	if s.config.onlineSubmitted[kind] != query || s.onlineBusyFor(kind).Peek() {
		return local, localCount
	}
	online := s.config.onlineResults[kind]
	if len(online) == 0 {
		return local, localCount
	}
	seen := map[string]bool{}
	for _, r := range local {
		seen[r.Name] = true
	}
	inConfig := s.src.InConfig(kind)
	for _, r := range online {
		if seen[r.Name] {
			continue
		}
		seen[r.Name] = true
		r.Added = inConfig[r.Name]
		local = append(local, r)
	}
	return local, localCount
}

// addCatalogEntry 是目录「添加」按钮的入口：在线命中且频道未订阅时
// 先走订阅确认，其余走原来的落点流程。
func (s *Shell) addCatalogEntry(kind string, r CatalogResult) {
	if r.Online && !s.src.HasChannel(r.Channel) {
		s.config.subscribeResult = r
		s.config.subscribeOpen.Set(true)
		return
	}
	s.addFromCatalog(kind, r)
}

// confirmSubscribe 同意订阅：先查目录里频道的订阅片段写入 channels.scm，
// 成功再把包按正常流程加进配置。网络操作异步，查不到片段就报在配置页。
func (s *Shell) confirmSubscribe() {
	r := s.config.subscribeResult
	repoRoot := s.src.Overview().RepoPath
	s.config.subscribeOpen.Set(false)
	s.config.subscribeBusy.Set(true)
	s.toastInfo("正在获取频道订阅信息…", r.Channel)
	src := s.src
	s.updateAfter(func() func() {
		snippet, err := src.ChannelSnippet(r.Channel)
		return func() {
			s.config.subscribeBusy.Set(false)
			if s.src.Overview().RepoPath != repoRoot {
				return
			}
			if err != nil {
				s.runOrReport(err)
				return
			}
			s.runAsync(func() error {
				if a := s.act(); a != nil {
					return a.AddChannel(snippet)
				}
				return nil
			}, func(addErr error) {
				if addErr != nil {
					s.runOrReport(addErr)
					return
				}
				kind := "packages"
				if strings.HasSuffix(r.Name, "-service-type") {
					kind = "services"
				}
				s.addFromCatalog(kind, r)
			})
		}
	})
}

func (s *Shell) setField(id string, on bool) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已更新开关设置", nil, func() error {
			return a.SetField(id, ofBool(on))
		})
	}
}

func (s *Shell) setFieldText(id, value string) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已更新配置字段", nil, func() error {
			return a.SetField(id, value)
		})
	}
}

func (s *Shell) editServiceField(f Field, value string) {
	a := s.act()
	if a == nil {
		return
	}
	label := "已更新服务字段"
	if f.FieldName != "" {
		label = "已更新 " + f.FieldName
	}
	s.recordUndoableAsync(label, nil, func() error {
		return a.SetServiceField(f.ServiceColl, f.ServiceIndex, f.ConfigType, f.FieldName, writeValueOf(value, f.Kind))
	})
}

func (s *Shell) setForkexecArg(fieldID string, index int, value string) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已更新启动参数", nil, func() error {
			return a.SetForkexecArg(fieldID, index, value)
		})
	}
}

func (s *Shell) addForkexecArg(fieldID, value string) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已添加启动参数", nil, func() error {
			return a.AddForkexecArg(fieldID, value)
		})
	}
}

func (s *Shell) removeForkexecArg(fieldID string, index int) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已移除启动参数", nil, func() error {
			return a.RemoveForkexecArg(fieldID, index)
		})
	}
}

func (s *Shell) addFileSystem(collID string) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已添加文件系统记录", nil, func() error {
			return a.AddFileSystem(collID)
		})
	}
}

func (s *Shell) setAlistValue(collID string, i int, value string) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已更新键值项", nil, func() error {
			return a.SetPair(collID, i, "", value)
		})
	}
}

func (s *Shell) listInsert(fieldID string, anchor int, item string) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已添加列表项", nil, func() error {
			return a.ListInsert(fieldID, anchor, "\""+item+"\"")
		})
	}
}

func (s *Shell) listRemove(fieldID string, anchor, item int) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已移除列表项", nil, func() error {
			return a.ListRemove(fieldID, anchor, item)
		})
	}
}

func (s *Shell) listSet(fieldID string, anchor, item int, text string, quoted bool) {
	if a := s.act(); a != nil {
		if quoted {
			text = sexp.QuoteString(text)
		}
		s.recordUndoableAsync("已更新列表项", nil, func() error {
			return a.ListSet(fieldID, anchor, item, text)
		})
	}
}

func (s *Shell) listMove(fieldID string, anchor, item, to int) {
	if a := s.act(); a != nil {
		s.recordUndoableAsync("已调整列表顺序", nil, func() error {
			return a.ListMove(fieldID, anchor, item, to)
		})
	}
}

func (s *Shell) runPluginAction(id, action string, args map[string]any) {
	if a := s.act(); a != nil {
		s.runOrReport(a.RunPluginAction(id, action, args))
	}
}
