// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"net/url"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/markdown"
	"github.com/egoist/mygo/ui/markdown/parser"

	"github.com/shinebreaker/guix-center/internal/guixdoc"
)

// docTarget 唯一标识文档阅读器定位到的手册、语言、节点与可选锚点。
type docTarget struct {
	Manual string
	Lang   string
	Node   string
	Anchor string
}

// docsState 维护离线 Guix 文档中心（/docs）与右侧上下文文档抽屉共享的状态。
// 引擎（guixdoc.Library）惰性加载，启动零 I/O。
type docsState struct {
	lib         *guixdoc.Library
	rev         *ui.Signal[int]
	drawerOpen  *ui.Signal[bool]
	tocWidth    *ui.Signal[float32]
	manual      *ui.Signal[string]
	lang        *ui.Signal[string]
	query       *ui.Signal[string]
	current     docTarget
	node        *guixdoc.Node
	history     []docTarget
	histIdx     int
	tocExpanded map[string]bool
	symbolCache map[string]string
	mdOptsFull  *markdown.Options
	mdOptsSide  *markdown.Options
}

func newDocsState() docsState {
	return docsState{
		lib:         guixdoc.Open(),
		rev:         ui.NewSignal(0),
		drawerOpen:  ui.NewSignal(false),
		tocWidth:    ui.NewSignal[float32](272),
		manual:      ui.NewSignal(guixdoc.ManualGuix),
		lang:        ui.NewSignal(guixdoc.LangZhCN),
		query:       ui.NewSignal(""),
		histIdx:     -1,
		tocExpanded: map[string]bool{},
		symbolCache: map[string]string{},
	}
}

func (d *docsState) touch() {
	if d.rev != nil {
		d.rev.Update(func(n int) int { return n + 1 })
	}
}

// preferredDocLang 根据应用当前语言设置决定默认手册语言。
func (s *Shell) preferredDocLang() string {
	lang := s.docs.lang.Peek()
	if lang == guixdoc.LangZhCN || lang == guixdoc.LangEn {
		return lang
	}
	if stLang := s.src.Settings().Language; stLang == "en" || stLang == "English" {
		return guixdoc.LangEn
	}
	return guixdoc.LangZhCN
}

// ensureDocLoaded 确保首次进入 /docs 或打开抽屉时有默认节点（Top）。
func (s *Shell) ensureDocLoaded() {
	if s.docs.node != nil {
		return
	}
	if s.docs.lib == nil || !s.docs.lib.Available() {
		return
	}
	manual := s.docs.manual.Peek()
	if manual == "" {
		manual = guixdoc.ManualGuix
	}
	lang := s.preferredDocLang()
	if !s.docs.lib.HasManual(manual, lang) {
		if lang == guixdoc.LangZhCN && s.docs.lib.HasManual(manual, guixdoc.LangEn) {
			lang = guixdoc.LangEn
		} else if lang == guixdoc.LangEn && s.docs.lib.HasManual(manual, guixdoc.LangZhCN) {
			lang = guixdoc.LangZhCN
		}
	}
	s.loadDocTarget(docTarget{Manual: manual, Lang: lang, Node: "Top"}, true)
}

// loadDocTarget 读取并切换到指定文档节点，可选记入历史栈。
func (s *Shell) loadDocTarget(t docTarget, pushHistory bool) bool {
	if s.docs.lib == nil {
		return false
	}
	if t.Manual == "" {
		t.Manual = guixdoc.ManualGuix
	}
	if t.Lang == "" {
		t.Lang = s.preferredDocLang()
	}
	if t.Node == "" {
		t.Node = "Top"
	}
	node, ok := s.docs.lib.Node(t.Manual, t.Lang, t.Node)
	if !ok {
		return false
	}
	t.Manual = node.Manual
	t.Lang = node.Lang
	t.Node = node.Name
	s.docs.current = t
	s.docs.node = node
	s.docs.manual.Set(node.Manual)
	s.docs.lang.Set(node.Lang)
	// 自动展开面包屑沿途目录节点，方便左侧目录树高亮定位。
	for _, crumb := range node.Breadcrumbs {
		if crumb != "Top" && crumb != node.Name {
			s.docs.tocExpanded[node.Manual+"#"+node.Lang+"#"+crumb] = true
		}
	}
	if pushHistory {
		if s.docs.histIdx >= 0 && s.docs.histIdx < len(s.docs.history)-1 {
			s.docs.history = s.docs.history[:s.docs.histIdx+1]
		}
		if len(s.docs.history) == 0 || s.docs.history[len(s.docs.history)-1] != t {
			s.docs.history = append(s.docs.history, t)
			s.docs.histIdx = len(s.docs.history) - 1
		}
	}
	s.docs.touch()
	return true
}

// openDocNode 打开指定手册的节点与可选锚点。drawer=true 时在当前页右侧滑出
// 上下文文档抽屉（若已在 /docs 页则直接就地切换）；drawer=false 时跳转 /docs。
func (s *Shell) openDocNode(manual, nodeName, anchor string, drawer bool) {
	lang := s.preferredDocLang()
	if !s.loadDocTarget(docTarget{Manual: manual, Lang: lang, Node: nodeName, Anchor: anchor}, true) {
		s.ensureDocLoaded()
	}
	if drawer && s.router.Path() != "/docs" {
		s.docs.drawerOpen.Set(true)
	} else {
		s.docs.drawerOpen.Set(false)
		if s.router.Path() != "/docs" {
			s.router.Push("/docs")
		}
	}
}

