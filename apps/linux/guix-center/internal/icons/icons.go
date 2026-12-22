// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package icons 按 freedesktop 图标主题规范解析应用图标：从 desktop
// 文件找 Icon 名，再在图标主题里找最接近 48px 的 PNG 或 SVG。找不到
// 的返回 ""，界面落回通用图标。
package icons

import (
	"crypto/sha256"
	"encoding/hex"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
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
	themes   map[string]string // 图标名（小写）→ 最优路径（单次扫描，避免未命中时数百次 stat）
	scanned  bool
	cache    map[string]Hit // 小写包名到本地图标及来源，空值记录未命中
}

// Hit 是一次图标解析的结果：Path 是文件路径（"" 表示没找到），
// Origin 说明它怎么来的，调试模式的 tooltip 显示它。
type Hit struct {
	Path   string
	Origin string
}

func New() *Lookup {
	return &Lookup{desktops: map[string]string{}, cache: map[string]Hit{}}
}

// Icon 返回包名的图标文件路径；没有对应应用或图标时返回 ""。
func (l *Lookup) Icon(pkg string) string { return l.Lookup(pkg).Path }

// Lookup 解析包名的图标并说明来源。链：desktop 文件的包名匹配
// （文件名各段后缀、Exec 首词、无品牌前缀的 Name）→ 包名直接当图标名
// 在 hicolor 里找（KDE Connect 这类 desktop 文件名与包名完全无关的
// 应用由这一步兜住）→ 包名归一化变体（去 -bin/-git 后缀）。返回的
// Origin 为空表示没有找到。
func (l *Lookup) Lookup(pkg string) Hit {
	l.mu.Lock()
	defer l.mu.Unlock()
	if !l.scanned {
		l.scanDesktops()
		l.scanThemes()
		l.scanned = true
	}
	key := strings.ToLower(pkg)
	if hit, ok := l.cache[key]; ok {
		return hit
	}
	var hit Hit
	if name, ok := l.desktops[key]; ok {
		if path := l.findIcon(name); path != "" {
			hit = Hit{Path: path, Origin: "desktop 文件 Icon=" + name}
		}
	}
	if hit.Path == "" {
		// 直接当图标名：kdeconnect、foot 这类图标名与包名一致的应用。
		if path := l.findIcon(key); path != "" {
			hit = Hit{Path: path, Origin: "图标主题里的同名条目"}
		}
	}
	if hit.Path == "" {
		// 归一化变体：rayburst-bin → rayburst。
		for _, alt := range nameVariants(key) {
			if alt == key {
				continue
			}
			if name, ok := l.desktops[alt]; ok {
				if path := l.findIcon(name); path != "" {
					hit = Hit{Path: path, Origin: "desktop 文件（" + alt + "）Icon=" + name}
					break
				}
			}
			if path := l.findIcon(alt); path != "" {
				hit = Hit{Path: path, Origin: "图标主题里的 " + alt}
				break
			}
		}
	}
	l.cache[key] = hit
	return hit
}

// nameVariants 是包名的归一化变体，长的在前：剥掉 -bin/-git 这类
// 打包后缀，再按连字符逐段截尾——obs-studio 试 obs，syncthing-gtk
// 试 syncthing。桌面环境的命名惯例（包名 = 应用名 + 修饰）由截尾兜住；
// 误配（netcat-openbsd 落到 netcat）的代价是一张相近图标，可接受。
func nameVariants(name string) []string {
	out := []string{name}
	seen := map[string]bool{name: true}
	add := func(v string) {
		if v != "" && !seen[v] {
			seen[v] = true
			out = append(out, v)
		}
	}
	for _, suffix := range []string{"-bin", "-git", "-svn", "-stable", "-appimage"} {
		if strings.HasSuffix(name, suffix) {
			add(strings.TrimSuffix(name, suffix))
		}
	}
	base := name
	for {
		i := strings.LastIndexByte(base, '-')
		if i <= 0 {
			break
		}
		base = base[:i]
		add(base)
	}
	return out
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
			icon, exec, deskName, noDisplay := parseDesktop(data)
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
			// 无空格的短 Name（ foot、rayburst 这类）也当键。
			if deskName != "" && !strings.ContainsAny(deskName, " \t") {
				key := strings.ToLower(deskName)
				if _, dup := l.desktops[key]; !dup {
					l.desktops[key] = icon
				}
			}
		}
	}
}

