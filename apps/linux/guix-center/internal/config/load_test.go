// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func TestOpenLayout(t *testing.T) {
	repo, err := Open("testdata/repo")
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		got  string
		want string
	}{
		{"entry", repo.Entry, "config.scm"},
		{"home", repo.HomeEntry, "home.scm"},
		{"channels", repo.Channels, "channels.scm"},
		{"lock", repo.Lock, ""},
		{"modules", repo.ModulesDir, "modules"},
		{"descriptors", repo.DescriptorDir, "guix-center/modules"},
	}
	for _, test := range tests {
		if test.got != test.want {
			t.Errorf("%s = %q, want %q", test.name, test.got, test.want)
		}
	}
	if !filepath.IsAbs(repo.Root) {
		t.Errorf("Root = %q, want absolute", repo.Root)
	}
	if got := repo.Abs("config.scm"); got != filepath.Join(repo.Root, "config.scm") {
		t.Errorf("Abs = %q", got)
	}
}

func TestOpenMissingEntry(t *testing.T) {
	dir := t.TempDir()
	if _, err := Open(dir); err == nil {
		t.Fatal("Open 应该返回错误")
	}
}

func TestOpenAlternativeChannelsAndLock(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n")
	writeTestFile(t, filepath.Join(dir, "channel.scm"), "(list)\n")
	writeTestFile(t, filepath.Join(dir, "channel.lock"), "(list)\n")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	if repo.Channels != "channel.scm" || repo.Lock != "channel.lock" {
		t.Errorf("Channels=%q Lock=%q", repo.Channels, repo.Lock)
	}
}

func TestLoadMinimalExample(t *testing.T) {
	m := mustLoad(t, "testdata/minimal-repo")
	wantOrder := []string{
		"config.scm",
		"modules/system/base.scm",
		"modules/packages/guix/desktop.scm",
		"modules/services/guix/ssh.scm",
	}
	if len(m.LoadOrder) != len(wantOrder) {
		t.Fatalf("LoadOrder = %v", m.LoadOrder)
	}
	for i := range wantOrder {
		if m.LoadOrder[i] != wantOrder[i] {
			t.Errorf("LoadOrder[%d] = %q, want %q", i, m.LoadOrder[i], wantOrder[i])
		}
	}
	tests := []struct {
		id    string
		kind  Kind
		title string
	}{
		{"modules/packages/guix/desktop.scm#%desktop-packages", Packages, "桌面应用"},
		{"modules/services/guix/ssh.scm#%ssh-services", Services, "SSH 服务（频道 guix，分类 ssh）。文件头部就是它需要的导入。"},
		{"channels.scm#channels", Channels, "频道"},
	}
	for _, test := range tests {
		c, err := m.Collection(test.id)
		if err != nil {
			t.Errorf("Collection(%q): %v", test.id, err)
			continue
		}
		if c.Kind != test.kind || c.Title != test.title {
			t.Errorf("Collection(%q) = kind=%s title=%q", test.id, c.Kind, c.Title)
		}
	}
	desktop, _ := m.Collection("modules/packages/guix/desktop.scm#%desktop-packages")
	if !desktop.Default || desktop.Descriptor != "software" || len(desktop.Items) != 3 {
		t.Errorf("desktop = %+v", desktop)
	}
	if len(desktop.Groups) != 2 || desktop.Groups[0].Label != "字体" || desktop.Groups[1].Label != "工具" {
		t.Errorf("desktop groups = %+v", desktop.Groups)
	}
	for id, wantType := range map[string]ValueType{
		"config.scm#define/%system/host-name": String,
		"config.scm#define/%system/timezone":  String,
		"config.scm#define/%system/locale":    String,
		"modules/services/guix/ssh.scm#service/openssh-service-type/openssh-configuration/password-authentication?": Bool,
	} {
		if i := m.fieldIndex(id); i < 0 {
			t.Errorf("缺少字段 %q", id)
		} else if m.Fields[i].Type != wantType {
			t.Errorf("字段 %q 类型 = %s, want %s", id, m.Fields[i].Type, wantType)
		}
	}
	for id, on := range map[string]bool{
		"config.scm#toggle/%desktop-packages":                       false,
		"config.scm#toggle/%ssh-services":                           false,
		"modules/services/guix/ssh.scm#toggle/openssh-service-type": true,
	} {
		i := m.toggleIndex(id)
		if i < 0 {
			t.Errorf("缺少开关 %q", id)
		} else if m.Toggles[i].On != on {
			t.Errorf("开关 %q On = %v, want %v", id, m.Toggles[i].On, on)
		}
	}
	if len(m.Imports) != 4 {
		t.Errorf("imports = %+v", m.Imports)
	}
	if len(m.Channels) != 1 || len(m.Modules) != 1 || len(m.Issues) != 0 {
		t.Errorf("channels=%+v modules=%+v issues=%+v", m.Channels, m.Modules, m.Issues)
	}
	for _, layer := range []Layer{System, Home} {
		for _, kind := range []Kind{Packages, Services} {
			if m.baseExists(layer, kind) {
				t.Errorf("%s/%s 不应存在基础集合", layer, kind)
			}
		}
	}
}