// osFieldDocs 将 operating-system 常见顶层字段精准映射到 operating-system 参考章节，
// 避免像 host-name 这样的字段在概念索引里误落到其他节。
var osFieldDocs = map[string]bool{
	"host-name":               true,
	"timezone":                true,
	"locale":                  true,
	"locale-libcs":            true,
	"keyboard-layout":         true,
	"bootloader":              true,
	"kernel":                  true,
	"kernel-arguments":        true,
	"kernel-loadable-modules": true,
	"initrd":                  true,
	"initrd-modules":          true,
	"firmware":                true,
	"file-systems":            true,
	"mapped-devices":          true,
	"swap-devices":            true,
	"users":                   true,
	"groups":                  true,
	"packages":                true,
	"services":                true,
	"sudoers-file":            true,
}

// openDocSymbol 通过编程索引或概念索引精确定位 Scheme 符号（服务类型、配置记录、
// 字段、全局变量），并滚动到定义小节。
func (s *Shell) openDocSymbol(symbol string, drawer bool) {
	symbol = strings.TrimSpace(symbol)
	if symbol == "" {
		s.openDocForCurrentRoute(drawer)
		return
	}
	if osFieldDocs[strings.ToLower(symbol)] {
		s.openDocNode(guixdoc.ManualGuix, "operating-system Reference", strings.ToLower(symbol), drawer)
		return
	}
	lang := s.preferredDocLang()
	if s.docs.lib != nil {
		if manual, nodeName, anchor, ok := s.docs.lib.LookupSymbol(lang, symbol); ok {
			s.openDocNode(manual, nodeName, anchor, drawer)
			return
		}
		if manual, nodeName, anchor, ok := s.docs.lib.LookupConcept(lang, symbol); ok {
			s.openDocNode(manual, nodeName, anchor, drawer)
			return
		}
	}
	// 索引未直接命中时退回 /docs 并预填搜索词，保证点击总有下文。
	s.docs.query.Set(symbol)
	s.ensureDocLoaded()
	s.docs.drawerOpen.Set(false)
	s.router.Push("/docs")
}

// OpenDocDrawer 供调试与截图（gcshot）预打开右侧文档抽屉并定位到指定符号或节点。
func (s *Shell) OpenDocDrawer(topic string) {
	if topic == "" {
		s.openDocForCurrentRoute(true)
		return
	}
	s.openDocSymbol(topic, true)
}

// openDocForCurrentRoute 根据当前路由打开最相关的 Guix 官方手册章节。
func (s *Shell) openDocForCurrentRoute(drawer bool) {
	path := s.router.Path()
	switch {
	case path == "/deploy/channels":
		s.openDocNode(guixdoc.ManualGuix, "Channels", "", drawer)
	case path == "/deploy/history" || path == "/deploy/maintenance":
		s.openDocNode(guixdoc.ManualGuix, "Invoking guix system", "", drawer)
	case path == "/deploy":
		s.openDocNode(guixdoc.ManualGuix, "Using the Configuration System", "", drawer)
	case path == "/config/software":
		s.openDocNode(guixdoc.ManualGuix, "Package Management", "", drawer)
	case path == "/config/services":
		s.openDocNode(guixdoc.ManualGuix, "Services", "", drawer)
	case path == "/config/system":
		s.openDocSymbol("operating-system", drawer)
	case path == "/config/network":
		s.openDocNode(guixdoc.ManualGuix, "Networking Services", "", drawer)
	case path == "/config/desktop":
		s.openDocNode(guixdoc.ManualGuix, "Desktop Services", "", drawer)
	case path == "/config/files":
		s.openDocNode(guixdoc.ManualGuix, "Using the Configuration System", "", drawer)
	default:
		s.openDocNode(guixdoc.ManualGuix, "Top", "", drawer)
	}
}

func (s *Shell) toggleDocDrawer() {
	if s.router.Path() == "/docs" {
		return
	}
	if s.docs.drawerOpen.Peek() {
		s.docs.drawerOpen.Set(false)
		return
	}
	if s.docs.node == nil {
		s.openDocForCurrentRoute(true)
		return
	}
	s.docs.drawerOpen.Set(true)
}

// switchDocManual 在参考手册与实用食谱（Cookbook）之间切换。
func (s *Shell) switchDocManual(manual string) {
	if s.docs.manual.Peek() == manual && s.docs.node != nil && s.docs.node.Manual == manual {
		return
	}
	s.loadDocTarget(docTarget{Manual: manual, Lang: s.preferredDocLang(), Node: "Top"}, true)
}

