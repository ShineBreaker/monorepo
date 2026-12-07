// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"slices"
	"sort"
	"strconv"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/plugin"
	"github.com/shinebreaker/guix-center/locales"
)

// TODO(mygo 1.0): ui.ListState is gone: List takes items, a key and a row function; selection is a *ui.Signal[K] or a *ui.Set[K]
// configState 的字段分类见 PLAN-migration.md P1：输入草稿与对话框
// 开关是 *ui.Signal；成簇数据是普通字段，改后 touch()；行级编辑态
// 留在行外 map 里（key 稳定，ui.For 行重建不丢）。ui.ListState 与
// ui.GridState 在 1.0 已删除：列表数据即切片，选择是 *ui.Set。
type configState struct {
	rev             *ui.Signal[int]
	softwareQuery   *ui.Signal[string]
	serviceQuery    *ui.Signal[string]
	softwareFocus   string // the collection a search result will be added to, "" for the suggestion
	serviceFocus    string
	fileQuery       *ui.Signal[string]
	fileSelected    *ui.Set[string] // 文件页清单的选中路径
	code            *editor.State
	codePath        string
	fileRepo        string
	fileRevision    uint64
	fileDefines     []string
	fileDefine      string
	landingOpen     *ui.Signal[bool]
	landingChoices  []string
	landingPick     string
	pendingDiscard  bool
	expandedService string
	showAllInputs   bool
	listInputs      map[string]string
	schemeDrafts    map[string]*schemeDraft
	docEditing      map[string]bool
	docFresh        map[string]bool // 刚进入编辑的文档行：第一帧交焦点并把光标放末尾
	snippetOpen     *ui.Signal[bool]
	snippetColl     string
	renameOpen      *ui.Signal[bool]
	renameOld       string
	renameNew       string
	snippetField    string
	snippetSvcColl  string
	snippetSvcIndex int
	snippetSvcPair  int
	snippetTitle    string
	snippetText     string
	snippetErr      string
	snippetEd       *editor.State            // 片段对话框的编辑器，打开时懒构造，关闭即弃
	previews        map[string]*editor.State // 集合原文预览，键是集合 ID
	previewRaw      map[string]string        // 预览对应的原文，变了重建
	serviceErr      string
	detailPackage   string
	detailOpen      *ui.Signal[bool]
	domainFold      map[string]bool
	selected        *ui.Signal[map[string]bool]
	classifyTarget  *ui.Signal[string]
	registerOpen    *ui.Signal[bool]
	registerModule  string
	registerTitles  map[string]string
	registerDomains map[string]string
	registerColls   []string
	registerErr     string
	actionErr       *ui.Signal[string]
	newRepoPath     string
	newDefineName   *ui.Signal[string]
	selectionErr    string
	itemDocKey      string // 正在编辑注释的条目键（colID#i#index），"" 表示无
	itemDocDraft    *ui.Signal[string]
	itemDocOpen     *ui.Signal[bool]
	itemDocErr      string
}

func defaultConfigState() configState {
	return configState{
		rev:            ui.NewSignal(0),
		softwareQuery:  ui.NewSignal(""),
		serviceQuery:   ui.NewSignal(""),
		fileQuery:      ui.NewSignal(""),
		fileSelected:   ui.NewSet[string](),
		landingOpen:    ui.NewSignal(false),
		snippetOpen:    ui.NewSignal(false),
		renameOpen:     ui.NewSignal(false),
		detailOpen:     ui.NewSignal(false),
		selected:       ui.NewSignalFunc(map[string]bool{}, nil),
		classifyTarget: ui.NewSignal(""),
		registerOpen:   ui.NewSignal(false),
		actionErr:      ui.NewSignal(""),
		newDefineName:  ui.NewSignal(""),
		itemDocDraft:   ui.NewSignal(""),
		itemDocOpen:    ui.NewSignal(false),
	}
}

// touch 发布数据字段的变化，见 PLAN-migration.md P1。
func (st *configState) touch() {
	if st.rev != nil {
		st.rev.Update(func(n int) int { return n + 1 })
	}
}}
}

// openSnippet opens the writable source dialog on a collection's define.
func (s *Shell) openSnippet(collID, title string) {
	s.config.snippetColl = collID
	s.config.snippetField = ""
	s.config.snippetSvcColl = ""
	s.config.snippetTitle = title
	s.config.snippetEd = nil
	s.config.snippetText = s.src.SourceSnippet(collID)
	s.config.snippetErr = ""
	s.config.snippetOpen = true
}

// pageSoftware: the catalog search on top, the package collections below.
func (s *Shell) pageSoftware() {
	results := s.src.Search("packages", s.config.softwareQuery)
	collections := s.src.Collections()
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card(locales.GetApps(), locales.GetAppsHint(), func() {
				// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep s.config.softwareQuery in a *ui.Signal and pass it
				ui.TextInput(&s.config.softwareQuery).Style(style.Width(style.Fill))
				if s.config.softwareQuery == "" {
					desc(locales.GetAppsEmpty())
				}
				// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				for _, r := range results {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(10, 0, 10, 0)).Children(func() {
						ui.Column().Style(style.Grow(1), style.Gap(2)).Children(func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
								ui.Text(r.Name).Style(style.FontWeight(style.Bold))
								ui.Text(r.Version).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
								chip(r.Channel, "")
								if r.Category != "" {
									ui.Text(r.Category).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
								}
							})
							ui.Text(r.Synopsis).Style(style.FontSize(13))
						})
						// 右侧状态区独立成列，避免与相邻行挤压重叠。
						ui.Column().Style(style.Align(style.End), style.Gap(6)).Children(func() {
							if r.Added {
								chip(locales.CatalogAdded(), "ok")
							} else {
								if r.Installed {
									chip(locales.CatalogInstalled(), "")
								}
								filledButton(locales.ActionAdd()).OnClick(func() {
									s.addFromCatalog("packages", r)
								})
							}
						})
					})
					ui.Divider()
				}
			})
			sectionTitle(locales.SectionCollections())
			if len(collections) == 0 {
				card("", "", func() { desc(locales.NoCollections()) })
			}
			for _, col := range collections {
				if col.Kind != "packages" {
					continue
				}
				s.collectionCard(col, "packages")
			}
			ui.Column().Style(style.Height(20))
		})
	})
}

// pageServices: service collections as switchable rows, plus the catalog.
func (s *Shell) pageServices() {
	results := s.src.Search("services", s.config.serviceQuery)
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card(locales.AddService(), locales.AddServiceHint(), func() {
				// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep s.config.serviceQuery in a *ui.Signal and pass it
				ui.TextInput(&s.config.serviceQuery).Style(style.Width(style.Fill))
				// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				for _, r := range results {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(6, 0, 6, 0)).Children(func() {
						ui.Column().Style(style.Grow(1), style.Gap(2)).Children(func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
								ui.Text(r.Name).Style(style.FontWeight(style.Bold))
								chip(r.Channel, "")
								if r.NeedsConfig {
									chip(locales.ServiceNeedsConfig(), "warn")
								}
							})
							ui.Text(r.Synopsis).Style(style.FontSize(13))
						})
						// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
						if r.Added {
							chip(locales.CatalogAdded(), "ok")
						} else if filledButton(locales.ActionAdd()).Clicked() {
							s.addFromCatalog("services", r)
						}
					})
					ui.Divider()
				}
			})
			for _, col := range s.src.Collections() {
				if col.Kind != "services" && col.Modify == nil {
					continue
				}
				s.collectionCard(col, "services")
			}
			ui.Column().Style(style.Height(20))
		})
	})
	// 选中期间悬浮批量条盖在内容上方：不在文档流里占位，滚动时始终
	// 钉在窗口底部中央。
	if len(s.config.selected) > 0 {
		s.selectionOverlay()
	}
}

// openRegisterDialog collects the distinct collections the selection
// covers and seeds their registration rows. Already-registered and
// non-registrable collections are dropped here; an empty remainder is
// reported in the bar instead of opening an empty dialog.
func (s *Shell) openRegisterDialog() {
	seen := map[string]bool{}
	var colls []string
	for _, col := range s.src.Collections() {
		if col.Define == "" || col.Descriptor != "" {
			continue
		}
		prefix := col.ID + "#"
		for key := range s.config.selected {
			if len(key) > len(prefix) && key[:len(prefix)] == prefix && !seen[col.ID] {
				seen[col.ID] = true
				colls = append(colls, col.ID)
			}
		}
	}
	if len(colls) == 0 {
		s.config.selectionErr = locales.BatchRegisterEmpty()
		return
	}
	s.config.registerColls = colls
	s.config.registerTitles = map[string]string{}
	s.config.registerDomains = map[string]string{}
	for _, id := range colls {
		for _, col := range s.src.Collections() {
			if col.ID == id {
				s.config.registerTitles[id] = col.Title
				break
			}
		}
	}
	s.config.registerModule = ""
	s.config.registerErr = ""
	s.config.registerOpen = true
}

// registerTargets lists the manuals a collection can register into.
func (s *Shell) registerTargets() []string {
	out := []string{""}
	if sec, ok := s.src.(Sectioned); ok {
		for _, sect := range sec.Sections() {
			out = append(out, sect.ID)
		}
	}
	return out
}

// registerSelected writes every row into the chosen manual.
func (s *Shell) registerSelected() {
	a := s.act()
	if a == nil {
		s.config.registerErr = locales.DomainSelectError()
		return
	}
	if s.config.registerModule == "" {
		s.config.registerErr = locales.BatchRegisterPickModule()
		return
	}
	regs := make([]config.Registration, 0, len(s.config.registerColls))
	for _, id := range s.config.registerColls {
		regs = append(regs, config.Registration{
			CollectionID: id,
			ModuleID:     s.config.registerModule,
			Title:        strings.TrimSpace(s.config.registerTitles[id]),
			Domain:       s.config.registerDomains[id],
		})
	}
	if err := a.RegisterCollections(regs); err != nil {
		s.config.registerErr = err.Error()
		return
	}
	s.config.registerErr = ""
	s.config.registerOpen = false
	s.config.selected = map[string]bool{}
}

// selectionOverlay 是服务勾选期间的悬浮批量条：窗口底部居中、带阴影、
// 盖在页面内容之上，滚动不随内容移动。底层容器 PassThrough，不拦截
// 卡片区域的点击；条本身照常接收输入。
func (s *Shell) selectionOverlay() {
	p := paletteOf()
	count := len(s.config.selected)
	ui.Overlay(func() {
		ui.Row().Style(style.Position(style.Absolute), style.Left(0), style.Top(0), style.Right(0), style.Bottom(0), style.Justify(style.Center), style.Align(style.End), style.Padding(0, 0, 16, 0)).PassThrough(true).Children(func() {
			// TODO(mygo 1.0): .Background(p.SurfaceContainerHigh) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Background(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
			// TODO(mygo 1.0): .Border(p.OutlineVariant) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Border(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
			ui.Box().Style(style.Padding(10), style.Radius(cardRadius), style.Background(p.SurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(p.OutlineVariant), style.Shadow(style.BoxShadow{X: 0, Y: 6, Blur: 20, Spread: 0, Color: style.RGBA(0, 0, 0, 0.25)})).Children(func() {
				ui.Column().Style(style.Gap(6)).Children(func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(locales.BatchSelectedHint(itoa(count))).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						ui.Row().Style(style.Grow(1))
						dangerTextButton(locales.BatchRemove(itoa(count))).OnClick(func() {
							s.removeSelected()
						})
						// TODO(mygo 1.0): this handler changes s.config.selected, s.config.selectionErr, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
						textButton(locales.ActionCancel()).OnClick(func() {
							s.config.selected = map[string]bool{}
							s.config.selectionErr = ""
						})
					})
					// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
					if s.config.selectionErr != "" {
						ui.Text(locales.DomainSelectError()+s.config.selectionErr).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
					}
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(locales.BatchRegisterHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						ui.Row().Style(style.Grow(1))
						textButton(locales.BatchRegister()).OnClick(func() {
							s.openRegisterDialog()
						})
					})
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(locales.BatchClassifyLabel()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						targets := s.classifyTargets()
						// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep s.config.classifyTarget in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.Select(&s.config.classifyTarget, targets).Changed() {
						}
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if strings.HasSuffix(s.config.classifyTarget, locales.BatchClassifyNew()) {
							// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep s.config.newDefineName in a *ui.Signal and pass it
							ui.TextInput(&s.config.newDefineName).Placeholder(locales.BatchClassifyPrompt()).Style(style.Width(220))
						}
						filledButton(locales.BatchClassifyGo()).Disabled(s.config.classifyTarget == "").OnClick(func() {
							s.classifySelected()
						})
					})
				})
			})
		})
	})
}

