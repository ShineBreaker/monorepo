// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"slices"
	"strconv"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
	"github.com/shinebreaker/guix-center/internal/plugin"
	"github.com/shinebreaker/guix-center/locales"
)

// configState 的字段分类见 PLAN-migration.md P1：输入草稿与对话框
// 开关是 *ui.Signal；成簇数据是普通字段，改后 touch()；行级编辑态
// 留在行外 map 里（key 稳定，ui.For 行重建不丢）。行内草稿本身是
// 信号，控件直接绑定它，重建行不丢未提交的文本。
type configState struct {
	rev                *ui.Signal[int]
	softwareQuery      *ui.Signal[string]
	serviceQuery       *ui.Signal[string]
	softwareFocus      string // the collection a search result will be added to, "" for the suggestion
	serviceFocus       string
	fileQuery          *ui.Signal[string]
	fileSplit          *ui.Signal[float32] // 文件页左右分栏宽度
	treeExpanded       map[string]bool     // 文件树里展开的目录（键是仓库相对目录路径）
	fileSelected       *ui.Set[string]     // 文件页清单的选中路径
	code               *editor.State
	codePath           string
	fileRepo           string
	fileRevision       uint64
	fileDefines        []string
	fileLocations      []config.DefineLocation
	fileDefine         *ui.Signal[string]
	pendingLine        int // 文件异步加载完成后要滚动定位到的 1-based 行号
	landingOpen        *ui.Signal[bool]
	landingChoices     []string
	landingPick        string
	pendingDiscard     bool
	expandedService    string
	listInputs         map[string]*ui.Signal[string]
	schemeDrafts       map[string]*schemeDraft
	docEditing         map[string]*ui.Signal[bool]
	docFresh           map[string]bool // 刚进入编辑的文档行：第一帧交焦点并把光标放末尾
	snippetOpen        *ui.Signal[bool]
	snippetColl        string
	renameOpen         *ui.Signal[bool]
	renameOld          string
	renameNew          *ui.Signal[string]
	snippetField       string
	snippetSvcColl     string
	snippetSvcIndex    int
	snippetSvcPair     int
	snippetEntryColl   string
	snippetEntryIndex  int
	snippetEntryFile   string
	snippetMissingMods []string
	snippetTitle       string
	snippetText        string
	snippetErr         *ui.Signal[string]
	snippetEd          *editor.State            // 片段对话框的编辑器，打开时懒构造，关闭即弃
	previews           map[string]*editor.State // 集合原文预览，键是集合 ID
	previewRaw         map[string]string        // 预览对应的原文，变了重建
	serviceErr         *ui.Signal[string]
	detailPackage      string
	detailOpen         *ui.Signal[bool]
	domainFold         map[string]bool
	selected           *ui.Signal[map[string]bool]
	classifyTarget     *ui.Signal[string]
	registerOpen       *ui.Signal[bool]
	registerModule     *ui.Signal[string]
	registerTitles     map[string]*ui.Signal[string]
	registerDomains    map[string]*ui.Signal[string]
	registerColls      []string
	registerErr        *ui.Signal[string]
	actionErr          *ui.Signal[string]
	newRepoPath        string
	newDefineName      *ui.Signal[string]
	classifyExpanded   *ui.Signal[bool]            // 批量条归类披露区展开态：紧凑主栏常驻，目标选择按需展开
	serviceShowAll     map[string]*ui.Signal[bool] // 服务展开区「全部参数」开关，键是 rowKey
	selectionErr       *ui.Signal[string]
	itemDocKey         string // 正在编辑注释的条目键（colID#i#index），"" 表示无
	itemDocDraft       *ui.Signal[string]
	itemDocOpen        *ui.Signal[bool]
	itemDocErr         *ui.Signal[string]
	rowChecks          map[string]*ui.Signal[bool] // 行勾选框的镜像信号，selected 是唯一事实来源
	hovers             map[string]*ui.Signal[bool] // 行悬停态：注释入口只在悬停时浮现
	switches           map[string]*ui.Signal[bool] // 布尔字段与「启用」开关的草稿

	// onlineBusy/onlineSubmitted/onlineResults/onlineErr 是软件与服务页联网
	// 搜索的状态，键是 "packages" / "services"：本地索引搜索即输即出，
	// 在线目录必须显式点按钮才查。removeOpen/removeItems 是删除确认框，
	// 任何删除都先落在这里，确认后逆序执行。订阅确认是单独的信号对。
	onlineBusy      map[string]*ui.Signal[bool]
	onlineSeq       map[string]uint64
	onlineSubmitted map[string]string
	onlineResults   map[string][]CatalogResult
	onlineErr       map[string]error
	searchInputs    map[string]ui.Element
	draftSynced     map[string]string
	switchSynced    map[string]bool
	removeOpen      *ui.Signal[bool]
	removeItems     []pendingRemoval
	subscribeOpen   *ui.Signal[bool]
	subscribeResult CatalogResult
	subscribeBusy   *ui.Signal[bool]
	// catalogScroll 是软件与服务页下方滚动区的滚动状态，键同 online*：
	// 查询词变化时滚回顶部，让结果卡片进入视野。
	catalogScroll map[string]*ui.ScrollState
}

// catalogScrollState 取或建软件与服务页的滚动状态，键是 "packages" / "services"。
func (st *configState) catalogScrollState(kind string) *ui.ScrollState {
	if st.catalogScroll == nil {
		st.catalogScroll = map[string]*ui.ScrollState{}
	}
	if sc, ok := st.catalogScroll[kind]; ok {
		return sc
	}
	sc := ui.NewScrollState()
	st.catalogScroll[kind] = sc
	return sc
}

func defaultConfigState() configState {
	return configState{
		rev:              ui.NewSignal(0),
		softwareQuery:    ui.NewSignal(""),
		serviceQuery:     ui.NewSignal(""),
		fileQuery:        ui.NewSignal(""),
		fileSplit:        ui.NewSignal[float32](312),
		treeExpanded:     map[string]bool{},
		fileSelected:     ui.NewSet[string](),
		fileDefine:       ui.NewSignal(""),
		landingOpen:      ui.NewSignal(false),
		snippetOpen:      ui.NewSignal(false),
		renameOpen:       ui.NewSignal(false),
		renameNew:        ui.NewSignal(""),
		detailOpen:       ui.NewSignal(false),
		selected:         ui.NewSignalFunc(map[string]bool{}, nil),
		classifyTarget:   ui.NewSignal(""),
		registerOpen:     ui.NewSignal(false),
		registerModule:   ui.NewSignal(""),
		registerErr:      ui.NewSignal(""),
		removeOpen:       ui.NewSignal(false),
		subscribeOpen:    ui.NewSignal(false),
		subscribeBusy:    ui.NewSignal(false),
		selectionErr:     ui.NewSignal(""),
		snippetErr:       ui.NewSignal(""),
		actionErr:        ui.NewSignal(""),
		newDefineName:    ui.NewSignal(""),
		classifyExpanded: ui.NewSignal(false),
		itemDocDraft:     ui.NewSignal(""),
		itemDocErr:       ui.NewSignal(""),
		itemDocOpen:      ui.NewSignal(false),
		serviceErr:       ui.NewSignal(""),
		docFresh:         map[string]bool{},
	}
}

// touch 发布数据字段的变化，见 PLAN-migration.md P1。
func (st *configState) touch() {
	if st.rev != nil {
		st.rev.Update(func(n int) int { return n + 1 })
	}
}

// reset 在换仓库时清空仓库态：数据字段归零，行草稿与预览丢弃，打开的
// 对话框关闭。信号实例一个不换——页面控件与对话框在挂载时捕获这批
// 实例，整批替换会让它们永久失去绑定。fileSplit 是窗口级的用户偏好，
// 不换仓库地保留。
func (st *configState) reset() {
	*st = configState{
		rev:              st.rev,
		softwareQuery:    st.softwareQuery,
		serviceQuery:     st.serviceQuery,
		fileQuery:        st.fileQuery,
		fileSplit:        st.fileSplit,
		fileSelected:     st.fileSelected,
		fileDefine:       st.fileDefine,
		landingOpen:      st.landingOpen,
		snippetOpen:      st.snippetOpen,
		renameOpen:       st.renameOpen,
		renameNew:        st.renameNew,
		snippetErr:       st.snippetErr,
		serviceErr:       st.serviceErr,
		detailOpen:       st.detailOpen,
		selected:         st.selected,
		classifyTarget:   st.classifyTarget,
		registerOpen:     st.registerOpen,
		registerModule:   st.registerModule,
		registerErr:      st.registerErr,
		selectionErr:     st.selectionErr,
		actionErr:        st.actionErr,
		newDefineName:    st.newDefineName,
		classifyExpanded: st.classifyExpanded,
		itemDocDraft:     st.itemDocDraft,
		itemDocErr:       st.itemDocErr,
		itemDocOpen:      st.itemDocOpen,
		removeOpen:       st.removeOpen,
		subscribeOpen:    st.subscribeOpen,
		subscribeBusy:    st.subscribeBusy,
	}
	st.softwareQuery.Set("")
	st.serviceQuery.Set("")
	st.fileQuery.Set("")
	st.fileDefine.Set("")
	st.landingOpen.Set(false)
	st.snippetOpen.Set(false)
	st.renameOpen.Set(false)
	st.renameNew.Set("")
	st.snippetErr.Set("")
	st.serviceErr.Set("")
	st.detailOpen.Set(false)
	st.selected.Set(map[string]bool{})
	st.classifyTarget.Set("")
	if st.classifyExpanded != nil {
		st.classifyExpanded.Set(false)
	}
	st.registerOpen.Set(false)
	st.registerModule.Set("")
	st.registerErr.Set("")
	st.selectionErr.Set("")
	st.actionErr.Set("")
	st.newDefineName.Set("")
	st.itemDocDraft.Set("")
	st.itemDocErr.Set("")
	st.itemDocOpen.Set(false)
	for _, k := range st.fileSelected.PeekKeys() {
		st.fileSelected.Delete(k)
	}
	st.fileRevision++
	st.touch()
}

// editFlag 取或建一行的编辑态开关：行编辑态按 key 存在行外，
// 行重建不丢编辑状态。
func (st *configState) editFlag(key string) *ui.Signal[bool] {
	if st.docEditing == nil {
		st.docEditing = map[string]*ui.Signal[bool]{}
	}
	if sig, ok := st.docEditing[key]; ok {
		return sig
	}
	sig := ui.NewSignal(false)
	st.docEditing[key] = sig
	return sig
}

// draftValue 取或建一行草稿信号，初值是模型原文。控件直接绑定它，
// 不需要逐帧把草稿拄回字段。
func (st *configState) draftValue(key, text string) *ui.Signal[string] {
	if st.listInputs == nil {
		st.listInputs = map[string]*ui.Signal[string]{}
	}
	if st.draftSynced == nil {
		st.draftSynced = map[string]string{}
	}
	if sig, ok := st.listInputs[key]; ok {
		return sig
	}
	sig := ui.NewSignal(text)
	st.listInputs[key] = sig
	st.draftSynced[key] = text
	return sig
}

// draftText 读一行草稿的当前值，没有草稿时为空串。
func (st *configState) draftText(key string) string {
	if sig, ok := st.listInputs[key]; ok && sig != nil {
		return sig.Peek()
	}
	return ""
}

// switchFlag 取或建一个开关草稿信号：布尔控件绑定它，提交时读回。
func (st *configState) switchFlag(key string, on bool) *ui.Signal[bool] {
	if st.switches == nil {
		st.switches = map[string]*ui.Signal[bool]{}
	}
	if st.switchSynced == nil {
		st.switchSynced = map[string]bool{}
	}
	if sig, ok := st.switches[key]; ok {
		return sig
	}
	sig := ui.NewSignal(on)
	st.switches[key] = sig
	st.switchSynced[key] = on
	return sig
}

// dropSyncedDrafts releases draft and switch signals that match their last
// synced model value so Undo/Restore/external reloads refresh controls cleanly
// without mutating signals inside a view body.
func (st *configState) dropSyncedDrafts() {
	for k, sig := range st.listInputs {
		if prev, seen := st.draftSynced[k]; seen && sig != nil && sig.Peek() == prev {
			delete(st.listInputs, k)
			delete(st.draftSynced, k)
		}
	}
	for k, sig := range st.switches {
		if prev, seen := st.switchSynced[k]; seen && sig != nil && sig.Peek() == prev {
			delete(st.switches, k)
			delete(st.switchSynced, k)
		}
	}
}

// showAllFields 取或建某条服务展开区「全部参数」的开关：默认 false
// 只列已自定义的参数，点「全部参数」翻为 true。
func (st *configState) showAllFields(rowKey string) *ui.Signal[bool] {
	if st.serviceShowAll == nil {
		st.serviceShowAll = map[string]*ui.Signal[bool]{}
	}
	if sig, ok := st.serviceShowAll[rowKey]; ok {
		return sig
	}
	sig := ui.NewSignal(false)
	st.serviceShowAll[rowKey] = sig
	return sig
}

// hoverFlag 取或建一行的悬停态信号。行悬停只影响注释入口是否浮现。
func (st *configState) hoverFlag(key string) *ui.Signal[bool] {
	if st.hovers == nil {
		st.hovers = map[string]*ui.Signal[bool]{}
	}
	if sig, ok := st.hovers[key]; ok {
		return sig
	}
	sig := ui.NewSignal(false)
	st.hovers[key] = sig
	return sig
}

// rowCheck 取或建一行勾选框的镜像信号。真值在 selected 里，镜像只
// 供 ui.Checkbox 绑定；selected 变化时由页面的 Watch 推回镜像。
func (st *configState) rowCheck(key string) *ui.Signal[bool] {
	if st.rowChecks == nil {
		st.rowChecks = map[string]*ui.Signal[bool]{}
	}
	if sig, ok := st.rowChecks[key]; ok {
		return sig
	}
	// 初值取当前选中集：预置选中的行（截图与测试）直接显示勾上。
	sig := ui.NewSignal(st.selected.Peek()[key])
	st.rowChecks[key] = sig
	return sig
}

// setRowSelected 把一个行的勾选写进 selected。map 按值替换：selected
// 用引用不等判定通知，原地改不触发。
func (s *Shell) setRowSelected(key string, on bool) {
	s.config.selected.Update(func(m map[string]bool) map[string]bool {
		out := make(map[string]bool, len(m)+1)
		for k, v := range m {
			out[k] = v
		}
		if on {
			out[key] = true
		} else {
			delete(out, key)
		}
		return out
	})
}

// openSnippet opens the writable source dialog on a collection's define.
func (s *Shell) openSnippet(collID, title string) {
	s.config.snippetColl = collID
	s.config.snippetField = ""
	s.config.snippetSvcColl = ""
	s.config.snippetEntryColl = ""
	s.config.snippetEntryFile = ""
	s.config.snippetMissingMods = nil
	s.config.snippetTitle = title
	s.config.snippetEd = nil
	s.config.snippetText = s.src.SourceSnippet(collID)
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(true)
}

// sourcePreview 挂一段配置原文的只读预览：同 key 原文变了才重建编辑器，
// 其余复用 textview 的预览构造器与容器。
func (s *Shell) sourcePreview(key, text string) {
	if s.config.previews == nil {
		s.config.previews = map[string]*editor.State{}
	}
	if s.config.previewRaw == nil {
		s.config.previewRaw = map[string]string{}
	}
	if st := s.config.previews[key]; st == nil || s.config.previewRaw[key] != text {
		s.config.previews[key] = newSourcePreview(text)
		s.config.previewRaw[key] = text
	}
	sourcePreviewBox(s, key)
}

