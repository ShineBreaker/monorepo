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
	"github.com/shinebreaker/guix-center/internal/sexp"
)

const (
	replicaConsoleID    = "modules/system/base-services.scm#%system-console-services"
	replicaMountID      = "modules/system/file-systems.scm#%bind-mounts"
	replicaFontSizeID   = "modules/system/base-services.scm#replica/%system-console-services/kmscon-configuration/font-size"
	replicaFontEngineID = "modules/system/base-services.scm#replica/%system-console-services/kmscon-configuration/font-engine"
	replicaTerminalID   = "modules/system/base-services.scm#replica/%system-console-services/kmscon-configuration/virtual-terminal"
	replicaGreeterID    = "modules/system/base-services.scm#%system-greeters"
	replicaGreeterEng   = "modules/system/base-services.scm#replica/%system-greeters/kmscon-configuration/font-engine"
)

// loadReplicaModule loads one module file as the only file under a fresh
// entry, so an edit can be written back and read as the model would see
// it on disk.
func loadReplicaModule(t *testing.T, rel, content string) *Model {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n(load \""+rel+"\")\n")
	writeTestFile(t, filepath.Join(dir, rel), content)
	return mustLoad(t, dir)
}

func itemValues(items []sexp.Item) []string {
	out := make([]string, 0, len(items))
	for _, item := range items {
		out = append(out, item.Value)
	}
	return out
}

func TestReplicaCollectionRecognition(t *testing.T) {
	m := mustLoad(t, "testdata/replica")

	tests := []struct {
		name  string
		id    string
		kind  Kind
		file  string
		def   string
		v     string
		head  string
		items string
	}{
		{
			name:  "services",
			id:    replicaConsoleID,
			kind:  Services,
			file:  "modules/system/base-services.scm",
			def:   "%system-console-services",
			v:     "tty",
			head:  "service",
			items: "tty2\ntty3\ntty4\ntty5\ntty6",
		},
		{
			name:  "file-systems",
			id:    replicaMountID,
			kind:  FileSystems,
			file:  "modules/system/file-systems.scm",
			def:   "%bind-mounts",
			v:     "dirs",
			head:  "file-system",
			items: "Downloads\nMusic",
		},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			c, err := m.Collection(test.id)
			if err != nil {
				t.Fatal(err)
			}
			if c.Kind != test.kind {
				t.Errorf("Kind = %s, want %s", c.Kind, test.kind)
			}
			if c.File != test.file || c.Define != test.def {
				t.Errorf("File/Define = %s/%s", c.File, c.Define)
			}
			if c.Replica == nil {
				t.Fatalf("Replica = nil, want the map loop")
			}
			if c.Replica.Var != test.v {
				t.Errorf("Var = %q, want %q", c.Replica.Var, test.v)
			}
			if c.Replica.Template.Head() != test.head {
				t.Errorf("Template = %q, want a %s form", c.Replica.Template.Head(), test.head)
			}
			if c.Replica.List != c.Node {
				t.Errorf("Replica.List 与集合的 Node 不是同一个节点")
			}
			if got := strings.Join(itemValues(c.Items), "\n"); got != test.items {
				t.Errorf("Items = %q, want %q", got, test.items)
			}
			if len(c.Services) != 0 {
				t.Errorf("Services = %d, want 0：模板不是实例", len(c.Services))
			}
		})
	}
}

func TestReplicaNotRecognized(t *testing.T) {
	m := mustLoad(t, "testdata/replica")
	for _, id := range []string{
		"modules/system/plain-map.scm#%console-titles",
		"modules/system/plain-map.scm#%variable-mounts",
	} {
		if m.collectionIndex(id) >= 0 {
			t.Errorf("%s 被识别为集合，但 lambda 体不是 service/file-system 或清单是变量", id)
		}
	}
}

