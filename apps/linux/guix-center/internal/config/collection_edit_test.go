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

// bootArgsID 是 testdata/repo 的独立字符串集合。
const bootArgsID = "modules/system/kernel.scm#%boot-arguments"

func writeAndReload(t *testing.T, m *Model, changes []Change) {
	t.Helper()
	root := m.Repo.Root
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	repo, err := Open(root)
	if err != nil {
		t.Fatal(err)
	}
	reloaded, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	*m = *reloaded
}

func collectionOfID(t *testing.T, m *Model, id string) *Collection {
	t.Helper()
	for i := range m.Collections {
		if m.Collections[i].ID == id {
			return &m.Collections[i]
		}
	}
	t.Fatalf("集合 %s 不存在", id)
	return nil
}

func TestCollectionSetItemString(t *testing.T) {
	m := mustLoad(t, copyRepo(t, "testdata/repo"))
	col := collectionOfID(t, m, bootArgsID)
	if len(col.Items) < 2 {
		t.Fatalf("fixture 条目不足: %d", len(col.Items))
	}
	changes, err := m.CollectionSetItem(bootArgsID, 0, "loglevel=0")
	if err != nil {
		t.Fatal(err)
	}
	writeAndReload(t, m, changes)
	col = collectionOfID(t, m, bootArgsID)
	if col.Items[0].Value != "loglevel=0" {
		t.Fatalf("改写未生效: %q", col.Items[0].Value)
	}
	// 第二项不动。
	if col.Items[1].Value != "splash" {
		t.Fatalf("第二项被波及: %q", col.Items[1].Value)
	}
	// 数据保持字符串引号。
	data := string(m.Files[col.File].Data)
	if !strings.Contains(data, `"loglevel=0"`) {
		t.Fatalf("写回丢失引号: %s", data)
	}
}

func TestCollectionSetItemForeign(t *testing.T) {
	m := mustLoad(t, copyRepo(t, "testdata/repo"))
	// 装配集合里经由符号引用而来的条目是 foreign：不属于本集合编辑。
	// 这里没有 foreign fixture，只验证越界与类型约束。
	if _, err := m.CollectionSetItem(bootArgsID, 99, "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("越界应报 ErrNotFound，实际: %v", err)
	}
}

func TestCollectionSetItemValidation(t *testing.T) {
	m := mustLoad(t, copyRepo(t, "testdata/repo"))
	// 字符串条目任意文本都合法（会重新加引号），空文本拒绝。
	if _, err := m.CollectionSetItem(bootArgsID, 0, "  "); err == nil {
		t.Fatal("空文本应被拒绝")
	}
}

func TestCollectionMoveItem(t *testing.T) {
	m := mustLoad(t, copyRepo(t, "testdata/repo"))
	changes, err := m.CollectionMoveItem(bootArgsID, 1, 0)
	if err != nil {
		t.Fatal(err)
	}
	writeAndReload(t, m, changes)
	col := collectionOfID(t, m, bootArgsID)
	if col.Items[0].Value != "splash" || col.Items[1].Value != "quiet" {
		t.Fatalf("顺序未交换: %q %q", col.Items[0].Value, col.Items[1].Value)
	}
}

func TestCollectionMoveAcrossListsRejected(t *testing.T) {
	m := mustLoad(t, copyRepo(t, "testdata/repo"))
	// %system-kernel-arguments 在 append fixture 里？testdata/repo 没有
	// append 形状的独立 strings 集合，跨清单拒绝用 sysctl alist 验证
	// 类型约束。
	if _, err := m.CollectionMoveItem("modules/system/kernel.scm#%sysctl", 0, 1); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Fatalf("alist 不支持排序，应报 ErrUnsupportedShape，实际: %v", err)
	}
}
