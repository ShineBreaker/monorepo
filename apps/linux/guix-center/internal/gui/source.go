// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/gui/tzdata"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/icons"
	"github.com/shinebreaker/guix-center/internal/sexp"
	"github.com/shinebreaker/guix-center/locales"
)

// AppSource adapts internal/app to the pages' Source, and carries the
// actions the pages trigger. It reads the app's state on each frame and
// never blocks: anything slow is started by an action and arrives as an
// event.
type AppSource struct {
	App *app.App

	iconLookup *icons.Lookup
	iconCache  *iconCache
}

// iconCache 是图标解析结果的共享缓存：本地解析在主线程，网络图标
// 在后台 goroutine 写入，全部经一把锁。图标解码是计算不是平台调用，
// 在后台做不违反 MyGo 的线程纪律。
type iconCache struct {
	mu       sync.Mutex
	images   map[string]ui.ImageSource
	origins  map[string]string
	fetching map[string]bool
}

func newIconCache() *iconCache {
	return &iconCache{images: map[string]ui.ImageSource{}, origins: map[string]string{}, fetching: map[string]bool{}}
}

// NewAppSource makes the adapter and opens the remembered repository.
func NewAppSource(a *app.App) *AppSource {
	// 仓库由 main.go 后台 Open；这里不重复触发。
	return &AppSource{App: a, iconLookup: icons.New(), iconCache: newIconCache()}
}

func (s AppSource) Overview() Overview {
	var ov Overview
	ov.RepoPath = s.App.Settings().RepoPath
	snap := s.App.Snapshot()
	if snap != nil {
		if len(snap.System) > 0 {
			g := snap.System[0]
			ov.SystemNumber, ov.SystemTime, ov.SystemLabel = g.Number, g.Time, g.Label
			ov.ChannelLocked = short(guixCommit(g.Channels))
		}
		if len(snap.Home) > 0 {
			ov.HomeNumber, ov.HomeTime = snap.Home[0].Number, snap.Home[0].Time
		}
		ov.ChannelCurrent = short(guixCommit(snap.Channels))
		ov.FreeBytes = snap.FreeBytes
		if c, l := commitOf(snap.Channels, "guix"), ""; len(snap.System) > 0 {
			l = commitOf(snap.System[0].Channels, "guix")
			if c != "" && l != "" && c != l {
				ov.ChannelBehind = 1 // the exact count needs the git log; "behind" is enough for the badge
			}
		}
	}
	for _, e := range s.App.GitStatusEntries() {
		if strings.HasPrefix(e.Path, "tmp/") {
			continue
		}
		ov.Uncommitted++
	}
	p := s.App.Pending()
	if !p.SystemSame && p.SystemDiff != "" {
		ov.PendingCount++
	}
	if !p.HomeSame && p.HomeDiff != "" {
		ov.PendingCount++
	}
	if ov.Uncommitted > 0 || s.App.GitBranch() != "" {
		ov.RepoBranch = s.App.GitBranch()
	}
	for _, j := range s.App.Jobs() {
		ov.Jobs = append(ov.Jobs, RecentJob{Title: j.Title, State: j.State, When: time.Now(), Detail: strings.Join(lastN(j.Lines, 1), "")})
	}
	return ov
}

func guixCommit(channels []guixstate.ChannelCommit) string {
	for _, ch := range channels {
		if ch.Name == "guix" {
			return short(ch.Commit)
		}
	}
	return ""
}

func commitOf(channels []guixstate.ChannelCommit, name string) string {
	for _, ch := range channels {
		if ch.Name == name {
			return ch.Commit
		}
	}
	return ""
}

func short(commit string) string {
	if len(commit) > 7 {
		return commit[:7]
	}
	return commit
}

func lastN(lines []string, n int) []string {
	if len(lines) <= n {
		return lines
	}
	return lines[len(lines)-n:]
}

// Snapshots 投影编辑历史链。
func (s AppSource) Snapshots() ([]SnapshotEntry, error) {
	entries, err := s.App.Snapshots()
	if err != nil {
		return nil, err
	}
	out := make([]SnapshotEntry, 0, len(entries))
	for _, e := range entries {
		out = append(out, SnapshotEntry{Hash: e.Hash, Subject: e.Subject, When: e.When})
	}
	return out, nil
}

// RestoreTo 恢复到编辑历史链的一个点。
func (s AppSource) RestoreTo(hash string) error { return s.App.RestoreTo(hash) }

func (s AppSource) History(layer string) []HistoryRow {
	snap := s.App.Snapshot()
	if snap == nil {
		return nil
	}
	gens := snap.System
	if layer == "home" {
		gens = snap.Home
	}
	rows := make([]HistoryRow, 0, len(gens))
	for _, g := range gens {
		parts := make([]string, 0, len(g.Channels))
		for _, ch := range g.Channels {
			parts = append(parts, ch.Name+" "+short(ch.Commit))
		}
		rows = append(rows, HistoryRow{Number: g.Number, Time: g.Time, Label: g.Label, Channels: strings.Join(parts, " · "), Config: g.ConfigFile, Current: g.Current})
	}
	return rows
}

func (s AppSource) Channels() []ChannelRow {
	snap := s.App.Snapshot()
	if snap == nil {
		return nil
	}
	rows := make([]ChannelRow, 0, len(snap.Channels))
	for _, ch := range snap.Channels {
		rows = append(rows, ChannelRow{Name: ch.Name, URL: ch.URL, Branch: ch.Branch, Commit: short(ch.Commit), Behind: -1})
	}
	return rows
}

func (s AppSource) Changes() []ChangeEntry {
	entries := s.App.GitStatusEntries()
	out := make([]ChangeEntry, 0, len(entries))
	for _, e := range entries {
		// tmp/ 是打包产物的家，不是用户的改动。
		if strings.HasPrefix(e.Path, "tmp/") {
			continue
		}
		out = append(out, ChangeEntry{Path: e.Path, Staged: e.Staged, Unstaged: e.Unstaged, Untracked: e.Untracked})
	}
	return out
}

func (s AppSource) Collections() []Collection {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	installed := installedNames(s.App.Snapshot())
	out := make([]Collection, 0, len(m.Collections))
	for _, col := range m.Collections {
		if col.Kind != config.Packages && col.Kind != config.Services && col.Kind != config.FileSystems && col.Kind != config.ModifyServices {
			continue
		}
		if !collectionVisible(col) {
			continue // 纯装配层只是布线；被装配层包含的条目改由自身集合展示
		}
		out = append(out, s.collectionVM(col, installed))
	}
	return out
}

// collectionVisible reports whether a config page lists a collection. A
// pure assembly is listed only when hiding it would lose entries: for a
// services assembly that means the residual view has at least one entry
// without a collection define; for the other kinds it means
// AssemblyCovered is false. An inline copy is shown when the environment
// that includes it is an assembly (the copy is the entry's own page) and
// hidden when the aggregate itself stays visible. A nested assembly never
// renders itself: the environment residual or the parent view covers it.
func collectionVisible(col config.Collection) bool {
	if col.IsAssembly && col.Inline {
		return false
	}
	if col.Inline && !col.InlineAssembly {
		return false
	}
	if col.Kind == config.Services && col.IsAssembly {
		if _, ok := serviceCoverage(col); !ok {
			return true // no per-entry data: the aggregate is the only view
		}
		return residualServiceCount(col) > 0
	}
	if col.IsAssembly && col.AssemblyCovered {
		return false
	}
	return true
}

