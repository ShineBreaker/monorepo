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

const payloadCollectionID = "config.scm#%demo-services"

// payloadRepo wraps one service entry in a services define.
func payloadRepo(entry string) string {
	return "(use-modules (gnu))\n(define %demo-services\n  (list\n   " + entry + "))\n"
}

func payloadModel(t *testing.T, source string) *Model {
	t.Helper()
	return loadEdited(t, []byte(source))
}

func payloadConfig(t *testing.T, m *Model, index int) *ServiceConfig {
	t.Helper()
	c, err := m.Collection(payloadCollectionID)
	if err != nil {
		t.Fatalf("集合 %s: %v", payloadCollectionID, err)
	}
	return c.ServiceConfig(index)
}

func TestSimpleServicePayloads(t *testing.T) {
	tests := []struct {
		name  string
		entry string
		kind  ServiceConfigKind
		check func(*testing.T, *ServiceConfig)
	}{
		{
			name:  "special file",
			entry: `(extra-special-file "/etc/qemu.conf" (plain-file "qemu" "cgroup"))`,
			kind:  ServiceSpecialFile,
			check: func(t *testing.T, cfg *ServiceConfig) {
				sf := cfg.SpecialFile
				if sf == nil || sf.Path != "/etc/qemu.conf" || sf.PathNode == nil {
					t.Fatalf("special file = %+v", sf)
				}
				if sf.Target != `(plain-file "qemu" "cgroup")` || sf.TargetNode == nil {
					t.Errorf("target = %q", sf.Target)
				}
			},
		},
		{
			name:  "special file missing target",
			entry: `(extra-special-file "/etc/qemu.conf")`,
		},
		{
			name:  "special file symbolic path",
			entry: `(extra-special-file path "target")`,
		},
		{
			name:  "udev rules with groups",
			entry: `(udev-rules-service 'android android-udev-rules #:groups '("adbusers" "plugdev"))`,
			kind:  ServiceUdevRules,
			check: func(t *testing.T, cfg *ServiceConfig) {
				u := cfg.UdevRule
				if u == nil || u.Name != "android" || u.RuleExpr != "android-udev-rules" || u.RuleNode == nil {
					t.Fatalf("udev = %+v", u)
				}
				if len(u.Groups) != 2 || u.Groups[0] != "adbusers" || u.Groups[1] != "plugdev" {
					t.Errorf("groups = %v", u.Groups)
				}
			},
		},
		{
			name:  "udev rules without groups",
			entry: `(udev-rules-service 'steam steam-devices-udev-rules)`,
			kind:  ServiceUdevRules,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if u := cfg.UdevRule; u == nil || u.Name != "steam" || len(u.Groups) != 0 {
					t.Errorf("udev = %+v", u)
				}
			},
		},
		{
			name:  "udev rules bad groups",
			entry: `(udev-rules-service 'android android-udev-rules #:groups "adbusers")`,
		},
		{
			name:  "udev rules dangling keyword",
			entry: `(udev-rules-service 'android android-udev-rules #:groups)`,
		},
		{
			name:  "guix extension quoted urls",
			entry: `(simple-service 'mirrors guix-service-type (guix-extension (substitute-urls '("https://a" "https://b"))))`,
			kind:  ServiceGuixExt,
			check: func(t *testing.T, cfg *ServiceConfig) {
				g := cfg.GuixExt
				if g == nil || g.URLList == nil || g.Node == nil {
					t.Fatalf("guix extension = %+v", g)
				}
				if len(g.SubstituteURLs) != 2 || g.SubstituteURLs[0].Value != "https://a" || g.SubstituteURLs[1].Value != "https://b" {
					t.Errorf("urls = %+v", g.SubstituteURLs)
				}
				if g.SubstituteURLs[0].Node == nil {
					t.Error("url 节点丢失")
				}
			},
		},
		{
			name:  "guix extension computed urls keep keys",
			entry: `(simple-service 'mirrors guix-service-type (guix-extension (substitute-urls %my-urls) (authorized-keys '("key-a" (local-file "key-b")))))`,
			kind:  ServiceGuixExt,
			check: func(t *testing.T, cfg *ServiceConfig) {
				g := cfg.GuixExt
				if g == nil || g.URLList != nil || len(g.SubstituteURLs) != 0 {
					t.Fatalf("计算形式不该给出可编辑列表: %+v", g)
				}
				if g.KeyList == nil || len(g.AuthorizedKeys) != 2 {
					t.Fatalf("keys = %+v", g.AuthorizedKeys)
				}
				if g.AuthorizedKeys[0].Value != "key-a" || g.AuthorizedKeys[1].Value != `(local-file "key-b")` {
					t.Errorf("key values = %q, %q", g.AuthorizedKeys[0].Value, g.AuthorizedKeys[1].Value)
				}
			},
		},
		{
			name:  "guix extension list constructor",
			entry: `(simple-service 'mirrors guix-service-type (guix-extension (substitute-urls (list "https://a")) (channels %default-channels)))`,
			kind:  ServiceGuixExt,
			check: func(t *testing.T, cfg *ServiceConfig) {
				g := cfg.GuixExt
				if g == nil || g.URLList == nil || g.URLList.Head() != "list" || g.Channels == nil {
					t.Fatalf("guix extension = %+v", g)
				}
			},
		},
		{
			name:  "guix extension through service",
			entry: `(service guix-service-type (guix-extension (channels %default-channels)))`,
			kind:  ServiceGuixExt,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if g := cfg.GuixExt; g == nil || g.Channels == nil {
					t.Fatalf("guix extension = %+v", g)
				}
			},
		},
		{
			name:  "guix extension duplicate field",
			entry: `(simple-service 'mirrors guix-service-type (guix-extension (channels %a) (channels %b)))`,
		},
		{
			name:  "guix extension nothing to model",
			entry: `(simple-service 'mirrors guix-service-type (guix-extension (build-machines %machines)))`,
		},
		{
			name:  "guix extension empty",
			entry: `(simple-service 'mirrors guix-service-type (guix-extension))`,
		},
		{
			name: "shepherd timers",
			entry: `(simple-service 'timers shepherd-root-service-type
                       (list (shepherd-timer '(fstrim) #~"0 3 * * *" #~(execl "fstrim"))
                             (shepherd-timer (list 'a 'b) "sched" "cmd"
                                             #:documentation "定时任务"
                                             #:requirement '(file-systems))))`,
			kind: ServiceShepherdTimer,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Timers) != 2 || len(cfg.Elems) != 2 {
					t.Fatalf("timers = %+v", cfg.Timers)
				}
				first := cfg.Timers[0]
				if first.Name != "fstrim" || first.Schedule != `#~"0 3 * * *"` || first.Command != `#~(execl "fstrim")` || first.Node == nil {
					t.Errorf("第一个定时任务 = %+v", first)
				}
				second := cfg.Timers[1]
				if second.Name != "a b" || second.Schedule != `"sched"` || second.Command != `"cmd"` || second.Doc != "定时任务" {
					t.Errorf("第二个定时任务 = %+v", second)
				}
			},
		},
		{
			name:  "shepherd timers mixed with service record",
			entry: `(simple-service 'root shepherd-root-service-type (list (shepherd-service (provision '(x)) (start #~(lambda () #t)))))`,
		},
		{
			name:  "shepherd timer bad provision",
			entry: `(simple-service 'timers shepherd-root-service-type (list (shepherd-timer '("x") "s" "c")))`,
		},
		{
			name:  "shepherd timer odd keyword",
			entry: `(simple-service 'timers shepherd-root-service-type (list (shepherd-timer '(x) "s" "c" #:documentation)))`,
		},
		{
			name:  "hosts with aliases",
			entry: `(simple-service 'hosts hosts-service-type (list (host "127.0.0.1" "local" '("a" "b")) (host "10.0.0.1" "other")))`,
			kind:  ServiceHosts,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Hosts) != 2 || len(cfg.Fragments) != 1 || len(cfg.Elems) != 2 {
					t.Fatalf("hosts = %+v fragments=%d", cfg.Hosts, len(cfg.Fragments))
				}
				h := cfg.Hosts[0]
				if h.IP != "127.0.0.1" || h.Canonical != "local" || len(h.Aliases) != 2 || h.Aliases[1] != "b" || h.Node == nil {
					t.Errorf("host = %+v", h)
				}
			},
		},
		{
			name:  "hosts across append",
			entry: `(simple-service 'hosts hosts-service-type (append (list (host "1.1.1.1" "a")) '((host "2.2.2.2" "b"))))`,
			kind:  ServiceHosts,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Hosts) != 2 || len(cfg.Fragments) != 2 {
					t.Fatalf("hosts = %+v fragments=%d", cfg.Hosts, len(cfg.Fragments))
				}
			},
		},
		{
			name:  "hosts with non host element",
			entry: `(simple-service 'hosts hosts-service-type (list (host "127.0.0.1" "local") (service x-service-type)))`,
		},
		{
			name:  "hosts with bad aliases",
			entry: `(simple-service 'hosts hosts-service-type (list (host "127.0.0.1" "local" 'a)))`,
		},
		{
			name:  "hosts with non string ip",
			entry: `(simple-service 'hosts hosts-service-type (list (host 127 "local")))`,
		},
		{
			name:  "profile packages",
			entry: `(simple-service 'pkgs profile-service-type (list emacs fd (specification->package "git") "ripgrep"))`,
			kind:  ServiceProfilePkgs,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Items) != 4 || len(cfg.Elems) != 4 || len(cfg.Fragments) != 1 {
					t.Fatalf("items = %+v", cfg.Items)
				}
				want := []string{"emacs", "fd", "git", "ripgrep"}
				for i, w := range want {
					if cfg.Items[i].Value != w || cfg.Items[i].Node == nil {
						t.Errorf("item %d = %+v, want %s", i, cfg.Items[i], w)
					}
				}
			},
		},
		{
			name:  "home profile quoted",
			entry: `(simple-service 'pkgs home-profile-service-type '(emacs fd))`,
			kind:  ServiceProfilePkgs,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Items) != 2 || cfg.Items[1].Value != "fd" {
					t.Errorf("items = %+v", cfg.Items)
				}
			},
		},
		{
			name:  "profile packages with specifications",
			entry: `(simple-service 'pkgs udev-service-type (append (list emacs) (specifications->packages '("a" "b"))))`,
			kind:  ServiceProfilePkgs,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Items) != 3 || cfg.Items[0].Value != "emacs" || cfg.Items[2].Value != "b" {
					t.Errorf("items = %+v", cfg.Items)
				}
			},
		},
		{
			name:  "profile packages across append",
			entry: `(simple-service 'pkgs profile-service-type (append (list emacs) '("fd")))`,
			kind:  ServiceProfilePkgs,
			check: func(t *testing.T, cfg *ServiceConfig) {
				if len(cfg.Items) != 2 || len(cfg.Fragments) != 2 {
					t.Errorf("items = %+v fragments=%d", cfg.Items, len(cfg.Fragments))
				}
			},
		},
		{
			name:  "profile packages with service element",
			entry: `(simple-service 'pkgs profile-service-type (list (service x-service-type)))`,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := payloadModel(t, payloadRepo(test.entry))
			cfg := payloadConfig(t, m, 0)
			if test.kind == "" {
				if cfg != nil {
					t.Fatalf("畸形载荷不该被解析: %+v", cfg)
				}
				return
			}
			if cfg == nil {
				t.Fatal("载荷没有被解析")
			}
			if cfg.Kind != test.kind {
				t.Fatalf("kind = %s, want %s", cfg.Kind, test.kind)
			}
			if test.check != nil {
				test.check(t, cfg)
			}
		})
	}
}

