// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// simpleTemplateRepo 是一个两层仓库：系统层的服务集合在
// lib/system/services.scm，Home 层在 lib/home/services.scm，两者从空列表
// 开始，模板测试往里面加条目。系统层文件里还有一个包集合，用来覆盖「目标
// 不是服务集合」的拒绝路径。
const (
	simpleSystemColl  = "lib/system/services.scm#%system-services"
	simpleHomeColl    = "lib/home/services.scm#%home-services"
	simplePackageColl = "lib/system/services.scm#%system-packages"
)

func simpleTemplateRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu)
             (gnu services))

(load "lib/system/services.scm")

(define %system
  (operating-system
   (host-name "example")
   (services (append %system-services))))

%system
`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), `(use-modules (gnu home)
             (gnu home services))

(load "lib/home/services.scm")

(define %home
  (home-environment
   (services (append %home-services))))

%home
`)
	writeTestFile(t, filepath.Join(dir, "lib/system/services.scm"), `(use-modules (gnu services))

(define %system-services
  (list))

(define %system-packages
  (specifications->packages (list "emacs")))
`)
	writeTestFile(t, filepath.Join(dir, "lib/home/services.scm"), `(use-modules (gnu home services))

(define %home-services
  (list))
`)
	return dir
}

// applySimplePlan 把变更与配套文件落到仓库树，脚本带执行位。
func applySimplePlan(t *testing.T, dir string, plan SimpleServicePlan) {
	t.Helper()
	for _, change := range plan.Changes {
		writeTestFile(t, filepath.Join(dir, filepath.FromSlash(change.File)), string(change.New))
	}
	for _, file := range plan.Files {
		path := filepath.Join(dir, filepath.FromSlash(file.Path))
		perm := os.FileMode(0o644)
		if file.Executable {
			perm = 0o755
		}
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, file.Data, perm); err != nil {
			t.Fatal(err)
		}
	}
}

// simpleEntryIndex 是集合里实例名为 name 的条目下标。
func simpleEntryIndex(t *testing.T, c *Collection, name string) int {
	t.Helper()
	for i, entry := range c.Services {
		if ServiceInstanceName(entry) == name {
			return i
		}
	}
	t.Fatalf("%s 里没有条目 %q", c.ID, name)
	return -1
}

// simpleField 按 field id 取字段：<file>#<path>。
func simpleField(t *testing.T, m *Model, file string, path ...string) *Field {
	t.Helper()
	id := file + "#" + strings.Join(path, "/")
	i := m.fieldIndex(id)
	if i < 0 {
		ids := make([]string, 0, len(m.Fields))
		for _, field := range m.Fields {
			ids = append(ids, field.ID)
		}
		t.Fatalf("缺少字段 %s，现有 %v", id, ids)
	}
	return &m.Fields[i]
}

// simpleImportCount 数一个模块在文件里的导入次数。
func simpleImportCount(m *Model, file, module string) int {
	count := 0
	for _, imp := range m.Imports {
		if imp.File != file || strings.Join(imp.Module, " ") != module {
			continue
		}
		count++
	}
	return count
}

// simpleReloadPlan 检查变更的基本约定，写回仓库并重载。
func simpleReloadPlan(t *testing.T, dir string, plan SimpleServicePlan, collID, name, description string) (*Model, *Collection, int) {
	t.Helper()
	if len(plan.Changes) != 1 {
		t.Fatalf("变更 = %d 个, want 1", len(plan.Changes))
	}
	change := plan.Changes[0]
	if change.Summary == "" || change.Source == "" {
		t.Fatalf("变更缺少说明或来源: %+v", change)
	}
	if !strings.Contains(plan.Entry, name) {
		t.Errorf("预览条目 %q 不含实例名 %q", plan.Entry, name)
	}
	if !strings.Contains(plan.Entry, "\n") && !bytes.Contains(change.New, []byte(plan.Entry)) {
		t.Errorf("变更内容里没有条目原文 %q", plan.Entry)
	}
	applySimplePlan(t, dir, plan)
	m := mustLoad(t, dir)
	c, err := m.Collection(collID)
	if err != nil {
		t.Fatalf("重载后没有集合 %s: %v", collID, err)
	}
	index := simpleEntryIndex(t, c, name)
	if got := m.ItemDoc(collID, index); got != description {
		t.Errorf("条目说明 = %q, want %q", got, description)
	}
	for _, module := range plan.Modules {
		if got := simpleImportCount(m, c.File, module); got != 1 {
			t.Errorf("%s 里 %s 导入 %d 次, want 1", c.File, module, got)
		}
	}
	return m, c, index
}

// simpleFileMapConfig 返回条目的文件映射配置，形状不对就失败。
func simpleFileMapConfig(t *testing.T, c *Collection, index int) *ServiceConfig {
	t.Helper()
	cfg := c.ServiceConfig(index)
	if cfg == nil || cfg.Kind != ServiceFileMap {
		t.Fatalf("条目 %d 的配置 = %+v, want 文件映射", index, cfg)
	}
	if len(cfg.Pairs) != 1 {
		t.Fatalf("映射对 = %d, want 1", len(cfg.Pairs))
	}
	return cfg
}

func TestPlanSimpleServiceTemplates(t *testing.T) {
	tests := []struct {
		name        string
		coll        string
		spec        SimpleServiceSpec
		entryName   string // 重载后找条目用的实例名，"" 时取 spec.Name
		wantModules []string
		wantFiles   []ScaffoldFile
		check       func(t *testing.T, m *Model, c *Collection, index int)
	}{
		{
			name: "file-map-etc-inline",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleFileMap, Layer: System, Name: "demo-etc",
				FileTarget: "etc/demo.conf", FileInline: true, FileContent: "a=1\nb=2\n",
				Description: "etc 映射",
			},
			wantModules: []string{"gnu services", "guix gexp"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := simpleFileMapConfig(t, c, index)
				if got := cfg.Pairs[0].Key.Value; got != "etc/demo.conf" {
					t.Errorf("目标 = %q", got)
				}
				if head := cfg.Pairs[0].Value.Node.Head(); head != "plain-file" {
					t.Errorf("目标表达式 = %q, want plain-file", head)
				}
				assets := m.ServiceAssets(c.ID, index)
				if len(assets) != 1 {
					t.Fatalf("资产 = %+v, want 1 个", assets)
				}
				if assets[0].Kind != AssetPlainFile || !assets[0].Resolved || assets[0].InlineText != "a=1\nb=2\n" {
					t.Errorf("资产 = %+v", assets[0])
				}
				// 写后立即能结构化编辑：改映射的目标键。
				changes, err := m.SetServiceConfigPair(c.ID, index, 0, "etc/other.conf", cfg.Pairs[0].Value.Value)
				if err != nil {
					t.Fatalf("改写映射目标: %v", err)
				}
				if len(changes) != 1 || !bytes.Contains(changes[0].New, []byte("etc/other.conf")) {
					t.Errorf("改写结果 = %+v", changes)
				}
			},
		},
		{
			name: "file-map-home-xdg-local-file",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{
				Kind: SimpleFileMap, Layer: Home, Name: "mpv-config",
				FileTarget: "mpv/mpv.conf", CreateAsset: true, FileContent: "vo=gpu\n",
				Description: "mpv 配置",
			},
			wantModules: []string{"gnu services", "gnu home services", "guix gexp"},
			wantFiles:   []ScaffoldFile{{Path: "files/rules/mpv.conf", Data: []byte("vo=gpu\n")}},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := simpleFileMapConfig(t, c, index)
				if got := cfg.Pairs[0].Key.Value; got != "mpv/mpv.conf" {
					t.Errorf("目标 = %q", got)
				}
				if got := ServiceTypeName(c.Services[index]); got != "home-xdg-configuration-files-service-type" {
					t.Errorf("服务类型 = %q", got)
				}
				// 集合在 lib/home/services.scm，仓库根的文件要退两级。
				if text := rawValueText(cfg.Pairs[0].Value.Node, m.Files[c.File].Data); text != `(local-file "../../files/rules/mpv.conf")` {
					t.Errorf("目标表达式 = %q", text)
				}
				assets := m.ServiceAssets(c.ID, index)
				if len(assets) != 1 {
					t.Fatalf("资产 = %+v, want 1 个", assets)
				}
				if assets[0].TargetPath != "files/rules/mpv.conf" || !assets[0].Exists || !assets[0].Resolved {
					t.Errorf("资产 = %+v", assets[0])
				}
			},
		},
		{
			name: "file-map-home-files",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{
				Kind: SimpleFileMap, Layer: Home, Name: "motd", FileScope: "home-files",
				FileTarget: "motd", CreateAsset: true, FileContent: "hello\n",
				Description: "登录问候",
			},
			wantModules: []string{"gnu services", "gnu home services", "guix gexp"},
			wantFiles:   []ScaffoldFile{{Path: "files/rules/motd", Data: []byte("hello\n")}},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				simpleFileMapConfig(t, c, index)
				if got := ServiceTypeName(c.Services[index]); got != "home-files-service-type" {
					t.Errorf("服务类型 = %q", got)
				}
			},
		},
		{
			name: "env-vars-new-entry",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{
				Kind: SimpleEnvVars, Layer: Home, Name: "editor-env",
				EnvKey: "EDITOR", EnvValue: "vi", Description: "默认编辑器",
			},
			wantModules: []string{"gnu services", "gnu home services"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServicePairs {
					t.Fatalf("配置 = %+v, want 键值表", cfg)
				}
				if len(cfg.Pairs) != 1 || cfg.Pairs[0].Key.Value != "EDITOR" || cfg.Pairs[0].Value.Value != "vi" {
					t.Errorf("键值对 = %+v", cfg.Pairs)
				}
				if got := ServiceTypeName(c.Services[index]); got != simpleServiceEnvVarsType {
					t.Errorf("服务类型 = %q", got)
				}
				// 写后立即能结构化编辑：改环境变量的值。
				changes, err := m.SetServiceConfigPair(c.ID, index, 0, "", "emacs")
				if err != nil {
					t.Fatalf("改写环境变量: %v", err)
				}
				if len(changes) != 1 || !bytes.Contains(changes[0].New, []byte(`("EDITOR" . "emacs")`)) {
					t.Errorf("改写结果 = %+v", changes)
				}
			},
		},
		{
			name:      "env-vars-new-entry-default-name",
			coll:      simpleHomeColl,
			entryName: "environment-variables",
			spec: SimpleServiceSpec{
				Kind: SimpleEnvVars, Layer: Home,
				EnvKey: "BROWSER", EnvValue: "zen", Description: "默认浏览器",
			},
			wantModules: []string{"gnu services", "gnu home services"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				if got := ServiceInstanceName(c.Services[index]); got != "environment-variables" {
					t.Errorf("实例名 = %q", got)
				}
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServicePairs || len(cfg.Pairs) != 1 || cfg.Pairs[0].Key.Value != "BROWSER" {
					t.Fatalf("配置 = %+v", cfg)
				}
			},
		},
		{
			name: "shepherd-system-daemon",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleShepherd, Layer: System, Name: "backupd",
				Requirement: []string{"networking"}, Command: "backupd --foreground",
				Description: "备份守护",
			},
			wantModules: []string{"gnu services", "gnu services shepherd", "guix gexp"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				if got := ServiceTypeName(c.Services[index]); got != "shepherd-root-service-type" {
					t.Errorf("服务类型 = %q", got)
				}
				provision := simpleField(t, m, c.File, "service", "backupd", "shepherd-service", "provision")
				if provision.Type != SymbolList || provision.Value != "backupd" {
					t.Errorf("provision = %s %q", provision.Type, provision.Value)
				}
				requirement := simpleField(t, m, c.File, "service", "backupd", "shepherd-service", "requirement")
				if requirement.Value != "networking" {
					t.Errorf("requirement = %q", requirement.Value)
				}
				documentation := simpleField(t, m, c.File, "service", "backupd", "shepherd-service", "documentation")
				if documentation.Value != "备份守护" {
					t.Errorf("documentation = %q", documentation.Value)
				}
				start := simpleField(t, m, c.File, "service", "backupd", "shepherd-service", "start")
				if start.Argv == nil {
					t.Fatalf("start 不是 forkexec 构造函数: %+v", start)
				}
				if start.Argv.Program.Text != "backupd" {
					t.Errorf("程序 = %q", start.Argv.Program.Text)
				}
				if len(start.Argv.Args) != 1 || start.Argv.Args[0].Text != "--foreground" {
					t.Errorf("参数 = %+v", start.Argv.Args)
				}
			},
		},
		{
			name: "shepherd-home-timer-script",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{
				Kind: SimpleShepherd, Layer: Home, Name: "syncd", ShepherdTimer: true,
				Schedule: "(next-second (now))", CreateScript: true,
				Description: "同步任务",
			},
			wantModules: []string{"gnu services", "gnu home services shepherd", "guix gexp", "gnu services shepherd"},
			wantFiles: []ScaffoldFile{{
				Path:       "files/scripts/syncd",
				Data:       []byte("#!/bin/sh\nset -eu\n# 同步任务\n"),
				Executable: true,
			}},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				if got := ServiceTypeName(c.Services[index]); got != "home-shepherd-service-type" {
					t.Errorf("服务类型 = %q", got)
				}
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceShepherdTimer || len(cfg.Timers) != 1 {
					t.Fatalf("配置 = %+v, want 一个 shepherd-timer", cfg)
				}
				timer := cfg.Timers[0]
				if timer.Name != "syncd" || timer.Schedule != "(next-second (now))" || timer.Doc != "同步任务" {
					t.Errorf("定时条目 = %+v", timer)
				}
				assets := m.ServiceAssets(c.ID, index)
				if len(assets) != 1 {
					t.Fatalf("资产 = %+v, want 1 个", assets)
				}
				if assets[0].Kind != AssetLocalFile || assets[0].TargetPath != "files/scripts/syncd" {
					t.Errorf("资产 = %+v", assets[0])
				}
				if !assets[0].Exists || !assets[0].Executable {
					t.Errorf("脚本不存在或没有执行位: %+v", assets[0])
				}
			},
		},
		{
			name: "udev-package",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleUdev, Layer: System, Name: "android",
				UdevUsePackage: true, UdevRuleExpr: "android-udev-rules",
				Description: "安卓设备",
			},
			wantModules: []string{"gnu services", "gnu services base"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceProfilePkgs || len(cfg.Items) != 1 {
					t.Fatalf("配置 = %+v, want 包列表", cfg)
				}
				if cfg.Items[0].Value != "android-udev-rules" {
					t.Errorf("包 = %q", cfg.Items[0].Value)
				}
			},
		},
		{
			name: "udev-rule-file",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleUdev, Layer: System, Name: "usb",
				UdevRuleFile: "99-usb.rules", UdevRuleExpr: `SUBSYSTEM=="usb"`,
				UdevGroups:  []string{"plugdev", "video"},
				Description: "usb 权限",
			},
			wantModules: []string{"gnu services base"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceUdevRules || cfg.UdevRule == nil {
					t.Fatalf("配置 = %+v, want udev 规则", cfg)
				}
				if cfg.UdevRule.Name != "usb" {
					t.Errorf("规则名 = %q", cfg.UdevRule.Name)
				}
				if cfg.UdevRule.RuleExpr != `(udev-rule "99-usb.rules" "SUBSYSTEM==\"usb\"")` {
					t.Errorf("规则表达式 = %q", cfg.UdevRule.RuleExpr)
				}
				if strings.Join(cfg.UdevRule.Groups, ",") != "plugdev,video" {
					t.Errorf("组 = %v", cfg.UdevRule.Groups)
				}
				if got := ServiceInstanceName(c.Services[index]); got != "usb" {
					t.Errorf("实例名 = %q", got)
				}
			},
		},
		{
			name: "activation-system",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleActivation, Layer: System, Name: "hover",
				ActivationBody: "(mkdir-p \"/run/x\")\n(chmod 755 \"/run/x\")",
				Description:    "运行目录",
			},
			wantModules: []string{"gnu services", "guix gexp"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				if got := ServiceTypeName(c.Services[index]); got != "activation-service-type" {
					t.Errorf("服务类型 = %q", got)
				}
				data := string(m.Files[c.File].Data)
				for _, want := range []string{
					"(with-imported-modules '((guix build utils)) #~(begin (mkdir-p \"/run/x\")",
					// 正文的续行对齐到条目所在行。
					"\n  (chmod 755 \"/run/x\")))",
				} {
					if !strings.Contains(data, want) {
						t.Errorf("文件里没有 %q:\n%s", want, data)
					}
				}
			},
		},
		{
			name: "activation-home-default-body",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{
				Kind: SimpleActivation, Layer: Home, Name: "home-hover",
				Description: "home 运行目录",
			},
			wantModules: []string{"gnu services", "gnu home services", "guix gexp"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				if got := ServiceTypeName(c.Services[index]); got != "home-activation-service-type" {
					t.Errorf("服务类型 = %q", got)
				}
				if !strings.Contains(string(m.Files[c.File].Data), "#~(begin #t)") {
					t.Errorf("默认正文不是 #t:\n%s", m.Files[c.File].Data)
				}
			},
		},
		{
			name: "guix-mirror-with-key",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleGuixMirror, Layer: System, Name: "mirror",
				MirrorURLs:  []string{"https://ci.guix.gnu.org", "https://bordeaux.guix.gnu.org"},
				PublicKey:   "-----BEGIN PUBLIC KEY-----\nMCow\n-----END PUBLIC KEY-----\n",
				Description: "镜像源",
			},
			wantModules: []string{"gnu services", "gnu services base", "guix gexp"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceGuixExt || cfg.GuixExt == nil {
					t.Fatalf("配置 = %+v, want guix-extension", cfg)
				}
				ext := cfg.GuixExt
				if len(ext.SubstituteURLs) != 2 || ext.SubstituteURLs[1].Value != "https://bordeaux.guix.gnu.org" {
					t.Errorf("镜像地址 = %+v", ext.SubstituteURLs)
				}
				if ext.URLList == nil || ext.KeyList == nil {
					t.Errorf("地址或公钥列表不可编辑: %+v", ext)
				}
				if len(ext.AuthorizedKeys) != 1 || !strings.Contains(ext.AuthorizedKeys[0].Value, "BEGIN PUBLIC KEY") {
					t.Errorf("公钥 = %+v", ext.AuthorizedKeys)
				}
			},
		},
		{
			name: "guix-mirror-without-key",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleGuixMirror, Layer: System, Name: "mirror-no-key",
				MirrorURLs:  []string{"https://ci.guix.gnu.org"},
				Description: "无公钥镜像",
			},
			wantModules: []string{"gnu services", "gnu services base"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceGuixExt || cfg.GuixExt == nil {
					t.Fatalf("配置 = %+v, want guix-extension", cfg)
				}
				if len(cfg.GuixExt.AuthorizedKeys) != 0 {
					t.Errorf("公钥 = %+v, want 空", cfg.GuixExt.AuthorizedKeys)
				}
			},
		},
		{
			name: "hosts-entry",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleHostsSpecial, Layer: System, Name: "printer",
				HostIP: "192.168.1.9", HostCanonical: "printer.lan",
				HostAliases: []string{"printer", "lp"},
				Description: "打印机",
			},
			wantModules: []string{"gnu services", "gnu services base"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceHosts || len(cfg.Hosts) != 1 {
					t.Fatalf("配置 = %+v, want hosts 表", cfg)
				}
				host := cfg.Hosts[0]
				if host.IP != "192.168.1.9" || host.Canonical != "printer.lan" {
					t.Errorf("主机 = %+v", host)
				}
				if strings.Join(host.Aliases, ",") != "printer,lp" {
					t.Errorf("别名 = %v", host.Aliases)
				}
			},
		},
		{
			name: "special-file-asset",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleHostsSpecial, Layer: System, SpecialFile: true,
				SpecialPath: "/etc/demo.conf", SpecialTarget: "files/etc/demo.conf",
				CreateAsset: true, Description: "特殊文件",
			},
			wantModules: []string{"gnu services base", "guix gexp"},
			wantFiles:   []ScaffoldFile{{Path: "files/etc/demo.conf"}},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceSpecialFile || cfg.SpecialFile == nil {
					t.Fatalf("配置 = %+v, want extra-special-file", cfg)
				}
				if cfg.SpecialFile.Path != "/etc/demo.conf" {
					t.Errorf("目标路径 = %q", cfg.SpecialFile.Path)
				}
				assets := m.ServiceAssets(c.ID, index)
				if len(assets) != 1 || assets[0].TargetPath != "files/etc/demo.conf" || !assets[0].Exists {
					t.Errorf("资产 = %+v", assets)
				}
			},
		},
		{
			name: "special-file-expression",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{
				Kind: SimpleHostsSpecial, Layer: System, SpecialFile: true,
				SpecialPath: "/usr/bin/demo", SpecialTarget: `(plain-file "demo" "body")`,
				Description: "内嵌脚本",
			},
			wantModules: []string{"gnu services base", "guix gexp"},
			check: func(t *testing.T, m *Model, c *Collection, index int) {
				cfg := c.ServiceConfig(index)
				if cfg == nil || cfg.Kind != ServiceSpecialFile || cfg.SpecialFile == nil {
					t.Fatalf("配置 = %+v, want extra-special-file", cfg)
				}
				if cfg.SpecialFile.Target != `(plain-file "demo" "body")` {
					t.Errorf("目标 = %q", cfg.SpecialFile.Target)
				}
				assets := m.ServiceAssets(c.ID, index)
				if len(assets) != 1 || assets[0].Kind != AssetPlainFile || assets[0].InlineText != "body" {
					t.Errorf("资产 = %+v", assets)
				}
			},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := simpleTemplateRepo(t)
			m := mustLoad(t, dir)
			plan, err := m.PlanSimpleService(test.coll, test.spec)
			if err != nil {
				t.Fatalf("PlanSimpleService: %v", err)
			}
			if strings.Join(plan.Modules, "|") != strings.Join(test.wantModules, "|") {
				t.Errorf("模块 = %v, want %v", plan.Modules, test.wantModules)
			}
			if len(plan.Files) != len(test.wantFiles) {
				t.Fatalf("配套文件 = %+v, want %+v", plan.Files, test.wantFiles)
			}
			for i, want := range test.wantFiles {
				got := plan.Files[i]
				if got.Path != want.Path || got.Executable != want.Executable {
					t.Errorf("配套文件 %d = %+v, want %+v", i, got, want)
				}
				if want.Data != nil && !bytes.Equal(got.Data, want.Data) {
					t.Errorf("配套文件 %d 内容 = %q, want %q", i, got.Data, want.Data)
				}
			}
			name := test.entryName
			if name == "" {
				name = test.spec.Name
			}
			if test.spec.SpecialFile {
				name = test.spec.SpecialPath
			}
			m2, c, index := simpleReloadPlan(t, dir, plan, test.coll, name, test.spec.Description)
			if test.check != nil {
				test.check(t, m2, c, index)
			}
		})
	}
}

// TestPlanSimpleEnvVarsAppend 覆盖环境变量追加：给了集合就追加到它的已有
// 条目，不给集合就按层探测整个仓库，重键被拒绝。
func TestPlanSimpleEnvVarsAppend(t *testing.T) {
	dir := simpleTemplateRepo(t)
	m := mustLoad(t, dir)
	first, err := m.PlanSimpleService(simpleHomeColl, SimpleServiceSpec{
		Kind: SimpleEnvVars, Layer: Home, Name: "editor-env",
		EnvKey: "EDITOR", EnvValue: "vi", Description: "默认编辑器",
	})
	if err != nil {
		t.Fatalf("首次添加环境变量: %v", err)
	}
	applySimplePlan(t, dir, first)

	m = mustLoad(t, dir)
	if collID, index, ok := m.FindEnvVarsService(Home); !ok || collID != simpleHomeColl || index != 0 {
		t.Fatalf("FindEnvVarsService = %q %d %v", collID, index, ok)
	}
	if _, _, ok := m.FindEnvVarsService(System); ok {
		t.Error("系统层不该找到环境变量条目")
	}
	if _, _, ok := m.FindEnvVarsService(Shared); !ok {
		t.Error("不限层时应该找到环境变量条目")
	}

	// 没有实例名、也没有给集合：按层探测后追加到已有条目。
	plan, err := m.PlanSimpleService("", SimpleServiceSpec{
		Kind: SimpleEnvVars, Layer: Home,
		EnvKey: "BROWSER", EnvValue: "zen", Description: "浏览器",
	})
	if err != nil {
		t.Fatalf("追加环境变量: %v", err)
	}
	if len(plan.Modules) != 0 {
		t.Errorf("追加不该引入模块: %v", plan.Modules)
	}
	applySimplePlan(t, dir, plan)
	m = mustLoad(t, dir)
	c, err := m.Collection(simpleHomeColl)
	if err != nil {
		t.Fatal(err)
	}
	if len(c.Services) != 1 {
		t.Fatalf("服务条目 = %d, want 1（追加不新建）", len(c.Services))
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || cfg.Kind != ServicePairs || len(cfg.Pairs) != 2 {
		t.Fatalf("配置 = %+v, want 两对键值", cfg)
	}
	if cfg.Pairs[1].Key.Value != "BROWSER" || cfg.Pairs[1].Value.Value != "zen" {
		t.Errorf("第二对 = %+v", cfg.Pairs[1])
	}
	if got := m.ItemDoc(simpleHomeColl, 0); got != "默认编辑器" {
		t.Errorf("条目说明 = %q", got)
	}

	// 重键跨分片检查。
	_, err = m.PlanSimpleService("", SimpleServiceSpec{
		Kind: SimpleEnvVars, Layer: Home, EnvKey: "EDITOR", EnvValue: "emacs",
	})
	if !errors.Is(err, errs.ErrValidation) {
		t.Errorf("重键错误 = %v, want ErrValidation", err)
	}
}

func TestPlanSimpleServiceValidation(t *testing.T) {
	tests := []struct {
		name string
		coll string
		spec SimpleServiceSpec
		want error
	}{
		{
			name: "未知模板",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: "nope", Layer: System, Name: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "说明不能换行",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleHostsSpecial, Layer: System, Name: "h", HostIP: "1.2.3.4", HostCanonical: "h", Description: "a\nb"},
			want: errs.ErrValidation,
		},
		{
			name: "缺少目标集合",
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "etc/x", FileInline: true},
			want: errs.ErrValidation,
		},
		{
			name: "目标不是服务集合",
			coll: simplePackageColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "etc/x", FileInline: true},
			want: errs.ErrUnsupportedShape,
		},
		{
			name: "实例名非法",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "demo service", FileTarget: "etc/x", FileInline: true},
			want: errs.ErrValidation,
		},
		{
			name: "实例名为空",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, FileTarget: "etc/x", FileInline: true},
			want: errs.ErrValidation,
		},
		{
			name: "映射目标为空",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileInline: true},
			want: errs.ErrValidation,
		},
		{
			name: "映射目标是绝对路径",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "/etc/x", FileInline: true},
			want: errs.ErrValidation,
		},
		{
			name: "映射作用域非法",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "x", FileScope: "tmp", FileInline: true},
			want: errs.ErrValidation,
		},
		{
			name: "来源为空且不建文件",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "etc/x"},
			want: errs.ErrValidation,
		},
		{
			name: "来源是绝对路径",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "etc/x", FileSource: "/etc/passwd"},
			want: errs.ErrValidation,
		},
		{
			name: "来源越出仓库根",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "etc/x", FileSource: "../../etc/passwd"},
			want: errs.ErrValidation,
		},
		{
			name: "来源是目录",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleFileMap, Layer: System, Name: "x", FileTarget: "etc/x", FileSource: "lib/system"},
			want: errs.ErrValidation,
		},
		{
			name: "环境变量名为空",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleEnvVars, Layer: Home, Name: "env", EnvValue: "v"},
			want: errs.ErrValidation,
		},
		{
			name: "环境变量值含换行",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleEnvVars, Layer: Home, Name: "env", EnvKey: "K", EnvValue: "a\nb"},
			want: errs.ErrValidation,
		},
		{
			name: "没有可以新建环境变量的集合",
			spec: SimpleServiceSpec{Kind: SimpleEnvVars, Layer: Home, EnvKey: "K", EnvValue: "v"},
			want: errs.ErrValidation,
		},
		{
			name: "守护进程缺启动命令",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleShepherd, Layer: System, Name: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "依赖不是合法符号",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleShepherd, Layer: System, Name: "x", Command: "x", Requirement: []string{"a b"}},
			want: errs.ErrValidation,
		},
		{
			name: "定时任务缺计划",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleShepherd, Layer: Home, Name: "x", ShepherdTimer: true, Command: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "定时计划不是 Scheme 形式",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleShepherd, Layer: Home, Name: "x", ShepherdTimer: true, Command: "x", Schedule: "0 * * * *"},
			want: errs.ErrValidation,
		},
		{
			name: "脚本路径越出仓库根",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleShepherd, Layer: Home, Name: "x", CreateScript: true, ScriptPath: "../x"},
			want: errs.ErrValidation,
		},
		{
			name: "shepherd 缺层",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleShepherd, Layer: "other", Name: "x", Command: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "udev 包不是符号",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleUdev, Layer: System, Name: "x", UdevUsePackage: true, UdevRuleExpr: "android udev"},
			want: errs.ErrValidation,
		},
		{
			name: "udev 规则为空",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleUdev, Layer: System, Name: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "udev 规则文件名带目录",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleUdev, Layer: System, Name: "x", UdevRuleFile: "sub/99.rules", UdevRuleExpr: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "udev 不能写进 Home",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleUdev, Layer: Home, Name: "x", UdevUsePackage: true, UdevRuleExpr: "pkg"},
			want: errs.ErrValidation,
		},
		{
			name: "激活正文括号不平衡",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleActivation, Layer: System, Name: "x", ActivationBody: "(mkdir-p \"/run/x\""},
			want: errs.ErrValidation,
		},
		{
			name: "镜像地址为空",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleGuixMirror, Layer: System, Name: "x"},
			want: errs.ErrValidation,
		},
		{
			name: "镜像不能写进 Home",
			coll: simpleHomeColl,
			spec: SimpleServiceSpec{Kind: SimpleGuixMirror, Layer: Home, Name: "x", MirrorURLs: []string{"https://ci.guix.gnu.org"}},
			want: errs.ErrValidation,
		},
		{
			name: "特殊文件路径不是绝对路径",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleHostsSpecial, Layer: System, SpecialFile: true, SpecialPath: "etc/x", SpecialTarget: "(plain-file \"x\" \"\")"},
			want: errs.ErrValidation,
		},
		{
			name: "特殊文件来源为空",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleHostsSpecial, Layer: System, SpecialFile: true, SpecialPath: "/etc/x"},
			want: errs.ErrValidation,
		},
		{
			name: "主机地址为空",
			coll: simpleSystemColl,
			spec: SimpleServiceSpec{Kind: SimpleHostsSpecial, Layer: System, Name: "h", HostCanonical: "h"},
			want: errs.ErrValidation,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := simpleTemplateRepo(t)
			m := mustLoad(t, dir)
			_, err := m.PlanSimpleService(test.coll, test.spec)
			if err == nil {
				t.Fatal("应该返回错误")
			}
			if !errors.Is(err, test.want) {
				t.Errorf("错误 = %v, want %v", err, test.want)
			}
		})
	}
}

// TestSimpleLocalFilePaths 钉住 (local-file …) 的相对路径算法：local-file 相对
// 集合所在文件的目录解析，所以仓库根的文件在子目录模块里要退几级；能约到
// 自身的路径没有意义，一律拒绝。
func TestSimpleLocalFilePaths(t *testing.T) {
	tests := []struct {
		file    string
		rel     string
		want    string
		wantErr bool
	}{
		{"config.scm", "files/rules/mpv.conf", "files/rules/mpv.conf", false},
		{"modules/services.scm", "files/scripts/syncd", "../files/scripts/syncd", false},
		{"lib/home/services.scm", "files/rules/mpv.conf", "../../files/rules/mpv.conf", false},
		{"config.scm", "config.scm", "config.scm", false},
		{"lib/system/services.scm", "lib/system", "", true},
	}
	for _, test := range tests {
		t.Run(test.file+"/"+test.rel, func(t *testing.T) {
			got, err := simpleLocalFile(&Collection{File: test.file}, test.rel)
			if test.wantErr {
				if !errors.Is(err, errs.ErrValidation) {
					t.Fatalf("错误 = %v, want ErrValidation", err)
				}
				return
			}
			if err != nil {
				t.Fatalf("simpleLocalFile: %v", err)
			}
			if got != test.want {
				t.Errorf("相对路径 = %q, want %q", got, test.want)
			}
		})
	}
}

func TestPlanSimpleServiceRejectsReplica(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, dir+"/config.scm", `(use-modules (gnu))
(define %console-services
  (map (lambda (tty)
         (service kmscon-service-type
                  (kmscon-configuration (virtual-terminal tty))))
       '("tty2" "tty3")))
(operating-system
  (host-name "box")
  (services %console-services))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	_, err = m.PlanSimpleService("config.scm#%console-services", SimpleServiceSpec{
		Kind:           SimpleActivation,
		Layer:          System,
		Name:           "probe",
		ActivationBody: "(mkdir-p \"/tmp/x\")",
	})
	if !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Fatalf("replica target err = %v, want ErrUnsupportedShape", err)
	}
}