// serviceCoverage returns the per-entry coverage of a services assembly,
// false when the collection is not a services assembly or the scan did not
// produce a value per service.
func serviceCoverage(col config.Collection) ([]bool, bool) {
	if col.Kind != config.Services || !col.IsAssembly || col.ServiceCovered == nil || len(col.ServiceCovered) != len(col.Services) {
		return nil, false
	}
	return col.ServiceCovered, true
}

// residualServiceCount counts the entries the residual view keeps: the
// service entries that have no collection define of their own.
func residualServiceCount(col config.Collection) int {
	covered, ok := serviceCoverage(col)
	if !ok {
		return len(col.Services)
	}
	n := 0
	for _, ok := range covered {
		if !ok {
			n++
		}
	}
	return n
}

// collectionVM 把一个模型集合转成视图模型，packages/services/alist 各按
// 形态填充分组。
func (s AppSource) collectionVM(col config.Collection, installed map[string]string) Collection {
	m := s.App.Model()
	title := orDefault(col.Title, col.Define)
	if title == "" {
		// 环境级视图没有 define 名，用层加种类兜底。
		title = locales.LayerName(string(col.Layer)) + locales.KindName(string(col.Kind))
	}
	vm := Collection{ID: col.ID, Title: title, Kind: string(col.Kind), File: col.File, Layer: string(col.Layer), Channel: col.Channel, Category: col.Category, Doc: col.Doc, Domain: col.Domain, Define: col.Define, Descriptor: col.Descriptor, Count: len(col.Items) + len(col.Services) + len(col.Pairs) + len(col.FileSystems)}
	if col.Modify != nil {
		spec := &ModifySpec{Base: col.Modify.Base}
		for i, clause := range col.Modify.Clauses {
			kind := "replace"
			if clause.Kind == config.ModifyDelete {
				kind = "delete"
			}
			spec.Clauses = append(spec.Clauses, ModifyClause{
				Kind: kind, TypeName: clause.TypeName, Record: clause.Record != nil, Index: i,
			})
		}
		for _, imp := range col.Modify.ImplicitServices {
			spec.ImplicitServices = append(spec.ImplicitServices, ImplicitService{TypeName: imp.TypeName, Note: imp.Note})
		}
		vm.Modify = spec
	}
	if col.Replica != nil {
		instances := make([]string, len(col.Items))
		for i, it := range col.Items {
			instances[i] = it.Value
		}
		vm.Replica = &Replica{Var: col.Replica.Var, Instances: instances}
	}
	if col.Node != nil {
		vm.SourceText = col.Node.Text
	}
	for _, ms := range col.MachineSlices {
		vm.MachineSlices = append(vm.MachineSlices, MachineRef{Key: ms.Key, Required: ms.Required, File: ms.File, Found: ms.Found, Count: ms.Count})
	}
	switch col.Kind {
	case config.Packages:
		vm.Groups = groupsOf(col, func(i int) Item {
			it := col.Items[i]
			return Item{Text: it.Value, Note: installed[it.Value], VarRef: col.IsVarRef(i)}
		}, len(col.Items), s.App.ItemDoc)
	case config.Alist:
		items := make([]Item, len(col.Pairs))
		for i, pair := range col.Pairs {
			items[i] = Item{Text: pair.Key.Value, Sub: pair.Value.Value, SubKind: alistValueKind(pair.Value.Node), Index: i, Doc: m.ItemDoc(col.ID, i)}
		}
		vm.Groups = []ItemGroup{{Items: items}}
	case config.Strings:
		vm.Groups = groupsOf(col, func(i int) Item {
			it := col.Items[i]
			return Item{Text: it.Value}
		}, len(col.Items), s.App.ItemDoc)
	case config.FileSystems:
		entries := make([]FileSystemEntry, len(col.FileSystems))
		for i, entry := range col.FileSystems {
			fields := make([]Field, len(entry.Fields))
			for j, f := range entry.Fields {
				fields[j] = fieldVM(f)
			}
			entries[i] = FileSystemEntry{MountPoint: entry.MountPoint, Device: entry.Device, Type: entry.Type, Options: entry.Options, ReadOnly: entry.ReadOnly, Fields: fields}
		}
		vm.FileSystems = entries
	case config.Services:
		toggles := toggleIDsOf(m, col)
		vm.Groups = groupsOf(col, func(i int) Item {
			n := col.Services[i]
			name := serviceHead(n)
			display := strings.TrimSuffix(name, "-service-type")
			on := !commented(n)
			// toggle 的 target 是模型 serviceTarget 的口径：service 取类型名，
			// simple-service 取实例名；serviceHead 为了展示拼了两者，不能当键。
			key := name
			note := ""
			if idx := strings.Index(name, " ("); idx > 0 {
				key = name[:idx]
				display = key
				// simple-service 的类型名放小字注记，主文本只留实例名。
				note = strings.TrimSuffix(strings.TrimSuffix(strings.TrimPrefix(name[idx+2:], "("), ")"), "-service-type")
			}
			if d := descriptorOf(m, key); d != "" {
				note = d
			}
			typeName := config.ServiceTypeName(n)
			if typeName == "" {
				// 环境级集合里的条目可能只是 %networking-services 这类变量名。
				typeName = n.Text
			}
			origin := col.File
			if i < len(col.ServiceFiles) && col.ServiceFiles[i] != "" {
				origin = col.ServiceFiles[i]
			}
			forms := n.Forms()
			bare := n.Head() == "service" && len(forms) == 2
			// A bare entry is expandable too: it runs on the schema defaults,
			// or explains that the channel index has no schema for it.
			hasFields := len(forms) >= 3 || bare
			return Item{Text: display, Note: note, On: on, ToggleID: toggles[key], Domain: s.domainOf(col, typeName, origin), OriginFile: origin, HasFields: hasFields, Bare: bare}
		}, len(col.Services), s.App.ItemDoc)
	}
	if covered, ok := serviceCoverage(col); ok {
		// 装配残余视图：只保留没有自己集合 define 的条目，标题与说明
		// 不再借用环境聚合的「系统服务集合」无脸标题。
		vm.Groups = filterUncoveredServiceGroups(vm.Groups, covered)
		vm.Count = residualServiceCount(col)
		vm.Title = locales.AssemblyResidualTitle()
		vm.Doc = locales.AssemblyResidualDoc()
	}
	return vm
}

// filterUncoveredServiceGroups drops the covered entries from an assembly's
// service groups. Item.Index stays the original model index, so toggle and
// remove actions keep addressing the right entry.
func filterUncoveredServiceGroups(groups []ItemGroup, covered []bool) []ItemGroup {
	out := make([]ItemGroup, 0, len(groups))
	for _, group := range groups {
		items := make([]Item, 0, len(group.Items))
		for _, item := range group.Items {
			if item.Index >= 0 && item.Index < len(covered) && covered[item.Index] {
				continue
			}
			// 残余条目没有自己的集合，领域页没有它的位置；清空 Domain，
			// 避免 itemList 把它折进「已在领域页安家」而看不见。
			item.Domain = ""
			items = append(items, item)
		}
		if len(items) > 0 {
			out = append(out, ItemGroup{Label: group.Label, Items: items})
		}
	}
	return out
}

