// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// assetDigest 是 AssetRef 的可比较投影：节点指针不进断言，行号、路径与
// 位标记进，缺省行号 0 表示不断言行号。
type assetDigest struct {
	Kind       AssetKind
	SourceFile string
	Line       int
	TargetPath string
	Exists     bool
	IsDir      bool
	Executable bool
	Name       string
	InlineText string
	Resolved   bool
}

func digestAssets(refs []AssetRef) []assetDigest {
	out := make([]assetDigest, 0, len(refs))
	for _, r := range refs {
		out = append(out, assetDigest{
			Kind:       r.Kind,
			SourceFile: r.SourceFile,
			Line:       r.Line,
			TargetPath: r.TargetPath,
			Exists:     r.Exists,
			IsDir:      r.IsDir,
			Executable: r.Executable,
			Name:       r.Name,
			InlineText: r.InlineText,
			Resolved:   r.Resolved,
		})
	}
	return out
}

// checkAssets 逐条比对投影，Line 为 0 的期望不校验行号。
func checkAssets(t *testing.T, got, want []assetDigest) {
	t.Helper()
	if len(got) != len(want) {
		t.Fatalf("资产 %d 条，want %d:\n got %+v\nwant %+v", len(got), len(want), got, want)
	}
	for i := range want {
		g, w := got[i], want[i]
		if w.Line == 0 {
			g.Line = 0
		}
		if g != w {
			t.Errorf("资产 %d = %+v, want %+v", i, g, w)
		}
	}
}

// writeAssetRepo 写一个临时配置仓库；scripts 里的路径额外加执行位。
func writeAssetRepo(t *testing.T, files map[string]string, scripts ...string) string {
	t.Helper()
	root := t.TempDir()
	for rel, text := range files {
		writeTestFile(t, filepath.Join(root, rel), text)
	}
	for _, rel := range scripts {
		path := filepath.Join(root, rel)
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte("#!/bin/sh\n"), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.Chmod(path, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	return root
}

const assetEntry = `(use-modules (gnu))

(define %services
  (list (simple-service 'demo demo-service-type
          (list (local-file "files/scripts/demo.sh")
                (local-file "../../outside.sh")))))

(%system)
`

// TestExtractAssetsLocalFile 覆盖字面 local-file：按源文件目录解析、探测
// 存在性与执行位，越出仓库根的路径只留原文。
func TestExtractAssetsLocalFile(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{"config.scm": assetEntry}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 5, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 6, Name: `"../../outside.sh"`, Resolved: false},
	})
}

// TestExtractAssetsModuleRelative 覆盖跨文件：local-file 按定义所在模块的
// 目录解析，%repo-file 始终按仓库根解析。
func TestExtractAssetsModuleRelative(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(use-modules (gnu))
(load "modules/assets.scm")
(define %system (operating-system (host-name "x")))
%system
`,
		"modules/assets.scm": `(define %module-assets
  (list (local-file "demo.sh")
        (%repo-file "files/scripts/demo.sh")
        (%repo-file "../../etc/passwd")))
`,
	}, "modules/demo.sh", "files/scripts/demo.sh")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("modules/assets.scm", m.Files["modules/assets.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "modules/assets.scm", Line: 2, TargetPath: "modules/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
		{Kind: AssetLocalFile, SourceFile: "modules/assets.scm", Line: 3, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
		{Kind: AssetLocalFile, SourceFile: "modules/assets.scm", Line: 4, Name: `"../../etc/passwd"`, Resolved: false},
	})
}

// TestExtractAssetsMachineFold 覆盖 assume-source-relative-file-name 与机器
// 档案字符串标量的静态折叠。
func TestExtractAssetsMachineFold(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(use-modules (gnu))
(load "machines.scm")
(load "assets.scm")
(define %system (operating-system (host-name "x")))
%system
`,
		"machines.scm": `(define %machine-id "redmi")

(load (string-append (dirname (current-filename))
                     "/machines/" %machine-id ".scm"))
`,
		"machines/redmi.scm": `(define %machine
  '((id . "redmi")
    (assets-dir . "files/scripts")))
`,
		"assets.scm": `(define %assets
  (list (local-file (assume-source-relative-file-name
                     (string-append (machine-ref 'assets-dir) "/demo.sh")))
        (local-file (string-append (machine-required 'assets-dir) "/missing.sh"))))
`,
	}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("assets.scm", m.Files["assets.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "assets.scm", Line: 2, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
		{Kind: AssetLocalFile, SourceFile: "assets.scm", Line: 4, TargetPath: "files/scripts/missing.sh",
			Name: "missing.sh", Resolved: true},
	})
	if missing := m.MissingAssets(); len(missing) != 1 || missing[0].TargetPath != "files/scripts/missing.sh" {
		t.Errorf("MissingAssets = %+v, want 缺 missing.sh", missing)
	}
}

