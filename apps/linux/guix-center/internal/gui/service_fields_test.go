// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/config"
)

func TestServiceConfigType(t *testing.T) {
	tests := map[string]string{
		"openssh-service-type":                    "openssh-configuration",
		"home-environment-variables-service-type": "home-environment-variables-configuration",
		"openssh-configuration":                   "",
		"":                                        "",
	}
	for name, want := range tests {
		if got := serviceConfigType(name); got != want {
			t.Errorf("serviceConfigType(%q) = %q, want %q", name, got, want)
		}
	}
}

// TestSchemaFieldList pins the bare-entry path: every schema field comes
// back with its default, marked unset but still carrying the service
// coordinates an edit needs to create the record.
func TestSchemaFieldList(t *testing.T) {
	schema := &channeldb.Service{
		Name:       "openssh",
		ConfigType: "openssh-configuration",
		Fields: []channeldb.ServiceField{
			{Name: "port-number", Type: "int", Default: "22", HasDefault: true},
			{Name: "password-authentication?", Type: "bool", Default: "#t", HasDefault: true},
			{Name: "", Type: "string"},
			{Name: "innert", Type: "string"},
		},
	}
	fields := schemaFieldList(schema, map[string]config.Field{}, "coll", 2, "openssh-configuration")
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

	set := map[string]config.Field{"port-number": {ID: "file#service/openssh-service-type/openssh-configuration/port-number", Value: "2222", Type: config.Int}}
	fields = schemaFieldList(schema, set, "coll", 0, "openssh-configuration")
	if !fields[0].IsSet || fields[0].Value != "2222" || fields[0].ID == "" {
		t.Errorf("已写字段 = %+v", fields[0])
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
