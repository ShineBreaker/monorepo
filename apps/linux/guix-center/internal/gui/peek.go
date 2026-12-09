// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"path/filepath"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/locales"
)

// peekState holds Define Peek, plain-file inline editor, and editable repo
// file state so editors stay retained across frames.
type peekState struct {
	// Define Peek dialog
	open   *ui.Signal[bool]
	symbol config.SymbolInfo
	refs   []config.SymbolRef
	ed     *editor.State
	err    *ui.Signal[string]

	// Plain-file inline body dialog
	plainOpen *ui.Signal[bool]
	plainRef  config.AssetRef
	plainEd   *editor.State
	plainErr  *ui.Signal[string]

	// Repo file editing mode in pageFiles
	showHidden  *ui.Signal[bool]
	fileEditing *ui.Signal[bool]
	fileDirty   *ui.Signal[bool]
	fileErr     *ui.Signal[string]
	fileSHA     [32]byte
	fileExec    bool
}

func defaultPeekState() peekState {
	return peekState{
		open:        ui.NewSignal(false),
		err:         ui.NewSignal(""),
		plainOpen:   ui.NewSignal(false),
		plainErr:    ui.NewSignal(""),
		showHidden:  ui.NewSignal(false),
		fileEditing: ui.NewSignal(false),
		fileDirty:   ui.NewSignal(false),
		fileErr:     ui.NewSignal(""),
	}
}

func (p *peekState) reset() {
	p.open.Set(false)
	p.plainOpen.Set(false)
	p.fileEditing.Set(false)
	p.fileDirty.Set(false)
	p.err.Set("")
	p.plainErr.Set("")
	p.fileErr.Set("")
	p.symbol = config.SymbolInfo{}
	p.refs = nil
	p.ed = nil
	p.plainRef = config.AssetRef{}
	p.plainEd = nil
	p.fileSHA = [32]byte{}
	p.fileExec = false
}

func (s *Shell) adv() AdvancedSource {
	if a, ok := s.src.(AdvancedSource); ok {
		return a
	}
	return nil
}

// symbolKindLabel formats a repository/local symbol kind for badge display.
func symbolKindLabel(kind config.SymbolKind) string {
	switch kind {
	case config.SymbolVariable:
		return "变量 define"
	case config.SymbolProcedure:
		return "过程 define"
	case config.SymbolSyntax:
		return "语法 define"
	case config.SymbolLocal:
		return "局部 let 绑定"
	default:
		return "符号"
	}
}

// openDefinePeek opens the Define Peek dialog for sym, fetching reverse
// references when available.
func (s *Shell) openDefinePeek(sym config.SymbolInfo) {
	if sym.Name == "" {
		return
	}
	adv := s.adv()
	if adv != nil && sym.Kind != config.SymbolLocal && sym.Snippet == "" {
		if fresh, ok := adv.LookupSymbol(sym.File, sym.Name); ok {
			sym = fresh
		}
	}
	var refs []config.SymbolRef
	if adv != nil && sym.Kind != config.SymbolLocal {
		refs = adv.SymbolReferences(sym.Name)
	}
	s.peek.symbol = sym
	s.peek.refs = refs
	s.peek.ed = nil
	s.peek.err.Set("")
	s.peek.open.Set(true)
	s.config.touch()
}

// symbolPillsRow renders clickable symbol capsules that open Define Peek.
func (s *Shell) symbolPillsRow(syms []config.SymbolInfo) {
	if len(syms) == 0 {
		return
	}
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(6), style.Wrap(true)).Children(func() {
		ui.Text("符号定义").Style(style.FontSize(11), style.FontWeight(style.Medium), style.TextColor(palOnSurfaceVariant), style.NoWrap(true))
		for _, sym := range syms {
			target := sym
			tip := symbolKindLabel(target.Kind) + " · " + target.File
			if target.Line > 0 {
				tip += ":" + itoa(target.Line)
			}
			label := target.Name
			if target.Kind == config.SymbolLocal {
				label = "let " + label
			}
			btn := ui.ButtonBase().Style(
				style.Padding(3, 8),
				style.Radius(pillRadius),
				style.Background(palSurfaceContainerHigh),
				style.BorderWidth(1),
				style.BorderColor(palOutlineVariant),
				style.Hover(style.Background(style.Palette.SurfaceHover)),
			).OnClick(func() {
				s.openDefinePeek(target)
			})
			btn.Tooltip(tip + "（点击速览与原地编辑）")
			btn.Children(func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(4)).Children(func() {
					ui.Icon(iconCode()).Style(style.Width(12), style.Height(12), style.TextColor(palPrimary))
					ui.Text(label).Style(style.FontSize(11), style.FontWeight(style.Medium), style.TextColor(palPrimary), style.NoWrap(true))
				})
			})
		}
	})
}

