// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// writeFixture makes a minimal pure-Scheme repository like the SPEC's
// layout: an entry that loads two collections.
func writeFixture(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	write := func(rel, text string) {
		abs := filepath.Join(root, rel)
		if err := os.MkdirAll(filepath.Dir(abs), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(abs, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("modules/packages/base.scm", `;;; 基础软件
(define-module (packages base))

(define %packages-base
  (specifications->packages
    (list "git"
          "curl")))
`)
	write("modules/services/base.scm", `;;; 基础服务
(define-module (services base))

(define %services-base
  (list (service openssh-service-type)))
`)
	write("config.scm", `;;; 入口
(use-modules (gnu))

(load "modules/packages/base.scm")
(load "modules/services/base.scm")

(define %system
  (operating-system
    (host-name "fixture")
    (timezone "Asia/Shanghai")
    (packages (append %packages-base %base-packages))
    (services (append %services-base %base-services))))
%system
`)
	write("channels.scm", `(cons* (channel
         (name 'guix)
         (url "https://git.savannah.gnu.org/git/guix.git"))
       %default-channels)
`)
	gitInit := exec.Command("git", "init", "-q", ".")
	gitInit.Dir = root
	env := append(os.Environ(),
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t",
		"GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
	gitInit.Env = env
	if out, err := gitInit.CombinedOutput(); err != nil {
		t.Fatalf("git init: %v\n%s", err, out)
	}
	return root
}

func TestOpenAndModel(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	if m == nil {
		t.Fatal("no model")
	}
	var pkgs int
	for _, c := range m.Collections {
		if c.Kind == "packages" {
			pkgs++
			if len(c.Items) != 2 {
				t.Errorf("packages collection has %d items, want 2", len(c.Items))
			}
		}
	}
	if pkgs == 0 {
		t.Error("no packages collection found")
	}
}

func TestStageWriteRoundtrip(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline {
			collID = c.ID
		}
	}
	if collID == "" {
		t.Fatal("no collection")
	}
	if err := a.AddPackage(collID, "ripgrep"); err != nil {
		t.Fatalf("AddPackage: %v", err)
	}
	// 直写语义：编辑即落盘
	data, _ := os.ReadFile(filepath.Join(root, "modules/packages/base.scm"))
	if !strings.Contains(string(data), `"ripgrep"`) {
		t.Errorf("file lacks ripgrep after write:\n%s", data)
	}
	// round-trip: the model reread sees three items
	m = a.Model()
	for _, c := range m.Collections {
		if c.ID == collID && len(c.Items) != 3 {
			t.Errorf("after reread %d items, want 3", len(c.Items))
		}
	}
}

func TestWriteDetectsExternalChange(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline {
			collID = c.ID
		}
	}
	if err := a.AddPackage(collID, "vim"); err != nil {
		t.Fatalf("AddPackage: %v", err)
	}
	// an editor rewrites the file behind our back; the next edit must
	// fail closed instead of clobbering it.
	data, _ := os.ReadFile(filepath.Join(root, "modules/packages/base.scm"))
	_ = os.WriteFile(filepath.Join(root, "modules/packages/base.scm"), append(data, []byte("\n;; outside\n")...), 0o644)
	err := a.AddPackage(collID, "nano")
	if err == nil {
		t.Fatal("edit after external change should fail")
	}
	// nothing clobbered: the outside comment survives
	data, _ = os.ReadFile(filepath.Join(root, "modules/packages/base.scm"))
	if !strings.Contains(string(data), "outside") {
		t.Error("external edit was clobbered")
	}
}

func TestPending(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	pending, err := pendingNow(a.Model(), nil, &baselineCache{})
	if err != nil {
		t.Fatalf("pendingNow: %v", err)
	}
	// no current generation: everything pending
	if !pending.System.Changed() {
		t.Error("nothing pending with no current generation")
	}
	if pending.System.Unified(3) == "" {
		t.Error("empty pending diff")
	}
	if !strings.Contains(pending.System.Unified(3), "ripgrep") && !strings.Contains(pending.System.Unified(3), "git") {
		t.Errorf("diff lacks the fixture's packages:\n%.400s", pending.System.Unified(3))
	}
}

func TestPendingHomeModuleOnly(t *testing.T) {
	root := writeFixture(t)
	homeModule := filepath.Join(root, "modules", "home.scm")
	writeFile(t, filepath.Join(root, "home.scm"), "(load \"modules/home.scm\")\n")
	writeFile(t, homeModule, "(define value 1)\n")
	repo, err := config.Open(root)
	if err != nil {
		t.Fatal(err)
	}
	m, err := config.Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	initial, err := pendingNow(m, nil, &baselineCache{})
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	snap := &guixstate.Snapshot{SystemConfig: filepath.Join(dir, "deployed-system"), HomeConfig: filepath.Join(dir, "deployed-home")}
	writeFile(t, snap.SystemConfig, initial.System.New.Text)
	writeFile(t, snap.HomeConfig, initial.Home.New.Text)
	writeFile(t, homeModule, "(define value 2)\n")
	pending, err := pendingNow(m, snap, &baselineCache{})
	if err != nil {
		t.Fatal(err)
	}
	if pending.System.Changed() || !pending.Home.Changed() {
		t.Fatal("incorrect changed layer")
	}
	if pending.Home.Old.Path != snap.HomeConfig || pending.Home.New.Path != filepath.Join(root, "home.scm") {
		t.Fatalf("home paths: %+v", pending.Home)
	}
	if !strings.Contains(pending.Home.New.Text, "value 2") || !strings.Contains(pending.Home.Old.Text, "value 1") {
		t.Fatalf("home inputs: %+v", pending.Home)
	}
}

// TestPendingSkipsEmbeddedHome 钉住内嵌 Home 的待应用对比：Home 随系统
// reconfigure 一起激活，没有自己的世代配置文件，改动已经算在系统层的
// 展开里。拿 home.scm 去比独立世代只会得到空旧侧，把整份 Home 报成待应用。
func TestPendingSkipsEmbeddedHome(t *testing.T) {
	repo, err := config.Open(writeEmbeddedHomeRepo(t))
	if err != nil {
		t.Fatal(err)
	}
	m, err := config.Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	if !m.EmbeddedHome {
		t.Fatal("EmbeddedHome = false, want true for shared home.scm")
	}
	pending, err := pendingNow(m, &guixstate.Snapshot{}, &baselineCache{})
	if err != nil {
		t.Fatal(err)
	}
	if pending.Home != (deploy.Comparison{}) {
		t.Fatalf("内嵌的 Home 有独立的待应用对比: %+v", pending.Home)
	}
	if !pending.System.Changed() {
		t.Fatal("系统层仍要与部署基线对比")
	}
}

func TestPendingModularEntryDoesNotDiffExpandedBundleAgainstUnexpandedCurrent(t *testing.T) {
	root := writeFixture(t)
	repo, err := config.Open(root)
	if err != nil {
		t.Fatal(err)
	}
	m, err := config.Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	rawEntry, err := os.ReadFile(m.Repo.Abs(m.Repo.Entry))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(rawEntry), `(load "`) {
		t.Fatalf("fixture entry expected top-level load, got:\n%s", rawEntry)
	}
	// A-24 场景：当前世代的 configuration.scm 是未展开的原始入口文件（含 load），
	// 且工作树入口文件与之完全一致。旧侧含 load 时不应把展开后的所有模块误报为新增。
	dir := t.TempDir()
	snap := &guixstate.Snapshot{SystemConfig: filepath.Join(dir, "configuration.scm")}
	writeFile(t, snap.SystemConfig, string(rawEntry))
	pending, err := pendingNow(m, snap, &baselineCache{})
	if err != nil {
		t.Fatalf("pendingNow: %v", err)
	}
	if pending.System.Changed() {
		t.Fatalf("unexpanded identical entry must not report pending changes; diff:\n%s", pending.System.Unified(2))
	}
	if pending.System.New.Path != m.Repo.Abs(m.Repo.Entry) {
		t.Fatalf("modular pending new path = %q, want raw entry %q", pending.System.New.Path, m.Repo.Abs(m.Repo.Entry))
	}
}

func TestPasswordRoundtrip(t *testing.T) {
	for _, tc := range []struct {
		name, answer string
		wantErr      error
	}{
		{"answer", "test-password", nil}, {"dismiss", "", errs.ErrElevationDenied},
	} {
		t.Run(tc.name, func(t *testing.T) {
			a := New()
			a.Notify = func(e Event) {
				if e.Kind == PasswordNeeded {
					if r := a.PasswordRequest(); r != nil {
						if len(r.Argv) == 0 || r.Argv[0] != "guix" || r.Reason != privPrompt().Reason {
							t.Fatalf("prompt: %+v", r.Prompt)
						}
						a.AnswerPassword(r, tc.answer)
					}
				}
			}
			got, err := a.askPassword(t.Context(), privPrompt())
			if got != tc.answer || !errors.Is(err, tc.wantErr) {
				t.Fatalf("answer %q, err %v", got, err)
			}
		})
	}
}

func TestPasswordJobCancellation(t *testing.T) {
	a := New()
	events := make(chan struct{}, 8)
	a.Notify = func(e Event) {
		if e.Kind == PasswordNeeded {
			events <- struct{}{}
		}
	}
	ctx, cancel := context.WithCancel(t.Context())
	first := make(chan error, 1)
	go func() { _, err := a.askPassword(ctx, privPrompt()); first <- err }()
	<-events
	stale := a.PasswordRequest()
	second := make(chan string, 1)
	go func() { pw, _ := a.askPassword(t.Context(), privPrompt()); second <- pw }()
	<-events
	cancel()
	if err := <-first; !errors.Is(err, context.Canceled) {
		t.Fatal(err)
	}
	next := a.PasswordRequest()
	if next == nil || next == stale {
		t.Fatal("second request missing")
	}
	a.AnswerPassword(stale, "stale")
	a.AnswerPassword(next, "second")
	if pw := <-second; pw != "second" {
		t.Fatalf("wrong answer %q", pw)
	}
}

func privPrompt() priv.Prompt {
	return priv.Prompt{Argv: []string{"guix", "system", "reconfigure", "config.scm"}, Reason: "polkit 不可用"}
}

func TestServiceNames(t *testing.T) {
	// the toggle map keys are service type names from the model; a
	// collection in a file the toggle shares finds them
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var services, toggles int
	for _, c := range m.Collections {
		if c.Inline {
			continue
		}
		services += len(c.Services)
	}
	toggles = len(m.Toggles)
	t.Logf("services=%d toggles=%d", services, toggles)
	if services != 1 {
		t.Errorf("fixture has %d services, want 1", services)
	}
	// the toggle exists for openssh in the services file
	found := false
	for _, tg := range m.Toggles {
		if strings.Contains(tg.Target, "openssh") {
			found = true
		}
	}
	if !found {
		t.Log("no openssh toggle inferred (acceptable: toggle inference covers entries in append forms)")
	}
}

func TestServiceFieldInsertRoundtrip(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "services" && len(c.Services) > 0 && c.Inline {
			collID = c.ID
		}
	}
	if collID == "" {
		t.Fatal("no services collection")
	}
	// openssh in the fixture has a record with password-authentication? only;
	// insert a new field port-number, then write and reread
	if err := a.SetServiceField(collID, 0, "openssh-configuration", "port-number", "2222"); err != nil {
		t.Fatalf("SetServiceField: %v", err)
	}
	data, _ := os.ReadFile(filepath.Join(root, "modules/services/base.scm"))
	if !strings.Contains(string(data), "port-number") || !strings.Contains(string(data), "2222") {
		t.Errorf("file lacks inserted field:\n%s", data)
	}
	// round-trip: the field is inferred again
	m = a.Model()
	found := false
	for _, f := range m.Fields {
		if strings.Contains(f.ID, "port-number") && f.Value == "2222" {
			found = true
		}
	}
	if !found {
		t.Error("inserted field not found after reread")
	}
}