// TestExtractAssetsDynamicPath 覆盖折叠不出的计算路径：标记动态，保留原文。
func TestExtractAssetsDynamicPath(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(use-modules (gnu))
(define %services
  (list (local-file (string-append (getenv "ASSET_DIR") "/x.sh"))))
%system
`,
	})
	m := mustLoad(t, root)
	got := m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root)
	if len(got) != 1 {
		t.Fatalf("资产 %+v, want 1 条", got)
	}
	ref := got[0]
	if ref.Kind != AssetLocalFile || ref.Resolved || ref.TargetPath != "" || ref.Exists {
		t.Errorf("动态路径 = %+v, want 未解析的 local-file", ref)
	}
	if !strings.Contains(ref.Name, `(getenv "ASSET_DIR")`) {
		t.Errorf("Name = %q, want 原文摘要", ref.Name)
	}
	if missing := m.MissingAssets(); len(missing) != 0 {
		t.Errorf("动态路径不该出现在 MissingAssets: %+v", missing)
	}
}

// TestExtractAssetsInlineFiles 覆盖 plain-file / program-file / computed-file：
// 三种内嵌文件各记一条，正文里的 local-file 继续递归。
func TestExtractAssetsInlineFiles(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(use-modules (gnu))
(define %files
  (list (plain-file "motd" "hello\n")
        (program-file "run"
                      #~(begin
                          (invoke #$(local-file "files/scripts/demo.sh"))))
        (computed-file "dyn"
                       #~(begin (display "x")))
        (plain-file "computed" (string-append "a" "b"))))
%files
`,
	}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	refs := m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root)
	checkAssets(t, digestAssets(refs), []assetDigest{
		{Kind: AssetPlainFile, SourceFile: "config.scm", Line: 3, Name: "motd", InlineText: "hello\n", Resolved: true},
		{Kind: AssetProgramFile, SourceFile: "config.scm", Line: 4, Name: "run", Executable: true, Resolved: true},
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 6, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
		{Kind: AssetComputedFile, SourceFile: "config.scm", Line: 7, Name: "dyn", Resolved: true},
		{Kind: AssetPlainFile, SourceFile: "config.scm", Line: 9, Name: "computed", Resolved: false},
	})
	if refs[0].ContentNode == nil || refs[0].ContentNode.Kind != sexp.String {
		t.Errorf("字面 plain-file 的 ContentNode = %+v, want 字符串节点", refs[0].ContentNode)
	}
	if refs[4].ContentNode != nil {
		t.Errorf("计算式 plain-file 的 ContentNode = %+v, want nil", refs[4].ContentNode)
	}
	if refs[0].Node == nil || refs[0].Node.Head() != "plain-file" {
		t.Errorf("Node = %+v, want plain-file 表单", refs[0].Node)
	}
}

