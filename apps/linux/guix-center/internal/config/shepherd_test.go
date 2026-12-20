// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

const shepherdServicesID = "config.scm#%home-shepherd-services"

// TestShepherdServiceFields reads the three shapes the home layer uses:
// a dbus daemon that only starts and stops, an ad-hoc one-shot trigger,
// and the cpu-dma pair whose simple-service registers two records.
func TestShepherdServiceFields(t *testing.T) {
	tests := []struct {
		id     string
		typ    ValueType
		opaque bool
		value  string
	}{
		{"config.scm#service/dbus/shepherd-service/provision", SymbolList, false, "dbus"},
		{"config.scm#service/dbus/shepherd-service/start", String, true, "#~(const #t)"},
		{"config.scm#service/dbus/shepherd-service/stop", String, true, "#~(const #f)"},

		{"config.scm#service/adhoc-services/shepherd-service/provision", SymbolList, false, "adhoc-services"},
		{"config.scm#service/adhoc-services/shepherd-service/requirement", SymbolList, false, "dbus"},
		{"config.scm#service/adhoc-services/shepherd-service/one-shot?", Bool, false, "#t"},
		{"config.scm#service/adhoc-services/shepherd-service/auto-start?", Bool, false, "#t"},
		{"config.scm#service/adhoc-services/shepherd-service/respawn?", Bool, false, "#f"},
		{"config.scm#service/adhoc-services/shepherd-service/documentation", String, false, "扫描 ad-hoc 服务目录并交给 shepherd 管理（一次性触发）"},
		{"config.scm#service/adhoc-services/shepherd-service/start", String, true, ""},
		{"config.scm#service/adhoc-services/shepherd-service/stop", String, true, "#~(make-kill-destructor)"},

		{"config.scm#service/cpu-dma-latency-service/shepherd-service/provision", SymbolList, false, "cpu-dma-latency"},
		{"config.scm#service/cpu-dma-latency-service/shepherd-service[1]/provision", SymbolList, false, "ac-cpu-dma-policy"},
		{"config.scm#service/cpu-dma-latency-service/shepherd-service[1]/requirement", SymbolList, false, "cpu-dma-latency"},
		{"config.scm#service/cpu-dma-latency-service/shepherd-service[1]/auto-start?", Bool, false, "#f"},
		{"config.scm#service/cpu-dma-latency-service/shepherd-service[1]/respawn?", Bool, false, "#f"},
		{"config.scm#service/cpu-dma-latency-service/shepherd-service[1]/documentation", String, false, "Hold /dev/cpu_dma_latency=0 to keep C-states shallow."},
		{"config.scm#service/cpu-dma-latency-service/shepherd-service[1]/start", String, true, ""},

		{"config.scm#service/dbus[1]/shepherd-service/provision", SymbolList, false, "dbus-extra"},
	}
	m := mustLoad(t, "testdata/shepherd")
	for _, test := range tests {
		t.Run(test.id, func(t *testing.T) {
			i := m.fieldIndex(test.id)
			if i < 0 {
				t.Fatalf("缺少字段 %q", test.id)
			}
			field := m.Fields[i]
			if field.Type != test.typ {
				t.Errorf("Type = %s, want %s", field.Type, test.typ)
			}
			if field.Opaque != test.opaque {
				t.Errorf("Opaque = %v, want %v", field.Opaque, test.opaque)
			}
			if test.value != "" && field.Value != test.value {
				t.Errorf("Value = %q, want %q", field.Value, test.value)
			}
			if got, want := strings.Join(field.Path, "/"), strings.SplitN(test.id, "#", 2)[1]; got != want {
				t.Errorf("Path = %q, want %q", got, want)
			}
		})
	}
}