func TestReplicaTemplateFields(t *testing.T) {
	m := mustLoad(t, "testdata/replica")

	fontSize := fieldByID(t, m, replicaFontSizeID)
	if fontSize.Type != Int || fontSize.Value != "24" {
		t.Errorf("font-size = %s %q, want int 24", fontSize.Type, fontSize.Value)
	}
	if fontSize.LoopVar || fontSize.Opaque {
		t.Errorf("font-size 不该是循环变量: %+v", fontSize)
	}
	if fontSize.ServiceType != "kmscon-service-type" {
		t.Errorf("ServiceType = %q", fontSize.ServiceType)
	}
	if got := strings.Join(fontSize.Path, "/"); got != "replica/%system-console-services/kmscon-configuration/font-size" {
		t.Errorf("Path = %q", got)
	}

	engine := fieldByID(t, m, replicaFontEngineID)
	if engine.Type != String || engine.Value != "pango" || engine.LoopVar {
		t.Errorf("font-engine = %+v", engine)
	}

	terminal := fieldByID(t, m, replicaTerminalID)
	if !terminal.LoopVar {
		t.Errorf("virtual-terminal 的 LoopVar = false, want true")
	}
	if !terminal.Opaque {
		t.Errorf("virtual-terminal 的 Opaque = false, want true：循环变量只读")
	}
	if terminal.Value != "tty" {
		t.Errorf("virtual-terminal Value = %q, want tty", terminal.Value)
	}

	// 循环变量位拒绝两种编辑入口。
	if _, err := m.SetReplicaField(replicaConsoleID, "kmscon-configuration", "virtual-terminal", `"tty7"`); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetReplicaField 循环变量 err = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.SetField(replicaTerminalID, "tty7"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetField 循环变量 err = %v, want ErrUnsupportedShape", err)
	}
}

func TestReplicaComputedFieldIsReadOnly(t *testing.T) {
	m := mustLoad(t, "testdata/replica")
	if _, err := m.Collection(replicaGreeterID); err != nil {
		t.Fatalf("计算字段的模板没有被识别: %v", err)
	}
	f := fieldByID(t, m, replicaGreeterEng)
	if !f.Opaque {
		t.Errorf("font-engine 的 Opaque = false, want true")
	}
	if f.LoopVar {
		t.Errorf("font-engine 不是循环变量")
	}
	if _, err := m.SetReplicaField(replicaGreeterID, "kmscon-configuration", "font-engine", `"pango"`); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetReplicaField err = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.SetField(replicaGreeterEng, "pango"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("SetField err = %v, want ErrUnsupportedShape", err)
	}
}

func TestSetReplicaField(t *testing.T) {
	m := mustLoad(t, "testdata/replica")
	changes, err := m.SetReplicaField(replicaConsoleID, "kmscon-configuration", "font-size", "18")
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d, want 1", len(changes))
	}
	change := changes[0]
	if change.File != "modules/system/base-services.scm" {
		t.Errorf("File = %q", change.File)
	}
	if change.Source != replicaFontSizeID {
		t.Errorf("Source = %q, want %q", change.Source, replicaFontSizeID)
	}
	checkValidChange(t, change)
	got := string(change.New)
	if !strings.Contains(got, "(font-size 18)") {
		t.Errorf("模板没有改为 18:\n%s", got)
	}
	if strings.Contains(got, "(font-size 24)") {
		t.Errorf("旧值还在:\n%s", got)
	}
	// 模板其他字段与实例清单不受影响。
	if !strings.Contains(got, `(virtual-terminal tty)`) || !strings.Contains(got, `(font-engine "pango")`) {
		t.Errorf("同记录的别名或循环变量被改动:\n%s", got)
	}
	if !strings.Contains(got, `'("tty2" "tty3" "tty4" "tty5" "tty6")`) {
		t.Errorf("实例清单被改动:\n%s", got)
	}

	// Round-trip：写入后的文件重新加载，字段与循环变量都还是原值。
	after := loadReplicaModule(t, "modules/system/base-services.scm", got)
	fontSize := fieldByID(t, after, replicaFontSizeID)
	if fontSize.Type != Int || fontSize.Value != "18" {
		t.Errorf("回读 font-size = %s %q", fontSize.Type, fontSize.Value)
	}
	terminal := fieldByID(t, after, replicaTerminalID)
	if !terminal.LoopVar || terminal.Value != "tty" {
		t.Errorf("回读 virtual-terminal = %+v", terminal)
	}

	// 字符串字段照同一语义替换。
	engine, err := m.SetReplicaField(replicaConsoleID, "kmscon-configuration", "font-engine", `"terminus"`)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(engine[0].New), `(font-engine "terminus")`) {
		t.Errorf("font-engine 没有替换:\n%s", engine[0].New)
	}
	reloaded := loadReplicaModule(t, "modules/system/base-services.scm", string(engine[0].New))
	if f := fieldByID(t, reloaded, replicaFontEngineID); f.Value != "terminus" {
		t.Errorf("回读 font-engine = %q", f.Value)
	}
}