// domainOf decides which domain page an entry belongs to, highest
// priority first: the descriptor's explicit domain, the service type's
// channel schema module, the collection file's domain word (networking.scm
// or desktop.scm), and otherwise no classification. A custom service type
// is never guessed from its name.
func (s AppSource) domainOf(col config.Collection, typeName, origin string) string {
	file := col.File
	if origin != "" {
		file = origin
	}
	return domainPriority(col.Domain, s.App.DomainOfServiceType(typeName), file)
}

// domainPriority applies the classification order: descriptor annotation,
// schema module fact, collection file name, and no classification. It is
// pure so the priority can be tested without a channel index.
func domainPriority(explicit, schema, file string) string {
	if explicit != "" {
		return explicit
	}
	if schema != "" {
		return schema
	}
	base := file
	if i := strings.LastIndex(base, "/"); i >= 0 {
		base = base[i+1:]
	}
	base = strings.TrimSuffix(base, ".scm")
	switch {
	case strings.Contains(base, "network"):
		return "network"
	case strings.Contains(base, "desktop"):
		return "desktop"
	}
	return ""
}

// groupsOf turns a collection's flat items into its ";; 分类" groups.
func groupsOf(col config.Collection, item func(int) Item, n int, doc func(string, int) string) []ItemGroup {
	numbered := func(i int) Item {
		it := item(i)
		it.Index = i
		it.Doc = doc(col.ID, i)
		return it
	}
	var groups []ItemGroup
	start := 0
	for _, g := range col.Groups {
		if g.First > start {
			groups = append(groups, ItemGroup{Items: mapRange(start, g.First, numbered)})
		}
		groups = append(groups, ItemGroup{Label: g.Label, Items: mapRange(g.First, clamp(g.Last, n), numbered)})
		start = clamp(g.Last, n)
	}
	if start < n {
		groups = append(groups, ItemGroup{Items: mapRange(start, n, numbered)})
	}
	return groups
}

func clamp(v, max int) int {
	if v > max {
		return max
	}
	return v
}

func mapRange(from, to int, item func(int) Item) []Item {
	items := make([]Item, 0, to-from)
	for i := from; i < to; i++ {
		items = append(items, item(i))
	}
	return items
}

// alistValueKind names the node kind of an alist value for the page: the
// scalar kinds are editable, a list or quote is shown read-only.
func alistValueKind(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	switch n.Kind {
	case sexp.String:
		return "string"
	case sexp.Symbol:
		return "symbol"
	case sexp.Number:
		return "number"
	case sexp.Bool:
		return "bool"
	case sexp.List:
		return "list"
	case sexp.Quote:
		return "quote"
	}
	return ""
}

func installedNames(snap *guixstate.Snapshot) map[string]string {
	out := map[string]string{}
	if snap == nil {
		return out
	}
	for _, pkgs := range snap.Installed {
		for _, p := range pkgs {
			if _, ok := out[p.Name]; !ok {
				out[p.Name] = p.Version
			}
		}
	}
	return out
}

// serviceHead 是服务条目的类型名：(service openssh-service-type …)
// 取第二个元素；simple-service 之类取头加名字。
func serviceHead(n *sexp.Node) string {
	forms := n.Forms()
	if len(forms) >= 2 && forms[0].Text == "service" {
		return forms[1].Text
	}
	if len(forms) >= 3 && forms[0].Text == "simple-service" {
		return unquoteSymbol(forms[1]) + " (" + forms[2].Text + ")"
	}
	if len(forms) >= 3 && forms[0].Text == "udev-rules-service" {
		return unquoteSymbol(forms[1]) + " (udev-rules-service)"
	}
	if len(forms) >= 2 && forms[0].Text == "extra-special-file" {
		if v, ok := forms[1].Value(); ok {
			return v + " (extra-special-file)"
		}
	}
	return n.Head()
}

// serviceKey 是条目在模型字段路径里的键：service 取类型名，
// simple-service 取实例名（与 config.serviceTarget 同口径）。
func serviceKey(n *sexp.Node) string {
	forms := n.Forms()
	if len(forms) >= 3 && forms[0].Text == "simple-service" {
		return unquoteSymbol(forms[1])
	}
	if len(forms) >= 3 && forms[0].Text == "udev-rules-service" {
		return unquoteSymbol(forms[1])
	}
	if len(forms) >= 2 && forms[0].Text == "service" {
		return forms[1].Text
	}
	if len(forms) >= 2 && forms[0].Text == "extra-special-file" {
		if v, ok := forms[1].Value(); ok {
			return v
		}
	}
	return n.Head()
}

// schemaTypeOf 是查 schema 用的类型名：simple-service 的 schema 属于它
// 扩展的目标类型（home-shepherd-service-type 无 schema，退回配置字段），
// 普通 service 就是它自己的类型名。
func schemaTypeOf(n *sexp.Node, key string) string {
	forms := n.Forms()
	if len(forms) >= 3 && forms[0].Text == "simple-service" {
		return forms[2].Text
	}
	return key
}

// unquoteSymbol 取 'name 这类 quote 节点里的符号原文。
func unquoteSymbol(n *sexp.Node) string {
	if n.Kind == sexp.Quote && len(n.Children) == 1 {
		return n.Children[0].Text
	}
	return n.Text
}

// commented reports whether a service entry is out; the model lists only
// the entries that are in, so this is false until toggles are linked to
// their collections.
func commented(_ *sexp.Node) bool { return false }

func descriptorOf(_ *config.Model, _ string) string { return "" }

// toggleIDsOf maps service type names to the model's toggle ids of one
// collection's file.
func toggleIDsOf(m *config.Model, col config.Collection) map[string]string {
	out := map[string]string{}
	if m == nil {
		return out
	}
	for _, tg := range m.Toggles {
		if strings.HasPrefix(tg.ID, col.File+"#") || strings.HasPrefix(tg.ID, "config.scm#") {
			if tg.Target != "" {
				out[tg.Target] = tg.ID
			}
		}
	}
	return out
}
func orDefault(s, fallback string) string {
	if s == "" {
		return fallback
	}
	return s
}

// Issues 是模型加载时收集的问题清单（坏说明书、gitignore 建议等）。
func (s AppSource) Issues() []Issue {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	out := make([]Issue, len(m.Issues))
	for i, iss := range m.Issues {
		out[i] = Issue{File: iss.File, Line: iss.Line, Message: iss.Message}
	}
	return out
}

// Sections 按说明书的 order 排序返回板块清单。
func (s AppSource) Sections() []Section {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	var out []Section
	for _, mod := range m.Modules {
		out = append(out, Section{
			ID:    mod.ID,
			Title: orDefault(mod.Title["zh-CN"], orDefault(mod.Title["en"], mod.ID)),
			Icon:  mod.Icon,
			Order: mod.Order,
		})
	}
	return out
}

// SectionFields 是说明书标注（Field.Descriptor == id）的字段。
func (s AppSource) SectionFields(id string) []Field {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	var out []Field
	for _, f := range m.Fields {
		if f.Descriptor != id {
			continue
		}
		out = append(out, Field{ID: f.ID, Title: orDefault(f.Title, f.Path[len(f.Path)-1]), Doc: f.Doc, Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true, Opaque: f.Opaque, Append: f.Append, Anchors: anchorsOf(f), Machine: machineOf(f), MachineRefsInComposite: f.MachineRefsInComposite})
	}
	return out
}

