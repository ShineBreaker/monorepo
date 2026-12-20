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
)

// envByDefine returns the environment of a top-level define.
func envByDefine(t *testing.T, m *Model, define string) *environment {
	t.Helper()
	for _, env := range m.environments() {
		if env.define == define {
			return env
		}
	}
	t.Fatalf("缺少环境 %q", define)
	return nil
}

// chainSymbols joins the ancestors of a chain for compact assertions.
func chainSymbols(chain []inheritedEnv) string {
	names := make([]string, 0, len(chain))
	for _, anc := range chain {
		names = append(names, anc.sym)
	}
	return strings.Join(names, ">")
}

func fieldsByTail(m *Model, tail string) []Field {
	var out []Field
	for _, f := range m.Fields {
		if len(f.Path) > 0 && f.Path[len(f.Path)-1] == tail {
			out = append(out, f)
		}
	}
	return out
}

func collectionsOf(m *Model, layer Layer, kind Kind) []Collection {
	var out []Collection
	for _, c := range m.Collections {
		if c.Layer == layer && c.Kind == kind {
			out = append(out, c)
		}
	}
	return out
}

func TestInheritChain(t *testing.T) {
	tests := []struct {
		name string
		src  string
		env  string
		want string
	}{
		{
			name: "1 层",
			src: `(use-modules (gnu))
(define %base-os (operating-system (timezone "UTC")))
(operating-system (inherit %base-os) (host-name "leaf"))
`,
			env:  "",
			want: "%base-os",
		},
		{
			name: "2 层",
			src: `(use-modules (gnu))
(define %grand (operating-system (timezone "UTC")))
(define %base-os (operating-system (inherit %grand)))
(operating-system (inherit %base-os) (host-name "leaf"))
`,
			env:  "",
			want: "%base-os>%grand",
		},
		{
			name: "3 层",
			src: `(use-modules (gnu))
(define %a (operating-system (timezone "A")))
(define %b (operating-system (inherit %a)))
(define %c (operating-system (inherit %b)))
(operating-system (inherit %c) (host-name "leaf"))
`,
			env:  "",
			want: "%c>%b>%a",
		},
		{
			name: "超过 3 层截断",
			src: `(use-modules (gnu))
(define %a (operating-system (timezone "A")))
(define %b (operating-system (inherit %a)))
(define %c (operating-system (inherit %b)))
(define %d (operating-system (inherit %c)))
(operating-system (inherit %d) (host-name "leaf"))
`,
			env:  "",
			want: "%d>%c>%b",
		},
		{
			name: "循环继承终止",
			src: `(use-modules (gnu))
(define %a (operating-system (inherit %b) (timezone "A")))
(define %b (operating-system (inherit %a) (locale "B")))
(operating-system (inherit %a) (host-name "leaf"))
`,
			env:  "",
			want: "%a>%b",
		},
		{
			name: "home-environment 同样穿透",
			src: `(use-modules (gnu home))
(define %base-home (home-environment (packages (list "hello"))))
(home-environment (inherit %base-home) (services (list)))
`,
			env:  "",
			want: "%base-home",
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), test.src)
			m := mustLoad(t, dir)
			var env *environment
			for _, candidate := range m.environments() {
				if candidate.define == test.env {
					env = candidate
					break
				}
			}
			if env == nil {
				t.Fatalf("缺少环境 %q", test.env)
			}
			if got := chainSymbols(inheritChain(m, env)); got != test.want {
				t.Errorf("inheritChain = %q, want %q", got, test.want)
			}
		})
	}
}

