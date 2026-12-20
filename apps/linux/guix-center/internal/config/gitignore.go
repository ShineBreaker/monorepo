// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"os"
	"path/filepath"
	"regexp"
)

// tmpIgnoreLine matches a .gitignore line that ignores tmp/. Trailing
// spaces and a carriage return are allowed; a comment or another pattern
// that happens to contain tmp is not a match.
var tmpIgnoreLine = regexp.MustCompile(`(?m)^tmp/[ \t\r]*$`)

// gitignoreIssue advises ignoring tmp/ in a git repository: the bundle
// writes <repo>/tmp/config.scm, and a committed copy would be a second
// truth next to the entry. The model reports this and edits nothing;
// adding the line is the user's decision (SPEC §10).
//
// The repository counts as a git repository when its root holds .git, a
// directory in a plain checkout and a file in a worktree. A repository
// opened from a subdirectory of some other git repository is not one.
func gitignoreIssue(repo *Repo) []Issue {
	if repo == nil || repo.Root == "" {
		return nil
	}
	if _, err := os.Lstat(filepath.Join(repo.Root, ".git")); err != nil {
		return nil
	}
	data, err := os.ReadFile(filepath.Join(repo.Root, ".gitignore"))
	if err != nil && !os.IsNotExist(err) {
		return nil
	}
	if tmpIgnoreLine.Match(data) {
		return nil
	}
	return []Issue{{
		File:    ".gitignore",
		Message: "建议把 tmp/ 加入 .gitignore：bundle 产物写在这里",
	}}
}