// SectionCollections 是说明书标注的集合（含 alist 键值表），加上声明
// 文件里未被其他板块认领的集合。内核板块因此能显示 %system-firmware 与
// %system-kernel-arguments：后者没有自己的说明书条目，但和前者同在
// lib/system/kernel.scm。只对 attach-to section 的板块补文件兄弟；内置
// config 页已经列出全部集合，不重复。
func (s AppSource) SectionCollections(id string) []Collection {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	cols := sectionCollections(m, id)
	out := make([]Collection, 0, len(cols))
	for _, col := range cols {
		out = append(out, s.collectionVM(col, installedNames(s.App.Snapshot())))
	}
	return out
}

// sectionCollections selects the collections a section page lists: those
// the descriptor names, plus the unclaimed collections of the files those
// declared collections live in. A file sibling with a descriptor of its
// own belongs to that other board and is skipped. A config-attached
// descriptor (the built-in software/services pages) gets no siblings: the
// built-in page lists every collection already.
func sectionCollections(m *config.Model, id string) []config.Collection {
	if m == nil {
		return nil
	}
	files := make(map[string]bool)
	out := make([]config.Collection, 0)
	for _, c := range m.Collections {
		if c.Descriptor != id {
			continue
		}
		files[c.File] = true
		if collectionVisible(c) {
			out = append(out, c)
		}
	}
	if len(files) == 0 || !sectionAttach(m, id) {
		return out
	}
	for _, c := range m.Collections {
		if c.Descriptor != "" || !files[c.File] || !collectionVisible(c) {
			continue
		}
		out = append(out, c)
	}
	return out
}

// sectionAttach reports whether a descriptor renders as its own board. A
// descriptor the model does not know (synthetic tests) counts as a section.
func sectionAttach(m *config.Model, id string) bool {
	for _, mod := range m.Modules {
		if mod.ID == id {
			return mod.AttachTo != "config"
		}
	}
	return true
}

// collectionSection finds the section a collection's field jump should
// open. A descriptor collection names its own section; a collection in the
// same file (for example %system-kernel-arguments next to the descriptor's
// %system-firmware) inherits a section descriptor of that file instead of
// falling back to the domain page, which used to make the jump look like a
// no-op. A section descriptor wins over a config-attached one, so the
// result does not depend on collection order.
func collectionSection(m *config.Model, col config.Collection) string {
	if col.Descriptor != "" {
		return col.Descriptor
	}
	fallback := ""
	for _, other := range m.Collections {
		if other.File != col.File || other.Descriptor == "" {
			continue
		}
		if moduleAttach(m, other.Descriptor) == "section" {
			return other.Descriptor
		}
		if fallback == "" {
			fallback = other.Descriptor
		}
	}
	return fallback
}

func moduleAttach(m *config.Model, id string) string {
	for _, mod := range m.Modules {
		if mod.ID == id {
			return mod.AttachTo
		}
	}
	return ""
}

func (s AppSource) Fields(group string) []Field {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	out := make([]Field, 0)
	for _, f := range m.Fields {
		if s.fieldGroup(f) != group {
			continue
		}
		// 服务字段属于服务行的展开区，平铺成页级卡片既与服务行
		// 重复，又丢掉了它所属条目的上下文。
		if len(f.Path) > 0 && (f.Path[0] == "service" || f.Path[0] == "file-system") {
			continue
		}
		vm := Field{ID: f.ID, Title: orDefault(f.Title, f.Path[len(f.Path)-1]), Doc: f.Doc, Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true, Append: f.Append, Anchors: anchorsOf(f), Opaque: f.Opaque, Machine: machineOf(f), MachineRefsInComposite: f.MachineRefsInComposite, Argv: argvOf(f)}
		if f.CollectionRef != "" {
			vm.CollectionRef = f.CollectionRef
			for _, col := range m.Collections {
				if col.ID != f.CollectionRef {
					continue
				}
				vm.CollectionSection = collectionSection(m, col)
				break
			}
		}
		tail := f.Path[len(f.Path)-1]
		switch tail {
		case "kernel":
			vm.Kind = "enum"
			vm.Options = s.kernelOptions(f.Value)
		case "timezone":
			vm.Kind = "enum"
			vm.Options = tzdata.Zones
		case "firmware":
			vm.Options = s.firmwareOptions()
		}
		out = append(out, vm)
	}
	return out
}

// Plugins 是插件页的数据入口。
func (s AppSource) Plugins() []PluginState {
	states := s.App.Plugins()
	out := make([]PluginState, len(states))
	for i, st := range states {
		out[i] = PluginState{Plugin: st.Plugin, State: st.State}
	}
	return out
}

// RunPluginAction 实现 Actions 的插件动作。
func (s AppSource) RunPluginAction(id, action string, args map[string]any) error {
	return s.App.RunPluginAction(id, action, args)
}

// anchorsOf 把模型的锚定列表转成视图模型：每个可编辑列表的条目原文。
func anchorsOf(f config.Field) []ListAnchor {
	if !f.Append {
		return nil
	}
	out := make([]ListAnchor, len(f.Anchors))
	for i, a := range f.Anchors {
		items := make([]string, len(a.Items))
		quoted := make([]bool, len(a.Items))
		for j, n := range a.Items {
			if v, ok := n.Value(); ok {
				items[j] = v
				quoted[j] = n.Kind == sexp.String
			} else {
				items[j] = n.Text
			}
		}
		head := a.Head
		if !a.Editable && head == "" && a.Node != nil {
			head = a.Node.Text // 变量引用显示原文，如 %default-kernel-arguments
		}
		var machine *MachineRef
		if a.Machine != nil {
			machine = &MachineRef{Key: a.Machine.Key, Required: a.Machine.Required, File: a.Machine.File, Found: a.Machine.Found, Count: a.Machine.Count}
		}
		out[i] = ListAnchor{Editable: a.Editable, Items: items, ItemQuoted: quoted, Head: head, Machine: machine}
	}
	return out
}

// kernelOptions 是频道索引里名字像内核的包：linux 与 linux-*。
func (s AppSource) kernelOptions(current string) []string {
	seen := map[string]bool{}
	var out []string
	add := func(name string) {
		if !seen[name] {
			seen[name] = true
			out = append(out, name)
		}
	}
	if current != "" {
		add(current)
	}
	for _, name := range s.App.KernelCandidates() {
		add(name)
	}
	return out
}

// firmwareOptions 是名字带 firmware 的包。
func (s AppSource) firmwareOptions() []string {
	seen := map[string]bool{}
	var out []string
	for _, name := range s.App.FirmwareCandidates() {
		if !seen[name] {
			seen[name] = true
			out = append(out, name)
		}
	}
	return out
}

// fieldGroup places a field on a config page: the operating-system fields
// are "system"; a service field goes by the domain of the type its entry
// extends, through the channel index first and the keyword table second.
// A field that neither classifies stays on the system page.
func (s AppSource) fieldGroup(f config.Field) string {
	if len(f.Path) >= 2 && f.Path[1] == "%system" {
		return "system"
	}
	if f.ServiceType != "" {
		if domain := s.App.DomainOfServiceType(f.ServiceType); domain != "" {
			return domain
		}
	}
	return "system"
}

