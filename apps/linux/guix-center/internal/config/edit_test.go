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
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const (
	desktopID = "modules/packages/guix/desktop.scm#%desktop-packages"
	webID     = "modules/services/guix/web.scm#%web-services"
	sshID     = "modules/services/guix/ssh.scm#%ssh-services"
	sysctlID  = "modules/system/kernel.scm#%sysctl"
)

func TestEditsGolden(t *testing.T) {
	tests := []struct {
		name string
		file string
		run  func(*Model) ([]Change, error)
	}{
		{name: "add-package", file: "modules/packages/guix/desktop.scm", run: func(m *Model) ([]Change, error) {
			return m.AddPackage(desktopID, "emacs")
		}},
		{name: "add-package-symbol", file: "modules/packages/guix/symbols.scm", run: func(m *Model) ([]Change, error) {
			return m.AddPackage("modules/packages/guix/symbols.scm#%symbol-packages", "hello2")
		}},
		{name: "add-service-web", file: "modules/services/guix/web.scm", run: func(m *Model) ([]Change, error) {
			return m.AddService(webID, "gnu services web", "nginx", false)
		}},
		{name: "add-service-ssh", file: "modules/services/guix/ssh.scm", run: func(m *Model) ([]Change, error) {
			return m.AddService(sshID, "gnu services ssh", "openssh", true)
		}},
		{name: "add-service-import", file: "modules/services/guix/base.scm", run: func(m *Model) ([]Change, error) {
			return m.AddService("modules/services/guix/base.scm#%base-services", "gnu services ssh", "openssh", false)
		}},
		{name: "remove-item", file: "modules/packages/guix/desktop.scm", run: func(m *Model) ([]Change, error) {
			return m.RemoveItem(desktopID, 0)
		}},
		{name: "remove-service", file: "modules/services/guix/web.scm", run: func(m *Model) ([]Change, error) {
			return m.RemoveItem(webID, 0)
		}},
		{name: "add-string", file: "modules/system/kernel.scm", run: func(m *Model) ([]Change, error) {
			return m.AddString("modules/system/kernel.scm#%boot-arguments", "debug")
		}},
		{name: "toggle-on-desktop", file: "config.scm", run: func(m *Model) ([]Change, error) {
			return m.SetToggle("config.scm#toggle/%desktop-packages", true)
		}},
		{name: "toggle-off-web", file: "config.scm", run: func(m *Model) ([]Change, error) {
			return m.SetToggle("config.scm#toggle/%web-services", false)
		}},
		{name: "toggle-on-block", file: "config.scm", run: func(m *Model) ([]Change, error) {
			return m.SetToggle("config.scm#toggle/%extra-services", true)
		}},
		{name: "toggle-on-service", file: "modules/services/guix/web.scm", run: func(m *Model) ([]Change, error) {
			return m.SetToggle("modules/services/guix/web.scm#toggle/nginx-service-type", true)
		}},
		{name: "toggle-off-service", file: "modules/services/guix/web.scm", run: func(m *Model) ([]Change, error) {
			return m.SetToggle("modules/services/guix/web.scm#toggle/fcgiwrap-service-type", false)
		}},
		{name: "set-field-string", file: "config.scm", run: func(m *Model) ([]Change, error) {
			return m.SetField("config.scm#define/%system/host-name", "new-host")
		}},
		{name: "set-field-bool", file: "modules/services/guix/ssh.scm", run: func(m *Model) ([]Change, error) {
			return m.SetField("modules/services/guix/ssh.scm#service/openssh-service-type/openssh-configuration/password-authentication?", "true")
		}},
		{name: "set-field-enum", file: "config.scm", run: func(m *Model) ([]Change, error) {
			return m.SetField("config.scm#define/%system/timezone", "UTC")
		}},
		{name: "add-pair", file: "modules/system/kernel.scm", run: func(m *Model) ([]Change, error) {
			return m.AddPair(sysctlID, "fs.inotify.max_user_watches", "524288")
		}},
		{name: "set-pair", file: "modules/system/kernel.scm", run: func(m *Model) ([]Change, error) {
			return m.SetPair(sysctlID, 1, "vm.swappiness", "20")
		}},
		{name: "add-channel", file: "channels.scm", run: func(m *Model) ([]Change, error) {
			return m.AddChannel("(channel (name \"nonguix\") (url \"https://gitlab.com/nonguix/nonguix\") (branch \"master\"))")
		}},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, "testdata/repo")
			changes, err := test.run(m)
			if err != nil {
				t.Fatal(err)
			}
			if len(changes) != 1 {
				t.Fatalf("changes = %d, want 1", len(changes))
			}
			change := changes[0]
			if change.File != test.file {
				t.Fatalf("File = %q, want %q", change.File, test.file)
			}
			if change.Old == nil {
				t.Fatal("Old 不应为 nil")
			}
			checkValidChange(t, change)
			checkGolden(t, test.name+".scm", change.New)
		})
	}
}

