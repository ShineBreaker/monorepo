package config

import (
	"strings"
	"testing"
)

const factsCollID = "modules/system/facts.scm#%machine-facts"
const factArgsID = "modules/system/facts.scm#%fact-args"

// TestItemDocAlist 信息表每个键上方的 ;; 块是这个键的文档，多行保留。
func TestItemDocAlist(t *testing.T) {
	m := mustLoad(t, "testdata/itemdoc")
	if got := m.ItemDoc(factsCollID, 0); got != "ESP 的 vfat 短 UUID。\n本机 /dev/nvme0n1p1。" {
		t.Errorf("item 0 doc = %q", got)
	}
	if got := m.ItemDoc(factsCollID, 1); got != "明文 swap 分区 UUID，休眠镜像写在这里。" {
		t.Errorf("item 1 doc = %q", got)
	}
	if got := m.ItemDoc(factsCollID, 2); got != "" {
		t.Errorf("item 2 doc = %q，应为空", got)
	}
	// 条目注释不会把 define 文档（空行隔开）误收进来。
	if strings.Contains(m.ItemDoc(factsCollID, 0), "磁盘拓扑事实表") {
		t.Error("define 文档被误收进条目文档")
	}
}

// TestItemDocStrings 字符串清单条目同样解析。
func TestItemDocStrings(t *testing.T) {
	m := mustLoad(t, "testdata/itemdoc")
	if got := m.ItemDoc(factArgsID, 0); got != "休眠恢复位置。" {
		t.Errorf("doc = %q", got)
	}
	if got := m.ItemDoc(factArgsID, 1); got != "" {
		t.Errorf("item 1 doc = %q", got)
	}
}

// TestSetItemDocRewrite 改写已有块：新文本出现在写后文件里，旧文本消失。
func TestSetItemDocRewrite(t *testing.T) {
	m := mustLoad(t, "testdata/itemdoc")
	changes, err := m.SetItemDoc(factsCollID, 0, []string{"新说明第一行", "新说明第二行"})
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if !strings.Contains(text, ";; 新说明第一行\n    ;; 新说明第二行\n    (esp-uuid") {
		t.Errorf("改写后的块不对:\n%s", text)
	}
	if strings.Contains(text, "ESP 的 vfat 短 UUID") {
		t.Error("旧文档残留")
	}
	// 其他条目不动。
	if !strings.Contains(text, ";; 明文 swap 分区 UUID") {
		t.Error("相邻条目的注释被动了")
	}
}

// TestSetItemDocInsertDelete 无注释条目插入、再删除。
func TestSetItemDocInsertDelete(t *testing.T) {
	m := mustLoad(t, "testdata/itemdoc")
	changes, err := m.SetItemDoc(factsCollID, 2, []string{"btrfs 卷标说明。"})
	if err != nil {
		t.Fatal(err)
	}
	text := string(changes[0].New)
	if !strings.Contains(text, ";; btrfs 卷标说明。\n    (btrfs-label") {
		t.Errorf("插入后的块不对:\n%s", text)
	}
	m2 := mustLoad(t, "testdata/itemdoc")
	changes2, err := m2.SetItemDoc(factsCollID, 1, nil)
	if err != nil {
		t.Fatal(err)
	}
	text2 := string(changes2[0].New)
	if strings.Contains(text2, "明文 swap") {
		t.Error("删除后注释残留")
	}
	if !strings.Contains(text2, "(swap-uuid") {
		t.Error("条目本身被删了")
	}
}