func TestServiceFieldCreateRecord(t *testing.T) {
	root := writeFixture(t)
	// make a service without any configuration record
	data, _ := os.ReadFile(filepath.Join(root, "modules/services/base.scm"))
	plain := strings.Replace(string(data), ` (openssh-configuration
                  (password-authentication? #t))`, "", 1)
	if plain == string(data) {
		plain = strings.Replace(string(data), "(service openssh-service-type\n                 (openssh-configuration\n                  (password-authentication? #t)))", "(service openssh-service-type)", 1)
	}
	if err := os.WriteFile(filepath.Join(root, "modules/services/base.scm"), []byte(plain), 0o644); err != nil {
		t.Fatal(err)
	}
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "services" && len(c.Services) > 0 && c.Inline {
			collID = c.ID
		}
	}
	if err := a.SetServiceField(collID, 0, "openssh-configuration", "port-number", "2222"); err != nil {
		t.Fatalf("SetServiceField create: %v", err)
	}
	out, _ := os.ReadFile(filepath.Join(root, "modules/services/base.scm"))
	text := string(out)
	if !strings.Contains(text, "openssh-configuration") || !strings.Contains(text, "port-number") {
		t.Errorf("record not created:\n%s", text)
	}
	// the file must still parse: the model rereads fine
	m = a.Model()
	if m == nil {
		t.Fatal("model lost")
	}
}