// toggleDocLang 在中文手册与英文原版之间一键切换，并通过 EquivalentNode 停留在同一主题章节。
func (s *Shell) toggleDocLang() {
	cur := s.docs.current
	if cur.Manual == "" {
		cur.Manual = guixdoc.ManualGuix
	}
	if cur.Node == "" {
		cur.Node = "Top"
	}
	fromLang := cur.Lang
	if fromLang == "" {
		fromLang = s.preferredDocLang()
	}
	toLang := guixdoc.LangEn
	if fromLang == guixdoc.LangEn {
		toLang = guixdoc.LangZhCN
	}
	if s.docs.lib == nil || !s.docs.lib.HasManual(cur.Manual, toLang) {
		return
	}
	targetNode := cur.Node
	if mapped, ok := s.docs.lib.EquivalentNode(cur.Manual, fromLang, cur.Node, toLang); ok && mapped != "" {
		targetNode = mapped
	}
	s.loadDocTarget(docTarget{Manual: cur.Manual, Lang: toLang, Node: targetNode, Anchor: cur.Anchor}, true)
}

func (s *Shell) docCanBack() bool { return s.docs.histIdx > 0 }
func (s *Shell) docCanForward() bool {
	return s.docs.histIdx >= 0 && s.docs.histIdx < len(s.docs.history)-1
}

func (s *Shell) docBack() {
	if !s.docCanBack() {
		return
	}
	s.docs.histIdx--
	s.loadDocTarget(s.docs.history[s.docs.histIdx], false)
}

func (s *Shell) docForward() {
	if !s.docCanForward() {
		return
	}
	s.docs.histIdx++
	s.loadDocTarget(s.docs.history[s.docs.histIdx], false)
}

// docMarkdownOptions 构造供 markdown.View 使用的渲染选项：站内 info:// 交叉引用跳转、
// 行内 Scheme 符号自动转链接以及锚点自动滚动。
func (s *Shell) docMarkdownOptions(inDrawer bool) *markdown.Options {
	if inDrawer && s.docs.mdOptsSide != nil {
		return s.docs.mdOptsSide
	}
	if !inDrawer && s.docs.mdOptsFull != nil {
		return s.docs.mdOptsFull
	}
	opts := &markdown.Options{
		WrapCode: inDrawer,
		Anchor: func() string {
			_ = s.docs.rev.Get()
			return s.docs.current.Anchor
		},
		AnchorBlock: findDocAnchorBlock,
		OnLink: func(raw string) {
			if strings.HasPrefix(raw, "info://") {
				s.handleInfoURL(raw, inDrawer)
				return
			}
		},
		CodeLink: func(code string) (string, bool) {
			return s.resolveInlineCodeLink(code)
		},
	}
	if inDrawer {
		s.docs.mdOptsSide = opts
	} else {
		s.docs.mdOptsFull = opts
	}
	return opts
}

func (s *Shell) handleInfoURL(raw string, inDrawer bool) {
	rest := strings.TrimPrefix(raw, "info://")
	manual := s.docs.current.Manual
	if manual == "" {
		manual = guixdoc.ManualGuix
	}
	nodePart := rest
	if idx := strings.IndexByte(rest, '/'); idx >= 0 {
		if m := rest[:idx]; m != "" {
			manual = m
		}
		nodePart = rest[idx+1:]
	}
	anchor := ""
	if idx := strings.IndexByte(nodePart, '#'); idx >= 0 {
		anchor = nodePart[idx+1:]
		nodePart = nodePart[:idx]
	}
	if decoded, err := url.PathUnescape(nodePart); err == nil {
		nodePart = decoded
	}
	if decodedAnchor, err := url.PathUnescape(anchor); err == nil {
		anchor = decodedAnchor
	}
	if nodePart == "" {
		nodePart = "Top"
	}
	s.openDocNode(manual, nodePart, anchor, inDrawer)
}

func (s *Shell) resolveInlineCodeLink(code string) (string, bool) {
	if s.docs.lib == nil {
		return "", false
	}
	code = strings.TrimSpace(code)
	if len(code) < 3 || len(code) > 64 || strings.ContainsAny(code, " \t\n()\"'") {
		return "", false
	}
	// 只给像 Scheme 标识符的词（含连字符、% 前缀、? 结尾或知名关键字）建立自动链接，
	// 避免普通英文单词与路径误匹配。
	if !strings.ContainsAny(code, "-%?") && code != "bootloader" && code != "firmware" && code != "kernel" {
		return "", false
	}
	lang := s.docs.lang.Peek()
	if lang == "" {
		lang = guixdoc.LangZhCN
	}
	cacheKey := lang + "\x00" + code
	if cached, ok := s.docs.symbolCache[cacheKey]; ok {
		return cached, cached != ""
	}
	manual, nodeName, anchor, ok := s.docs.lib.LookupSymbol(lang, code)
	if !ok {
		s.docs.symbolCache[cacheKey] = ""
		return "", false
	}
	dest := "info://" + manual + "/" + url.PathEscape(nodeName)
	if anchor != "" {
		dest += "#" + url.PathEscape(anchor)
	}
	s.docs.symbolCache[cacheKey] = dest
	return dest, true
}

