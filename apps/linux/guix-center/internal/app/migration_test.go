package app

import (
	"os"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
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
	// 机器板块的编辑对象：档案是符号键的 alist，键数只记录不断言。
	var machine *config.Collection
	for i := range m.Collections {
		if m.Collections[i].Define == "%machine" {
			machine = &m.Collections[i]
		}
	}
	if machine == nil {
		t.Error("%machine collection missing from the model")
	} else {
		t.Logf("%%machine: file=%s kind=%s pairs=%d descriptor=%q title=%q", machine.File, machine.Kind, len(machine.Pairs), machine.Descriptor, machine.Title)
		if len(machine.Pairs) == 0 {
			t.Error("%machine collection has no pairs")
		}
	}
	// 复合值里的机器键：让我先看真机有哪些字段被扫描到。
	for i := range m.Fields {
		if refs := m.Fields[i].MachineRefsInComposite; len(refs) > 0 {
			t.Logf("composite machine refs %s: %v", m.Fields[i].ID, refs)
		}
	}
	for i := range m.Collections {
		for _, ms := range m.Collections[i].MachineSlices {
			t.Logf("machine slice %s: key=%s required=%v found=%v count=%d", m.Collections[i].ID, ms.Key, ms.Required, ms.Found, ms.Count)
		}
		c := &m.Collections[i]
		if c.Kind != config.FileSystems {
			continue
		}
		generated := 0
		hasBoot := false
		for _, entry := range c.FileSystems {
			if entry.ReadOnly {
				generated++
			}
			if entry.MountPoint == "/boot" {
				hasBoot = true
			}
		}
		t.Logf("file-systems %s entries=%d generated=%d", c.ID, len(c.FileSystems), generated)
		if c.Define == "%file-systems-config" && (len(c.FileSystems) < 17 || !hasBoot) {
			t.Errorf("file-systems %s entries=%d boot=%v", c.ID, len(c.FileSystems), hasBoot)
		}
	}
	// forkexec argv：真机上 mihomo 与 cpu-dma 应能解析成程序 + 参数。
	for i := range m.Fields {
		f := &m.Fields[i]
		if f.Argv == nil {
			continue
		}
		if strings.Contains(f.ID, "mihomo") || strings.Contains(f.ID, "cpu-dma") || strings.Contains(f.ID, "beesd") {
			t.Logf("argv %s: program=%q kind=%s args=%d", f.ID, f.Argv.Program.Text, f.Argv.Program.Kind, len(f.Argv.Args))
			for j, arg := range f.Argv.Args {
				t.Logf("  arg %d: %q kind=%s editable=%v", j, arg.Text, arg.Kind, arg.Editable)
			}
		}
	}
	// 列表形服务配置的可见条目数（环境变量服务约 40 对），只记录不断言。
	for ci := range m.Collections {
		c := &m.Collections[ci]
		for i := range c.Services {
			cfg := c.ServiceConfig(i)
			if cfg == nil {
				continue
			}
			count := len(cfg.Pairs) + len(cfg.Items)
			t.Logf("service config %s[%d] type=%s kind=%s entries=%d", c.ID, i, config.ServiceTypeName(c.Services[i]), cfg.Kind, count)
			if count == 0 {
				t.Errorf("service config %s[%d] has no entries", c.ID, i)
			}
		}
	}
}