// classifyTargets lists the classification destinations as "文件 › define"
// pairs of the layers present in the current selection, plus one creation
// entry per layer. The value is stored back in config.classifyTarget.
func (s *Shell) classifyTargets() []string {
	layers := map[string]bool{}
	for key := range s.config.selected {
		for _, col := range s.src.Collections() {
			if col.Kind != "services" {
				continue
			}
			prefix := col.ID + "#"
			if len(key) > len(prefix) && key[:len(prefix)] == prefix {
				layers[col.Layer] = true
			}
		}
	}
	out := []string{""}
	seen := map[string]bool{}
	for _, col := range s.src.Collections() {
		if col.Kind != "services" || col.Define == "" {
			continue
		}
		// 装配根与未归类环境集合不是分类落点。
		if strings.HasPrefix(col.ID, "config.scm#") || strings.HasPrefix(col.ID, "home.scm#") {
			continue
		}
		if len(layers) > 0 && !layers[col.Layer] {
			continue
		}
		file := col.ID
		if idx := strings.Index(col.ID, "#"); idx >= 0 {
			file = col.ID[:idx]
		}
		label := file + " › " + col.Define
		if seen[label] {
			continue
		}
		seen[label] = true
		out = append(out, label)
	}
	for layer := range layers {
		file := "lib/system/services.scm"
		if layer == "home" {
			file = "lib/home/services.scm"
		}
		out = append(out, file+" › "+locales.BatchClassifyNew())
	}
	return out
}

// classifySelected moves every checked service into the target the batch
// bar's selector names: an existing collection's define, or a new define
// created in the layer's services file.
func (s *Shell) classifySelected() {
	target := s.config.classifyTarget
	if target == "" {
		return
	}
	refs := make(map[string][]config.ServiceRef)
	for _, col := range s.src.Collections() {
		for _, group := range col.Groups {
			for _, item := range group.Items {
				if !s.config.selected[col.ID+"#"+itoa(item.Index)] {
					continue
				}
				refs[col.Layer] = append(refs[col.Layer], config.ServiceRef{CollectionID: col.ID, Index: item.Index})
			}
		}
	}
	if len(refs) == 0 {
		s.config.selectionErr = locales.DomainSelectEmpty()
		return
	}
	a := s.act()
	if a == nil {
		s.config.selectionErr = locales.DomainSelectError()
		return
	}
	// 目标串形如「lib/system/networking.scm › %system-network-services」。
	idx := strings.LastIndex(target, " › ")
	if idx < 0 {
		s.config.selectionErr = locales.DomainSelectError() + target
		return
	}
	file, define := target[:idx], target[idx+3:]
	if define == locales.BatchClassifyNew() {
		define = strings.TrimSpace(s.config.newDefineName)
		if define == "" {
			s.config.selectionErr = locales.BatchClassifyPrompt()
			return
		}
	}
	for layer, items := range refs {
		// 新建目标按层各建一个 define：system 层与 home 层分文件。
		df := define
		f := file
		if strings.HasSuffix(target, locales.BatchClassifyNew()) {
			f = "lib/system/services.scm"
			if layer == "home" {
				f = "lib/home/services.scm"
				df = strings.Replace(define, "%system-", "%home-", 1)
			}
		}
		if err := a.MoveServices(items, f, df); err != nil {
			s.config.selectionErr = locales.DomainSelectError() + err.Error()
			return
		}
	}
	s.config.selected = map[string]bool{}
	s.config.selectionErr = ""
	s.config.classifyTarget = ""
}

// removeSelected deletes every checked service entry, highest index first
// inside each collection so earlier removals do not shift later ones.
func (s *Shell) removeSelected() {
	type hit struct {
		coll  string
		index int
	}
	byColl := map[string][]int{}
	for _, col := range s.src.Collections() {
		for _, group := range col.Groups {
			for _, item := range group.Items {
				if s.config.selected[col.ID+"#"+itoa(item.Index)] {
					byColl[col.ID] = append(byColl[col.ID], item.Index)
				}
			}
		}
	}
	if len(byColl) == 0 {
		return
	}
	a := s.act()
	if a == nil {
		s.config.selectionErr = locales.DomainSelectError()
		return
	}
	for coll, indexes := range byColl {
		sort.Sort(sort.Reverse(sort.IntSlice(indexes)))
		for _, i := range indexes {
			if err := a.RemoveItem(coll, i); err != nil {
				s.config.selectionErr = locales.DomainSelectError() + err.Error()
				return
			}
		}
	}
	s.config.selected = map[string]bool{}
	s.config.selectionErr = ""
}

// serviceDomainTarget is the file and define a domain classification moves
// services into for a layer.
func serviceDomainTarget(layer, domain string) (string, string, bool) {
	switch layer {
	case "system":
		switch domain {
		case "network":
			return "lib/system/networking.scm", "%system-network-services", true
		case "desktop":
			return "lib/system/desktop.scm", "%system-desktop-services", true
		}
	case "home":
		switch domain {
		case "network":
			return "lib/home/services.scm", "%home-network-services", true
		case "desktop":
			return "lib/home/desktop.scm", "%home-desktop-services", true
		}
	}
	return "", "", false
}

// serviceDomainPage maps a service domain to the config page that owns
// its entries: the sidebar route and label. ok is false for the
// unclassified domain and for values outside the three supported
// domains, so their entries stay in the service overview instead of
// being folded behind a link that has no page to show them.
func serviceDomainPage(domain string) (path, label string, ok bool) {
	switch domain {
	case "system":
		return "/config/system", locales.NavSystem(), true
	case "network":
		return "/config/network", locales.NavNetwork(), true
	case "desktop":
		return "/config/desktop", locales.NavDesktop(), true
	}
	return "", "", false
}

// domainLabel names a domain for a chip or a jump button.
func domainLabel(domain string) string {
	if _, label, ok := serviceDomainPage(domain); ok {
		return label
	}
	return domain
}

// collectionCard draws one collection: groups of items with remove or a
// switch, and the layer badge. 文档契约：define 上方的 ;; 注释块至多两行，
// 第一行是标题，第二行是正文；标题与正文在卡片头部行内编辑
// （EditableText），写回注释块本身。
func (s *Shell) collectionCard(col Collection, kind string) {
	p := paletteOf()
	// 文档行拆分：首行标题、其余行全部算正文。两行契约由写路径保证；
	// 尚未规范化的多行文档原样展示，不错误截断。
	docTitle, docBody := col.Doc, ""
	if idx := strings.IndexByte(col.Doc, '\n'); idx >= 0 {
		docTitle = strings.TrimSpace(col.Doc[:idx])
		docBody = strings.TrimSpace(col.Doc[idx+1:])
	}
	editable := col.Define != ""
	// TODO(mygo 1.0): .Background(p.SurfaceContainer) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Background(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
	// TODO(mygo 1.0): .Border(p.OutlineVariant) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Border(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
	box := ui.Column().Style(style.Width(style.Fill), style.Background(p.SurfaceContainer), style.BorderWidth(1), style.BorderColor(p.OutlineVariant), style.Radius(cardRadius))
	box.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Padding(16, 16, 4, 16), style.Align(style.Start)).Children(func() {
			ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
				s.docLine(col.ID, true, editable, col.Title, docTitle, 15, true)
				s.docLine(col.ID, false, editable, "", docBody, 12, false)
			})
		})
		ui.Column().Style(style.Width(style.Fill), style.Padding(cardPadding, cardPadding, cardPadding, cardPadding)).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
				if col.Layer != "" {
					chip(locales.LayerName(col.Layer), "")
				}
				// ICU select 的臂名不许连字符：file-systems/modify-services
				// 这类复合 Kind 归一化成连写再查。
				chip(locales.KindName(strings.ReplaceAll(col.Kind, "-", "")), "")
				if col.Channel != "" {
					ui.Text(col.Channel+"/"+col.Category).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				}
				ui.Row().Style(style.Grow(1))
				if col.Kind == "services" || col.Kind == "packages" {
					s.sortMenuButton(col)
				}
				textButton(locales.ActionViewSnippet()).OnClick(func() {
					s.openSnippet(col.ID, col.Title)
				})
			})
			switch {
			case col.Kind == "packages":
				s.packageGrid(col)
			case col.Kind == "file-systems":
				s.fileSystemsCard(col)
			case col.Modify != nil:
				s.modifyServicesCard(col)
			case col.Replica != nil:
				s.replicaEditor(col)
			default:
				s.itemList(col, kind)
			}
		})
	})
}

// docLine 渲染一行文档：可编辑时双击或 Enter 行内编辑，提交写回注释块。
// titleKind 区分标题行（粗体大字）与正文行（灰字）。空文档显示占位提示，
// 让「没有文档」也有一条明确的编辑路径。
func (s *Shell) docLine(collID string, titleKind, editable bool, fallback, text string, size float32, bold bool) {
	key := collID + "#docT"
	if !titleKind {
		key = collID + "#docB"
	}
	editKey := key + "#editing"
	if s.config.docEditing == nil {
		s.config.docEditing = map[string]bool{}
	}
	if !editable {
		if text == "" && !titleKind {
			return
		}
		label := text
		if titleKind {
			label = fallback
		}
		txt := ui.Text(label).Style(style.FontSize(size))
		if bold {
			// TODO(mygo 1.0): .Bold is an attribute now: put s.Bold(…) in the element's Style, given a signal or a function of the state
			txt.Bold()
		} else {
			// TODO(mygo 1.0): .Wrap is an attribute now: put s.Wrap(…) in the element's Style, given a signal or a function of the state
			// TODO(mygo 1.0): .TextColor is an attribute now: put s.TextColor(…) in the element's Style, given a signal or a function of the state
			txt.TextColor(style.Palette.TextMuted).Wrap()
		}
		return
	}
	if s.config.listInputs == nil {
		s.config.listInputs = map[string]string{}
	}
	if _, ok := s.config.listInputs[key]; !ok {
		s.config.listInputs[key] = text
	}
	// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	if !s.config.docEditing[editKey] {
		// 非编辑态：普通文本，双击进入编辑。空文档显示占位提示，
		// 占位文字本身双击也进入编辑；单击不做任何事。
		label := text
		if label == "" {
			label = locales.DocTitlePlaceholder()
			if !titleKind {
				label = locales.DocBodyPlaceholder()
			}
			if titleKind && fallback != "" {
				label = fallback
			}
		}
		row := ui.Row().Style(style.Width(style.Fill), style.MinHeight(4))
		row.Children(func() {
			txt := ui.Text(label).Style(style.FontSize(size))
			if bold {
				// TODO(mygo 1.0): .Bold is an attribute now: put s.Bold(…) in the element's Style, given a signal or a function of the state
				txt.Bold()
			} else {
				// TODO(mygo 1.0): .Wrap is an attribute now: put s.Wrap(…) in the element's Style, given a signal or a function of the state
				// TODO(mygo 1.0): .TextColor is an attribute now: put s.TextColor(…) in the element's Style, given a signal or a function of the state
				txt.TextColor(style.Palette.TextMuted).Wrap()
			}
		})
		// TODO(mygo 1.0): DoubleClicked() is gone: use .OnPointer and the event's click count
		if row.DoubleClicked() {
			s.config.docEditing[editKey] = true
			if s.config.docFresh == nil {
				s.config.docFresh = map[string]bool{}
			}
			s.config.docFresh[editKey] = true
			// 占位进入编辑时输入框从空开始，不把占位文字写进去。
			if text == "" {
				s.config.listInputs[key] = ""
			} else {
				s.config.listInputs[key] = text
			}
		}
		return
	}
	// 编辑态：editFrame 画出填充与边框，Escape 放弃。标题与正文都由
	// Enter 提交；正文是散文，用软换行的多行输入框显示（单行框把整段
	// 压成一行、只剩一截可见），但不接受换行输入。粘贴进来的换行在
	// 提交时折成一行（SetCollectionDoc 的两行契约）。
	value := s.config.listInputs[key]
	placeholder := locales.DocTitlePlaceholder()
	if !titleKind {
		placeholder = locales.DocBodyPlaceholder()
	}
	if titleKind && text == "" && fallback != "" {
		placeholder = fallback
	}
	if !titleKind {
		changed, cancelled := docBodyEditor(&value, placeholder, size, s.config.docFresh[editKey], func(text string) {
			s.config.listInputs[key] = text
			delete(s.config.docEditing, editKey)
			s.commitDoc(collID)
		})
		delete(s.config.docFresh, editKey)
		if changed {
			s.config.listInputs[key] = value
		}
		if cancelled {
			delete(s.config.docEditing, editKey)
			delete(s.config.listInputs, key)
		}
		return
	}
	// TODO(mygo 1.0): ui.TextInputBase takes a signal in 1.0, not a pointer: keep value in a *ui.Signal and pass it
	base := ui.TextInputBase(&value).Placeholder(placeholder).Style(style.FontSize(size))
	input := editFrame(base)
	// TODO(mygo 1.0): .Bold is an attribute now: put s.Bold(…) in the element's Style, given a signal or a function of the state
	input.Bold()
	// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
	if input.Changed() {
		s.config.listInputs[key] = value
	}
	// TODO(mygo 1.0): this handler changes s.config.listInputs[key], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
	input.OnSubmit(func() {
		s.config.listInputs[key] = value
		delete(s.config.docEditing, editKey)
		s.commitDoc(collID)
	})
	// TODO(mygo 1.0): an element's shortcuts are .OnShortcut(mods, key, fn) in 1.0, or .OnKey(func(ev ui.KeyEvent) bool { … }) returning whether it took the key; window-wide, ui.Shortcut(mods, key, fn)
	if input.Shortcut(0, ui.KeyEscape) {
		delete(s.config.docEditing, editKey)
		delete(s.config.listInputs, key)
	}
}