func TestSetReplicaFieldErrors(t *testing.T) {
	m := mustLoad(t, "testdata/replica")
	tests := []struct {
		name       string
		collID     string
		configType string
		field      string
		value      string
		want       error
	}{
		{"type-mismatch", replicaConsoleID, "kmscon-configuration", "font-size", `"big"`, errs.ErrValidation},
		{"missing-field", replicaConsoleID, "kmscon-configuration", "mouse-wheel", "1", errs.ErrNotFound},
		{"missing-record", replicaConsoleID, "other-configuration", "font-size", "1", errs.ErrNotFound},
		{"bad-name", replicaConsoleID, "kmscon-configuration", "font size", "1", errs.ErrValidation},
		{"not-a-replica", "modules/system/plain-map.scm#%data-dirs", "x-configuration", "a", "1", errs.ErrUnsupportedShape},
		{"empty-value", replicaConsoleID, "kmscon-configuration", "font-size", "  ", errs.ErrValidation},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			_, err := m.SetReplicaField(test.collID, test.configType, test.field, test.value)
			if !errors.Is(err, test.want) {
				t.Errorf("err = %v, want %v", err, test.want)
			}
		})
	}
}

func TestReplicaInstanceEdits(t *testing.T) {
	m := mustLoad(t, "testdata/replica")

	// 追加一个实例名：清单是 (quote (…))，落点在引号内的列表。
	changes, err := m.AddString(replicaConsoleID, "tty7")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `'("tty2" "tty3" "tty4" "tty5" "tty6" "tty7")`) {
		t.Errorf("实例清单没有追加:\n%s", got)
	}
	if !strings.Contains(got, "(font-size 24)") {
		t.Errorf("追加实例动了模板:\n%s", got)
	}
	checkValidChange(t, changes[0])
	after := loadReplicaModule(t, "modules/system/base-services.scm", got)
	c, err := after.Collection(replicaConsoleID)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(itemValues(c.Items), " "); got != "tty2 tty3 tty4 tty5 tty6 tty7" {
		t.Errorf("回读实例 = %q", got)
	}

	// 移除第一个实例：清单剩下 tty3 起。
	removed, err := m.RemoveItem(replicaConsoleID, 0)
	if err != nil {
		t.Fatal(err)
	}
	got = string(removed[0].New)
	if !strings.Contains(got, `'("tty3" "tty4" "tty5" "tty6")`) {
		t.Errorf("tty2 没有从实例清单移除:\n%s", got)
	}
	checkValidChange(t, removed[0])
	after = loadReplicaModule(t, "modules/system/base-services.scm", got)
	c, _ = after.Collection(replicaConsoleID)
	if got := strings.Join(itemValues(c.Items), " "); got != "tty3 tty4 tty5 tty6" {
		t.Errorf("回读实例 = %q", got)
	}
}

func TestReplicaInstanceEditsListForm(t *testing.T) {
	m := mustLoad(t, "testdata/replica")

	changes, err := m.AddString(replicaMountID, "Pictures")
	if err != nil {
		t.Fatal(err)
	}
	got := string(changes[0].New)
	if !strings.Contains(got, `(list "Downloads" "Music" "Pictures")`) {
		t.Errorf("(list …) 形式的实例清单没有追加:\n%s", got)
	}
	checkValidChange(t, changes[0])
	after := loadReplicaModule(t, "modules/system/file-systems.scm", got)
	c, err := after.Collection(replicaMountID)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(itemValues(c.Items), " "); got != "Downloads Music Pictures" {
		t.Errorf("回读实例 = %q", got)
	}

	removed, err := m.RemoveItem(replicaMountID, 1)
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(string(removed[0].New), `"Music"`) {
		t.Errorf("Music 还在:\n%s", removed[0].New)
	}
	after = loadReplicaModule(t, "modules/system/file-systems.scm", string(removed[0].New))
	c, _ = after.Collection(replicaMountID)
	if got := strings.Join(itemValues(c.Items), " "); got != "Downloads" {
		t.Errorf("回读实例 = %q", got)
	}
}

func TestReplicaInstanceEditErrors(t *testing.T) {
	m := mustLoad(t, "testdata/replica")
	if _, err := m.RemoveItem(replicaConsoleID, 5); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("RemoveItem 越界 err = %v, want ErrNotFound", err)
	}
	if _, err := m.RemoveItem(replicaConsoleID, -1); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("RemoveItem 负数 err = %v, want ErrNotFound", err)
	}
}