// fieldDocSymbol 从配置字段推断可供手册编程索引精确查询的 Scheme 符号名。
func fieldDocSymbol(f Field) string {
	if f.FieldName != "" {
		return f.FieldName
	}
	if f.ID != "" {
		parts := strings.Split(f.ID, "#")
		cand := parts[len(parts)-1]
		if idx := strings.LastIndexByte(cand, '/'); idx >= 0 {
			cand = cand[idx+1:]
		}
		if cand != "" && !strings.ContainsAny(cand, " \t") {
			return cand
		}
	}
	return ""
}

// ---------- ① 右侧上下文滑出文档抽屉 ----------

func (s *Shell) docDrawer() {
	ui.Column().Style(
		style.Width(440),
		style.NoShrink(true),
		style.Height(style.Fill),
		style.Background(palSurfaceContainerLow),
		style.BorderWidth(0, 0, 0, 1),
		style.BorderColor(palOutlineVariant),
	).Children(func() {
		// 顶部控制栏
		ui.Dynamic(func() {
			_ = s.docs.rev.Get()
			s.ensureDocLoaded()
			node := s.docs.node
			ui.Row().Style(
				style.Width(style.Fill),
				style.Padding(10, 14),
				style.Align(style.Center),
				style.Gap(6),
				style.Background(palSurfaceContainer),
				style.BorderWidth(0, 0, 1, 0),
				style.BorderColor(palOutlineVariant),
			).Children(func() {
				backBtn := iconTextButton(iconBack, "后退", func() { s.docBack() })
				backBtn.Disabled(!s.docCanBack())
				fwdBtn := iconTextButton(iconForward, "前进", func() { s.docForward() })
				fwdBtn.Disabled(!s.docCanForward())
				ui.Row().Style(style.Grow(1))
				if node != nil {
					langLabel := "EN"
					if node.Lang == guixdoc.LangEn {
						langLabel = "中文"
					}
					otherLang := guixdoc.LangEn
					if node.Lang == guixdoc.LangEn {
						otherLang = guixdoc.LangZhCN
					}
					if s.docs.lib != nil && s.docs.lib.HasManual(node.Manual, otherLang) {
						iconTextButton(iconGlobe, langLabel, func() { s.toggleDocLang() })
					}
				}
				kbdBadge("F1")
				iconTextButton(iconClose, "关闭", func() {
					s.docs.drawerOpen.Set(false)
				})
			})
			if s.docs.lib == nil || !s.docs.lib.Available() {
				emptyStateAction(iconBook(), "未检测到本地 GNU Info 手册文件",
					"离线手册通常随 guix 包一同安装在 /run/current-system/profile/share/info。",
					"前往设置", func() { s.docs.drawerOpen.Set(false); s.navigateTo("/settings") },
					"", nil)
				return
			}
			if node == nil {
				emptyState(iconBook(), "未找到本地 Guix 手册", "请确认已安装 GNU Guix 或配置 INFOPATH。")
				return
			}
			s.docBreadcrumbs(node, true)
		})
		// 正文区：ScrollView 按当前节点键挂载，切换章节时自然回到顶部（有锚点则滚至锚点）。
		ui.Dynamic(func() {
			_ = s.docs.rev.Get()
			node := s.docs.node
			if node == nil {
				return
			}
			ui.ScrollView().Key("drawer#"+node.Manual+"#"+node.Lang+"#"+node.Name).Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
				ui.Column().Style(style.Width(style.Fill), style.Padding(16, 18, 20, 18), style.Gap(14)).Children(func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
						chip(manualDisplayName(node.Manual), "accent")
						chip(langDisplayName(node.Lang), "")
					})
					markdown.View(node.Markdown, s.docMarkdownOptions(true)).Style(style.Width(style.Fill))
					s.docSubMenuCards(node, true)
					s.docPrevNextBar(node, true)
				})
			})
		})
		ui.Row().Style(style.Width(style.Fill), style.Padding(8, 14), style.Align(style.Center), style.Gap(8), style.BorderWidth(1, 0, 0, 0), style.BorderColor(palOutlineVariant)).Children(func() {
			ui.Text(func() string {
				_ = s.docs.rev.Get()
				if s.docs.node == nil {
					return ""
				}
				return s.docs.node.Title
			}).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
			iconTextButton(iconExternal, "在完整手册中阅读", func() {
				s.docs.drawerOpen.Set(false)
				s.navigateTo("/docs")
			})
		})
	})
}

// ---------- ② 侧栏独立 Guix 手册完整阅读中心 (/docs) ----------