// TestSetShepherdServiceField writes every editable kind and reads the
// value back from the reloaded repository.
func TestSetShepherdServiceField(t *testing.T) {
	tests := []struct {
		name       string
		index      int
		configType string
		field      string
		value      string
		source     string
		want       string
		typ        ValueType
		contains   []string
	}{
		{
			name:       "replace-symbol-list",
			index:      1,
			configType: "shepherd-service",
			field:      "provision",
			value:      "(list adhoc-services adhoc-reload)",
			source:     "config.scm#service/adhoc-services/shepherd-service/provision",
			want:       "adhoc-services\nadhoc-reload",
			typ:        SymbolList,
			contains:   []string{"(provision (list adhoc-services adhoc-reload))"},
		},
		{
			name:       "bare-symbol-list",
			index:      0,
			configType: "shepherd-service",
			field:      "provision",
			value:      "dbus, dbus-session",
			source:     "config.scm#service/dbus/shepherd-service/provision",
			want:       "dbus\ndbus-session",
			typ:        SymbolList,
			contains:   []string{"(provision (list dbus dbus-session))"},
		},
		{
			name:       "replace-bool",
			index:      2,
			configType: "shepherd-service[1]",
			field:      "auto-start?",
			value:      "#t",
			source:     "config.scm#service/cpu-dma-latency-service/shepherd-service[1]/auto-start?",
			want:       "#t",
			typ:        Bool,
			contains:   []string{"(auto-start? #t)"},
		},
		{
			name:       "replace-string",
			index:      1,
			configType: "shepherd-service",
			field:      "documentation",
			value:      `"changed"`,
			source:     "config.scm#service/adhoc-services/shepherd-service/documentation",
			want:       "changed",
			typ:        String,
			contains:   []string{"(documentation\n                                \"changed\")"},
		},
		{
			name:       "insert-int",
			index:      1,
			configType: "shepherd-service",
			field:      "respawn-delay",
			value:      "5",
			source:     "config.scm#service/adhoc-services/shepherd-service/respawn-delay",
			want:       "5",
			typ:        Int,
			contains:   []string{"(stop #~(make-kill-destructor))\n                               (respawn-delay 5)"},
		},
		{
			name:       "second-record",
			index:      2,
			configType: "shepherd-service[1]",
			field:      "provision",
			value:      "'(ac-cpu-dma-policy ac-cpu-dma)",
			source:     "config.scm#service/cpu-dma-latency-service/shepherd-service[1]/provision",
			want:       "ac-cpu-dma-policy\nac-cpu-dma",
			typ:        SymbolList,
			contains:   []string{"(provision '(ac-cpu-dma-policy ac-cpu-dma))", "(provision '(cpu-dma-latency))"},
		},
		{
			name:       "second-instance",
			index:      3,
			configType: "shepherd-service",
			field:      "provision",
			value:      "dbus-extra",
			source:     "config.scm#service/dbus[1]/shepherd-service/provision",
			want:       "dbus-extra",
			typ:        SymbolList,
			contains:   []string{"(provision (list dbus-extra))", "(provision '(dbus))"},
		},
		{
			// 字段不在硬编码白名单内也能追加：shepherd-service 的字段集
			// 由 define-record-type* 决定，模型不做白名单过滤。
			name:       "insert-non-whitelisted-field",
			index:      1,
			configType: "shepherd-service",
			field:      "log-file",
			value:      `"/tmp/adhoc.log"`,
			source:     "config.scm#service/adhoc-services/shepherd-service/log-file",
			want:       "/tmp/adhoc.log",
			typ:        String,
			contains:   []string{"(log-file \"/tmp/adhoc.log\")"},
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			dir := copyConfigRepo(t, "testdata/shepherd")
			m := mustLoad(t, dir)
			changes, err := m.SetServiceField(shepherdServicesID, test.index, test.configType, test.field, test.value)
			if err != nil {
				t.Fatal(err)
			}
			if len(changes) != 1 {
				t.Fatalf("changes = %d, want 1", len(changes))
			}
			change := changes[0]
			if change.Source != test.source {
				t.Errorf("Source = %q, want %q", change.Source, test.source)
			}
			checkValidChange(t, change)
			for _, want := range test.contains {
				if !strings.Contains(string(change.New), want) {
					t.Errorf("缺少 %q:\n%s", want, change.New)
				}
			}
			expected := make(map[string][32]byte, len(m.Files))
			for path, file := range m.Files {
				expected[path] = file.SHA256
			}
			if err := Write(m.Repo, changes, expected); err != nil {
				t.Fatal(err)
			}
			loaded := mustLoad(t, dir)
			i := loaded.fieldIndex(test.source)
			if i < 0 {
				t.Fatalf("重新加载后缺少字段 %q", test.source)
			}
			field := loaded.Fields[i]
			if field.Value != test.want || field.Type != test.typ {
				t.Errorf("%s = %q/%s, want %q/%s", test.source, field.Value, field.Type, test.want, test.typ)
			}
			if field.Opaque {
				t.Errorf("%s 回读为只读", test.source)
			}
		})
	}
}

