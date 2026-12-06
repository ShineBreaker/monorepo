// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
	"github.com/shinebreaker/guix-center/locales"
)

// 密码框：提权兜底时 app 层通过 PrivilegedAsk 挂起一个请求，外壳弹出
// 对话框，答案经 Answer 回去。对话框在 View 的末尾画，盖住整个窗口。

// PrivilegedAsk 是数据源可选的接口：查询与回答密码请求。
type PrivilegedAsk interface {
	PasswordRequest() (argv []string, reason string, pending bool)
	AnswerPassword(password string)
}

// passwordDialog draws the modal while a request is pending.
func (s *Shell) passwordDialog(c *ui.Context) {
	ask, ok := s.src.(PrivilegedAsk)
	if !ok {
		return
	}
	argv, reason, pending := ask.PasswordRequest()
	if !pending {
		s.passwordOpen = false
		return
	}
	s.passwordOpen = true
	t := c.Theme()
	p := paletteOf(c)
	ui.DialogBase(c, &s.passwordOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf(c).Scrim)
		panel.Width(440).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(c, locales.PasswordTitle()).Bold().FontSize(16)
		if reason != "" {
			ui.Text(c, locales.PasswordReason()).FontSize(12).TextColor(t.TextMuted)
		}
		if len(argv) > 0 {
			ui.Text(c, strings.Join(argv, " ")).FontSize(12).TextColor(t.Warning).SingleLine()
		}
		ui.TextInput(c, &s.passwordText).Password().AutoFocus().FillWidth()
		ui.Row(c).Gap(8).Justify(ui.End).Padding(12, 0, 0, 0).Children(func() {
			if textButton(c, locales.PasswordCancel()).Clicked() {
				s.passwordText = ""
				ask.AnswerPassword("")
				s.passwordOpen = false
			}
			confirm := filledButton(c, locales.PasswordConfirm())
			if confirm.Clicked() {
				pw := s.passwordText
				s.passwordText = ""
				ask.AnswerPassword(pw)
				s.passwordOpen = false
			}
		})
	})
	if !s.passwordOpen {
		// Escape 或点击外面：取消
		if pending {
			ask.AnswerPassword("")
		}
	}
}

// landingState 是一次添加的落点选择。
type landingState struct {
	open    bool
	kind    string
	result  CatalogResult
	options []LandingOption
	pick    int
}

// landingDialog 是"加到哪里"的选择对话框。
func (s *Shell) landingDialog(c *ui.Context) {
	if !s.landing.open {
		return
	}
	t := c.Theme()
	p := paletteOf(c)
	ui.DialogBase(c, &s.landing.open, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf(c).Scrim)
		panel.Width(480).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(c, locales.LandingTitle()).Bold().FontSize(16)
		ui.Text(c, locales.LandingHint(s.landing.result.Name)).FontSize(12).TextColor(t.TextMuted)
		// 落点清单可能很长（服务集合几十个）：限高加滚动，
		// 不然超出的行画出面板外还点不到。
		ui.Scroll(c).MaxHeight(420).Children(func() {
			ui.Column(c).Gap(4).Padding(8, 0, 8, 0).Children(func() {
				for i, opt := range s.landing.options {
					pick := s.landing.pick == i
					row := ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Padding(8, 10, 8, 10).Radius(8)
					if pick {
						row.Background(t.Accent)
					}
					row.Children(func() {
						ui.Column(c).Grow(1).Gap(1).Children(func() {
							ui.Text(c, opt.Title)
							detail := locales.LayerName(opt.Layer)
							if opt.Channel != "" {
								detail += " · " + opt.Channel
								if opt.Category != "" {
									detail += "/" + opt.Category
								}
							}
							ui.Text(c, detail).FontSize(12).TextColor(t.TextMuted)
						})
						if pick {
							ui.Icon(c, iconCheck).FontSize(14).TextColor(t.AccentText)
						}
					})
					if row.Clicked() {
						s.landing.pick = i
					}
				}
			})
		})
		ui.Row(c).Gap(8).Justify(ui.End).Padding(12, 0, 0, 0).Children(func() {
			if textButton(c, locales.PasswordCancel()).Clicked() {
				s.landing.open = false
			}
			if filledButton(c, locales.ActionAdd()).Disabled(s.landing.pick < 0).Clicked() {
				opt := s.landing.options[s.landing.pick]
				s.addToCollection(s.landing.kind, opt.CollectionID, s.landing.result)
				s.landing.open = false
			}
		})
	})
}