func (s *Shell) pageDocs() {
	s.ensureDocLoaded()
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
		// 统一页头 + 手册切换 + 中/英一键切换
		pageHeader("Guix 手册", "离线查阅与当前系统版本一致的 GNU Guix 官方参考手册与实用食谱（Cookbook）。", func() {
			ui.Dynamic(func() {
				_ = s.docs.rev.Get()
				curManual := s.docs.manual.Get()
				curLang := s.docs.lang.Get()
				s.docManualPill(guixdoc.ManualGuix, "参考手册", curManual == guixdoc.ManualGuix)
				if s.docs.lib != nil && (s.docs.lib.HasManual(guixdoc.ManualCookbook, guixdoc.LangZhCN) || s.docs.lib.HasManual(guixdoc.ManualCookbook, guixdoc.LangEn)) {
					s.docManualPill(guixdoc.ManualCookbook, "实用食谱", curManual == guixdoc.ManualCookbook)
				}
				otherLang := guixdoc.LangEn
				toggleLabel := "切换 English"
				if curLang == guixdoc.LangEn {
					otherLang = guixdoc.LangZhCN
					toggleLabel = "切换简体中文"
				}
				if s.docs.lib != nil && s.docs.lib.HasManual(curManual, otherLang) {
					tonalIconButton(iconGlobe, toggleLabel, func() { s.toggleDocLang() })
				}
			})
		})

		if s.docs.lib == nil || !s.docs.lib.Available() {
			emptyStateAction(iconBook(), "未检测到本地 GNU Info 手册文件",
				"离线手册通常随 guix 包一同安装在 /run/current-system/profile/share/info，也可通过 INFOPATH 指定其他目录。",
				"前往设置", func() { s.navigateTo("/settings") },
				"", nil)
			return
		}

		// 顶部实时搜索栏
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			ti := ui.TextInput(s.docs.query)
			ti.Placeholder("搜索 Guix 概念、Scheme 符号、服务或命令（例如 openssh-service-type、file-system、频道、回滚）…")
			ti.Style(style.Grow(1), style.MinWidth(0))
			ui.Show(func() bool { return strings.TrimSpace(s.docs.query.Get()) != "" }, func() {
				textButton("清空").OnClick(func() {
					s.docs.query.Set("")
				})
			})
			iconTextButton(iconCompass, "新手路线", func() {
				s.docs.query.Set("")
				s.loadDocTarget(docTarget{Manual: guixdoc.ManualGuix, Lang: s.preferredDocLang(), Node: "Top"}, true)
			})
		})

		// 搜索结果面板（有输入时展示，点选直达对应节点与锚点）
		ui.Show(func() bool { return strings.TrimSpace(s.docs.query.Get()) != "" }, func() {
			s.docSearchResultsPanel()
		})

		// 主分栏：左侧目录树 + 右侧正文阅读器
		ui.Split(s.docs.tocWidth, func() {
			s.docTOCPane()
		}, func() {
			s.docReaderPane()
		}).Limits(ui.SplitLimits{FirstMin: 220, SecondMin: 420}).Gap(cardGap).Style(style.Width(style.Fill), style.Grow(1))
	})
}

func (s *Shell) docManualPill(id, label string, active bool) {
	btn := ui.ButtonBase().Style(
		style.Padding(6, 14),
		style.Radius(pillRadius),
		style.Background(func() style.Color {
			if active {
				return palPrimaryContainer()
			}
			return palSurfaceContainer()
		}),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
		style.Hover(style.Background(style.Palette.SurfaceHover)),
	).OnClick(func() {
		s.switchDocManual(id)
	})
	btn.Children(func() {
		ui.Text(label).Style(
			style.FontSize(12),
			style.NoWrap(true),
			style.FontWeight(func() style.Weight {
				if active {
					return style.Semibold
				}
				return style.Regular
			}),
			style.TextColor(func() style.Color {
				if active {
					return palOnPrimaryContainer()
				}
				return palOnSurface()
			}),
		)
	})
}

func (s *Shell) docSearchResultsPanel() {
	ui.Dynamic(func() {
		q := strings.TrimSpace(s.docs.query.Get())
		lang := s.docs.lang.Get()
		if q == "" || s.docs.lib == nil {
			return
		}
		hits := s.docs.lib.Search(lang, q, 12)
		if len(hits) == 0 {
			manual := s.docs.manual.Get()
			if manual == "" {
				manual = s.docs.current.Manual
			}
			if manual == "" {
				manual = guixdoc.ManualGuix
			}
			if lang == guixdoc.LangZhCN && s.docs.lib.HasManual(manual, guixdoc.LangEn) {
				emptyStateAction(iconSearch(), "没有找到匹配的章节或符号",
					"“"+q+"” 在当前中文手册中没有命中。许多 Guix Scheme 符号与术语只在英文原版中完整收录。",
					"切换英文手册重试", func() { s.toggleDocLang() },
					"清空搜索", func() { s.docs.query.Set("") })
			} else {
				emptyStateAction(iconSearch(), "没有找到匹配的章节或符号",
					"“"+q+"” 没有命中章节标题、索引或正文，可换更短的关键词。",
					"清空搜索", func() { s.docs.query.Set("") },
					"返回目录总览", func() { s.loadDocTarget(docTarget{Manual: manual, Lang: lang, Node: "Top"}, true) })
			}
			return
		}
		listCard("搜索结果（"+itoa(len(hits))+" 条）", "", func() {
			ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(260)).Children(func() {
				ui.Column().Style(style.Width(style.Fill)).Children(func() {
					for i, h := range hits {
						hit := h
						btn := ui.ButtonBase().Style(
							style.Width(style.Fill),
							style.Hover(style.Background(style.Palette.SurfaceHover)),
						).OnClick(func() {
							s.docs.query.Set("")
							s.openDocNode(hit.Manual, hit.NodeName, hit.Anchor, false)
						})
						btn.Children(func() {
							ui.Column().Style(style.Width(style.Fill)).Children(func() {
								ui.Row().Style(style.Width(style.Fill), style.Padding(8, 16), style.Align(style.Center), style.Gap(10)).Children(func() {
									chip(matchKindLabel(hit.MatchKind), matchKindTone(hit.MatchKind))
									ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
										ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
											ui.Text(orDefault(hit.Title, hit.NodeName)).Style(style.FontSize(13), style.FontWeight(style.Medium), style.SingleLine(true))
											ui.Text(manualDisplayName(hit.Manual)).Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant), style.NoWrap(true))
										})
										if hit.Snippet != "" {
											ui.Text(hit.Snippet).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
										}
									})
								})
								if i < len(hits)-1 {
									ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
								}
							})
						})
					}
				})
			})
		})
	})
}