func TestLiteralPackagesField(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "literal")
   (packages (list "ripgrep"))
   (services (list (service syslog-service-type)))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	var packages, services *Collection
	for i := range m.Collections {
		switch m.Collections[i].Kind {
		case Packages:
			packages = &m.Collections[i]
		case Services:
			services = &m.Collections[i]
		}
	}
	if packages == nil || len(packages.Items) != 1 || packages.Items[0].Value != "ripgrep" {
		t.Errorf("packages = %+v", packages)
	}
	if services == nil || len(services.Services) != 1 {
		t.Errorf("services = %+v", services)
	}
	if packages != nil && packages.ID != "config.scm#%system/packages" {
		t.Errorf("packages ID = %q", packages.ID)
	}
	if services != nil && services.ID != "config.scm#%system/services" {
		t.Errorf("services ID = %q", services.ID)
	}
	if packages != nil && !packages.Base {
		t.Error("字面包集合应该是基础集合")
	}
	changes, err := m.AddPackage(packages.ID, "fd")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), `"fd"`) {
		t.Errorf("字面包集合应该加引号:\n%s", changes[0].New)
	}
}

func TestQuotedStringListField(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "quoted")
   (kernel-arguments '("quiet" "splash"))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	i := m.fieldIndex("config.scm#define/%system/kernel-arguments")
	if i < 0 {
		t.Fatalf("缺少 kernel-arguments: %+v", m.Fields)
	}
	if m.Fields[i].Type != StringList || m.Fields[i].Value != "quiet\nsplash" {
		t.Errorf("field = %+v", m.Fields[i])
	}
	changes, err := m.SetField(m.Fields[i].ID, "debug, verbose")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), `(list "debug" "verbose")`) {
		t.Errorf("设置后的值不对:\n%s", changes[0].New)
	}
}