func parseDesktop(data []byte) (icon, exec, name string, noDisplay bool) {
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
		// 只取未本地化的 Name=，Name[xx] 是翻译不参与键。
		if v, ok := strings.CutPrefix(line, "Name="); ok {
			name = strings.TrimSpace(v)
		}
		if v, ok := strings.CutPrefix(line, "NoDisplay="); ok {
			noDisplay = strings.TrimSpace(v) == "true"
		}
	}
	return icon, exec, name, noDisplay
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
func (l *Lookup) scanThemes() {
	l.themes = map[string]string{}
	sizes := []string{"48x48", "64x64", "128x128", "scalable", "256x256", "32x32", "96x96", "512x512", "22x22", "24x24", "16x16"}
	extRank := func(ext string) int {
		switch ext {
		case ".png":
			return 0
		case ".svg":
			return 1
		case ".xpm":
			return 2
		default:
			return -1
		}
	}
	scanDir := func(dir string) {
		entries, err := os.ReadDir(dir)
		if err != nil {
			return
		}
		bestExt := map[string]int{}
		for _, e := range entries {
			if e.IsDir() {
				continue
			}
			ext := strings.ToLower(filepath.Ext(e.Name()))
			rank := extRank(ext)
			if rank < 0 {
				continue
			}
			key := strings.ToLower(strings.TrimSuffix(e.Name(), filepath.Ext(e.Name())))
			if prev, exists := bestExt[key]; !exists || rank < prev {
				bestExt[key] = rank
				if _, already := l.themes[key]; !already || rank < prev {
					// Preserve higher-priority dir/size hits already recorded in l.themes
					if !exists && already {
						continue
					}
					l.themes[key] = filepath.Join(dir, e.Name())
				}
			}
		}
	}
	for _, root := range iconRoots {
		for _, size := range sizes {
			scanDir(filepath.Join(root, "hicolor", size, "apps"))
			scanDir(filepath.Join(root, "hicolor", size))
		}
		scanDir(root)
	}
}

func (l *Lookup) findIcon(name string) string {
	if strings.HasPrefix(name, "/") {
		if _, err := os.Stat(name); err == nil {
			return name
		}
		return ""
	}
	if l.themes != nil {
		if path, ok := l.themes[strings.ToLower(name)]; ok {
			return path
		}
		return ""
	}
	return ""
}

// FetchFavicon reads or caches the origin's favicon. Empty files record failed
// requests. The caller decodes the returned file in a supported image format.
func FetchFavicon(homePage, dir string) Hit {
	home := strings.TrimSpace(homePage)
	if home == "" || dir == "" {
		return Hit{}
	}
	if !strings.Contains(home, "://") {
		home = "https://" + home
	}
	u, err := url.Parse(home)
	if err != nil || u.Hostname() == "" || (u.Scheme != "https" && u.Scheme != "http") {
		return Hit{}
	}
	origin := (&url.URL{Scheme: u.Scheme, Host: u.Host}).String()
	endpoint := origin + "/favicon.ico"
	// Root homepages keep the existing disk key. Project paths now use the
	// origin key because older files at those keys came from a different URL.
	key := origin
	if strings.TrimSuffix(home, "/") == origin {
		key = homePage
	}
	sum := sha256.Sum256([]byte(key))
	target := filepath.Join(dir, "favicon-"+hex.EncodeToString(sum[:16])+".img")
	hit := Hit{Path: target, Origin: "网络图标 " + endpoint}
	if info, err := os.Stat(target); err == nil {
		if info.Mode().IsRegular() && info.Size() > 0 && info.Size() <= maxFaviconSize {
			return hit
		}
		return Hit{}
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return Hit{}
	}
	client := &http.Client{Timeout: 8 * time.Second}
	resp, err := client.Get(endpoint)
	if err != nil {
		_ = atomicfile.WriteFile(target, nil, 0o644)
		return Hit{}
	}
	defer resp.Body.Close()
	var data []byte
	if resp.StatusCode == http.StatusOK {
		data, err = io.ReadAll(io.LimitReader(resp.Body, maxFaviconSize+1))
	}
	if err != nil || len(data) > maxFaviconSize {
		data = nil
	}
	if err := atomicfile.WriteFile(target, data, 0o644); err != nil || len(data) == 0 {
		return Hit{}
	}
	return hit
}

const maxFaviconSize = 256 << 10