// rollbackDialog 在历史页确认回滚；回滚经 polkit，确认后才举手。
func (s *Shell) rollbackDialog(c *ui.Context) {
	if !s.rollbackOpen {
		return
	}
	switch ui.AlertDialog(c, &s.rollbackOpen,
		locales.RollbackTitle(fmtInt(s.rollbackTo)),
		locales.RollbackMessage(),
		locales.PasswordCancel(), locales.RollbackConfirm()) {
	case 1:
		s.confirmRollback()
	}
}

// restoreDialog 确认恢复到编辑历史的一个点。恢复本身入链，
// 确认框的文案就把这层可逆性说死。
func (s *Shell) restoreDialog(c *ui.Context) {
	if !s.deploy.restoreOpen {
		return
	}
	switch ui.AlertDialog(c, &s.deploy.restoreOpen,
		locales.RestoreTitle(),
		locales.RestoreMessage(),
		locales.PasswordCancel(), locales.RestoreConfirm()) {
	case 1:
		s.confirmRestore()
	}
}

// formatAllDialog 确认整文件格式化：这是唯一的文件级格式化入口，
// 确认框说明重写范围与可恢复性。
func (s *Shell) formatAllDialog(c *ui.Context) {
	if !s.formatAllOpen {
		return
	}
	switch ui.AlertDialog(c, &s.formatAllOpen,
		locales.FormatAllTitle(),
		locales.FormatAllMessage(),
		locales.PasswordCancel(), locales.FormatAllConfirm()) {
	case 1:
		s.formatAll()
	}
}

// packageDialog 是包「详细」的对话框：频道索引里的元数据全文。
func (s *Shell) packageDialog(c *ui.Context) {
	if !s.config.detailOpen {
		return
	}
	t := c.Theme()
	p := paletteOf(c)
	name := s.config.detailPackage
	info := s.src.PackageDetails(name)
	ui.DialogBase(c, &s.config.detailOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf(c).Scrim)
		panel.Width(560).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Row(c).AlignItems(ui.Center).Gap(12).Children(func() {
			if src := s.src.PackageIcon(name); src != nil {
				ui.Image(c, src).Width(48).Height(48).Shrink(0)
			}
			ui.Column(c).Grow(1).MinWidth(0).Gap(2).Children(func() {
				ui.Text(c, name).Bold().FontSize(17).SingleLine()
				if info != nil && info.Synopsis != "" {
					ui.Text(c, info.Synopsis).FontSize(12).TextColor(t.TextMuted).Wrap()
				}
			})
		})
		if info == nil {
			ui.Text(c, locales.PackageNoInfo()).FontSize(12).TextColor(t.TextMuted).Padding(12, 0, 0, 0)
			return
		}
		ui.Column(c).Gap(6).Padding(14, 0, 0, 0).Children(func() {
			row := func(label, value string) {
				if value == "" {
					return
				}
				ui.Row(c).FillWidth().Gap(12).Children(func() {
					ui.Column(c).Width(96).Shrink(0).Children(func() {
						ui.Text(c, label).FontSize(12).TextColor(t.TextMuted)
					})
					ui.Column(c).Grow(1).MinWidth(0).Children(func() {
						ui.Text(c, value).FontSize(12).Wrap()
					})
				})
			}
			row(locales.ColVersion(), info.Version)
			row(locales.ColChannels(), info.Channel+"  "+info.Module)
			row(locales.MetaLicense(), info.License)
			row(locales.MetaHomePage(), info.HomePage)
			row(locales.MetaLocation(), info.Location)
			if info.Description != "" {
				ui.Text(c, info.Description).FontSize(12).Wrap().Padding(6, 0, 0, 0)
			}
			if len(info.Inputs) > 0 {
				row(locales.MetaInputs(), itoa(len(info.Inputs)))
			}
		})
	})
}