func TestLoadRepo(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	wantOrder := []string{
		"config.scm",
		"modules/system/base.scm",
		"modules/system/kernel.scm",
		"modules/packages/guix/base.scm",
		"modules/packages/guix/desktop.scm",
		"modules/packages/guix/symbols.scm",
		"modules/services/guix/base.scm",
		"modules/services/guix/ssh.scm",
		"modules/services/guix/web.scm",
		"home.scm",
		"modules/packages/guix/home.scm",
		"modules/services/guix/home-base.scm",
		"modules/services/guix/home-ssh.scm",
	}
	if len(m.LoadOrder) != len(wantOrder) {
		t.Fatalf("LoadOrder = %v", m.LoadOrder)
	}
	for i := range wantOrder {
		if m.LoadOrder[i] != wantOrder[i] {
			t.Errorf("LoadOrder[%d] = %q, want %q", i, m.LoadOrder[i], wantOrder[i])
		}
	}
	tests := []struct {
		id       string
		kind     Kind
		layer    Layer
		base     bool
		category string
		title    string
		items    int
		services int
		pairs    int
	}{
		{"modules/system/kernel.scm#%sysctl", Alist, System, false, "", "内核参数", 0, 0, 2},
		{"modules/system/kernel.scm#%boot-arguments", Strings, System, false, "", "启动参数。", 2, 0, 0},
		{"modules/packages/guix/base.scm#%base-packages", Packages, System, true, "base", "基础软件包。", 2, 0, 0},
		{"modules/packages/guix/desktop.scm#%desktop-packages", Packages, System, false, "desktop", "桌面应用", 3, 0, 0},
		{"modules/packages/guix/symbols.scm#%symbol-packages", Packages, System, false, "symbols", "变量形式的包集合。", 1, 0, 0},
		{"modules/services/guix/base.scm#%base-services", Services, System, true, "base", "基础服务。", 0, 2, 0},
		{"modules/services/guix/ssh.scm#%ssh-services", Services, System, false, "ssh", "SSH 服务（频道 guix，分类 ssh）。文件头部就是它需要的导入。", 0, 1, 0},
		{"modules/services/guix/web.scm#%web-services", Services, System, false, "web", "Web 服务（没有 use-modules，用来测自动补齐）。", 0, 1, 0},
		{"modules/packages/guix/home.scm#%home-base-packages", Packages, Home, true, "home", "Home 基础软件包。", 1, 0, 0},
		{"modules/services/guix/home-base.scm#%home-base-services", Services, Home, true, "home-base", "Home 基础服务。", 0, 0, 0},
		{"modules/services/guix/home-ssh.scm#%home-ssh-services", Services, Home, false, "home-ssh", "Home SSH 服务。", 0, 1, 0},
		{"config.scm#%system/users", Users, System, false, "", "users", 1, 0, 0},
		{"channels.scm#channels", Channels, Shared, false, "", "频道", 1, 0, 0},
	}
	for _, test := range tests {
		c, err := m.Collection(test.id)
		if err != nil {
			t.Errorf("Collection(%q): %v", test.id, err)
			continue
		}
		if c.Kind != test.kind || c.Layer != test.layer || c.Base != test.base || c.Category != test.category ||
			c.Title != test.title || len(c.Items) != test.items || len(c.Services) != test.services || len(c.Pairs) != test.pairs {
			t.Errorf("Collection(%q) = kind=%s layer=%s base=%v cat=%q title=%q items=%d services=%d pairs=%d",
				test.id, c.Kind, c.Layer, c.Base, c.Category, c.Title, len(c.Items), len(c.Services), len(c.Pairs))
		}
	}
	desktop, _ := m.Collection("modules/packages/guix/desktop.scm#%desktop-packages")
	wantGroups := []Group{{Label: "字体", First: 0, Last: 1}, {Label: "工具", First: 1, Last: 3}}
	if len(desktop.Groups) != len(wantGroups) {
		t.Fatalf("desktop groups = %v", desktop.Groups)
	}
	for i := range wantGroups {
		if desktop.Groups[i] != wantGroups[i] {
			t.Errorf("group[%d] = %v, want %v", i, desktop.Groups[i], wantGroups[i])
		}
	}
	if !desktop.Default || desktop.Descriptor != "software" {
		t.Errorf("descriptor default = %v, descriptor = %q", desktop.Default, desktop.Descriptor)
	}
	sysctl, _ := m.Collection(sysctlID)
	if len(sysctl.Groups) != 2 || sysctl.Groups[0].Label != "网络" || sysctl.Groups[1].Label != "内存" {
		t.Errorf("sysctl groups = %+v", sysctl.Groups)
	}

	wantFields := map[string]ValueType{
		"config.scm#define/%system/host-name":        String,
		"config.scm#define/%system/timezone":         Enum,
		"config.scm#define/%system/locale":           String,
		"config.scm#define/%system/kernel":           Enum,
		"config.scm#define/%system/kernel-arguments": StringList,
		"config.scm#define/%system/firmware":         SymbolList,
		"modules/services/guix/base.scm#service/openssh-service-type/openssh-configuration/password-authentication?": Bool,
		"modules/services/guix/ssh.scm#service/openssh-service-type/openssh-configuration/permit-root-login":         String,
		"modules/services/guix/home-ssh.scm#service/home-openssh-service-type/home-openssh-configuration/host":       String,
	}
	for id, wantType := range wantFields {
		i := m.fieldIndex(id)
		if i < 0 {
			t.Errorf("缺少字段 %q", id)
			continue
		}
		if m.Fields[i].Type != wantType {
			t.Errorf("字段 %q 类型 = %s, want %s", id, m.Fields[i].Type, wantType)
		}
	}
	timezone := m.Fields[m.fieldIndex("config.scm#define/%system/timezone")]
	if len(timezone.Options) != 2 || timezone.Options[0] != "UTC" {
		t.Errorf("timezone options = %v", timezone.Options)
	}
	host := m.Fields[m.fieldIndex("config.scm#define/%system/host-name")]
	if host.Title != "主机名" || host.Descriptor != "software" {
		t.Errorf("host field = %+v", host)
	}

	toggles := map[string]bool{
		"config.scm#toggle/%desktop-packages":                                 false,
		"config.scm#toggle/%ssh-services":                                     true,
		"config.scm#toggle/%web-services":                                     true,
		"config.scm#toggle/%nss-services":                                     false,
		"config.scm#toggle/%extra-services":                                   false,
		"modules/services/guix/base.scm#toggle/syslog-service-type":           true,
		"modules/services/guix/base.scm#toggle/openssh-service-type":          true,
		"modules/services/guix/ssh.scm#toggle/openssh-service-type":           true,
		"modules/services/guix/web.scm#toggle/nginx-service-type":             false,
		"modules/services/guix/web.scm#toggle/fcgiwrap-service-type":          true,
		"modules/services/guix/home-ssh.scm#toggle/home-openssh-service-type": true,
	}
	if len(m.Toggles) != len(toggles) {
		t.Errorf("toggles = %d, want %d: %+v", len(m.Toggles), len(toggles), m.Toggles)
	}
	for id, on := range toggles {
		i := m.toggleIndex(id)
		if i < 0 {
			t.Errorf("缺少开关 %q", id)
			continue
		}
		if m.Toggles[i].On != on {
			t.Errorf("开关 %q On = %v, want %v", id, m.Toggles[i].On, on)
		}
		if id == "config.scm#toggle/%web-services" && (m.Toggles[i].Title != "Web 服务" || m.Toggles[i].Descriptor != "software") {
			t.Errorf("web toggle = %+v", m.Toggles[i])
		}
	}

	if len(m.Imports) == 0 {
		t.Error("没有识别到 use-modules")
	}
	foundSSH := false
	for _, imp := range m.Imports {
		if imp.File == "modules/services/guix/ssh.scm" && len(imp.Module) == 3 && imp.Module[2] == "ssh" {
			foundSSH = true
		}
	}
	if !foundSSH {
		t.Errorf("没有识别到 (gnu services ssh): %+v", m.Imports)
	}
	if len(m.Channels) != 1 || m.Channels[0].Name != "guix" || m.Channels[0].Branch != "master" {
		t.Errorf("channels = %+v", m.Channels)
	}
	if !m.HasChannel("guix") || m.HasChannel("nonguix") {
		t.Errorf("HasChannel guix=%v nonguix=%v", m.HasChannel("guix"), m.HasChannel("nonguix"))
	}
	if len(m.Modules) != 1 || m.Modules[0].ID != "software" || m.Modules[0].Order != 10 {
		t.Errorf("modules = %+v", m.Modules)
	}
	if m.Modules[0].Title["zh-CN"] != "软件" || m.Modules[0].Title["en"] != "Software" {
		t.Errorf("module title = %+v", m.Modules[0].Title)
	}
	if len(m.Issues) != 0 {
		t.Errorf("issues = %+v", m.Issues)
	}
}