// catalogSearchCard 渲染软件与服务页共用的一体化可变形悬浮搜索壳：
// 静息态无描边无阴影融入 MD3E 柔和表面层级；滚动、聚焦或输入时经弹簧动画
// 平滑抬升并由完整胶囊（28px）形变为展开卡片（20px），结果区在壳内无缝展开
// 且不重置或挤压背景集合列表。
func (s *Shell) catalogSearchCard(kind string, scroll *ui.ScrollState) {
	query := s.config.softwareQuery
	placeholder := locales.GetAppsEmpty()
	if kind == "services" {
		query = s.config.serviceQuery
		placeholder = "搜索服务名称或关键词，例如 openssh、cups、syncthing…"
	}
	ui.Box().Style(
		style.Position(style.Sticky),
		style.Top(padInset),
		style.ZIndex(zLayerSheet),
		style.Width(style.Fill),
		style.Height(searchBarHeight),
		style.Background(style.Transparent),
	).PassThrough(true).Children(func() {
		ui.Column().Style(
			style.Position(style.Absolute),
			style.Top(space0),
			style.Left(space0),
			style.Right(space0),
			style.Padding(space0, pagePadding),
			style.Align(style.Center),
		).PassThrough(true).Children(func() {
			capsuleFocused := ui.NewSignal(false)
			capsuleHovered := ui.NewSignal(false)
			hasQuery := func() bool { return strings.TrimSpace(query.Get()) != "" }
			isFloating := func() bool { return scroll != nil && scroll.Y() > 8 }
			isElevated := func() bool { return isFloating() || capsuleFocused.Get() || hasQuery() }

			var ti *ui.TextInputElement
			shell := ui.Column().Style(
				style.Width(style.Fill),
				style.MaxWidth(searchMaxWidth),
				style.Overflow(style.Clip),
				style.BorderWidth(borderThin),
				style.Radius(func() float32 {
					if hasQuery() {
						return cardRadius
					}
					return sheetRadius
				}),
				style.Background(func() style.Color {
					if isElevated() {
						return fillOverlay()
					}
					if capsuleHovered.Get() {
						return fillSearchHover()
					}
					return fillSearchRest()
				}),
				style.BorderColor(func() style.Color {
					if capsuleFocused.Get() {
						return palPrimary()
					}
					if isFloating() || hasQuery() {
						return borderHairline()
					}
					return style.Transparent
				}),
				style.Shadow(func() []style.BoxShadow {
					if hasQuery() {
						return shadowSheet()
					}
					if isFloating() || capsuleFocused.Get() {
						return shadowSearchFloat()
					}
					return shadowNone
				}),
				ui.Animate(trSearchShell),
			).OnHover(func(h bool) {
				capsuleHovered.Set(h)
			}).OnKey(func(ev ui.KeyEvent) bool {
				if ev.Key != ui.KeyEscape || (ti != nil && ti.Composing()) {
					return false
				}
				if query.Peek() == "" {
					return false
				}
				query.Set("")
				return true
			})

			shell.Children(func() {
				ui.Row().Style(
					style.Width(style.Fill),
					style.MinHeight(searchBarHeight),
					style.Padding(space0, gapTight, space0, cardPadding),
					style.Align(style.Center),
					style.Gap(gapTight),
				).Children(func() {
					ui.Icon(iconSearch()).Style(
						iconSize(iconMD),
						style.NoShrink(true),
						style.TextColor(func() style.Color {
							if capsuleFocused.Get() || hasQuery() {
								return palPrimary()
							}
							return textSecondary()
						}),
						ui.Animate(trEffect),
					)
					ti = ui.TextInput(query)
					ti.OnFocus(func(f bool) { capsuleFocused.Set(f) })
					ti.Placeholder(placeholder)
					ti.Style(
						style.Grow(1),
						style.MinWidth(0),
						style.MinHeight(40),
						style.Background(style.Transparent),
						style.BorderWidth(borderNone),
						style.Padding(padControlY, space0),
						style.TextAlign(style.Start),
						textStyleBody(),
					)
					if s.config.searchInputs == nil {
						s.config.searchInputs = map[string]ui.Element{}
					}
					s.config.searchInputs[kind] = ti.Element
					onSubmitSafe(ti, func() {
						q := strings.TrimSpace(query.Peek())
						// 意图驱动：本地索引没有命中时，回车直接去在线目录搜。
						if q != "" && len(s.src.Search(kind, q)) == 0 {
							s.searchOnline(kind)
						}
					})
					ti.OnKey(func(ev ui.KeyEvent) bool {
						if ev.Key != ui.KeyEscape || ti.Composing() {
							return false
						}
						if query.Peek() == "" {
							return false
						}
						query.Set("")
						return true
					})
					ui.Show(func() bool { return !hasQuery() }, func() {
						ui.Row().Style(style.Padding(space0, gapAtom, space0, space0), searchControlMotion()).Children(func() {
							kbdBadge("/")
						})
					})
					ui.Show(hasQuery, func() {
						ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom), searchControlMotion()).Children(func() {
							clearBtn := ui.ButtonBase().Label("清空搜索").Tooltip("清空搜索 (Esc)").Style(
								style.MinWidth(minHeightControl),
								style.MinHeight(minHeightControl),
								style.Align(style.Center),
								style.Justify(style.Center),
								style.Radius(buttonPillRadius),
								style.Background(style.Transparent),
								style.Hover(style.Background(stateHover)),
								style.Pressed(style.Background(statePressed), style.Scale(0.92)),
								ui.Animate(trButton),
							).OnClick(func() { query.Set("") })
							clearBtn.Children(func() {
								ui.Icon(iconClose).Style(iconSize(iconSM), style.TextColor(textSecondary))
							})
							loadingButton(locales.ActionOnlineSearch(), false, func() bool {
								return s.onlineBusyFor(kind).Get()
							}, func() bool {
								return strings.TrimSpace(query.Get()) == ""
							}, func() {
								s.searchOnline(kind)
							})
						})
					})
				})
				ui.Show(hasQuery, func() {
					ui.Column().Style(style.Width(style.Fill), searchResultsMotion()).Children(func() {
						ui.Box().Style(style.Width(style.Fill), style.Padding(space0, cardPadding)).Children(func() {
							ui.Box().Style(style.Width(style.Fill), style.Height(borderThin), style.Background(dividerSubtle))
						})
						ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(searchResultsMaxHeight)).Children(func() {
							ui.Column().Style(style.Width(style.Fill), style.Padding(gapTight, gapTight, padInset, gapTight), style.Gap(segGap)).Children(func() {
								ui.Dynamic(func() {
									_ = s.modelRev.Get()
									_ = s.srcRev.Get()
									_ = s.config.rev.Get()
									s.catalogResults(kind)
								})
							})
						})
					})
				})
			})
		})
	})
}

// catalogPage 渲染软件与服务页共用的单滚动区外壳：根 Column 严格保持
// 3 个直接子元素（页眉、Sticky 悬浮搜索壳、集合列表容器），确保
// MyGo zmode 仅影响顶层，保留集合列表 O(log N) flowIndex 裁剪性能。
func (s *Shell) catalogPage(kind string, header func(), collections func()) {
	scroll := s.config.catalogScrollState(kind)
	ui.ScrollView().TrackScroll(scroll).ScrollbarInsets(style.Pad(68, 0, 0)).Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding, pagePadding, cardGap, pagePadding)).Children(func() {
				header()
			})
			s.catalogSearchCard(kind, scroll)
			ui.Column().Style(style.Width(style.Fill), style.Padding(cardPadding, pagePadding, pagePadding, pagePadding), style.Gap(cardGap)).Children(func() {
				collections()
			})
		})
	})
}

// pageSoftware: the catalog search pinned at the top, the package
// collections in the scrolling area below.
func (s *Shell) pageSoftware() {
	s.catalogPage("packages", func() {
		pageHeader(locales.NavSoftware(), "", func() {
			iconTextButton(iconBook, "软件包手册", func() {
				s.openDocNode(guixdoc.ManualGuix, "Package Management", "", true)
			})
		})
	}, func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			ui.Dynamic(func() {
				_ = s.modelRev.Get()
				_ = s.srcRev.Get()
				collections := s.src.Collections()
				if len(collections) == 0 {
					emptyStateAction(iconSearch(), locales.NoCollections(), "可以通过上方搜索添加第一个软件包，系统会自动建立基础集合。", "软件包手册", func() {
						s.openDocNode(guixdoc.ManualGuix, "Package Management", "", true)
					}, "", nil)
				}
				for _, col := range collections {
					if col.Kind != "packages" {
						continue
					}
					s.collectionCard(col, "packages")
				}
			})
		})
	})
}

// pageServices: service collections as switchable rows, plus the catalog.
func (s *Shell) pageServices() {
	// 选中集是唯一事实来源：行内勾选框是它的镜像。批量移除、批量聚类
	// 与模型重载会按值替换这个 map，镜像在这里退回。
	ui.WatchFunc(func() map[string]bool { return s.config.selected.Get() }, func(now, was map[string]bool) {
		for key, sig := range s.config.rowChecks {
			if sig.Peek() != now[key] {
				sig.Set(now[key])
			}
		}
	}, func(a, b map[string]bool) bool { return false })
	s.catalogPage("services", func() {
		pageHeader(locales.NavServices(), "", func() {
			tonalIconButton(iconCode, "添加自定义 / 扩展服务", func() {
				s.openServiceWizard(config.SimpleFileMap, "home")
			})
			iconTextButton(iconBook, "服务手册", func() {
				s.openDocNode(guixdoc.ManualGuix, "Services", "", true)
			})
		})
	}, func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			ui.Dynamic(func() {
				_ = s.modelRev.Get()
				_ = s.srcRev.Get()
				shown := 0
				for _, col := range s.src.Collections() {
					if col.Kind != "services" && col.Modify == nil {
						continue
					}
					shown++
					s.collectionCard(col, "services")
				}
				if shown == 0 {
					emptyStateAction(iconServer(), locales.NoCollections(), "可以通过上方搜索或向导添加第一个服务。", "添加自定义 / 扩展服务", func() {
						s.openServiceWizard(config.SimpleFileMap, "home")
					}, "服务手册", func() {
						s.openDocNode(guixdoc.ManualGuix, "Services", "", true)
					})
				}
			})
		})
	})
	// 选中期间悬浮批量条盖在内容上方：不在文档流里占位，滚动时始终
	// 钉在窗口底部中央。
	ui.Show(func() bool { return len(s.config.selected.Get()) > 0 }, func() {
		s.selectionOverlay()
	})
}

// catalogResults 渲染软件与服务页共用的目录搜索结果区：实时命中计数、
// 联网检索的确定性加载文案、可重试的错误横幅、可行动的空结果态，以及
// 逐条结果行。乐观添加的条目当帧换成「已添加」胶囊，消除重复点击。
// 两个页面共享这一条渲染路径，结果行的形态差异只在包与服务两类之间。
func (s *Shell) catalogResults(kind string) {
	querySig := s.config.softwareQuery
	if kind == "services" {
		querySig = s.config.serviceQuery
	}
	q := strings.TrimSpace(querySig.Get())
	busy := s.onlineBusyFor(kind).Get()
	if q == "" {
		return
	}
	if busy {
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0)).Children(func() {
			ui.Spinner()
			ui.Text("正在检索在线目录「" + q + "」…").Style(textStyleLabelMuted())
		})
	} else if err := s.config.onlineErr[kind]; err != nil && s.config.onlineSubmitted[kind] == q {
		inlineBanner("danger", "在线目录搜索失败", err.Error(), "重试", func() { s.searchOnline(kind) }, nil)
	}
	results, localCount := s.catalogMergedWithCount(kind)
	onlineCount := len(results) - localCount
	countLine := "本地索引找到 " + itoa(localCount) + " 项"
	if onlineCount > 0 {
		countLine += "，其中在线目录 " + itoa(onlineCount) + " 项"
	}
	ui.Text(countLine).Style(textStyleCaption(), style.Padding(gapAtom, padInset, gapTight, padInset))
	clearQuery := func() { querySig.Set("") }
	if len(results) == 0 && !busy {
		title := "未找到匹配的软件包"
		if kind == "services" {
			title = "未找到匹配的服务"
		}
		if s.config.onlineSubmitted[kind] == q {
			// 本地与联网都查过仍为空：下一步意图只剩清空重搜。
			emptyStateAction(iconSearch(), title, "本地频道索引与在线目录都没有「"+q+"」。", "清空搜索", clearQuery, "", nil)
		} else {
			emptyStateAction(iconSearch(), title, "本地频道索引中没有「"+q+"」，可以尝试联网检索社区目录。", "联网搜索「"+q+"」", func() { s.searchOnline(kind) }, "清空搜索", clearQuery)
		}
		return
	}
	for _, r := range results {
		// 乐观添加的读取必须直接在 Dynamic 体内：嵌进 Children 闭包
		// 等于在只跑一次的视图体里读信号，mygo vet 会报，运行期也不跟踪。
		optimisticAdded := s.isOptimisticallyAdded(kind, r.Name)
		var meta []string
		if kind == "packages" && r.Version != "" {
			meta = append(meta, r.Version)
		}
		if r.Channel != "" {
			meta = append(meta, r.Channel)
		}
		if kind == "packages" && r.Category != "" {
			meta = append(meta, r.Category)
		}
		if r.Online {
			meta = append(meta, locales.CatalogOnline())
		}
		if kind == "services" && !r.Extension && r.NeedsConfig {
			meta = append(meta, locales.ServiceNeedsConfig())
		}
		metaText := strings.Join(meta, " · ")
		rowIcon := iconBox()
		if kind == "services" {
			rowIcon = iconServer()
		}
		ui.Row().Style(
			style.Width(style.Fill),
			style.Align(style.Center),
			style.Gap(cardGap),
			style.Padding(padRowY, padInset),
			style.Radius(wellRadius),
			style.Background(style.Transparent),
			style.Hover(style.Background(stateHover)),
			ui.Animate(trNav),
		).Children(func() {
			ui.Box().Style(
				style.Width(searchIconBoxSize),
				style.Height(searchIconBoxSize),
				style.NoShrink(true),
				style.Radius(controlRadius),
				style.Background(fillSearchRest),
				style.Align(style.Center),
				style.Justify(style.Center),
			).Children(func() {
				ui.Icon(rowIcon).Style(iconSize(iconMD), style.TextColor(textSecondary))
			})
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Text(r.Name).Style(textStyleBodySemibold())
					if metaText != "" {
						ui.Text(metaText).Style(textStyleCaption())
					}
					if kind == "services" && r.Extension {
						chip("扩展服务", "accent")
					}
				})
				ui.Text(r.Synopsis).Style(textStyleLabelMuted(), style.SingleLine(true), style.Ellipsis("…"))
			})
			// 右侧状态区独立成列，避免与相邻行挤压重叠。乐观添加的
			// 条目在写入落地前以「已添加」胶囊占位，不重复接受点击。
			ui.Column().Style(style.Align(style.End), style.Gap(gapAtom)).Children(func() {
				switch {
				case kind == "services" && r.Extension:
					resName := r.Name
					tonalButton("配置向导").OnClick(func() {
						sc, layer, ok := wizardScenarioForServiceType(resName)
						if !ok {
							sc, layer = config.SimpleFileMap, "system"
						}
						s.openServiceWizard(sc, layer)
					})
				case r.Added:
					dangerTextButton(locales.ActionRemove()).OnClick(func() {
						s.removeConfigured(kind, r)
					})
				case optimisticAdded:
					chip("已添加", "ok")
				default:
					if kind == "packages" && r.Installed {
						chip(locales.CatalogInstalled(), "")
					}
					tonalButton(locales.ActionAdd()).OnClick(func() {
						s.addCatalogEntry(kind, r)
					})
				}
			})
		})
	}
}