// registerDialog 把选中条目所在的未注册集合写进一本说明书：顶部选
// 模块，每行一个集合，标题行内编辑，服务集合可选领域。应用时走
// config 层的最小字节插入；失败留在对话框里显示。
func (s *Shell) registerDialog(c *ui.Context) {
	if !s.config.registerOpen {
		return
	}
	t := c.Theme()
	p := paletteOf(c)
	ui.DialogBase(c, &s.config.registerOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf(c).Scrim)
		panel.Width(680).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Row(c).AlignItems(ui.Center).Gap(12).Children(func() {
			ui.Text(c, locales.BatchRegister()).Bold().FontSize(15)
			ui.Row(c).Grow(1)
			if textButton(c, locales.ActionCancel()).Clicked() {
				s.config.registerOpen = false
			}
			if filledButton(c, locales.ActionSnippetApply()).Clicked() {
				s.registerSelected()
			}
		})
		ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
			ui.Text(c, locales.BatchRegisterHint()).FontSize(12).TextColor(t.TextMuted)
			if ui.Select(c, &s.config.registerModule, s.registerTargets()).Changed() {
			}
		})
		if s.config.registerErr != "" {
			ui.Text(c, s.config.registerErr).FontSize(12).TextColor(t.Danger).Wrap()
		}
		ui.Scroll(c).Fill().Children(func() {
			ui.Column(c).Gap(8).Children(func() {
				for _, id := range s.config.registerColls {
					rowID := id
					ui.Column(c).FillWidth().Padding(10).Radius(12).Border(1, p.OutlineVariant).Gap(6).Children(func() {
						ui.Text(c, rowID).FontSize(11).Font("monospace").TextColor(t.TextMuted).Wrap()
						ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
							title := s.config.registerTitles[rowID]
							input := ui.TextInput(c, &title).Grow(1).MinWidth(0)
							if input.Changed() {
								s.config.registerTitles[rowID] = title
							}
							kind := ""
							for _, col := range s.src.Collections() {
								if col.ID == rowID {
									kind = col.Kind
									break
								}
							}
							if kind == "services" {
								domain := s.config.registerDomains[rowID]
								options := []string{"", "network", "desktop", "system"}
								labels := make([]string, len(options))
								copy(labels, options)
								labels[0] = locales.RegisterDomainNone()
								pick := domain
								if pick == "" {
									pick = labels[0]
								}
								if ui.Select(c, &pick, labels).Changed() {
									if pick == labels[0] {
										s.config.registerDomains[rowID] = ""
									} else {
										s.config.registerDomains[rowID] = pick
									}
								}
							}
						})
					})
				}
			})
		})
	})
}