// TestExtractAssetsSymbolHops 覆盖沿 define 的两跳跟进：跨文件引用按目标
// define 所在文件的目录解析 local-file。
func TestExtractAssetsSymbolHops(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(load "modules/scripts.scm")

(define %system
  (begin %scripts))
%system
`,
		"modules/scripts.scm": `(define %scripts-dir
  (local-file "demo.sh"))

(define %scripts
  %scripts-dir)
`,
	}, "modules/demo.sh")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "modules/scripts.scm", Line: 2, TargetPath: "modules/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
	})
	if got[0].SourceFile != "modules/scripts.scm" {
		t.Errorf("SourceFile = %q, want 目标 define 所在文件", got[0].SourceFile)
	}
}

// TestExtractAssetsLocalBindings 覆盖同文件 let* 绑定（[] 与 () 两种绑定对）
// 的跟进与去重：符号引用命中的值与绑定位置记录的是同一条资产。
func TestExtractAssetsLocalBindings(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(define %services
  (let loop ((extra (let ([inner (local-file "files/scripts/demo.sh")])
                      (list inner))))
    (let* ((run (program-file "run" #~(exit 0)))
           (dir (local-file "files/scripts/demo.sh")))
      (list run dir extra))))
%services
`,
	}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 2, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
		{Kind: AssetProgramFile, SourceFile: "config.scm", Line: 4, Name: "run", Executable: true, Resolved: true},
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 5, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
	})
}

// TestExtractAssetsIgnoresUpstreamFileAppend 覆盖 file-append：上游包的
// 子路径不是本地可编辑资产，只有包着 local-file 时才递归出里面那个。
func TestExtractAssetsIgnoresUpstreamFileAppend(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(define %run
  (list (file-append guile-3.0 "/bin/guile")
        (file-append (local-file "files/scripts/demo.sh") "/sub")))
%run
`,
	}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 3, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
	})
}

func TestExtractAssetsBoundaries(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{"config.scm": assetEntry}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	if got := m.ExtractAssets("config.scm", nil); got != nil {
		t.Errorf("nil 节点 = %+v, want nil", got)
	}
	var closed *Model
	if got := closed.ExtractAssets("config.scm", nil); got != nil {
		t.Errorf("空模型 = %+v, want nil", got)
	}
	if got := closed.MissingAssets(); got != nil {
		t.Errorf("空模型 MissingAssets = %+v, want nil", got)
	}
}

// TestServiceAssets 覆盖经 ServiceOwner 定位服务条目的资产：gexp 里的
// local-file 属于该条目。
func TestServiceAssets(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(use-modules (gnu)
             (gnu services shepherd))

(define %demo-services
  (list (simple-service 'demo shepherd-root-service-type
          (list (shepherd-service
                 (provision (list 'demo))
                 (start #~(make-forkexec-constructor
                           (list #$(local-file "files/scripts/demo.sh"))
                           #:log-file "/var/log/demo.log"))
                 (stop #~(make-kill-destructor)))))))
%demo-services
`,
	}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	var collID string
	for _, c := range m.Collections {
		if c.Kind == Services && len(c.Services) > 0 {
			collID = c.ID
		}
	}
	if collID == "" {
		t.Fatalf("没有解析出服务集合: %+v", m.Collections)
	}
	got := digestAssets(m.ServiceAssets(collID, 0))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "config.scm", Line: 9, TargetPath: "files/scripts/demo.sh",
			Exists: true, Executable: true, Name: "demo.sh", Resolved: true},
	})
	if got := m.ServiceAssets(collID, 99); got != nil {
		t.Errorf("越界条目 = %+v, want nil", got)
	}
	if got := m.ServiceAssets("nope", 0); got != nil {
		t.Errorf("未知集合 = %+v, want nil", got)
	}
}

