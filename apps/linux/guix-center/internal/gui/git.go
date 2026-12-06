// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"slices"
	"strings"

	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/locales"
)

type gitFileView struct {
	root                string
	entry               deploy.GitStatusEntry
	staged              bool
	open, confirm, busy bool
	expected            string // original Git bytes, including CRLF
	patch               *editor.State
	err                 error
}

func (s *Shell) gitPanel(c *ui.Context, git app.GitState) {
	ui.Column(c).FillWidth().Gap(6).Children(func() {
		if len(git.Entries) == 0 {
			desc(c, locales.GitClean())
		} else {
			ui.Scroll(c).MaxHeight(300).Children(func() {
				ui.Column(c).FillWidth().Children(func() {
					for _, entry := range git.Entries {
						c.Key(entry.Path)
						ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
							if entry.Staged {
								chip(c, locales.GitStaged(), "ok")
							}
							if entry.Untracked {
								chip(c, locales.GitUntracked(), "")
							} else if entry.Unstaged {
								chip(c, locales.GitUnstaged(), "warn")
							}
							if textButton(c, entry.Path).Clicked() {
								s.openGitFile(git.Root, entry, entry.Staged && !entry.Unstaged)
							}
						})
					}
				})
			})
		}
		ui.Divider(c)
		ui.TextInput(c, &s.deploy.commitMsg).FillWidth()
		staged := slices.ContainsFunc(git.Entries, func(e deploy.GitStatusEntry) bool { return e.Staged })
		if filledButton(c, locales.ActionCommit()).Disabled(!staged || strings.TrimSpace(s.deploy.commitMsg) == "").Clicked() {
			s.commit(git.Root)
		}
	})
}

func (s *Shell) openGitFile(root string, entry deploy.GitStatusEntry, staged bool) {
	a := s.act()
	if a == nil {
		return
	}
	file := &gitFileView{open: true, root: root, entry: entry, staged: staged}
	s.deploy.gitFile = file
	updateAfter(func() func() {
		patch, err := a.GitDiff(root, entry, staged)
		var view *editor.State
		if err == nil {
			view = newPlainPreview(patch)
		}
		return func() { file.expected, file.patch, file.err = patch, view, err }
	})
}

func (s *Shell) gitFileDialog(c *ui.Context) {
	file := s.deploy.gitFile
	if file == nil || !file.open {
		return
	}
	if file.confirm {
		if ui.AlertDialogWith(c, &file.confirm, locales.ActionDiscard(), locales.GitDiscardMessage(file.entry.Path),
			ui.AlertButton{Label: locales.ActionCancel()}, ui.AlertButton{Label: locales.GitDiscardConfirm(), Destructive: true}) == 1 {
			s.changeGitFile(file, true)
		}
		return
	}
	ui.DialogBase(c, &file.open, func(backdrop, panel ui.Element) {
		p := paletteOf(c)
		backdrop.Background(p.Scrim)
		panel.Width(740).Height(520).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(c, file.entry.Path).Bold().FontSize(15).Wrap()
		ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
			if file.entry.Staged && file.entry.Unstaged {
				if textButton(c, locales.GitWorktreeDiff()).Disabled(!file.staged || file.busy).Clicked() {
					s.openGitFile(file.root, file.entry, false)
				}
				if textButton(c, locales.GitIndexDiff()).Disabled(file.staged || file.busy).Clicked() {
					s.openGitFile(file.root, file.entry, true)
				}
			}
			ui.Row(c).Grow(1)
			if textButton(c, locales.GitClose()).Clicked() {
				file.open = false
			}
		})
		if file.err != nil {
			desc(c, file.err.Error())
		} else if file.patch == nil {
			desc(c, locales.GitDiffLoading())
		}
		if file.patch != nil {
			editor.View(c, file.patch).FillWidth().Grow(1)
			ui.Row(c).FillWidth().Justify(ui.End).Gap(8).Children(func() {
				if !file.staged && file.entry.Unstaged && !file.entry.Untracked {
					if dangerTextButton(c, locales.ActionDiscard()).Disabled(file.busy).Clicked() {
						file.confirm = true
					}
				}
				label := locales.GitStage()
				if file.staged {
					label = locales.GitUnstage()
				}
				if filledButton(c, label).Disabled(file.busy).Clicked() {
					s.changeGitFile(file, false)
				}
			})
		}
	})
}

func (s *Shell) changeGitFile(file *gitFileView, discard bool) {
	a := s.act()
	if a == nil || file.busy || file.patch == nil {
		return
	}
	file.busy = true
	root, entry, staged := file.root, file.entry, file.staged
	expected := file.expected
	updateAfter(func() func() {
		var err error
		if discard {
			err = a.Discard(root, entry, expected)
		} else {
			err = a.GitSetStaged(root, entry, !staged)
		}
		return func() {
			file.busy, file.err = false, err
			if err == nil {
				file.open = false
			} else if !file.open && s.deploy.gitFile == file {
				s.eventErr = err
			}
		}
	})
}