// snippetDialog 是「代码片段」：可编辑集合 define 原文（含文档注释）。
// 编辑器按 Lisp 的语法级习惯塑造：Enter 按括号深度自动缩进，Tab 用
// read-print 派的格式化器就地规整当前文本，Shift-Tab 把当前行反缩进
// 两个空格；工具栏的「格式化」与 Tab 同效。应用时整段替换原 define，
// 校验在 config 层；失败留在对话框里显示。
func (s *Shell) snippetDialog(c *ui.Context) {
	if !s.config.snippetOpen {
		return
	}
	t := c.Theme()
	p := paletteOf(c)
	ui.DialogBase(c, &s.config.snippetOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf(c).Scrim)
		panel.Width(760).Height(620).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Row(c).AlignItems(ui.Center).Gap(12).Children(func() {
			ui.Text(c, s.config.snippetTitle).Bold().FontSize(15)
			ui.Row(c).Grow(1)
			if textButton(c, locales.ActionFormat()).Clicked() {
				s.formatSnippetDraft()
			}
			if textButton(c, locales.ActionCancel()).Clicked() {
				s.config.snippetOpen = false
			}
			if filledButton(c, locales.ActionSnippetApply()).Clicked() {
				s.applySnippet()
			}
		})
		hint := locales.SnippetHint()
		if s.config.snippetField != "" {
			hint = locales.SnippetFieldHint()
		}
		ui.Text(c, hint).FontSize(11).TextColor(t.TextMuted).Wrap()
		if s.config.snippetErr != "" {
			ui.Text(c, locales.SnippetInvalid()+"："+s.config.snippetErr).FontSize(12).TextColor(t.Danger).Wrap()
		}
		ui.TextArea(c, &s.config.snippetText).Fill().Font("monospace").FontSize(12).
			OnTextKey(func(k ui.TextKey) bool {
				return snippetKeyHook(k)
			})
	})
}

// snippetKeyHook 给片段编辑器加 Lisp 习惯的按键行为：
// Tab 就地格式化，Shift-Tab 反缩进当前行，Enter 复制当前行缩进并按
// 行尾的开括号加深一层。这些都只动文本域的内容，与文件无关；写文件
// 只发生在「应用」。
func snippetKeyHook(k ui.TextKey) bool {
	switch {
	case k.Key == ui.KeyTab && k.Mods == 0:
		text := k.Text()
		formatted, err := sexp.FormatRange([]byte(text), 0, len(text), 0)
		if err != nil {
			return true // 格式化失败不换文本，但 Tab 也不该移焦点
		}
		k.SetText(string(formatted))
		return true
	case k.Key == ui.KeyTab && k.Mods == ui.Shift:
		text := k.Text()
		start, _ := lineAt(text, len(text))
		lines := strings.Split(text, "\n")
		if start < len(lines) {
			lines[start] = dedent(lines[start], 2)
			k.SetText(strings.Join(lines, "\n"))
		}
		return true
	case k.Key == ui.KeyEnter && k.Mods == 0:
		text := k.Text()
		lineIdx, col := lineAt(text, len(text))
		lines := strings.Split(text, "\n")
		if lineIdx >= len(lines) {
			return false
		}
		line := lines[lineIdx]
		indent := leadingSpaces(line)
		// 行在光标处截断：光标后内容随换行下移。
		before, after := line, ""
		if col < len(line) {
			before, after = line[:col], line[col:]
		}
		if trimmed := strings.TrimRight(before, " \t"); strings.HasSuffix(trimmed, "(") || strings.HasSuffix(trimmed, "[") {
			indent += 2
		}
		lines[lineIdx] = before
		rest := lines[lineIdx+1:]
		head := append([]string{}, lines[:lineIdx+1]...)
		head = append(head, strings.Repeat(" ", indent)+strings.TrimLeft(after, " \t"))
		head = append(head, rest...)
		k.SetText(strings.Join(head, "\n"))
		return true
	}
	return false
}

// lineAt 返回字节偏移 off 所在的行号与行内列（按换行符计）。
// 光标位置拿不到时的退化是把全文当一行尾。
func lineAt(text string, off int) (line, col int) {
	if off > len(text) {
		off = len(text)
	}
	for i := 0; i < off; i++ {
		if text[i] == '\n' {
			line++
			col = 0
		} else {
			col++
		}
	}
	return line, col
}

func leadingSpaces(s string) int {
	n := 0
	for n < len(s) && s[n] == ' ' {
		n++
	}
	return n
}

func dedent(s string, n int) string {
	i := 0
	for i < len(s) && i < n && s[i] == ' ' {
		i++
	}
	return s[i:]
}

