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

const serviceEditID = "config.scm#%service-edit-services"

func TestSetServiceFieldEdits(t *testing.T) {
	tests := []struct {
		name       string
		index      int
		configType string
		field      string
		value      string
		source     string
		golden     string
		contains   []string
		order      [2]string
	}{
		{
			name:       "replace",
			index:      0,
			configType: "demo-configuration",
			field:      "port",
			value:      "2022",
			source:     "config.scm#service/demo-service-type/demo-configuration/port",
			golden:     "set-service-field-replace.scm",
			contains:   []string{"(port 2022)", "(enabled #t)", "(port 2222)"},
		},
		{
			name:       "insert",
			index:      1,
			configType: "demo-configuration",
			field:      "enabled",
			value:      "#t",
			source:     "config.scm#service/demo-service-type[1]/demo-configuration/enabled",
			golden:     "set-service-field-insert.scm",
			contains:   []string{"\n                  (enabled #t)\n                  ;; ports are examples"},
			order:      [2]string{"(enabled #t)", ";; ports are examples"},
		},
		{
			name:       "create-record",
			index:      2,
			configType: "bare-configuration",
			field:      "name",
			value:      `"unit"`,
			source:     "config.scm#service/bare-service-type/bare-configuration/name",
			golden:     "set-service-field-create.scm",
			contains:   []string{"(service bare-service-type\n          (bare-configuration\n            (name \"unit\")))"},
		},
		{
			name:       "no-field-record",
			index:      4,
			configType: "no-field-configuration",
			field:      "flag",
			value:      "#t",
			source:     "config.scm#service/no-field-service-type/no-field-configuration/flag",
			golden:     "set-service-field-no-field.scm",
			contains:   []string{"\n                   (flag #t)\n                  #| nothing configured yet |#"},
			order:      [2]string{"(flag #t)", "#| nothing configured yet |#"},
		},
		{
			name:       "flat-record",
			index:      3,
			configType: "flat-configuration",
			field:      "beta",
			value:      "2",
			source:     "config.scm#service/flat-service-type/flat-configuration/beta",
			golden:     "set-service-field-flat.scm",
			contains:   []string{"(flat-configuration (alpha 1) (beta 2))"},
		},
		{
			name:       "insert-symbol",
			index:      1,
			configType: "demo-configuration",
			field:      "mode",
			value:      "'fast",
			source:     "config.scm#service/demo-service-type[1]/demo-configuration/mode",
			contains:   []string{"\n                  (mode 'fast)\n                  ;; ports are examples"},
			order:      [2]string{"(mode 'fast)", ";; ports are examples"},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, "testdata/service-edit")
			changes, err := m.SetServiceField(serviceEditID, test.index, test.configType, test.field, test.value)
			if err != nil {
				t.Fatal(err)
			}
			if len(changes) != 1 {
				t.Fatalf("changes = %d, want 1", len(changes))
			}
			change := changes[0]
			if change.File != "config.scm" {
				t.Fatalf("File = %q", change.File)
			}
			if change.Source != test.source {
				t.Errorf("Source = %q, want %q", change.Source, test.source)
			}
			checkValidChange(t, change)
			got := string(change.New)
			for _, want := range test.contains {
				if !strings.Contains(got, want) {
					t.Errorf("缺少 %q:\n%s", want, got)
				}
			}
			if test.order[0] != "" {
				before := strings.Index(got, test.order[0])
				after := strings.Index(got, test.order[1])
				if before < 0 || after < 0 || before > after {
					t.Errorf("%q 应在 %q 之前:\n%s", test.order[0], test.order[1], got)
				}
			}
			if test.golden != "" {
				checkGolden(t, test.golden, change.New)
			}
		})
	}
}

