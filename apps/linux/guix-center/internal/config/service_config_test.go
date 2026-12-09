// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"errors"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const listConfigRepo = "testdata/list-config"

const listConfigID = "modules/services/env.scm#%env-services"

// TestServiceConfigParsed reads the two append fragments of the environment
// variables service, the string-list service, and the unreadable gexp one.
func TestServiceConfigParsed(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	c, err := m.Collection(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	if len(c.Services) != 3 {
		t.Fatalf("services = %d, want 3", len(c.Services))
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || cfg.Kind != ServicePairs {
		t.Fatalf("环境变量配置 = %+v, want pairs", cfg)
	}
	want := []struct {
		key   string
		value string
		kind  sexp.Kind
	}{
		{"ANDROID_HOME", "$HOME/Programs/Android/SDK", sexp.String},
		{"BROWSER", "zen", sexp.String},
		{"EDITOR", "neomacsclient", sexp.String},
		{"QT_PLUGIN_PATH", `,(string-append "$HOME/a:" "$HOME/b")`, sexp.Quote},
		{"HISTFILE", "$XDG_STATE_HOME/bash_history", sexp.String},
	}
	if len(cfg.Pairs) != len(want) {
		t.Fatalf("pairs = %d, want %d", len(cfg.Pairs), len(want))
	}
	for i, w := range want {
		p := cfg.Pairs[i]
		if p.Key.Value != w.key || p.Value.Value != w.value || p.Value.Node.Kind != w.kind {
			t.Errorf("pair %d = %q -> %q (%v), want %q -> %q (%v)", i, p.Key.Value, p.Value.Value, p.Value.Node.Kind, w.key, w.value, w.kind)
		}
	}

	stringsCfg := c.ServiceConfig(1)
	if stringsCfg == nil || stringsCfg.Kind != ServiceStrings {
		t.Fatalf("字符串列表配置 = %+v, want strings", stringsCfg)
	}
	if len(stringsCfg.Items) != 2 || stringsCfg.Items[0].Value != "export A=1" || stringsCfg.Items[1].Value != "export B=2" {
		t.Errorf("items = %+v", stringsCfg.Items)
	}

	if c.ServiceConfig(2) != nil {
		t.Errorf("gexp 配置不该被解析: %+v", c.ServiceConfig(2))
	}
	source, err := m.ServiceConfigSource(listConfigID, 2)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(source, "#~(begin") {
		t.Errorf("gexp 原文 = %q", source)
	}
}

// TestServiceConfigEdits pins the byte path: a pair of the second fragment
// edits that fragment only, and a string-list item stays quoted.
func TestServiceConfigEdits(t *testing.T) {
	m := mustLoad(t, listConfigRepo)

	changes, err := m.SetServiceConfigPair(listConfigID, 0, 1, "", "firefox")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `("BROWSER" . "firefox")`) {
		t.Errorf("第一个分片没有改到:\n%s", got)
	}
	if !strings.Contains(got, `("QT_PLUGIN_PATH" . ,(string-append`) {
		t.Errorf("第二个分片被改动:\n%s", got)
	}

	changes, err = m.SetServiceConfigPair(listConfigID, 0, 4, "", "$HOME/bash_history")
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if !strings.Contains(got, `("HISTFILE" . "$HOME/bash_history")`) {
		t.Errorf("第二个分片没有改到:\n%s", got)
	}
	if !strings.Contains(got, `("ANDROID_HOME" . "$HOME/Programs/Android/SDK")`) {
		t.Errorf("第一个分片被改动:\n%s", got)
	}

	changes, err = m.SetServiceConfigString(listConfigID, 1, 1, "export B=3")
	if err != nil {
		t.Fatal(err)
	}
	got = string(changes[0].New)
	if !strings.Contains(got, `(append '("export A=1" "export B=3"))`) {
		t.Errorf("字符串列表没有改到:\n%s", got)
	}
}

// TestServiceConfigRoundTrip reloads after the edit and reads the values back.
func TestServiceConfigRoundTrip(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	changes, err := m.SetServiceConfigPair(listConfigID, 0, 4, "", "$HOME/bash_history")
	if err != nil {
		t.Fatal(err)
	}
	after := loadAfterChanges(t, listConfigRepo, changes)
	c, err := after.Collection(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || len(cfg.Pairs) != 5 {
		t.Fatalf("回读配置 = %+v", cfg)
	}
	if cfg.Pairs[4].Value.Value != "$HOME/bash_history" {
		t.Errorf("回读 HISTFILE = %q", cfg.Pairs[4].Value.Value)
	}

	changes, err = m.SetServiceConfigString(listConfigID, 1, 0, "export A=9")
	if err != nil {
		t.Fatal(err)
	}
	after = loadAfterChanges(t, listConfigRepo, changes)
	c, err = after.Collection(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	if cfg := c.ServiceConfig(1); cfg == nil || cfg.Items[0].Value != "export A=9" {
		t.Errorf("回读字符串项 = %+v", cfg)
	}
}

// TestServiceConfigRejects keeps the type and shape discipline: a computed
// value is read-only, kinds do not mix, and a duplicate key in another
// fragment is refused.
func TestServiceConfigRejects(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	if _, err := m.SetServiceConfigPair(listConfigID, 0, 3, "", "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("计算值错误 = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.SetServiceConfigPair(listConfigID, 0, 0, "BROWSER", "x"); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("跨分片重复键错误 = %v, want ErrValidation", err)
	}
	if _, err := m.SetServiceConfigPair(listConfigID, 0, 9, "", "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界 pair 错误 = %v, want ErrNotFound", err)
	}
	if _, err := m.SetServiceConfigPair(listConfigID, 9, 0, "", "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界 service 错误 = %v, want ErrNotFound", err)
	}
	if _, err := m.SetServiceConfigString(listConfigID, 0, 0, "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("对键值表按字符串项编辑错误 = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.SetServiceConfigPair(listConfigID, 1, 0, "", "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("对字符串列表按键值对编辑错误 = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.SetServiceConfigPair(listConfigID, 2, 0, "", "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("不可解析配置错误 = %v, want ErrUnsupportedShape", err)
	}
}

// TestReplaceSnippetRoundTrip replaces a whole define, doc comment included,
// and the reloaded model reads the new pair value.
func TestReplaceSnippetRoundTrip(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	source, err := m.SourceSnippet(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(source, ";;; 列表形配置的服务。") {
		t.Fatalf("片段没有吸收文档注释:\n%s", source)
	}
	edited := strings.Replace(source, ";;; 列表形配置的服务。", ";;; 重写过的服务。", 1)
	edited = strings.Replace(edited, `("BROWSER" . "zen")`, `("BROWSER" . "firefox")`, 1)
	changes, err := m.ReplaceSnippet(listConfigID, edited)
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, ";;; 重写过的服务。") || !strings.Contains(got, `("BROWSER" . "firefox")`) {
		t.Errorf("替换没有落盘:\n%s", got)
	}
	after := loadAfterChanges(t, listConfigRepo, changes)
	c, err := after.Collection(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || cfg.Pairs[1].Value.Value != "firefox" {
		t.Errorf("回读 BROWSER = %+v", cfg)
	}
}

// TestReplaceSnippetValidation refuses unbalanced text, several forms and a
// renamed define before any change exists.
func TestReplaceSnippetValidation(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	source, err := m.SourceSnippet(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		text string
	}{
		{name: "unbalanced", text: source + "("},
		{name: "two forms", text: source + source},
		{name: "renamed", text: strings.Replace(source, "define %env-services", "define %other-services", 1)},
		{name: "not a define", text: "(use-modules (gnu))"},
		{name: "vector data", text: "#(define %env-services (list))"},
		{name: "procedure", text: "(define (%env-services) (list))"},
		{name: "no value", text: "(define %env-services)"},
		{name: "multiple values", text: "(define %env-services (list) 3)"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, err := m.ReplaceSnippet(listConfigID, test.text); !errors.Is(err, errs.ErrValidation) {
				t.Errorf("ReplaceSnippet = %v, want ErrValidation", err)
			}
		})
	}
	if _, err := m.ReplaceSnippet("modules/services/env.scm#%env-services/unknown", source); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未知集合错误 = %v, want ErrNotFound", err)
	}
}

// TestServicePairsAddRenameRemove pins the alist byte path: the new entry
// lands in the last fragment with the syntax of the entries already there,
// a key edit works on it, and removal drops only it.
func TestServicePairsAddRenameRemove(t *testing.T) {
	dir := copyConfigRepo(t, listConfigRepo)
	m := mustLoad(t, dir)

	changes, err := m.AddServiceConfigPair(listConfigID, 0)
	if err != nil {
		t.Fatalf("add: %v", err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `("" . "")`) {
		t.Errorf("骨架不是点对:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	c, err := m.Collection(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || len(cfg.Pairs) != 6 || cfg.Pairs[5].Key.Value != "" {
		t.Fatalf("回读 pairs = %+v", cfg)
	}
	if len(cfg.Elems) != len(cfg.Pairs) {
		t.Errorf("elems=%d, want %d", len(cfg.Elems), len(cfg.Pairs))
	}

	changes, err = m.SetServiceConfigPair(listConfigID, 0, 5, "TIMEOUT", "30")
	if err != nil {
		t.Fatalf("set: %v", err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `("TIMEOUT" . "30")`) {
		t.Errorf("键值没有写回:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	c, _ = m.Collection(listConfigID)
	if cfg := c.ServiceConfig(0); cfg == nil || len(cfg.Pairs) != 6 || cfg.Pairs[5].Value.Value != "30" {
		t.Fatalf("回读 TIMEOUT = %+v", cfg)
	}
	changes, err = m.RemoveServiceConfigPair(listConfigID, 0, 5)
	if err != nil {
		t.Fatalf("remove: %v", err)
	}
	if got := string(changes[0].New); strings.Contains(got, "TIMEOUT") {
		t.Errorf("移除后仍有残留:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	m = mustLoad(t, dir)
	c, _ = m.Collection(listConfigID)
	if cfg := c.ServiceConfig(0); cfg == nil || len(cfg.Pairs) != 5 {
		t.Errorf("回读 pairs after remove = %+v", cfg)
	}
}

// TestServiceConfigPairRejects keeps add and remove inside the shape they
// belong to.
func TestServiceConfigPairRejects(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	tests := []struct {
		name string
		run  func() ([]Change, error)
		want error
	}{
		{"add-to-strings", func() ([]Change, error) { return m.AddServiceConfigPair(listConfigID, 1) }, errs.ErrUnsupportedShape},
		{"add-to-unreadable", func() ([]Change, error) { return m.AddServiceConfigPair(listConfigID, 2) }, errs.ErrUnsupportedShape},
		{"remove-out-of-range", func() ([]Change, error) {
			return m.RemoveServiceConfigPair(listConfigID, 0, 9)
		}, errs.ErrNotFound},
		{"remove-from-strings", func() ([]Change, error) {
			return m.RemoveServiceConfigPair(listConfigID, 1, 0)
		}, errs.ErrUnsupportedShape},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, err := test.run(); !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}

// TestServiceStringsAddRemove pins the string-list byte path: the item is
// written as a Scheme string literal into the last fragment and removal
// drops exactly that item.
func TestServiceStringsAddRemove(t *testing.T) {
	dir := copyConfigRepo(t, listConfigRepo)
	m := mustLoad(t, dir)

	changes, err := m.AddServiceConfigString(listConfigID, 1, "export C=3")
	if err != nil {
		t.Fatalf("add: %v", err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(append '("export A=1" "export B=2" "export C=3"))`) {
		t.Errorf("新项没有落进最后一个分片:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	c, err := m.Collection(listConfigID)
	if err != nil {
		t.Fatal(err)
	}
	cfg := c.ServiceConfig(1)
	if cfg == nil || len(cfg.Items) != 3 || cfg.Items[2].Value != "export C=3" {
		t.Fatalf("回读 items = %+v", cfg)
	}
	if len(cfg.Elems) != len(cfg.Items) || len(cfg.Fragments) != 1 {
		t.Errorf("elems=%d fragments=%d, want 3/1", len(cfg.Elems), len(cfg.Fragments))
	}

	changes, err = m.RemoveServiceConfigString(listConfigID, 1, 2)
	if err != nil {
		t.Fatalf("remove: %v", err)
	}
	if got := string(changes[0].New); strings.Contains(got, "export C=3") {
		t.Errorf("移除后仍有残留:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	m = mustLoad(t, dir)
	c, _ = m.Collection(listConfigID)
	if cfg := c.ServiceConfig(1); cfg == nil || len(cfg.Items) != 2 {
		t.Errorf("回读 items after remove = %+v", cfg)
	}
}

// TestServiceStringsAddRejects keeps empty values and foreign shapes out.
func TestServiceStringsAddRejects(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	tests := []struct {
		name string
		run  func() ([]Change, error)
		want error
	}{
		{"empty", func() ([]Change, error) { return m.AddServiceConfigString(listConfigID, 1, "   ") }, errs.ErrValidation},
		{"pairs", func() ([]Change, error) { return m.AddServiceConfigString(listConfigID, 0, "x") }, errs.ErrUnsupportedShape},
		{"unreadable", func() ([]Change, error) { return m.AddServiceConfigString(listConfigID, 2, "x") }, errs.ErrUnsupportedShape},
		{"remove-out-of-range", func() ([]Change, error) {
			return m.RemoveServiceConfigString(listConfigID, 1, 9)
		}, errs.ErrNotFound},
		{"remove-from-pairs", func() ([]Change, error) {
			return m.RemoveServiceConfigString(listConfigID, 0, 0)
		}, errs.ErrUnsupportedShape},
		{"unknown-service", func() ([]Change, error) {
			return m.RemoveServiceConfigString(listConfigID, 9, 0)
		}, errs.ErrNotFound},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, err := test.run(); !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}

// TestServiceProfilePkgsAddRemove covers the package-list kind of a
// string-shaped configuration. simpleServicePayloadOf does not produce that
// kind yet, so the scan result of the string-list entry is retyped here: the
// add and remove path stays the same.
func TestServiceProfilePkgsAddRemove(t *testing.T) {
	dir := copyConfigRepo(t, listConfigRepo)
	// 每个用例重新加载：包符号追加后就不能再按字符串清单扫描了。
	asProfile := func() *Model {
		t.Helper()
		m := mustLoad(t, dir)
		c, err := m.Collection(listConfigID)
		if err != nil {
			t.Fatal(err)
		}
		c.ServiceConfigs[1].Kind = ServiceProfilePkgs
		return m
	}

	for _, test := range []struct {
		name, value, want string
	}{
		{"symbol", "coreutils", `"export B=2" coreutils)`},
		{"specification", `(specification->package "hello")`, `(specification->package "hello")`},
	} {
		t.Run(test.name, func(t *testing.T) {
			changes, err := asProfile().AddServiceConfigString(listConfigID, 1, test.value)
			if err != nil {
				t.Fatalf("add: %v", err)
			}
			if got := string(changes[0].New); !strings.Contains(got, test.want) {
				t.Errorf("没有原样追加:\n%s", got)
			}
		})
	}

	for _, bad := range []string{"", "(list \"a\")", "\"plain\"", `(specification->package "x") (list)`} {
		t.Run("reject "+bad, func(t *testing.T) {
			if _, err := asProfile().AddServiceConfigString(listConfigID, 1, bad); !errors.Is(err, errs.ErrValidation) {
				t.Errorf("err = %v, want ErrValidation", err)
			}
		})
	}

	changes, err := asProfile().RemoveServiceConfigString(listConfigID, 1, 1)
	if err != nil {
		t.Fatalf("remove: %v", err)
	}
	if got := string(changes[0].New); strings.Contains(got, `"export B=2"`) {
		t.Errorf("移除的项不对:\n%s", got)
	}
}

// TestServiceEntrySourceAndReplace covers the entry-level snippet: the
// source is the entry's own bytes and the replacement touches nothing else.
func TestServiceEntrySourceAndReplace(t *testing.T) {
	dir := copyConfigRepo(t, listConfigRepo)
	m := mustLoad(t, dir)

	source, err := m.ServiceEntrySource(listConfigID, 1)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(source, "(service home-bash-service-type") || !strings.HasSuffix(source, ")") {
		t.Fatalf("条目原文 = %q", source)
	}
	if strings.Contains(source, "simple-service") || strings.Contains(source, "gexp-service-type") {
		t.Errorf("条目原文越界: %q", source)
	}

	changes, err := m.ReplaceServiceEntrySnippet(listConfigID, 0,
		"(simple-service 'environment-variables home-environment-variables-service-type '((\"EDITOR\" . \"vi\")))")
	if err != nil {
		t.Fatalf("replace: %v", err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `(("EDITOR" . "vi"))`) {
		t.Errorf("新条目没有写回:\n%s", got)
	}
	if !strings.Contains(got, `(service home-bash-service-type`) || !strings.Contains(got, "gexp-service-type") {
		t.Errorf("邻近条目被误伤:\n%s", got)
	}
	checkValidChange(t, changes[0])
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	if source, err = m.ServiceEntrySource(listConfigID, 0); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(source, `("EDITOR" . "vi")`) {
		t.Errorf("回读条目 = %q", source)
	}
}

// TestServiceEntrySnippetValidation refuses empty, unbalanced and multi-form
// text before any byte moves.
func TestServiceEntrySnippetValidation(t *testing.T) {
	m := mustLoad(t, listConfigRepo)
	tests := []struct{ name, text string }{
		{name: "empty", text: "   "},
		{name: "unbalanced", text: "(service home-bash-service-type"},
		{name: "two forms", text: "(service a-service-type) (service b-service-type)"},
		{name: "trailing comment", text: "(service a-service-type) ; note"},
		{name: "dotted tail", text: "(service a-service-type) ."},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, err := m.ReplaceServiceEntrySnippet(listConfigID, 0, test.text); !errors.Is(err, errs.ErrValidation) {
				t.Errorf("err = %v, want ErrValidation", err)
			}
		})
	}
	if _, err := m.ReplaceServiceEntrySnippet(listConfigID, 9, "(service a-service-type)"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界条目错误 = %v, want ErrNotFound", err)
	}
	if _, err := m.ServiceEntrySource(listConfigID, 9); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("越界条目原文错误 = %v, want ErrNotFound", err)
	}
}