// openRegisterDialog collects the distinct collections the selection
// covers and seeds their registration rows. Already-registered and
// non-registrable collections are dropped here; an empty remainder is
// reported in the bar instead of opening an empty dialog.
func (s *Shell) openRegisterDialog() {
	seen := map[string]bool{}
	var colls []string
	selection := s.config.selected.Peek()
	for _, col := range s.src.Collections() {
		if col.Define == "" || col.Descriptor != "" {
			continue
		}
		prefix := col.ID + "#"
		for key := range selection {
			if len(key) > len(prefix) && key[:len(prefix)] == prefix && !seen[col.ID] {
				seen[col.ID] = true
				colls = append(colls, col.ID)
			}
		}
	}
	if len(colls) == 0 {
		s.config.selectionErr.Set(locales.BatchRegisterEmpty())
		return
	}
	s.config.registerColls = colls
	s.config.registerTitles = map[string]*ui.Signal[string]{}
	s.config.registerDomains = map[string]*ui.Signal[string]{}
	for _, id := range colls {
		s.config.registerTitles[id] = ui.NewSignal("")
		s.config.registerDomains[id] = ui.NewSignal("")
		// 领域下拉的选中草稿每次摆开重播种：上回的选择不跟进来。
		delete(s.config.listInputs, "regdom#"+id)
		for _, col := range s.src.Collections() {
			if col.ID == id {
				s.config.registerTitles[id].Set(col.Title)
				break
			}
		}
	}
	s.config.registerModule.Set("")
	s.config.registerErr.Set("")
	s.config.registerOpen.Set(true)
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
		s.config.registerErr.Set(locales.DomainSelectError())
		return
	}
	if s.config.registerModule.Get() == "" {
		s.config.registerErr.Set(locales.BatchRegisterPickModule())
		return
	}
	regs := make([]config.Registration, 0, len(s.config.registerColls))
	for _, id := range s.config.registerColls {
		regs = append(regs, config.Registration{
			CollectionID: id,
			ModuleID:     s.config.registerModule.Get(),
			Title:        strings.TrimSpace(s.config.registerTitles[id].Get()),
			Domain:       s.config.registerDomains[id].Get(),
		})
	}
	prevSel := s.config.selected.Peek()
	s.config.registerErr.Set("")
	s.config.registerOpen.Set(false)
	s.config.selected.Set(map[string]bool{})
	s.recordUndoableAsync("已登记 "+itoa(len(regs))+" 个集合", func() {
		s.config.selected.Set(prevSel)
		s.config.registerOpen.Set(true)
	}, func() error {
		return a.RegisterCollections(regs)
	})
}

// selectionOverlay 是服务勾选期间的悬浮批量条：窗口底部居中、带阴影、
// 盖在页面内容之上，滚动不随内容移动。底层容器 PassThrough，不拦截
// 卡片区域的点击；条本身照常接收输入。
func (s *Shell) selectionOverlay() {
	ui.Overlay(func() {
		ui.Row().Style(style.Position(style.Absolute), style.ZIndex(zLayerSheet), style.Left(space0), style.Top(space0), style.Right(space0), style.Bottom(space0), style.Justify(style.Center), style.Align(style.End), style.Padding(space0, space0, floatMargin, space0), sheetMotion()).PassThrough(true).Children(func() {
			bar := ui.Box().Style(style.MinWidth(480), style.Padding(padInset, cardPadding), style.Radius(sheetRadius), elevSheet()).OnKey(func(ev ui.KeyEvent) bool {
				if ev.Key != ui.KeyEscape {
					return false
				}
				s.config.selected.Set(map[string]bool{})
				s.config.selectionErr.Set("")
				return true
			})
			bar.Children(func() {
				// 条内文字与按钮都随选择集重算：整条进 Dynamic，选择集变了
				// 才重建条内子树；新 define 名输入在 Show 子树里，选择集
				// 不动时它照常保有输入焦点。
				ui.Dynamic(func() {
					_ = s.config.rev.Get()
					count := len(s.config.selected.Get())
					expanded := s.config.classifyExpanded.Get()
					targetSet := s.config.classifyTarget.Get() != ""
					ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
						// 主栏常驻单行：已选计数、归类披露开关、登记、批量移除与取消。
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
							ui.Text(locales.BatchSelectedHint(itoa(count))).Style(textStyleLabelMuted(), style.NoShrink(true))
							toggleLabel := "归类到…"
							disclosed := expanded || targetSet
							if disclosed {
								toggleLabel = "收起"
							}
							tonalButton(toggleLabel).OnClick(func() {
								s.config.classifyExpanded.Set(!disclosed)
								if disclosed {
									// 收起同时丢弃未执行的归类目标草稿，避免残留状态。
									s.config.classifyTarget.Set("")
									s.config.newDefineName.Set("")
								}
							})
							ui.Row().Style(style.Grow(1))
							textButton(locales.BatchRegister()).OnClick(func() {
								s.openRegisterDialog()
							})
							dangerTextButton(locales.BatchRemove(itoa(count))).OnClick(func() {
								s.removeSelected()
							})
							textButton(locales.ActionCancel()).OnClick(func() {
								s.config.selected.Set(map[string]bool{})
								s.config.selectionErr.Set("")
							})
						})
						ui.Show(func() bool { return s.config.selectionErr.Get() != "" }, func() {
							ui.Text(func() string { return locales.DomainSelectError() + s.config.selectionErr.Get() }).Style(textStyleLabelDanger())
						})
						// 归类披露区：手动展开、已选目标（如命令面板预设新领域）时自动
						// 展开；空选中集的退化预览态（只出现在离屏渲染与测试）同样
						// 全量展开，真实使用中选中集非空才挂这条批量条。
						if expanded || targetSet || count == 0 {
							ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
								ui.Text(locales.BatchClassifyLabel()).Style(textStyleLabelMuted(), style.NoShrink(true))
								valueSelect(s.config.classifyTarget, s.classifyTargets())
								ui.Show(func() bool { return strings.HasSuffix(s.config.classifyTarget.Get(), locales.BatchClassifyNew()) }, func() {
									valueInput(s.config.newDefineName).Placeholder(locales.BatchClassifyPrompt()).Style(style.Width(220))
								})
								filledButton(locales.BatchClassifyGo()).Disabled(func() bool { return s.config.classifyTarget.Get() == "" }).OnClick(func() {
									s.classifySelected()
								})
							})
						}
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
	for key := range s.config.selected.Peek() {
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
	target := s.config.classifyTarget.Get()
	if target == "" {
		return
	}
	refs := make(map[string][]config.ServiceRef)
	selection := s.config.selected.Peek()
	for _, col := range s.src.Collections() {
		for _, group := range col.Groups {
			for _, item := range group.Items {
				if !selection[col.ID+"#"+itoa(item.Index)] {
					continue
				}
				refs[col.Layer] = append(refs[col.Layer], config.ServiceRef{CollectionID: col.ID, Index: item.Index})
			}
		}
	}
	if len(refs) == 0 {
		s.config.selectionErr.Set(locales.DomainSelectEmpty())
		return
	}
	a := s.act()
	if a == nil {
		s.config.selectionErr.Set(locales.DomainSelectError())
		return
	}
	// 目标串形如「lib/system/networking.scm › %system-network-services」。
	idx := strings.LastIndex(target, " › ")
	if idx < 0 {
		s.config.selectionErr.Set(locales.DomainSelectError() + target)
		return
	}
	file, define := target[:idx], target[idx+3:]
	if define == locales.BatchClassifyNew() {
		define = strings.TrimSpace(s.config.newDefineName.Get())
		if define == "" {
			s.config.selectionErr.Set(locales.BatchClassifyPrompt())
			return
		}
	}
	prevSel := s.config.selected.Peek()
	s.config.selected.Set(map[string]bool{})
	s.config.selectionErr.Set("")
	s.config.classifyTarget.Set("")
	isNew := strings.HasSuffix(target, locales.BatchClassifyNew())
	s.recordUndoableAsync("已归类选中服务", func() {
		s.config.selected.Set(prevSel)
	}, func() error {
		for layer, items := range refs {
			// 新建目标按层各建一个 define：system 层与 home 层分文件。
			df := define
			f := file
			if isNew {
				f = "lib/system/services.scm"
				if layer == "home" {
					f = "lib/home/services.scm"
					df = strings.Replace(define, "%system-", "%home-", 1)
				}
			}
			if err := a.MoveServices(items, f, df); err != nil {
				return err
			}
		}
		return nil
	})
}

// removeSelected deletes every checked service entry, highest index first
// inside each collection so earlier removals do not shift later ones.
// removeSelected 把勾选集收集成待确认删除清单：所有删除都过确认框，
// 执行在 confirmRemove。勾选键是位置索引，确认前即清空——删除落地
// 后这些键本就全部失效。
func (s *Shell) removeSelected() {
	selection := s.config.selected.Peek()
	var items []pendingRemoval
	for _, col := range s.src.Collections() {
		for _, group := range col.Groups {
			for _, item := range group.Items {
				if selection[col.ID+"#"+itoa(item.Index)] {
					items = append(items, pendingRemoval{coll: col.ID, index: item.Index, label: item.Text})
				}
			}
		}
	}
	if len(items) == 0 {
		return
	}
	s.config.selected.Set(map[string]bool{})
	s.config.selectionErr.Set("")
	s.removeItems(items)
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
	// 文档行拆分：首行标题、其余行全部算正文。两行契约由写路径保证；
	// 尚未规范化的多行文档原样展示，不错误截断。
	docTitle, docBody := col.Doc, ""
	if idx := strings.IndexByte(col.Doc, '\n'); idx >= 0 {
		docTitle = strings.TrimSpace(col.Doc[:idx])
		docBody = strings.TrimSpace(col.Doc[idx+1:])
	}
	editable := col.Define != ""
	box := ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight))
	box.Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(padControlY, padControlY, space0, padControlY), style.Gap(gapAtom)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
					s.docLine(col.ID, true, editable, col.Title, docTitle, fontCardTitle, true)
					s.docLine(col.ID, false, editable, "", docBody, fontLabel, false)
				})
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight), style.NoShrink(true)).Children(func() {
					if col.InheritedFrom != "" {
						s.inheritBadge(col.InheritedFrom)
					}
					if col.Kind == "services" || col.Kind == "packages" {
						s.sortMenuButton(col)
					}
					iconTextButton(iconCode, locales.ActionViewSnippet(), func() {
						s.openSnippet(col.ID, col.Title)
					})
				})
			})
			// 集合的元信息收成一行灰字：层级、种类、条目数、频道/分类，直接落在画布上。
			meta := make([]string, 0, 4)
			if col.Layer != "" {
				meta = append(meta, locales.LayerName(col.Layer))
			}
			meta = append(meta, locales.KindName(strings.ReplaceAll(col.Kind, "-", "")))
			if col.Count > 0 {
				meta = append(meta, itoa(col.Count)+" 项")
			}
			if col.Channel != "" {
				meta = append(meta, col.Channel+"/"+col.Category)
			}
			ui.Text(strings.Join(meta, " · ")).Style(textStyleLabelMuted(), style.NoWrap(true))
		})
		switch {
		case col.Kind == "packages":
			s.packageGrid(col)
		case col.Kind == "file-systems":
			s.fileSystemsCard(col)
		case col.Modify != nil:
			ui.Column().Style(style.Width(style.Fill), style.Background(fillCard), style.Radius(cardRadius), style.Padding(cardPadding), style.Overflow(style.Clip)).Children(func() {
				s.modifyServicesCard(col)
			})
		case col.Replica != nil:
			ui.Column().Style(style.Width(style.Fill), style.Background(fillCard), style.Radius(cardRadius), style.Padding(cardPadding), style.Overflow(style.Clip)).Children(func() {
				s.replicaEditor(col)
			})
		default:
			s.itemList(col, kind)
		}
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
	if !editable {
		if text == "" && !titleKind {
			return
		}
		label := text
		if titleKind {
			label = fallback
		}
		ui.Text(label).Style(docLineLook(size, bold))
		return
	}
	editing := s.config.editFlag(key)
	draft := s.config.draftValue(key, text)
	placeholder := locales.DocTitlePlaceholder()
	if !titleKind {
		placeholder = locales.DocBodyPlaceholder()
	}
	if titleKind && text == "" && fallback != "" {
		placeholder = fallback
	}
	ui.Show(func() bool { return !editing.Get() }, func() {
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
		btn := ui.ButtonBase().Label(placeholder).Tooltip("点击或双击编辑").Style(
			style.Width(style.Fill),
			style.MinHeight(space1),
			style.Justify(style.Start),
			style.Radius(controlRadius),
			style.Background(style.Transparent),
			style.Hover(style.Background(stateHover)),
			ui.Animate(trEffect),
		).OnClick(func() {
			draft.Set(text)
			s.config.docFresh[key] = true
			editing.Set(true)
		})
		btn.Children(func() {
			ui.Text(label).Style(docLineLook(size, bold))
		})
	}, func() {
		fresh := s.config.docFresh[key]
		delete(s.config.docFresh, key)
		if !titleKind {
			// 编辑态：editFrame 画出填充与边框。正文是散文，用软换行的多行框
			// 显示（单行框把整段压成一行），Enter 提交、Escape 放弃；粘贴进来的
			// 换行在提交时折成一行（SetCollectionDoc 的两行契约）。
			docBodyEditor(draft, placeholder, size, fresh, func(string) {
				editing.Set(false)
				s.commitDoc(collID)
			}, func() {
				draft.Set(text)
				editing.Set(false)
			})
			return
		}
		// 标题是单行输入：Enter 提交，Escape 放弃。
		base := inlineEditInput(draft)
		base.Placeholder(placeholder)
		base.Style(style.Width(style.Fill), docLineLook(size, true))
		onSubmitSafe(base, func() {
			editing.Set(false)
			s.commitDoc(collID)
		})
		base.OnKey(func(ev ui.KeyEvent) bool {
			if ev.Key != ui.KeyEscape || base.Composing() {
				return false
			}
			draft.Set(text)
			editing.Set(false)
			return true
		})
	})
}

// docLineLook 是文档行的文字样式：标题粗体大字，正文灰字软换行。
func docLineLook(size float32, bold bool) style.Attr {
	var look style.Attr
	switch {
	case size >= fontCardTitle:
		look = textStyleCardTitle()
	case size >= fontBody:
		if bold {
			look = textStyleBodySemibold()
		} else {
			look = textStyleBody()
		}
	case size >= fontLabel:
		if bold {
			look = textStyleLabelStrong()
		} else {
			look = textStyleLabel()
		}
	default:
		if bold {
			look = textStyleCaptionStrong()
		} else {
			look = textStyleCaption()
		}
	}
	if bold {
		return look
	}
	return style.Of(look, style.TextColor(textSecondary), style.Wrap(true))
}

// commitDoc 把该集合两行文档的当前输入写回注释块。
func (s *Shell) commitDoc(collID string) {
	a := s.act()
	if a == nil {
		return
	}
	title := strings.TrimSpace(s.config.draftText(collID + "#docT"))
	body := foldDocBody(s.config.draftText(collID + "#docB"))
	delete(s.config.listInputs, collID+"#docT")
	delete(s.config.listInputs, collID+"#docB")
	s.recordUndoableAsync("已更新集合说明", nil, func() error {
		return a.SetCollectionDoc(collID, title, body)
	})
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
	text := strings.TrimSpace(s.config.draftText(inputKey))
	delete(s.config.listInputs, inputKey)
	s.recordUndoableAsync("已更新条目 "+text, nil, func() error {
		return a.CollectionSetItem(collID, index, text)
	})
}

// moveCollectionItem 调整字符串集合一项的顺序，失败时错误就地显示。
func (s *Shell) moveCollectionItem(collID string, index, to int) {
	a := s.act()
	if a == nil {
		return
	}
	s.recordUndoableAsync("已调整条目顺序", nil, func() error {
		return a.CollectionMoveItem(collID, index, to)
	})
}