// commitDoc 把该集合两行文档的当前输入写回注释块。
func (s *Shell) commitDoc(collID string) {
	a := s.act()
	if a == nil {
		return
	}
	title := strings.TrimSpace(s.config.listInputs[collID+"#docT"])
	body := foldDocBody(s.config.listInputs[collID+"#docB"])
	if err := a.SetCollectionDoc(collID, title, body); err != nil {
		s.config.actionErr = err.Error()
		return
	}
	s.config.actionErr = ""
	// 提交成功后丢弃本地草稿，下一帧从模型重新取最新值。
	delete(s.config.listInputs, collID+"#docT")
	delete(s.config.listInputs, collID+"#docB")
}

// foldDocBody 把正文草稿折成一行：换行与连续空白合并为一个空格。
// 文档位是「标题一行 + 正文一行」，多行正文（历史文档）在提交时
// 规范化，展示仍靠软换行折行。
func foldDocBody(s string) string {
	return strings.Join(strings.Fields(s), " ")
}

// commitCollectionItem 把字符串集合一项的输入写回配置文件。
func (s *Shell) commitCollectionItem(collID string, index int, inputKey string) {
	a := s.act()
	if a == nil {
		return
	}
	text := strings.TrimSpace(s.config.listInputs[inputKey])
	if err := a.CollectionSetItem(collID, index, text); err != nil {
		s.config.actionErr = err.Error()
		return
	}
	s.config.actionErr = ""
	delete(s.config.listInputs, inputKey)
}

// moveCollectionItem 调整字符串集合一项的顺序，失败时错误就地显示。
func (s *Shell) moveCollectionItem(collID string, index, to int) {
	a := s.act()
	if a == nil {
		return
	}
	if err := a.CollectionMoveItem(collID, index, to); err != nil {
		s.config.actionErr = err.Error()
		return
	}
	s.config.actionErr = ""
}

// modifyServicesCard 渲染 modify-services 集合：基准标注、删除子句
// （一键恢复=删掉这行 delete，类型回到隐式基准）、替换子句（记录形状
// 展开内联字段，其余走代码片段）、隐式服务的只读折叠枚举。隐式枚举
// 来自频道 checkout 的静态解析，架构条件项只能标注不能求值。
func (s *Shell) modifyServicesCard(col Collection) {
	mod := col.Modify
	ui.Column().Style(style.Width(style.Fill), style.Gap(4)).Children(func() {
		ui.Text(locales.ModifyBase()+col.Modify.Base).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		for _, clause := range mod.Clauses {
			rowKey := col.ID + "#mc" + itoa(clause.Index)
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(4, 0, 4, 14)).Children(func() {
				if clause.Kind == "delete" {
					chip(locales.ModifyDeleted(), "warn")
					ui.Column().Style(style.Grow(1)).Children(func() {
						ui.Text(clause.TypeName).Style(style.SingleLine(true))
					})
					dangerTextButton(locales.ModifyRestore()).OnClick(func() {
						s.runOrReport(a0(s).RemoveModifyDelete(col.ID, clause.Index))
					})
					return
				}
				chip(locales.ModifyReplaced(), "")
				ui.Column().Style(style.Grow(1)).Children(func() {
					ui.Text(clause.TypeName).Style(style.SingleLine(true))
				})
				// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
				if clause.Record {
					// TODO(mygo 1.0): this handler changes s.config.expandedService, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
					tonalButton(locales.ActionConfigure()).OnClick(func() {
						if s.config.expandedService == rowKey {
							s.config.expandedService = ""
						} else {
							s.config.expandedService = rowKey
						}
					})
				} else if textButton(locales.ActionViewSnippet()).Clicked() {
					s.openSnippet(col.ID, col.Title)
				}
			})
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if clause.Kind == "replace" && clause.Record && s.config.expandedService == rowKey {
				fields := s.src.ModifyClauseFields(col.ID, clause.Index)
				ui.Column().Style(style.Width(style.Fill), style.Padding(2, 16, 8, 16), style.Gap(6)).Children(func() {
					s.prefFieldGroups(fields, func(f Field) {
						s.fieldEditor(f)
					})
				})
			}
		}
		// 隐式基准的只读折叠：内容来自频道 checkout 的静态解析，
		// 不是求值结果；空枚举说明 lock 或 checkout 缺失，如实写明。
		foldKey := col.ID + "#implicitfold"
		open := s.config.domainFold[foldKey]
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(10, 0, 2, 0)).Children(func() {
			label := locales.ModifyImplicitTitle(len(mod.ImplicitServices))
			// TODO(mygo 1.0): this handler changes s.config.domainFold, s.config.domainFold[foldKey], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(label).OnClick(func() {
				if s.config.domainFold == nil {
					s.config.domainFold = map[string]bool{}
				}
				s.config.domainFold[foldKey] = !open
			})
			ui.Box().Style(style.Grow(1), style.Height(1), style.Background(style.Palette.Border))
		})
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if open {
			if len(mod.ImplicitServices) == 0 {
				ui.Text(locales.ModifyImplicitEmpty()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			}
			deleted := map[string]bool{}
			for _, clause := range mod.Clauses {
				if clause.Kind == "delete" {
					deleted[clause.TypeName] = true
				}
			}
			for _, imp := range mod.ImplicitServices {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(1, 0, 1, 24)).Children(func() {
					text := ui.Text(imp.TypeName).Style(style.FontSize(12))
					if deleted[imp.TypeName] {
						// TODO(mygo 1.0): .TextColor is an attribute now: put s.TextColor(…) in the element's Style, given a signal or a function of the state
						text.TextColor(style.Palette.TextMuted)
					}
					if imp.Note != "" {
						ui.Text(imp.Note).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
					}
					if deleted[imp.TypeName] {
						chip(locales.ModifyDeleted(), "warn")
					}
				})
			}
		}
	})
}

// fileSystemsCard 渲染文件系统集合：每条记录先给挂载点、设备、类型与
// 选项的摘要；字面记录再列出可编辑字段（沿用普通字段规则），由 map
// 静态展开的记录只读显示摘要。
func (s *Shell) fileSystemsCard(col Collection) {
	if len(col.FileSystems) == 0 {
		desc(locales.CollectionEmpty())
		return
	}
	ui.Column().Style(style.Width(style.Fill), style.Gap(10)).Children(func() {
		for ei, entry := range col.FileSystems {
			p := paletteOf()
			// TODO(mygo 1.0): .Background(p.SurfaceContainerLow) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Background(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
			ui.Box().Style(style.Width(style.Fill), style.Padding(10), style.Radius(cardRadius), style.Background(p.SurfaceContainerLow)).Children(func() {
				ui.Column().Style(style.Gap(6)).Children(func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(orDefault(entry.MountPoint, "?")).Style(style.FontWeight(style.Bold), style.FontSize(13), style.SingleLine(true))
						if entry.Type != "" {
							chip(entry.Type, "")
						}
						if entry.ReadOnly {
							chip(locales.FileSystemMapped(), "")
						}
						ui.Row().Style(style.Grow(1))
						// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
						if !entry.ReadOnly && dangerTextButton(locales.ActionRemove()).Clicked() {
							s.removeItem(col.ID, ei)
						}
					})
					// 摘要行只服务只读条目：字面条目的字段逐行列出同样的
					// 值，头（挂载点+类型）+摘要+字段三重重复是 B15 的噪音。
					if entry.ReadOnly {
						ui.Text(locales.FileSystemDevice()+"："+orDefault(entry.Device, "?")).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						if entry.Options != "" {
							ui.Text(locales.FileSystemOptions()+"："+entry.Options).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						}
						return
					}
					for _, f := range entry.Fields {
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(12)).Children(func() {
							ui.Column().Style(style.Width(180), style.NoShrink(true)).Children(func() {
								ui.Text(f.Title).Style(style.FontSize(12), style.SingleLine(true))
							})
							ui.Column().Style(style.Grow(1)).Children(func() {
								s.fieldEditor(f)
							})
						})
					}
				})
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Padding(4, 0, 0, 0)).Children(func() {
			ui.Row().Style(style.Grow(1))
			tonalButton(locales.FileSystemAdd()).OnClick(func() {
				s.addFileSystem(col.ID)
			})
		})
	})
}

// replicaEditor 渲染循环生成集合：实例名只读列出（可增删），共享模板
// 的字段在下面编辑，改动作用于全部实例。
func (s *Shell) replicaEditor(col Collection) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(8)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(4, 0, 0, 0)).Children(func() {
			ui.Text(locales.ReplicaTitle(col.Replica.Var)).Style(style.FontSize(11), style.FontWeight(style.Bold), style.TextColor(style.Palette.Accent))
			ui.Box().Style(style.Grow(1), style.Height(1), style.Background(style.Palette.Border))
		})
		for i, name := range col.Replica.Instances {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(3, 0, 3, 14)).Children(func() {
				ui.Text(name).Style(style.FontSize(13))
				ui.Row().Style(style.Grow(1))
				dangerTextButton(locales.ActionRemove()).OnClick(func() {
					s.removeItem(col.ID, i)
				})
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(2, 0, 2, 14)).Children(func() {
			key := col.ID + "#add"
			if s.config.listInputs == nil {
				s.config.listInputs = map[string]string{}
			}
			text := s.config.listInputs[key]
			// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
			input := ui.TextInput(&text).Style(style.Width(style.Fill))
			input.Placeholder(locales.ListAddPlaceholder())
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			if input.Changed() {
				s.config.listInputs[key] = text
			}
			// TODO(mygo 1.0): this handler changes s.config.listInputs[key], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			tonalButton(locales.ActionAdd()).Disabled(strings.TrimSpace(text) == "").OnClick(func() {
				if a := s.act(); a != nil {
					s.runOrReport(a.AddString(col.ID, strings.TrimSpace(text)))
				}
				s.config.listInputs[key] = ""
			})
		})
		fields := s.src.ReplicaFields(col.ID)
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if len(fields) > 0 {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(8, 0, 0, 0)).Children(func() {
				ui.Text(locales.ReplicaTemplate()).Style(style.FontSize(11), style.FontWeight(style.Bold), style.TextColor(style.Palette.Accent))
				ui.Box().Style(style.Grow(1), style.Height(1), style.Background(style.Palette.Border))
			})
			for _, f := range fields {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(12), style.Padding(2, 0, 2, 14)).Children(func() {
					ui.Column().Style(style.Width(200), style.NoShrink(true)).Children(func() {
						ui.Text(f.Title).Style(style.FontSize(12), style.SingleLine(true))
					})
					ui.Column().Style(style.Grow(1)).Children(func() {
						s.fieldEditor(f)
					})
				})
			}
		}
	})
}

// packageGrid 把包集合渲染成应用商店式卡片网格：上行图标、名字与一句
// 简述，右下横排「详情」「移除」。GridView 按可用宽度自动分列并虚拟化；
// 网格行高是死的，卡片内容必须控制在行高内，「详情」开对话框而不是内联展开。
func (s *Shell) packageGrid(col Collection) {
	c := ui.Current()
	t := c.Theme()
	_ = t
	type entry struct {
		it    Item
		group string
	}
	var flat []entry
	for _, g := range col.Groups {
		for _, it := range g.Items {
			flat = append(flat, entry{it, g.Label})
		}
	}
	if col.Count == 0 || len(flat) == 0 {
		desc(locales.CollectionEmpty())
		return
	}
	state := s.gridState(col.ID)
	ui.GridView(state, len(flat), 330, 108, func(i int) {
		s.packageCard(col, flat[i].it)
	}).Style(style.Grow(1))
}

// TODO(mygo 1.0): ui.GridState is gone: GridView takes items, a key and a cell function; a grid of elements is a Box with s.Columns(…)
// gridState 是每个集合一个的网格状态（行位置记忆）。
func (s *Shell) gridState(collID string) *ui.GridState {
	if s.config.grids == nil {
		s.config.grids = map[string]*ui.GridState{}
	}
	if st, ok := s.config.grids[collID]; ok {
		return st
	}
	st := &ui.GridState{}
	st.Key = func(i int) any { return collID + "#" + itoa(i) }
	s.config.grids[collID] = st
	return st
}