const payloadEditSource = `(use-modules (gnu))
(define %demo-services
  (list
   (simple-service 'hosts hosts-service-type
                   (list (host "127.0.0.1" "local")
                         (host "10.0.0.1" "other")))
   (simple-service 'mirrors guix-service-type
                   (guix-extension (substitute-urls '("https://a"))
                                   (authorized-keys '("key-a"))))
   (extra-special-file "/etc/demo.conf" (plain-file "demo" "x"))))
`

func TestSimpleServicePayloadEdits(t *testing.T) {
	m := payloadModel(t, payloadEditSource)

	changes, err := m.AddServiceHost(payloadCollectionID, 0, "192.168.1.1", "router", []string{"gw", "dns"})
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `(host "192.168.1.1" "router" '("gw" "dns"))`) {
		t.Errorf("主机没有插入:\n%s", got)
	}
	if !strings.Contains(got, `(host "127.0.0.1" "local")`) {
		t.Errorf("旧主机被改动:\n%s", got)
	}
	after := loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 0); cfg == nil || len(cfg.Hosts) != 3 || cfg.Hosts[2].Canonical != "router" {
		t.Errorf("回读 hosts = %+v", cfg)
	}

	m = payloadModel(t, payloadEditSource)
	changes, err = m.RemoveServiceHost(payloadCollectionID, 0, 1)
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if strings.Contains(got, `"other"`) {
		t.Errorf("主机没有移除:\n%s", got)
	}
	if !strings.Contains(got, `"local"`) {
		t.Errorf("移除了错误的主机:\n%s", got)
	}
	after = loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 0); cfg == nil || len(cfg.Hosts) != 1 || cfg.Hosts[0].Canonical != "local" {
		t.Errorf("回读 hosts = %+v", cfg)
	}

	m = payloadModel(t, payloadEditSource)
	changes, err = m.AddGuixSubstituteURL(payloadCollectionID, 1, "https://b")
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if !strings.Contains(got, `(substitute-urls '("https://a" "https://b"))`) {
		t.Errorf("镜像源没有插入:\n%s", got)
	}
	after = loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 1); cfg == nil || cfg.GuixExt == nil || len(cfg.GuixExt.SubstituteURLs) != 2 {
		t.Errorf("回读镜像源 = %+v", cfg)
	}

	m = payloadModel(t, payloadEditSource)
	changes, err = m.RemoveGuixSubstituteURL(payloadCollectionID, 1, 0)
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if strings.Contains(got, `"https://a"`) {
		t.Errorf("镜像源没有移除:\n%s", got)
	}
	if !strings.Contains(got, `"key-a"`) {
		t.Errorf("移除了相邻的键:\n%s", got)
	}
	after = loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 1); cfg == nil || cfg.GuixExt == nil || len(cfg.GuixExt.SubstituteURLs) != 0 || cfg.GuixExt.URLList == nil {
		t.Errorf("回读镜像源 = %+v", cfg)
	}

	m = payloadModel(t, payloadEditSource)
	changes, err = m.SetSpecialFilePath(payloadCollectionID, 2, "/etc/other.conf")
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if !strings.Contains(got, `(extra-special-file "/etc/other.conf"`) {
		t.Errorf("路径没有改写:\n%s", got)
	}
	if !strings.Contains(got, `(plain-file "demo" "x")`) {
		t.Errorf("目标被改动:\n%s", got)
	}
	after = loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 2); cfg == nil || cfg.SpecialFile == nil || cfg.SpecialFile.Path != "/etc/other.conf" {
		t.Errorf("回读 special file = %+v", cfg)
	}
}