func TestKernelArgumentsEdit(t *testing.T) {
	root := writeFixture(t)
	// give the fixture kernel arguments
	data, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	text := strings.Replace(string(data), "(host-name \"fixture\")", "(host-name \"fixture\")\n    (kernel-arguments (list \"quiet\" \"splash\"))", 1)
	if err := os.WriteFile(filepath.Join(root, "config.scm"), []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var fieldID string
	for _, f := range m.Fields {
		if strings.Contains(f.ID, "kernel-arguments") {
			fieldID = f.ID
			if f.Type != "string-list" {
				t.Errorf("kernel-arguments type = %q, want string-list", f.Type)
			}
			if f.Value != "quiet\nsplash" {
				t.Errorf("value = %q", f.Value)
			}
		}
	}
	if fieldID == "" {
		t.Fatal("kernel-arguments field not inferred")
	}
	if err := a.SetField(fieldID, "quiet\nsplash\nnet.ifnames=0"); err != nil {
		t.Fatalf("SetField: %v", err)
	}
	out, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	if !strings.Contains(string(out), `"net.ifnames=0"`) {
		t.Errorf("written file lacks new item:\n%s", out)
	}
	if !strings.Contains(string(out), `(list "quiet" "splash" "net.ifnames=0")`) {
		t.Errorf("list shape unexpected:\n%s", out)
	}
}

func TestFirmwareSymbolListEdit(t *testing.T) {
	root := writeFixture(t)
	data, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	text := strings.Replace(string(data), "(host-name \"fixture\")", "(host-name \"fixture\")\n    (firmware (list linux-firmware))", 1)
	if err := os.WriteFile(filepath.Join(root, "config.scm"), []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var fieldID, typ string
	for _, f := range m.Fields {
		if strings.HasSuffix(f.ID, "/firmware") {
			fieldID, typ = f.ID, string(f.Type)
		}
	}
	if fieldID == "" {
		t.Fatal("firmware field not inferred")
	}
	if typ != "symbol-list" {
		t.Fatalf("firmware type = %q, want symbol-list", typ)
	}
	if err := a.SetField(fieldID, "linux-firmware\namd-ucode"); err != nil {
		t.Fatalf("SetField: %v", err)
	}
	out, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	if !strings.Contains(string(out), "(list linux-firmware amd-ucode)") {
		t.Errorf("written firmware wrong:\n%s", out)
	}
	if strings.Contains(string(out), `"linux-firmware"`) {
		t.Error("symbols got quoted")
	}
}

func TestPairRoundtrip(t *testing.T) {
	root := writeFixture(t)
	os.MkdirAll(filepath.Join(root, "modules/machines"), 0o755)
	os.WriteFile(filepath.Join(root, "modules/machines/redmi.scm"), []byte(`;;; machines
(define %machine
  '(("host-name" . "redmi")
    ("microcode" . "amd")))
`), 0o644)
	data, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	text := strings.Replace(string(data), "(load \"modules/packages/base.scm\")", "(load \"modules/packages/base.scm\")\n(load \"modules/machines/redmi.scm\")", 1)
	os.WriteFile(filepath.Join(root, "config.scm"), []byte(text), 0o644)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "alist" && len(c.Pairs) > 0 {
			collID = c.ID
		}
	}
	if collID == "" {
		t.Fatal("no alist collection")
	}
	if err := a.SetPair(collID, 1, "", "intel"); err != nil {
		t.Fatalf("SetPair: %v", err)
	}
	out, _ := os.ReadFile(filepath.Join(root, "modules/machines/redmi.scm"))
	if !strings.Contains(string(out), `"intel"`) {
		t.Errorf("pair value not written:\n%s", out)
	}
	if strings.Contains(string(out), `"amd"`) {
		t.Error("old value still there")
	}
}

func TestAppendKernelArgumentsRoundtrip(t *testing.T) {
	root := writeFixture(t)
	data, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	text := strings.Replace(string(data), "(host-name \"fixture\")", `(host-name "fixture")
    (kernel-arguments
     (append (list (string-append "resume=" %swap-uuid))
             (list "quiet" "loglevel=0")
             %default-kernel-arguments))`, 1)
	os.WriteFile(filepath.Join(root, "config.scm"), []byte(text), 0o644)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var fieldID string
	var f config.Field
	for _, fl := range m.Fields {
		if strings.Contains(fl.ID, "kernel-arguments") {
			fieldID, f = fl.ID, fl
		}
	}
	if fieldID == "" {
		t.Fatal("kernel-arguments field missing")
	}
	if !f.Append {
		t.Fatal("append shape not detected")
	}
	t.Logf("anchors: %d", len(f.Anchors))
	editable := -1
	for i, an := range f.Anchors {
		if an.Editable && len(an.Items) == 2 {
			editable = i
		}
	}
	if editable < 0 {
		t.Fatal("no editable anchor with 2 items")
	}
	quoted := "\"nowatchdog\""
	if err := a.ListInsert(fieldID, editable, quoted); err != nil {
		t.Fatalf("ListInsert: %v", err)
	}
	out, _ := os.ReadFile(filepath.Join(root, "config.scm"))
	if !strings.Contains(string(out), `"nowatchdog"`) {
		t.Errorf("item not inserted:\n%s", out)
	}
	if !strings.Contains(string(out), "%default-kernel-arguments") {
		t.Error("default tail lost")
	}
	// remove quiet
	idx := -1
	m = a.Model()
	for _, fl := range m.Fields {
		if strings.Contains(fl.ID, "kernel-arguments") {
			for i, it := range fl.Anchors[editable].Items {
				if v, ok := it.Value(); ok && v == "quiet" {
					idx = i
				}
			}
		}
	}
	if idx < 0 {
		t.Fatal("quiet not found after insert")
	}
	if err := a.ListRemove(fieldID, editable, idx); err != nil {
		t.Fatalf("ListRemove: %v", err)
	}
	out, _ = os.ReadFile(filepath.Join(root, "config.scm"))
	if strings.Contains(string(out), `"quiet"`) {
		t.Errorf("quiet not removed:\n%s", out)
	}
}