// packageCard 是网格里的一张卡片。
func (s *Shell) packageCard(col Collection, it Item) {
	p := paletteOf()
	// TODO(mygo 1.0): .Background(p.SurfaceContainer) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Background(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
	// TODO(mygo 1.0): .Border(p.OutlineVariant) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Border(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
	cardBox := ui.Box().Style(style.Grow(1), style.Margin(4), style.Radius(cardRadius), style.Background(p.SurfaceContainer), style.BorderWidth(1), style.BorderColor(p.OutlineVariant))
	// TODO(mygo 1.0): Hovered() is gone: style the hover with s.Hover(…), or follow it with .OnHover(func(in bool) { … })
	cardHov := cardBox.Hovered()
	cardBox.Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(8, 12, 6, 12), style.Gap(4)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
				src, origin := s.src.PackageIconInfo(it.Text)
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if src != nil {
					img := ui.Image(src).Style(style.Width(32), style.Height(32), style.NoShrink(true))
					// 调试模式下鼠标指向图标显示来源（本地解析链或网络地址），
					// 排查「为什么这个包是通用图标」用。
					if s.debug.On && origin != "" {
						img.Tooltip(origin)
					}
				} else {
					// TODO(mygo 1.0): .Background(p.SurfaceContainerHigh) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Background(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
					box := ui.Box().Style(style.Width(32), style.Height(32), style.NoShrink(true), style.Radius(controlRadius), style.Background(p.SurfaceContainerHigh), style.Align(style.Center), style.Justify(style.Center)).Children(func() {
						ui.Icon(iconBox()).Style(style.FontSize(16), style.TextColor(style.Palette.TextMuted))
					})
					if s.debug.On {
						box.Tooltip("没有图标：本地查找链落空，上游主页无可用图标")
					}
				}
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(6)).Children(func() {
						ui.Text(it.Text).Style(style.FontSize(13), style.FontWeight(style.Bold), style.SingleLine(true))
						s.itemDocIndicator(col, it, cardHov)
						if it.VarRef {
							chip(locales.PackageVarRef(), "")
						}
					})
					note := s.src.PackageSynopsis(it.Text)
					if it.VarRef {
						note = locales.PackageVarRefHint()
					}
					ui.Text(note).Style(style.Width(style.Fill), style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
				})
			})
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Row().Style(style.Grow(1))
				// TODO(mygo 1.0): this handler changes s.config.detailPackage, s.config.detailOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
				textButton(locales.ActionDetails()).OnClick(func() {
					if it.VarRef {
						// A package variable has no catalog entry: show the
						// define that holds it.
						s.openSnippet(col.ID, col.Title)
					} else {
						s.config.detailPackage = it.Text
						s.config.detailOpen = true
					}
				})
				dangerTextButton(locales.ActionRemove()).OnClick(func() {
					s.removeItem(col.ID, it.Index)
				})
			})
		})
	})
}

// isServiceKind 把服务总览与领域页的服务渲染视为同类；
// 领域折叠只在总览（字面 services）发生。
func isServiceKind(kind string) bool {
	return kind == "services" || kind == "services-domain"
}

// itemList 是服务与键值表集合的逐行渲染（原来所有集合共用的渲染）。
func (s *Shell) itemList(col Collection, kind string) {
	c := ui.Current()
	t := c.Theme()
	_ = t
	// 服务总览里，已在系统、网络、桌面领域页安家的条目收进末尾的折叠组：
	// 只读展示加跳转按钮，编辑只在领域页进行，一处数据一个编辑位。
	groups := col.Groups
	var domainItems []Item
	if kind == "services" {
		groups = nil
		for _, g := range col.Groups {
			keep := ItemGroup{Label: g.Label}
			for _, it := range g.Items {
				if _, _, ok := serviceDomainPage(it.Domain); ok {
					domainItems = append(domainItems, it)
				} else {
					keep.Items = append(keep.Items, it)
				}
			}
			if len(keep.Items) > 0 {
				groups = append(groups, keep)
			}
		}
	}
	ui.Column().Style(style.Width(style.Fill)).Children(func() {
		for _, g := range groups {
			if g.Label != "" {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(10, 0, 2, 0)).Children(func() {
					ui.Text(g.Label).Style(style.FontSize(11), style.FontWeight(style.Bold), style.TextColor(style.Palette.Accent))
					ui.Box().Style(style.Grow(1), style.Height(1), style.Background(style.Palette.Border))
				})
			}
			for _, it := range g.Items {
				rowKey := col.ID + "#" + itoa(it.Index)
				itemRow := ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(4, 0, 4, 14))
				// TODO(mygo 1.0): Hovered() is gone: style the hover with s.Hover(…), or follow it with .OnHover(func(in bool) { … })
				rowHov := itemRow.Hovered()
				itemRow.Children(func() {
					// 服务行首是常驻多选框：勾选后底部的批量条浮现，
					// 支持批量移除与批量聚类。装配残余视图（无 define）
					// 的条目不可移动，框禁用。
					if kind == "services" || kind == "services-domain" {
						selectable := col.Define != ""
						checked := s.config.selected[rowKey]
						// TODO(mygo 1.0): ui.Checkbox takes a signal in 1.0, not a pointer: keep checked in a *ui.Signal and pass it
						box := ui.Checkbox(&checked, "").Disabled(!selectable)
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						if box.Changed() && selectable {
							if s.config.selected == nil {
								s.config.selected = map[string]bool{}
							}
							if checked {
								s.config.selected[rowKey] = true
							} else {
								delete(s.config.selected, rowKey)
							}
						}
						if !selectable {
							chip(locales.DomainSelectUnmovable(), "warn")
						}
					}
					// 注释切换开关已退役：配置文件是程序的序列化格式，
					// 注释残骸是数据垃圾；停用服务的语义就是移除。
					// 存量被注释的条目仍以「已停用」徽章展示。
					if col.Kind == "alist" {
						ui.Column().Style(style.Width(220), style.NoShrink(true)).Children(func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(4)).Children(func() {
								ui.Text(it.Text).Style(style.SingleLine(true))
								s.itemDocIndicator(col, it, rowHov)
							})
						})
					} else if col.Kind == "strings" {
						// 字符串清单条目双击进入行内编辑，Enter 提交写回、
						// Escape 放弃；上下箭头在同一清单内搬移顺序
						// （内核参数的顺序是有语义的）。平时是普通文本，
						// 单击不进入编辑。
						inputKey := col.ID + "#ci" + itoa(it.Index)
						editKey := inputKey + "#editing"
						if s.config.listInputs == nil {
							s.config.listInputs = map[string]string{}
						}
						if s.config.docEditing == nil {
							s.config.docEditing = map[string]bool{}
						}
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if s.config.docEditing[editKey] {
							ui.Column().Style(style.Grow(1), style.Gap(1)).Children(func() {
								if _, ok := s.config.listInputs[inputKey]; !ok {
									s.config.listInputs[inputKey] = it.Text
								}
								v := s.config.listInputs[inputKey]
								// TODO(mygo 1.0): ui.TextInputBase takes a signal in 1.0, not a pointer: keep v in a *ui.Signal and pass it
								base := ui.TextInputBase(&v).Style(style.FontSize(13))
								input := editFrame(base)
								// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
								if input.Changed() {
									s.config.listInputs[inputKey] = v
								}
								// TODO(mygo 1.0): this handler changes s.config.listInputs[inputKey], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
								input.OnSubmit(func() {
									s.config.listInputs[inputKey] = v
									delete(s.config.docEditing, editKey)
									s.commitCollectionItem(col.ID, it.Index, inputKey)
								})
								// TODO(mygo 1.0): an element's shortcuts are .OnShortcut(mods, key, fn) in 1.0, or .OnKey(func(ev ui.KeyEvent) bool { … }) returning whether it took the key; window-wide, ui.Shortcut(mods, key, fn)
								if input.Shortcut(0, ui.KeyEscape) {
									delete(s.config.docEditing, editKey)
									delete(s.config.listInputs, inputKey)
								}
								if it.Note != "" {
									ui.Text(it.Note).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
								}
							})
						} else {
							ui.Column().Style(style.Grow(1), style.Gap(1)).Children(func() {
								row := ui.Row().Style(style.Width(style.Fill), style.MinHeight(4), style.Align(style.Center), style.Gap(4))
								row.Children(func() {
									ui.Text(it.Text)
									s.itemDocIndicator(col, it, rowHov)
								})
								// TODO(mygo 1.0): DoubleClicked() is gone: use .OnPointer and the event's click count
								if row.DoubleClicked() {
									s.config.docEditing[editKey] = true
									s.config.listInputs[inputKey] = it.Text
								}
								if it.Note != "" {
									ui.Text(it.Note).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
								}
							})
						}
						textButton("↑").OnClick(func() {
							s.moveCollectionItem(col.ID, it.Index, it.Index-1)
						})
						textButton("↓").OnClick(func() {
							s.moveCollectionItem(col.ID, it.Index, it.Index+1)
						})
					} else {
						ui.Column().Style(style.Grow(1), style.Gap(1)).Children(func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(4)).Children(func() {
								ui.Text(it.Text)
								s.itemDocIndicator(col, it, rowHov)
							})
							if it.Note != "" {
								ui.Text(it.Note).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
							}
						})
					}
					if col.Kind == "alist" {
						s.alistValueEditor(col, it)
					}
					if !it.On && isServiceKind(kind) {
						chip(locales.ItemDisabled(), "warn")
					}
					if isServiceKind(kind) && it.HasFields {
						// TODO(mygo 1.0): this handler changes s.config.expandedService, s.config.serviceErr, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
						tonalButton(locales.ActionConfigure()).OnClick(func() {
							if s.config.expandedService == rowKey {
								s.config.expandedService = ""
							} else {
								s.config.expandedService = rowKey
								s.config.serviceErr = ""
							}
						})
					}
					if kind == "packages" {
						textButton(locales.ActionDetails()).OnClick(func() {
							if s.config.expandedService == rowKey {
								s.config.expandedService = ""
							} else {
								s.config.expandedService = rowKey
							}
						})
					}
					// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
					if col.Kind != "alist" && dangerTextButton(locales.ActionRemove()).Disabled(isServiceKind(kind)).Clicked() {
						s.removeItem(col.ID, it.Index)
					}
				})
				if isServiceKind(kind) && s.config.expandedService == rowKey {
					s.serviceExpansion(col, it)
				}
			}
		}
		if len(domainItems) > 0 {
			foldKey := col.ID + "#domainfold"
			open := s.config.domainFold[foldKey]
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(10, 0, 2, 0)).Children(func() {
				label := locales.DomainFoldTitle(itoa(len(domainItems)))
				// TODO(mygo 1.0): this handler changes s.config.domainFold, s.config.domainFold[foldKey], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
				textButton(label).OnClick(func() {
					if s.config.domainFold == nil {
						s.config.domainFold = map[string]bool{}
					}
					s.config.domainFold[foldKey] = !open
				})
				ui.Box().Style(style.Grow(1), style.Height(1), style.Background(style.Palette.Border))
			})
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if open {
				for _, it := range domainItems {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(4, 0, 4, 14)).Children(func() {
						ui.Column().Style(style.Grow(1), style.Gap(1)).Children(func() {
							ui.Text(it.Text).Style(style.TextColor(style.Palette.TextMuted))
							if it.Note != "" {
								ui.Text(it.Note).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
							}
						})

						target, label, ok := serviceDomainPage(it.Domain)
						// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
						if ok && textButton(locales.DomainFoldOpen(label)).Clicked() {
							s.router.Push(target)
						}
					})
				}
			}
		}
		for _, ms := range col.MachineSlices {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(4, 0, 4, 14)).Children(func() {
				chip(locales.FieldMachineRef(), "")
				ui.Text("'"+ms.Key).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
				switch {
				case !ms.Found && ms.Required:
					chip(locales.FieldMachineRefMissing(ms.Key), "warn")
				case !ms.Found:
					ui.Text(locales.FieldMachineRefUnset()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				default:
					ui.Text(locales.MachineSliceProvided(ms.Count)).Style(style.FontSize(13))
				}
				ui.Row().Style(style.Grow(1))
				textButton(locales.FieldMachineRefOpen()).OnClick(func() {
					s.router.Push("/section/machines")
				})
			})
		}
		// 空消息以实际条目数为准：Count 是投影口径（条目数），
		// 与组内条目不一致时信组——空集合却摆出条目的矛盾文案
		// 比沉默的计数更糟。
		hasItems := false
		for _, g := range col.Groups {
			if len(g.Items) > 0 {
				hasItems = true
				break
			}
		}
		for i, expr := range col.Expressions {
			key := col.ID + "#expr" + itoa(i)
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(locales.ComputedServiceSource(expr.file, expr.line)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Grow(1))
				// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
				if expr.collectionID != "" {
					textButton(locales.ActionEditSnippet()).OnClick(func() {
						s.openSnippet(expr.collectionID, expr.file)
					})
				} else if textButton(locales.ActionOpenFile()).Clicked() {
					s.config.fileRepo = s.src.Overview().RepoPath
					s.selectSourceFile(expr.file)
					s.router.Push("/config/files")
				}
			})
			s.sourcePreview(key, expr.text)
		}
		if !hasItems && len(col.MachineSlices) == 0 && len(col.Expressions) == 0 {
			desc(locales.CollectionEmpty())
		}
	})
}