func TestSimpleServicePayloadEditErrors(t *testing.T) {
	m := payloadModel(t, payloadEditSource)

	if _, err := m.AddServiceHost(payloadCollectionID, 0, "", "x", nil); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("空地址 err = %v", err)
	}
	if _, err := m.AddServiceHost(payloadCollectionID, 0, "1.2.3.4", "x\ny", nil); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("换行主机名 err = %v", err)
	}
	if _, err := m.AddServiceHost(payloadCollectionID, 1, "1.2.3.4", "x", nil); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("错误条目 err = %v", err)
	}
	if _, err := m.RemoveServiceHost(payloadCollectionID, 0, 9); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界主机 err = %v", err)
	}
	if _, err := m.AddGuixSubstituteURL(payloadCollectionID, 0, "https://x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("错误条目 err = %v", err)
	}
	if _, err := m.AddGuixSubstituteURL(payloadCollectionID, 1, ""); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("空地址 err = %v", err)
	}
	if _, err := m.RemoveGuixSubstituteURL(payloadCollectionID, 1, 9); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界镜像源 err = %v", err)
	}
	if _, err := m.SetSpecialFilePath(payloadCollectionID, 0, "/etc/x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("错误条目 err = %v", err)
	}
	if _, err := m.SetSpecialFilePath(payloadCollectionID, 2, ""); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("空路径 err = %v", err)
	}

	computed := payloadModel(t, payloadRepo(`(simple-service 'mirrors guix-service-type (guix-extension (substitute-urls %urls) (authorized-keys '("k"))))`))
	if _, err := computed.AddGuixSubstituteURL(payloadCollectionID, 0, "https://x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("计算形式追加 err = %v", err)
	}
	if _, err := computed.RemoveGuixSubstituteURL(payloadCollectionID, 0, 0); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("计算形式移除 err = %v", err)
	}
}