func TestLoadMissingBase(t *testing.T) {
	m := mustLoad(t, "testdata/no-base")
	for _, c := range m.Collections {
		if c.Base {
			t.Errorf("no-base 里不应有基础集合: %s", c.ID)
		}
	}
	for _, layer := range []Layer{System, Home} {
		for _, kind := range []Kind{Packages, Services} {
			if m.baseExists(layer, kind) {
				t.Errorf("%s/%s 不应存在", layer, kind)
			}
		}
	}
}

func TestLoadParseIssueKeepsGoing(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(load \"bad.scm\")\n(define %system (operating-system (host-name \"x\")))\n")
	writeTestFile(t, filepath.Join(dir, "bad.scm"), "(define %bad (list \"a\")\n")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(m.Issues) == 0 {
		t.Fatal("应该记录解析失败")
	}
	if m.Issues[0].File != "bad.scm" {
		t.Errorf("Issue.File = %q, want bad.scm", m.Issues[0].File)
	}
	if len(m.Fields) == 0 {
		t.Error("入口仍然应该被解析")
	}
}

func TestLoadNestedRelativeLoad(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(load \"modules/a.scm\")\n")
	writeTestFile(t, filepath.Join(dir, "modules/a.scm"), "(load \"sub/b.scm\")\n")
	writeTestFile(t, filepath.Join(dir, "modules/sub/b.scm"), "(define %b (list \"x\"))\n")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"config.scm", "modules/a.scm", "modules/sub/b.scm"}
	if len(m.LoadOrder) != len(want) {
		t.Fatalf("LoadOrder = %v", m.LoadOrder)
	}
	for i := range want {
		if m.LoadOrder[i] != want[i] {
			t.Errorf("LoadOrder[%d] = %q, want %q", i, m.LoadOrder[i], want[i])
		}
	}
	if _, err := m.Collection("modules/sub/b.scm#%b"); err != nil {
		t.Errorf("嵌套加载的集合不存在: %v", err)
	}
}

