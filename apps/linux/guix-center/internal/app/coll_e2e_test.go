package app

import (
	"os"
	"path/filepath"
	"testing"
)

func TestCollectionEditRealRepo(t *testing.T) {
	src := os.ExpandEnv("$HOME/Projects/dotfiles/guix/Guix-configs")
	if _, err := os.Stat(filepath.Join(src, "config.scm")); err != nil {
		t.Skip("没有真实仓库")
	}
	dst := t.TempDir()
	if err := os.CopyFS(dst, os.DirFS(src)); err != nil {
		t.Fatal(err)
	}
	a := New()
	if err := a.Open(dst); err != nil {
		t.Fatal(err)
	}
	a.WaitIdle()
	m := a.Model()
	if m == nil {
		t.Fatal("模型为空")
	}
	// 找内核参数集合
	target := ""
	for _, c := range m.Collections {
		if string(c.Kind) == "strings" && len(c.Items) >= 3 {
			target = c.ID
			t.Logf("用集合 %s（%d 项）", target, len(c.Items))
			break
		}
	}
	if target == "" {
		t.Skip("没有 strings 集合")
	}
	// 改写第一项再写回：往返后文件其他字节不变
	before, _ := os.ReadFile(filepath.Join(dst, "lib/system/kernel.scm"))
	m2 := a.Model()
	_ = m2
	var first string
	for _, c := range a.Model().Collections {
		if c.ID == target {
			first = c.Items[0].Value
		}
	}
	if err := a.CollectionSetItem(target, 0, first+"-x"); err != nil {
		t.Fatalf("改写失败: %v", err)
	}
	a.WaitIdle()
	if err := a.CollectionSetItem(target, 0, first); err != nil {
		t.Fatalf("写回失败: %v", err)
	}
	a.WaitIdle()
	after, _ := os.ReadFile(filepath.Join(dst, "lib/system/kernel.scm"))
	if string(before) != string(after) {
		t.Fatal("往返写字节不一致")
	}
	// 排序：同清单内交换再换回
	if err := a.CollectionMoveItem(target, 1, 0); err != nil {
		t.Logf("排序（可能跨清单失败关闭）: %v", err)
	} else {
		a.WaitIdle()
		if err := a.CollectionMoveItem(target, 0, 1); err != nil {
			t.Fatalf("换回失败: %v", err)
		}
		a.WaitIdle()
		final, _ := os.ReadFile(filepath.Join(dst, "lib/system/kernel.scm"))
		if string(before) != string(final) {
			t.Fatal("排序往返字节不一致")
		}
	}
}
