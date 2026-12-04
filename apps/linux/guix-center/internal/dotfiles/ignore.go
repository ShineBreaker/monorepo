// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package dotfiles

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// defaultIgnore is GNU Stow's built-in ignore list, verbatim from the DATA
// section of Stow 2.4.1. It applies only when the package has no
// .stow-local-ignore of its own and home has no .stow-global-ignore.
var defaultIgnore = []string{
	"RCS",
	".+,v",
	"CVS",
	`\.\#.+`, // CVS conflict files / emacs lock files
	`\.cvsignore`,
	`\.svn`,
	`_darcs`,
	`\.hg`,
	`\.git`,
	`\.gitignore`,
	`\.gitmodules`,
	`.+~`,    // emacs backup files
	`\#.*\#`, // emacs autosave files
	`^/README.*`,
	`^/LICENSE.*`,
	`^/COPYING`,
}

// localIgnoreAlways is added to every ignore list, as stow does: a
// .stow-local-ignore in the package root is never deployed. A nested one
// is an ordinary file and is deployed.
const localIgnoreAlways = `^/\.stow-local-ignore$`

// ignoreList is a stow ignore list, split the way stow splits it:
// patterns containing "/" match the package relative path as a whole,
// the others match the basename only. Both are anchored, so stow's
// behaviour (exact match, not a substring) is reproduced.
type ignoreList struct {
	paths []*regexp.Regexp
	names []*regexp.Regexp
}

// loadIgnore reads the ignore list that applies to pkgDir. The package's
// .stow-local-ignore wins; otherwise home's .stow-global-ignore, which is
// what stow reads from $HOME; otherwise the built-in list.
func loadIgnore(pkgDir, home string) (ignoreList, error) {
	patterns := parseIgnoreFile(strings.Join(defaultIgnore, "\n"))
	for _, file := range []string{
		filepath.Join(pkgDir, MarkerIgnore),
		filepath.Join(home, ".stow-global-ignore"),
	} {
		if _, err := os.Stat(file); err != nil {
			continue
		}
		data, err := os.ReadFile(file)
		if err != nil {
			return ignoreList{}, fmt.Errorf("%w: 读取 %s: %v", errs.ErrValidation, file, err)
		}
		patterns = parseIgnoreFile(string(data))
		break
	}
	patterns = append(patterns, localIgnoreAlways)
	return compileIgnore(patterns)
}

// parseIgnoreFile strips comments and blank lines the way stow does:
// a line starting with # is a comment, a run of whitespace and a # ends
// the pattern, and \# is an escaped literal #.
func parseIgnoreFile(text string) []string {
	var patterns []string
	for _, line := range strings.Split(text, "\n") {
		line = strings.TrimSpace(line)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		line = stripTrailingComment(line)
		line = strings.ReplaceAll(line, `\#`, "#")
		if line == "" {
			continue
		}
		patterns = append(patterns, line)
	}
	return patterns
}

// stripTrailingComment cuts "pattern   # note" at the whitespace before
// the comment, keeping a # that is part of the pattern.
func stripTrailingComment(line string) string {
	for i := 1; i+1 < len(line); i++ {
		if line[i] != '#' {
			continue
		}
		if line[i-1] == ' ' || line[i-1] == '\t' {
			return strings.TrimRight(line[:i], " \t")
		}
	}
	return line
}

func compileIgnore(patterns []string) (ignoreList, error) {
	var list ignoreList
	for _, pattern := range patterns {
		var wrapped string
		var target *[]*regexp.Regexp
		if strings.Contains(pattern, "/") {
			wrapped = `(?:^|/)(?:` + pattern + `)(?:/|$)`
			target = &list.paths
		} else {
			wrapped = `^(?:` + pattern + `)$`
			target = &list.names
		}
		re, err := regexp.Compile(wrapped)
		if err != nil {
			return ignoreList{}, fmt.Errorf("%w: 忽略规则 %q 不是合法正则: %v", errs.ErrValidation, pattern, err)
		}
		*target = append(*target, re)
	}
	return list, nil
}

// ignored says whether the package relative path rel is ignored. rel is
// slash separated and relative to the package root.
func (l ignoreList) ignored(rel string) bool {
	rel = strings.TrimPrefix(rel, "./")
	if rel == "" {
		return false
	}
	text := "/" + rel
	for _, re := range l.paths {
		if re.MatchString(text) {
			return true
		}
	}
	base := rel
	if i := strings.LastIndex(base, "/"); i >= 0 {
		base = base[i+1:]
	}
	for _, re := range l.names {
		if re.MatchString(base) {
			return true
		}
	}
	return false
}
