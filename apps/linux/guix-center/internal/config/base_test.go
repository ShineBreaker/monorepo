// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

func TestEnsureBaseCollections(t *testing.T) {
	m := mustLoad(t, "testdata/no-base")
	changes, err := m.EnsureBaseCollections()
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 6 {
		t.Fatalf("changes = %d, want 6: %+v", len(changes), changes)
	}
	byFile := make(map[string]Change)
	for _, change := range changes {
		byFile[change.File] = change
		checkValidChange(t, change)
	}
	for _, test := range []struct {
		file    string
		golden  string
		newFile bool
	}{
		{"modules/packages/guix/system.scm", "base-packages.scm", true},
		{"modules/services/guix/system.scm", "base-services.scm", true},
		{"modules/packages/guix/home.scm", "base-home-packages.scm", true},
		{"modules/services/guix/home.scm", "base-home-services.scm", true},
		{"config.scm", "ensure-base-config.scm", false},
		{"home.scm", "ensure-base-home.scm", false},
	} {
		change, ok := byFile[test.file]
		if !ok {
			t.Fatalf("缺少 %s 的改动", test.file)
		}
		if (change.Old == nil) != test.newFile {
			t.Errorf("%s Old nil = %v, want %v", test.file, change.Old == nil, test.newFile)
		}
		checkGolden(t, test.golden, change.New)
	}
	if !strings.Contains(string(byFile["modules/services/guix/home.scm"].New), "(use-modules (gnu home services))") {
		t.Errorf("Home 服务文件缺少 use-modules:\n%s", byFile["modules/services/guix/home.scm"].New)
	}
}

func TestEnsureBaseCollectionsNoop(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.EnsureBaseCollections()
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 0 {
		t.Errorf("已有基础集合却产生了改动: %+v", changes)
	}
}

func TestEnsureBaseCollectionsEmbeddedHome(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, dir+"/config.scm", `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "embedded")
   (packages (append))
   (services (append))))
(define %home
  (home-environment
   (packages (append))
   (services (append))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.EnsureBaseCollections()
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 5 {
		t.Fatalf("changes = %d, want 5: %+v", len(changes), changes)
	}
	var entry Change
	for _, change := range changes {
		if change.File == "config.scm" {
			entry = change
		}
	}
	got := string(entry.New)
	for _, want := range []string{"%system-packages", "%system-services", "%home-packages", "%home-services",
		`(load "modules/services/guix/home.scm")`} {
		if !strings.Contains(got, want) {
			t.Errorf("入口缺少 %s:\n%s", want, got)
		}
	}
}

func TestEnsureBaseCollectionsLiteralHomeLayers(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, dir+"/config.scm", `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "literal-home")
   (packages (list "hello"))
   (services (list (service syslog-service-type)))))
(define %home
  (home-environment
   (packages (list "emacs"))
   (services (list (service home-bash-service-type)))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	for id, layer := range map[string]Layer{
		"config.scm#%system/packages": System,
		"config.scm#%system/services": System,
		"config.scm#%home/packages":   Home,
		"config.scm#%home/services":   Home,
	} {
		c, err := m.Collection(id)
		if err != nil {
			t.Errorf("Collection(%q): %v", id, err)
			continue
		}
		if c.Layer != layer || !c.Base {
			t.Errorf("%s layer=%s base=%v, want %s true", id, c.Layer, c.Base, layer)
		}
	}
	changes, err := m.EnsureBaseCollections()
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 0 {
		t.Errorf("字面基础集合已存在，却产生了改动: %+v", changes)
	}
}

func TestCreateCollection(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, id, err := m.CreateCollection(Home, Services, "guix", "games", "游戏", "gnu home services games")
	if err != nil {
		t.Fatal(err)
	}
	if id != "modules/services/guix/games.scm#%games-services" {
		t.Errorf("id = %q", id)
	}
	if len(changes) != 2 {
		t.Fatalf("changes = %d, want 2", len(changes))
	}
	checkGolden(t, "create-collection-file.scm", changes[0].New)
	checkGolden(t, "create-collection-entry.scm", changes[1].New)
	checkValidChange(t, changes[0])
	checkValidChange(t, changes[1])
	if changes[0].Old != nil || changes[1].Old == nil {
		t.Errorf("Old nil: file=%v entry=%v", changes[0].Old == nil, changes[1].Old == nil)
	}
	if !strings.Contains(string(changes[1].New), "%games-services") {
		t.Errorf("入口没有接入新集合:\n%s", changes[1].New)
	}

	changes, gotID, err := m.CreateCollection(Home, Packages, "guix", "education", "教育", "")
	if err != nil {
		t.Fatal(err)
	}
	if gotID != "modules/packages/guix/education.scm#%education-packages" {
		t.Errorf("CreateCollection id = %q", gotID)
	}
	if len(changes) < 2 {
		t.Fatalf("CreateCollection 改动数 %d，至少 2（新文件与入口）", len(changes))
	}
	if changes[0].File != "modules/packages/guix/education.scm" || changes[0].Old != nil {
		t.Errorf("CreateCollection 新文件改动 = %+v", changes[0])
	}
	entryTouched := false
	for _, ch := range changes[1:] {
		if ch.Old != nil {
			entryTouched = true
		}
	}
	if !entryTouched {
		t.Error("CreateCollection 没有入口的接入改动")
	}
	if _, _, err := m.CreateCollection(Home, Packages, "guix", "security", "x\n(evil)", ""); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("非法标题错误 = %v", err)
	}
}