// modifyServicesCard 渲染 modify-services 集合：基准标注、删除子句
// （一键恢复=删掉这行 delete，类型回到隐式基准）、替换子句（记录形状
// 展开内联字段，其余走代码片段）、隐式服务的只读折叠枚举。隐式枚举
// 来自频道 checkout 的静态解析，架构条件项只能标注不能求值。
func (s *Shell) modifyServicesCard(col Collection) {
	mod := col.Modify
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapAtom)).Children(func() {
		ui.Text(locales.ModifyBase() + col.Modify.Base).Style(textStyleLabelMuted())
		for _, clause := range mod.Clauses {
			rowKey := col.ID + "#mc" + itoa(clause.Index)
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0, padControlY, padRowX)).Children(func() {
				if clause.Kind == "delete" {
					chip(locales.ModifyDeleted(), "warn")
					ui.Column().Style(style.Grow(1)).Children(func() {
						ui.Text(clause.TypeName).Style(style.SingleLine(true))
					})
					textButton(locales.ModifyRestore()).OnClick(func() {
						s.runOrReport(a0(s).RemoveModifyDelete(col.ID, clause.Index))
					})
					return
				}
				chip(locales.ModifyReplaced(), "")
				ui.Column().Style(style.Grow(1)).Children(func() {
					ui.Text(clause.TypeName).Style(style.SingleLine(true))
				})
				if clause.Record {
					textButton(locales.ActionConfigure()).OnClick(func() {
						if s.config.expandedService == rowKey {
							s.config.expandedService = ""
						} else {
							s.config.expandedService = rowKey
						}
						s.config.touch()
					})
				} else {
					if adv := s.adv(); adv != nil {
						for _, sym := range adv.ModifyClauseSymbols(col.ID, clause.Index) {
							target := sym
							clickableChipTip(target.Name, "accent", symbolKindLabel(target.Kind)+" · 点击速览编辑", func() {
								s.openDefinePeek(target)
							})
						}
					}
					textButton(locales.ActionViewSnippet()).OnClick(func() {
						s.openSnippet(col.ID, col.Title)
					})
				}
			})
			if clause.Kind == "replace" && clause.Record {
				ui.Show(func() bool {
					_ = s.config.rev.Get()
					return s.config.expandedService == rowKey
				}, func() {
					fields := s.src.ModifyClauseFields(col.ID, clause.Index)
					ui.Column().Style(style.Width(style.Fill), style.NoShrink(true), style.Padding(space0, padInset, padInset, padInset), expandMotion()).Children(func() {
						ui.Column().Style(style.Width(style.Fill), style.Padding(padInset), style.Radius(wellRadius), style.Background(fillCanvas), style.Gap(gapTight)).Children(func() {
							s.prefFieldGroupsNested(fields, func(f Field) {
								s.fieldEditor(f)
							})
						})
					})
				})
			}
		}
		// 隐式基准的只读折叠：内容来自频道 checkout 的静态解析，
		// 不是求值结果；空枚举说明 lock 或 checkout 缺失，如实写明。
		foldKey := col.ID + "#implicitfold"
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapTight, space0, space0, space0)).Children(func() {
			label := locales.ModifyImplicitTitle(len(mod.ImplicitServices))
			textButton(label).OnClick(func() {
				if s.config.domainFold == nil {
					s.config.domainFold = map[string]bool{}
				}
				s.config.domainFold[foldKey] = !s.config.domainFold[foldKey]
				s.config.touch()
			})
		})
		ui.Show(func() bool {
			_ = s.config.rev.Get()
			return s.config.domainFold[foldKey]
		}, func() {
			ui.Column().Style(style.Width(style.Fill), style.Gap(segGap), expandMotion()).Children(func() {
				if len(mod.ImplicitServices) == 0 {
					ui.Text(locales.ModifyImplicitEmpty()).Style(textStyleLabelMuted())
				}
				deleted := map[string]bool{}
				for _, clause := range mod.Clauses {
					if clause.Kind == "delete" {
						deleted[clause.TypeName] = true
					}
				}
				for _, imp := range mod.ImplicitServices {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0, padControlY, pagePadding)).Children(func() {
						look := textStyleLabel()
						if deleted[imp.TypeName] {
							look = style.Of(look, style.TextColor(textSecondary))
						}
						ui.Text(imp.TypeName).Style(look)
						if imp.Note != "" {
							ui.Text(imp.Note).Style(textStyleCaption(), style.SingleLine(true))
						}
						if deleted[imp.TypeName] {
							chip(locales.ModifyDeleted(), "warn")
						}
					})
				}
			})
		})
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
	ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
		for ei, entry := range col.FileSystems {
			ui.Box().Style(style.Width(style.Fill), style.Padding(cardPadding), style.Radius(cardRadius), style.Background(fillCard)).Children(func() {
				ui.Column().Style(style.Gap(gapTight)).Children(func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ui.Text(orDefault(entry.MountPoint, "?")).Style(textStyleBodyMedium(), style.FontWeight(style.Bold), style.SingleLine(true))
						if entry.Type != "" {
							chip(entry.Type, "")
						}
						if entry.ReadOnly {
							chip(locales.FileSystemMapped(), "")
						}
						ui.Row().Style(style.Grow(1))
						if !entry.ReadOnly {
							dangerTextButton(locales.ActionRemove()).OnClick(func() {
								s.removeItem(col.ID, ei)
							})
						}
					})
					// 摘要行只服务只读条目：字面条目的字段逐行列出同样的
					// 值，头（挂载点+类型）+摘要+字段三重重复是 B15 的噪音。
					if entry.ReadOnly {
						ui.Text(locales.FileSystemDevice() + "：" + orDefault(entry.Device, "?")).Style(textStyleLabelMuted())
						if entry.Options != "" {
							ui.Text(locales.FileSystemOptions() + "：" + entry.Options).Style(textStyleLabelMuted())
						}
						return
					}
					for _, f := range entry.Fields {
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
							ui.Column().Style(style.Width(180), style.NoShrink(true)).Children(func() {
								ui.Text(f.Title).Style(textStyleLabel(), style.SingleLine(true))
							})
							ui.Column().Style(style.Grow(1)).Children(func() {
								s.fieldEditor(f)
							})
						})
					}
				})
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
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
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
			ui.Text(locales.ReplicaTitle(col.Replica.Var)).Style(textStyleLabel(), style.FontWeight(style.Bold), style.TextColor(textAccent))
		})
		for i, name := range col.Replica.Instances {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0, padControlY, padRowX)).Children(func() {
				ui.Text(name).Style(textStyleBody())
				ui.Row().Style(style.Grow(1))
				dangerTextButton(locales.ActionRemove()).OnClick(func() {
					s.removeItem(col.ID, i)
				})
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0, padControlY, padRowX)).Children(func() {
			key := col.ID + "#add"
			draft := s.config.draftValue(key, "")
			valueInput(draft).Placeholder(locales.ListAddPlaceholder()).Style(style.Width(style.Fill))
			tonalButton(locales.ActionAdd()).Disabled(func() bool { return strings.TrimSpace(draft.Get()) == "" }).OnClick(func() {
				a := s.act()
				if a == nil {
					return
				}
				s.runOrReport(a.AddString(col.ID, strings.TrimSpace(draft.Peek())))
				draft.Set("")
			})
		})
		fields := s.src.ReplicaFields(col.ID)
		if len(fields) > 0 {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapTight, space0, space0, space0)).Children(func() {
				ui.Text(locales.ReplicaTemplate()).Style(textStyleLabel(), style.FontWeight(style.Bold), style.TextColor(textAccent))
			})
			for _, f := range fields {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(cardGap), style.Padding(padControlY, space0, padControlY, padRowX)).Children(func() {
					ui.Column().Style(style.Width(prefLabelWidth), style.NoShrink(true)).Children(func() {
						ui.Text(f.Title).Style(textStyleLabel(), style.SingleLine(true))
					})
					ui.Column().Style(style.Grow(1)).Children(func() {
						s.fieldEditor(f)
					})
				})
			}
		}
	})
}

// packageGrid 把包集合渲染成应用商店式响应式卡片网格：每张无描边 fillCard
// 瓦片含图标、包名与一句简述，右下横排「详情」「移除」。CSS Grid 按可用宽度
// 自动分列，卡片随页面流式排布；网格高度由真实列数决定，不参与虚拟滚动。
func (s *Shell) packageGrid(col Collection) {
	if col.Count == 0 {
		desc(locales.CollectionEmpty())
		return
	}
	// 乐观移除订阅 optimistic.rev：写盘重载未完的卡片同帧从网格消失，
	// 写入失败回滚标记后立即恢复；空网格出现在全数移除的瞬时状态。
	ui.Dynamic(func() {
		var flat []Item
		for _, g := range col.Groups {
			for _, it := range g.Items {
				if s.isOptimisticallyRemoved(col.ID, it.Index) {
					continue
				}
				flat = append(flat, it)
			}
		}
		if len(flat) == 0 {
			return
		}
		ui.Box().Style(
			style.Width(style.Fill),
			style.Columns(style.RepeatAutoFill(style.Fr(1).Min(300))),
			style.AutoRows(style.Tracks(style.Fixed(packageCardHeight))),
			style.Gap(cardPadding),
		).Children(func() {
			for _, it := range flat {
				s.packageCard(col, it)
			}
		})
	})
}

