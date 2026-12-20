// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
)

func openFixture(t *testing.T) (*App, string) {
	t.Helper()
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(a.WaitIdle)
	return a, root
}

// 模型加载的文件、入口里的非集合 define 和模型根本没加载的文件走同一条
// 路径：行号来自文件本身，按源码顺序。
func TestSourceFileLocations(t *testing.T) {
	a, root := openFixture(t)
	extra := ";; 文档\n(define-public %extra-packages\n  (list \"ripgrep\"))\n\n(define %helper 1)\n"
	if err := os.WriteFile(filepath.Join(root, "modules/extra.scm"), []byte(extra), 0o644); err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		path string
		want []config.DefineLocation
	}{
		{"模型加载的模块文件", "modules/packages/base.scm", []config.DefineLocation{
			{File: "modules/packages/base.scm", Define: "%packages-base", Line: 4, EndLine: 7},
		}},
		{"入口的非集合 %system", "config.scm", []config.DefineLocation{
			{File: "config.scm", Define: "%system", Line: 7, EndLine: 12},
		}},
		{"模型未加载的文件", "modules/extra.scm", []config.DefineLocation{
			{File: "modules/extra.scm", Define: "%extra-packages", Line: 2, EndLine: 3},
			{File: "modules/extra.scm", Define: "%helper", Line: 5, EndLine: 5},
		}},
		{"没有 define 的文件", "channels.scm", nil},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			text, locs, err := a.SourceFileLocations(tt.path)
			if err != nil {
				t.Fatalf("SourceFileLocations: %v", err)
			}
			onDisk, err := os.ReadFile(filepath.Join(root, tt.path))
			if err != nil {
				t.Fatal(err)
			}
			if text != string(onDisk) {
				t.Errorf("返回内容与磁盘不一致")
			}
			if len(locs) != len(tt.want) {
				t.Fatalf("got %v, want %v", locs, tt.want)
			}
			for i, w := range tt.want {
				if locs[i].File != w.File || locs[i].Define != w.Define || locs[i].Line != w.Line || locs[i].EndLine != w.EndLine {
					t.Errorf("[%d] = %+v, want %+v", i, locs[i], w)
				}
				if !strings.HasPrefix(string(onDisk[locs[i].Start:locs[i].End]), "(define") {
					t.Errorf("[%d] Start/End 不是 define 的字节区间", i)
				}
			}
			// SourceFile 是同一份数据的名字列表，保持向后兼容。
			_, names, err := a.SourceFile(tt.path)
			if err != nil {
				t.Fatalf("SourceFile: %v", err)
			}
			if len(names) != len(locs) {
				t.Fatalf("SourceFile names %v, want %d", names, len(locs))
			}
			for i := range names {
				if names[i] != locs[i].Define {
					t.Errorf("names[%d] = %q, want %q", i, names[i], locs[i].Define)
				}
			}
		})
	}
}

func TestSourceFileErrors(t *testing.T) {
	a, _ := openFixture(t)
	for _, path := range []string{"nope.scm", "modules", "..", "../config.scm", "/etc/passwd", "config.scm/"} {
		if _, _, err := a.SourceFile(path); err == nil {
			t.Errorf("SourceFile(%q) = nil error, want error", path)
		}
	}
	closed := New()
	if _, _, err := closed.SourceFile("config.scm"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未打开仓库 = %v, want ErrNotFound", err)
	}
}