func (s *Shell) docTOCPane() {
	ui.Column().Style(
		style.Width(style.Fill),
		style.Height(style.Fill),
		style.Background(palSurfaceContainer),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
		style.Radius(cardRadius),
	).Children(func() {
		ui.Row().Style(
			style.Width(style.Fill),
			style.Padding(12, 14),
			style.Align(style.Center),
			style.BorderWidth(0, 0, 1, 0),
			style.BorderColor(palOutlineVariant),
		).Children(func() {
			ui.Text("章节目录").Style(style.FontSize(13), style.FontWeight(style.Bold))
		})
		ui.ScrollView().Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
			ui.Dynamic(func() {
				_ = s.docs.rev.Get()
				manual := s.docs.manual.Get()
				lang := s.docs.lang.Get()
				toc := s.docs.lib.TOC(manual, lang)
				ui.Column().Style(style.Width(style.Fill), style.Padding(8, 8, 12, 8), style.Gap(2)).Children(func() {
					s.docTOCNode(manual, lang, &guixdoc.TOCItem{NodeName: "Top", Title: "首页与新手路线"}, 0)
					for _, item := range toc {
						s.docTOCNode(manual, lang, item, 0)
					}
				})
			})
		})
	})
}

func (s *Shell) docTOCNode(manual, lang string, item *guixdoc.TOCItem, depth int) {
	if item == nil {
		return
	}
	active := s.docs.current.Manual == manual && s.docs.current.Node == item.NodeName
	expKey := manual + "#" + lang + "#" + item.NodeName
	hasChildren := len(item.Children) > 0 && depth < 3
	expanded := s.docs.tocExpanded[expKey]
	indent := float32(8 + depth*14)

	ui.Row().Style(
		style.Width(style.Fill),
		style.Align(style.Center),
		style.Padding(0, 4, 0, indent),
		style.Radius(controlRadius),
		style.Background(func() style.Color {
			if active {
				return palPrimaryContainer()
			}
			return style.Transparent
		}),
		style.Hover(style.Background(style.Palette.SurfaceHover)),
	).Children(func() {
		if hasChildren {
			toggle := ui.ButtonBase().Style(style.Padding(4, 4), style.Radius(4)).OnClick(func() {
				s.docs.tocExpanded[expKey] = !s.docs.tocExpanded[expKey]
				s.docs.touch()
			})
			toggle.Children(func() {
				glyph := "▸"
				if expanded {
					glyph = "▾"
				}
				ui.Text(glyph).Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant), style.Width(12))
			})
		} else {
			ui.Box().Style(style.Width(16), style.NoShrink(true))
		}
		rowBtn := ui.ButtonBase().Style(style.Grow(1), style.MinWidth(0), style.Padding(6, 4)).OnClick(func() {
			if hasChildren && !expanded {
				s.docs.tocExpanded[expKey] = true
			}
			s.loadDocTarget(docTarget{Manual: manual, Lang: lang, Node: item.NodeName}, true)
		})
		rowBtn.Children(func() {
			ui.Row().Style(style.Width(style.Fill)).Children(func() {
				label := orDefault(item.Title, item.NodeName)
				ui.Text(label).Style(
					style.FontSize(12),
					style.Grow(1),
					style.MinWidth(0),
					style.SingleLine(true),
					style.FontWeight(func() style.Weight {
						if active {
							return style.Semibold
						}
						return style.Regular
					}),
					style.TextColor(func() style.Color {
						if active {
							return palOnPrimaryContainer()
						}
						return palOnSurface()
					}),
				)
			})
		})
	})
	if hasChildren && expanded {
		for _, child := range item.Children {
			s.docTOCNode(manual, lang, child, depth+1)
		}
	}
}

