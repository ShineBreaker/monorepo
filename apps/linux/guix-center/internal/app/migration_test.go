package app

import (
	"os"
	"strings"
	"testing"
)

// 真实配置仓库的加载探针：只在 GC_REAL_REPO 指向存在目录时运行。
// 数字只记录不断言，供人工对照迁移进度；Open 失败才算失败。
func TestMigrationRepoLoads(t *testing.T) {
	root := os.Getenv("GC_REAL_REPO")
	if root == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	if _, err := os.Stat(root); err != nil {
		t.Skip("仓库不存在")
	}
	a := New()
	a.settings.RepoPath = root
	err := a.Open(root)
	if err != nil {
		t.Fatalf("Open real repo: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	if m == nil {
		t.Fatal("no model")
	}
	t.Logf("collections=%d fields=%d toggles=%d issues=%d",
		len(m.Collections), len(m.Fields), len(m.Toggles), len(m.Issues))
	for _, iss := range m.Issues {
		t.Logf("issue: %s: %s", iss.File, iss.Message)
	}
	// 包与服务集合数量是迁移完整性的直接指标
	pkgs, svcs := 0, 0
	for _, c := range m.Collections {
		switch c.Kind {
		case "packages":
			pkgs += len(c.Items)
		case "services":
			svcs += len(c.Services)
		}
	}
	t.Logf("package items=%d service entries=%d", pkgs, svcs)
	var kernelArg string
	for _, f := range m.Fields {
		if strings.Contains(f.ID, "kernel-arguments") {
			kernelArg = f.ID
			t.Logf("kernel-arguments: append=%v anchors=%d", f.Append, len(f.Anchors))
		}
	}
	if kernelArg == "" {
		t.Log("kernel-arguments not inferred as field (may live in modules)")
	}
}
