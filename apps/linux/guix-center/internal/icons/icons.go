// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package icons 按 freedesktop 图标主题规范解析应用图标：从 desktop
// 文件找 Icon 名，再在图标主题里找最接近 48px 的 PNG 或 SVG。找不到
// 的返回 ""，界面落回通用图标。
package icons

import (
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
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
	scanned  bool
	cache    map[string]string // Icon 值 → 文件路径（"" 表示没有）
	origins  map[string]string // 缓存键 → 来源说明（调试模式的 tooltip）
}

// Hit 是一次图标解析的结果：Path 是文件路径（"" 表示没找到），
// Origin 说明它怎么来的，调试模式的 tooltip 显示它。
type Hit struct {
	Path   string
	Origin string
}

func New() *Lookup {
	return &Lookup{desktops: map[string]string{}, cache: map[string]string{}, origins: map[string]string{}}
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
		l.scanned = true
	}
	key := strings.ToLower(pkg)
	if hit, ok := l.origins[key]; ok {
		return Hit{Path: l.cache[key], Origin: hit}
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
	l.cache[key] = hit.Path
	l.origins[key] = hit.Origin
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

// FetchFavicon 从 homePage 所属的源站取站点图标，缓存到 dir（按 URL
// 哈希命名）。这是本地解析全部落空后的兜底：主页 favicon 与应用图标
// 常常同一个东西（rayburst、foo 这类单页项目），不是的时候也好过
// 通用立方体。拿不到或不是有效图片时返回 ""。
func FetchFavicon(homePage, dir string) string {
	if homePage == "" || dir == "" {
		return ""
	}
	sum := sha256.Sum256([]byte(homePage))
	target := filepath.Join(dir, "favicon-"+hex.EncodeToString(sum[:16])+".img")
	if data, err := os.ReadFile(target); err == nil {
		if len(data) > 0 {
			return target
		}
		// 空文件是负缓存：这个站点没有可用图标。
		return ""
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return ""
	}
	url := faviconURL(homePage)
	client := &http.Client{Timeout: 8 * time.Second}
	resp, err := client.Get(url)
	if err != nil {
		// 负缓存也落盘，免得每帧重试一个挂掉的站点。
		_ = atomicfile.WriteFile(target, nil, 0o644)
		return ""
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		_ = atomicfile.WriteFile(target, nil, 0o644)
		return ""
	}
	data := make([]byte, 0, 64*1024)
	buf := make([]byte, 8192)
	for {
		n, err := resp.Body.Read(buf)
		data = append(data, buf[:n]...)
		if err != nil || len(data) > 256*1024 {
			break
		}
	}
	if len(data) < 64 {
		_ = atomicfile.WriteFile(target, nil, 0o644)
		return ""
	}
	if err := atomicfile.WriteFile(target, data, 0o644); err != nil {
		return ""
	}
	return target
}

// faviconURL 拼源站的 favicon 地址。
func faviconURL(homePage string) string {
	base := strings.TrimSuffix(homePage, "/")
	// 已是完整 URL 直接拼 /favicon.ico；没有协议头的补 https。
	if !strings.HasPrefix(base, "http") {
		base = "https://" + base
	}
	return base + "/favicon.ico"
}