// serviceExpansion renders the four states of an expanded service entry: a
// list-shaped configuration, record or schema fields (a bare entry shows
// the schema defaults with a note), an unreadable configuration with its
// source, or a missing schema with the source editor.
func (s *Shell) serviceExpansion(col Collection, it Item) {
	cfg := s.src.ServiceConfig(col.ID, it.Index)
	var fields []Field
	raw := ""
	if cfg == nil {
		fields = s.src.ServiceFields(col.ID, it.Index)
		raw = s.src.ServiceConfigSource(col.ID, it.Index)
	}
	ui.Column().Style(style.Width(style.Fill), style.Padding(2, 16, 8, 16), style.Gap(6)).Children(func() {
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if s.config.serviceErr != "" {
			ui.Text(s.config.serviceErr).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		}
		// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		switch serviceExpansionKindOf(cfg != nil, len(fields), raw) {
		case serviceExpansionConfig:
			if !cfg.SchemaKnown {
				ui.Text(locales.ServiceSchemaMissing()).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			}
			s.serviceConfigEditor(col, it, cfg)
		case serviceExpansionFields:
			if it.Bare {
				ui.Text(locales.ServiceDefaultsHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			}
			s.prefFieldGroups(fields, func(f Field) {
				s.fieldEditor(f)
			})
		case serviceExpansionUnparsed:
			s.serviceRawConfig(col, locales.ServiceConfigUnparsed(), raw)
		default:
			s.serviceRawConfig(col, locales.ServiceSchemaMissing(), "")
		}
	})
}

// serviceExpansionKind is which of the four states an expanded service
// entry is in.
type serviceExpansionKind int

const (
	serviceExpansionConfig   serviceExpansionKind = iota // a list/alist configuration
	serviceExpansionFields                               // a record or the schema defaults
	serviceExpansionUnparsed                             // a configuration the model cannot read
	serviceExpansionMissing                              // no schema and no configuration
)

// serviceExpansionKindOf orders the four states: a readable list
// configuration first, then fields (schema defaults included), then an
// unreadable source, then the missing-schema note.
func serviceExpansionKindOf(hasConfig bool, fieldCount int, raw string) serviceExpansionKind {
	switch {
	case hasConfig:
		return serviceExpansionConfig
	case fieldCount > 0:
		return serviceExpansionFields
	case raw != "":
		return serviceExpansionUnparsed
	}
	return serviceExpansionMissing
}

// serviceConfigEditor renders a list-shaped configuration: one row per
// pair (key and value) or per string. A computed value is read-only; a
// scalar value commits in the type it already has.
func (s *Shell) serviceConfigEditor(col Collection, it Item, cfg *ServiceConfig) {
	if s.config.listInputs == nil {
		s.config.listInputs = map[string]string{}
	}
	if cfg.Kind == "filemap" {
		s.fileMapEditor(col, it, cfg)
		return
	}
	prefGroup("", func() {
		// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		for ei, entry := range cfg.Entries {
			rowKey := col.ID + "#svc" + itoa(it.Index) + "#" + itoa(entry.Index)
			readonly := entry.Kind == "list" || entry.Kind == "quote" || entry.Kind == ""
			label := entry.Key
			if label == "" {
				label = itoa(entry.Index + 1)
			}
			prefRow(ei == len(cfg.Entries)-1, label, "", func() {
				if readonly {
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(oneLine(entry.Value)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
						chip(locales.AlistValueNested(), "")
					})
					return
				}
				if _, ok := s.config.listInputs[rowKey]; !ok {
					s.config.listInputs[rowKey] = entry.Value
				}
				text := s.config.listInputs[rowKey]
				// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
				input := ui.TextInput(&text).Style(style.Grow(1), style.MinWidth(0))
				// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
				if input.Changed() {
					s.config.listInputs[rowKey] = text
				}
				// TODO(mygo 1.0): Submitted() is gone: run the code in .OnSubmit(func() { … })
				if input.Submitted() && text != entry.Value {
					s.commitServiceConfig(col.ID, it.Index, cfg.Kind, entry.Index, text)
				}
			})
		}
	})
}

// fileMapEditor renders a file-map-shaped configuration: the path column
// is an inline-editable string, the target column is the file-append's
// structured parts (base and sub paths) with a snippet button for the
// whole value, and every row can be removed. A bottom row adds a minimal
// entry the user edits in place.
func (s *Shell) fileMapEditor(col Collection, it Item, cfg *ServiceConfig) {
	if s.config.listInputs == nil {
		s.config.listInputs = map[string]string{}
	}
	prefGroup("", func() {
		// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		for ei, entry := range cfg.Entries {
			rowKey := col.ID + "#svc" + itoa(it.Index) + "#fm" + itoa(entry.Index)
			prefRow(false, itoa(ei+1), "", func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					if _, ok := s.config.listInputs[rowKey]; !ok {
						s.config.listInputs[rowKey] = entry.Key
					}
					text := s.config.listInputs[rowKey]
					// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
					input := ui.TextInput(&text).Style(style.Width(200), style.NoShrink(true))
					// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
					if input.Changed() {
						s.config.listInputs[rowKey] = text
					}
					// TODO(mygo 1.0): Submitted() is gone: run the code in .OnSubmit(func() { … })
					if input.Submitted() && text != entry.Key {
						s.commitFileMapKey(col.ID, it.Index, entry.Index, text, entry.ValueRaw)
					}
					if entry.TargetBase != "" {
						ui.Text(strings.Join(entry.TargetSubs, "")).Style(style.FontSize(12), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
						ui.Text(entry.TargetBase).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
					} else {
						ui.Text(oneLine(entry.Value)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
					}
					textButton(locales.ActionEditSnippet()).OnClick(func() {
						s.openSvcValueSnippet(col.ID, it.Index, entry.Index, entry.Key, entry.ValueRaw)
					})
					dangerTextButton(locales.ActionRemove()).OnClick(func() {
						s.runOrReport(a0(s).RemoveServiceConfigPair(col.ID, it.Index, entry.Index))
					})
				})
			})
		}
	})
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Padding(6, 16, 2, 16)).Children(func() {
		ui.Row().Style(style.Grow(1))
		tonalButton(locales.FileMapAdd()).OnClick(func() {
			s.runOrReport(a0(s).AddServiceConfigPair(col.ID, it.Index))
		})
	})
}

// commitFileMapKey edits only the key of a file-map entry, passing the
// entry's raw source value back unchanged.
func (s *Shell) commitFileMapKey(collID string, index, pair int, key, valueRaw string) {
	a := s.act()
	if a == nil {
		return
	}
	if err := a.SetServiceConfigPair(collID, index, pair, key, valueRaw); err != nil {
		s.config.serviceErr = err.Error()
		return
	}
	s.config.serviceErr = ""
}

// openSvcValueSnippet opens the writable source dialog on one pair's value.
func (s *Shell) openSvcValueSnippet(collID string, index, pair int, key, valueRaw string) {
	s.config.snippetColl = ""
	s.config.snippetField = ""
	s.config.snippetSvcColl = collID
	s.config.snippetSvcIndex = index
	s.config.snippetSvcPair = pair
	s.config.snippetTitle = key
	s.config.snippetText = valueRaw
	s.config.snippetErr = ""
	s.config.snippetOpen = true
}

// a0 resolves the actions interface or nil, for inline row actions.
func a0(s *Shell) Actions {
	return s.act()
}

// commitServiceConfig stages one list-config edit and keeps its error for
// the expanded area, so a rejected value is not silent.
func (s *Shell) commitServiceConfig(collID string, index int, kind string, item int, value string) {
	a := s.act()
	if a == nil {
		return
	}
	var err error
	if kind == "pairs" {
		err = a.SetServiceConfigPair(collID, index, item, "", value)
	} else {
		err = a.SetServiceConfigString(collID, index, item, value)
	}
	if err != nil {
		s.config.serviceErr = err.Error()
		return
	}
	s.config.serviceErr = ""
}

// serviceRawConfig shows why the model cannot read the configuration and
// offers the writable source dialog; raw may be empty when there is no
// configuration argument at all. The excerpt is the unified read-only
// source preview (textview.go): highlighted, soft-wrapped, scrollable
// within six rows, with accurate line numbers implied by the full text.
func (s *Shell) serviceRawConfig(col Collection, message, raw string) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
		ui.Text(message).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		ui.Row().Style(style.Grow(1))
		textButton(locales.ActionEditSnippet()).OnClick(func() {
			s.openSnippet(col.ID, col.Title)
		})
	})
	if raw != "" {
		s.sourcePreview(col.ID, raw)
	}
}

// pageFields: scalar cards for a group. The system, network and desktop
// groups also show their domain's service entries, filtered out of the
// service collections, so the pages are the domain's whole configuration
// rather than the few operating-system fields it happens to have.
func (s *Shell) pageFields(group string) {
	fields := s.src.Fields(group)
	_, _, domainPage := serviceDomainPage(group)
	var fileSystems []Collection
	if group == "system" {
		for _, col := range s.src.Collections() {
			if col.Kind == "file-systems" {
				fileSystems = append(fileSystems, col)
			}
		}
	}
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			if len(fields) == 0 && !domainPage && len(fileSystems) == 0 {
				emptyState(iconConfig(), locales.NoFields(), locales.NoFieldsHint())
				return
			}
			for _, f := range fields {
				title, doc := f.Title, f.Doc
				card(title, doc, func() {
					s.fieldEditor(f)
				})
			}
			for _, col := range fileSystems {
				s.collectionCard(col, "file-systems")
			}
			if domainPage {
				shown := 0
				for _, col := range s.src.Collections() {
					// modify-services 集合没有条目可过滤，归类沿用
					// 文件名事实域（desktop.scm/networking.scm）与
					// 说明书 domain——与条目级分类同一套优先级，不猜名字。
					if col.Modify != nil {
						if collectionFileDomain(col, s.src) != group {
							continue
						}
						shown++
						s.collectionCard(col, "services-domain")
						continue
					}
					if col.Kind != "services" {
						continue
					}
					filtered := filterCollectionDomain(col, group)
					if filtered == nil {
						continue
					}
					shown++
					s.collectionCard(*filtered, "services-domain")
				}
				if len(fields) == 0 && shown == 0 {
					emptyState(iconConfig(), locales.NoFields(), locales.NoFieldsHint())
				}
			}
			ui.Column().Style(style.Height(20))
		})
	})
	if domainPage && len(s.config.selected) > 0 {
		s.selectionOverlay()
	}
}

// collectionFileDomain classifies an item-less collection (a
// modify-services define) onto a domain page by the same priority the
// entries use: the descriptor's explicit domain, then the collection
// file's domain word. There is no service type to consult, and the
// clauses' types are never guessed at.
func collectionFileDomain(col Collection, src Source) string {
	return domainPriority(col.Domain, "", col.File)
}

// filterCollectionDomain returns the collection with only the items of
// one domain, nil when it has none.
func filterCollectionDomain(col Collection, domain string) *Collection {
	groups := make([]ItemGroup, 0, len(col.Groups))
	count := 0
	for _, g := range col.Groups {
		items := make([]Item, 0, len(g.Items))
		for _, it := range g.Items {
			if it.Domain == domain {
				items = append(items, it)
				count++
			}
		}
		if len(items) > 0 {
			groups = append(groups, ItemGroup{Label: g.Label, Items: items})
		}
	}
	if count == 0 {
		return nil
	}
	out := col
	out.Groups = groups
	out.Expressions = nil
	out.Count = count
	return &out
}