// TestMissingAssets 覆盖缺失资产清单与它转化出的 issue：两条引用同一缺失
// 文件时按文件与行去重后仍各自记录。
func TestMissingAssets(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(define %services
  (list (local-file "files/scripts/demo.sh")
        (local-file "files/rules/a.rules")))
%services
`,
		"home.scm": `(define %more
  (list (local-file "files/rules/a.rules")))
%more
`,
	}, "files/scripts/demo.sh")
	m := mustLoad(t, root)
	missing := m.MissingAssets()
	if len(missing) != 2 {
		t.Fatalf("MissingAssets = %+v, want 2 条", missing)
	}
	if missing[0].TargetPath != "files/rules/a.rules" || missing[0].Line != 3 {
		t.Errorf("第一条缺失 = %+v", missing[0])
	}
	var issues []Issue
	for _, issue := range m.Issues {
		if strings.HasPrefix(issue.Message, "目标文件缺失:") {
			issues = append(issues, issue)
		}
	}
	if len(issues) != 2 || issues[0].File != "config.scm" || issues[0].Line != 3 {
		t.Errorf("issue = %+v, want 两条缺失告警", issues)
	}
	if !strings.Contains(issues[0].Message, "files/rules/a.rules") {
		t.Errorf("Message = %q, want 目标路径", issues[0].Message)
	}
}

// TestSetPlainFileContent 覆盖字面正文的替换与 Scheme 字符串转义回读：
// 引号、反斜杠、换行与制表符写回后解析回来必须逐字节相等。
func TestSetPlainFileContent(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(define %files
  (list (plain-file "motd" "hello")
        (plain-file "other" "keep")))
%files
`,
	})
	m := mustLoad(t, root)
	refs := m.ExtractAssets("config.scm", m.Files["config.scm"].Src.Root)
	if len(refs) != 2 || refs[0].Kind != AssetPlainFile || refs[0].ContentNode == nil {
		t.Fatalf("资产 = %+v", refs)
	}
	content := "say \"hi\"\\path\n\tline2"
	before := refs[0].ContentNode
	changes, err := m.SetPlainFileContent("config.scm", before.Start, before.End, content)
	if err != nil {
		t.Fatalf("SetPlainFileContent: %v", err)
	}
	if len(changes) != 1 || changes[0].File != "config.scm" || changes[0].Old == nil {
		t.Fatalf("changes = %+v", changes)
	}
	if err := os.WriteFile(filepath.Join(root, "config.scm"), changes[0].New, 0o644); err != nil {
		t.Fatal(err)
	}
	reloaded, err := Load(m.Repo)
	if err != nil {
		t.Fatalf("回读: %v", err)
	}
	after := digestAssets(reloaded.ExtractAssets("config.scm", reloaded.Files["config.scm"].Src.Root))
	if len(after) != 2 || after[0].InlineText != content {
		t.Fatalf("回读正文 = %+v, want %q", after, content)
	}
	if after[1].InlineText != "keep" {
		t.Errorf("另一个 plain-file 被改动: %+v", after[1])
	}
	if !strings.Contains(changes[0].Summary, "motd") {
		t.Errorf("Summary = %q, want 内嵌文件名", changes[0].Summary)
	}

	// fail-closed：不是 plain-file 字面正文区间、文件未加载、模型为空。
	literal := refs[0].ContentNode
	if _, err := m.SetPlainFileContent("config.scm", literal.Start, literal.Start+1, "x"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("错位区间 = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.SetPlainFileContent("nope.scm", literal.Start, literal.End, "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未加载文件 = %v, want ErrNotFound", err)
	}
	var closed *Model
	if _, err := closed.SetPlainFileContent("config.scm", 0, 1, "x"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("空模型 = %v, want ErrNotFound", err)
	}
}

// TestExtractAssetsCurrentFilename 覆盖 (dirname (current-filename)) 拼出的
// 绝对路径：按仓库根归一后仍解析成仓库相对路径。
func TestExtractAssetsCurrentFilename(t *testing.T) {
	root := writeAssetRepo(t, map[string]string{
		"config.scm": `(load "files/kernel/patch.scm")
%system
`,
		"files/kernel/patch.scm": `(define %patches
  (list (local-file (string-append (dirname (current-filename))
                                   "/patches/fix.patch"))))
%patches
`,
	}, "files/kernel/patches/fix.patch")
	m := mustLoad(t, root)
	got := digestAssets(m.ExtractAssets("files/kernel/patch.scm", m.Files["files/kernel/patch.scm"].Src.Root))
	checkAssets(t, got, []assetDigest{
		{Kind: AssetLocalFile, SourceFile: "files/kernel/patch.scm", Line: 2,
			TargetPath: "files/kernel/patches/fix.patch", Exists: true, Executable: true, Name: "fix.patch", Resolved: true},
	})
}