func TestSetServiceFieldRejects(t *testing.T) {
	tests := []struct {
		name       string
		collID     string
		index      int
		configType string
		field      string
		value      string
		want       error
	}{
		{"wrong-config-type", serviceEditID, 0, "wrong-configuration", "port", "1", errs.ErrUnsupportedShape},
		{"record-not-list", serviceEditID, 7, "raw-configuration", "mode", "1", errs.ErrUnsupportedShape},
		{"two-records", serviceEditID, 6, "odd-configuration", "mode", "1", errs.ErrUnsupportedShape},
		{"simple-service", serviceEditID, 5, "demo-configuration", "port", "1", errs.ErrUnsupportedShape},
		{"index-out-of-range", serviceEditID, 99, "demo-configuration", "port", "1", errs.ErrNotFound},
		{"missing-collection", "config.scm#%missing", 0, "demo-configuration", "port", "1", errs.ErrNotFound},
		{"empty-value", serviceEditID, 0, "demo-configuration", "port", "  ", errs.ErrValidation},
		{"two-values", serviceEditID, 0, "demo-configuration", "port", "#t #f", errs.ErrValidation},
		{"value-comment", serviceEditID, 0, "demo-configuration", "port", "#t ; note", errs.ErrValidation},
		{"bad-field", serviceEditID, 0, "demo-configuration", "bad field", "1", errs.ErrValidation},
		{"bad-config-type", serviceEditID, 0, "bad type", "port", "1", errs.ErrValidation},
		{"int-field-bool-value", serviceEditID, 0, "demo-configuration", "port", "#t", errs.ErrValidation},
		{"bool-field-int-value", serviceEditID, 0, "demo-configuration", "enabled", "22", errs.ErrValidation},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, "testdata/service-edit")
			if _, err := m.SetServiceField(test.collID, test.index, test.configType, test.field, test.value); !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}

func TestServiceFieldIDsDisambiguateEntries(t *testing.T) {
	m := mustLoad(t, "testdata/service-edit")
	tests := []struct {
		id    string
		value string
		typ   ValueType
	}{
		{"config.scm#service/demo-service-type/demo-configuration/port", "22", Int},
		{"config.scm#service/demo-service-type[1]/demo-configuration/port", "2222", Int},
	}
	for _, test := range tests {
		i := m.fieldIndex(test.id)
		if i < 0 {
			t.Errorf("缺少字段 %q", test.id)
			continue
		}
		if m.Fields[i].Value != test.value || m.Fields[i].Type != test.typ {
			t.Errorf("%s = %q/%s, want %q/%s", test.id, m.Fields[i].Value, m.Fields[i].Type, test.value, test.typ)
		}
	}
	for _, field := range m.Fields {
		if strings.HasPrefix(field.ID, "config.scm#service/demo-service-type") && strings.Contains(field.ID, "#2") {
			t.Errorf("同类型条目仍用重复后缀消歧: %q", field.ID)
		}
	}

	changes, err := m.SetServiceField(serviceEditID, 1, "demo-configuration", "port", "2022")
	if err != nil {
		t.Fatal(err)
	}
	src, err := sexp.Parse(changes[0].New)
	if err != nil {
		t.Fatal(err)
	}
	_, value := src.Root.Define("%service-edit-services").VariableDefinition()
	list := unwrapList(value)
	entries := dataNodes(list)
	if len(entries) < 2 {
		t.Fatalf("服务条目 = %d", len(entries))
	}
	for i, want := range []string{"22", "2022"} {
		port := entries[i].Find("demo-configuration", "port")
		if port == nil {
			t.Fatalf("第 %d 个条目的 port 不存在", i)
		}
		if got := valueText(fieldValue(port), changes[0].New); got != want {
			t.Errorf("第 %d 个条目的 port = %q, want %q", i, got, want)
		}
	}
}