// fieldEditor 画一个字段的编辑控件；服务展开区与字段页共用。
// 未写入配置的字段（IsSet=false）显示 schema 的默认值，编辑在 W10
// 的插入语义落地前禁用；Opaque 的默认值是引用或计算，永远只读。
func (s *Shell) fieldControl(f Field) {
	if f.Machine != nil {
		s.machineRefEditor(f)
		return
	}
	if f.Argv != nil {
		s.forkexecArgvEditor(f)
		return
	}
	if f.Opaque {
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Text(f.Value).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
			textButton(locales.ActionViewSnippet()).OnClick(func() {
				s.openFieldSnippet(f)
			})
		})
		return
	}
	if f.Append {
		s.appendEditor(f)
		return
	}
	serviceField := f.ServiceColl != ""
	editable := f.IsSet || f.ID != "" || serviceField || f.ReplicaColl != ""
	// 编辑动作：服务字段走插入语义，副本模板走模板编辑，其余走字段 id 的替换。
	commit := func(value string) {
		switch {
		case serviceField:
			s.editServiceField(f, value)
		case f.ReplicaColl != "":
			if a := s.act(); a != nil {
				s.runOrReport(a.SetReplicaField(f.ReplicaColl, f.ConfigType, f.Title, value))
			}
		default:
			s.setFieldText(f.ID, value)
		}
	}
	switch f.Kind {
	case "bool":
		on := f.Value == "#t" || f.Value == "#true"
		ui.Row().Style(style.Align(style.Center), style.Gap(10)).Children(func() {
			// TODO(mygo 1.0): ui.Switch takes a signal in 1.0, not a pointer: keep on in a *ui.Signal and pass it
			// TODO(mygo 1.0): ui.Switch takes a label in 1.0, as Checkbox does: ui.Switch(on, "Label")
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if ui.Switch(&on).Disabled(!editable).Changed() {
				commit(ofBool(on))
			}
			ui.Text(ofBool(on)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		})
	case "enum":
		v := f.Value
		switch {
		case len(f.Options) == 0:
			// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep v in a *ui.Signal and pass it
			ui.TextInput(&v).Style(style.Grow(1), style.MinWidth(0)).Disabled(!editable)
		case len(f.Options) > 20:
			// 时区这类长清单用可搜索输入，Select 无法承载几百项。
			// TODO(mygo 1.0): ui.Autocomplete takes a signal in 1.0, not a pointer: keep v in a *ui.Signal and pass it
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if ui.Autocomplete(&v, f.Options).Style(style.Grow(1), style.MinWidth(0)).Disabled(!editable).Changed() && v != f.Value {
				commit(v)
			}
		default:
			// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep v in a *ui.Signal and pass it
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if ui.Select(&v, f.Options).Disabled(!editable).Changed() {
				commit(v)
			}
		}
	case "string-list", "symbol-list":
		s.stringListEditor(f, commit)
	default:
		// 字面量行内直编；符号引用与 gexp 不是文本值，改写会断布线——
		// 它们的编辑入口是片段编辑器（DESIGN.md 偏好行：每个值都必须有
		// 编辑路径）。引用身份由模型的 Ref 定，词法猜测只管 gexp——
		// 剥了引号的短字符串词法上像符号，猜就是错。
		kind := fieldValueKind(f.Value)
		if f.Ref {
			kind = "symbol"
		} else if kind == "symbol" {
			kind = "string"
		}
		// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		switch kind {
		case "symbol", "gexp":
			ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(f.Value).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
				textButton(locales.ActionViewSnippet()).OnClick(func() {
					if f.ServiceColl != "" {
						s.openSnippet(f.ServiceColl, f.Title)
					} else if f.ID != "" {
						if idx := strings.IndexByte(f.ID, '#'); idx > 0 {
							s.openSnippet(f.ID[:idx], f.Title)
						}
					}
				})
			})
		default:
			s.schemeValueEditor("pf#"+f.ID, f.Value, editable, func(v string) {
				commit(v)
			})
		}
	}
}

// prefFieldGroups 把字段按名称族分组渲染为偏好行：身份/生命周期/进程/
// 其他四组，组内行间 1px 分隔。分组只影响视觉节奏，不改变字段顺序语义；
// 一组为空不渲染该组标题。
func (s *Shell) prefFieldGroups(fields []Field, render func(f Field)) {
	families := []struct {
		name    string
		markers []string
	}{
		{"身份", []string{"provision", "requirement", "documentation"}},
		{"生命周期", []string{"one-shot", "respawn", "auto-start", "start-fast", "fast-start"}},
		{"进程", []string{"start", "stop", "actions", "environment", "directory", "user", "group", "pid", "log"}},
	}
	grouped := make([][]Field, len(families)+1)
	rest := len(families) // 「其他」组的索引
	for _, f := range fields {
		name := strings.ToLower(f.Title)
		placed := -1
		for gi, fam := range families {
			for _, m := range fam.markers {
				if strings.Contains(name, m) {
					placed = gi
					break
				}
			}
			if placed >= 0 {
				break
			}
		}
		if placed < 0 {
			placed = rest
		}
		grouped[placed] = append(grouped[placed], f)
	}
	nonEmpty := 0
	for _, g := range grouped {
		if len(g) > 0 {
			nonEmpty++
		}
	}
	ui.Column().Style(style.Width(style.Fill), style.Gap(16)).Children(func() {
		for gi, g := range grouped {
			if len(g) == 0 {
				continue
			}
			title := ""
			if nonEmpty > 1 {
				if gi < len(families) {
					title = families[gi].name
				} else {
					title = "其他"
				}
			}
			prefGroup(title, func() {
				for ri, f := range g {
					subtitle := ""
					if !f.IsSet {
						subtitle = locales.FieldDefault()
					}
					prefRow(ri == len(g)-1, f.Title, subtitle, func() {
						render(f)
					})
				}
			})
		}
	})
}

// openFieldSnippet 打开字段级的片段编辑器：编辑范围是这个字段的值区间
// 本身，不是整个 define。替换走 config 层的 ReplaceFieldSnippet，标量类型
// 不变才能写入；复合值与机器引用在 config 层被拒绝。
func (s *Shell) openFieldSnippet(f Field) {
	s.config.snippetColl = ""
	s.config.snippetSvcColl = ""
	s.config.snippetField = f.ID
	s.config.snippetTitle = f.Title
	s.config.snippetText = f.Value
	s.config.snippetErr = ""
	s.config.snippetOpen = true
}

// fieldEditor 画字段控件，并在复合值嵌有机器档案键时补一行只读标注。
// 复合值本身仍按 Opaque/append 规则编辑，行内不改机器键。
func (s *Shell) fieldEditor(f Field) {
	if f.CollectionRef != "" {
		// 值只是集合 define 的引用：编辑在集合自己的板块，这里跳转。

		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
			ui.Text(locales.FieldCollectionRefHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
			target := "/config/system"
			if f.CollectionSection != "" {
				target = "/section/" + f.CollectionSection
			}
			textButton(locales.FieldCollectionRefOpen()).OnClick(func() {
				s.router.Push(target)
			})
		})
		return
	}
	s.fieldControl(f)
	if f.Machine == nil {
		s.machineRefsNote(f)
	}
}

// machineRefsNote 标注复合值里嵌着的机器档案键；点击打开机器板块。
func (s *Shell) machineRefsNote(f Field) {
	if len(f.MachineRefsInComposite) == 0 {
		return
	}

	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
		chip(locales.FieldMachineRef(), "")
		ui.Text(locales.FieldMachineRefsComposite(strings.Join(f.MachineRefsInComposite, ", "))).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
		ui.Row().Style(style.Grow(1))
		textButton(locales.FieldMachineRefOpen()).OnClick(func() {
			s.router.Push("/section/machines")
		})
	})
}

// forkexecArgvEditor 画 forkexec start 的结构化 argv：程序只读标注，
// 字符串参数逐条行内编辑，引用/插值参数只读。引用参数可删除但行内不可改值；结构性改动走代码片段。
func (s *Shell) forkexecArgvEditor(f Field) {
	if s.config.listInputs == nil {
		s.config.listInputs = map[string]string{}
	}
	ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Text(locales.ForkexecProgram()).Style(style.FontSize(11), style.FontWeight(style.Bold), style.TextColor(style.Palette.Accent), style.Width(90), style.NoShrink(true))
			ui.Text(f.Argv.Program.Text).Style(style.FontSize(13), style.SingleLine(true), style.Grow(1))
			if f.Argv.Program.Kind != "" && f.Argv.Program.Kind != "string" {
				chip(locales.FieldOpaque(), "")
			}
			if f.Argv.Program.Kind != "" {
				ui.Text(f.Argv.Program.Kind).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			}
		})
		for i, arg := range f.Argv.Args {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(itoa(i+1)).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.Width(22), style.NoShrink(true))
				if arg.Editable {
					key := f.ID + "#argv" + itoa(i)
					if _, ok := s.config.listInputs[key]; !ok {
						s.config.listInputs[key] = arg.Text
					}
					text := s.config.listInputs[key]
					// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
					input := ui.TextInput(&text).Style(style.Width(style.Fill))
					// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
					if input.Changed() {
						s.config.listInputs[key] = text
					}
					// TODO(mygo 1.0): Submitted() is gone: run the code in .OnSubmit(func() { … })
					if input.Submitted() && text != arg.Text {
						s.setForkexecArg(f.ID, i, text)
					}
					textButton("×").OnClick(func() {
						s.removeForkexecArg(f.ID, i)
					})
					return
				}
				ui.Text(arg.Text).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1))
				chip(locales.FieldOpaque(), "")
				if arg.Kind != "" {
					ui.Text(arg.Kind).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
				}
				textButton("×").OnClick(func() {
					s.removeForkexecArg(f.ID, i)
				})
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			key := f.ID + "#argvadd"
			if _, ok := s.config.listInputs[key]; !ok {
				s.config.listInputs[key] = ""
			}
			text := s.config.listInputs[key]
			// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
			input := ui.TextInput(&text).Style(style.Width(style.Fill))
			input.Placeholder(locales.ForkexecArgAdd())
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			if input.Changed() {
				s.config.listInputs[key] = text
			}
			// TODO(mygo 1.0): Submitted() is gone: run the code in .OnSubmit(func() { … })
			if input.Submitted() && strings.TrimSpace(text) != "" {
				s.addForkexecArg(f.ID, strings.TrimSpace(text))
				s.config.listInputs[key] = ""
			}
		})
		ui.Text(locales.ForkexecArgvHint()).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
	})
}

// machineRefEditor 画机器引用字段：值是机器档案里那个键的当前值，编辑
// 写回档案那一处，引用本身不动，因此所有消费点（这里、服务、内核参数）
// 跟着档案一起变。缺键时只读并提示先补键；列表值显示项数，结构在档案
// 源码里改。
func (s *Shell) machineRefEditor(f Field) {
	ref := f.Machine
	ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			chip(locales.FieldMachineRef(), "")
			ui.Text("'"+ref.Key).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			switch {
			case !ref.Found && ref.Required:
				chip(locales.FieldMachineRefMissing(ref.Key), "warn")
			case !ref.Found && ref.Default != "":
				ui.Text(locales.FieldMachineRefDefault(ref.Default)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			case !ref.Found:
				ui.Text(locales.FieldMachineRefUnset()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			}
			textButton(locales.FieldMachineRefOpen()).OnClick(func() {
				s.router.Push("/section/machines")
			})
		})
		switch {
		case !ref.Found:
			// 加键是结构性变更，留在源码里：行内只读并说明缺的是哪个键。
			value := f.Value
			if value == "" {
				value = ref.Default
			}
			// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep value in a *ui.Signal and pass it
			ui.TextInput(&value).Style(style.Width(style.Fill)).Disabled(true)
		case ref.Kind == "list" || ref.Kind == "quote":
			ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(locales.FieldMachineRefList(ref.Count)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				chip(locales.FieldMachineRefListSource(), "")
			})
		case f.Kind == "bool":
			on := f.Value == "#t" || f.Value == "#true"
			ui.Row().Style(style.Align(style.Center), style.Gap(10)).Children(func() {
				// TODO(mygo 1.0): ui.Switch takes a signal in 1.0, not a pointer: keep on in a *ui.Signal and pass it
				// TODO(mygo 1.0): ui.Switch takes a label in 1.0, as Checkbox does: ui.Switch(on, "Label")
				// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if ui.Switch(&on).Changed() {
					s.setFieldText(f.ID, ofBool(on))
				}
				ui.Text(ofBool(on)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			})
		default:
			s.schemeValueEditor("mr#"+f.ID, f.Value, true, func(v string) {
				s.setFieldText(f.ID, v)
			})
		}
		ui.Text(locales.FieldMachineRefHint(ref.File)).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
	})
}