func TestAddServiceImports(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.AddService(webID, "gnu services web", "nginx", false)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "(use-modules (gnu services web))") {
		t.Errorf("没有补 use-modules:\n%s", got)
	}
	if strings.Count(got, "(gnu services web)") != 1 {
		t.Errorf("use-modules 重复:\n%s", got)
	}

	m = mustLoad(t, "testdata/repo")
	changes, err = m.AddService(sshID, "gnu services ssh", "openssh", true)
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if strings.Count(got, "(gnu services ssh)") != 1 {
		t.Errorf("已有的 use-modules 没有去重:\n%s", got)
	}
	if !strings.Contains(got, "(service openssh-service-type (openssh-configuration))") {
		t.Errorf("需要配置的服务骨架不对:\n%s", got)
	}
}

func TestRemoveItemAndShapeErrors(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.RemoveItem("config.scm#%system/users", 0)
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(changes[0].New), "(user-account") {
		t.Errorf("用户没有被移除:\n%s", changes[0].New)
	}
	checkValidChange(t, changes[0])

	if _, err := m.AddPackage(sshID, "emacs"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("AddPackage 服务集合错误 = %v", err)
	}
	if _, err := m.AddPackage(desktopID, "has space"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("AddPackage 非法规格错误 = %v", err)
	}
	if _, err := m.RemoveItem(desktopID, 99); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("RemoveItem 越界错误 = %v", err)
	}
	if _, err := m.SetPair(sysctlID, 1, "net.ipv4.ip_forward", "1"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("SetPair 重复键错误 = %v", err)
	}
	if _, err := m.SetField("config.scm#define/%system/timezone", "Mars/Olympus"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("SetField 枚举错误 = %v", err)
	}
	if _, err := m.AddService(webID, "gnu services web", "nginx) (evil", false); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("AddService 非法服务名错误 = %v", err)
	}
	if _, err := m.AddService(webID, "gnu;services web", "nginx", false); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("AddService 非法模块错误 = %v", err)
	}
}

func TestRemoveUserByVisibleIndex(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "users")
   (users (cons* (user-account (name "alice"))
                 (user-account (name "bob"))
                 %base-user-accounts))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.RemoveItem("config.scm#%system/users", 1)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `"alice"`) || strings.Contains(got, `"bob"`) || !strings.Contains(got, "%base-user-accounts") {
		t.Errorf("移除的用户不对:\n%s", got)
	}
	if _, err := m.RemoveItem("config.scm#%system/users", 2); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界错误 = %v", err)
	}
}

func TestEditRoundTrips(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.AddPackage(desktopID, "emacs")
	if err != nil {
		t.Fatal(err)
	}
	src, err := sexp.Parse(changes[0].New)
	if err != nil {
		t.Fatal(err)
	}
	define := src.Root.Define("%desktop-packages")
	_, value := define.VariableDefinition()
	packageList := unwrapList(value.Forms()[1])
	items, err := packageList.Strings()
	if err != nil {
		t.Fatal(err)
	}
	if items[len(items)-1].Value != "emacs" {
		t.Errorf("最后一项 = %q", items[len(items)-1].Value)
	}

	m = mustLoad(t, "testdata/repo")
	changes, err = m.AddPair(sysctlID, "fs.inotify.max_user_watches", "524288")
	if err != nil {
		t.Fatal(err)
	}
	src, err = sexp.Parse(changes[0].New)
	if err != nil {
		t.Fatal(err)
	}
	_, value = src.Root.Define("%sysctl").VariableDefinition()
	pairs, err := value.Pairs()
	if err != nil {
		t.Fatal(err)
	}
	if len(pairs) != 3 || pairs[2].Value.Value != "524288" {
		t.Errorf("pairs = %+v", pairs)
	}

	m = mustLoad(t, "testdata/repo")
	changes, err = m.AddChannel("(channel (name \"nonguix\") (url \"https://example.invalid\") (branch \"master\"))")
	if err != nil {
		t.Fatal(err)
	}
	src, err = sexp.Parse(changes[0].New)
	if err != nil {
		t.Fatal(err)
	}
	list := findChannelList(src.Root)
	if list == nil || len(dataNodes(list)) != 2 {
		t.Errorf("频道数不对: %v", list)
	}

	m = mustLoad(t, "testdata/repo")
	changes, err = m.AddPackage("modules/packages/guix/symbols.scm#%symbol-packages", "hello2")
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(changes[0].New), `"hello2"`) {
		t.Errorf("变量包集合不应加引号:\n%s", changes[0].New)
	}
	if !strings.Contains(string(changes[0].New), "(list hello hello2)") {
		t.Errorf("变量包集合追加不对:\n%s", changes[0].New)
	}
}