// formatSnippetDraft 用格式化器规整对话框里的文本，失败把错误留在
// 对话框而不是动文本。
func (s *Shell) formatSnippetDraft() {
	text := s.config.snippetText
	formatted, err := sexp.FormatRange([]byte(text), 0, len(text), 0)
	if err != nil {
		s.config.snippetErr = err.Error()
		return
	}
	s.config.snippetText = string(formatted)
}

// applySnippet stages the edited define and keeps the model's validation
// error in the dialog, so a broken shape never closes it silently.
func (s *Shell) applySnippet() {
	a := s.act()
	if a == nil {
		s.config.snippetErr = locales.SnippetNoSource()
		return
	}
	// 自动格式化开着就先规整草稿：格式化失败不动文本，
	// 校验错误照常留在对话框里。
	if s.src.Settings().AutoFormat {
		if formatted, ferr := sexp.FormatRange([]byte(s.config.snippetText), 0, len(s.config.snippetText), 0); ferr == nil {
			s.config.snippetText = string(formatted)
		}
	}
	var err error
	switch {
	case s.config.snippetField != "":
		err = a.ReplaceFieldSnippet(s.config.snippetField, s.config.snippetText)
	case s.config.snippetSvcColl != "":
		err = a.ReplaceServiceConfigPairValue(s.config.snippetSvcColl, s.config.snippetSvcIndex, s.config.snippetSvcPair, s.config.snippetText)
	default:
		// define 名变了不是错误，是改名意图：先弹确认窗说明
		// 会同步重写所有引用，确认后再写入。
		if name, nerr := config.SnippetDefineName(s.config.snippetText); nerr == nil {
			if cur := s.collectionDefine(s.config.snippetColl); cur != "" && name != cur {
				s.config.renameOld = cur
				s.config.renameNew = name
				s.config.renameOpen = true
				return
			}
		}
		err = a.ReplaceSnippetRenaming(s.config.snippetColl, s.config.snippetText)
	}
	if err != nil {
		s.config.snippetErr = err.Error()
		return
	}
	s.config.snippetErr = ""
	s.config.snippetOpen = false
}

// collectionDefine 查集合当前的 define 名；查不到返回空串，
// 改名检测退化为普通替换。
func (s *Shell) collectionDefine(collID string) string {
	for _, col := range s.src.Collections() {
		if col.ID == collID {
			return col.Define
		}
	}
	return ""
}

// renameDialog 确认 define 改名：片段里的名字与原名不同时弹出，
// 说明所有引用会被同步重写。
func (s *Shell) renameDialog(c *ui.Context) {
	if !s.config.renameOpen {
		return
	}
	switch ui.AlertDialog(c, &s.config.renameOpen,
		locales.RenameTitle(s.config.renameOld, s.config.renameNew),
		locales.RenameMessage(),
		locales.PasswordCancel(), locales.RenameConfirm()) {
	case 1:
		a := s.act()
		if a == nil {
			return
		}
		if err := a.ReplaceSnippetRenaming(s.config.snippetColl, s.config.snippetText); err != nil {
			s.config.snippetErr = err.Error()
			return
		}
		s.config.snippetErr = ""
		s.config.snippetOpen = false
	}
}

// gitInitDialog 在非 git 仓库打开后提示一次：编辑历史依赖 git 快照链，
// 初始化是用户点头的动作，程序不擅自执行。「暂不」本会话内不再问。
func (s *Shell) gitInitDialog(c *ui.Context) {
	if s.gitInitDismissed {
		return
	}
	gb, ok := s.src.(GitBacked)
	if !ok || gb.RepoIsGit() {
		return
	}
	open := true
	switch ui.AlertDialog(c, &open,
		locales.GitInitTitle(),
		locales.GitInitMessage(),
		locales.GitInitLater(), locales.GitInitConfirm()) {
	case 1:
		if a := s.act(); a != nil {
			if err := a.InitGit(); err != nil {
				s.eventErr = err
			}
		}
		s.gitInitDismissed = true
	case 0:
		s.gitInitDismissed = true
	}
}
