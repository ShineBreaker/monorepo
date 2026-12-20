// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"strings"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// fakeSource feeds the pages with plausible data until the app adapter
// exists, so the layout can be judged with real shapes.
// NewBare returns the source of a first run: no repository open.
func NewBare() Source { return bareSource{} }

// NewFake returns the demo source the prototypes and offscreen shots use.
func NewFake() Source { return fakeSource{} }

type fakeSource struct {
	now time.Time
}

func (f fakeSource) Overview() Overview {
	now := f.now
	if now.IsZero() {
		now = time.Now()
	}
	return Overview{
		SystemNumber: 813, SystemTime: now.Add(-26 * time.Hour), SystemLabel: "GNU with Linux-Cachyos 7.3.5-2", Kernel: "linux-cachyos",
		HomeNumber: 41, HomeTime: now.Add(-26 * time.Hour),
		PendingCount: 2, Uncommitted: 1, FreeBytes: 204882345984,
		GuixRevisionDiffers: true, ChannelCurrent: "ee51a3f", ChannelLocked: "5cea8de",
		RepoPath: "~/Projects/dotfiles/guix/Guix-configs", RepoBranch: "main",
		Jobs: []RecentJob{
			{Title: "重建系统", State: "done", When: now.Add(-26 * time.Hour), Detail: "第 813 代，用时 6 分 12 秒"},
			{Title: "预演", State: "done", When: now.Add(-26*time.Hour - 7*time.Minute), Detail: "derivation 2 项待构建"},
			{Title: "应用 Home", State: "failed", When: now.Add(-30 * time.Hour), Detail: "font-maple-font-nf-cn: substitute 下载失败"},
		},
	}
}

func (f fakeSource) History(layer guixstate.Layer) []HistoryRow {
	now := time.Now()
	rows := make([]HistoryRow, 0, 12)
	for i := 0; i < 12; i++ {
		rows = append(rows, HistoryRow{
			Number: 813 - i, Time: now.Add(-time.Duration(26*i+1) * time.Hour),
			Label:    "GNU with Linux-Cachyos 7.3.5-2",
			Channels: fmt.Sprintf("guix %s · jeans 31625cb", []string{"5cea8de", "5cea8de", "4f1c9aa", "4f1c9aa", "3d0b771"}[i%5]),
			Config:   fmt.Sprintf("/gnu/store/%s-configuration.scm", strings.Repeat("0", 30)+fmt.Sprintf("%02x", i)),
			Current:  i == 0,
		})
	}
	return rows
}

func (f fakeSource) CompareGenerations(layer guixstate.Layer, from, to int) (deploy.Comparison, error) {
	pair := f.Pending().System
	old, next := pair.Old.Text, pair.New.Text
	return deploy.Comparison{Old: deploy.FileText{Path: fmt.Sprintf("%s #%d", layer, from), Text: old}, New: deploy.FileText{Path: fmt.Sprintf("%s #%d", layer, to), Text: next}}, nil
}

func (f fakeSource) Channels() []ChannelRow {
	return []ChannelRow{
		{"guix", "https://git.guix.gnu.org/guix.git", "master", "ee51a3f", "ee51a3f", -1, false, true},
		{"bluebox", "https://codeberg.org/lapislazuli/bluebox", "main", "db72ed9", "db72ed9", -1, false, true},
		{"jeans", "https://github.com/ShineBreaker/jeans.git", "main", "31625cb", "31625cb", -1, true, true},
		{"nonguix", "https://gitlab.com/nonguix/nonguix", "master", "897c1a4", "897c1a4", -1, false, true},
		{"rosenthal", "https://codeberg.org/hako/rosenthal.git", "trunk", "7677db7", "", -1, false, false},
	}
}

func (f fakeSource) IndexesBuilding() bool { return false }

func (f fakeSource) GitState() app.GitState {
	return app.GitState{Root: f.Overview().RepoPath, Entries: []deploy.GitStatusEntry{
		{Path: "modules/packages/guix/desktop.scm", Unstaged: true},
		{Path: "modules/services/guix/ssh.scm", Staged: true},
	}}
}