// packageCard 是包卡片网格里的一张 MD3E 瓦片卡片：无描边、tileRadius、悬停微抬。
func (s *Shell) packageCard(col Collection, it Item) {
	hov := s.config.hoverFlag(col.ID + "#p" + itoa(it.Index))
	cardBox := ui.Box().Style(
		style.Width(style.Fill),
		style.Height(style.Fill),
		style.Radius(tileRadius),
		style.Background(fillCard),
		style.Overflow(style.Clip),
		style.Hover(style.Background(stateHover), style.Shadow(shadowRaised), style.Translate(0, -1)),
		ui.Animate(trCard),
	)
	cardBox.OnHover(func(in bool) { hov.Set(in) })
	cardBox.Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(cardPadding, cardPadding, padInset, cardPadding), style.Justify(style.SpaceBetween), style.Gap(gapAtom)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
				ui.Dynamic(func() {
					if src := s.src.PackageIcon(it.Text); src != nil {
						img := ui.Image(func() ui.ImageSource { return src }).Style(style.Width(packageIconSize), style.Height(packageIconSize), style.NoShrink(true))
						if s.debug.On {
							if origin := s.src.PackageIconOrigin(it.Text); origin != "" {
								img.Tooltip(origin)
							}
						}
						return
					}
					box := ui.Box().Style(style.Width(packageIconSize), style.Height(packageIconSize), style.NoShrink(true), style.Radius(controlRadius), style.Background(fillTint), style.Align(style.Center), style.Justify(style.Center)).Children(func() {
						ui.Icon(iconBox()).Style(iconSize(iconMD), style.TextColor(textSecondary))
					})
					if s.debug.On {
						box.Tooltip("没有图标：本地查找链落空，上游主页无可用图标")
					}
				})
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
						ui.Text(it.Text).Style(textStyleCardTitle(), style.SingleLine(true))
						s.itemDocIndicator(col, it, hov)
						if it.VarRef {
							chip(locales.PackageVarRef(), "")
						}
					})
					note := s.src.PackageSynopsis(it.Text)
					if it.VarRef {
						note = locales.PackageVarRefHint()
					}
					if note != "" {
						ui.Text(note).Style(style.Width(style.Fill), textStyleCaption(), style.SingleLine(true))
					}
				})
			})
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
				if it.Note != "" && !it.VarRef {
					ui.Text(it.Note).Style(textStyleCaption(), tabularNums(), style.SingleLine(true))
				}
				ui.Row().Style(style.Grow(1))
				cardMutedButton(locales.ActionDetails(), hov, textAccent).OnClick(func() {
					if it.VarRef {
						if loc, ok := s.locateDefine(it.Text); ok {
							s.openFileAtLine(loc.File, loc.Line)
							return
						}
						s.openSnippet(col.ID, col.Title)
					} else {
						s.config.detailPackage = it.Text
						s.config.detailOpen.Set(true)
					}
				})
				cardMutedButton(locales.ActionRemove(), hov, textDanger).OnClick(func() {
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
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
		for _, g := range groups {
			grp := g
			if grp.Label != "" {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Padding(gapTight, gapAtom, space0, gapAtom)).Children(func() {
					ui.Text(grp.Label).Style(textStyleLabel(), style.FontWeight(style.Semibold), style.TextColor(textAccent))
				})
			}
			// 仅订阅 optimistic.rev 过滤乐观移除项；展开与选中通过外层样式
			// 绑定就地驱动圆角弹簧形变，绝不因重建整组而打断动画。
			ui.Dynamic(func() {
				var visible []Item
				for _, it := range grp.Items {
					if !s.isOptimisticallyRemoved(col.ID, it.Index) {
						visible = append(visible, it)
					}
				}
				if len(visible) == 0 {
					return
				}
				ui.Column().Style(style.Width(style.Fill), style.Gap(segGap)).Children(func() {
					for ii, item := range visible {
						it := item
						first := ii == 0
						last := ii == len(visible)-1
						rowKey := col.ID + "#" + itoa(it.Index)
						hov := s.config.hoverFlag(rowKey)
						ui.Column().Style(style.Dynamic(func() style.Attr {
							_ = s.config.rev.Get()
							expanded := isServiceKind(kind) && s.config.expandedService == rowKey
							selected := s.config.selected.Get()[rowKey]
							bg := fillCard()
							if s.isHighlighted(rowKey) {
								bg = palPrimaryContainer()
							}
							rad := segRadius(first, last)
							if expanded || selected {
								rad = style.Radius(tileRadius)
							}
							return style.Of(
								style.Width(style.Fill),
								style.Background(bg),
								rad,
								style.Overflow(style.Clip),
								ui.Animate(trSegment),
							)
						})).Children(func() {
							itemRow := ui.Row().Style(
								style.Width(style.Fill),
								style.MinHeight(minHeightRow),
								style.Align(style.Center),
								style.Gap(gapTight),
								style.Padding(padRowY, padRowX),
								style.Hover(style.Background(stateHover)),
								ui.Animate(trEffect),
							)
							itemRow.OnHover(func(in bool) { hov.Set(in) })
							itemRow.Children(func() {
								// 服务行首是常驻多选框：勾选后底部的批量条浮现，
								// 支持批量移除与批量聚类。装配残余视图（无 define）
								// 的条目不可移动，框禁用。
								if isServiceKind(kind) {
									selectable := col.Define != ""
									checked := s.config.rowCheck(rowKey)
									cb := ui.Checkbox(checked, "").Disabled(!selectable).OnChange(func() {
										s.setRowSelected(rowKey, checked.Peek())
									})
									if !selectable {
										cb.Tooltip(locales.DomainSelectUnmovable())
									}
								}
								if col.Kind == "alist" {
									ui.Column().Style(style.Width(220), style.NoShrink(true)).Children(func() {
										ui.Row().Style(style.MinHeight(24), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
											ui.Text(it.Text).Style(style.SingleLine(true))
											s.itemDocIndicator(col, it, hov)
										})
									})
								} else if col.Kind == "strings" {
									inputKey := col.ID + "#ci" + itoa(it.Index)
									editing := s.config.editFlag(inputKey + "#editing")
									draft := s.config.draftValue(inputKey, it.Text)
									ui.Show(func() bool { return !editing.Get() }, func() {
										ui.Column().Style(style.Grow(1), style.Gap(space0)).Children(func() {
											ui.Row().Style(style.Width(style.Fill), style.MinHeight(space1), style.Align(style.Center), style.Gap(gapAtom)).OnPointer(func(ev ui.PointerEvent) {
												if ev.Kind != ui.PointerPress || ev.Clicks != 2 {
													return
												}
												draft.Set(it.Text)
												editing.Set(true)
											}).Children(func() {
												ui.Text(it.Text)
												s.itemDocIndicator(col, it, hov)
											})
											if it.Note != "" {
												ui.Text(it.Note).Style(textStyleLabelMuted(), style.SingleLine(true))
											}
										})
									}, func() {
										ui.Column().Style(style.Grow(1), style.Gap(space0)).Children(func() {
											base := inlineEditInput(draft)
											base.Style(style.Width(style.Fill), textStyleBody())
											onSubmitSafe(base, func() {
												editing.Set(false)
												s.commitCollectionItem(col.ID, it.Index, inputKey)
											})
											base.OnKey(func(ev ui.KeyEvent) bool {
												if ev.Key != ui.KeyEscape || base.Composing() {
													return false
												}
												draft.Set(it.Text)
												editing.Set(false)
												return true
											})
											if it.Note != "" {
												ui.Text(it.Note).Style(textStyleLabelMuted(), style.SingleLine(true))
											}
										})
									})
									textButton("↑").OnClick(func() {
										s.moveCollectionItem(col.ID, it.Index, it.Index-1)
									})
									textButton("↓").OnClick(func() {
										s.moveCollectionItem(col.ID, it.Index, it.Index+1)
									})
								} else {
									ui.Column().Style(style.Grow(1), style.Gap(space0)).Children(func() {
										ui.Row().Style(style.MinHeight(24), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
											ui.Text(it.Text).Style(textStyleCardTitle(), style.SingleLine(true))
											s.itemDocIndicator(col, it, hov)
										})
										if it.Note != "" {
											ui.Text(it.Note).Style(textStyleCaption(), style.SingleLine(true))
										}
									})
								}
								if col.Kind == "alist" {
									s.alistValueEditor(col, it)
								}
								if !it.On && isServiceKind(kind) {
									chip(locales.ItemDisabled(), "warn")
								}
								if isServiceKind(kind) {
									svcName := it.Text
									iconTextButton(iconBook, "文档", func() {
										s.openDocSymbol(svcName, true)
									})
								}
								if isServiceKind(kind) && it.HasFields {
									ui.Button(locales.ActionConfigure()).Style(
										style.Padding(padControlY, padPrimaryX),
										style.MinHeight(minHeightControl),
										style.Radius(buttonPillRadius),
										style.Background(func() style.Color {
											_ = s.config.rev.Get()
											if s.config.expandedService == rowKey {
												return palPrimaryContainer()
											}
											return palSecondaryContainer()
										}),
										style.TextColor(func() style.Color {
											_ = s.config.rev.Get()
											if s.config.expandedService == rowKey {
												return palOnPrimaryContainer()
											}
											return palOnSecondaryContainer()
										}),
										style.BorderWidth(borderNone),
										style.BorderColor(style.Transparent),
										style.Hover(style.Background(stateHover)),
										style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
										ui.Animate(trButton),
									).OnClick(func() {
										if s.config.expandedService == rowKey {
											s.config.expandedService = ""
										} else {
											s.config.expandedService = rowKey
											s.config.serviceErr.Set("")
										}
										s.config.touch()
									})
								}
								if kind == "packages" {
									textButton(locales.ActionDetails()).OnClick(func() {
										if s.config.expandedService == rowKey {
											s.config.expandedService = ""
										} else {
											s.config.expandedService = rowKey
										}
										s.config.touch()
									})
								}
								if col.Kind != "alist" {
									cardMutedButton(locales.ActionRemove(), hov, textDanger).OnClick(func() {
										s.removeItem(col.ID, it.Index)
									})
								}
							})
							ui.Show(func() bool {
								_ = s.config.rev.Get()
								return isServiceKind(kind) && s.config.expandedService == rowKey
							}, func() {
								s.serviceExpansion(col, it)
							})
						})
					}
				})
			})
		}
		if len(domainItems) > 0 {
			foldKey := col.ID + "#domainfold"
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, gapAtom, space0, gapAtom)).Children(func() {
				label := locales.DomainFoldTitle(itoa(len(domainItems)))
				textButton(label).OnClick(func() {
					if s.config.domainFold == nil {
						s.config.domainFold = map[string]bool{}
					}
					s.config.domainFold[foldKey] = !s.config.domainFold[foldKey]
					s.config.touch()
				})
			})
			ui.Show(func() bool {
				_ = s.config.rev.Get()
				return s.config.domainFold[foldKey]
			}, func() {
				ui.Column().Style(style.Width(style.Fill), style.Gap(segGap), style.Radius(cardRadius), style.Overflow(style.Clip), expandMotion()).Children(func() {
					for i, it := range domainItems {
						item := it
						listRow(i == len(domainItems)-1, func() {
							ui.Column().Style(style.Grow(1), style.Gap(space0)).Children(func() {
								ui.Text(item.Text).Style(style.TextColor(textSecondary))
								if item.Note != "" {
									ui.Text(item.Note).Style(textStyleLabelMuted(), style.SingleLine(true))
								}
							})
							target, label, ok := serviceDomainPage(item.Domain)
							if ok {
								textButton(locales.DomainFoldOpen(label)).OnClick(func() {
									s.router.Push(target)
								})
							}
						})
					}
				})
			})
		}
		for _, ms := range col.MachineSlices {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0, padControlY, padRowX)).Children(func() {
				chip(locales.FieldMachineRef(), "")
				ui.Text("'"+ms.Key).Style(textStyleLabelMuted(), style.SingleLine(true))
				switch {
				case !ms.Found && ms.Required:
					chip(locales.FieldMachineRefMissing(ms.Key), "warn")
				case !ms.Found:
					ui.Text(locales.FieldMachineRefUnset()).Style(textStyleLabelMuted())
				default:
					ui.Text(locales.MachineSliceProvided(ms.Count)).Style(textStyleBody())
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
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(locales.ComputedServiceSource(expr.file, expr.line)).Style(textStyleLabelMuted(), style.Grow(1))
				if expr.collectionID != "" {
					textButton(locales.ActionEditSnippet()).OnClick(func() {
						s.openSnippet(expr.collectionID, expr.file)
					})
				} else {
					textButton(locales.ActionOpenFile()).OnClick(func() {
						s.openFileAtLine(expr.file, expr.line)
					})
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
	ui.Column().Style(style.Width(style.Fill), style.NoShrink(true), style.Padding(space0, padInset, padInset, padInset), expandMotion()).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(padInset), style.Radius(wellRadius), style.Background(fillCanvas), style.Gap(gapTight)).Children(func() {
			ui.Show(func() bool { return s.config.serviceErr.Get() != "" }, func() {
				ui.Text(func() string { return s.config.serviceErr.Get() }).Style(textStyleLabelDanger())
			})
			// 展开区的内容按数据取：配置项、字段与原文都来自数据源，
			// 形态在挂载时定下，不随界面状态变化。
			isShepherd := strings.Contains(it.Note, "shepherd")
			switch serviceExpansionKindOf(cfg != nil, len(fields), raw) {
			case serviceExpansionConfig:
				s.serviceConfigExtendedEditor(col, it, cfg)
				s.serviceContextStrip(col, it, false)
			case serviceExpansionFields:
				if it.Bare {
					ui.Text(locales.ServiceDefaultsHint()).Style(textStyleCaption(), style.Padding(space0, space0, gapAtom, gapAtom))
				}
				// 渐进式披露：非裸条目且已自定义与默认值并存、总数超过 6 个时，
				// 默认只列已自定义的参数，一条紧凑切换条随时放出全部默认项；
				// 参数少或全默认全自定义时直接全量显示，不多加一层操作。
				setCount := 0
				for _, f := range fields {
					if f.IsSet {
						setCount++
					}
				}
				filterable := !it.Bare && len(fields) > 6 && setCount > 0 && setCount < len(fields)
				ui.Dynamic(func() {
					show := fields
					if filterable {
						showAll := s.config.showAllFields(col.ID + "#" + itoa(it.Index))
						all := showAll.Get()
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(space0, space0, gapAtom, space0)).Children(func() {
							// 两枚状态胶囊互为开关：点亮的表示当前视图，另一枚可点切过去。
							ui.Show(func() bool { return !showAll.Get() }, func() {
								clickableChip("已自定义 ("+itoa(setCount)+")", "accent", func() {})
							}, func() {
								clickableChip("已自定义 ("+itoa(setCount)+")", "", func() {
									showAll.Set(false)
								})
							})
							ui.Show(func() bool { return showAll.Get() }, func() {
								clickableChip("全部参数 ("+itoa(len(fields))+")", "accent", func() {})
							}, func() {
								clickableChip("全部参数 ("+itoa(len(fields))+")", "", func() {
									showAll.Set(true)
								})
							})
							ui.Row().Style(style.Grow(1))
							ui.Text("未修改的参数沿用 Guix 默认值").Style(textStyleCaption(), style.SingleLine(true))
						})
						if !all {
							shown := make([]Field, 0, setCount)
							for _, f := range fields {
								if f.IsSet {
									shown = append(shown, f)
								}
							}
							show = shown
						}
					}
					s.prefFieldGroupsNested(show, func(f Field) {
						s.fieldEditor(f)
					})
				})
				s.serviceContextStrip(col, it, isShepherd)
			case serviceExpansionUnparsed:
				s.serviceRawConfigEntry(col, it, locales.ServiceConfigUnparsed(), raw)
				s.serviceContextStrip(col, it, false)
			default:
				s.serviceRawConfigEntry(col, it, locales.ServiceSchemaMissing(), "")
				s.serviceContextStrip(col, it, false)
			}
		})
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

// fileMapEditor renders a file-map-shaped configuration: the path column
// is an inline-editable string, the target column is the file-append's
// structured parts (base and sub paths) with a snippet button for the
// whole value, and every row can be removed. A bottom row adds a minimal
// entry the user edits in place.
func (s *Shell) fileMapEditor(col Collection, it Item, cfg *ServiceConfig) {
	prefGroupNested("", func() {
		for ei, entry := range cfg.Entries {
			rowKey := col.ID + "#svc" + itoa(it.Index) + "#fm" + itoa(entry.Index)
			prefRow(false, itoa(ei+1), "", func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					draft := s.config.draftValue(rowKey, entry.Key)
					input := valueInput(draft)
					input.Style(style.Width(200), style.NoShrink(true))
					onSubmitSafe(input, func() {
						if v := draft.Peek(); v != entry.Key {
							s.commitFileMapKey(col.ID, it.Index, entry.Index, v, entry.ValueRaw)
						}
					})
					if entry.TargetBase != "" {
						ui.Text(strings.Join(entry.TargetSubs, "")).Style(textStyleLabel(), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
						ui.Text(entry.TargetBase).Style(textStyleCaption(), style.SingleLine(true))
					} else {
						ui.Text(oneLine(entry.Value)).Style(textStyleLabelMuted(), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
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
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Padding(padControlY, padRowX, space0, padRowX)).Children(func() {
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
		s.config.serviceErr.Set(err.Error())
		return
	}
	s.config.serviceErr.Set("")
}

// openSvcValueSnippet opens the writable source dialog on one pair's value.
func (s *Shell) openSvcValueSnippet(collID string, index, pair int, key, valueRaw string) {
	s.config.snippetColl = ""
	s.config.snippetField = ""
	s.config.snippetEntryColl = ""
	s.config.snippetEntryFile = ""
	s.config.snippetMissingMods = nil
	s.config.snippetSvcColl = collID
	s.config.snippetSvcIndex = index
	s.config.snippetSvcPair = pair
	s.config.snippetTitle = key
	s.config.snippetText = valueRaw
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(true)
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
		s.config.serviceErr.Set(err.Error())
		return
	}
	s.config.serviceErr.Set("")
}

// serviceRawConfig shows why the model cannot read the configuration and
// offers the writable source dialog; raw may be empty when there is no
// configuration argument at all. The excerpt is the unified read-only
// source preview (textview.go): highlighted, soft-wrapped, scrollable
// within six rows, with accurate line numbers implied by the full text.
func (s *Shell) serviceRawConfig(col Collection, message, raw string) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
		ui.Text(message).Style(textStyleLabelMuted())
		ui.Row().Style(style.Grow(1))
		textButton(locales.ActionEditSnippet()).OnClick(func() {
			s.openSnippet(col.ID, col.Title)
		})
	})
	if raw != "" {
		s.sourcePreview(col.ID, raw)
	}
}

func (s *Shell) serviceRawConfigEntry(col Collection, it Item, message, raw string) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
		ui.Text(message).Style(textStyleLabelMuted())
		ui.Row().Style(style.Grow(1))
		textButton("编辑条目片段").OnClick(func() {
			s.openServiceEntrySnippet(col, it)
		})
	})
	if raw != "" {
		s.sourcePreview(col.ID+"#e"+itoa(it.Index), raw)
	}
}

// pageFields: scalar preference rows and domain services for a group.
func (s *Shell) pageFields(group string) {
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(sectionGap)).Children(func() {
			pageHeader(domainLabel(group), "", func() {
				iconTextButton(iconBook, "配置手册", func() {
					s.openDocForCurrentRoute(true)
				})
			})
			// 空状态与内容都随数据版本重算：数据未到时页面不画内容。
			ui.Show(func() bool {
				_ = s.srcRev.Get()
				if len(s.src.Fields(group)) > 0 {
					return false
				}
				if _, _, ok := serviceDomainPage(group); ok {
					return false
				}
				if group != "system" {
					return true
				}
				for _, col := range s.src.Collections() {
					if col.Kind == "file-systems" {
						return false
					}
				}
				return true
			}, func() {
				emptyStateAction(iconConfig(), locales.NoFields(), locales.NoFieldsHint(), "前往服务页添加", func() {
					s.navigateTo("/config/services")
				}, "查看官方手册", func() {
					s.openDocForCurrentRoute(true)
				})
			})
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				fields := s.src.Fields(group)
				if len(fields) == 0 {
					return
				}
				prefGroup(domainLabel(group)+"设置", func() {
					for i, f := range fields {
						field := f
						var onDoc func()
						if sym := fieldDocSymbol(field); sym != "" {
							onDoc = func() { s.openDocSymbol(sym, true) }
						}
						if fieldUsesCompactControl(field) {
							prefRowDocCompact(i == len(fields)-1, field.Title, field.Doc, onDoc, func() {
								s.fieldEditor(field)
							})
						} else {
							prefRowDoc(i == len(fields)-1, field.Title, field.Doc, onDoc, func() {
								s.fieldEditor(field)
							})
						}
					}
				})
			})
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				if group != "system" {
					return
				}
				for _, col := range s.src.Collections() {
					if col.Kind == "file-systems" {
						s.collectionCard(col, "file-systems")
					}
				}
			})
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				if _, _, ok := serviceDomainPage(group); !ok {
					return
				}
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
				if len(s.src.Fields(group)) == 0 && shown == 0 {
					emptyStateAction(iconConfig(), locales.NoFields(), locales.NoFieldsHint(), "前往服务页添加", func() {
						s.navigateTo("/config/services")
					}, "查看官方手册", func() {
						s.openDocForCurrentRoute(true)
					})
				}
			})
			ui.Column().Style(style.Height(sectionGap))
		})
	})
	ui.Show(func() bool {
		if _, _, ok := serviceDomainPage(group); !ok {
			return false
		}
		return len(s.config.selected.Get()) > 0
	}, func() {
		s.selectionOverlay()
	})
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
		if len(f.Symbols) == 0 && len(f.Assets) == 0 {
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(f.Value).Style(textStyleCaption(), style.SingleLine(true), style.Ellipsis("…"), style.MaxWidth(prefValuePillMaxWidth), style.Padding(padBadgeY, padBadgeX), style.Radius(controlRadius), style.Background(fillWell))
				textButton(locales.ActionViewSnippet()).OnClick(func() {
					s.openFieldSnippet(f)
				})
			})
			return
		}
		ui.Column().Style(style.Width(style.Fill), style.Gap(gapAtom)).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(f.Value).Style(textStyleLabelMuted(), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
				textButton(locales.ActionViewSnippet()).OnClick(func() {
					s.openFieldSnippet(f)
				})
			})
			if len(f.Symbols) > 0 {
				s.symbolPillsRow(f.Symbols)
			}
			if len(f.Assets) > 0 {
				s.assetPillsRow(f.Assets)
			}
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
				s.recordUndoableAsync("已更新 "+f.Title, nil, func() error {
					return a.SetReplicaField(f.ReplicaColl, f.ConfigType, f.Title, value)
				})
			}
		default:
			if f.InheritedFrom != "" && s.adv() != nil {
				s.openInheritDecision(f, value)
				return
			}
			s.setFieldText(f.ID, value)
		}
	}
	switch f.Kind {
	case "bool":
		on := s.config.switchFlag("pfbool#"+fieldKey(f), f.Value == "#t" || f.Value == "#true")
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Text(func() string { return boolStatusText(on.Get()) }).Style(textStyleLabelMuted())
			ui.Switch(on, "").Disabled(!editable).OnChange(func() {
				commit(ofBool(on.Peek()))
			})
		})
	case "enum":
		v := s.config.draftValue("pfenum#"+fieldKey(f), f.Value)
		switch {
		case len(f.Options) == 0:
			input := valueInput(v)
			input.Style(style.Width(style.Fill), style.Grow(1), style.MinWidth(0)).Disabled(!editable)
			onSubmitSafe(input, func() {
				if x := v.Peek(); x != f.Value {
					commit(x)
				}
			})
		case len(f.Options) <= 5 && editable:
			segmentedSelect(v, f.Options, func(x string) {
				if x != f.Value {
					commit(x)
				}
			})
		case len(f.Options) > 20:
			// 时区这类长清单用可搜索输入，Select 无法承载几百项。
			ui.Autocomplete(v, f.Options).Style(inputLook(), style.Width(style.Fill), style.Grow(1), style.MinWidth(0)).Disabled(!editable).OnChange(func() {
				if x := v.Peek(); x != f.Value {
					commit(x)
				}
			})
		default:
			valueSelect(v, f.Options).Disabled(!editable).OnChange(func() {
				commit(v.Peek())
			})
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
		switch kind {
		case "symbol", "gexp":
			if len(f.Symbols) == 0 && len(f.Assets) == 0 {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Text(f.Value).Style(textStyleCaption(), style.SingleLine(true), style.Ellipsis("…"), style.MaxWidth(prefValuePillMaxWidth), style.Padding(padBadgeY, padBadgeX), style.Radius(controlRadius), style.Background(fillWell))
					textButton(locales.ActionViewSnippet()).OnClick(func() {
						if f.ID != "" {
							s.openFieldSnippet(f)
						} else if f.ServiceColl != "" {
							s.openSnippet(f.ServiceColl, f.Title)
						}
					})
				})
			} else {
				ui.Column().Style(style.Width(style.Fill), style.Gap(gapAtom)).Children(func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ui.Text(f.Value).Style(textStyleLabelMuted(), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
						textButton(locales.ActionViewSnippet()).OnClick(func() {
							if f.ID != "" {
								s.openFieldSnippet(f)
							} else if f.ServiceColl != "" {
								s.openSnippet(f.ServiceColl, f.Title)
							}
						})
					})
					if len(f.Symbols) > 0 {
						s.symbolPillsRow(f.Symbols)
					}
					if len(f.Assets) > 0 {
						s.assetPillsRow(f.Assets)
					}
				})
			}
		default:
			s.schemeValueEditor("pf#"+f.ID, f.Value, editable, func(v string) {
				commit(v)
			})
		}
	}
}

