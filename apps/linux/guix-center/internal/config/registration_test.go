package config

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"errors"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// registrationRepo builds a repository with one registered and one
// unregistered services collection and a services manual.
func registrationRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(define-module (config))
(use-modules (gnu))
(load "lib/system/services.scm")
(operating-system)
`)
	writeTestFile(t, filepath.Join(dir, "lib/system/services.scm"), `(define-module (services))
(use-modules (gnu))
(define %registered
  (list (simple-service 'x activation-service-type #t)))
(define %loose
  (list (simple-service 'y activation-service-type #t)))
`)
	writeTestFile(t, filepath.Join(dir, "guix-center/modules/services/module.scm"), `(guix-center-module
 (id 'services)
 (group 'config)
 (order 20)
 (title (zh-CN "服务") (en "Services"))
 (icon "server")
 (attach-to 'config)
 (collections
  (list (services (file "lib/system/services.scm")
                  (define '%registered)
                  (title (zh-CN "已登记"))))))
`)
	return dir
}

func TestRegisterCollections(t *testing.T) {
	dir := registrationRepo(t)
	m := mustLoad(t, dir)
	// 前置：%loose 未登记，%registered 已登记
	loose, err := m.Collection("lib/system/services.scm#%loose")
	if err != nil {
		t.Fatal(err)
	}
	if loose.Descriptor != "" {
		t.Fatalf("loose 不该已登记: %q", loose.Descriptor)
	}
	reged, err := m.Collection("lib/system/services.scm#%registered")
	if err != nil {
		t.Fatal(err)
	}
	if reged.Descriptor == "" {
		t.Fatalf("registered 该已登记")
	}

	changes, err := m.RegisterCollections([]Registration{
		{CollectionID: "lib/system/services.scm#%loose", ModuleID: "services", Title: "松散服务", Domain: "network"},
	})
	if err != nil {
		t.Fatalf("register: %v", err)
	}
	if len(changes) != 1 || changes[0].File != "guix-center/modules/services/module.scm" {
		t.Fatalf("changes = %+v", changes)
	}
	text := string(changes[0].New)
	if !strings.Contains(text, "(define '%loose)") {
		t.Errorf("define 没进说明书:\n%s", text)
	}
	if !strings.Contains(text, `(title (zh-CN "松散服务"))`) {
		t.Errorf("title 没落盘")
	}
	if !strings.Contains(text, "(domain 'network)") {
		t.Errorf("domain 没落盘")
	}
	if !strings.Contains(text, "(define '%registered)") {
		t.Errorf("已有条目被破坏")
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	// 重载后已登记
	m = mustLoad(t, dir)
	loose, _ = m.Collection("lib/system/services.scm#%loose")
	if loose.Descriptor != "services" {
		t.Errorf("round-trip descriptor = %q", loose.Descriptor)
	}
	if loose.Title != "松散服务" {
		t.Errorf("round-trip title = %q", loose.Title)
	}
}

func TestRegisterCollectionsRejects(t *testing.T) {
	dir := registrationRepo(t)
	m := mustLoad(t, dir)
	// 已登记的拒绝
	if _, err := m.RegisterCollections([]Registration{
		{CollectionID: "lib/system/services.scm#%registered", ModuleID: "services"},
	}); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("重复登记未拒绝: %v", err)
	}
	// 不存在的模块拒绝
	if _, err := m.RegisterCollections([]Registration{
		{CollectionID: "lib/system/services.scm#%loose", ModuleID: "nonexistent"},
	}); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未知模块未拒绝: %v", err)
	}
	// 坏 domain 拒绝
	if _, err := m.RegisterCollections([]Registration{
		{CollectionID: "lib/system/services.scm#%loose", ModuleID: "services", Domain: "bogus"},
	}); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("坏 domain 未拒绝: %v", err)
	}
	// 磁盘不动
	data, _ := os.ReadFile(filepath.Join(dir, "guix-center/modules/services/module.scm"))
	if strings.Contains(string(data), "%loose") {
		t.Error("拒绝路径写盘了")
	}
}

func TestRegisterCollectionsNoTitle(t *testing.T) {
	dir := registrationRepo(t)
	m := mustLoad(t, dir)
	changes, err := m.RegisterCollections([]Registration{
		{CollectionID: "lib/system/services.scm#%loose", ModuleID: "services"},
	})
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if strings.Contains(text, "松散") {
		t.Error("不该有 title")
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	m = mustLoad(t, dir)
	loose, _ := m.Collection("lib/system/services.scm#%loose")
	if loose.Descriptor != "services" {
		t.Errorf("descriptor = %q", loose.Descriptor)
	}
}
