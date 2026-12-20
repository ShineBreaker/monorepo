// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/app"

	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/config"
)

// TestSchemaFieldList pins the bare-entry path: every schema field comes
// back with its default, marked unset but still carrying the service
// coordinates an edit needs to create the record.
func TestSchemaFieldList(t *testing.T) {
	schema := &channeldb.Service{
		Name:       "openssh",
		ConfigType: "openssh-configuration",
		Fields: []channeldb.ServiceField{
			{Name: "port-number", Type: "int", Default: "22", HasDefault: true, Doc: "The TCP port number @code{sshd} listens on."},
			{Name: "password-authentication?", Type: "bool", Default: "#t", HasDefault: true, Doc: "Allow password login."},
			{Name: "", Type: "string"},
			{Name: "innert", Type: "string"},
		},
	}
	fields := schemaFieldList(nil, schema, nil, "coll", 2)
	if len(fields) != 2 {
		t.Fatalf("fields = %d, want 2: %+v", len(fields), fields)
	}
	for _, f := range fields {
		if f.IsSet {
			t.Errorf("%s 应是默认值", f.Title)
		}
		if f.ServiceColl != "coll" || f.ServiceIndex != 2 || f.ConfigType != "openssh-configuration" {
			t.Errorf("%s 缺少编辑坐标: %+v", f.Title, f)
		}
	}
	if fields[0].Value != "22" || fields[1].Value != "#t" {
		t.Errorf("默认值 = %q, %q", fields[0].Value, fields[1].Value)
	}
	if fields[0].Doc != "The TCP port number sshd listens on." || fields[1].Doc != "Allow password login." {
		t.Errorf("字段文档未透出: %q, %q", fields[0].Doc, fields[1].Doc)
	}

	set := []config.Field{{Path: []string{"service", "openssh-service-type", "openssh-configuration", "port-number"}, ID: "file#service/openssh-service-type/openssh-configuration/port-number", Value: "2222", Title: "端口", Type: config.Int}}
	fields = schemaFieldList(nil, schema, set, "coll", 0)
	if !fields[0].IsSet || fields[0].FieldName != "port-number" || fields[0].Title != "端口" || fields[0].Value != "2222" || fields[0].ID == "" {
		t.Errorf("已写字段 = %+v", fields[0])
	}
	if fields[0].Doc != "The TCP port number sshd listens on." {
		t.Errorf("已写字段应继承 schema 文档: %q", fields[0].Doc)
	}
}

func TestServiceExpansionKindOf(t *testing.T) {
	tests := []struct {
		name       string
		hasConfig  bool
		fieldCount int
		raw        string
		want       serviceExpansionKind
	}{
		{name: "list config", hasConfig: true, fieldCount: 3, raw: "(append '())", want: serviceExpansionConfig},
		{name: "schema defaults", fieldCount: 4, want: serviceExpansionFields},
		{name: "unparsed", raw: "#~(begin #t)", want: serviceExpansionUnparsed},
		{name: "missing schema", want: serviceExpansionMissing},
	}
	for _, test := range tests {
		if got := serviceExpansionKindOf(test.hasConfig, test.fieldCount, test.raw); got != test.want {
			t.Errorf("%s = %v, want %v", test.name, got, test.want)
		}
	}
}

func TestServiceRowsUseSelectedInstance(t *testing.T) {
	root := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	module := "(define %demo-services (list\n  (service demo-service-type (custom-configuration (port 10)))\n  (service demo-service-type (custom-configuration (port 20)))\n  (simple-service 'extra other-service-type (list \"x\"))))\n"
	for name, data := range map[string]string{
		"config.scm":   "(load \"services.scm\")\n(operating-system (host-name \"host\") (services (append %demo-services %base-services)))\n",
		"services.scm": module,
	} {
		if err := os.WriteFile(filepath.Join(root, name), []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
	}
	core := app.New()
	defer core.WaitIdle()
	if err := core.Open(root); err != nil {
		t.Fatal(err)
	}
	src := NewAppSource(core)
	var checked int
	for _, col := range core.Model().Collections {
		if col.Kind != config.Services || len(col.Services) != 3 {
			continue
		}
		vm := src.collectionVM(col, nil)
		if col.Define != "" {
			items := vm.Groups[0].Items
			if items[0].ToggleID == "" || items[0].ToggleID == items[1].ToggleID {
				t.Errorf("toggle identities: %+v", items)
			}
		}
		for index, want := range []string{"10", "20"} {
			fields := src.ServiceFields(col.ID, index)
			if len(fields) != 1 || fields[0].Value != want || fields[0].ConfigType != "custom-configuration" {
				t.Errorf("%s[%d]: %+v", col.ID, index, fields)
				continue
			}
			if col.Define == "" && index == 1 {
				changes, err := core.Model().SetServiceField(col.ID, index, fields[0].ConfigType, "port", "30")
				if err != nil || len(changes) != 1 || changes[0].File != "services.scm" || string(changes[0].New) != strings.Replace(module, "(port 20)", "(port 30)", 1) {
					t.Fatalf("edit referenced instance: %v, %v", changes, err)
				}
			}
		}
		checked++
	}
	if checked != 2 {
		t.Fatalf("checked %d collections", checked)
	}
	added := src.inConfigSet("services")
	if !(added["demo-service-type"] || added["demo"]) || added["other-service-type"] || added["other"] {
		t.Fatalf("catalog status: %v", added)
	}
}