func (f fakeSource) Collections() []Collection {
	return []Collection{
		{ID: "desktop", Title: "桌面应用", Kind: "packages", Layer: "home", Channel: "guix", Category: "desktop", Doc: "图形界面配套组件：字体、输入法、剪切板、主题。", Count: 5,
			Groups: []ItemGroup{{Label: "字体", Items: []Item{{Index: 0, Text: "font-awesome", Note: "6.7.2 · 已安装"}, {Index: 1, Text: "font-google-noto-emoji", Note: "已安装"}, {Index: 2, Text: "font-lxgw-neozhisong"}}}, {Label: "输入法", Items: []Item{{Index: 3, Text: "fcitx5", Note: "已安装"}, {Index: 4, Text: "fcitx5-configtool", Note: "已安装"}}}}},
		{ID: "terminal", Title: "终端工具", Kind: "packages", Layer: "home", Channel: "guix", Category: "terminal", Count: 4,
			Groups: []ItemGroup{{Items: []Item{{Index: 0, Text: "kitty"}, {Index: 1, Text: "ripgrep", Note: "15.1.0 · 已安装"}, {Index: 2, Text: "fd"}, {Index: 3, Text: "btop"}}}}},
		{ID: "system", Title: "系统软件包", Kind: "packages", Layer: "system", Channel: "guix", Category: "system", Count: 0},
		{ID: "ssh", Title: "SSH 服务", Kind: "services", Layer: "system", Channel: "guix", Category: "ssh", Doc: "openssh 守护进程，密码登录关闭。",
			Groups: []ItemGroup{{Items: []Item{{Index: 0, Text: "openssh-service-type", Note: "guix · gnu services ssh", On: true, HasFields: true}}}}},
		{ID: "user-desktop", Title: "桌面常驻服务", Kind: "services", Layer: "home", Channel: "guix", Category: "desktop",
			Groups: []ItemGroup{{Items: []Item{{Index: 0, Text: "home-fcitx5-service-type", Note: "guix · gnu home services fcitx5", On: true}, {Index: 1, Text: "home-kdeconnect-service-type", Note: "guix · gnu home services kde", On: true}, {Index: 2, Text: "home-clipsync-service-type", Note: "jeans · jeans home services clipsync", On: true}}}}},
	}
}

func (f fakeSource) Fields(group string) []Field {
	switch group {
	case "system":
		return []Field{
			{ID: "host-name", Title: "主机名", Kind: "string", Value: "BrokenShine-Laptop", Doc: "来自机器档案 redmibook-laptop。"},
			{ID: "timezone", Title: "时区", Kind: "string", Value: "Asia/Shanghai"},
			{ID: "locale", Title: "语言", Kind: "string", Value: "zh_CN.utf8"},
			{ID: "kernel-arguments", Title: "内核参数", Kind: "string-list", Value: "kvm_intel.nested=1 module_blacklist=xe nowatchdog preempt=lazy quiet"},
			{ID: "kexec", Title: "重建后 kexec 加载新内核", Kind: "bool", Value: "#f", Doc: "本机 kexec 会与 elogind 冲突，关闭。"},
		}
	case "network":
		return []Field{
			{ID: "ssh-password", Title: "SSH 密码登录", Kind: "bool", Value: "#f"},
			{ID: "power-key", Title: "电源键动作", Kind: "enum", Value: "lock", Options: []string{"ignore", "poweroff", "reboot", "suspend", "hibernate", "lock"}},
		}
	case "desktop":
		return []Field{
			{ID: "lid-switch", Title: "合盖动作", Kind: "enum", Value: "suspend", Options: []string{"ignore", "suspend", "hibernate", "lock"}},
			{ID: "autologin", Title: "自动登录", Kind: "bool", Value: "#t"},
		}
	}
	return nil
}

func (f fakeSource) FindChannels(string) ([]catalog.Channel, error)       { return nil, nil }
func (f fakeSource) SearchOnline(string, string) ([]CatalogResult, error) { return nil, nil }
func (f fakeSource) ChannelSnippet(string) (string, error)                { return "", nil }
func (f fakeSource) InConfig(string) map[string]bool                      { return nil }
func (f fakeSource) HasChannel(string) bool                               { return false }

func (f fakeSource) Search(kind, query string) []CatalogResult {
	if query == "" {
		return nil
	}
	return []CatalogResult{
		{Name: "ripgrep", Version: "15.1.0", Synopsis: "Line-oriented search tool and Rust successor to grep", Channel: "guix", Category: "rust-apps", Added: true},
		{Name: "bat", Version: "0.24.0", Synopsis: "A cat(1) clone with syntax highlighting and Git integration", Channel: "guix", Category: "rust-apps"},
		{Name: "niri", Version: "0.1.10", Synopsis: "A scrollable-tiling Wayland compositor", Channel: "rosenthal", Category: "desktop", NeedsConfig: kind == "services"},
	}
}

func (f fakeSource) Snapshots() ([]deploy.Commit, error) {
	now := time.Now()
	return []deploy.Commit{
		{Hash: "aaaa1111bbbb2222", Subject: "添加 ripgrep 到 基础软件", When: now.Add(-10 * time.Minute)},
		{Hash: "cccc3333dddd4444", Subject: "设置 kernel-arguments", When: now.Add(-time.Hour)},
		{Hash: "eeee5555ffff6666", Subject: "初始状态", When: now.Add(-2 * time.Hour)},
	}, nil
}

func (f fakeSource) Jobs() []JobLine { return nil }
func (f fakeSource) PackageDetails(name string) *PackageInfo {
	return &PackageInfo{
		Name: name, Version: "15.2.0", Channel: "guix", Module: "gnu packages rust-apps",
		Location: "gnu/packages/rust-apps.scm", HomePage: "https://github.com/BurntSushi/ripgrep",
		License: "MIT", BuildSystem: "cargo", Synopsis: "快速递归搜索",
		Description: "ripgrep 是面向行的搜索工具，递归搜索当前目录。",
		Inputs:      []string{"pcre2", "rust-regex"},
	}
}