func TestAppLocate(t *testing.T) {
	a, root := openFixture(t)
	entry, err := os.ReadFile(filepath.Join(root, "config.scm"))
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		name string
		got  func() (config.DefineLocation, bool)
		want config.DefineLocation
		text string
	}{
		{"LocateDefine 集合", func() (config.DefineLocation, bool) { return a.LocateDefine("%packages-base") },
			config.DefineLocation{File: "modules/packages/base.scm", Define: "%packages-base", Line: 4, EndLine: 7}, ""},
		{"LocateDefine 非集合", func() (config.DefineLocation, bool) { return a.LocateDefine("%system") },
			config.DefineLocation{File: "config.scm", Define: "%system", Line: 7, EndLine: 12}, ""},
		{"LocateCollection 集合", func() (config.DefineLocation, bool) {
			return a.LocateCollection("modules/services/base.scm#%services-base")
		},
			config.DefineLocation{File: "modules/services/base.scm", Define: "%services-base", Line: 4, EndLine: 5}, ""},
		{"LocateCollection file#define", func() (config.DefineLocation, bool) { return a.LocateCollection("config.scm#%system") },
			config.DefineLocation{File: "config.scm", Define: "%system", Line: 7, EndLine: 12}, ""},
		{"LocateField", func() (config.DefineLocation, bool) { return a.LocateField("config.scm#define/%system/host-name") },
			config.DefineLocation{File: "config.scm", Define: "", Line: 9, EndLine: 9}, `"fixture"`},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, ok := tt.got()
			if !ok {
				t.Fatal("ok = false")
			}
			if got.File != tt.want.File || got.Define != tt.want.Define || got.Line != tt.want.Line || got.EndLine != tt.want.EndLine {
				t.Errorf("= %+v, want %+v", got, tt.want)
			}
			if tt.text != "" && string(entry[got.Start:got.End]) != tt.text {
				t.Errorf("字节区间 = %q, want %q", entry[got.Start:got.End], tt.text)
			}
		})
	}
	misses := []struct {
		name string
		got  func() bool
	}{
		{"LocateDefine", func() bool { _, ok := a.LocateDefine("nope"); return ok }},
		{"LocateCollection", func() bool { _, ok := a.LocateCollection("config.scm#nope"); return ok }},
		{"LocateField", func() bool { _, ok := a.LocateField("config.scm#define/%system/nope"); return ok }},
	}
	for _, tt := range misses {
		if tt.got() {
			t.Errorf("%s 对不存在的目标应返回 false", tt.name)
		}
	}
	closed := New()
	if _, ok := closed.LocateDefine("%system"); ok {
		t.Error("未打开仓库的 LocateDefine 应返回 false")
	}
	if _, ok := closed.LocateCollection("config.scm#%system"); ok {
		t.Error("未打开仓库的 LocateCollection 应返回 false")
	}
	if _, ok := closed.LocateField("config.scm#define/%system/host-name"); ok {
		t.Error("未打开仓库的 LocateField 应返回 false")
	}
}

// 「文件#define」不是集合时 ReplaceSnippetRenaming 也要走完：不改名直写；
// 改名先重写所有引用（含入口末尾的 %system）再替换本体。
func TestReplaceSnippetRenamingFileDefine(t *testing.T) {
	snippet := func(t *testing.T, a *App) string {
		t.Helper()
		src, err := a.Model().SourceSnippet("config.scm#%system")
		if err != nil {
			t.Fatalf("SourceSnippet: %v", err)
		}
		return src
	}
	t.Run("不改名", func(t *testing.T) {
		a, root := openFixture(t)
		edited := strings.Replace(snippet(t, a), `"fixture"`, `"renamed"`, 1)
		if err := a.ReplaceSnippetRenaming("config.scm#%system", edited); err != nil {
			t.Fatalf("ReplaceSnippetRenaming: %v", err)
		}
		data, err := os.ReadFile(filepath.Join(root, "config.scm"))
		if err != nil {
			t.Fatal(err)
		}
		if !strings.Contains(string(data), `(host-name "renamed")`) {
			t.Errorf("未写入磁盘:\n%s", data)
		}
	})
	t.Run("改名", func(t *testing.T) {
		a, root := openFixture(t)
		edited := strings.Replace(snippet(t, a), "define %system", "define %my-system", 1)
		if err := a.ReplaceSnippetRenaming("config.scm#%system", edited); err != nil {
			t.Fatalf("ReplaceSnippetRenaming: %v", err)
		}
		data, err := os.ReadFile(filepath.Join(root, "config.scm"))
		if err != nil {
			t.Fatal(err)
		}
		text := string(data)
		if !strings.Contains(text, "(define %my-system") || !strings.HasSuffix(text, "%my-system\n") {
			t.Errorf("改名未落盘:\n%s", text)
		}
		if strings.Contains(text, "%system") {
			t.Errorf("旧名仍在磁盘:\n%s", text)
		}
		if loc, ok := a.LocateCollection("config.scm#%my-system"); !ok || loc.Define != "%my-system" {
			t.Errorf("改名后应能定位新 define: %+v %v", loc, ok)
		}
	})
	t.Run("不存在", func(t *testing.T) {
		a, _ := openFixture(t)
		if err := a.ReplaceSnippetRenaming("config.scm#nope", "(define nope 1)"); !errors.Is(err, errs.ErrNotFound) {
			t.Errorf("= %v, want ErrNotFound", err)
		}
	})
}