func TestInferInheritedFields(t *testing.T) {
	tests := []struct {
		name      string
		src       string
		inherited map[string]string // 字段尾部 -> InheritedFrom
		own       map[string]string // 字段尾部 -> 期望値（自身字段）
	}{
		{
			name: "子覆写优先，父字段不重复",
			src: `(use-modules (gnu))
(define %base-os
  (operating-system
   (host-name "base")
   (timezone "Asia/Shanghai")
   (locale "zh_CN.utf8")))
(operating-system
 (inherit %base-os)
 (host-name "laptop"))
`,
			inherited: map[string]string{"timezone": "%base-os", "locale": "%base-os"},
			own:       map[string]string{"host-name": "laptop"},
		},
		{
			name: "最近祖先定义字段",
			src: `(use-modules (gnu))
(define %grand (operating-system (timezone "UTC")))
(define %base-os (operating-system (inherit %grand) (locale "en_US.utf8")))
(operating-system (inherit %base-os) (host-name "leaf"))
`,
			inherited: map[string]string{"timezone": "%grand", "locale": "%base-os"},
			own:       map[string]string{"host-name": "leaf"},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), test.src)
			m := mustLoad(t, dir)
			counts := map[string]int{}
			for _, f := range m.Fields {
				tail := f.Path[len(f.Path)-1]
				counts[tail]++
				if want, ok := test.inherited[tail]; ok {
					if f.InheritedFrom != want {
						t.Errorf("%s InheritedFrom = %q, want %q", tail, f.InheritedFrom, want)
					}
					if f.InheritChildFile == "" || f.InheritChildNode == nil {
						t.Errorf("%s 缺少子记录信息: %+v", tail, f)
					}
				}
				if want, ok := test.own[tail]; ok {
					if f.InheritedFrom != "" {
						t.Errorf("%s 是自身字段却被标为继承 %q", tail, f.InheritedFrom)
					}
					if f.Value != want {
						t.Errorf("%s = %q, want %q", tail, f.Value, want)
					}
				}
			}
			for tail, n := range counts {
				if n > 1 && (test.inherited[tail] != "" || test.own[tail] != "") {
					t.Errorf("%s 出现 %d 次，系统字段重复", tail, n)
				}
			}
		})
	}
}