func (f fakeSource) ServiceFields(_ string, _ int) []Field {
	return []Field{
		{ID: "fake/port", Title: "port", Kind: "int", Value: "22"},
		{ID: "fake/password-authentication?", Title: "password-authentication?", Kind: "bool", Value: "#f"},
	}
}

func (f fakeSource) ModifyClauseFields(_ string, _ int) []Field { return nil }

func (f fakeSource) ServiceConfig(_ string, _ int) *ServiceConfig { return nil }

func (f fakeSource) ServiceConfigSource(_ string, _ int) string { return "" }

func (f fakeSource) Settings() app.Settings {
	return app.Settings{RepoPath: "~/Projects/dotfiles/guix/Guix-configs", Elevation: "auto", KeepGenerations: 20,
		SystemFlags: app.DefaultSystemFlags, BuildFlags: app.DefaultBuildFlags, HomeFlags: app.DefaultHomeFlags, Language: "简体中文"}
}

func (f fakeSource) Pending() deploy.Pending {
	oldText := `(define %ssh-services
  (list (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #f)
                  (port-number 22)))))`
	newText := `(define %ssh-services
  (list (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #f)
                  (permit-root-login 'prohibit-password)
                  (port-number 22)))
        ;; (service tailscale-service-type)
        ))`
	return deploy.Pending{System: deploy.Comparison{Old: deploy.FileText{Path: "第 813 代 configuration.scm", Text: oldText}, New: deploy.FileText{Path: "tmp/config.scm", Text: newText}}}
}

func (f fakeSource) Files() []string {
	return []string{"config.scm", "channels.scm", "modules/packages/guix/desktop.scm", "modules/packages/guix/terminal.scm", "modules/packages/guix/system.scm", "modules/services/guix/ssh.scm", "modules/home/user-desktop.scm", "modules/system/kernel.scm", "guix-center/modules/software/module.scm"}
}
func (f fakeSource) File(path string) (string, []string, error) {
	return ";;; " + path + "\n" + f.Pending().System.New.Text, nil, nil
}
func (f fakeSource) RefreshFiles() {}

// GitChangeTexts 喂给变更清单两个文件的两侧文本：ssh 服务追加了一个配置项，
// desktop 集合新增 font-lxgw-neozhisong。截图与冒烟测试的语义摘要从这里来。
func (f fakeSource) GitChangeTexts(root string, entry deploy.GitStatusEntry, staged bool) (deploy.Comparison, error) {
	oldSSH := `(define %ssh-services
  (list (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #f)
                  (port-number 22)))))`
	newSSH := `(define %ssh-services
  (list (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #f)
                  (permit-root-login 'prohibit-password)
                  (port-number 22)))))`
	oldDesktop := `(define %home-desktop-packages
  (specifications->packages
   '("font-awesome"
     "font-google-noto-emoji"
     "fcitx5")))`
	newDesktop := `(define %home-desktop-packages
  (specifications->packages
   '("font-awesome"
     "font-google-noto-emoji"
     "font-lxgw-neozhisong"
     "fcitx5")))`
	old, next := oldSSH, newSSH
	if entry.Path == "modules/packages/guix/desktop.scm" {
		old, next = oldDesktop, newDesktop
	}
	return deploy.Comparison{
		Old: deploy.FileText{Path: entry.Path + "（旧）", Text: old},
		New: deploy.FileText{Path: entry.Path + "（新）", Text: next},
	}, nil
}

// Issues feeds nothing in the fake.
func (f fakeSource) Issues() []Issue { return nil }

func (f fakeSource) PackageIcon(name string) ui.ImageSource                    { return nil }
func (f fakeSource) ItemDoc(collID string, index int) string                   { return "" }
func (f fakeSource) SortCollection(collID, kind string, descending bool) error { return nil }
func (f fakeSource) ReplaceSnippetRenaming(collID, text string) error          { return nil }
func (f fakeSource) FormatDefine(collID string) error                          { return nil }
func (f fakeSource) FormatFiles() ([]string, error)                            { return nil, nil }
func (f fakeSource) PackageIconOrigin(name string) string                      { return "" }
func (f fakeSource) PackageSynopsis(name string) string                        { return "" }

func (f fakeSource) ReplicaFields(collID string) []Field { return nil }

func (f fakeSource) SourceSnippet(collID string) string {
	switch collID {
	case "desktop":
		return `(define %home-desktop-packages
  (specifications->packages
   '("font-awesome"
     "font-google-noto-emoji"
     "font-lxgw-neozhisong"
     "fcitx5"
     "fcitx5-configtool")))`
	case "terminal":
		return `(define %home-terminal-packages
  (specifications->packages
   '("kitty"
     "ripgrep"
     "fd"
     "btop")))`
	case "ssh":
		return `(define %ssh-services
  (list (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #f)
                  (permit-root-login 'prohibit-password)
                  (port-number 22)))))`
	case "home-desktop":
		return `(define %home-desktop-services
  (list (service home-fcitx5-service-type)
        (service home-kdeconnect-service-type)
        (service home-clipsync-service-type)))`
	default:
		return ""
	}
}

type bareSource struct{ fakeSource }

func (bareSource) Settings() app.Settings { return app.Settings{} }
