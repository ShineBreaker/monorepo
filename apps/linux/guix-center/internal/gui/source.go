// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"context"
	"fmt"
	"slices"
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
	"github.com/shinebreaker/guix-center/internal/sexp"
	"github.com/shinebreaker/guix-center/locales"
)

// AppSource adapts internal/app to the pages' Source, and carries the
// actions the pages trigger. It reads the app's state on each frame and
// never blocks: anything slow is started by an action and arrives as an
// event.
type AppSource struct {
	App *app.App

	iconCache *packageIcons
	cache     *appSourceCache
}

type appSourceCache struct {
	mu          sync.Mutex
	model       *config.Model
	snap        *guixstate.Snapshot
	idxCount    int
	firstIdx    *channeldb.Index
	installed   map[string]string
	collections []Collection
	collValid   bool
	fields      map[string][]Field
}

func (s AppSource) cacheKey() (m *config.Model, snap *guixstate.Snapshot, idxCount int, firstIdx *channeldb.Index) {
	m = s.App.Model()
	snap = s.App.Snapshot()
	idxs := s.App.Indexes()
	idxCount = len(idxs)
	if idxCount > 0 {
		firstIdx = idxs[0]
	}
	return m, snap, idxCount, firstIdx
}

func (c *appSourceCache) ensureLocked(m *config.Model, snap *guixstate.Snapshot, idxCount int, firstIdx *channeldb.Index) {
	if c.model != m || c.snap != snap || c.idxCount != idxCount || c.firstIdx != firstIdx {
		c.model = m
		c.snap = snap
		c.idxCount = idxCount
		c.firstIdx = firstIdx
		c.installed = nil
		c.collections = nil
		c.collValid = false
		c.fields = nil
	}
}

func (s AppSource) setPost(fn func(func())) {
	if s.iconCache != nil {
		s.iconCache.setPost(fn)
	}
}

// NewAppSource adapts the app state. Icon loads publish through the cache's
// own generation signal, repainting only the icon elements.
func NewAppSource(a *app.App) *AppSource {
	return &AppSource{
		App:       a,
		iconCache: newPackageIcons(ui.NewSignal(0)),
		cache:     &appSourceCache{},
	}
}

func (s AppSource) Overview() Overview {
	var ov Overview
	var locked string
	if m := s.App.Model(); m != nil {
		ov.RepoPath = m.Repo.Root
		locked = guixstate.ChannelRevision(m.LockedChannels, "guix")
		ov.ChannelLocked = short(locked)
	}
	snap := s.App.Snapshot()
	if snap != nil {
		current := guixstate.ChannelRevision(snap.Channels, "guix")
		ov.ChannelCurrent = short(current)
		ov.GuixRevisionDiffers = current != "" && locked != "" && !strings.EqualFold(current, locked)
		if g, ok := snap.CurrentGeneration(guixstate.System); ok {
			ov.SystemNumber, ov.SystemTime, ov.SystemLabel = g.Number, g.Time, g.Label
		}
		if g, ok := snap.CurrentGeneration(guixstate.Home); ok {
			ov.HomeNumber, ov.HomeTime = g.Number, g.Time
		}
		ov.FreeBytes = snap.FreeBytes
	}
	git := s.GitState()
	ov.Uncommitted, ov.RepoBranch = len(git.Entries), git.Branch
	p := s.App.Pending()
	if p.System.Changed() {
		ov.PendingCount++
	}
	if p.Home.Changed() {
		ov.PendingCount++
	}
	for _, j := range s.App.Jobs() {
		ov.Jobs = append(ov.Jobs, RecentJob{Title: j.Title, State: j.State, When: j.StartedAt, Detail: humanJobDetail(j.Progress, j.Lines, j.State)})
	}
	return ov
}

func short(commit string) string {
	if len(commit) > 7 {
		return commit[:7]
	}
	return commit
}

func lastLine(lines []string) string {
	if len(lines) == 0 {
		return ""
	}
	return lines[len(lines)-1]
}

// Snapshots 投影编辑历史链。
func (s AppSource) Snapshots() ([]deploy.Commit, error) {
	return s.App.Snapshots()
}

// RestoreTo 恢复到编辑历史链的一个点。
func (s AppSource) RestoreTo(hash string) error { return s.App.RestoreTo(hash) }