// Search 同步查本地索引（快）；频道还走在线目录（发现新频道的唯一用途）。
func (s AppSource) Search(kind, query string) []CatalogResult {
	var out []CatalogResult
	if query == "" {
		return nil
	}
	inConfig := s.inConfigSet()
	installed := installedNames(s.App.Snapshot())
	if kind == "channels" {
		for _, r := range s.App.LastChannels().Items {
			out = append(out, CatalogResult{Name: r.Name, Version: short(r.Commit), Synopsis: r.URL, Channel: r.Name, Snippet: r.SubscriptionSnippet, Added: inConfig[r.Name]})
		}
		return out
	}
	for _, hit := range s.App.SearchLocal(kind, query) {
		if hit.Package != nil {
			p := hit.Package
			_, isInstalled := installed[p.Name]
			out = append(out, CatalogResult{
				Name: p.Name, Version: p.Version, Synopsis: catalog.StripTexinfo(p.Synopsis),
				Channel: p.Channel, Module: p.Module, Category: catalog.CategoryOf(p.Module), Added: inConfig[p.Name], Installed: isInstalled,
			})
		}
		if hit.Service != nil {
			sv := hit.Service
			name := sv.Name + "-service-type"
			out = append(out, CatalogResult{
				Name: name, Synopsis: "", Channel: sv.Channel, Module: sv.Module,
				Category: catalog.CategoryOf(sv.Module), NeedsConfig: len(sv.Fields) > 0, Added: inConfig[sv.Name] || inConfig[name],
			})
		}
	}
	return out
}

func (s AppSource) inConfigSet() map[string]bool {
	m := s.App.Model()
	out := map[string]bool{}
	if m == nil {
		return out
	}
	for _, col := range m.Collections {
		for _, it := range col.Items {
			out[it.Value] = true
		}
		for _, sv := range col.Services {
			name := strings.TrimSuffix(serviceHead(sv), "-service-type")
			out[name] = true
		}
	}
	for _, ch := range m.Channels {
		out[ch.Name] = true
	}
	return out
}

// Jobs lists the session's jobs as the strip shows them, newest first.
// PackageIcon 是这个包的应用图标（freedesktop 查找链），nil 时用通用图标。
// ItemDoc 是这个条目上方的注释块文本。
func (s AppSource) ItemDoc(collID string, index int) string {
	return s.App.ItemDoc(collID, index)
}

func (s AppSource) PackageIcon(name string) ui.ImageSource {
	src, _ := s.PackageIconInfo(name)
	return src
}

// PackageIconInfo 是 PackageIcon 加来源说明：本地解析命中时说明哪条链，
// 落空时后台尝试从上游主页取 favicon，取到后下次刷新即是本地缓存文件。
func (s AppSource) PackageIconInfo(name string) (ui.ImageSource, string) {
	if s.iconCache == nil {
		return nil, ""
	}
	s.iconCache.mu.Lock()
	src, cached := s.iconCache.images[name]
	origin := s.iconCache.origins[name]
	s.iconCache.mu.Unlock()
	if cached {
		return src, origin
	}
	hit := s.iconLookup.Lookup(name)
	if hit.Path != "" {
		if data, err := os.ReadFile(hit.Path); err == nil {
			if decoded, err := ui.DecodeImage(data); err == nil {
				src = decoded
			}
		}
		s.iconCache.mu.Lock()
		s.iconCache.images[name] = src // nil 也缓存，避免每帧重查
		s.iconCache.origins[name] = hit.Origin
		s.iconCache.mu.Unlock()
		return src, hit.Origin
	}
	s.tryFetchIcon(name)
	return nil, ""
}

// tryFetchIcon 后台为包取网络图标，只在频道索引给了主页时进行。
// 取不到时负缓存落盘，不重复打网络；取到后写入缓存，下一帧生效。
func (s AppSource) tryFetchIcon(name string) {
	s.iconCache.mu.Lock()
	if s.iconCache.fetching[name] {
		s.iconCache.mu.Unlock()
		return
	}
	s.iconCache.mu.Unlock()
	home := ""
	if p, ok := channeldb.LookupPackage(s.App.Indexes(), name); ok {
		home = p.HomePage
	}
	if home == "" {
		return
	}
	s.iconCache.mu.Lock()
	s.iconCache.fetching[name] = true
	s.iconCache.mu.Unlock()
	dir, err := channeldb.DefaultCacheDir()
	if err != nil {
		return
	}
	go func() {
		path := icons.FetchFavicon(home, dir)
		if path == "" {
			return
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return
		}
		decoded, err := ui.DecodeImage(data)
		if err != nil {
			return
		}
		s.iconCache.mu.Lock()
		s.iconCache.images[name] = decoded
		s.iconCache.origins[name] = "网络图标 " + home + "/favicon.ico"
		s.iconCache.mu.Unlock()
		// 图标到位是界面状态变化：经应用层的事件通道让窗口重绘，
		// 不等用户刷新。SnapshotReady 语义上是「界面依赖的快照变了」，
		// 页面本来就会因它整页重建。
		s.App.EmitSnapshotReady()
	}()
}

// PackageSynopsis 是这个包在频道索引里的一句简述，没有时为空。
func (s AppSource) PackageSynopsis(name string) string {
	if p, ok := channeldb.LookupPackage(s.App.Indexes(), name); ok {
		return catalog.StripTexinfo(p.Synopsis)
	}
	return ""
}

// PackageDetails 是频道索引里这个包的元数据；索引未覆盖时退回本机已装信息。
func (s AppSource) PackageDetails(name string) *PackageInfo {
	for _, hit := range s.App.SearchLocal("packages", name) {
		if hit.Package != nil && hit.Package.Name == name {
			p := hit.Package
			return &PackageInfo{
				Name: p.Name, Version: p.Version, Channel: p.Channel, Module: p.Module,
				Location: p.Location, HomePage: p.HomePage, License: p.License,
				BuildSystem: p.BuildSystem, Inputs: p.Inputs,
				Synopsis:    catalog.StripTexinfo(p.Synopsis),
				Description: catalog.StripTexinfo(p.Description),
			}
		}
	}
	snap := s.App.Snapshot()
	if snap == nil {
		return nil
	}
	for _, pkgs := range snap.Installed {
		for _, p := range pkgs {
			if p.Name == name {
				return &PackageInfo{Name: p.Name, Version: p.Version}
			}
		}
	}
	return nil
}

// SuggestLanding 实现 LandingQuerier：把模型的落点建议转成对话框选项。
func (s AppSource) SuggestLanding(kind, module string) ([]LandingOption, int, error) {
	k := config.Packages
	if kind == "services" {
		k = config.Services
	}
	landing, err := s.App.Landing(k, module)
	if err != nil {
		return nil, -1, err
	}
	options := make([]LandingOption, len(landing.Options))
	for i, o := range landing.Options {
		options[i] = LandingOption{
			CollectionID: o.CollectionID, Title: o.Title, Layer: string(o.Layer),
			Channel: o.Channel, Category: o.Category,
		}
	}
	return options, landing.Suggested, nil
}

// SourceSnippet 取集合 define 的原文（含文档注释）。
func (s AppSource) SourceSnippet(collID string) string {
	m := s.App.Model()
	if m == nil {
		return ""
	}
	sn, err := m.SourceSnippet(collID)
	if err != nil {
		return ""
	}
	return sn
}