func TestSetShepherdServiceFieldRejects(t *testing.T) {
	tests := []struct {
		name       string
		index      int
		configType string
		field      string
		value      string
		want       error
	}{
		{"start-opaque", 1, "shepherd-service", "start", "#t", errs.ErrUnsupportedShape},
		{"stop-opaque", 1, "shepherd-service", "stop", "#t", errs.ErrUnsupportedShape},
		{"wrong-record-type", 1, "home-shepherd-configuration", "provision", "'(x)", errs.ErrUnsupportedShape},
		{"record-out-of-range", 1, "shepherd-service[1]", "provision", "'(x)", errs.ErrNotFound},
		{"bad-field-name", 1, "shepherd-service", "log file", `"/tmp/x"`, errs.ErrValidation},
		{"no-record", 4, "shepherd-service", "provision", "'(x)", errs.ErrUnsupportedShape},
		{"bool-mismatch", 1, "shepherd-service", "one-shot?", "1", errs.ErrValidation},
		{"list-mismatch", 1, "shepherd-service", "provision", `(list "a")`, errs.ErrValidation},
		{"bad-config-type", 0, "bad type", "provision", "'(x)", errs.ErrValidation},
		{"bad-record-index", 0, "shepherd-service[x]", "provision", "'(x)", errs.ErrValidation},
		{"empty-value", 0, "shepherd-service", "provision", "  ", errs.ErrValidation},
		{"two-values", 0, "shepherd-service", "provision", "'(a) '(b)", errs.ErrValidation},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, "testdata/shepherd")
			if _, err := m.SetServiceField(shepherdServicesID, test.index, test.configType, test.field, test.value); !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}

// TestShepherdFieldSetField keeps the model-wide SetField working on the
// read-write fields and refusing the read-only ones.
func TestShepherdFieldSetField(t *testing.T) {
	m := mustLoad(t, "testdata/shepherd")
	changes, err := m.SetField("config.scm#service/adhoc-services/shepherd-service/one-shot?", "#f")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(one-shot? #f)") {
		t.Errorf("one-shot? 没有替换:\n%s", changes[0].New)
	}
	changes, err = m.SetField("config.scm#service/adhoc-services/shepherd-service/requirement", "dbus, graphical-session")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(changes[0].New), "(requirement (list dbus graphical-session))") {
		t.Errorf("requirement 没有按符号列表替换:\n%s", changes[0].New)
	}
	for _, id := range []string{
		"config.scm#service/adhoc-services/shepherd-service/start",
		"config.scm#service/adhoc-services/shepherd-service/stop",
	} {
		if _, err := m.SetField(id, "#t"); !errors.Is(err, errs.ErrUnsupportedShape) {
			t.Errorf("SetField(%q) err = %v, want ErrUnsupportedShape", id, err)
		}
	}
}