func (s AppSource) History(layer guixstate.Layer) []HistoryRow {
	gens := s.App.Snapshot().GenerationsOf(layer)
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
	declared := map[string]bool{}
	pinned := map[string]bool{}
	locked := map[string]string{}
	var decls []config.Channel
	if m := s.App.Model(); m != nil {
		for _, ch := range m.Channels {
			if ch.Name == "" {
				continue
			}
			declared[ch.Name] = true
			if ch.Node != nil && ch.Node.Find("commit") != nil {
				pinned[ch.Name] = true
			}
			decls = append(decls, ch)
		}
		for _, ch := range m.LockedChannels {
			locked[ch.Name] = short(ch.Commit)
		}
	}
	seen := map[string]bool{}
	var rows []ChannelRow
	if snap != nil {
		for _, ch := range snap.Channels {
			seen[ch.Name] = true
			rows = append(rows, ChannelRow{Name: ch.Name, URL: ch.URL, Branch: ch.Branch, Commit: short(ch.Commit), Locked: locked[ch.Name], Behind: -1, Pinned: pinned[ch.Name], Declared: declared[ch.Name]})
		}
	}
	// 已声明但尚未部署进当前 profile 的频道同样列出：否则新加的频道在
	// 部署前既看得到添加入口却无处可删。
	for _, ch := range decls {
		if seen[ch.Name] {
			continue
		}
		rows = append(rows, ChannelRow{Name: ch.Name, URL: ch.URL, Branch: ch.Branch, Locked: locked[ch.Name], Behind: -1, Pinned: pinned[ch.Name], Declared: true})
	}
	return rows
}

func (s AppSource) GitState() app.GitState {
	state := s.App.GitState()
	// Untracked bundle output is operational. Tracked changes are visible
	// even under tmp/ because a commit includes every staged path.
	state.Entries = slices.DeleteFunc(state.Entries, func(e deploy.GitStatusEntry) bool {
		return e.Untracked && strings.HasPrefix(e.Path, "tmp/")
	})
	return state
}

func (s AppSource) Collections() []Collection {
	m, snap, idxCount, firstIdx := s.cacheKey()
	if m == nil {
		return nil
	}
	if s.cache != nil {
		s.cache.mu.Lock()
		s.cache.ensureLocked(m, snap, idxCount, firstIdx)
		if s.cache.collValid {
			out := slices.Clone(s.cache.collections)
			s.cache.mu.Unlock()
			return out
		}
		s.cache.mu.Unlock()
	}
	installed := s.installedMap(snap)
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
	if s.cache != nil {
		s.cache.mu.Lock()
		s.cache.ensureLocked(m, snap, idxCount, firstIdx)
		s.cache.collections = slices.Clone(out)
		s.cache.collValid = true
		s.cache.mu.Unlock()
	}
	return out
}