func TestSuggestLanding(t *testing.T) {
	repo := mustLoad(t, "testdata/repo")
	landing, err := repo.SuggestLanding(Packages, "gnu packages games")
	if err != nil {
		t.Fatal(err)
	}
	if landing.Suggested < 0 || landing.Options[landing.Suggested].CollectionID != desktopID {
		t.Errorf("说明书 default 没有被优先采用: %+v", landing)
	}

	landing, err = repo.SuggestLanding(Services, "gnu home services ssh")
	if err != nil {
		t.Fatal(err)
	}
	if landing.Suggested < 0 || landing.Suggested >= len(landing.Options) {
		t.Fatalf("Suggested = %d, options = %+v", landing.Suggested, landing.Options)
	}
	suggested := landing.Options[landing.Suggested]
	if suggested.CollectionID != "modules/services/guix/home-ssh.scm#%home-ssh-services" || suggested.Layer != Home {
		t.Errorf("suggested = %+v", suggested)
	}
	if len(landing.Options) < 2 || landing.Options[0].Layer != Home {
		t.Errorf("服务选项没有把 Home 排在前面: %+v", landing.Options)
	}

	suggestRepo := mustLoad(t, "testdata/suggest")
	landing, err = suggestRepo.SuggestLanding(Packages, "gnu packages games")
	if err != nil {
		t.Fatal(err)
	}
	if landing.Suggested < 0 || landing.Options[landing.Suggested].CollectionID != "modules/packages/guix/games.scm#%games-packages" {
		t.Errorf("有游戏集合时没有预选它: %+v", landing)
	}

	bare := mustLoad(t, "testdata/no-base")
	landing, err = bare.SuggestLanding(Packages, "gnu packages games")
	if err != nil {
		t.Fatal(err)
	}
	if landing.Suggested != -1 {
		t.Errorf("没有集合时 Suggested = %d", landing.Suggested)
	}
	if landing.New == nil || landing.New.Title != "游戏" || landing.New.Category != "games" || landing.New.Channel != "guix" {
		t.Errorf("新集合建议 = %+v", landing)
	}

	landing, err = suggestRepo.SuggestLanding(Packages, "gnu packages rust-apps")
	if err != nil {
		t.Fatal(err)
	}
	if landing.Suggested != -1 || landing.New == nil || landing.New.Title != "Rust 应用" {
		t.Errorf("Rust 建议 = %+v", landing)
	}

	dir := t.TempDir()
	writeTestFile(t, dir+"/config.scm", `(use-modules (gnu))
(load "modules/packages/guix/databases.scm")
(define %system
  (operating-system
   (host-name "databases")
   (packages (append %databases-packages))))
`)
	writeTestFile(t, dir+"/modules/packages/guix/databases.scm", `(define %databases-packages
  (specifications->packages '()))
`)
	landing, err = mustLoad(t, dir).SuggestLanding(Packages, "gnu packages base")
	if err != nil {
		t.Fatal(err)
	}
	if landing.Suggested != -1 || landing.New == nil || landing.New.Title != "基础" {
		t.Errorf("base 不应匹配 databases: %+v", landing)
	}
}

func TestCategoryTableCoversServiceModules(t *testing.T) {
	for category, want := range map[string]string{
		"networking":     "网络",
		"desktop":        "桌面",
		"sound":          "声音",
		"xorg":           "X11",
		"ssh":            "SSH",
		"virtualization": "虚拟化",
		"databases":      "数据库",
		"pm":             "包管理",
	} {
		if got := categoryTitle(category); got != want {
			t.Errorf("categoryTitle(%q) = %q, want %q", category, got, want)
		}
	}
}

func TestFirstSystemPackageCollection(t *testing.T) {
	for _, tc := range []struct {
		field  string
		refuse bool
	}{
		{"", false}, {"(inherit other-os)", true}, {"(packages x) (packages y)", true},
	} {
		t.Run(tc.field, func(t *testing.T) {
			dir := t.TempDir()
			writeTestFile(t, dir+"/config.scm", "(use-modules (gnu))\n(operating-system (host-name \"keep\") "+tc.field+")\n")
			m := mustLoad(t, dir)
			changes, id, err := m.CreateCollection(System, Packages, "guix", "tools", "工具", "")
			if tc.refuse {
				if !errors.Is(err, errs.ErrUnsupportedShape) || len(changes) != 0 {
					t.Fatalf("changes=%v, err=%v", changes, err)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if err := Write(m.Repo, changes, nil); err != nil {
				t.Fatal(err)
			}
			m = mustLoad(t, dir)
			entry := string(m.Files["config.scm"].Data)
			if strings.Index(entry, "(load ") > strings.Index(entry, "(operating-system") || !strings.Contains(entry, "(host-name \"keep\")") || !strings.Contains(entry, "(packages (append %tools-packages (@ (gnu system) %base-packages)))") {
				t.Fatal(entry)
			}
			changes, err = m.AddPackage(id, "ripgrep")
			if err != nil {
				t.Fatal(err)
			}
			if err := Write(m.Repo, changes, nil); err != nil {
				t.Fatal(err)
			}
			c, err := mustLoad(t, dir).Collection(id)
			if err != nil || len(c.Items) != 1 || c.Items[0].Value != "ripgrep" {
				t.Fatalf("collection=%v, err=%v", c, err)
			}
		})
	}
}