// ReplicaFields 是循环生成集合的模板字段（循环变量位除外）。
func (s AppSource) ReplicaFields(collID string) []Field {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, err := m.Collection(collID)
	if err != nil || col.Replica == nil {
		return nil
	}
	var out []Field
	for _, f := range m.Fields {
		if len(f.Path) < 4 || f.Path[0] != "replica" || f.Path[1] != col.Define {
			continue
		}
		out = append(out, Field{
			ID: f.ID, Title: orDefault(f.Title, f.Path[len(f.Path)-1]), Doc: f.Doc,
			Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true,
			Opaque: f.Opaque, LoopVar: f.LoopVar,
			ReplicaColl: collID, ConfigType: f.Path[2],
		})
	}
	return out
}

// ServiceFields 列出某集合里某条服务的配置字段：schema（channeldb
// 的频道索引）给全部可配置项与默认值，配置里的覆写盖在上面；没有
// schema 时退回配置里已有的字段。同类型服务在同一文件出现两次时会
// 串，已知的模型限制。
func (s AppSource) ServiceFields(collID string, index int) []Field {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, err := m.Collection(collID)
	if err != nil || index < 0 || index >= len(col.Services) {
		return nil
	}
	name := serviceKey(col.Services[index])
	// 配置里已设的字段，按字段名索引
	set := map[string]config.Field{}
	for _, f := range m.Fields {
		if f.File != col.File || len(f.Path) < 4 || f.Path[0] != "service" || f.Path[1] != name {
			continue
		}
		set[f.Path[len(f.Path)-1]] = f
	}
	configType := serviceConfigType(name)
	schema, ok := s.App.LookupServiceSchema(schemaTypeOf(col.Services[index], name))
	if !ok {
		var out []Field
		for _, f := range m.Fields {
			if f.File != col.File || len(f.Path) < 4 || f.Path[0] != "service" || f.Path[1] != name {
				continue
			}
			out = append(out, Field{ID: f.ID, Title: orDefault(f.Title, f.Path[len(f.Path)-1]), Doc: f.Doc, Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true, ServiceColl: collID, ServiceIndex: index, ConfigType: configType, Machine: machineOf(f), MachineRefsInComposite: f.MachineRefsInComposite, Argv: argvOf(f)})
		}
		return out
	}
	return schemaFieldList(schema, set, collID, index, configType)
}

// fieldVM projects a configuration field onto the page, including the
// machine-reference metadata W28/W29 added.
func fieldVM(f config.Field) Field {
	// 合成字段（静态展开的 subvol/bind 记录）没有 Path，标题退化用 Title。
	fallback := f.Title
	if len(f.Path) > 0 {
		fallback = orDefault(fallback, f.Path[len(f.Path)-1])
	}
	return Field{
		ID: f.ID, Title: orDefault(fallback, f.ID), Doc: f.Doc,
		Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true,
		Opaque: f.Opaque, Ref: f.Ref, Append: f.Append, Anchors: anchorsOf(f),
		Machine: machineOf(f), MachineRefsInComposite: f.MachineRefsInComposite,
		Argv: argvOf(f),
	}
}

// argvOf projects a forkexec start onto the page.
func argvOf(f config.Field) *ForkexecArgv {
	if f.Argv == nil {
		return nil
	}
	out := &ForkexecArgv{
		Program: ArgvValue{Text: f.Argv.Program.Text, Kind: f.Argv.Program.Kind, Editable: f.Argv.Program.Editable},
	}
	for _, arg := range f.Argv.Args {
		out.Args = append(out.Args, ArgvValue{Text: arg.Text, Kind: arg.Kind, Editable: arg.Editable})
	}
	return out
}

// machineOf projects a configuration machine reference onto the page,
// nil when the field is an ordinary value.
func machineOf(f config.Field) *MachineRef {
	if f.Machine == nil {
		return nil
	}
	ref := f.Machine
	return &MachineRef{Key: ref.Key, Required: ref.Required, Default: ref.Default, File: ref.File, Found: ref.Found, Kind: ref.Kind, Count: ref.Count}
}

// serviceConfigType is the configuration record name of a service type,
// "openssh-service-type" to "openssh-configuration".
func serviceConfigType(name string) string {
	if idx := strings.Index(name, "-service-type"); idx > 0 {
		return name[:idx] + "-configuration"
	}
	return ""
}

// schemaFieldList projects a channel service schema onto the page: a field
// written in the configuration wins; every other schema field is shown with
// its default and stays editable, so a bare entry can create the record.
func schemaFieldList(schema *channeldb.Service, set map[string]config.Field, collID string, index int, configType string) []Field {
	out := make([]Field, 0, len(schema.Fields))
	for _, sf := range schema.Fields {
		if sf.Name == "" || sf.Name == "innert" {
			continue
		}
		if f, isSet := set[sf.Name]; isSet {
			out = append(out, Field{ID: f.ID, Title: orDefault(f.Title, sf.Name), Doc: f.Doc, Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true, ServiceColl: collID, ServiceIndex: index, ConfigType: configType, Machine: machineOf(f), MachineRefsInComposite: f.MachineRefsInComposite, Argv: argvOf(f)})
			continue
		}
		kind := kindOfSchemaField(sf.Type, sf.Default)
		out = append(out, Field{Title: sf.Name, Value: displayDefault(sf.Default, kind), Kind: kind, Opaque: sf.Opaque, ServiceColl: collID, ServiceIndex: index, ConfigType: configType})
	}
	return out
}

// ServiceConfig 把模型里的列表形服务配置转成视图：键值对或字符串项
// 按文档顺序排列，跨 append 分片。
func (s AppSource) ServiceConfig(collID string, index int) *ServiceConfig {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, err := m.Collection(collID)
	if err != nil {
		return nil
	}
	cfg := col.ServiceConfig(index)
	if cfg == nil {
		return nil
	}
	out := &ServiceConfig{}
	name := serviceKey(col.Services[index])
	_, out.SchemaKnown = s.App.LookupServiceSchema(schemaTypeOf(col.Services[index], name))
	switch cfg.Kind {
	case config.ServicePairs:
		out.Kind = "pairs"
		for i, pair := range cfg.Pairs {
			out.Entries = append(out.Entries, ServiceConfigEntry{Key: pair.Key.Value, Value: pair.Value.Value, Kind: alistValueKind(pair.Value.Node), Index: i})
		}
	case config.ServiceStrings:
		out.Kind = "strings"
		for i, item := range cfg.Items {
			out.Entries = append(out.Entries, ServiceConfigEntry{Value: item.Value, Kind: alistValueKind(item.Node), Index: i})
		}
	case config.ServiceFileMap:
		out.Kind = "filemap"
		for i, pair := range cfg.Pairs {
			entry := ServiceConfigEntry{Key: pair.Key.Value, Value: pair.Value.Value, ValueRaw: pair.Value.Value, Kind: alistValueKind(pair.Value.Node), Index: i}
			if base, subs, ok := config.FileAppendParts(pair.Value.Node); ok {
				entry.TargetBase = base
				entry.TargetSubs = subs
			}
			out.Entries = append(out.Entries, entry)
		}
	}
	return out
}

// ServiceConfigSource 是条目配置参数的原文；读不懂形状时页面展示它。
func (s AppSource) ServiceConfigSource(collID string, index int) string {
	m := s.App.Model()
	if m == nil {
		return ""
	}
	text, err := m.ServiceConfigSource(collID, index)
	if err != nil {
		return ""
	}
	return text
}