func (s *Shell) docReaderPane() {
	ui.Column().Style(
		style.Width(style.Fill),
		style.Height(style.Fill),
		style.Background(palSurfaceContainer),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
		style.Radius(cardRadius),
	).Children(func() {
		// 顶部导航条（前进/后退 + 面包屑）
		ui.Dynamic(func() {
			_ = s.docs.rev.Get()
			node := s.docs.node
			ui.Row().Style(
				style.Width(style.Fill),
				style.Padding(8, 16),
				style.Align(style.Center),
				style.Gap(8),
				style.BorderWidth(0, 0, 1, 0),
				style.BorderColor(palOutlineVariant),
			).Children(func() {
				backBtn := iconTextButton(iconBack, "后退", func() { s.docBack() })
				backBtn.Disabled(!s.docCanBack())
				fwdBtn := iconTextButton(iconForward, "前进", func() { s.docForward() })
				fwdBtn.Disabled(!s.docCanForward())
				ui.Box().Style(style.Width(1), style.Height(16), style.Background(palOutlineVariant))
				if node != nil {
					s.docBreadcrumbInline(node, false)
				}
			})
		})
		// 主滚动正文：ScrollView 按当前节点键挂载，切换章节时自动回到顶部，避免沿用上一章的滚动位置。
		ui.Dynamic(func() {
			_ = s.docs.rev.Get()
			node := s.docs.node
			if node == nil {
				emptyState(iconBook(), "请选择左侧章节开始阅读", "")
				return
			}
			ui.ScrollView().Key("reader#"+node.Manual+"#"+node.Lang+"#"+node.Name).Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
				ui.Column().Style(style.Width(style.Fill), style.Padding(20, 28, 28, 28), style.Gap(18)).Children(func() {
					if node.Name == "Top" && node.Manual == guixdoc.ManualGuix {
						s.docQuickGuidesGrid(node.Lang)
					}
					markdown.View(node.Markdown, s.docMarkdownOptions(false)).Style(style.Width(style.Fill))
					s.docSubMenuCards(node, false)
					s.docPrevNextBar(node, false)
				})
			})
		})
	})
}

// docQuickGuidesGrid 渲染新手 6 步快速入门卡片网格，直连手册精选章节。
func (s *Shell) docQuickGuidesGrid(lang string) {
	if s.docs.lib == nil {
		return
	}
	guides := s.docs.lib.QuickGuides(lang)
	if len(guides) == 0 {
		return
	}
	icons := []func() *ui.SVG{iconCompass, iconCpu, iconBox, iconServer, iconHome, iconGit}
	ui.Column().Style(style.Width(style.Fill), style.Gap(10)).Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Icon(iconCompass()).Style(style.Width(16), style.Height(16), style.TextColor(palPrimary))
			ui.Text("新手快速入门路线").Style(style.FontSize(15), style.FontWeight(style.Bold))
		})
		for rowStart := 0; rowStart < len(guides); rowStart += 3 {
			rowEnd := min(rowStart+3, len(guides))
			ui.Row().Style(style.Width(style.Fill), style.Gap(cardGap), style.Align(style.Stretch)).Children(func() {
				for idx := rowStart; idx < rowEnd; idx++ {
					g := guides[idx]
					ic := icons[idx%len(icons)]
					btn := ui.ButtonBase().Style(
						style.Width(0),
						style.Grow(1),
						style.MinWidth(0),
						style.Padding(14),
						style.Radius(cardRadius),
						style.Background(palSurfaceContainerLowest),
						style.BorderWidth(1),
						style.BorderColor(palOutlineVariant),
						style.Hover(style.Background(style.Palette.SurfaceHover)),
					).OnClick(func() {
						s.openDocNode(g.Manual, g.NodeName, "", false)
					})
					btn.Children(func() {
						ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
								ui.Icon(ic).Style(style.Width(16), style.Height(16), style.TextColor(palPrimary))
								ui.Text(g.Title).Style(style.FontSize(13), style.FontWeight(style.Bold), style.SingleLine(true))
							})
							ui.Text(g.Summary).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.MaxLines(2), style.Ellipsis("…"))
						})
					})
				}
			})
		}
		ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
	})
}

func (s *Shell) docBreadcrumbs(node *guixdoc.Node, inDrawer bool) {
	if node == nil || len(node.Breadcrumbs) == 0 {
		return
	}
	ui.Row().Style(
		style.Width(style.Fill),
		style.Padding(6, 14),
		style.Align(style.Center),
		style.Gap(4),
		style.Wrap(true),
		style.Background(palSurfaceContainerLow),
		style.BorderWidth(0, 0, 1, 0),
		style.BorderColor(palOutlineVariant),
	).Children(func() {
		s.docBreadcrumbInline(node, inDrawer)
	})
}

func (s *Shell) docBreadcrumbInline(node *guixdoc.Node, inDrawer bool) {
	ui.Row().Style(style.Align(style.Center), style.Gap(4), style.Grow(1), style.MinWidth(0), style.Wrap(true)).Children(func() {
		for i, crumb := range node.Breadcrumbs {
			c := crumb
			if i > 0 {
				ui.Text("›").Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
			}
			if i == len(node.Breadcrumbs)-1 {
				ui.Text(c).Style(style.FontSize(12), style.FontWeight(style.Medium), style.TextColor(palOnSurface), style.SingleLine(true))
			} else {
				btn := ui.ButtonBase().Style(style.Padding(2, 4), style.Radius(4), style.Hover(style.Background(style.Palette.SurfaceHover))).OnClick(func() {
					s.openDocNode(node.Manual, c, "", inDrawer)
				})
				btn.Children(func() {
					ui.Text(c).Style(style.FontSize(12), style.TextColor(palPrimary), style.SingleLine(true))
				})
			}
		}
	})
}