func TestLoadChannelImports(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n")
	writeTestFile(t, filepath.Join(dir, "channels.scm"), `(use-modules (guix channels))
(append (list (channel (name "guix"))) %default-channels)
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	found := false
	for _, imp := range m.Imports {
		if imp.File == "channels.scm" && len(imp.Module) == 2 && imp.Module[0] == "guix" && imp.Module[1] == "channels" {
			found = true
		}
	}
	if !found {
		t.Errorf("频道文件的导入没有识别: %+v", m.Imports)
	}
}

func TestLoadImportWithSelect(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu services ssh #:select (openssh-service-type)))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(m.Imports) != 1 {
		t.Fatalf("imports = %+v", m.Imports)
	}
	want := []string{"gnu", "services", "ssh"}
	if len(m.Imports[0].Module) != len(want) {
		t.Fatalf("module = %v", m.Imports[0].Module)
	}
	for i := range want {
		if m.Imports[0].Module[i] != want[i] {
			t.Errorf("module[%d] = %q, want %q", i, m.Imports[0].Module[i], want[i])
		}
	}
}

func writeTestFile(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestRoundTripDocuments(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	for _, f := range m.Files {
		if f.Src == nil {
			continue
		}
		if imbalance := sexp.Balance(f.Data); len(imbalance) != 0 {
			t.Errorf("%s 不平衡: %+v", f.Path, imbalance)
		}
	}
}

// The machine selector loads its file through (string-append … %machine-id …),
// which the entry walk cannot resolve. A descriptor that points at that file
// must still see its key-value table, and must not produce an issue.
func TestLoadDescriptorReferencedFile(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(load "modules/machines.scm")
(define %system (operating-system (host-name "fixture")))
%system
`)
	writeTestFile(t, filepath.Join(dir, "modules/machines.scm"), `(define %machine-id "redmi")
(load (string-append (dirname (current-filename))
                     "/machines/" %machine-id ".scm"))
(define (machine-ref key) (cdr (assq key %machine)))
`)
	writeTestFile(t, filepath.Join(dir, "modules/machines/redmi.scm"), `(define %machine
  '(("host-name" . "redmi")
    ("microcode" . "intel")))
`)
	writeTestFile(t, filepath.Join(dir, "guix-center/modules/machines/module.scm"), `(guix-center-module
 (id 'machines)
 (attach-to 'section)
 (title (zh-CN "机器"))
 (collections
  (list (alist (file "modules/machines/redmi.scm") (define '%machine)
               (title (zh-CN "档案"))))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	for _, issue := range m.Issues {
		if issue.File == ".gitignore" {
			continue // 夹具没有 .gitignore 是正常的
		}
		t.Errorf("unexpected issue: %s: %s", issue.File, issue.Message)
	}
	for _, c := range m.Collections {
		if c.File == "modules/machines/redmi.scm" && c.Kind == Alist && c.Define == "%machine" {
			if len(c.Pairs) != 2 {
				t.Fatalf("pairs = %d, want 2", len(c.Pairs))
			}
			return
		}
	}
	t.Fatal("machine alist collection not loaded")
}

func TestLoadGraphReportsOriginsAndPreservesEntryErrors(t *testing.T) {
	root := t.TempDir()
	writeTestFile(t, filepath.Join(root, "config.scm"), "(load \"child.scm\")\n(load \"broken.scm\")\n(load \"link.scm\")\n")
	writeTestFile(t, filepath.Join(root, "child.scm"), "(load \"config.scm\")\n")
	writeTestFile(t, filepath.Join(root, "broken.scm"), ";; bad\n  (list\n")
	writeTestFile(t, filepath.Join(root, "home.scm"), "(load \"child.scm\")\n")
	external := filepath.Join(t.TempDir(), "file.scm")
	writeTestFile(t, external, "(define x #t)\n")
	if err := os.Symlink(external, filepath.Join(root, "link.scm")); err != nil {
		t.Fatal(err)
	}
	m := mustLoad(t, root)
	if strings.Join(m.LoadOrder, ",") != "config.scm,child.scm,home.scm" {
		t.Fatalf("load order %v", m.LoadOrder)
	}
	var syntax, outside bool
	for _, issue := range m.Issues {
		switch issue.File {
		case "broken.scm":
			syntax = issue.Line == 2 && issue.Col == 3
		case "link.scm":
			outside = true
		}
	}
	if !syntax || !outside || m.Files["link.scm"] != nil {
		t.Fatalf("issues %+v", m.Issues)
	}
	writeTestFile(t, filepath.Join(root, "config.scm"), "(")
	partial, err := Load(m.Repo)
	if err != nil || len(partial.Issues) == 0 || partial.Issues[0].Line != 1 {
		t.Fatalf("invalid entry: %v %v", partial, err)
	}
	if err := os.Remove(filepath.Join(root, "config.scm")); err != nil {
		t.Fatal(err)
	}
	if _, err := Load(m.Repo); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("missing entry: %v", err)
	}
}

func TestLoadIgnoresDataAndMalformedCalls(t *testing.T) {
	root := t.TempDir()
	data := `#(load "vector.scm")
(load #(string-append "a" "b"))
(load "extra.scm" #t)
(load "")`
	writeTestFile(t, filepath.Join(root, "config.scm"), data)
	m := mustLoad(t, root)
	if len(m.Issues) != 0 || len(m.LoadOrder) != 1 {
		t.Fatalf("load order %v, issues %+v", m.LoadOrder, m.Issues)
	}
	withLoad, err := ensureLoad([]byte(data), "vector.scm")
	if err != nil || !strings.Contains(string(withLoad), "\n(load \"vector.scm\")") {
		t.Fatalf("inserted load: %s (%v)", withLoad, err)
	}
}

// TestLoadChannelShapes 真实频道文件的两种惯用形状：
// (cons* (channel …) %default-channels) 与继承默认频道的 guix 声明。
func TestLoadChannelShapes(t *testing.T) {
	tests := []struct {
		name string
		file string
		want []string // 期望识别出的频道名
	}{
		{
			name: "cons* with default tail",
			file: `(cons* (channel (name 'nonguix) (url "https://gitlab.com/nonguix/nonguix")) %default-channels)
`,
			want: []string{"nonguix"},
		},
		{
			name: "inherited guix declaration",
			file: `(append (list (channel
                          (inherit (car %default-channels))
                          (branch "master"))
                        (channel
                          (name 'bluebox)
                          (url "https://codeberg.org/lapislazuli/bluebox")))
                  %default-channels)
`,
			want: []string{"guix", "bluebox"},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n")
			writeTestFile(t, filepath.Join(dir, "channels.scm"), test.file)
			repo, err := Open(dir)
			if err != nil {
				t.Fatal(err)
			}
			m, err := Load(repo)
			if err != nil {
				t.Fatal(err)
			}
			var got []string
			for _, ch := range m.Channels {
				got = append(got, ch.Name)
			}
			if len(got) != len(test.want) {
				t.Fatalf("channels = %v, want %v", got, test.want)
			}
			for i, name := range test.want {
				if got[i] != name {
					t.Errorf("channels[%d] = %q, want %q", i, got[i], name)
				}
			}
		})
	}
}