// packageDetails 是包条目的展开区：频道里这个包的元数据。
func (s *Shell) packageDetails(name string) {
	info := s.src.PackageDetails(name)
	ui.Column().Style(style.Width(style.Fill), style.Padding(2, 24, 8, 40), style.Gap(5)).Children(func() {
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if info == nil {
			ui.Text(locales.PackageNoInfo()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			return
		}
		row := func(label, value string) {
			if value == "" {
				return
			}
			ui.Row().Style(style.Width(style.Fill), style.Gap(12)).Children(func() {
				ui.Column().Style(style.Width(110), style.NoShrink(true)).Children(func() {
					ui.Text(label).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				})
				ui.Column().Style(style.Grow(1)).Children(func() {
					ui.Text(value).Style(style.FontSize(12))
				})
			})
		}
		row(locales.ColChannels(), info.Channel+"  "+info.Module)
		row(locales.ColVersion(), info.Version)
		row(locales.MetaLocation(), info.Location)
		row(locales.MetaHomePage(), info.HomePage)
		row(locales.MetaLicense(), info.License)
		row(locales.MetaBuildSystem(), info.BuildSystem)
		row(locales.MetaSynopsis(), info.Synopsis)
		row(locales.MetaDescription(), info.Description)
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if len(info.Inputs) > 0 {
			ui.Row().Style(style.Width(style.Fill), style.Gap(12)).Children(func() {
				ui.Column().Style(style.Width(110), style.NoShrink(true)).Children(func() {
					ui.Text(locales.MetaInputs()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				})
				ui.Column().Style(style.Grow(1)).Children(func() {
					shown := info.Inputs
					if len(shown) > 12 && !s.config.showAllInputs {
						shown = shown[:12]
					}
					ui.Text(strings.Join(shown, "  ")).Style(style.FontSize(12))
					if len(info.Inputs) > 12 && !s.config.showAllInputs {
						// TODO(mygo 1.0): this handler changes s.config.showAllInputs, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
						tonalButton(locales.MetaMoreInputs(fmtInt(len(info.Inputs) - 12))).OnClick(func() {
							s.config.showAllInputs = true
						})
					}
				})
			})
		}
	})
}

// stringListEditor 编辑换行分隔的列表字段：每行一项可删，底部输入框
// 添加；firmware 这类有候选清单的用 Autocomplete 提示。
func (s *Shell) stringListEditor(f Field, commit func(string)) {
	items := splitLines(f.Value)
	// 空列表的具象化「'()」「()」不是条目：过滤掉，下面统一画「空」。
	filtered := items[:0]
	for _, it := range items {
		if it == "()" || it == "'()" {
			continue
		}
		filtered = append(filtered, it)
	}
	items = filtered
	p := paletteOf()
	ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if len(items) > 0 {
			// chip 流：已有项横向排列自动换行，每项可单独删除。控件的
			// 增删对象与值本身的对应关系一目了然（DESIGN.md 偏好行）。
			ui.Row().Style(style.Width(style.Fill), style.Wrap(true), style.Gap(6)).Children(func() {
				for i, item := range items {
					// TODO(mygo 1.0): .Background(p.SurfaceContainerHigh) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Background(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
					ui.Row().Style(style.Align(style.Center), style.Gap(4), style.Padding(3, 4, 4, 10), style.Radius(999), style.Background(p.SurfaceContainerHigh), style.MaxWidth(220)).Children(func() {
						ui.Text(item).Style(style.FontSize(12), style.SingleLine(true))
						ui.ButtonBase().Style(style.Padding(2, 6), style.Radius(999)).Children(func() {
							// TODO(mygo 1.0): .TextColor(p.OnSurfaceVariant) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.TextColor(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
							ui.Text("×").Style(style.FontSize(12), style.TextColor(p.OnSurfaceVariant))
						}).OnClick(func() {
							rest := append(append([]string{}, items[:i]...), items[i+1:]...)
							commit(strings.Join(rest, "\n"))
						})
					})
				}
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			key := f.ID
			if s.config.listInputs == nil {
				s.config.listInputs = map[string]string{}
			}
			text := s.config.listInputs[key]
			var input ui.Element
			if len(f.Options) > 0 {
				// TODO(mygo 1.0): ui.Autocomplete takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
				input = ui.Autocomplete(&text, f.Options).Style(style.Grow(1), style.MinWidth(0))
			} else {
				// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
				input = ui.TextInput(&text).Style(style.Grow(1), style.MinWidth(0))
			}
			input.Placeholder(locales.ListAddPlaceholder())
			if input.Changed() {
				s.config.listInputs[key] = text
			}
			add := tonalButton(locales.ActionAdd())
			// TODO(mygo 1.0): this handler changes s.config.listInputs[key], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			add.Disabled(strings.TrimSpace(text) == "").OnClick(func() {
				item := strings.TrimSpace(text)
				if item != "" {
					commit(strings.Join(append(append([]string{}, items...), item), "\n"))
					s.config.listInputs[key] = ""
				}
			})
		})
	})
}

func splitLines(v string) []string {
	var out []string
	for _, line := range strings.Split(v, "\n") {
		line = strings.TrimSpace(line)
		if line != "" {
			out = append(out, line)
		}
	}
	return out
}

// pluginTitle 是插件页的标题：取声明里的中文名，插件不在时退回 id。
func (s *Shell) pluginTitle(id string) string {
	if ps, ok := s.src.(Plugins); ok {
		for _, st := range ps.Plugins() {
			if st.Plugin.ID == id {
				return st.Plugin.Title.Text(id)
			}
		}
	}
	return id
}

// pagePlugin 渲染一个插件页：scan 报告的 rows 按 section 分组，每行是状态徽标
// 加标题与副标题，下面是详情与动作按钮；scan 或声明失败时整页显示失败原因，
// 这是"宁可是准确空白"里的准确错误，而不是假装插件不存在。
func (s *Shell) pagePlugin(id string) {
	ps, ok := s.src.(Plugins)
	if !ok {
		emptyState(iconAlert(), locales.PluginEmpty(), locales.PluginEmptyHint())
		return
	}
	var st PluginState
	found := false
	for _, cand := range ps.Plugins() {
		if cand.Plugin.ID == id {
			st, found = cand, true
			break
		}
	}
	if !found {
		emptyState(iconAlert(), locales.PageNotFound(), "")
		return
	}
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			reason := st.Plugin.Err
			if st.State.Err != "" {
				reason = st.State.Err
			}
			if reason != "" {
				card(locales.PluginScanFailed(), st.Plugin.Title.Text(id), func() {
					for _, line := range strings.Split(reason, " | ") {
						ui.Text(line).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					}
					textButton(locales.PluginRescan()).OnClick(func() {
						if a := s.act(); a != nil {
							a.Refresh()
						}
					})
				})
				ui.Column().Style(style.Height(20))
				return
			}
			for _, note := range st.State.Report.Notices {
				chip(note.Level+": "+note.Text, pluginTone(note.Level))
			}
			for _, sec := range st.State.Report.Sections {
				section := sec
				card(orDefault(section.Title, section.ID), "", func() {
					for _, row := range section.Rows {
						s.pluginRow(st.Plugin.ID, row)
					}
				})
			}
			if len(st.State.Report.Sections) == 0 {
				emptyState(iconBox(), locales.PluginEmpty(), locales.PluginEmptyHint())
			}
			ui.Column().Style(style.Height(20))
		})
	})
}

// pluginRow 画一行插件报告：状态徽标、标题与副标题、详情、动作按钮。
func (s *Shell) pluginRow(pluginID string, row plugin.Row) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(4), style.Padding(6, 0, 6, 0)).Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(10)).Children(func() {
			ui.Text(orDefault(row.Title, row.ID)).Style(style.FontWeight(style.Bold))
			if row.Status != "" {
				chip(row.Status, pluginTone(row.Status))
			}
			if row.Subtitle != "" {
				ui.Text(row.Subtitle).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			}
			ui.Column().Style(style.Grow(1))
			for _, act := range row.Actions {
				a := act
				tonalButton(s.pluginActionTitle(pluginID, a.Action)).OnClick(func() {
					s.runPluginAction(pluginID, a.Action, a.Args)
				})
			}
		})
		if row.Detail != "" {
			ui.Text(row.Detail).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		}
	})
}

// pluginActionTitle 是按钮上的动作名：声明里的中文名，缺省用 id。
func (s *Shell) pluginActionTitle(pluginID, action string) string {
	if ps, ok := s.src.(Plugins); ok {
		for _, st := range ps.Plugins() {
			if st.Plugin.ID != pluginID {
				continue
			}
			if a, ok := st.Plugin.Action(action); ok {
				return a.Title.Text(action)
			}
		}
	}
	return action
}

// pluginTone 把行状态与通知级别映射成徽标色。
func pluginTone(status string) string {
	switch status {
	case "deployed", "info", "ok":
		return "ok"
	case "partial", "warn":
		return "warn"
	case "error", "failed":
		return "danger"
	}
	return ""
}

// pageSection 渲染一个说明书板块：字段卡片在上，集合（含键值表）在下。
func (s *Shell) pageSection(id string) {
	sec, ok := s.src.(Sectioned)
	if !ok {
		return
	}
	fields := sec.SectionFields(id)
	collections := sec.SectionCollections(id)
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			for _, f := range fields {
				title, doc := f.Title, f.Doc
				card(title, doc, func() {
					s.fieldEditor(f)
				})
			}
			for _, col := range collections {
				s.collectionCard(col, "section")
			}
			if len(fields) == 0 && len(collections) == 0 {
				emptyState(iconConfig(), locales.NoFields(), locales.NoFieldsHint())
			}
			ui.Column().Style(style.Height(20))
		})
	})
}

// appendEditor 编辑复合值字段：每个可编辑锚定列表是一个条目组，
// 引用部分只读展示。
func (s *Shell) appendEditor(f Field) {
	ui.Column().Style(style.Gap(8)).Children(func() {
		for ai, anchor := range f.Anchors {
			if !anchor.Editable {
				if m := anchor.Machine; m != nil {
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						chip(locales.FieldMachineRef(), "")
						ui.Text("'"+m.Key).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
						switch {
						case !m.Found && m.Required:
							chip(locales.FieldMachineRefMissing(m.Key), "warn")
						case !m.Found:
							ui.Text(locales.FieldMachineRefUnset()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						default:
							ui.Text(locales.MachineSliceProvided(m.Count)).Style(style.FontSize(13))
						}
						ui.Row().Style(style.Grow(1))
						textButton(locales.FieldMachineRefOpen()).OnClick(func() {
							s.router.Push("/section/machines")
						})
					})
					continue
				}
				label := anchor.Head
				if label == "" {
					label = locales.AnchorReadonly()
				}
				ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
					ui.Text(label).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
					chip(locales.FieldOpaque(), "")
				})
				continue
			}
			ui.Column().Style(style.Gap(4)).Children(func() {
				for ii, item := range anchor.Items {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(4)).Children(func() {
						// 行内编辑：每条是一个无边框输入框，Enter 提交
						// 改写该项原文；specifications/字符串条目写回时
						// 加引号，与 listInsert 同一约定。
						key := f.ID + "#a" + itoa(ai) + "#i" + itoa(ii)
						if s.config.listInputs == nil {
							s.config.listInputs = map[string]string{}
						}
						if _, ok := s.config.listInputs[key]; !ok {
							s.config.listInputs[key] = item
						}
						value := s.config.listInputs[key]
						// TODO(mygo 1.0): ui.TextInputBase takes a signal in 1.0, not a pointer: keep value in a *ui.Signal and pass it
						base := ui.TextInputBase(&value).Style(style.Grow(1), style.MinWidth(0), style.FontSize(13))
						input := editFrame(base)
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						if input.Changed() {
							s.config.listInputs[key] = value
						}
						// TODO(mygo 1.0): Submitted() is gone: run the code in .OnSubmit(func() { … })
						if input.Submitted() && strings.TrimSpace(value) != item {
							s.config.listInputs[key] = value
							quoted := ii < len(anchor.ItemQuoted) && anchor.ItemQuoted[ii]
							s.listSet(f.ID, ai, ii, strings.TrimSpace(value), quoted)
							delete(s.config.listInputs, key)
						}
						if ii > 0 {
							textButton("↑").OnClick(func() {
								s.listMove(f.ID, ai, ii, ii-1)
							})
						} else {
							ui.Column().Style(style.Width(20))
						}
						if ii < len(anchor.Items)-1 {
							textButton("↓").OnClick(func() {
								s.listMove(f.ID, ai, ii, ii+1)
							})
						} else {
							ui.Column().Style(style.Width(20))
						}
						dangerTextButton(locales.ActionRemove()).OnClick(func() {
							s.listRemove(f.ID, ai, ii)
						})
					})
				}
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					key := f.ID + "#a" + itoa(ai)
					if s.config.listInputs == nil {
						s.config.listInputs = map[string]string{}
					}
					text := s.config.listInputs[key]
					// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep text in a *ui.Signal and pass it
					ui.TextInput(&text).Placeholder(locales.ListAddPlaceholder()).Style(style.Width(style.Fill))
					s.config.listInputs[key] = text
					// TODO(mygo 1.0): this handler changes s.config.listInputs[key], which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
					tonalButton(locales.ActionAdd()).Disabled(strings.TrimSpace(text) == "").OnClick(func() {
						item := strings.TrimSpace(text)
						if item != "" {
							s.listInsert(f.ID, ai, item)
							s.config.listInputs[key] = ""
						}
					})
				})
			})
		}
	})
}