func TestSetServiceFieldRoundTrip(t *testing.T) {
	tests := []struct {
		name       string
		index      int
		configType string
		field      string
		value      string
		id         string
		want       string
		typ        ValueType
	}{
		{
			name:       "replace",
			index:      0,
			configType: "demo-configuration",
			field:      "port",
			value:      "2022",
			id:         "config.scm#service/demo-service-type/demo-configuration/port",
			want:       "2022",
			typ:        Int,
		},
		{
			name:       "insert",
			index:      1,
			configType: "demo-configuration",
			field:      "enabled",
			value:      "#t",
			id:         "config.scm#service/demo-service-type[1]/demo-configuration/enabled",
			want:       "#t",
			typ:        Bool,
		},
		{
			name:       "create",
			index:      2,
			configType: "bare-configuration",
			field:      "name",
			value:      `"unit"`,
			id:         "config.scm#service/bare-service-type/bare-configuration/name",
			want:       "unit",
			typ:        String,
		},
		{
			name:       "no-field",
			index:      4,
			configType: "no-field-configuration",
			field:      "flag",
			value:      "#t",
			id:         "config.scm#service/no-field-service-type/no-field-configuration/flag",
			want:       "#t",
			typ:        Bool,
		},
		{
			name:       "flat",
			index:      3,
			configType: "flat-configuration",
			field:      "beta",
			value:      "2",
			id:         "config.scm#service/flat-service-type/flat-configuration/beta",
			want:       "2",
			typ:        Int,
		},
		{
			name:       "symbol",
			index:      1,
			configType: "demo-configuration",
			field:      "mode",
			value:      "'fast",
			id:         "config.scm#service/demo-service-type[1]/demo-configuration/mode",
			want:       "fast",
			typ:        String,
		},
		{
			name:       "reference",
			index:      4,
			configType: "no-field-configuration",
			field:      "names",
			value:      `(list "a" "b")`,
			id:         "config.scm#service/no-field-service-type/no-field-configuration/names",
			want:       "a\nb",
			typ:        StringList,
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := copyConfigRepo(t, "testdata/service-edit")
			m := mustLoad(t, dir)
			changes, err := m.SetServiceField(serviceEditID, test.index, test.configType, test.field, test.value)
			if err != nil {
				t.Fatal(err)
			}
			expected := make(map[string][32]byte, len(m.Files))
			for path, file := range m.Files {
				expected[path] = file.SHA256
			}
			if err := Write(m.Repo, changes, expected); err != nil {
				t.Fatal(err)
			}
			loaded := mustLoad(t, dir)
			i := loaded.fieldIndex(test.id)
			if i < 0 {
				t.Fatalf("重新加载后缺少字段 %q", test.id)
			}
			field := loaded.Fields[i]
			if field.Value != test.want || field.Type != test.typ {
				t.Errorf("%s = %q/%s, want %q/%s", test.id, field.Value, field.Type, test.want, test.typ)
			}
		})
	}
}

func copyConfigRepo(t *testing.T, src string) string {
	t.Helper()
	dir := t.TempDir()
	if err := os.CopyFS(dir, os.DirFS(src)); err != nil {
		t.Fatal(err)
	}
	return dir
}

// guardRepo builds services whose configuration is not a *-configuration
// record: a bare extension entry, a file map, and a string list.
func guardRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))

(define %guard-services
  (list (service etc-service-type)
        (service activation-service-type)
        (service special-files-service-type)
        (service my-files-service-type
                (list (list "/a" "/b")))
        (service my-strings-service-type
                (append '("a" "b")))
        (service plain-service-type)))
`)
	return dir
}

const guardID = "config.scm#%guard-services"

// TestSetServiceFieldShapeGuards refuses to invent a configuration record for
// a service type the channel spells without one, and for an entry whose
// configuration is already a file map or a string list.
func TestSetServiceFieldShapeGuards(t *testing.T) {
	tests := []struct {
		name       string
		index      int
		configType string
		field      string
		value      string
		want       error
	}{
		{"etc", 0, "etc-configuration", "files", `"x"`, errs.ErrUnsupportedShape},
		{"activation", 1, "activation-configuration", "actions", `"x"`, errs.ErrUnsupportedShape},
		{"special-files", 2, "special-files-configuration", "files", `"x"`, errs.ErrUnsupportedShape},
		{"file-map-config", 3, "my-files-configuration", "files", `"x"`, errs.ErrUnsupportedShape},
		{"strings-config", 4, "my-strings-configuration", "items", `"x"`, errs.ErrUnsupportedShape},
		{"not-a-record", 5, "plain-type", "flag", `"x"`, errs.ErrValidation},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, guardRepo(t))
			if _, err := m.SetServiceField(guardID, test.index, test.configType, test.field, test.value); !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}

// TestSetServiceFieldCreatesRecord keeps the supported path: a bare
// (service TYPE) entry takes the record the caller names.
func TestSetServiceFieldCreatesRecord(t *testing.T) {
	m := mustLoad(t, guardRepo(t))
	changes, err := m.SetServiceField(guardID, 5, "plain-configuration", "flag", "#t")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, "(service plain-service-type\n          (plain-configuration\n            (flag #t)))") {
		t.Errorf("配置记录没有按条目缩进追加:\n%s", got)
	}
	checkValidChange(t, changes[0])

	after := loadAfterChanges(t, guardRepo(t), changes)
	i := after.fieldIndex("config.scm#service/plain-service-type/plain-configuration/flag")
	if i < 0 {
		t.Fatal("重新加载后缺少新字段")
	}
	if field := after.Fields[i]; field.Value != "#t" || field.Type != Bool {
		t.Errorf("回读字段 = %q/%s", field.Value, field.Type)
	}
}