func TestAddPackageToEmptyListUsesSymbol(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %extra-packages (list))
(define %system
  (operating-system
   (host-name "empty-list")
   (packages (append %extra-packages))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddPackage("config.scm#%extra-packages", "hello")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "(define %extra-packages (list hello))") {
		t.Errorf("空的 (list) 包集合应该追加变量:\n%s", got)
	}
	if _, err := m.AddPackage("config.scm#%extra-packages", "bad spec"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("非法包规格错误 = %v", err)
	}
}

func TestAddChannelToEmptyList(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n")
	writeTestFile(t, filepath.Join(dir, "channels.scm"), "(list)\n")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddChannel("(channel (name \"nonguix\"))")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `(list (channel (name "nonguix")))`) {
		t.Errorf("空频道列表没有插入:\n%s", got)
	}
}

func TestSetFieldRoundTrips(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.SetField("modules/services/guix/ssh.scm#service/openssh-service-type/openssh-configuration/password-authentication?", "#true")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(password-authentication? #t)") {
		t.Errorf("#true 没有写回 #t:\n%s", changes[0].New)
	}

	m = mustLoad(t, "testdata/repo")
	changes, err = m.SetField("config.scm#define/%system/kernel-arguments", "quiet, splash")
	if err != nil {
		t.Fatal(err)
	}
	src, err := sexp.Parse(changes[0].New)
	if err != nil {
		t.Fatal(err)
	}
	_, system := src.Root.Define("%system").VariableDefinition()
	args := system.Find("kernel-arguments")
	items, err := fieldValue(args).Strings()
	if err != nil {
		t.Fatal(err)
	}
	if len(items) != 2 || items[0].Value != "quiet" || items[1].Value != "splash" {
		t.Errorf("kernel-arguments = %+v", items)
	}

	m = mustLoad(t, "testdata/repo")
	if _, err := m.SetField("modules/services/guix/ssh.scm#service/openssh-service-type/openssh-configuration/password-authentication?", "maybe"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("非法布尔值错误 = %v", err)
	}
}

func TestToggleMultiLineComment(t *testing.T) {
	m := mustLoad(t, "testdata/repo")
	changes, err := m.SetToggle("modules/services/guix/web.scm#toggle/nginx-service-type", true)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, ";; 说明：Nginx 暂时停用") {
		t.Errorf("说明注释不应被当作开关:\n%s", got)
	}
	if !strings.Contains(got, "(service nginx-service-type\n") {
		t.Errorf("多行服务没有取消注释:\n%s", got)
	}
	if strings.Contains(got, ";; (service nginx") {
		t.Errorf("多行服务仍然被注释:\n%s", got)
	}
}

func TestAddServiceUseModulesIndent(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu)
             (gnu services))

(define %svc-services (list))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(m.Collections) != 1 || m.Collections[0].ID != "config.scm#%svc-services" {
		t.Fatalf("collections = %+v", m.Collections)
	}
	changes, err := m.AddService("config.scm#%svc-services", "gnu services ssh", "openssh", false)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "\n             (gnu services ssh)") {
		t.Errorf("新导入没有沿用缩进:\n%s", got)
	}
	if strings.Count(got, "(gnu services)") != 1 {
		t.Errorf("导入重复:\n%s", got)
	}
}

func TestAddServiceDedupesAcrossUseModulesForms(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(use-modules (gnu services ssh))

(define %svc-services (list))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddService("config.scm#%svc-services", "gnu services ssh", "openssh", false)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if strings.Count(got, "(gnu services ssh)") != 1 {
		t.Errorf("多个 use-modules 形式之间没有去重:\n%s", got)
	}
}

