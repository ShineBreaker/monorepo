// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package icons 按 freedesktop 图标主题规范解析应用图标：从 desktop
// 文件找 Icon 名，再在图标主题里找最接近 48px 的 PNG 或 SVG。找不到
// 的返回 ""，界面落回通用图标。
package icons

import (
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
)

// desktopDirs 按优先级排列：home profile 优先于系统 profile。
var desktopDirs = []string{
	homeRel(".guix-home/profile/share/applications"),
	homeRel(".local/share/applications"),
	"/run/current-system/profile/share/applications",
	"/usr/share/applications",
}

// iconRoots 是 hicolor 主题可能出现的位置。
var iconRoots = []string{
	homeRel(".guix-home/profile/share/icons"),
	homeRel(".local/share/icons"),
	"/run/current-system/profile/share/icons",
	"/usr/share/icons",
	"/usr/share/pixmaps",
}

func homeRel(rel string) string {
	home, err := os.UserHomeDir()
	if err != nil {
		return rel
	}
	return filepath.Join(home, rel)
}

// Lookup 是包名到图标文件路径的缓存解析器。
type Lookup struct {
	mu       sync.Mutex
	desktops map[string]string // 包名（小写）→ Icon 值
	scanned  bool
	cache    map[string]string // Icon 值 → 文件路径（"" 表示没有）
}

func New() *Lookup { return &Lookup{desktops: map[string]string{}, cache: map[string]string{}} }

// Icon 返回包名的图标文件路径；没有对应应用或图标时返回 ""。
func (l *Lookup) Icon(pkg string) string {
	l.mu.Lock()
	defer l.mu.Unlock()
	if !l.scanned {
		l.scanDesktops()
		l.scanned = true
	}
	name, ok := l.desktops[strings.ToLower(pkg)]
	if !ok {
		return ""
	}
	if path, ok := l.cache[name]; ok {
		return path
	}
	path := l.findIcon(name)
	l.cache[name] = path
	return path
}

// scanDesktops 建立包名到 Icon 值的映射。包名匹配 desktop 文件名（去
// .desktop 与组织前缀）或 Name/Exec 的首词，取第一个命中的 desktop 文件。
func (l *Lookup) scanDesktops() {
	for _, dir := range desktopDirs {
		entries, err := os.ReadDir(dir)
		if err != nil {
			continue
		}
		for _, e := range entries {
			if e.IsDir() || !strings.HasSuffix(e.Name(), ".desktop") {
				continue
			}
			data, err := os.ReadFile(filepath.Join(dir, e.Name()))
			if err != nil {
				continue
			}
			icon, exec, noDisplay := parseDesktop(data)
			if icon == "" || noDisplay {
				continue
			}
			base := strings.TrimSuffix(e.Name(), ".desktop")
			// org.example.App → app；无前缀就用全名
			short := base
			if i := strings.LastIndex(base, "."); i >= 0 {
				short = base[i+1:]
			}
			for _, key := range []string{strings.ToLower(base), strings.ToLower(short)} {
				if key != "" {
					if _, dup := l.desktops[key]; !dup {
						l.desktops[key] = icon
					}
				}
			}
			if first := firstWord(exec); first != "" {
				key := strings.ToLower(filepath.Base(first))
				if _, dup := l.desktops[key]; !dup {
					l.desktops[key] = icon
				}
			}
		}
	}
}

func parseDesktop(data []byte) (icon, exec string, noDisplay bool) {
	inEntry := false
	for _, line := range strings.Split(string(data), "\n") {
		line = strings.TrimSpace(line)
		if strings.HasPrefix(line, "[") {
			inEntry = line == "[Desktop Entry]"
			continue
		}
		if !inEntry {
			continue
		}
		if v, ok := strings.CutPrefix(line, "Icon="); ok {
			icon = strings.TrimSpace(v)
		}
		if v, ok := strings.CutPrefix(line, "Exec="); ok {
			exec = strings.TrimSpace(v)
		}
		if v, ok := strings.CutPrefix(line, "NoDisplay="); ok {
			noDisplay = strings.TrimSpace(v) == "true"
		}
	}
	return icon, exec, noDisplay
}

func firstWord(exec string) string {
	exec = strings.TrimSpace(exec)
	if i := strings.IndexAny(exec, " \t"); i > 0 {
		return exec[:i]
	}
	return exec
}

// findIcon 按 freedesktop 规范在 hicolor 主题里找最接近 48px 的图标。
// Icon 值可能是绝对路径，也可能是不带扩展的主题名。
func (l *Lookup) findIcon(name string) string {
	if strings.HasPrefix(name, "/") {
		if _, err := os.Stat(name); err == nil {
			return name
		}
		return ""
	}
	sizes := []string{"48x48", "64x64", "128x128", "scalable", "256x256", "32x32", "96x96", "512x512", "22x22", "24x24", "16x16"}
	for _, root := range iconRoots {
		for _, size := range sizes {
			for _, ext := range []string{".png", ".svg", ".xpm"} {
				for _, sub := range []string{"apps", ""} {
					path := filepath.Join(root, "hicolor", size, sub, name+ext)
					if sub == "" {
						path = filepath.Join(root, "hicolor", size, name+ext)
					}
					if st, err := os.Stat(path); err == nil && st.Mode().IsRegular() {
						return path
					}
				}
			}
		}
		// pixmaps 风格的平铺目录
		for _, ext := range []string{".png", ".svg", ".xpm"} {
			path := filepath.Join(root, name+ext)
			if st, err := os.Stat(path); err == nil && st.Mode().IsRegular() {
				return path
			}
		}
	}
	return ""
}

// px 是 size 目录的像素边长，供排序参考（目前按写死顺序）。
func px(size string) int {
	n, _ := strconv.Atoi(strings.TrimSuffix(size, "x48"))
	return n
}
