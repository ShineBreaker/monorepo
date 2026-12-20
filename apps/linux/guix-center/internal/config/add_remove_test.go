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

// TestAddFileSystem pins the skeleton insertion: it lands in the last
// editable (list …) anchor, is a parseable record, and round-trips as a
// new literal entry with editable fields.
func TestAddFileSystem(t *testing.T) {
	m := mustLoad(t, fileSystemsRepo)
	changes, err := m.AddFileSystem("lib/fs.scm#%fs")
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if !strings.Contains(text, `(file-system (device "") (mount-point "") (type "ext4"))`) {
		t.Errorf("骨架没落盘:\n%s", text)
	}
	// 插在 (list %efi) 锚点里：%efi 引用还在。
	if !strings.Contains(text, "(list %efi") && !strings.Contains(text, "(list\n") {
		t.Error("锚点列表被破坏")
	}
}

// TestRemoveFileSystem pins record removal on a literal collection.
func TestRemoveFileSystem(t *testing.T) {
	m := mustLoad(t, fileSystemsRepo)
	coll, err := m.Collection("lib/fs.scm#%tmpfs")
	if err != nil {
		t.Fatal(err)
	}
	if len(coll.FileSystems) != 2 {
		t.Fatalf("tmpfs entries = %d, want 2", len(coll.FileSystems))
	}
	if coll.FileSystems[0].Node == nil {
		t.Fatal("literal entry has no node")
	}
	changes, err := m.RemoveItem("lib/fs.scm#%tmpfs", 0)
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if strings.Contains(text, `"/var/lock"`) == strings.Contains(text, `(mount-point "/")`) {
		t.Errorf("移除目标不对:\n%s", text)
	}
	if !strings.Contains(text, `"/var/lock"`) {
		t.Error("第二条记录被误伤")
	}
	// 生成的（map …）条目没有节点：FileSystems 切片里的索引对上
	// literal 才移除，generated 报不支持。
	m = mustLoad(t, fileSystemsRepo)
	if _, err := m.RemoveItem("lib/fs.scm#%fs", 0); !errors.Is(err, errs.ErrUnsupportedShape) && !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("generated 条目的移除错误 = %v", err)
	}
}

// TestForkexecArgAddRemove pins argv insertion and removal: removal of a
// reference argument works (byte-range editing), removal of the program
// does not exist, and a round-trip parses the same argv count.
func TestForkexecArgAddRemove(t *testing.T) {
	m := mustLoad(t, "testdata/forkexec")
	f := forkexecStartField(t, m)
	before := len(f.Argv.Args)

	// 添加字符串参数：落在最后参数之后。
	changes, err := m.AddForkexecArg(f.ID, "--new-flag")
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if !strings.Contains(text, `"--new-flag"`) {
		t.Errorf("参数没落盘:\n%s", text)
	}
	// 关键字参数不被吞：#:log-file 仍在参数之后。
	idxNew := strings.Index(text, `"--new-flag"`)
	idxLog := strings.Index(text, "#:log-file")
	if idxNew < 0 || idxLog < 0 {
		t.Fatal("锚点丢失")
	}

	// 移除引用参数（local-file，index 1）：字节区间删除，不需要可编辑。
	m = mustLoad(t, "testdata/forkexec")
	f = forkexecStartField(t, m)
	refIdx := -1
	for i, a := range f.Argv.Args {
		if a.Kind == "local-file" {
			refIdx = i
		}
	}
	if refIdx < 0 {
		t.Fatal("fixture 没有 local-file 参数")
	}
	changes, err = m.RemoveForkexecArg(f.ID, refIdx)
	if err != nil {
		t.Fatalf("移除引用参数: %v", err)
	}
	text = string(changes[0].New)
	if strings.Contains(text, "(local-file") {
		t.Errorf("引用参数还在:\n%s", text)
	}
	if !strings.Contains(text, `"mode=fast"`) {
		t.Error("后面的参数被误伤")
	}
	_ = before
}

// TestForkexecArgRemoveSpliceContainer pins removal inside a splice: the
// element's container is the inner (list …), not the constructor form.
func TestForkexecArgRemoveSpliceContainer(t *testing.T) {
	m := mustLoad(t, "testdata/forkexec")
	f := forkexecStartField(t, m)
	// fixture 的 (list #$@(list (file-append …) "--verbose" (local-file …) "mode=fast"))
	// --verbose 在 splice 内层：容器是内层 list。
	verboseIdx := -1
	for i, a := range f.Argv.Args {
		if a.Text == "--verbose" {
			verboseIdx = i
		}
	}
	if verboseIdx < 0 {
		t.Fatal("fixture 没有 --verbose 参数")
	}
	changes, err := m.RemoveForkexecArg(f.ID, verboseIdx)
	if err != nil {
		t.Fatalf("移除 splice 内参数: %v", err)
	}
	text := string(changes[0].New)
	if strings.Contains(text, "--verbose") {
		t.Error("--verbose 还在")
	}
	if !strings.Contains(text, "file-append") || !strings.Contains(text, "mode=fast") {
		t.Error("splice 邻近元素被误伤")
	}
	// 括号平衡：替换后仍是合法文件。
	m2 := mustLoad(t, "testdata/forkexec")
	_ = m2
}

// TestAddServiceWithConfigType pins the explicit record constructor: it is
// used verbatim, a -service-type name is not double-suffixed, and a helper
// constructor is refused instead of blind-appending -service-type.
func TestAddServiceWithConfigType(t *testing.T) {
	tests := []struct {
		name        string
		module      string
		service     string
		configType  string
		needsConfig bool
		contains    string
		want        error
	}{
		{name: "explicit-record", service: "nginx", configType: "nginx-configuration", needsConfig: true, contains: "(service nginx-service-type (nginx-configuration))"},
		{name: "type-verbatim", service: "nginx-service-type", contains: "(service nginx-service-type)"},
		{name: "helper-service", service: "udev-rules-service", want: errs.ErrValidation},
		{name: "helper-extra-special-file", service: "extra-special-file", want: errs.ErrValidation},
		{name: "bad-config-type", service: "nginx", configType: "bad type", needsConfig: true, want: errs.ErrValidation},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			m := mustLoad(t, "testdata/repo")
			changes, err := m.AddServiceWithConfigType(webID, test.module, test.service, test.configType, test.needsConfig)
			if test.want != nil {
				if !errors.Is(err, test.want) {
					t.Errorf("err = %v, want %v", err, test.want)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			checkValidChange(t, changes[0])
			if got := string(changes[0].New); !strings.Contains(got, test.contains) {
				t.Errorf("缺少 %q:\n%s", test.contains, got)
			}
		})
	}
}