func (s AppSource) installedMap(snap *guixstate.Snapshot) map[string]string {
	if s.cache != nil && snap != nil {
		s.cache.mu.Lock()
		if s.cache.snap == snap && s.cache.installed != nil {
			out := s.cache.installed
			s.cache.mu.Unlock()
			return out
		}
		s.cache.mu.Unlock()
	}
	out := installedNames(snap)
	if s.cache != nil && snap != nil {
		s.cache.mu.Lock()
		if s.cache.snap == snap {
			s.cache.installed = out
		}
		s.cache.mu.Unlock()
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
		return residualServiceCount(col) > 0 || len(col.Expressions) > 0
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
	vm := Collection{ID: col.ID, Title: title, Kind: string(col.Kind), File: col.File, Layer: string(col.Layer), Channel: col.Channel, Category: col.Category, Doc: col.Doc, Domain: col.Domain, Define: col.Define, Descriptor: col.Descriptor, InheritedFrom: col.InheritedFrom, Count: len(col.Items) + len(col.Services) + len(col.Pairs) + len(col.FileSystems)}
	for _, expr := range col.Expressions {
		if m == nil {
			break
		}
		f := m.Files[expr.File]
		if f == nil || f.Src == nil {
			continue
		}
		line, _ := f.Src.LineCol(expr.Node.Start)
		vm.Expressions = append(vm.Expressions, sourceExpression{file: expr.File, line: line, text: string(f.Data[expr.Node.Start:expr.Node.End]), collectionID: expr.CollectionID})
	}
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
		toggles := make(map[*sexp.Node]string)
		if m != nil {
			for _, tg := range m.Toggles {
				toggles[tg.Node] = tg.ID
			}
		}
		vm.Groups = groupsOf(col, func(i int) Item {
			n := col.Services[i]
			key := config.ServiceInstanceName(n)
			typeName := config.ServiceTypeName(n)
			display, note := key, ""
			if n.Head() == "service" {
				display = strings.TrimSuffix(key, "-service-type")
			} else {
				note = strings.TrimSuffix(typeName, "-service-type")
			}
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
			return Item{Text: display, Note: note, On: true, ToggleID: toggles[n], Domain: s.domainOf(col, typeName, origin), OriginFile: origin, HasFields: hasFields, Bare: bare}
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
		vm := fieldVM(f)
		vm.Symbols = fieldSymbols(m, f)
		vm.Assets = fieldAssets(m, f)
		s.applyWellKnownFieldOptions(&vm, f)
		out = append(out, vm)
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
	m, snap, idxCount, firstIdx := s.cacheKey()
	if m == nil {
		return nil
	}
	if s.cache != nil {
		s.cache.mu.Lock()
		s.cache.ensureLocked(m, snap, idxCount, firstIdx)
		if s.cache.fields != nil {
			if cached, ok := s.cache.fields[group]; ok {
				out := slices.Clone(cached)
				s.cache.mu.Unlock()
				return out
			}
		}
		s.cache.mu.Unlock()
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
		vm := Field{ID: f.ID, Title: orDefault(f.Title, f.Path[len(f.Path)-1]), Doc: f.Doc, Value: f.Value, Options: f.Options, Kind: string(f.Type), IsSet: true, Append: f.Append, Anchors: anchorsOf(f), Opaque: f.Opaque, Ref: f.Ref, Machine: machineOf(f), MachineRefsInComposite: f.MachineRefsInComposite, Argv: argvOf(f), Symbols: fieldSymbols(m, f), Assets: fieldAssets(m, f)}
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
		s.applyWellKnownFieldOptions(&vm, f)
		out = append(out, vm)
	}
	if s.cache != nil {
		s.cache.mu.Lock()
		s.cache.ensureLocked(m, snap, idxCount, firstIdx)
		if s.cache.fields == nil {
			s.cache.fields = map[string][]Field{}
		}
		s.cache.fields[group] = slices.Clone(out)
		s.cache.mu.Unlock()
	}
	return out
}

// applyWellKnownFieldOptions attaches built-in option lists for well-known
// operating-system fields only when the field has a matching editable shape.
// A customized expression such as (kernel (package …)) stays opaque instead
// of being coerced into a dropdown/autocomplete.
func (s AppSource) applyWellKnownFieldOptions(vm *Field, f config.Field) {
	if len(f.Path) == 0 {
		return
	}
	switch f.Path[len(f.Path)-1] {
	case "kernel":
		if !f.Opaque && f.Type == config.Enum {
			vm.Kind = "enum"
			vm.Options = s.kernelOptions(f.Value)
		}
	case "timezone":
		if !f.Opaque && f.Type == config.String {
			vm.Kind = "enum"
			vm.Options = tzdata.Zones
		}
	case "firmware":
		if !f.Opaque {
			vm.Options = s.firmwareOptions()
		}
	}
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
	inConfig := s.inConfigSet(kind)
	installed := installedNames(s.App.Snapshot())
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
				Name: name, Synopsis: catalog.StripTexinfo(sv.Description), Channel: sv.Channel, Module: sv.Module,
				Category: catalog.CategoryOf(sv.Module), ConfigType: sv.ConfigType, Extension: sv.Extension,
				NeedsConfig: sv.ConfigType != "" && len(sv.Fields) > 0, Added: inConfig[name],
			})
		}
	}
	return out
}

func (s AppSource) InConfig(kind string) map[string]bool { return s.inConfigSet(kind) }

func (s AppSource) inConfigSet(kind string) map[string]bool {
	m := s.App.Model()
	out := map[string]bool{}
	if m == nil {
		return out
	}
	for _, col := range m.Collections {
		if string(col.Kind) != kind {
			continue
		}
		for _, it := range col.Items {
			out[it.Value] = true
		}
		for _, sv := range col.Services {
			if sv.Head() == "service" {
				out[config.ServiceTypeName(sv)] = true
			}
		}
	}
	return out
}

