// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// hostRepoManifest declares two hosts: thinkpad has an embedded Home and its
// own -L directory, desktop has a separate Home entry. The root home.scm
// belongs to no host, so selecting one must never pick it up.
const hostRepoManifest = `;;; 仓库清单
((load-paths "modules")
 (hosts
  ((name . "thinkpad")
   (title . "ThinkPad X1")
   (entry . "systems/thinkpad.scm")
   (load-paths "modules"))
  ((name . "desktop")
   (title . "Desktop")
   (entry . "systems/desktop.scm")
   (home-entry . "home/desktop.scm"))))
`

// writeHostRepo builds the repository hostRepoManifest describes.
func writeHostRepo(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	write := func(rel, text string) {
		abs := filepath.Join(root, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(abs), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(abs, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("guix-center/repo.scm", hostRepoManifest)
	write("systems/thinkpad.scm", hostEntry("thinkpad", "git"))
	write("systems/desktop.scm", hostEntry("desktop", "vim"))
	write("home/desktop.scm", `(use-modules (gnu home))

(define %home
  (home-environment
    (packages (list))
    (services (list))))
%home
`)
	write("modules/machines.scm", ";; 模块目录里的一个文件\n")
	write("home.scm", ";; 根 Home，任何主机都不得使用\n")
	cmd := exec.Command("git", "init", "-q", ".")
	cmd.Dir = root
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git init: %v\n%s", err, out)
	}
	return root
}

// hostEntry is a system configuration whose package names the machine, so a
// test can tell which entry the model was built from.
func hostEntry(host, pkg string) string {
	return `;;; ` + host + `
(use-modules (gnu))

(define %system
  (operating-system
    (host-name "` + host + `")
    (timezone "Asia/Shanghai")
    (packages (append (specifications->packages (list "` + pkg + `")) %base-packages))
    (services (append (list (service openssh-service-type)) %base-services))))
%system
`
}

// packageNames lists the package items the model holds.
func packageNames(m *config.Model) []string {
	var names []string
	for _, c := range m.Collections {
		if c.Kind != config.Packages {
			continue
		}
		for _, item := range c.Items {
			names = append(names, item.Value)
		}
	}
	return names
}

func TestSelectHost(t *testing.T) {
	root := writeHostRepo(t)
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()

	hosts := a.Hosts()
	if len(hosts) != 2 || hosts[0].Name != "thinkpad" || hosts[0].Title != "ThinkPad X1" {
		t.Fatalf("Hosts = %v", hosts)
	}
	if got := a.ActiveHost(); got != "thinkpad" {
		t.Fatalf("默认主机 = %q, want thinkpad", got)
	}
	if got := a.Repo().Entry; got != "systems/thinkpad.scm" {
		t.Fatalf("Entry = %q", got)
	}
	plan := a.Plan()
	if plan.Entry != filepath.Join(root, "systems", "thinkpad.scm") {
		t.Errorf("Plan().Entry = %q", plan.Entry)
	}
	if plan.HomeEntry != "" {
		t.Errorf("内嵌 Home 的主机 Plan().HomeEntry = %q, want empty", plan.HomeEntry)
	}
	wantPaths := []string{filepath.Join(root, "modules")}
	if strings.Join(plan.LoadPaths, ",") != strings.Join(wantPaths, ",") {
		t.Errorf("Plan().LoadPaths = %q, want %q", plan.LoadPaths, wantPaths)
	}
	if names := packageNames(a.Model()); !slices.Contains(names, "git") || slices.Contains(names, "vim") {
		t.Errorf("thinkpad 的包 = %v", names)
	}

	if err := a.SelectHost("desktop"); err != nil {
		t.Fatalf("SelectHost: %v", err)
	}
	if got := a.ActiveHost(); got != "desktop" {
		t.Errorf("ActiveHost = %q", got)
	}
	if got := a.Repo().Entry; got != "systems/desktop.scm" {
		t.Errorf("切换后 Entry = %q", got)
	}
	if got := a.Model().Repo.ActiveHost; got != "desktop" {
		t.Errorf("模型的 ActiveHost = %q", got)
	}
	plan = a.Plan()
	if plan.Entry != filepath.Join(root, "systems", "desktop.scm") {
		t.Errorf("Plan().Entry = %q", plan.Entry)
	}
	if plan.HomeEntry != filepath.Join(root, "home", "desktop.scm") {
		t.Errorf("Plan().HomeEntry = %q", plan.HomeEntry)
	}
	if strings.Join(plan.LoadPaths, ",") != strings.Join(wantPaths, ",") {
		t.Errorf("Plan().LoadPaths = %q, want %q", plan.LoadPaths, wantPaths)
	}
	if names := packageNames(a.Model()); !slices.Contains(names, "vim") || slices.Contains(names, "git") {
		t.Errorf("desktop 的包 = %v", names)
	}

	// A name no host declares fails and leaves the open repository alone.
	before := a.Plan()
	if err := a.SelectHost("missing"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("未知主机 err = %v, want ErrNotFound", err)
	}
	if got := a.ActiveHost(); got != "desktop" {
		t.Errorf("失败后 ActiveHost = %q", got)
	}
	after := a.Plan()
	if after.Entry != before.Entry || after.HomeEntry != before.HomeEntry ||
		strings.Join(after.LoadPaths, ",") != strings.Join(before.LoadPaths, ",") {
		t.Errorf("失败后 plan = %+v, want %+v", after, before)
	}
	if got := a.Model().Repo.ActiveHost; got != "desktop" {
		t.Errorf("失败后模型的 ActiveHost = %q", got)
	}
}

func TestSelectHostWithoutRepo(t *testing.T) {
	a := New()
	if err := a.SelectHost("thinkpad"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("未打开仓库 err = %v, want ErrNotFound", err)
	}
}

// writeEmbeddedHomeRepo 写一个 Home 内嵌在系统配置里的仓库：config.scm
// 加载 home.scm，把 %home 交给 guix-home-service-type。
func writeEmbeddedHomeRepo(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	writeFile(t, filepath.Join(root, "config.scm"), `(use-modules (gnu) (gnu services))
(load "home.scm")
(define %system-home-service
  (list (service guix-home-service-type (list (list "alice" %home)))))
(operating-system
 (host-name "h")
 (services (list %system-home-service)))
`)
	writeFile(t, filepath.Join(root, "home.scm"), `(use-modules (gnu home))
(define %home (home-environment (packages (list "hello"))))
%home
`)
	return root
}

// TestPlanSkipsSharedStandaloneHomeEntry 钉住共享 home.scm 的部署语义：
// 应用系统更改的整条管线跳过独立 Home 步，但 HomeEntry 保留，仅应用 Home
// 仍能拿到 guix home reconfigure 命令。
func TestPlanSkipsSharedStandaloneHomeEntry(t *testing.T) {
	root := writeEmbeddedHomeRepo(t)
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	if !a.Model().EmbeddedHome {
		t.Fatal("EmbeddedHome = false, want true for shared home.scm")
	}
	plan := a.Plan()
	wantHome := filepath.Join(root, "home.scm")
	if plan.HomeEntry != wantHome {
		t.Fatalf("Plan().HomeEntry = %q, want %q kept for Home-only apply", plan.HomeEntry, wantHome)
	}
	if plan.Command(deploy.Home) == nil {
		t.Fatal("Home-only apply lost its home reconfigure command")
	}
	steps := applySteps(a.Model())
	if slices.Contains(steps, deploy.Home) {
		t.Fatalf("full apply steps = %v, want Home skipped for embedded Home", steps)
	}
	for _, want := range []deploy.Step{deploy.Check, deploy.DryRun, deploy.Build, deploy.System} {
		if !slices.Contains(steps, want) {
			t.Errorf("full apply steps = %v, missing %s", steps, want)
		}
	}
}