// TestAddShepherdServiceRecord appends one minimal record to an existing
// simple-service list and reads the new record back as fields.
func TestAddShepherdServiceRecord(t *testing.T) {
	dir := copyConfigRepo(t, "testdata/shepherd")
	m := mustLoad(t, dir)

	changes, err := m.AddShepherdServiceRecord(shepherdServicesID, 1, "adhoc-reload")
	if err != nil {
		t.Fatalf("add: %v", err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d, want 1", len(changes))
	}
	change := changes[0]
	if change.Source != shepherdServicesID {
		t.Errorf("Source = %q, want %q", change.Source, shepherdServicesID)
	}
	checkValidChange(t, change)
	got := string(change.New)
	for _, want := range []string{
		"(shepherd-service\n",
		"(provision '(adhoc-reload))",
		"(start #~(const #t))",
		"(stop #~(const #f))",
		"(provision '(adhoc-services))",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("缺少 %q:\n%s", want, got)
		}
	}
	expected := make(map[string][32]byte, len(m.Files))
	for path, file := range m.Files {
		expected[path] = file.SHA256
	}
	if err := Write(m.Repo, changes, expected); err != nil {
		t.Fatal(err)
	}

	loaded := mustLoad(t, dir)
	for _, test := range []struct {
		id    string
		value string
		typ   ValueType
	}{
		{"config.scm#service/adhoc-services/shepherd-service[1]/provision", "adhoc-reload", SymbolList},
		{"config.scm#service/adhoc-services/shepherd-service[1]/start", "#~(const #t)", String},
		{"config.scm#service/adhoc-services/shepherd-service[1]/stop", "#~(const #f)", String},
	} {
		i := loaded.fieldIndex(test.id)
		if i < 0 {
			t.Fatalf("重新加载后缺少字段 %q", test.id)
		}
		if field := loaded.Fields[i]; field.Value != test.value || field.Type != test.typ {
			t.Errorf("%s = %q/%s, want %q/%s", test.id, field.Value, field.Type, test.value, test.typ)
		}
	}
	if i := loaded.fieldIndex("config.scm#service/adhoc-services/shepherd-service/provision"); i < 0 || loaded.Fields[i].Value != "adhoc-services" {
		t.Errorf("原记录被改动: %v", loaded.Fields[i])
	}
}

// TestAddShepherdServiceRecordOneLine keeps a one-line (list …) one line.
func TestAddShepherdServiceRecordOneLine(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu home services shepherd))
(define %home-shepherd-services
  (list (simple-service 'oneline home-shepherd-service-type
                        (list (shepherd-service (provision '(a)) (start #~(const #t)) (stop #~(const #f)))))))
`)
	m := mustLoad(t, dir)

	changes, err := m.AddShepherdServiceRecord("config.scm#%home-shepherd-services", 0, "b")
	if err != nil {
		t.Fatalf("add: %v", err)
	}
	got := string(changes[0].New)
	want := "(shepherd-service (provision '(b)) (start #~(const #t)) (stop #~(const #f)))"
	if !strings.Contains(got, want) {
		t.Errorf("单行列表没有沿用单行骨架:\n%s", got)
	}
	if strings.Contains(got, "(shepherd-service\n") {
		t.Errorf("单行列表被拆成多行:\n%s", got)
	}
}

// TestAddShepherdServiceRecordRejects refuses a bad provision name, an
// entry without a value list, and a value the model cannot grow.
func TestAddShepherdServiceRecordRejects(t *testing.T) {
	// computedRepo 把记录清单藏在变量后，模型只能看不能改。
	computedRepo := func(t *testing.T) string {
		t.Helper()
		dir := t.TempDir()
		writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu home services shepherd))
(define %my-records (list))
(define %home-shepherd-services
  (list (simple-service 'computed home-shepherd-service-type %my-records)
        (service other-service-type)))
`)
		return dir
	}

	tests := []struct {
		name      string
		fixture   func(*testing.T) string
		collID    string
		index     int
		provision string
		want      error
	}{
		{name: "bad-provision", fixture: func(t *testing.T) string { return "testdata/shepherd" }, collID: shepherdServicesID, index: 1, provision: "bad name", want: errs.ErrValidation},
		{name: "empty-provision", fixture: func(t *testing.T) string { return "testdata/shepherd" }, collID: shepherdServicesID, index: 1, provision: "  ", want: errs.ErrValidation},
		{name: "no-value-list", fixture: func(t *testing.T) string { return "testdata/shepherd" }, collID: shepherdServicesID, index: 4, provision: "x", want: errs.ErrUnsupportedShape},
		{name: "computed-value", fixture: computedRepo, collID: "config.scm#%home-shepherd-services", index: 0, provision: "x", want: errs.ErrUnsupportedShape},
		{name: "not-simple-service", fixture: computedRepo, collID: "config.scm#%home-shepherd-services", index: 1, provision: "x", want: errs.ErrUnsupportedShape},
		{name: "index-out-of-range", fixture: func(t *testing.T) string { return "testdata/shepherd" }, collID: shepherdServicesID, index: 9, provision: "x", want: errs.ErrNotFound},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, test.fixture(t))
			if _, err := m.AddShepherdServiceRecord(test.collID, test.index, test.provision); !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}