// fieldUsesCompactControl reports whether a field editor occupies only a
// narrow trailing control so prefRow can give the description column full width.
func fieldUsesCompactControl(f Field) bool {
	if f.Machine != nil || f.Argv != nil || f.Append {
		return false
	}
	if f.CollectionRef != "" {
		return true
	}
	if f.Opaque {
		return len(f.Symbols) == 0 && len(f.Assets) == 0
	}
	switch f.Kind {
	case "bool":
		return true
	case "enum":
		return len(f.Options) > 0 && len(f.Options) <= 20
	case "string-list", "symbol-list":
		return false
	default:
		kind := fieldValueKind(f.Value)
		if f.Ref {
			kind = "symbol"
		} else if kind == "symbol" {
			kind = "string"
		}
		if kind == "symbol" || kind == "gexp" {
			return len(f.Symbols) == 0 && len(f.Assets) == 0
		}
		return false
	}
}

// fieldKey 是字段草稿的稳定键：普通字段用 id，其余按归属与字段名拼。
func fieldKey(f Field) string {
	if f.ID != "" {
		return f.ID
	}
	return f.ServiceColl + "#" + itoa(f.ServiceIndex) + "#" + f.ConfigType + "#" + f.FieldName + "#" + f.ReplicaColl + "#" + f.Title
}

// prefFieldGroups 把字段按名称族分组渲染为偏好行：身份/生命周期/进程/
// 其他四组，组内行间 2px 分隔。分组只影响视觉节奏，不改变字段顺序语义；
// 一组为空不渲染该组标题。
func (s *Shell) prefFieldGroups(fields []Field, render func(f Field)) {
	s.prefFieldGroupsMode(fields, false, render)
}

// prefFieldGroupsNested 用于内嵌在展开卡片里的偏好行分组，外圆角缩至 controlRadius（8px）。
func (s *Shell) prefFieldGroupsNested(fields []Field, render func(f Field)) {
	s.prefFieldGroupsMode(fields, true, render)
}

func (s *Shell) prefFieldGroupsMode(fields []Field, nested bool, render func(f Field)) {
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
	groupFn := prefGroup
	if nested {
		groupFn = prefGroupNested
	}
	ui.Column().Style(style.Width(style.Fill), style.Gap(cardPadding)).Children(func() {
		ui.Dynamic(func() {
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
				groupFn(title, func() {
					for ri, f := range g {
						subtitle := f.Doc
						if !f.IsSet {
							if subtitle != "" {
								subtitle = locales.FieldDefault() + " · " + subtitle
							} else {
								subtitle = locales.FieldDefault()
							}
						}
						row := func() {
							if fieldUsesCompactControl(f) {
								prefRowCompact(ri == len(g)-1, f.Title, subtitle, func() {
									render(f)
								})
							} else {
								prefRow(ri == len(g)-1, f.Title, subtitle, func() {
									render(f)
								})
							}
						}
						// 跨页跳转的字段行用主题色块叠底，给视线一个明确落点。
						if s.isHighlighted("field:" + f.ID) {
							ui.Box().Style(style.Width(style.Fill), style.Background(palPrimaryContainer), style.Radius(controlRadius)).Children(row)
						} else {
							row()
						}
					}
				})
			}
		})
	})
}

// openFieldSnippet 打开字段级的片段编辑器：编辑范围是这个字段的值区间
// 本身，不是整个 define。替换走 config 层的 ReplaceFieldSnippet，标量类型
// 不变才能写入；复合值与机器引用在 config 层被拒绝。
func (s *Shell) openFieldSnippet(f Field) {
	s.config.snippetColl = ""
	s.config.snippetSvcColl = ""
	s.config.snippetEntryColl = ""
	s.config.snippetEntryFile = ""
	s.config.snippetMissingMods = nil
	s.config.snippetField = f.ID
	s.config.snippetTitle = f.Title
	s.config.snippetText = f.Value
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(true)
}

// fieldEditor 画字段控件，并在复合值嵌有机器档案键时补一行只读标注。
// 复合值本身仍按 Opaque/append 规则编辑，行内不改机器键。
func (s *Shell) fieldEditor(f Field) {
	if f.CollectionRef != "" {
		// 值只是集合 define 的引用：编辑在集合自己的板块，这里跳转。

		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Text(locales.FieldCollectionRefHint()).Style(textStyleLabelMuted(), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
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
	if f.InheritedFrom != "" {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
			s.inheritBadge(f.InheritedFrom)
			ui.Text("编辑时可选择仅覆写当前主机或修改基类").Style(textStyleCaption())
		})
	}
	if f.Machine == nil {
		s.machineRefsNote(f)
	}
}

// machineRefsNote 标注复合值里嵌着的机器档案键；点击打开机器板块。
func (s *Shell) machineRefsNote(f Field) {
	if len(f.MachineRefsInComposite) == 0 {
		return
	}

	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
		chip(locales.FieldMachineRef(), "")
		ui.Text(locales.FieldMachineRefsComposite(strings.Join(f.MachineRefsInComposite, ", "))).Style(textStyleCaption(), style.SingleLine(true))
		ui.Row().Style(style.Grow(1))
		textButton(locales.FieldMachineRefOpen()).OnClick(func() {
			s.router.Push("/section/machines")
		})
	})
}

// forkexecArgvEditor 画 forkexec start 的结构化 argv：程序只读标注，
// 字符串参数逐条行内编辑，引用/插值参数只读。引用参数可删除但行内不可改值；结构性改动走代码片段。
func (s *Shell) forkexecArgvEditor(f Field) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Text(locales.ForkexecProgram()).Style(textStyleCaptionStrong(), style.TextColor(textAccent), style.Width(92), style.NoShrink(true))
			ui.Text(f.Argv.Program.Text).Style(textStyleBody(), style.SingleLine(true), style.Grow(1))
			if f.Argv.Program.Kind != "" && f.Argv.Program.Kind != "string" {
				chip(locales.FieldOpaque(), "")
			}
			if f.Argv.Program.Kind != "" {
				ui.Text(f.Argv.Program.Kind).Style(textStyleCaption())
			}
		})
		for i, arg := range f.Argv.Args {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(itoa(i+1)).Style(textStyleCaption(), style.Width(24), style.NoShrink(true), tabularNums())
				if arg.Editable {
					key := f.ID + "#argv" + itoa(i)
					draft := s.config.draftValue(key, arg.Text)
					input := valueInput(draft)
					input.Style(style.Width(style.Fill))
					onSubmitSafe(input, func() {
						if v := draft.Peek(); v != arg.Text {
							s.setForkexecArg(f.ID, i, v)
						}
					})
					textButton("×").OnClick(func() {
						s.removeForkexecArg(f.ID, i)
					})
					return
				}
				ui.Text(arg.Text).Style(textStyleLabelMuted(), style.SingleLine(true), style.Grow(1))
				chip(locales.FieldOpaque(), "")
				if arg.Kind != "" {
					ui.Text(arg.Kind).Style(textStyleCaption())
				}
				textButton("×").OnClick(func() {
					s.removeForkexecArg(f.ID, i)
				})
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			key := f.ID + "#argvadd"
			draft := s.config.draftValue(key, "")
			input := valueInput(draft)
			input.Placeholder(locales.ForkexecArgAdd())
			input.Style(style.Width(style.Fill))
			onSubmitSafe(input, func() {
				if v := strings.TrimSpace(draft.Peek()); v != "" {
					s.addForkexecArg(f.ID, v)
					draft.Set("")
				}
			})
		})
		ui.Text(locales.ForkexecArgvHint()).Style(textStyleCaption())
		if len(f.Assets) > 0 {
			s.assetPillsRow(f.Assets)
		}
		if len(f.Symbols) > 0 {
			s.symbolPillsRow(f.Symbols)
		}
	})
}

// machineRefEditor 画机器引用字段：值是机器档案里那个键的当前值，编辑
// 写回档案那一处，引用本身不动，因此所有消费点（这里、服务、内核参数）
// 跟着档案一起变。缺键时只读并提示先补键；列表值显示项数，结构在档案
// 源码里改。
func (s *Shell) machineRefEditor(f Field) {
	ref := f.Machine
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			chip(locales.FieldMachineRef(), "")
			ui.Text("'" + ref.Key).Style(textStyleLabelMuted())
			switch {
			case !ref.Found && ref.Required:
				chip(locales.FieldMachineRefMissing(ref.Key), "warn")
			case !ref.Found && ref.Default != "":
				ui.Text(locales.FieldMachineRefDefault(ref.Default)).Style(textStyleLabelMuted())
			case !ref.Found:
				ui.Text(locales.FieldMachineRefUnset()).Style(textStyleLabelMuted())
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
			s.schemeValueEditor("mr#"+f.ID, value, false, nil)
		case ref.Kind == "list" || ref.Kind == "quote":
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(locales.FieldMachineRefList(ref.Count)).Style(textStyleLabelMuted())
				chip(locales.FieldMachineRefListSource(), "")
			})
		case f.Kind == "bool":
			on := s.config.switchFlag("mrb#"+f.ID, f.Value == "#t" || f.Value == "#true")
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(func() string { return boolStatusText(on.Get()) }).Style(textStyleLabelMuted())
				ui.Switch(on, "").OnChange(func() {
					s.setFieldText(f.ID, ofBool(on.Peek()))
				})
			})
		default:
			s.schemeValueEditor("mr#"+f.ID, f.Value, true, func(v string) {
				s.setFieldText(f.ID, v)
			})
		}
		ui.Text(locales.FieldMachineRefHint(ref.File)).Style(textStyleCaption())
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
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
		if len(items) > 0 {
			// chip 流：已有项横向排列自动换行，每项可单独删除。控件的
			// 增删对象与值本身的对应关系一目了然（DESIGN.md 偏好行）。
			ui.Row().Style(style.Width(style.Fill), style.Wrap(true), style.Gap(gapAtom)).Children(func() {
				for i, item := range items {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom), style.Padding(padBadgeY, padBadgeX, padBadgeY, padControlX), style.Radius(pillRadius), style.Background(fillWell), style.MaxWidth(420)).Children(func() {
						ui.Text(item).Style(textStyleLabel(), style.SingleLine(true), style.Ellipsis("…"))
						ui.ButtonBase().Style(style.Padding(space0, gapAtom), style.Radius(pillRadius)).Children(func() {
							ui.Text("×").Style(textStyleLabelMuted())
						}).OnClick(func() {
							rest := append(append([]string{}, items[:i]...), items[i+1:]...)
							commit(strings.Join(rest, "\n"))
						})
					})
				}
			})
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			draft := s.config.draftValue("slist#"+fieldKey(f), "")
			if len(f.Options) > 0 {
				ac := ui.Autocomplete(draft, f.Options)
				ac.Placeholder(locales.ListAddPlaceholder())
				ac.Style(inputLook(), style.Grow(1), style.MinWidth(0))
			} else {
				ti := valueInput(draft)
				ti.Placeholder(locales.ListAddPlaceholder())
				ti.Style(style.Grow(1), style.MinWidth(0))
			}
			add := tonalButton(locales.ActionAdd())
			add.Disabled(func() bool { return strings.TrimSpace(draft.Get()) == "" }).OnClick(func() {
				item := strings.TrimSpace(draft.Peek())
				if item == "" {
					return
				}
				commit(strings.Join(append(append([]string{}, items...), item), "\n"))
				draft.Set("")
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
		emptyStateAction(iconAlert(), locales.PluginEmpty(), locales.PluginEmptyHint(), locales.PluginRescan(), func() {
			if a := s.act(); a != nil {
				a.Refresh()
			}
		}, "", nil)
		return
	}
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			// 插件扫描是异步的，动作又会触发重扫：整页随数据版本重枚举，
			// 不能挂载一次定终身。
			ui.Dynamic(func() {
				_ = s.pluginsRev.Get()
				_ = s.modelRev.Get()
				_ = s.srcRev.Get()
				var st PluginState
				found := false
				for _, cand := range ps.Plugins() {
					if cand.Plugin.ID == id {
						st, found = cand, true
						break
					}
				}
				if !found {
					emptyStateAction(iconAlert(), locales.PageNotFound(), "", locales.PluginRescan(), func() {
						if a := s.act(); a != nil {
							a.Refresh()
						}
					}, "", nil)
					return
				}
				reason := st.Plugin.Err
				if st.State.Err != "" {
					reason = st.State.Err
				}
				if reason != "" {
					card(locales.PluginScanFailed(), st.Plugin.Title.Text(id), func() {
						for _, line := range strings.Split(reason, " | ") {
							ui.Text(line).Style(textStyleLabelMuted())
						}
						textButton(locales.PluginRescan()).OnClick(func() {
							if a := s.act(); a != nil {
								a.Refresh()
							}
						})
					})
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
					emptyStateAction(iconBox(), locales.PluginEmpty(), locales.PluginEmptyHint(), locales.PluginRescan(), func() {
						if a := s.act(); a != nil {
							a.Refresh()
						}
					}, "", nil)
				}
			})
			ui.Column().Style(style.Height(sectionGap))
		})
	})
}