func TestProfilePackagesStandaloneAndAddString(t *testing.T) {
	src := payloadRepo(`
        (simple-service 'tools home-profile-service-type
                        (specifications->packages '("ripgrep")))
        (simple-service 'backlight udev-service-type
                        (list ddcutil light))`)
	m := payloadModel(t, src)
	cfg0 := payloadConfig(t, m, 0)
	if cfg0 == nil || cfg0.Kind != ServiceProfilePkgs {
		t.Fatalf("entry 0 kind = %+v, want ServiceProfilePkgs", cfg0)
	}
	changes, err := m.AddServiceConfigString(payloadCollectionID, 0, "fd")
	if err != nil {
		t.Fatalf("AddServiceConfigString specs: %v", err)
	}
	if !strings.Contains(string(changes[0].New), `"fd"`) {
		t.Errorf("expected quoted string in specifications->packages:\n%s", string(changes[0].New))
	}
	after := loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 0); cfg == nil || len(cfg.Items) != 2 || cfg.Items[1].Value != "fd" {
		t.Errorf("round-trip specs profile pkgs = %+v", cfg)
	}

	cfg1 := payloadConfig(t, m, 1)
	if cfg1 == nil || cfg1.Kind != ServiceProfilePkgs {
		t.Fatalf("entry 1 kind = %+v, want ServiceProfilePkgs", cfg1)
	}
	changes, err = m.AddServiceConfigString(payloadCollectionID, 1, "brightnessctl")
	if err != nil {
		t.Fatalf("AddServiceConfigString symbols: %v", err)
	}
	if !strings.Contains(string(changes[0].New), `(list ddcutil light brightnessctl)`) {
		t.Errorf("expected bare symbol in symbol list:\n%s", string(changes[0].New))
	}
	after = loadEdited(t, changes[0].New)
	if cfg := payloadConfig(t, after, 1); cfg == nil || len(cfg.Items) != 3 || cfg.Items[2].Value != "brightnessctl" {
		t.Errorf("round-trip symbol profile pkgs = %+v", cfg)
	}
}