// docSubMenuCards 将 Info 节点的子菜单渲染为清晰的可点击章节卡片列表。
func (s *Shell) docSubMenuCards(node *guixdoc.Node, inDrawer bool) {
	if node == nil || len(node.Menu) == 0 {
		return
	}
	// 限制大总览页（如 Top）的子节列表长度，避免长菜单淹没阅读区。
	items := node.Menu
	if node.Name == "Top" && len(items) > 16 {
		items = items[:16]
	}
	ui.Column().Style(style.Width(style.Fill), style.Gap(8), style.Padding(8, 0, 0, 0)).Children(func() {
		ui.Text("本节子主题").Style(style.FontSize(13), style.FontWeight(style.Bold), style.TextColor(palOnSurfaceVariant))
		ui.Column().Style(
			style.Width(style.Fill),
			style.Background(palSurfaceContainerLowest),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
			style.Radius(cardRadius),
		).Children(func() {
			for i, m := range items {
				item := m
				targetManual := node.Manual
				if item.Manual != "" {
					targetManual = item.Manual
				}
				btn := ui.ButtonBase().Style(
					style.Width(style.Fill),
					style.Hover(style.Background(style.Palette.SurfaceHover)),
				).OnClick(func() {
					s.openDocNode(targetManual, item.NodeName, "", inDrawer)
				})
				btn.Children(func() {
					ui.Column().Style(style.Width(style.Fill)).Children(func() {
						ui.Row().Style(style.Width(style.Fill), style.Padding(10, 14), style.Align(style.Center), style.Gap(10)).Children(func() {
							ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
								ui.Text(orDefault(item.Label, item.NodeName)).Style(style.FontSize(13), style.FontWeight(style.Medium), style.TextColor(palPrimary), style.SingleLine(true))
								if item.Description != "" {
									ui.Text(item.Description).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.MaxLines(2), style.Ellipsis("…"))
								}
							})
							ui.Icon(iconForward()).Style(style.Width(14), style.Height(14), style.TextColor(palOnSurfaceVariant))
						})
						if i < len(items)-1 {
							ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
						}
					})
				})
			}
		})
	})
}

func (s *Shell) docPrevNextBar(node *guixdoc.Node, inDrawer bool) {
	if node == nil || (node.Prev == "" && node.Next == "" && node.Up == "") {
		return
	}
	ui.Row().Style(
		style.Width(style.Fill),
		style.Padding(12, 0, 0, 0),
		style.Align(style.Center),
		style.Gap(8),
		style.BorderWidth(1, 0, 0, 0),
		style.BorderColor(palOutlineVariant),
	).Children(func() {
		if node.Prev != "" && node.Prev != "(dir)" {
			prev := node.Prev
			iconTextButton(iconBack, "上一节："+prev, func() {
				s.openDocNode(node.Manual, prev, "", inDrawer)
			})
		}
		ui.Row().Style(style.Grow(1))
		if node.Next != "" && node.Next != "(dir)" {
			next := node.Next
			iconTextButton(iconForward, "下一节："+next, func() {
				s.openDocNode(node.Manual, next, "", inDrawer)
			})
		}
	})
}

func manualDisplayName(manual string) string {
	if manual == guixdoc.ManualCookbook {
		return "实用食谱"
	}
	return "参考手册"
}

func langDisplayName(lang string) string {
	if lang == guixdoc.LangEn {
		return "English"
	}
	return "简体中文"
}

func matchKindLabel(kind string) string {
	switch kind {
	case "symbol":
		return "符号"
	case "concept":
		return "概念"
	case "title":
		return "章节"
	default:
		return "正文"
	}
}

func matchKindTone(kind string) string {
	switch kind {
	case "symbol":
		return "accent"
	case "concept":
		return "warn"
	case "title":
		return "ok"
	default:
		return ""
	}
}

// findDocAnchorBlock 在 Markdown 文档块里按符号名精确定位定义标题（#### `sym` …）
// 或字段列表项（- `field`），用于点击服务/字段文档后自动滚到目标定义处。
func findDocAnchorBlock(d *parser.Document, name string) int {
	target := strings.ToLower(strings.TrimSpace(name))
	if d == nil || target == "" {
		return -1
	}
	src := d.Source()
	codePrefix := "`" + target
	fallback := -1
	for i := 1; i < d.Len(); i++ {
		b := d.Block(i)
		if b.Start < 0 || b.End > len(src) || b.Start >= b.End {
			continue
		}
		raw := strings.ToLower(strings.TrimSpace(src[b.Start:b.End]))
		switch b.Kind {
		case parser.Heading:
			if strings.Contains(raw, codePrefix+"`") || strings.Contains(raw, codePrefix+" ") {
				return i
			}
		case parser.Item, parser.Paragraph:
			if fallback < 0 && (strings.HasPrefix(raw, "- "+codePrefix+"`") ||
				strings.HasPrefix(raw, "- "+codePrefix+" ") ||
				strings.HasPrefix(raw, "**"+codePrefix+"`") ||
				strings.HasPrefix(raw, codePrefix+"`")) {
				fallback = i
			}
		}
	}
	return fallback
}