// assetPillsRow renders clickable asset capsules (scripts, config files,
// missing target warnings with one-click create, and inline plain-file body edits).
func (s *Shell) assetPillsRow(assets []config.AssetRef) {
	if len(assets) == 0 {
		return
	}
	var shown []config.AssetRef
	for _, a := range assets {
		if a.Kind == config.AssetLocalFile || a.Kind == config.AssetPlainFile || a.Kind == config.AssetProgramFile {
			shown = append(shown, a)
		}
	}
	if len(shown) == 0 {
		return
	}
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(6), style.Wrap(true)).Children(func() {
		ui.Text("关联文件").Style(style.FontSize(11), style.FontWeight(style.Medium), style.TextColor(palOnSurfaceVariant), style.NoWrap(true))
		for _, asset := range shown {
			a := asset
			switch a.Kind {
			case config.AssetLocalFile:
				switch {
				case a.Resolved && a.Exists && !a.IsDir:
					label := a.TargetPath
					if a.Executable {
						label += " (+x)"
					}
					clickableChipTip(label, "accent", "点击在文件页打开并编辑 "+a.TargetPath+"（Alt+← 返回）", func() {
						s.openRepoFileForEdit(a.TargetPath, true)
					})
				case a.Resolved && !a.Exists:
					clickableChipTip("缺失: "+a.TargetPath+" · 创建", "warn", "目标文件不存在，点击创建并在文件页编辑", func() {
						s.createAndOpenRepoFile(a.TargetPath, strings.Contains(a.TargetPath, "scripts/"))
					})
				case a.Resolved && a.IsDir:
					chip("目录: "+a.TargetPath, "")
				default:
					chip("动态路径: "+orText(a.Name, "local-file"), "")
				}
			case config.AssetPlainFile:
				label := "内嵌: " + orText(a.Name, "plain-file")
				if a.ContentNode != nil {
					clickableChipTip(label, "", "点击直接编辑 plain-file 内嵌正文（自动处理 Scheme 转义）", func() {
						s.openPlainFileEditor(a)
					})
				} else {
					chip(label+"（计算值）", "")
				}
			case config.AssetProgramFile:
				chip("脚本构造: "+orText(a.Name, "program-file"), "")
			}
		}
	})
}

func (s *Shell) peekEditor() *editor.State {
	if s.peek.ed == nil {
		st := newCodeEditor(s.peek.symbol.Snippet)
		st.OnInput = func(ev editor.InputEvent) bool {
			if ev.Kind == editor.InputKeyDown && ev.Mods == ui.Ctrl && ev.Key == ui.KeyS {
				s.saveDefinePeek()
				return true
			}
			return false
		}
		s.peek.ed = st
	}
	return s.peek.ed
}

func (s *Shell) saveDefinePeek() {
	sym := s.peek.symbol
	ed := s.peek.ed
	if ed == nil || ed.Buffer == nil {
		return
	}
	text := editorSource(ed)
	var err error
	if sym.Kind == config.SymbolLocal {
		adv := s.adv()
		if adv == nil {
			s.peek.err.Set(locales.SnippetNoSource())
			return
		}
		err = s.recordUndoable("修改局部绑定 "+sym.Name, func() error {
			return adv.ReplaceLocalBinding(sym.File, sym.Start, sym.End, text)
		})
	} else {
		a := s.act()
		if a == nil {
			s.peek.err.Set(locales.SnippetNoSource())
			return
		}
		targetID := sym.File + "#" + sym.Name
		err = s.recordUndoable("修改定义 "+sym.Name, func() error {
			return a.ReplaceSnippet(targetID, text)
		})
	}
	if err != nil {
		s.peek.err.Set(err.Error())
		return
	}
	s.peek.err.Set("")
	s.peek.open.Set(false)
	s.toastInfo("已保存定义修改", sym.Name)
}