// ItemDoc 是这个条目上方的注释块文本。
func (s AppSource) ItemDoc(collID string, index int) string {
	return s.App.ItemDoc(collID, index)
}

// PackageIcon 是这个包的图标，读取时经缓存代际信号跟踪：加载落地只重绘
// 图标元素本身。没取到（在途或确认没有）为 nil，调用方画通用字形。
func (s AppSource) PackageIcon(name string) ui.ImageSource {
	return s.iconImage(name)
}

// PackageIconOrigin 是图标的来源说明，调试模式的 tooltip 显示它；
// 没有图标或取数在途时为空。读取同样经缓存代际信号跟踪。
func (s AppSource) PackageIconOrigin(name string) string {
	return s.iconOrigin(name)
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
	if p, ok := channeldb.LookupPackage(s.App.Indexes(), name); ok {
		return &PackageInfo{
			Name: p.Name, Version: p.Version, Channel: p.Channel, Module: p.Module,
			Location: p.Location, HomePage: p.HomePage, License: p.License,
			BuildSystem: p.BuildSystem, Inputs: p.Inputs,
			Synopsis:    catalog.StripTexinfo(p.Synopsis),
			Description: catalog.StripTexinfo(p.Description),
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

func (s AppSource) Landing(kind config.Kind, module string) (config.Landing, error) {
	return s.App.Landing(kind, module)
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

// ServiceFields combines this instance's configured fields with the channel
// defaults for a service record. Extensions own their own data shape.
func (s AppSource) ServiceFields(collID string, index int) []Field {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, err := m.Collection(collID)
	if err != nil || index < 0 || index >= len(col.Services) {
		return nil
	}
	entry := col.Services[index]
	var schema *channeldb.Service
	forms := entry.Forms()
	if entry.Head() == "service" && (len(forms) == 2 || (len(forms) == 3 && strings.HasSuffix(forms[2].Head(), "-configuration"))) {
		schema, _ = s.App.LookupServiceSchema(config.ServiceTypeName(entry))
	}
	return schemaFieldList(m, schema, m.ServiceFields(entry), collID, index)
}

func fieldSymbols(m *config.Model, f config.Field) []config.SymbolInfo {
	if m == nil || f.Node == nil || f.File == "" {
		return nil
	}
	return m.SymbolsInNode(f.File, f.Node)
}

func fieldAssets(m *config.Model, f config.Field) []config.AssetRef {
	if m == nil || f.Node == nil || f.File == "" {
		return nil
	}
	return m.ExtractAssets(f.File, f.Node)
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
		Argv: argvOf(f), InheritedFrom: f.InheritedFrom,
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

// schemaFieldList projects a channel service schema onto the page: a field
// written in the configuration wins; every other schema field is shown with
// its default and stays editable, so a bare entry can create the record.
func schemaFieldList(m *config.Model, schema *channeldb.Service, configured []config.Field, collID string, index int) []Field {
	var out []Field
	configuredByName := make(map[string]Field, len(configured))
	for _, f := range configured {
		vm := fieldVM(f)
		vm.Symbols = fieldSymbols(m, f)
		vm.Assets = fieldAssets(m, f)
		vm.ServiceColl, vm.ServiceIndex = collID, index
		vm.ConfigType, vm.FieldName = f.Path[2], f.Path[3]
		out = append(out, vm)
		configuredByName[vm.FieldName] = vm
	}
	if schema == nil {
		return out
	}
	configType := schema.ConfigType
	if configType == "" {
		configType = schema.Name + "-configuration"
	}
	if len(out) > 0 {
		configType = out[0].ConfigType
	}
	var merged []Field
	for _, sf := range schema.Fields {
		if sf.Name == "" || sf.Name == "innert" {
			continue
		}
		doc := oneLine(catalog.StripTexinfo(sf.Doc))
		if f, ok := configuredByName[sf.Name]; ok {
			if f.Doc == "" && doc != "" {
				f.Doc = doc
			}
			merged = append(merged, f)
			delete(configuredByName, sf.Name)
		} else {
			kind := kindOfSchemaField(sf.Type, sf.Default)
			merged = append(merged, Field{Title: sf.Name, FieldName: sf.Name, Doc: doc, Value: displayDefault(sf.Default, kind), Kind: kind, Opaque: sf.Opaque, ServiceColl: collID, ServiceIndex: index, ConfigType: configType})
		}
	}
	for _, f := range out {
		if _, ok := configuredByName[f.FieldName]; ok {
			merged = append(merged, f)
		}
	}
	return merged
}

// ServiceConfig 把模型里的列表形服务配置转成视图：键值对或字符串项
// 按文档顺序排列，跨 append 分片。
func (s AppSource) ServiceConfig(collID string, index int) *ServiceConfig {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, ownerIndex, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil
	}
	cfg := col.ServiceConfig(ownerIndex)
	if cfg == nil {
		return nil
	}
	out := &ServiceConfig{}
	_, out.SchemaKnown = s.App.LookupServiceSchema(config.ServiceTypeName(col.Services[ownerIndex]))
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
	case config.ServiceGuixExt:
		out.Kind = string(config.ServiceGuixExt)
		out.GuixExt = cfg.GuixExt
	case config.ServiceShepherdTimer:
		out.Kind = string(config.ServiceShepherdTimer)
		out.Timers = cfg.Timers
	case config.ServiceHosts:
		out.Kind = string(config.ServiceHosts)
		out.Hosts = cfg.Hosts
	case config.ServiceProfilePkgs:
		out.Kind = string(config.ServiceProfilePkgs)
		for i, item := range cfg.Items {
			out.Entries = append(out.Entries, ServiceConfigEntry{Value: item.Value, Kind: alistValueKind(item.Node), Index: i})
		}
	case config.ServiceUdevRules:
		out.Kind = string(config.ServiceUdevRules)
		out.UdevRule = cfg.UdevRule
	case config.ServiceSpecialFile:
		out.Kind = string(config.ServiceSpecialFile)
		out.SpecialFile = cfg.SpecialFile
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
		out = append(out, JobLine{
			ID:       j.ID,
			Title:    j.Title,
			State:    j.State,
			Detail:   humanJobDetail(j.Progress, j.Lines, j.State),
			Lines:    j.Lines,
			LinesSeq: j.LinesSeq,
			Tree:     j.Tree,
			Progress: j.Progress,
			LogPath:  j.LogPath,
		})
	}
	return out
}

func (s AppSource) Cancel(id string) { s.App.Cancel(id) }

func (s AppSource) UpdateSettings(edit func(app.Settings) app.Settings) error {
	return s.App.UpdateSettings(edit)
}

func (s AppSource) UpdateSettingsAsync(edit func(app.Settings) app.Settings, onErr func(error)) {
	s.App.UpdateSettingsAsync(edit, onErr)
}

func (s AppSource) PendingSem() app.PendingSem { return s.App.PendingSem() }

func (s AppSource) RemoveItems(targets []app.ItemTarget) error { return s.App.RemoveItems(targets) }

func (s AppSource) LastWriteUndoHash() string { return s.App.LastWriteUndoHash() }

func (s AppSource) Settings() app.Settings { return s.App.Settings() }

// Stats 是调试页的模型统计。实现调试接口。
func (s AppSource) Stats() string {
	m := s.App.Model()
	if m == nil {
		return "模型未加载"
	}
	return fmt.Sprintf("文件 %d · 字段 %d · 开关 %d · 导入 %d", len(m.Files), len(m.Fields), len(m.Toggles), len(m.Imports))
}

func (s AppSource) Pending() deploy.Pending { return s.App.Pending() }

func (s AppSource) Files() []string                            { return s.App.SourceFiles() }
func (s AppSource) File(path string) (string, []string, error) { return s.App.SourceFile(path) }
func (s AppSource) FileLocations(path string) (string, []config.DefineLocation, error) {
	return s.App.SourceFileLocations(path)
}
func (s AppSource) LocateDefine(name string) (config.DefineLocation, bool) {
	return s.App.LocateDefine(name)
}
func (s AppSource) LocateCollection(collID string) (config.DefineLocation, bool) {
	return s.App.LocateCollection(collID)
}
func (s AppSource) LocateField(fieldID string) (config.DefineLocation, bool) {
	return s.App.LocateField(fieldID)
}
func (s AppSource) RefreshFiles() { s.App.RefreshFiles() }

// ---- actions ----

var _ Actions = AppSource{}
var _ PrivilegedAsk = AppSource{}
var _ CodeLocator = AppSource{}
var _ AdvancedSource = AppSource{}

func (s AppSource) PasswordRequest() *app.PasswordRequest              { return s.App.PasswordRequest() }
func (s AppSource) AnswerPassword(req *app.PasswordRequest, pw string) { s.App.AnswerPassword(req, pw) }

// Apply runs the whole pipeline as one job.
func (s AppSource) Apply() (string, error)     { return s.App.Apply() }
func (s AppSource) ApplyHome() (string, error) { return s.App.RunStep(deploy.Home) }
func (s AppSource) Commit(root, message string) (string, error) {
	return s.App.GitCommit(root, message)
}
func (s AppSource) GitChangeTexts(root string, e deploy.GitStatusEntry, staged bool) (deploy.Comparison, error) {
	return s.App.GitChangeTexts(root, e, staged)
}
func (s AppSource) GitSetStaged(root string, e deploy.GitStatusEntry, staged bool) error {
	return s.App.GitSetStaged(root, e, staged)
}
func (s AppSource) GitStageAll(root string) error   { return s.App.GitStageAll(root) }
func (s AppSource) GitUnstageAll(root string) error { return s.App.GitUnstageAll(root) }
func (s AppSource) GitStashPush(root string) error  { return s.App.GitStashPush(root) }
func (s AppSource) GitStashPop(root string) error   { return s.App.GitStashPop(root) }
func (s AppSource) Discard(root string, e deploy.GitStatusEntry, expected string) error {
	return s.App.GitDiscard(root, e, expected)
}
func (s AppSource) CompareGenerations(layer guixstate.Layer, from, to int) (deploy.Comparison, error) {
	return s.App.CompareGenerations(layer, from, to)
}
func (s AppSource) PrepareRollBack(layer guixstate.Layer, to int) (app.PreparedJob, error) {
	return s.App.PrepareRollBack(layer, to)
}
func (s AppSource) GC() (string, error) { return s.App.CollectGarbage("") }
func (s AppSource) Prune() (string, error) {
	return s.App.DeleteGenerations(guixstate.System, 30*24*time.Hour)
}
func (s AppSource) LocateUpdate() (string, error)                { return s.App.LocateUpdate() }
func (s AppSource) PullChannels(names ...string) (string, error) { return s.App.PullChannels(names...) }
func (s AppSource) LockChannels() error                          { return s.App.LockChannels() }
func (s AppSource) RefreshIndexesJob() (string, error)           { return s.App.RefreshIndexesJob() }
func (s AppSource) IndexesBuilding() bool                        { return s.App.IndexesBuilding() }
func (s AppSource) FindChannels(query string) ([]catalog.Channel, error) {
	return s.App.FindChannels(context.Background(), query)
}

// SearchOnline 查在线目录并摊平成 CatalogResult：命中不承诺本地有定义，
// 调用方按 Online 与 HasChannel 决定添加前要不要先订阅频道。
func (s AppSource) SearchOnline(kind, query string) ([]CatalogResult, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	var out []CatalogResult
	switch kind {
	case "services":
		page, err := s.App.SearchServicesOnline(ctx, query)
		if err != nil {
			return nil, err
		}
		for _, sv := range page {
			out = append(out, CatalogResult{
				Name: sv.Name + "-service-type", Synopsis: catalog.StripTexinfo(sv.Description),
				Channel: catalog.ChannelOf(sv.Module), Module: sv.Module,
				Category: catalog.CategoryOf(sv.Module), Online: true,
			})
		}
	default:
		page, err := s.App.SearchPackagesOnline(ctx, query)
		if err != nil {
			return nil, err
		}
		for _, p := range page {
			out = append(out, CatalogResult{
				Name: p.Name, Version: p.Version, Synopsis: catalog.StripTexinfo(p.Synopsis),
				Channel: p.Channel, Module: p.Module, Category: catalog.CategoryOf(p.Module),
				Online: true,
			})
		}
	}
	return out, nil
}

// ChannelSnippet 经在线目录按名字找频道的订阅片段，找不到返回错误。
func (s AppSource) ChannelSnippet(name string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.App.ChannelSnippet(ctx, name)
}

func (s AppSource) HasChannel(name string) bool {
	m := s.App.Model()
	return m != nil && m.HasChannel(name)

}
func (s AppSource) AddCatalogItem(kind config.Kind, to config.LandingOption, r CatalogResult) error {
	if kind == config.Services && r.ConfigType != "" && to.CollectionID != "" {
		return s.App.AddServiceWithConfigType(to.CollectionID, r.Module, r.Name, r.ConfigType, r.NeedsConfig)
	}
	return s.App.AddCatalogItem(kind, to, r.Module, r.Name, r.NeedsConfig)
}
func (s AppSource) AddChannel(snippet string) error     { return s.App.AddChannel(snippet) }
func (s AppSource) RemoveChannel(name string) error     { return s.App.RemoveChannel(name) }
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

func (s AppSource) Refresh() {
	s.App.RefreshSnapshot()
	s.App.RefreshPlugins()
	s.App.GitStatus()
}

// ---- AdvancedSource (M1-M4) ----

func (s AppSource) RepoFiles() []string { return s.App.RepoFiles() }

func (s AppSource) ReadRepoFile(relPath string) (app.RepoFileContent, error) {
	return s.App.ReadRepoFile(relPath)
}

func (s AppSource) WriteRepoFile(relPath string, data []byte, expectedSHA [32]byte, opts app.WriteFileOptions) error {
	return s.App.WriteRepoFile(relPath, data, expectedSHA, opts)
}

func (s AppSource) LookupSymbol(file, name string) (config.SymbolInfo, bool) {
	m := s.App.Model()
	if m == nil {
		return config.SymbolInfo{}, false
	}
	return m.LookupSymbol(file, name)
}

func (s AppSource) SymbolReferences(name string) []config.SymbolRef {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	return m.SymbolReferences(name)
}

func (s AppSource) ReplaceLocalBinding(file string, start, end int, text string) error {
	return s.App.ReplaceLocalBinding(file, start, end, text)
}

func (s AppSource) ServiceEntrySource(collID string, index int) string {
	m := s.App.Model()
	if m == nil {
		return ""
	}
	src, err := m.ServiceEntrySource(collID, index)
	if err != nil {
		return ""
	}
	return src
}

func (s AppSource) ReplaceServiceEntrySnippet(collID string, index int, text string) error {
	return s.App.ReplaceServiceEntrySnippet(collID, index, text)
}

func (s AppSource) ServiceAssets(collID string, index int) []config.AssetRef {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	return m.ServiceAssets(collID, index)
}

func (s AppSource) ServiceSymbols(collID string, index int) []config.SymbolInfo {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, ownerIdx, err := m.ServiceOwner(collID, index)
	if err != nil || ownerIdx < 0 || ownerIdx >= len(col.Services) {
		return nil
	}
	file := col.File
	if ownerIdx < len(col.ServiceFiles) && col.ServiceFiles[ownerIdx] != "" {
		file = col.ServiceFiles[ownerIdx]
	}
	return m.SymbolsInNode(file, col.Services[ownerIdx])
}

func (s AppSource) ModifyClauseSymbols(collID string, clause int) []config.SymbolInfo {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	col, err := m.Collection(collID)
	if err != nil || col.Modify == nil || clause < 0 || clause >= len(col.Modify.Clauses) {
		return nil
	}
	return m.SymbolsInNode(col.File, col.Modify.Clauses[clause].Node)
}

func (s AppSource) SetPlainFileContent(file string, nodeStart, nodeEnd int, content string) error {
	return s.App.SetPlainFileContent(file, nodeStart, nodeEnd, content)
}

func (s AppSource) AddServiceConfigString(collID string, index int, value string) error {
	return s.App.AddServiceConfigString(collID, index, value)
}

func (s AppSource) RemoveServiceConfigString(collID string, index, item int) error {
	return s.App.RemoveServiceConfigString(collID, index, item)
}

func (s AppSource) AddServiceHost(collID string, index int, ip, canonical string, aliases []string) error {
	return s.App.AddServiceHost(collID, index, ip, canonical, aliases)
}

func (s AppSource) RemoveServiceHost(collID string, index, hostIndex int) error {
	return s.App.RemoveServiceHost(collID, index, hostIndex)
}

func (s AppSource) AddGuixSubstituteURL(collID string, index int, url string) error {
	return s.App.AddGuixSubstituteURL(collID, index, url)
}

func (s AppSource) RemoveGuixSubstituteURL(collID string, index, urlIndex int) error {
	return s.App.RemoveGuixSubstituteURL(collID, index, urlIndex)
}

func (s AppSource) SetSpecialFilePath(collID string, index int, path string) error {
	return s.App.SetSpecialFilePath(collID, index, path)
}

func (s AppSource) AddShepherdServiceRecord(collID string, index int, provision string) error {
	return s.App.AddShepherdServiceRecord(collID, index, provision)
}

var coreGuixSymbolModules = map[string]string{
	"service":                                   "gnu services",
	"simple-service":                            "gnu services",
	"modify-services":                           "gnu services",
	"etc-service-type":                          "gnu services",
	"activation-service-type":                   "gnu services",
	"special-files-service-type":                "gnu services",
	"profile-service-type":                      "gnu services",
	"shepherd-service":                          "gnu services shepherd",
	"shepherd-timer":                            "gnu services shepherd",
	"shepherd-root-service-type":                "gnu services shepherd",
	"guix-service-type":                         "gnu services base",
	"guix-extension":                            "gnu services base",
	"hosts-service-type":                        "gnu services base",
	"host":                                      "gnu services base",
	"udev-service-type":                         "gnu services base",
	"udev-rules-service":                        "gnu services base",
	"udev-rule":                                 "gnu services base",
	"extra-special-file":                        "gnu services",
	"sysctl-service-type":                       "gnu services sysctl",
	"kernel-module-loader-service-type":         "gnu services linux",
	"home-files-service-type":                   "gnu home services",
	"home-xdg-configuration-files-service-type": "gnu home services",
	"home-environment-variables-service-type":   "gnu home services",
	"home-activation-service-type":              "gnu home services",
	"home-profile-service-type":                 "gnu home services",
	"home-shepherd-service-type":                "gnu home services shepherd",
	"local-file":                                "guix gexp",
	"plain-file":                                "guix gexp",
	"program-file":                              "guix gexp",
	"computed-file":                             "guix gexp",
	"mixed-text-file":                           "guix gexp",
	"file-append":                               "guix gexp",
	"with-imported-modules":                     "guix gexp",
	"specifications->packages":                  "gnu packages",
	"specification->package":                    "gnu packages",
}

func (s AppSource) SuggestMissingImports(file, snippet string) []string {
	m := s.App.Model()
	if m == nil || file == "" {
		return nil
	}
	imported := map[string]bool{}
	for _, imp := range m.Imports {
		if imp.File == file {
			imported[strings.Join(imp.Module, " ")] = true
		}
	}
	seen := map[string]bool{}
	var missing []string
	addMod := func(mod string) {
		if mod == "" || imported[mod] || seen[mod] {
			return
		}
		seen[mod] = true
		missing = append(missing, mod)
	}
	indexes := s.App.Indexes()
	for _, sym := range config.FreeSymbols(snippet) {
		if _, ok := m.LookupSymbol(file, sym); ok {
			continue
		}
		if mod, ok := coreGuixSymbolModules[sym]; ok {
			addMod(mod)
			continue
		}
		if svc, ok := channeldb.LookupService(indexes, sym); ok && svc.Module != "" {
			addMod(svc.Module)
		}
	}
	return missing
}

func (s AppSource) EnsureFileModules(file string, modules []string) error {
	return s.App.EnsureFileModules(file, modules)
}

func (s AppSource) PlanSimpleService(collID string, spec config.SimpleServiceSpec) (config.SimpleServicePlan, error) {
	return s.App.PlanSimpleService(collID, spec)
}

func (s AppSource) ApplySimpleService(collID string, spec config.SimpleServiceSpec) (string, error) {
	return s.App.ApplySimpleService(collID, spec)
}

func (s AppSource) SectionScripts(id string) []config.DescriptorScript {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	for _, mod := range m.Modules {
		if mod.ID == id {
			return slices.Clone(mod.Scripts)
		}
	}
	return nil
}

func (s AppSource) SectionSecrets(id string) []config.DescriptorSecret {
	m := s.App.Model()
	if m == nil {
		return nil
	}
	for _, mod := range m.Modules {
		if mod.ID == id {
			return slices.Clone(mod.Secrets)
		}
	}
	return nil
}

func (s AppSource) Hosts() []config.RepoHost { return s.App.Hosts() }
func (s AppSource) ActiveHost() string       { return s.App.ActiveHost() }
func (s AppSource) SelectHost(name string) error {
	return s.App.SelectHost(name)
}
func (s AppSource) EmbeddedHome() bool {
	m := s.App.Model()
	return m != nil && m.EmbeddedHome
}
func (s AppSource) OverrideInheritedField(fieldID, value string) error {
	return s.App.OverrideInheritedField(fieldID, value)
}