// pluginRow 画一行插件报告：状态徽标、标题与副标题、详情、动作按钮。
func (s *Shell) pluginRow(pluginID string, row plugin.Row) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapAtom), style.Padding(padControlY, space0)).Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Text(orDefault(row.Title, row.ID)).Style(style.FontWeight(style.Bold))
			if row.Status != "" {
				chip(row.Status, pluginTone(row.Status))
			}
			if row.Subtitle != "" {
				ui.Text(row.Subtitle).Style(textStyleLabelMuted())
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
			ui.Text(row.Detail).Style(textStyleLabelMuted())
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
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			// 板块内容随数据版本重枚举：模型重载或说明书变化后要重画。
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				fields := sec.SectionFields(id)
				collections := sec.SectionCollections(id)
				for _, f := range fields {
					title, doc := f.Title, f.Doc
					card(title, doc, func() {
						s.fieldEditor(f)
					})
				}
				for _, col := range collections {
					s.collectionCard(col, "section")
				}
				s.sectionAssetsPanel(id)
				if len(fields) == 0 && len(collections) == 0 {
					emptyStateAction(iconConfig(), locales.NoFields(), locales.NoFieldsHint(), "前往服务页添加", func() {
						s.navigateTo("/config/services")
					}, "查看官方手册", func() {
						s.openDocForCurrentRoute(true)
					})
				}
			})
			ui.Column().Style(style.Height(sectionGap))
		})
	})
}

// appendEditor 编辑复合值字段：每个可编辑锚定列表是一个条目组，
// 引用部分只读展示。
func (s *Shell) appendEditor(f Field) {
	ui.Column().Style(style.Gap(gapTight)).Children(func() {
		for ai, anchor := range f.Anchors {
			if !anchor.Editable {
				if m := anchor.Machine; m != nil {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						chip(locales.FieldMachineRef(), "")
						ui.Text("'"+m.Key).Style(textStyleLabelMuted(), style.SingleLine(true))
						switch {
						case !m.Found && m.Required:
							chip(locales.FieldMachineRefMissing(m.Key), "warn")
						case !m.Found:
							ui.Text(locales.FieldMachineRefUnset()).Style(textStyleLabelMuted())
						default:
							ui.Text(locales.MachineSliceProvided(m.Count)).Style(textStyleBody())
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
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Text(label).Style(textStyleLabelMuted(), style.SingleLine(true))
					chip(locales.FieldOpaque(), "")
				})
				continue
			}
			ui.Column().Style(style.Gap(gapAtom)).Children(func() {
				for ii, item := range anchor.Items {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
						// 行内编辑：每条是一个无边框输入框，Enter 提交
						// 改写该项原文；specifications/字符串条目写回时
						// 加引号，与 listInsert 同一约定。
						key := f.ID + "#a" + itoa(ai) + "#i" + itoa(ii)
						draft := s.config.draftValue(key, item)
						base := inlineEditInput(draft)
						base.Style(style.Grow(1), style.MinWidth(0), textStyleBody())
						onSubmitSafe(base, func() {
							v := strings.TrimSpace(draft.Peek())
							if v == item {
								return
							}
							quoted := ii < len(anchor.ItemQuoted) && anchor.ItemQuoted[ii]
							s.listSet(f.ID, ai, ii, v, quoted)
						})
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
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					draft := s.config.draftValue(f.ID+"#a"+itoa(ai), "")
					valueInput(draft).Placeholder(locales.ListAddPlaceholder()).Style(style.Width(style.Fill))
					tonalButton(locales.ActionAdd()).Disabled(func() bool { return strings.TrimSpace(draft.Get()) == "" }).OnClick(func() {
						item := strings.TrimSpace(draft.Peek())
						if item == "" {
							return
						}
						s.listInsert(f.ID, ai, item)
						draft.Set("")
					})
				})
			})
		}
	})
}

// sortMenuButton 是集合头部的排序入口：弹出菜单选排序方式与方向，
// 选择立即写回。排序只在组内进行，横幅钉住边界不动。
func (s *Shell) sortMenuButton(col Collection) {
	btn := ui.Button(locales.ActionSort()).Style(
		style.Padding(padControlY, padPrimaryX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(palSecondaryContainer),
		style.TextColor(palOnSecondaryContainer),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.98)),
		ui.Animate(trButton),
	)
	btn.Children(func() {
		ui.Icon(iconChevron()).Style(iconSize(iconXS), style.TextColor(textSecondary))
	})
	btn.PopoverMenuButton(func(m *ui.Menu) {
		styleMenu(m)
		a := s.act()
		if a == nil {
			return
		}
		apply := func(kind string, desc bool) {
			s.recordUndoableAsync("已排序集合", nil, func() error {
				return a.SortCollection(col.ID, kind, desc)
			})
		}
		m.Item(locales.SortByNameAsc()).OnClick(func() { apply("name", false) })
		m.Item(locales.SortByNameDesc()).OnClick(func() { apply("name", true) })
		m.Separator()
		m.Item(locales.SortByTimeAsc()).OnClick(func() { apply("time", false) })
		m.Item(locales.SortByTimeDesc()).OnClick(func() { apply("time", true) })
	})
}

// itemDocIndicator 是条目名旁的注释指示器：条目上方有注释时常显
// 亮色 ?，鼠标指上去 tooltip 显示全文，双击弹出编辑框修改。没有
// 注释的条目平时不显示，行悬停时浮现淡色 ? 作为加注释的入口。
func (s *Shell) itemDocIndicator(col Collection, it Item, hovered *ui.Signal[bool]) {
	// 无注释的条目平时不显示 ?：满屏灰问号是噪音。行悬停时浮现，
	// 加注释的入口仍在；有注释的条目常显亮色。
	if it.Doc == "" {
		ui.Show(func() bool { return hovered.Get() }, func() {
			s.itemDocMark(col, it, false)
		})
		return
	}
	s.itemDocMark(col, it, true)
}

// itemDocMark 画一个条目注释指示器：filled 时亮色，否则淡色。
func (s *Shell) itemDocMark(col Collection, it Item, filled bool) {
	key := col.ID + "#i" + itoa(it.Index)
	look := textStyleLabelMuted()
	if filled {
		look = textStyleLabelAccent()
	}
	btn := ui.ButtonBase().Label("编辑条目注释").Style(
		style.MinWidth(24),
		style.MinHeight(24),
		style.Align(style.Center),
		style.Justify(style.Center),
		style.Radius(controlRadius),
		style.Background(style.Transparent),
		style.Hover(style.Background(stateHover)),
		ui.Animate(trEffect),
	).OnClick(func() {
		s.config.itemDocKey = key
		s.config.itemDocErr.Set("")
		s.config.itemDocDraft.Set(it.Doc)
		s.config.itemDocOpen.Set(true)
	})
	btn.Children(func() {
		ui.Text("?").Style(look)
	})
	if it.Doc != "" {
		btn.Tooltip(it.Doc)
	}
}

// itemDocDialog 是条目注释的编辑框：多行文本域，保存经 SetItemDoc
// 最小字节写回。空文本删除整块注释。
func (s *Shell) itemDocDialog() {
	ui.DialogBase(s.config.itemDocOpen, func(backdrop, panel ui.Element) {
		// 对话框每次打开重建内容：正在编辑的条目键在打开时读。
		key := s.config.itemDocKey
		styleDialog(backdrop, panel, 560)
		ui.Text(locales.ItemDocTitle()).Style(textStyleDialogTitle())
		commentEditor(s.config.itemDocDraft, func() {
			s.commitItemDoc(key)
		})
		ui.Show(func() bool { return s.config.itemDocErr.Get() != "" }, func() {
			ui.Text(func() string { return s.config.itemDocErr.Get() }).Style(textStyleLabelDanger())
		})
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Row().Style(style.Grow(1))
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.itemDocOpen.Set(false)
			})
			filledButton("保存注释").OnClick(func() {
				s.commitItemDoc(key)
			})
		})
	})
}

// commitItemDoc 把注释草稿经 SetItemDoc 最小字节写回；空文本删整块注释。
func (s *Shell) commitItemDoc(key string) {
	a := s.act()
	if a == nil {
		return
	}
	// 键的格式是 colID#i<index>；colID 自身含 #，从最后一个 #i 切开。
	coll, idx := splitItemDocKey(key)
	if idx < 0 {
		s.config.itemDocErr.Set("条目键无效")
		return
	}
	text := strings.TrimRight(s.config.itemDocDraft.Peek(), "\n")
	var lines []string
	if text != "" {
		lines = strings.Split(text, "\n")
	}
	s.config.itemDocErr.Set("")
	s.config.itemDocOpen.Set(false)
	s.recordUndoableAsync("已更新条目注释", func() {
		s.config.itemDocOpen.Set(true)
	}, func() error {
		return a.SetItemDoc(coll, idx, lines)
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
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			chip(locales.AlistValueNested(), "")
			textButton(locales.ActionViewSnippet()).OnClick(func() {
				s.openSnippet(col.ID, col.Title)
			})
		})
		return
	case "bool":
		// 布尔用开关不用文本框；SetPair 类型保持会写回 #t/#f。
		on := s.config.switchFlag("alist#"+col.ID+"#"+itoa(it.Index), v == "#t" || v == "#true")
		ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Text(func() string { return boolStatusText(on.Get()) }).Style(textStyleLabelMuted())
			ui.Switch(on, "").OnChange(func() {
				s.setAlistValue(col.ID, it.Index, ofBool(on.Peek()))
			})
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
	// 仓库切了重选文件；侧栏清单的签名在这里核对。核对在工作区的 apply
	// 里：内部要写信号（文件选择与 Git 工作区的数据发布），Effect 里写
	// 信号会弄脏响应图。键是仓库根加变更清单的指纹：任一个变了 apply
	// 才跑。
	ui.Watch(func() string {
		_ = s.srcRev.Get()
		git := s.src.GitState()
		return entriesFingerprint(git.Root, git.Entries)
	}, func(_, _ string) {
		root := s.src.Overview().RepoPath
		if root != s.config.fileRepo {
			s.config.fileRepo = root
			s.selectSourceFile("")
		}
		s.syncGitWorkspace()
	})
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
		pageHeader(locales.NavFiles(), "", func() {
			textButton(locales.ActionRefresh()).OnClick(func() {
				s.src.RefreshFiles()
				s.refresh()
			})
		})
		ui.Split(s.config.fileSplit, func() {
			ui.Column().Style(
				style.Width(style.Fill),
				style.Height(style.Fill),
				style.Padding(cardPadding, padInset, sectionGap, padInset),
				style.Gap(gapTight),
				style.Background(fillCard),
				style.Radius(cardRadius),
				style.Overflow(style.Clip),
			).Children(func() {
				ti := valueInput(s.config.fileQuery)
				ti.Placeholder("筛选仓库文件与脚本…")
				ti.Style(style.Width(style.Fill))
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.End), style.Gap(gapAtom)).Children(func() {
					more := ui.ButtonBase().Label("文件树选项").Tooltip("文件树选项").Style(
						style.MinWidth(minHeightControl),
						style.MinHeight(minHeightControl),
						style.Align(style.Center),
						style.Justify(style.Center),
						style.Radius(buttonPillRadius),
						style.Background(style.Transparent),
						style.Hover(style.Background(stateHover)),
						ui.Animate(trButton),
					)
					more.Children(func() {
						ui.Text("⋯").Style(textStyleBodyMedium(), style.TextColor(textSecondary))
					})
					more.PopoverMenuButton(func(m *ui.Menu) {
						styleMenu(m)
						label := "显示隐藏目录"
						if s.peek.showHidden.Peek() {
							label = "隐藏点号目录"
						}
						m.Item(label).OnClick(func() {
							s.peek.showHidden.Set(!s.peek.showHidden.Peek())
						})
					})
				})
				ui.Show(func() bool {
					_ = s.srcRev.Get()
					return s.src.Overview().RepoPath == ""
				}, func() {
					desc(locales.StatusNoRepo())
				})
				// 变更清单在上，文件树在下；各自有独立圆角底与留白，无需水平分割线。
				ui.Dynamic(func() {
					_ = s.srcRev.Get()
					root := s.src.Overview().RepoPath
					if root == "" {
						return
					}
					ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(200)).Children(func() {
						ui.Column().Style(style.Width(style.Fill), style.Gap(gapAtom)).Children(func() {
							s.gitChangesList(root)
						})
					})
					s.gitCommitBar(root)
				})
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Padding(gapTight, gapTight, space0, gapTight)).Children(func() {
					ui.Text("仓库文件").Style(textStyleLabelMuted(), style.FontWeight(style.Semibold))
					ui.Text(func() string {
						_ = s.filesRev.Get()
						_ = s.modelRev.Get()
						_ = s.srcRev.Get()
						_ = s.config.rev.Get()
						return fmtInt(len(s.browsableFiles()))
					}).Style(textStyleCaption(), tabularNums())
				})
				ui.List(func() []fileTreeRow {
					_ = s.filesRev.Get()
					_ = s.modelRev.Get()
					_ = s.srcRev.Get()
					_ = s.config.rev.Get()
					files := s.browsableFiles()
					// 搜索时平铺：命中的文件不能藏在折叠的目录里，
					// 行显示完整路径（层级信息就是路径本身）。
					if strings.TrimSpace(s.config.fileQuery.Get()) != "" {
						flat := make([]fileTreeRow, 0, len(files))
						for _, f := range files {
							flat = append(flat, fileTreeRow{path: f, name: f})
						}
						return flat
					}
					return fileTreeRows(files, s.config.treeExpanded)
				}, func(row fileTreeRow) string {
					if row.dir {
						return "dir:" + row.path
					}
					return "file:" + row.path
				}, func(row fileTreeRow, r ui.ListRow) {
					s.fileTreeRowContent(row)
				}).RowLabel(func(row fileTreeRow) string { return row.path }).
					Style(style.Width(style.Fill), style.Grow(1), style.Padding(space0, space0, gapTight, space0))
			})
		}, func() {
			ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Gap(cardGap)).Children(func() {
				ui.For(func() []string {
					_ = s.srcRev.Get()
					_ = s.git.rev.Get()
					_ = s.config.rev.Get()
					if s.git.selectedPath != "" {
						return []string{"diff:" + s.git.selectedPath}
					}
					if s.config.codePath != "" {
						return []string{"file:" + s.config.codePath}
					}
					return []string{"summary"}
				}, func(k string) string { return k }, func(_ string) {
					ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Grow(1), style.Gap(cardGap), fadeMotion()).Children(func() {
						ui.Dynamic(func() {
							_ = s.srcRev.Get()
							_ = s.config.rev.Get()
							editing := s.peek.fileEditing.Get()
							if s.git.selectedPath != "" {
								cardFill("", "", func() { s.gitDiffPane(s.git.root) })
								return
							}
							if s.config.codePath == "" {
								s.filesDefaultView()
								return
							}
							curPath := s.config.codePath
							cardFill(curPath, "", func() {
								ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
									if s.peek.fileExec {
										chip("+x 可执行", "ok")
									}
									if len(s.config.fileDefines) > 0 {
										valueSelect(s.config.fileDefine, s.config.fileDefines).Style(style.Grow(1)).OnChange(func() {
											s.scrollToSelectedDefine(s.config.fileDefine.Peek())
										})
										ui.Dynamic(func() {
											if loc, ok := s.selectedDefineLocation(s.config.fileDefine.Get()); ok && loc.Line > 0 {
												lineText := "L" + itoa(loc.Line)
												if loc.EndLine > loc.Line {
													lineText += "–" + itoa(loc.EndLine)
												}
												chip(lineText, "")
											}
										})
										iconTextButton(iconCode, locales.ActionEditSnippet(), func() {
											s.openSnippet(curPath+"#"+s.config.fileDefine.Get(), s.config.fileDefine.Get())
										})
									} else {
										ui.Row().Style(style.Grow(1))
									}
									if s.gitEntryForPath(curPath) != nil {
										textButton("查看 Diff").OnClick(func() {
											if e := s.gitEntryForPath(curPath); e != nil {
												s.peek.fileEditing.Set(false)
												s.peek.fileErr.Set("")
												s.selectGitChange(s.src.GitState().Root, *e, false)
											}
										})
									}
									if s.adv() != nil {
										if editing {
											textButton("退出编辑").OnClick(func() {
												s.toggleFileEditMode()
											})
											filledButton("保存 (" + ui.ShortcutText(ui.Cmd, ui.KeyS) + ")").OnClick(func() {
												s.saveCurrentRepoFile()
											})
										} else {
											tonalButton("编辑文件").OnClick(func() {
												s.toggleFileEditMode()
											})
										}
									}
								})
								ui.Show(func() bool { return s.peek.fileErr.Get() != "" }, func() {
									ui.Text(func() string { return s.peek.fileErr.Get() }).Style(textStyleLabelDanger())
								})
								if s.config.code != nil {
									ui.Column().Style(style.Grow(1), style.Width(style.Fill)).OnKey(func(ev ui.KeyEvent) bool {
										if ev.Key == ui.KeyEscape && s.peek.fileEditing.Peek() {
											s.toggleFileEditMode()
											return true
										}
										if ev.Key == ui.KeyS && ev.Mods == ui.Cmd && s.peek.fileEditing.Peek() {
											s.saveCurrentRepoFile()
											return true
										}
										return false
									}).Children(func() {
										editor.View(s.config.code).Style(style.Grow(1), style.Width(style.Fill))
									})
								}
							})
						})
					})
				})
			})
		}).Limits(ui.SplitLimits{FirstMin: 240, SecondMin: 360}).Gap(cardGap).Style(style.Width(style.Fill), style.Grow(1))
	})
}