// definePeekDialog renders the Define Peek modal: source snippet preview and
// inline editing, reverse reference jump list, and file-page jump.
func (s *Shell) definePeekDialog() {
	ui.Watch(func() bool { return s.peek.open.Get() }, func(open, was bool) {
		if was && !open {
			s.peek.ed = nil
		}
	})
	ui.DialogBase(s.peek.open, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(
			style.Width(800),
			style.Height(640),
			style.Padding(pagePadding),
			style.Gap(cardGap),
			style.Radius(dialogRadius),
			style.Background(palSurfaceContainerHigh),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
		)
		ui.Shortcut(ui.Ctrl, ui.KeyS, s.saveDefinePeek)
		sym := s.peek.symbol
		refs := s.peek.refs
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
			ui.Text(sym.Name).Style(style.FontWeight(style.Bold), style.FontSize(16))
			chip(symbolKindLabel(sym.Kind), "accent")
			if sym.File != "" {
				locText := sym.File
				if sym.Line > 0 {
					locText += ":" + itoa(sym.Line)
					if sym.EndLine > sym.Line {
						locText += "–" + itoa(sym.EndLine)
					}
				}
				chip(locText, "")
			}
			if sym.Kind != config.SymbolLocal {
				chip("被 "+itoa(len(refs))+" 处引用", "")
			}
			ui.Row().Style(style.Grow(1))
			if sym.File != "" {
				iconTextButton(iconFiles, "在文件页定位", func() {
					s.peek.open.Set(false)
					s.openFileAtLine(sym.File, sym.Line)
				})
			}
			textButton(locales.ActionCancel()).OnClick(func() {
				s.peek.open.Set(false)
			})
			filledButton("就地保存").OnClick(func() {
				s.saveDefinePeek()
			})
		})
		if sym.Kind == config.SymbolLocal && sym.LocalScope != "" {
			ui.Text("位于 "+sym.LocalScope+" 的局部绑定，保存时仅替换该绑定对字节区间。").Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant))
		} else {
			ui.Text("Ctrl+S 就地保存并写入快照撤销链（支持变量与过程 define）。").Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant))
		}
		ui.Show(func() bool { return s.peek.err.Get() != "" }, func() {
			ui.Text(func() string { return s.peek.err.Get() }).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		})
		ui.Box().Style(
			style.Width(style.Fill),
			style.Grow(1),
			style.MinHeight(240),
			style.Radius(controlRadius),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
			style.Background(palSurfaceContainerLowest),
			style.Overflow(style.Clip),
		).Children(func() {
			editor.View(s.peekEditor()).Style(style.Width(style.Fill), style.Height(style.Fill))
		})
		if len(refs) > 0 {
			ui.Column().Style(style.Width(style.Fill), style.Gap(4)).Children(func() {
				ui.Text("反向引用位置（点击跳转到文件页）").Style(style.FontSize(11), style.FontWeight(style.Medium), style.TextColor(palOnSurfaceVariant))
				ui.Row().Style(style.Width(style.Fill), style.Gap(6), style.Wrap(true)).Children(func() {
					limit := min(len(refs), 12)
					for _, ref := range refs[:limit] {
						r := ref
						label := r.File + ":" + itoa(r.Line)
						if r.Context != "" {
							label += " (" + r.Context + ")"
						}
						clickableChip(label, "", func() {
							s.peek.open.Set(false)
							s.openFileAtLine(r.File, r.Line)
						})
					}
					if len(refs) > limit {
						chip("+"+itoa(len(refs)-limit)+" 处", "")
					}
				})
			})
		}
	})
}

// ---- Plain-File Inline Content Editor ----

func (s *Shell) openPlainFileEditor(asset config.AssetRef) {
	if asset.ContentNode == nil {
		return
	}
	s.peek.plainRef = asset
	s.peek.plainEd = nil
	s.peek.plainErr.Set("")
	s.peek.plainOpen.Set(true)
	s.config.touch()
}

func (s *Shell) plainTextEditor() *editor.State {
	if s.peek.plainEd == nil {
		st := newPlainTextEditor(s.peek.plainRef.InlineText)
		st.OnInput = func(ev editor.InputEvent) bool {
			if ev.Kind == editor.InputKeyDown && ev.Mods == ui.Ctrl && ev.Key == ui.KeyS {
				s.savePlainFile()
				return true
			}
			return false
		}
		s.peek.plainEd = st
	}
	return s.peek.plainEd
}

func (s *Shell) savePlainFile() {
	adv := s.adv()
	if adv == nil {
		s.peek.plainErr.Set(locales.SnippetNoSource())
		return
	}
	ed := s.peek.plainEd
	ref := s.peek.plainRef
	if ed == nil || ed.Buffer == nil || ref.ContentNode == nil {
		return
	}
	content := editorSource(ed)
	err := s.recordUndoable("编辑内嵌文件 "+orText(ref.Name, "plain-file"), func() error {
		return adv.SetPlainFileContent(ref.SourceFile, ref.ContentNode.Start, ref.ContentNode.End, content)
	})
	if err != nil {
		s.peek.plainErr.Set(err.Error())
		return
	}
	s.peek.plainErr.Set("")
	s.peek.plainOpen.Set(false)
	s.toastInfo("已保存内嵌文件正文", orText(ref.Name, ref.SourceFile))
}

