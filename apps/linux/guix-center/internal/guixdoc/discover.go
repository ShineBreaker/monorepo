// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixdoc

import (
	"os"
	"path/filepath"
	"strings"
)

// defaultDirs implements DefaultDirs.
func defaultDirs() []string {
	var dirs []string
	seen := map[string]bool{}
	add := func(dir string) {
		if dir == "" || seen[dir] {
			return
		}
		st, err := os.Stat(dir)
		if err != nil || !st.IsDir() {
			return
		}
		seen[dir] = true
		dirs = append(dirs, dir)
	}
	for _, entry := range strings.Split(os.Getenv("INFOPATH"), ":") {
		add(entry)
	}
	if home, err := os.UserHomeDir(); err == nil {
		add(filepath.Join(home, ".config", "guix", "current", "share", "info"))
	}
	add("/run/current-system/profile/share/info")
	add("/usr/share/info")
	return dirs
}

// baseName is the file base name of a manual in a language:
// "guix.info" for English, "guix.zh_CN.info" for zh_CN.
func baseName(manual, lang string) string {
	if lang == LangEn || lang == "" {
		return manual + ".info"
	}
	return manual + "." + lang + ".info"
}

// findMainFile locates the manual's main file in the library's
// directories, gzipped or plain, returning the full path and whether it
// is gzipped.
func (l *Library) findMainFile(manual, lang string) (path string, gzipped bool) {
	base := baseName(manual, lang)
	for _, dir := range l.dirs {
		for _, ext := range []string{".gz", ""} {
			candidate := filepath.Join(dir, base+ext)
			if st, err := os.Stat(candidate); err == nil && !st.IsDir() {
				return candidate, ext == ".gz"
			}
		}
	}
	return "", false
}