// displayDefault 把 schema 的默认值原文洗成适合输入框的形态：
// 字符串去引号、quote 前缀去掉；布尔与数字原样。写入时由
// writeValueOf 补回 Scheme 形式。
func displayDefault(def, kind string) string {
	switch kind {
	case "string":
		if len(def) >= 2 && def[0] == '"' && def[len(def)-1] == '"' {
			return def[1 : len(def)-1]
		}
		return strings.TrimPrefix(def, "'")
	case "bool", "int":
		return def
	default:
		return strings.TrimPrefix(def, "'")
	}
}

// writeValueOf 把输入框的值换回 Scheme 原文。
func writeValueOf(value, kind string) string {
	switch kind {
	case "string":
		if strings.HasPrefix(value, `"`) || strings.HasPrefix(value, "'") || strings.HasPrefix(value, "(") {
			return value
		}
		return strconv.Quote(value)
	default:
		return value
	}
}

// kindOfSchemaField 从 schema 的类型符号与默认值猜编辑控件类型。
func kindOfSchemaField(typeSym, def string) string {
	low := strings.ToLower(typeSym)
	switch {
	case strings.Contains(low, "boolean"), def == "#t" || def == "#f":
		return "bool"
	case strings.Contains(low, "integer"), strings.Contains(low, "number"):
		return "int"
	case strings.Contains(low, "list"), strings.HasPrefix(def, "(") || strings.HasPrefix(def, "'("):
		return "string-list"
	case strings.HasPrefix(def, "\""):
		return "string"
	}
	return "string"
}

func (s AppSource) Jobs() []JobLine {
	jobs := s.App.Jobs()
	out := make([]JobLine, 0, len(jobs))
	for _, j := range jobs {
		detail := ""
		if n := len(j.Lines); n > 0 {
			detail = j.Lines[n-1]
		}
		out = append(out, JobLine{ID: j.ID, Title: j.Title, State: j.State, Detail: detail, Lines: j.Lines})
	}
	return out
}

func (s AppSource) Cancel(id string) { s.App.Cancel(id) }

// UpdateSettings 改写并保存设置。
func (s AppSource) UpdateSettings(mutate func(st Settings) Settings) error {
	st := s.App.Settings()
	guiSt := Settings{RepoPath: st.RepoPath, Elevation: st.Elevation, LandingNoAsk: st.LandingWithoutAsk, KeepGenerations: st.KeepGenerations, SystemFlags: st.SystemFlags, Language: st.Language}
	guiSt = mutate(guiSt)
	st.RepoPath, st.Elevation, st.LandingWithoutAsk, st.KeepGenerations, st.SystemFlags, st.Language, st.Appearance, st.AutoFormat = guiSt.RepoPath, guiSt.Elevation, guiSt.LandingNoAsk, guiSt.KeepGenerations, guiSt.SystemFlags, guiSt.Language, guiSt.Appearance, guiSt.AutoFormat
	return s.App.SetSettings(st)
}

func (s AppSource) Settings() Settings {
	st := s.App.Settings()
	return Settings{RepoPath: st.RepoPath, Elevation: st.Elevation, LandingNoAsk: st.LandingWithoutAsk, KeepGenerations: st.KeepGenerations, SystemFlags: st.SystemFlags, Language: st.Language, Appearance: st.Appearance, AutoFormat: st.AutoFormat}
}

// Stats 是调试页的模型统计。实现调试接口。
func (s AppSource) Stats() string {
	m := s.App.Model()
	if m == nil {
		return "模型未加载"
	}
	return fmt.Sprintf("文件 %d · 字段 %d · 开关 %d · 导入 %d", len(m.Files), len(m.Fields), len(m.Toggles), len(m.Imports))
}

// DiffText reads the bundle and the current generation's configuration
// for the diff views; an empty text when a file is missing.
func (s AppSource) DiffText() (string, string, string, string) {
	plan := s.App.Plan()
	snap := s.App.Snapshot()
	newTitle, oldTitle := "tmp/config.scm", "configuration.scm"
	if snap != nil && snap.SystemConfig != "" {
		oldTitle = snap.SystemConfig
	}
	oldText, _ := os.ReadFile(orDefault(oldTitle, "/run/current-system/configuration.scm"))
	newText, _ := os.ReadFile(plan.Entry)
	return oldTitle, newTitle, string(oldText), string(newText)
}

func (s AppSource) Files(query string) []string {
	repo := s.App.Repo()
	if repo == nil {
		return nil
	}
	var files []string
	roots := []string{repo.Entry, repo.Channels, repo.ModulesDir, repo.DescriptorDir}
	_ = roots
	filepath.WalkDir(repo.Root, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		if d.IsDir() {
			name := d.Name()
			if name == ".git" || strings.HasPrefix(name, ".") {
				return filepath.SkipDir
			}
			return nil
		}
		rel, _ := filepath.Rel(repo.Root, path)
		if strings.HasSuffix(rel, ".scm") || strings.HasSuffix(rel, ".lock") {
			files = append(files, rel)
		}
		return nil
	})
	sort.Strings(files)
	out := files[:0]
	for _, f := range files {
		if query == "" || strings.Contains(strings.ToLower(f), strings.ToLower(query)) {
			out = append(out, f)
		}
	}
	return out
}

func (s AppSource) File(path string) (string, string) {
	repo := s.App.Repo()
	if repo == nil || path == "" {
		return path, ";;; 尚未打开配置仓库\n"
	}
	data, err := os.ReadFile(filepath.Join(repo.Root, path))
	if err != nil {
		return path, ";;; 无法读取 " + path + "\n"
	}
	return path, string(data)
}

// ---- actions ----

var _ Actions = AppSource{}
var _ PrivilegedAsk = AppSource{}

func (s AppSource) PasswordRequest() *app.PasswordRequest              { return s.App.PasswordRequest() }
func (s AppSource) AnswerPassword(req *app.PasswordRequest, pw string) { s.App.AnswerPassword(req, pw) }

func (s AppSource) ctx() context.Context { return context.Background() }

// Apply runs the whole pipeline as one job.
func (s AppSource) Apply() (string, error)                { return s.App.Apply() }
func (s AppSource) ApplyHome() (string, error)            { return s.App.RunStep(deploy.Home) }
func (s AppSource) Commit(message string) (string, error) { return s.App.GitCommit(message) }
func (s AppSource) Discard(paths ...string) error         { return s.App.GitDiscard(paths...) }
func (s AppSource) Compare(a, b string) (string, error)   { return s.App.GenerationDiff(a, b) }
func (s AppSource) RollBack(layer string, to int) (string, error) {
	return s.App.RollBack(guixstate.Layer(layer), to)
}
func (s AppSource) GC() (string, error) { return s.App.CollectGarbage("") }
func (s AppSource) Prune() (string, error) {
	return s.App.DeleteGenerations(guixstate.System, 30*24*time.Hour)
}
func (s AppSource) LocateUpdate() (string, error) { return s.App.LocateUpdate() }
func (s AppSource) PullChannels() (string, error) { return s.App.PullChannels() }
func (s AppSource) LockChannels() error           { return s.App.LockChannels() }
func (s AppSource) RunSearch(kind, query string) error {
	return s.App.Search(s.ctx(), config.Kind(kind), query, 1)
}
func (s AppSource) AddPackage(coll, spec string) error { return s.App.AddPackage(coll, spec) }
func (s AppSource) AddService(coll, module, name string, needsConfig bool) error {
	return s.App.AddService(coll, module, name, needsConfig)
}
func (s AppSource) AddChannel(snippet string) error     { return s.App.AddChannel(snippet) }
func (s AppSource) RemoveItem(coll string, i int) error { return s.App.RemoveItem(coll, i) }
func (s AppSource) RemoveModifyDelete(collID string, clause int) error {
	return s.App.RemoveModifyDelete(collID, clause)
}