func (s *Shell) plainFileDialog() {
	ui.Watch(func() bool { return s.peek.plainOpen.Get() }, func(open, was bool) {
		if was && !open {
			s.peek.plainEd = nil
		}
	})
	ui.DialogBase(s.peek.plainOpen, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(
			style.Width(740),
			style.Height(560),
			style.Padding(pagePadding),
			style.Gap(cardGap),
			style.Radius(dialogRadius),
			style.Background(palSurfaceContainerHigh),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
		)
		ui.Shortcut(ui.Ctrl, ui.KeyS, s.savePlainFile)
		ref := s.peek.plainRef
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
			ui.Text("内嵌文件："+orText(ref.Name, "plain-file")).Style(style.FontWeight(style.Bold), style.FontSize(16))
			if ref.SourceFile != "" {
				chip(ref.SourceFile+":"+itoa(ref.Line), "")
			}
			ui.Row().Style(style.Grow(1))
			textButton(locales.ActionCancel()).OnClick(func() {
				s.peek.plainOpen.Set(false)
			})
			filledButton("保存正文 (Ctrl+S)").OnClick(func() {
				s.savePlainFile()
			})
		})
		ui.Text("直接编辑纯文本正文，保存时自动转义为合法 Scheme 字符串并写入快照链。").Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant))
		ui.Show(func() bool { return s.peek.plainErr.Get() != "" }, func() {
			ui.Text(func() string { return s.peek.plainErr.Get() }).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		})
		ui.Box().Style(
			style.Width(style.Fill),
			style.Grow(1),
			style.Radius(controlRadius),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
			style.Background(palSurfaceContainerLowest),
			style.Overflow(style.Clip),
		).Children(func() {
			editor.View(s.plainTextEditor()).Style(style.Width(style.Fill), style.Height(style.Fill))
		})
	})
}

// ---- Arbitrary Repository File Editing in pageFiles ----

func (s *Shell) openRepoFileForEdit(relPath string, startEditing bool) {
	if relPath == "" {
		return
	}
	s.config.fileRepo = s.src.Overview().RepoPath
	s.git.selectedPath = ""
	s.peek.fileEditing.Set(startEditing)
	s.peek.fileDirty.Set(false)
	s.peek.fileErr.Set("")
	s.selectSourceFileAt(relPath, 0)
	s.router.Push("/config/files")
}

func (s *Shell) createAndOpenRepoFile(relPath string, executable bool) {
	adv := s.adv()
	if adv == nil || relPath == "" {
		return
	}
	initial := []byte("")
	if executable {
		initial = []byte("#!/bin/sh\nset -eu\n")
	}
	err := s.recordUndoable("新建文件 "+relPath, func() error {
		return adv.WriteRepoFile(relPath, initial, [32]byte{}, app.WriteFileOptions{
			Create:     true,
			Executable: executable,
			Summary:    "新建文件 " + relPath,
		})
	})
	if err != nil {
		s.runOrReport(err)
		return
	}
	s.toastInfo("已创建仓库文件", relPath)
	s.openRepoFileForEdit(relPath, true)
}

func (s *Shell) toggleFileEditMode() {
	next := !s.peek.fileEditing.Peek()
	s.peek.fileEditing.Set(next)
	s.peek.fileErr.Set("")
	if s.config.code != nil {
		s.config.code.ReadOnly = !next
		s.config.code.Refresh()
	}
	s.config.touch()
}

func (s *Shell) saveCurrentRepoFile() {
	adv := s.adv()
	if adv == nil || s.config.codePath == "" || s.config.code == nil || s.config.code.Buffer == nil {
		return
	}
	path := s.config.codePath
	text := editorSource(s.config.code)
	expected := s.peek.fileSHA
	execBit := s.peek.fileExec
	err := s.recordUndoable("编辑文件 "+path, func() error {
		return adv.WriteRepoFile(path, []byte(text), expected, app.WriteFileOptions{
			Executable: execBit,
			Summary:    "编辑文件 " + path,
		})
	})
	if err != nil {
		s.peek.fileErr.Set(err.Error())
		return
	}
	s.peek.fileErr.Set("")
	s.peek.fileDirty.Set(false)
	if fresh, rerr := adv.ReadRepoFile(path); rerr == nil {
		s.peek.fileSHA = fresh.SHA256
		s.peek.fileExec = fresh.Executable
	}
	s.toastInfo("已保存文件", filepath.Base(path))
}

func isHiddenRepoPath(p string) bool {
	parts := strings.Split(p, "/")
	for _, seg := range parts[:len(parts)-1] {
		if strings.HasPrefix(seg, ".") {
			return true
		}
	}
	return strings.HasPrefix(filepath.Base(p), ".")
}