func overrideRepo(t *testing.T) (dir string, m *Model) {
	t.Helper()
	dir = t.TempDir()
	writeTestFile(t, filepath.Join(dir, "base.scm"), `(define %base-os
  (operating-system
   (host-name "base")
   (timezone "Asia/Shanghai")
   (bootloader (bootloader-configuration
                (bootloader grub-bootloader)
                (targets '("/dev/sda"))))))
`)
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(load "base.scm")
(operating-system
 (inherit %base-os)
 (host-name "laptop"))
`)
	return dir, mustLoad(t, dir)
}

func TestInheritedFieldEditsBase(t *testing.T) {
	dir, m := overrideRepo(t)
	f := fieldsByTail(m, "timezone")[0]
	if f.InheritedFrom != "%base-os" {
		t.Fatalf("timezone InheritedFrom = %q", f.InheritedFrom)
	}
	changes, err := m.SetField(f.ID, "Europe/Paris")
	if err != nil {
		t.Fatal(err)
	}
	if changes[0].File != "base.scm" {
		t.Errorf("SetField 修改了 %s, want base.scm", changes[0].File)
	}
	writeTestFile(t, filepath.Join(dir, "base.scm"), string(changes[0].New))
	m = mustLoad(t, dir)
	if got := fieldsByTail(m, "timezone")[0].Value; got != "Europe/Paris" {
		t.Errorf("timezone = %q, want Europe/Paris", got)
	}
}

func TestOverrideInheritedField(t *testing.T) {
	dir, m := overrideRepo(t)
	baseBefore, err := os.ReadFile(filepath.Join(dir, "base.scm"))
	if err != nil {
		t.Fatal(err)
	}
	childBefore, err := os.ReadFile(filepath.Join(dir, "config.scm"))
	if err != nil {
		t.Fatal(err)
	}
	f := fieldsByTail(m, "timezone")[0]
	changes, err := m.OverrideInheritedField(f.ID, "Europe/Paris")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 || changes[0].File != "config.scm" {
		t.Fatalf("changes = %+v, want one config.scm change", changes)
	}
	baseAfter, err := os.ReadFile(filepath.Join(dir, "base.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if string(baseBefore) != string(baseAfter) {
		t.Errorf("基类文件被修改:\nbefore:\n%s\nafter:\n%s", baseBefore, baseAfter)
	}
	if string(changes[0].Old) != string(childBefore) {
		t.Errorf("Change.Old 不是子文件原文")
	}
	writeTestFile(t, filepath.Join(dir, "config.scm"), string(changes[0].New))
	m = mustLoad(t, dir)
	timezones := fieldsByTail(m, "timezone")
	if len(timezones) != 1 {
		t.Fatalf("timezone 字段 = %d, want 1: %+v", len(timezones), timezones)
	}
	if timezones[0].Value != "Europe/Paris" || timezones[0].InheritedFrom != "" {
		t.Errorf("覆写后字段 = %+v, want Europe/Paris 且非继承", timezones[0])
	}
	base, err := os.ReadFile(filepath.Join(dir, "base.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(base), `"Asia/Shanghai"`) || strings.Contains(string(base), "Europe/Paris") {
		t.Errorf("基类值被改动:\n%s", base)
	}
}

func TestOverrideInheritedFieldUnsupported(t *testing.T) {
	_, m := overrideRepo(t)
	for _, tail := range []string{"host-name", "bootloader"} {
		fields := fieldsByTail(m, tail)
		if len(fields) == 0 {
			t.Fatalf("缺少 %s 字段", tail)
		}
		if _, err := m.OverrideInheritedField(fields[0].ID, "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
			t.Errorf("%s override err = %v, want ErrUnsupportedShape", tail, err)
		}
	}
	if _, err := m.OverrideInheritedField("nope", "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未知字段 err = %v, want ErrNotFound", err)
	}
}

func TestInferInheritedCollections(t *testing.T) {
	tests := []struct {
		name string
		src  string
		id   string
		want string
	}{
		{
			name: "未覆写时投影父集合",
			src: `(use-modules (gnu))
(define %base-os
  (operating-system
   (packages (list "hello"))
   (services (list (service syslog-service-type)))))
(operating-system (inherit %base-os) (host-name "laptop"))
`,
			id:   "config.scm#%base-os/services",
			want: "%base-os",
		},
		{
			name: "append 扩展标记来源",
			src: `(use-modules (gnu))
(define %base-os
  (operating-system
   (services (list (service syslog-service-type)))))
(operating-system
 (inherit %base-os)
 (services (append (list (service openssh-service-type))
                   (operating-system-user-services %base-os))))
`,
			id:   "config.scm#services",
			want: "%base-os",
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), test.src)
			m := mustLoad(t, dir)
			i := m.collectionIndex(test.id)
			if i < 0 {
				t.Fatalf("缺少集合 %q: %+v", test.id, m.Collections)
			}
			if got := m.Collections[i].InheritedFrom; got != test.want {
				t.Errorf("InheritedFrom = %q, want %q", got, test.want)
			}
		})
	}
}

func TestEmbeddedHome(t *testing.T) {
	tests := []struct {
		name         string
		src          string
		wantEnvs     int
		wantPkg      int
		wantSvc      int
		wantEmbedded bool
	}{
		{
			name: "准引用 alist",
			src: `(use-modules (gnu) (gnu services))
(define %my-home
  (home-environment
   (packages (list "emacs"))
   (services (list (service home-bash-service-type)))))
(operating-system
 (host-name "h")
 (services (list (service guix-home-service-type ` + "`" + `(("alice" ,%my-home))))))
`,
			wantEnvs: 1, wantPkg: 1, wantSvc: 1, wantEmbedded: true,
		},
		{
			name: "list 构造",
			src: `(use-modules (gnu) (gnu services))
(operating-system
 (host-name "h")
 (services (list (service guix-home-service-type
                   (list (list "alice"
                     (home-environment
                      (packages (list "emacs"))
                      (services (list (service home-bash-service-type))))))))))
`,
			wantEnvs: 1, wantPkg: 1, wantSvc: 1, wantEmbedded: true,
		},
		{
			name: "cons 与引用 define",
			src: `(use-modules (gnu) (gnu services))
(define %h (home-environment (packages (list "emacs"))))
(define %system-services
  (list (service guix-home-service-type (list (cons "alice" %h)))))
(operating-system
 (host-name "h")
 (services %system-services))
`,
			wantEnvs: 1, wantPkg: 1, wantSvc: 0, wantEmbedded: true,
		},
		{
			name: "点对写法",
			src: `(use-modules (gnu) (gnu services))
(define %h (home-environment (packages (list "emacs"))))
(operating-system
 (host-name "h")
 (services (list (service guix-home-service-type ` + "`" + `(("alice" . ,%h))))))
`,
			wantEnvs: 1, wantPkg: 1, wantSvc: 0, wantEmbedded: true,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), test.src)
			m := mustLoad(t, dir)
			if m.EmbeddedHome != test.wantEmbedded {
				t.Errorf("EmbeddedHome = %v, want %v", m.EmbeddedHome, test.wantEmbedded)
			}
			if m.Repo.HomeEntry != "" {
				t.Errorf("HomeEntry = %q, want empty", m.Repo.HomeEntry)
			}
			homeEnvs := 0
			for _, env := range m.environments() {
				if env.layer == Home {
					homeEnvs++
				}
			}
			if homeEnvs != test.wantEnvs {
				t.Errorf("Home 环境 = %d, want %d", homeEnvs, test.wantEnvs)
			}
			if got := len(collectionsOf(m, Home, Packages)); got != test.wantPkg {
				t.Errorf("Home 包集合 = %d, want %d", got, test.wantPkg)
			}
			if got := len(collectionsOf(m, Home, Services)); got != test.wantSvc {
				t.Errorf("Home 服务集合 = %d, want %d", got, test.wantSvc)
			}
		})
	}
}

func TestEmbeddedHomeKeepsStandaloneEntry(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu) (gnu services))
(define %h (home-environment (packages (list "emacs"))))
(operating-system
 (host-name "h")
 (services (list (service guix-home-service-type (list (list "alice" %h))))))
`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), `(use-modules (gnu home))
(home-environment (packages (list "hello")))
`)
	m := mustLoad(t, dir)
	if m.Repo.HomeEntry != "home.scm" {
		t.Fatalf("HomeEntry = %q, want home.scm", m.Repo.HomeEntry)
	}
	if m.EmbeddedHome {
		t.Errorf("独立 Home 环境不在内嵌列表里时 EmbeddedHome 应为 false")
	}
}

// TestEmbeddedHomeClaimsSharedStandaloneEntry 钉住共享定义的内嵌 Home：
// home.scm 定义的 home-environment 也被系统的 guix-home-service-type 嵌入时，
// 模型认定它是内嵌 Home 供整条应用跳过 Home 步，但保留 HomeEntry 供仅应用 Home。
func TestEmbeddedHomeClaimsSharedStandaloneEntry(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu) (gnu services))
(load "home.scm")
(define %system-home-service
  (list (service guix-home-service-type (list (list "alice" %home)))))
(operating-system
 (host-name "h")
 (services (list %system-home-service)))
`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), `(use-modules (gnu home))
(define %home (home-environment (packages (list "hello"))))
%home
`)
	m := mustLoad(t, dir)
	if !m.EmbeddedHome {
		t.Fatal("EmbeddedHome = false, want true for shared home environment")
	}
	if m.Repo.HomeEntry != "home.scm" {
		t.Fatalf("HomeEntry = %q, want home.scm kept for Home-only apply", m.Repo.HomeEntry)
	}
	if got := len(collectionsOf(m, Home, Packages)); got != 1 {
		t.Fatalf("Home 包集合 = %d, want 1", got)
	}
	for _, env := range m.environments() {
		if env.layer == Home && !env.embedded {
			t.Errorf("共享 Home 环境未标记 embedded: %+v", env)
		}
	}
}