// ModifyClauseFields 列出 modify-services 一条替换子句的记录字段，
// 键是子句序号——与服务条目不同，这里没有 schema 叠加：替换条款
// 继承基准配置，schema 默认值在基准一侧，覆写的就是配置里写出来的。
func (s AppSource) ModifyClauseFields(collID string, clause int) []Field {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	prefix := collID + "#mc" + strconv.Itoa(clause) + "/"
	var out []Field
	for _, f := range m.Fields {
		if !strings.HasPrefix(f.ID, prefix) {
			continue
		}
		out = append(out, fieldVM(f))
	}
	return out
}
func (s AppSource) AddString(coll, item string) error { return s.App.AddString(coll, item) }
func (s AppSource) SetReplicaField(collID, configType, field, value string) error {
	return s.App.SetReplicaField(collID, configType, field, value)
}

// CreateRepo 实现首启引导的仓库创建。
func (s AppSource) CreateRepo(path string) error { return s.App.CreateRepo(path) }

// OpenRepo 是 Actions 的接口实现。
func (s AppSource) OpenRepo(path string) error { return s.App.Open(path) }

func (s AppSource) SetToggle(id string, on bool) error { return s.App.SetToggle(id, on) }
func (s AppSource) SetField(id, value string) error    { return s.App.SetField(id, value) }

// SetServiceField 是 Actions 的接口实现。
func (s AppSource) SetServiceField(collID string, index int, configType, field, value string) error {
	return s.App.SetServiceField(collID, index, configType, field, value)
}

// SetPair 是 Actions 的接口实现。
func (s AppSource) SetPair(collID string, i int, key, value string) error {
	return s.App.SetPair(collID, i, key, value)
}

// SetCollectionDoc 是 Actions 的接口实现：改写集合 define 上方的文档注释。
func (s AppSource) SetCollectionDoc(collID, title, body string) error {
	return s.App.SetCollectionDoc(collID, title, body)
}

// SetItemDoc 改写条目上方的注释块。
func (s AppSource) SetItemDoc(collID string, index int, lines []string) error {
	return s.App.SetItemDoc(collID, index, lines)
}

// SortCollection 组内排序。
func (s AppSource) SortCollection(collID, kind string, descending bool) error {
	k := config.SortByName
	if kind == "time" {
		k = config.SortByTime
	}
	return s.App.SortCollection(collID, k, descending)
}

// ListSet 是 Actions 的接口实现。
func (s AppSource) ListSet(fieldID string, anchor, item int, text string) error {
	return s.App.ListSet(fieldID, anchor, item, text)
}

// ListMove 是 Actions 的接口实现。
func (s AppSource) ListMove(fieldID string, anchor, item, to int) error {
	return s.App.ListMove(fieldID, anchor, item, to)
}

func (s AppSource) CollectionSetItem(collID string, i int, text string) error {
	return s.App.CollectionSetItem(collID, i, text)
}

func (s AppSource) CollectionMoveItem(collID string, i, to int) error {
	return s.App.CollectionMoveItem(collID, i, to)
}

// SetServiceConfigPair 是 Actions 的接口实现。
func (s AppSource) SetServiceConfigPair(collID string, index, pair int, key, value string) error {
	return s.App.SetServiceConfigPair(collID, index, pair, key, value)
}

// SetServiceConfigString 是 Actions 的接口实现。
func (s AppSource) SetServiceConfigString(collID string, index, item int, value string) error {
	return s.App.SetServiceConfigString(collID, index, item, value)
}

// RepoIsGit 是 GitBacked 的接口实现。
func (s AppSource) RepoIsGit() bool {
	return s.App.RepoIsGit()
}

// InitGit 是 Actions 的接口实现。
func (s AppSource) InitGit() error {
	return s.App.InitGit()
}

// RegisterCollections 是 Actions 的接口实现。
func (s AppSource) RegisterCollections(regs []config.Registration) error {
	return s.App.RegisterCollections(regs)
}

// AddServiceConfigPair 是 Actions 的接口实现。
func (s AppSource) AddServiceConfigPair(collID string, index int) error {
	return s.App.AddServiceConfigPair(collID, index)
}

// RemoveServiceConfigPair 是 Actions 的接口实现。
func (s AppSource) RemoveServiceConfigPair(collID string, index, pair int) error {
	return s.App.RemoveServiceConfigPair(collID, index, pair)
}

// ReplaceServiceConfigPairValue 是 Actions 的接口实现。
func (s AppSource) ReplaceServiceConfigPairValue(collID string, index, pair int, text string) error {
	return s.App.ReplaceServiceConfigPairValue(collID, index, pair, text)
}

// SetForkexecArg 是 Actions 的接口实现。
func (s AppSource) SetForkexecArg(fieldID string, index int, value string) error {
	return s.App.SetForkexecArg(fieldID, index, value)
}

// MoveServices 是 Actions 的接口实现。
func (s AppSource) MoveServices(items []config.ServiceRef, targetFile, targetDefine string) error {
	return s.App.MoveServices(items, targetFile, targetDefine)
}

// ReplaceSnippet 是 Actions 的接口实现。
func (s AppSource) ReplaceSnippet(collID, text string) error {
	return s.App.ReplaceSnippet(collID, text)
}

// ReplaceSnippetRenaming 替换片段并允许改名。
func (s AppSource) ReplaceSnippetRenaming(collID, text string) error {
	return s.App.ReplaceSnippetRenaming(collID, text)
}

// FormatDefine 格式化集合 define。
func (s AppSource) FormatDefine(collID string) error {
	return s.App.FormatDefine(collID)
}

// FormatFiles 格式化全部受管文件。
func (s AppSource) FormatFiles() ([]string, error) {
	return s.App.FormatFiles()
}

// ReplaceFieldSnippet 是 Actions 的接口实现。
func (s AppSource) ReplaceFieldSnippet(fieldID, text string) error {
	return s.App.ReplaceFieldSnippet(fieldID, text)
}

// AddFileSystem 是 Actions 的接口实现。
func (s AppSource) AddFileSystem(collID string) error {
	return s.App.AddFileSystem(collID)
}

// AddForkexecArg 是 Actions 的接口实现。
func (s AppSource) AddForkexecArg(fieldID, value string) error {
	return s.App.AddForkexecArg(fieldID, value)
}

// RemoveForkexecArg 是 Actions 的接口实现。
func (s AppSource) RemoveForkexecArg(fieldID string, index int) error {
	return s.App.RemoveForkexecArg(fieldID, index)
}

// ListInsert 与 ListRemove 是 Actions 的接口实现。
func (s AppSource) ListInsert(fieldID string, anchor int, item string) error {
	return s.App.ListInsert(fieldID, anchor, item)
}
func (s AppSource) ListRemove(fieldID string, anchor, item int) error {
	return s.App.ListRemove(fieldID, anchor, item)
}

func (s AppSource) Refresh() { s.App.RefreshSnapshot(); s.App.RefreshPending(); s.App.RefreshPlugins() }