// sortMenuButton 是集合头部的排序入口：弹出菜单选排序方式与方向，
// 选择立即写回。排序只在组内进行，横幅钉住边界不动。
func (s *Shell) sortMenuButton(col Collection) {
	ui.PopoverMenuButton(locales.ActionSort(), func(m *ui.Menu) {
		a := s.act()
		if a == nil {
			return
		}
		apply := func(kind string, desc bool) {
			if err := a.SortCollection(col.ID, kind, desc); err != nil {
				s.config.actionErr = err.Error()
			}
		}
		if m.Item(locales.SortByNameAsc()).Chosen() {
			apply("name", false)
		}
		if m.Item(locales.SortByNameDesc()).Chosen() {
			apply("name", true)
		}
		m.Separator()
		if m.Item(locales.SortByTimeAsc()).Chosen() {
			apply("time", false)
		}
		if m.Item(locales.SortByTimeDesc()).Chosen() {
			apply("time", true)
		}
	})
}

// itemDocIndicator 是条目名旁的注释指示器：条目上方有注释时常显
// 亮色 ?，鼠标指上去 tooltip 显示全文，双击弹出编辑框修改。没有
// 注释的条目平时不显示，行悬停时浮现淡色 ? 作为加注释的入口。
func (s *Shell) itemDocIndicator(col Collection, it Item, hovered bool) {
	// 无注释的条目平时不显示 ?：满屏灰问号是噪音。行悬停时浮现，
	// 加注释的入口仍在；有注释的条目常显亮色。
	if it.Doc == "" && !hovered {
		return
	}

	key := col.ID + "#i" + itoa(it.Index)
	mark := "?"
	row := ui.Row().Style(style.Align(style.Center)).Children(func() {
		tx := ui.Text(mark).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		if it.Doc != "" {
			// TODO(mygo 1.0): .TextColor is an attribute now: put s.TextColor(…) in the element's Style, given a signal or a function of the state
			tx.TextColor(style.Palette.Accent)
		}
	})
	if it.Doc != "" {
		row.Tooltip(it.Doc)
	}
	// TODO(mygo 1.0): DoubleClicked() is gone: use .OnPointer and the event's click count
	if row.DoubleClicked() {
		s.config.itemDocKey = key
		s.config.itemDocOpen = true
		s.config.itemDocErr = ""
		s.config.itemDocDraft = it.Doc
	}
}

// itemDocDialog 是条目注释的编辑框：多行文本域，保存经 SetItemDoc
// 最小字节写回。空文本删除整块注释。
func (s *Shell) itemDocDialog() {
	c := ui.Current()
	if !s.config.itemDocOpen {
		return
	}
	t := c.Theme()
	p := paletteOf()
	key := s.config.itemDocKey
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep s.config.itemDocOpen in a *ui.Signal and pass it
	ui.DialogBase(&s.config.itemDocOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(p.Scrim)
		panel.Width(560).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(locales.ItemDocTitle()).Style(style.FontWeight(style.Bold), style.FontSize(16))
		submit := commentEditor(&s.config.itemDocDraft)
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if s.config.itemDocErr != "" {
			// TODO(mygo 1.0): .TextColor(p.Error) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.TextColor(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
			ui.Text(s.config.itemDocErr).Style(style.FontSize(12), style.TextColor(p.Error))
		}
		ui.Row().Style(style.Align(style.Center), style.Gap(10)).Children(func() {
			ui.Row().Style(style.Grow(1))
			// TODO(mygo 1.0): this handler changes s.config.itemDocOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			tonalButton(locales.ActionCancel()).OnClick(func() {
				s.config.itemDocOpen = false
			})
			commitDoc := func() {
				a := s.act()
				if a == nil {
					return
				}
				// 键的格式是 colID#i<index>；colID 自身含 #，从最后一个 #i 切开。
				coll, idx := splitItemDocKey(key)
				if idx < 0 {
					s.config.itemDocErr = "条目键无效"
					return
				}
				text := strings.TrimRight(s.config.itemDocDraft, "\n")
				var lines []string
				if text != "" {
					lines = strings.Split(text, "\n")
				}
				if err := a.SetItemDoc(coll, idx, lines); err != nil {
					s.config.itemDocErr = err.Error()
				} else {
					s.config.itemDocOpen = false
				}
			}
			// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
			if filledButton(locales.ActionCommit()).Clicked() || submit {
				commitDoc()
			}
		})
		_ = t
	})
}

// splitItemDocKey 把 colID#i<index> 拆回集合与序号。
func splitItemDocKey(key string) (string, int) {
	i := strings.LastIndex(key, "#i")
	if i < 0 {
		return key, -1
	}
	n, err := strconv.Atoi(key[i+2:])
	if err != nil {
		return key[:i], -1
	}
	return key[:i], n
}

// alistValueEditor 编辑键值表一行的值：标量按原类型行内改写，嵌套
// 列表与引用值只读，「代码片段」跳到集合的 define。
func (s *Shell) alistValueEditor(col Collection, it Item) {
	v := it.Sub
	switch it.SubKind {
	case "list", "quote":
		// 嵌套值不显示原文（再压单行也是噪音），只有徽标与片段编辑。
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			chip(locales.AlistValueNested(), "")
			textButton(locales.ActionViewSnippet()).OnClick(func() {
				s.openSnippet(col.ID, col.Title)
			})
		})
		return
	case "bool":
		// 布尔用开关不用文本框；SetPair 类型保持会写回 #t/#f。
		on := v == "#t" || v == "#true"
		ui.Row().Style(style.Align(style.Center), style.Gap(10)).Children(func() {
			// TODO(mygo 1.0): ui.Switch takes a signal in 1.0, not a pointer: keep on in a *ui.Signal and pass it
			// TODO(mygo 1.0): ui.Switch takes a label in 1.0, as Checkbox does: ui.Switch(on, "Label")
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if ui.Switch(&on).Changed() {
				s.setAlistValue(col.ID, it.Index, ofBool(on))
			}
			ui.Text(ofBool(on)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		})
		return
	}
	key := col.ID + "#pair" + itoa(it.Index)
	ui.Row().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
		s.schemeValueEditor(key, v, true, func(text string) {
			s.setAlistValue(col.ID, it.Index, text)
		})
	})
}

// pageFiles 是文件页：左栏 Git 变更清单与全部文件浏览，右栏展示选中的
// 内容——变更的差异与语义摘要，或未变文件的原文。选择按路径跨刷新保持。
func (s *Shell) pageFiles() {
	c := ui.Current()
	root := s.src.Overview().RepoPath
	if root != s.config.fileRepo {
		s.config.fileRepo = root
		s.selectSourceFile("")
	}
	s.syncGitWorkspace()
	// 浏览清单排除已有改动的文件：它们的文本已经过时，内容以变更清单为准。
	changed := map[string]bool{}
	for _, e := range s.src.GitState().Entries {
		changed[e.Path] = true
	}
	var files []string
	for _, path := range s.src.Files() {
		if !changed[path] {
			files = append(files, path)
		}
	}
	query := strings.ToLower(s.config.fileQuery)
	if query != "" {
		var visible []string
		for _, path := range files {
			if strings.Contains(strings.ToLower(path), query) {
				visible = append(visible, path)
			}
		}
		files = visible
	}
	if s.config.codePath != "" && !slices.Contains(files, s.config.codePath) {
		// 浏览的文件出现了改动或离开清单：退回默认视图，避免与变更双份展示。
		s.config.codePath = ""
		s.config.code = nil
	}
	s.config.fileSelected = slices.Index(files, s.config.codePath)
	ui.Row().Style(style.Width(style.Fill), style.Height(style.Fill), style.Align(style.Stretch)).Children(func() {
		ui.Column().Style(style.Height(style.Fill), style.Width(300), style.Padding(12, 12, 12, 12), style.Gap(8)).Children(func() {
			ui.Row().Style(style.Gap(6)).Children(func() {
				// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep s.config.fileQuery in a *ui.Signal and pass it
				ui.TextInput(&s.config.fileQuery).Style(style.Grow(1), style.MinWidth(0))
				textButton(locales.ActionRefresh()).OnClick(func() {
					s.src.RefreshFiles()
					s.refresh()
				})
			})
			if root == "" {
				desc(locales.StatusNoRepo())
			}
			ui.ScrollView().Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
				ui.Column().Style(style.Width(style.Fill), style.Gap(4)).Children(func() {
					// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
					if root != "" {
						s.gitChangesList(root)
						ui.Divider()
					}
					for _, path := range files {
						// TODO(mygo 1.0): c.Key is gone: give an element its key with .Key(k), and keyed rows with ui.For
						c.Key(path)
						s.browseRow(path)
					}
				})
			})
		})
		ui.Column().Style(style.Grow(1), style.Height(style.Fill), style.Padding(12, 12, 12, 0), style.Gap(12)).Children(func() {
			if s.git.selectedPath != "" {
				cardFill("", "", func() { s.gitDiffPane(s.git.root) })
				return
			}
			if s.config.codePath == "" {
				s.filesDefaultView()
				return
			}
			cardFill(s.config.codePath, "", func() {
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if len(s.config.fileDefines) > 0 {
					ui.Row().Style(style.Gap(8)).Children(func() {
						// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep s.config.fileDefine in a *ui.Signal and pass it
						ui.Select(&s.config.fileDefine, s.config.fileDefines).Style(style.Grow(1))
						textButton(locales.ActionEditSnippet()).OnClick(func() {
							s.openSnippet(s.config.codePath+"#"+s.config.fileDefine, s.config.fileDefine)
						})
					})
				}
				if s.config.code != nil {
					editor.View(s.config.code).Grow(1).FillWidth()
				}
			})
		})
	})
}

// browseRow 是文件浏览清单的一行：只读文件的路径，点击选中。
func (s *Shell) browseRow(path string) {
	p := paletteOf()
	row := ui.ButtonBase().Style(style.Width(style.Fill), style.Padding(4, 8), style.Radius(controlRadius)).OnClick(func() {
		s.git.selectedPath = ""
		s.selectSourceFile(path)
	})
	if s.config.codePath == path {
		// TODO(mygo 1.0): .Background is an attribute now: put s.Background(…) in the element's Style, given a signal or a function of the state
		row.Background(p.PrimaryContainer)
	}
	row.Children(func() {
		// FillWidth 的 Row 撑满按钮，文字才不会在按钮里居中。
		ui.Row().Style(style.Width(style.Fill)).Children(func() {
			ui.Text(path).Style(style.FontSize(13), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
		})
	})
}

// filesDefaultView 是右栏的默认视图：待应用配置的语义摘要。与变更清单
// 的两两对比不同，这里对比的是打包结果与系统当前代的 configuration.scm。
func (s *Shell) filesDefaultView() {
	pending := s.src.Pending()
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			card(locales.SectionConfigDiff(), locales.ConfigDiffHint(), func() {
				s.pendingSemCard(pending.System, locales.LayerName("system"))
			})
			if pending.Home.New.Path != "" {
				card(locales.SectionConfigDiff(), "", func() {
					s.pendingSemCard(pending.Home, locales.LayerName("home"))
				})
			}
		})
	})
}

// pendingSemCard 是一层待应用配置的语义摘要卡：无变化明说，有变化逐条列出。
func (s *Shell) pendingSemCard(pair deploy.Comparison, layer string) {
	ui.Text(pair.New.Path+"  ←  "+pair.Old.Path).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
	if pair.New.Text == "" {
		desc(locales.GitDiffLoading())
		return
	}
	if !pair.Changed() {
		ui.Text(locales.SemNoChanges()).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
		return
	}
	entries := semCacheOf(&s.semCache, layer, pair.Old.Text, pair.New.Text)
	// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	if len(entries) == 0 {
		ui.Text(locales.SemNoChanges()).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
		return
	}
	semSummaryLines(entries, 12)
}

// selectSourceFile discards stale completions after another selection or refresh.
func (s *Shell) selectSourceFile(path string) {
	s.config.fileRevision++
	revision := s.config.fileRevision
	s.config.codePath, s.config.code = path, nil
	s.config.fileDefines, s.config.fileDefine = nil, ""
	if path == "" {
		return
	}
	src := s.src
	load := func() func() {
		text, defines, err := src.File(path)
		return func() {
			if s.config.fileRevision != revision || s.config.codePath != path {
				return
			}
			if err != nil {
				s.eventErr = err
				return
			}
			s.config.code = newSourcePreview(text)
			s.config.fileDefines = defines
			if len(defines) > 0 {
				s.config.fileDefine = defines[0]
			}
		}
	}
	updateAfter(load)
}

// oneLine flattens a multi-line source text into a single line for
// inline display: whitespace runs collapse to one space.
func oneLine(s string) string {
	return strings.Join(strings.Fields(s), " ")
}

func ofBool(b bool) string {
	if b {
		return "#t"
	}
	return "#f"
}

// trimList is a helper for fake data.
func trimList(items []string) []string {
	out := items[:0]
	for _, it := range items {
		if strings.TrimSpace(it) != "" {
			out = append(out, it)
		}
	}
	return out
}

func orText(s, fallback string) string {
	if s == "" {
		return fallback
	}
	return s
}