func TestAddServiceDedupesModuleWithSelect(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu services ssh #:select (openssh-service-type)))

(define %svc-services (list))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddService("config.scm#%svc-services", "gnu services ssh", "openssh", false)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if strings.Count(got, "(gnu services ssh") != 1 {
		t.Errorf("#:select 导入没有去重:\n%s", got)
	}
}

func checkValidChange(t *testing.T, change Change) {
	t.Helper()
	if imbalance := sexp.Balance(change.New); len(imbalance) != 0 {
		t.Fatalf("%s 不平衡: %+v\n%s", change.File, imbalance, change.New)
	}
	if _, err := sexp.Parse(change.New); err != nil {
		t.Fatalf("%s 解析失败: %v\n%s", change.File, err, change.New)
	}
}

func checkGolden(t *testing.T, name string, got []byte) {
	t.Helper()
	path := filepath.Join("testdata", "golden", name)
	if os.Getenv("UPDATE_GOLDEN") == "1" {
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, got, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("读 golden %s: %v（可设 UPDATE_GOLDEN=1 生成）", path, err)
	}
	if !bytes.Equal(got, want) {
		t.Errorf("%s 与 golden 不同\n--- got ---\n%s\n--- want ---\n%s", path, got, want)
	}
}

func TestServiceModuleSpellingAndScope(t *testing.T) {
	for _, tc := range []struct {
		name, pre, mod, want string
		config               bool
	}{
		{"shorthand existing", "(use-service-modules ssh)", "gnu services ssh", "(use-service-modules ssh)", false},
		{"shorthand ordered", "(use-modules (gnu))\n(use-service-modules base web)", "gnu services ssh", "(use-modules (gnu))\n(use-service-modules base ssh web)", false},
		{"foreign", "(use-service-modules base)", "other services ssh", "(use-service-modules base)\n\n(use-modules (other services ssh))", false},
		{"select constructor", "(use-modules ((gnu services ssh) #:select (openssh-service-type)))", "gnu services ssh", "(use-modules ((gnu services ssh) #:select (openssh-service-type)) ((gnu services ssh) #:select (openssh-configuration)))", true},
		{"prefix", "(use-modules ((gnu services ssh) #:prefix ssh:))", "gnu services ssh", "(use-modules ((gnu services ssh) #:prefix ssh:) ((gnu services ssh) #:select (openssh-service-type)))", false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			const decl = ";; 服务\n(define %svc-services (list))\n"
			dir := t.TempDir()
			writeTestFile(t, filepath.Join(dir, "config.scm"), tc.pre+"\n\n"+decl)
			m := mustLoad(t, dir)
			changes, err := m.AddService("config.scm#%svc-services", tc.mod, "openssh", tc.config)
			if err != nil {
				t.Fatal(err)
			}
			if !strings.HasPrefix(string(changes[0].New), tc.want+"\n\n;; 服务\n(define") {
				t.Fatalf("got %s", changes[0].New)
			}
		})
	}
}

func TestGuixImportsRetainOriginalRanges(t *testing.T) {
	dir := t.TempDir()
	const src = "(use-modules ((gnu services ssh) #:select (openssh-service-type)))\n(use-service-modules web)\n(use-package-modules base)\n(use-system-modules file-systems)\n"
	writeTestFile(t, filepath.Join(dir, "config.scm"), src)
	m := mustLoad(t, dir)
	want := []string{"gnu services ssh", "gnu services web", "gnu packages base", "gnu system file-systems"}
	raw := []string{"((gnu services ssh) #:select (openssh-service-type))", "web", "base", "file-systems"}
	if len(m.Imports) != len(want) {
		t.Fatalf("imports = %v", m.Imports)
	}
	for i, imp := range m.Imports {
		if strings.Join(imp.Module, " ") != want[i] || src[imp.Start:imp.End] != raw[i] {
			t.Errorf("import %d = %+v", i, imp)
		}
	}
}

func TestImportPrecedesAnonymousConsumer(t *testing.T) {
	const src = "(operating-system (services (list (service base-service-type))))\n(use-service-modules ssh)\n"
	out, err := ensureUseModules([]byte(src), strings.Index(src, "(list"), []string{"gnu", "services", "ssh"}, []string{"openssh-service-type"})
	if err != nil || string(out) != "(use-modules (gnu services ssh))\n\n"+src {
		t.Fatalf("import order = %s, %v", out, err)
	}
}