func (s *Shell) gitEntryForPath(path string) *deploy.GitStatusEntry {
	for _, e := range s.src.GitState().Entries {
		if e.Path == path {
			cp := e
			return &cp
		}
	}
	return nil
}

// browsableFiles 是左栏的全部文件浏览：包含仓库全部可编辑文本文件与脚本，
// 不再隐藏有未提交修改的文件（改为行内显示 M 徽标），并按隐藏目录开关与查询词过滤。
func (s *Shell) browsableFiles() []string {
	var all []string
	if adv := s.adv(); adv != nil {
		all = adv.RepoFiles()
	}
	if len(all) == 0 {
		all = s.src.Files()
	}
	showHidden := s.peek.showHidden.Get()
	query := strings.ToLower(s.config.fileQuery.Get())
	var files []string
	for _, path := range all {
		if !showHidden && isHiddenRepoPath(path) {
			continue
		}
		if query != "" && !strings.Contains(strings.ToLower(path), query) {
			continue
		}
		files = append(files, path)
	}
	return files
}

// fileTreeRow 是文件树的一行：目录可折叠，文件按层级缩进排在目录下。
type fileTreeRow struct {
	path  string // 仓库相对路径（目录无尾斜杠）
	name  string // 末段名
	depth int    // 0 是仓库根下第一层
	dir   bool
}

// fileTreeRows 把仓库文件清单折叠成可见树行：每层目录优先于文件、
// 同类按名称排序（与文件管理器一致，不依赖输入顺序）；只有祖先链
// 全部展开的子树才出现。搜索过滤后目录树自然稀疏，与 IDE 一致。
func fileTreeRows(files []string, expanded map[string]bool) []fileTreeRow {
	// 先建树：目录是节点，文件挂在直属目录下。
	type node struct {
		dirs  map[string]*node
		files []string
	}
	root := &node{dirs: map[string]*node{}}
	for _, f := range files {
		parts := strings.Split(f, "/")
		n := root
		for _, seg := range parts[:len(parts)-1] {
			child := n.dirs[seg]
			if child == nil {
				child = &node{dirs: map[string]*node{}}
				n.dirs[seg] = child
			}
			n = child
		}
		n.files = append(n.files, f)
	}
	var rows []fileTreeRow
	var emit func(n *node, prefix string, depth int)
	emit = func(n *node, prefix string, depth int) {
		names := make([]string, 0, len(n.dirs))
		for name := range n.dirs {
			names = append(names, name)
		}
		slices.Sort(names)
		for _, name := range names {
			path := name
			if prefix != "" {
				path = prefix + "/" + name
			}
			rows = append(rows, fileTreeRow{path: path, name: name, depth: depth, dir: true})
			if expanded[path] {
				emit(n.dirs[name], path, depth+1)
			}
		}
		slices.Sort(n.files)
		for _, f := range n.files {
			base := f[strings.LastIndex(f, "/")+1:]
			rows = append(rows, fileTreeRow{path: f, name: base, depth: depth})
		}
	}
	emit(root, "", 0)
	return rows
}

// fileTreeRowContent 画文件树的一行：统一 14px 折叠指示槽 + 15px 类型图标列，
// 让根目录文件与目录严格对齐；胶囊选中态与悬停动画与侧栏一致。
func (s *Shell) fileTreeRowContent(row fileTreeRow) {
	indent := float32(treeIndentBase + row.depth*treeIndentStep)
	if row.dir {
		isOpen := func() bool {
			_ = s.config.rev.Get()
			return s.config.treeExpanded[row.path]
		}
		btn := ui.ButtonBase().Style(
			style.Width(style.Fill),
			style.MinHeight(minHeightTreeRow),
			style.Padding(padControlY, gapTight),
			style.PaddingLeft(indent),
			style.Radius(buttonPillRadius),
			style.Hover(style.Background(stateHover)),
			style.Pressed(style.Radius(pressRadius), style.Scale(0.98)),
			ui.Animate(trNav),
		).OnClick(func() {
			if s.config.treeExpanded[row.path] {
				delete(s.config.treeExpanded, row.path)
			} else {
				s.config.treeExpanded[row.path] = true
			}
			s.config.touch()
		})
		btn.Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Icon(iconChevronRight).Style(
					iconSize(iconXS),
					style.TextColor(textSecondary),
					style.Dynamic(func() style.Attr {
						if isOpen() {
							return style.Rotate(90)
						}
						return style.Rotate(0)
					}),
					ui.Animate(trButton),
				)
				ui.Icon(func() *ui.SVG {
					if isOpen() {
						return iconFolderOpen()
					}
					return iconFolder()
				}).Style(
					iconSize(iconSM),
					style.TextColor(func() style.Color {
						if isOpen() {
							return textAccent()
						}
						return textSecondary()
					}),
				)
				ui.Text(row.name).Style(textStyleBodyMedium(), style.Grow(1), style.MinWidth(0), style.SingleLine(true), style.Ellipsis("…"))
			})
		})
		return
	}
	s.browseRowIndented(row, indent)
}

func fileTypeIcon(path string) (func() *ui.SVG, func() style.Color) {
	if strings.HasSuffix(path, ".scm") || strings.HasSuffix(path, ".lock") {
		return iconCode, textAccent
	}
	return iconFileText, textSecondary
}

// browseRowIndented 是树里的文件行：带占位 14px 折叠槽与类型图标，与目录图标列齐。
func (s *Shell) browseRowIndented(row fileTreeRow, indent float32) {
	path := row.path
	modified := s.gitEntryForPath(path) != nil
	selected := func() bool {
		_ = s.config.rev.Get()
		return s.config.codePath == path
	}
	fileIcon, iconColor := fileTypeIcon(path)
	btn := ui.ButtonBase().Style(
		style.Width(style.Fill),
		style.MinHeight(minHeightTreeRow),
		style.Padding(padControlY, gapTight),
		style.PaddingLeft(indent),
		style.Radius(buttonPillRadius),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.98)),
		style.Dynamic(func() style.Attr {
			if selected() {
				return style.Of(
					style.Background(palSecondaryContainer),
					style.Hover(style.Background(stateSelected)),
				)
			}
			return style.Of(
				style.Background(style.Transparent),
				style.Hover(style.Background(stateHover)),
			)
		}),
		ui.Animate(trNav),
	).OnClick(func() {
		s.git.selectedPath = ""
		s.selectSourceFile(path)
	})
	btn.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Box().Style(iconSize(iconXS))
			ui.Icon(fileIcon).Style(iconSize(iconSM), style.TextColor(func() style.Color {
				if selected() {
					return palOnSecondaryContainer()
				}
				return iconColor()
			}))
			ui.Text(row.name).Style(
				textStyleBody(),
				style.Grow(1),
				style.MinWidth(0),
				style.SingleLine(true),
				style.Ellipsis("…"),
				style.Dynamic(func() style.Attr {
					if selected() {
						return style.Of(style.FontWeight(style.Medium), style.TextColor(palOnSecondaryContainer))
					}
					return style.Of(style.FontWeight(style.Regular), style.TextColor(textPrimary))
				}),
			)
			if modified {
				chip("M", "warn")
			}
		})
	})
}

// filesDefaultView 是右栏的默认视图：待应用配置的语义摘要。与变更清单
// 的两两对比不同，这里对比的是打包结果与系统当前代的 configuration.scm。
func (s *Shell) filesDefaultView() {
	pending := s.src.Pending()
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			card(locales.SectionConfigDiff(), "", func() {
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
	ui.Text(pair.New.Path+"  ←  "+pair.Old.Path).Style(textStyleLabelMuted(), style.SingleLine(true))
	if pair.New.Text == "" {
		desc(locales.GitDiffLoading())
		return
	}
	if !pair.Changed() {
		ui.Text(locales.SemNoChanges()).Style(textStyleBody(), style.TextColor(textSecondary))
		return
	}
	entries := semCacheOf(&s.semCache, layer, pair.Old.Text, pair.New.Text)
	// 摘要是数据派生值：外层调用处在随数据版本重建的 Dynamic 里。
	if len(entries) == 0 {
		ui.Text(locales.SemNoChanges()).Style(textStyleBody(), style.TextColor(textSecondary))
		return
	}
	const semSummaryMaxLines = 12
	s.semSummaryLines(entries, semSummaryMaxLines, nil)
}

// locateDefine 通过 CodeLocator 查找仓库里指定顶层 define 的源码位置。
func (s *Shell) locateDefine(name string) (config.DefineLocation, bool) {
	if cl, ok := s.src.(CodeLocator); ok {
		return cl.LocateDefine(name)
	}
	return config.DefineLocation{}, false
}

// openFileAtLine 跳转到文件页、打开指定源码文件并精准滚动到 1-based 目标行。
func (s *Shell) openFileAtLine(path string, line int) {
	if path == "" {
		return
	}
	s.config.fileRepo = s.src.Overview().RepoPath
	s.git.selectedPath = ""
	if s.config.codePath == path && s.config.code != nil {
		if line > 0 {
			scrollEditorToLine(s.config.code, line)
			s.syncDefineAtLine(line)
		}
		s.router.Push("/config/files")
		return
	}
	s.selectSourceFileAt(path, line)
	s.router.Push("/config/files")
}

// selectedDefineLocation 查找当前文件已解析位置表里名为 name 的 define。
func (s *Shell) selectedDefineLocation(name string) (config.DefineLocation, bool) {
	for _, loc := range s.config.fileLocations {
		if loc.Define == name {
			return loc, true
		}
	}
	return config.DefineLocation{}, false
}

// scrollToSelectedDefine 把文件查看器滚动到下拉框选中的 define 所在行。
func (s *Shell) scrollToSelectedDefine(name string) {
	if loc, ok := s.selectedDefineLocation(name); ok && loc.Line > 0 {
		scrollEditorToLine(s.config.code, loc.Line)
	}
}

// syncDefineAtLine 根据目标行号同步下拉框选中的 define。
func (s *Shell) syncDefineAtLine(line int) {
	for _, loc := range s.config.fileLocations {
		if line >= loc.Line && (loc.EndLine == 0 || line <= loc.EndLine) {
			s.config.fileDefine.Set(loc.Define)
			return
		}
	}
}

// selectSourceFile discards stale completions after another selection or refresh.
func (s *Shell) selectSourceFile(path string) {
	s.selectSourceFileAt(path, 0)
}

func (s *Shell) selectSourceFileAt(path string, line int) {
	s.config.fileRevision++
	revision := s.config.fileRevision
	s.config.codePath, s.config.code = path, nil
	s.config.fileDefines = nil
	s.config.fileLocations = nil
	s.config.pendingLine = line
	s.config.fileDefine.Set("")
	s.config.touch()
	if path == "" {
		return
	}
	src := s.src
	adv := s.adv()
	load := func() func() {
		var (
			text    string
			defines []string
			locs    []config.DefineLocation
			sha     [32]byte
			execBit bool
			err     error
		)
		if adv != nil {
			rf, rerr := adv.ReadRepoFile(path)
			if rerr == nil {
				text = string(rf.Data)
				sha = rf.SHA256
				execBit = rf.Executable
				if strings.HasSuffix(path, ".scm") {
					locs = config.ScanDefines(path, rf.Data)
					defines = make([]string, 0, len(locs))
					for _, loc := range locs {
						defines = append(defines, loc.Define)
					}
				}
			} else {
				err = rerr
			}
		} else if cl, ok := src.(CodeLocator); ok {
			text, locs, err = cl.FileLocations(path)
			if err == nil {
				defines = make([]string, 0, len(locs))
				for _, loc := range locs {
					defines = append(defines, loc.Define)
				}
			}
		} else {
			text, defines, err = src.File(path)
			if err == nil {
				locs = config.ScanDefines(path, []byte(text))
				if len(defines) == 0 && len(locs) > 0 {
					defines = make([]string, 0, len(locs))
					for _, loc := range locs {
						defines = append(defines, loc.Define)
					}
				}
			}
		}
		return func() {
			if s.config.fileRevision != revision || s.config.codePath != path {
				return
			}
			if err != nil {
				s.eventErr.Set(err.Error())
				return
			}
			s.peek.fileSHA = sha
			s.peek.fileExec = execBit
			s.peek.fileErr.Set("")
			st := newRepoFileEditor(path, text, !s.peek.fileEditing.Peek())
			st.OnInput = func(ev editor.InputEvent) bool {
				if ev.Kind == editor.InputKeyDown && ev.Mods == ui.Ctrl && ev.Key == ui.KeyS && s.peek.fileEditing.Peek() {
					s.saveCurrentRepoFile()
					return true
				}
				return false
			}
			s.config.code = st
			s.config.fileDefines = defines
			s.config.fileLocations = locs
			if len(defines) > 0 {
				s.config.fileDefine.Set(defines[0])
			}
			if s.config.pendingLine > 0 {
				scrollEditorToLine(s.config.code, s.config.pendingLine)
				s.syncDefineAtLine(s.config.pendingLine)
				s.config.pendingLine = 0
			}
			s.config.touch()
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
