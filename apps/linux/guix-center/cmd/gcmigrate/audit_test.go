// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

// writeRepo materializes files in a fresh directory and returns its path.
func writeRepo(t *testing.T, files map[string]string) string {
	t.Helper()
	root := t.TempDir()
	for rel, content := range files {
		path := filepath.Join(root, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return root
}

// runSubcommand drives one command line and returns its streams and exit code.
func runSubcommand(t *testing.T, runner cmdRunner, args ...string) (stdout, stderr string, code int) {
	t.Helper()
	var out, errOut bytes.Buffer
	code = runCLI(args, &out, &errOut, runner)
	return out.String(), errOut.String(), code
}

const levelOneConfig = `;; 系统入口：注释与空白不参与盘点
(use-modules (gnu)
             (gnu services))

(define %greeting "hi")
(define (helper x) x)
(define-syntax-rule (twice x) (list x x))

(operating-system
  (host-name "level1")
  (services
    (append
      (list
        (service openssh-service-type)
        (simple-service 'env home-environment-variables-service-type
                        '(("A" . "b")))
        (simple-service 'files etc-service-type
                        (list (local-file "files/x.conf")))
        (simple-service 'files2 etc-service-type
                        (list (local-file "files/missing.conf")))
        (udev-rules-service 'rules upower-service)
        (extra-special-file "/etc/motd" (plain-file "motd" "hello"))
        (modify-services %base-services
          (delete openssh-service-type))))))
`

const levelTwoConfig = `(use-modules (gnu))
(load "lib/hardware.scm")
(load "lib/services.scm")

(operating-system
  (host-name "level2")
  (services (append (list (service openssh-service-type))
                    %system-hardware-services
                    %system-services)))
`

const levelThreeConfig = `(use-modules (gnu)
             (gnu services)
             (nonguix transformations))

(define %base (operating-system (host-name "base")))

(define %home
  (home-environment (services (list (service home-bash-service-type)))))

(define %transforms
  (compose (nonguix-transformation-kernel) (nonguix-transformation-firmware)))

(define %name "lib")

(load (string-append "lib/" %name ".scm"))

(operating-system
  (inherit %base)
  (services
    (let ((extra (list (service openssh-service-type))))
      (append extra
              (list (service guix-home-service-type (list "root" %home)))
              (list (local-file (string-append "files/" %name)))))))
`

func TestAuditGradesLevels(t *testing.T) {
	tests := []struct {
		name      string
		files     map[string]string
		wantLevel int
		wantAuto  int
	}{
		{
			name:      "Level 1 单文件扁平配置",
			files:     map[string]string{"config.scm": levelOneConfig, "files/x.conf": "x\n"},
			wantLevel: 1,
			wantAuto:  96, // 2 处字面资产 -2，plain-file 工厂 -2
		},
		{
			name: "Level 2 模块文件与 load 图",
			files: map[string]string{
				"config.scm": levelTwoConfig,
				"lib/hardware.scm": "(use-modules (gnu services))\n\n" +
					"(define %system-hardware-services\n" +
					"  (list (service udev-service-type)\n" +
					"        (simple-service 'fw etc-service-type\n" +
					"                        (list (local-file \"../files/firmware.bin\")))))\n",
				"lib/services.scm": "(define-module (lib services)\n" +
					"  #:use-module (gnu services)\n" +
					"  #:use-module (gnu packages linux))\n\n" +
					"(define-public %system-services\n" +
					"  (list (service openssh-service-type)))\n",
				"files/firmware.bin": "bin\n",
			},
			wantLevel: 2,
			wantAuto:  90, // define-module -5，2 处字面 load -4，1 处字面资产 -1
		},
		{
			name: "Level 3 动态盲区与继承",
			files: map[string]string{
				"config.scm":     levelThreeConfig,
				"files/lib/x":    "x\n",
				"files/lib.conf": "x\n",
			},
			wantLevel: 3,
			wantAuto:  51, // inherit -3、变换 -10、内嵌 Home -5、包裹服务 -6、动态 load -15、动态资产 -10
		},
		{
			name:      "Level 4 rde 元编译器",
			files:     map[string]string{"config.scm": "(use-modules (rde features) (gnu))\n(define %os (make-rde-config #:name \"rde\"))\n"},
			wantLevel: 4,
			wantAuto:  0,
		},
		{
			name: "Level 4 guix deploy 多机集群",
			files: map[string]string{
				"deploy.scm": "(use-modules (guix) (guix deploy))\n" +
					"(list (machine\n" +
					"        (system (local-file \"config.scm\"))\n" +
					"        (deployment (deploy-machine))))\n",
				"config.scm": "(operating-system (host-name \"x\"))\n",
			},
			wantLevel: 4,
			wantAuto:  0,
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			report, err := auditRepo(writeRepo(t, tc.files))
			if err != nil {
				t.Fatal(err)
			}
			if report.Complexity.Level != tc.wantLevel {
				t.Fatalf("level = %d, want %d（理由 %v）", report.Complexity.Level, tc.wantLevel, report.Complexity.Reasons)
			}
			if report.Complexity.AutoMigratable != tc.wantAuto {
				t.Fatalf("auto = %d, want %d（理由 %v）", report.Complexity.AutoMigratable, tc.wantAuto, report.Complexity.Reasons)
			}
			if len(report.Complexity.Actions) == 0 {
				t.Fatal("行动建议为空")
			}
			if want := fmt.Sprintf("Level %d", tc.wantLevel); report.Complexity.Label != want {
				t.Fatalf("label = %q, want %q", report.Complexity.Label, want)
			}
		})
	}
}

func TestAuditDetectsComposePipelines(t *testing.T) {
	files := map[string]string{
		"config.scm": "(use-modules (nonguix transformations))\n\n" +
			"(define %transforms\n" +
			"  (compose (nonguix-transformation-kernel)\n" +
			"           (nonguix-transformation-firmware)))\n\n" +
			"(define %os\n" +
			"  ((compose (nonguix-transformation-guix))\n" +
			"   (operating-system (host-name \"x\"))))\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	var details []string
	for _, site := range report.Patterns.Transformations {
		details = append(details, site.Detail)
	}
	want := []string{
		"compose", "nonguix-transformation-kernel", "nonguix-transformation-firmware",
		"compose", "nonguix-transformation-guix",
	}
	if !slices.Equal(details, want) {
		t.Fatalf("变换管道 = %v, want %v", details, want)
	}
	if report.Complexity.Level != 2 {
		t.Fatalf("level = %d, want 2（理由 %v）", report.Complexity.Level, report.Complexity.Reasons)
	}
}

func TestAuditIgnoresLetBindingsNamedLikeDSL(t *testing.T) {
	files := map[string]string{
		"probe.scm": `(use-modules (srfi srfi-1))

(define (visible spec)
  (let loop ((mods (list spec)) (seen '()))
    (let ((machine (extract-machine-field "x")))
      (list mods machine))))

(define %os (operating-system (host-name "x")))
`,
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	if len(report.Patterns.MetaCompilers) != 0 || len(report.Patterns.Deploys) != 0 {
		t.Fatalf("let 绑定被当成元编译器：meta %+v, deploy %+v",
			report.Patterns.MetaCompilers, report.Patterns.Deploys)
	}
	if report.Complexity.Level != 1 {
		t.Fatalf("level = %d, want 1（理由 %v）", report.Complexity.Level, report.Complexity.Reasons)
	}
}

func TestAuditSurvivesOddForms(t *testing.T) {
	files := map[string]string{
		"config.scm": "(define)\n(use-modules)\n(load)\n(local-file)\n(simple-service)\n(define-module)\n()\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	if report.Modules.DynamicLoads != 1 || len(report.Assets) != 1 || report.Services.SimpleService != 1 {
		t.Fatalf("残缺 form 未登记：loads %+v, assets %+v, services %+v",
			report.Modules.Loads, report.Assets, report.Services)
	}
}

func TestAuditExposesBlindSpots(t *testing.T) {
	files := map[string]string{
		"config.scm": "(define-module (config)\n" +
			"  #:use-module (gnu)\n" +
			"  #:use-module (nonguix transformations))\n\n" +
			"(load \"lib/a.scm\")\n" +
			"(load (string-append \"lib/\" name \".scm\"))\n\n" +
			"(operating-system\n" +
			"  (inherit %base)\n" +
			"  (services (list (service openssh-service-type))))\n",
		"lib/a.scm": "(define %a 1)\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	if len(report.Modules.Declares) != 1 || report.Modules.Declares[0].Name != "(config)" || report.Modules.Declares[0].Line != 1 {
		t.Fatalf("define-module = %+v", report.Modules.Declares)
	}
	if len(report.Modules.Imports) != 2 {
		t.Fatalf("imports = %+v", report.Modules.Imports)
	}
	if len(report.Modules.Loads) != 2 || report.Modules.DynamicLoads != 1 {
		t.Fatalf("loads = %+v, dynamic = %d", report.Modules.Loads, report.Modules.DynamicLoads)
	}
	literal := report.Modules.Loads[0]
	if !literal.Literal || literal.Target != "lib/a.scm" || literal.Exists == nil || !*literal.Exists || literal.Line != 5 {
		t.Fatalf("字面 load = %+v", literal)
	}
	dynamic := report.Modules.Loads[1]
	if dynamic.Literal || !strings.Contains(dynamic.Expr, "string-append") || dynamic.Line != 6 {
		t.Fatalf("动态 load = %+v", dynamic)
	}
	if len(report.Patterns.Inherits) != 1 {
		t.Fatalf("inherit = %+v", report.Patterns.Inherits)
	}
	if inherit := report.Patterns.Inherits[0]; inherit.Line != 9 || inherit.Detail != "operating-system" {
		t.Fatalf("inherit = %+v", inherit)
	}
	if len(report.Entries) != 1 || !slices.Contains(report.Entries[0].Reason, "operating-system") {
		t.Fatalf("entries = %+v", report.Entries)
	}
	warnings := strings.Join(report.Warnings, "\n")
	if !strings.Contains(warnings, "非字面 (load …)") {
		t.Fatalf("警告缺少动态 load：%s", warnings)
	}
}

func TestAuditCountsServicesAndDefines(t *testing.T) {
	files := map[string]string{
		"config.scm": `(use-modules (gnu services))

(define %a
  (let ((svc (service openssh-service-type)))
    (list svc
          (simple-service 'one etc-service-type (list 1))
          (simple-service 'two etc-service-type (list 2))
          (simple-service 'three home-files-service-type (list 3)))))

(define %b
  (begin
    (list (extra-special-file "/etc/a" (plain-file "a" ""))
          (udev-rules-service 'rules upower-service))))

(define %c
  (modify-services %base-services
    (delete openssh-service-type)))

(define (f x) x)
(define-syntax m (syntax-rules ()))
`,
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	want := serviceTally{
		Service:          1,
		SimpleService:    3,
		UdevRulesService: 1,
		ExtraSpecialFile: 1,
		ModifyServices:   1,
		WrappedInLet:     4,
		WrappedInBegin:   2,
		SimpleByTarget: []targetCount{
			{Target: "etc-service-type", Count: 2},
			{Target: "home-files-service-type", Count: 1},
		},
	}
	if got := report.Services; fmt.Sprint(got) != fmt.Sprint(want) {
		t.Fatalf("services = %+v, want %+v", got, want)
	}
	if len(report.Patterns.WrappedServices) != 6 {
		t.Fatalf("wrapped = %+v", report.Patterns.WrappedServices)
	}
	defines := report.Defines
	if defines.Variables != 3 || defines.Procedures != 1 || defines.Syntax != 1 || defines.Total != 5 {
		t.Fatalf("defines = %+v", defines)
	}
}

func TestAuditAssetInventory(t *testing.T) {
	files := map[string]string{
		"config.scm": `(define %rel (local-file "assets/present.conf"))
(define %missing (local-file "assets/missing.conf"))
(define %repo (%repo-file "files/script.sh"))
(define %plain (plain-file "name" "body"))
(define %prog (program-file "script" #~(begin (display "x"))))
(define %comp (computed-file "computed" #~(begin)))
(define %secret (sops-secret "secrets/key"))
(define %dyn (local-file (string-append "assets/" %name)))
(define %gexp (local-file "assets/from-gexp.conf"))
`,
		"assets/present.conf":   "x\n",
		"assets/from-gexp.conf": "y\n",
		"files/script.sh":       "#!/bin/sh\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	byKind := map[string][]assetSite{}
	for _, asset := range report.Assets {
		byKind[asset.Kind] = append(byKind[asset.Kind], asset)
	}
	locals := byKind["local-file"]
	if len(locals) != 4 {
		t.Fatalf("local-file = %+v", locals)
	}
	if locals[0].Exists == nil || !*locals[0].Exists {
		t.Fatalf("present 资产未命中：%+v", locals[0])
	}
	if locals[1].Exists == nil || *locals[1].Exists {
		t.Fatalf("missing 资产被当作存在：%+v", locals[1])
	}
	if locals[2].Literal || !strings.Contains(locals[2].Expr, "string-append") {
		t.Fatalf("动态资产 = %+v", locals[2])
	}
	for _, kind := range []string{"%repo-file", "plain-file", "program-file", "computed-file", "sops-secret"} {
		if len(byKind[kind]) != 1 {
			t.Fatalf("%s = %+v", kind, byKind[kind])
		}
	}
	if repoFile := byKind["%repo-file"][0]; repoFile.Exists == nil || !*repoFile.Exists || repoFile.Target != "files/script.sh" {
		t.Fatalf("%%repo-file 未按仓库根解析：%+v", repoFile)
	}
	warnings := strings.Join(report.Warnings, "\n")
	if !strings.Contains(warnings, "字面 local-file/%repo-file 目标缺失 1 处") {
		t.Fatalf("缺少缺失资产告警：%s", warnings)
	}
	if !strings.Contains(warnings, "非字面资产表达式共 1 处") {
		t.Fatalf("缺少动态资产告警：%s", warnings)
	}
}

func TestAuditOrgTangle(t *testing.T) {
	files := map[string]string{
		"config.scm": "(operating-system (host-name \"org\"))\n",
		"home.scm":   "(home-environment)\n",
		"config.org": "#+title: 文学化配置\n\n" +
			"#+begin_src scheme :tangle config.scm\n" +
			"(operating-system (host-name \"org\"))\n" +
			"#+end_src\n\n" +
			"#+header: :tangle home.scm\n" +
			"#+begin_src scheme\n" +
			"(home-environment)\n" +
			"#+end_src\n\n" +
			"#+begin_src python :tangle gen.py\n" +
			"print(\"x\")\n" +
			"#+end_src\n\n" +
			"#+begin_src scheme :tangle no\n" +
			"(ignored)\n" +
			"#+end_src\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	if len(report.OrgTangles) != 2 {
		t.Fatalf("tangle = %+v", report.OrgTangles)
	}
	for _, tangle := range report.OrgTangles {
		if !tangle.Exists {
			t.Fatalf("tangle 目标应存在：%+v", tangle)
		}
	}
	if got := report.OrgTangles[0]; got.Source != "config.org" || got.Line != 3 || got.Target != "config.scm" {
		t.Fatalf("第一个 tangle = %+v", got)
	}
	if got := report.OrgTangles[1]; got.Line != 8 || got.Target != "home.scm" {
		t.Fatalf("header 继承 tangle = %+v", got)
	}
	warnings := strings.Join(report.Warnings, "\n")
	if !strings.Contains(warnings, orgTangleWarning) {
		t.Fatalf("缺少 Org 双真相源告警：%s", warnings)
	}
	if report.Complexity.Level != 3 {
		t.Fatalf("level = %d, want 3", report.Complexity.Level)
	}
}

func TestAuditParseFailureAndSkippedDirectories(t *testing.T) {
	files := map[string]string{
		"config.scm":          "(define x 1)\n",
		"broken.scm":          "(define y\n",
		"tmp/bad.scm":         "(\n",
		".git/HEAD":           "ref: refs/heads/main\n",
		"locks/channels.lock": "(channels)\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	var paths []string
	for _, file := range report.Files {
		paths = append(paths, file.Path)
	}
	want := []string{"broken.scm", "config.scm", "locks/channels.lock"}
	if !slices.Equal(paths, want) {
		t.Fatalf("files = %v, want %v", paths, want)
	}
	if len(report.ParseErrors) != 1 {
		t.Fatalf("parseErrors = %+v", report.ParseErrors)
	}
	if failure := report.ParseErrors[0]; failure.Path != "broken.scm" || failure.Line == 0 || failure.Message == "" {
		t.Fatalf("parse failure = %+v", failure)
	}
	if !strings.Contains(strings.Join(report.Warnings, "\n"), "读取失败") {
		t.Fatalf("缺少读取失败告警：%v", report.Warnings)
	}
}

func TestAuditDetectsEntryFiles(t *testing.T) {
	files := map[string]string{
		"os-main.scm":   "(operating-system (host-name \"x\"))\n",
		"home-main.scm": "(home-environment)\n",
		"system.scm":    "(define %nothing 1)\n",
	}
	report, err := auditRepo(writeRepo(t, files))
	if err != nil {
		t.Fatal(err)
	}
	reasons := map[string][]string{}
	for _, entry := range report.Entries {
		reasons[entry.Path] = entry.Reason
	}
	if !slices.Equal(reasons["os-main.scm"], []string{"operating-system"}) {
		t.Fatalf("os-main 依据 = %v", reasons["os-main.scm"])
	}
	if !slices.Equal(reasons["home-main.scm"], []string{"home-environment"}) {
		t.Fatalf("home-main 依据 = %v", reasons["home-main.scm"])
	}
	if !slices.Equal(reasons["system.scm"], []string{"conventional-name"}) {
		t.Fatalf("system.scm 依据 = %v", reasons["system.scm"])
	}
}

func TestAuditIsReadOnly(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":   levelOneConfig,
		"files/x.conf": "x\n",
		"config.org":   "#+begin_src scheme :tangle config.scm\n(operating-system)\n#+end_src\n",
	})
	before := treeDigest(t, root)
	if _, err := auditRepo(root); err != nil {
		t.Fatal(err)
	}
	if got := treeDigest(t, root); got != before {
		t.Fatalf("audit 改动了仓库：%s != %s", got, before)
	}
}

// treeDigest hashes every file's path and content, so any write shows up.
func treeDigest(t *testing.T, root string) string {
	t.Helper()
	hash := sha256.New()
	err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return err
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return err
		}
		sum := sha256.Sum256(data)
		fmt.Fprintf(hash, "%s %s\n", filepath.ToSlash(rel), hex.EncodeToString(sum[:]))
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	return hex.EncodeToString(hash.Sum(nil))
}

func TestAuditFormats(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": levelThreeConfig,
		"config.org": "#+begin_src scheme :tangle config.scm\n(operating-system)\n#+end_src\n",
	})
	stdout, stderr, code := runSubcommand(t, nil, "audit", root, "--format", "json")
	if code != 0 {
		t.Fatalf("exit = %d, stderr = %s", code, stderr)
	}
	var decoded map[string]any
	if err := json.Unmarshal([]byte(stdout), &decoded); err != nil {
		t.Fatalf("JSON 输出不可解析：%v\n%s", err, stdout)
	}
	for _, key := range []string{"repo", "files", "entries", "modules", "patterns", "services", "assets", "defines", "orgTangles", "parseErrors", "warnings", "complexity"} {
		if _, ok := decoded[key]; !ok {
			t.Fatalf("JSON 缺少字段 %q", key)
		}
	}
	var report auditReport
	if err := json.Unmarshal([]byte(stdout), &report); err != nil {
		t.Fatal(err)
	}
	if len(report.Complexity.Deductions) == 0 || len(report.Complexity.Reasons) == 0 {
		t.Fatalf("复杂度判定缺少依据：%+v", report.Complexity)
	}
	if report.Complexity.Level != 3 || len(report.OrgTangles) != 1 || len(report.Patterns.EmbeddedHome) != 1 {
		t.Fatalf("JSON 盘点结论不符：level %d, tangle %+v, embedded %+v",
			report.Complexity.Level, report.OrgTangles, report.Patterns.EmbeddedHome)
	}

	stdout, stderr, code = runSubcommand(t, nil, "audit", root)
	if code != 0 {
		t.Fatalf("markdown exit = %d, stderr = %s", code, stderr)
	}
	for _, want := range []string{
		"# gcmigrate audit",
		"## 结论",
		"## 入口候选",
		"## 模块拓扑",
		"## 复杂模式",
		"## 服务条目分类",
		"| 类别 | 数量 |",
		"服务条目合计",
		"## 资产引用",
		"## 读取失败",
		"## Org-babel 双真相源",
		"## 复杂度判定与行动",
		"### 分级依据",
		"### 比例扣减",
		"Level 3",
		orgTangleWarning,
		"内嵌 Home",
	} {
		if !strings.Contains(stdout, want) {
			t.Fatalf("markdown 缺少 %q\n%s", want, stdout)
		}
	}

	if _, stderr, code = runSubcommand(t, nil, "audit", root, "--format", "yaml"); code != 2 {
		t.Fatalf("非法 format exit = %d, stderr = %s", code, stderr)
	}
	if _, stderr, code = runSubcommand(t, nil, "audit"); code != 2 || !strings.Contains(stderr, "仓库路径") {
		t.Fatalf("缺 repo exit = %d, stderr = %s", code, stderr)
	}
}

func TestCLIHelpAndPlannedCommands(t *testing.T) {
	stdout, stderr, code := runSubcommand(t, nil, "--help")
	if code != 0 || stderr != "" {
		t.Fatalf("exit = %d, stderr = %s", code, stderr)
	}
	for _, name := range []string{"audit", "verify", "flatten-modules", "gen-imports", "expand-transforms", "merge-defines"} {
		if !strings.Contains(stdout, name) {
			t.Fatalf("帮助缺少子命令 %q\n%s", name, stdout)
		}
	}
	stdout, _, code = runSubcommand(t, nil, "verify", "--help")
	if code != 0 || !strings.Contains(stdout, "--record") || !strings.Contains(stdout, "-L, --load-path") {
		t.Fatalf("verify 帮助不完整：%d\n%s", code, stdout)
	}
	for _, name := range []string{"flatten-modules", "gen-imports", "expand-transforms", "merge-defines"} {
		out, _, code := runSubcommand(t, nil, name, "--help")
		if code != 0 || !strings.Contains(out, name) {
			t.Fatalf("%s --help exit = %d, out = %s", name, code, out)
		}
	}
	if _, stderr, code = runSubcommand(t, nil, "nope"); code != 2 || !strings.Contains(stderr, "未知子命令") {
		t.Fatalf("未知子命令 exit = %d, stderr = %s", code, stderr)
	}
	if _, stderr, code = runSubcommand(t, nil, "audit", "--nope", "."); code != 2 || !strings.Contains(stderr, "未知选项") {
		t.Fatalf("未知选项 exit = %d, stderr = %s", code, stderr)
	}
}

func TestLocaleEnvForcesC(t *testing.T) {
	env := localeEnv([]string{"PATH=/bin", "LC_ALL=zh_CN.UTF-8", "LANG=en_US.UTF-8"})
	if slices.Contains(env, "LC_ALL=zh_CN.UTF-8") {
		t.Fatalf("继承的 LC_ALL 未去掉：%v", env)
	}
	locale := 0
	for _, kv := range env {
		if kv == "LC_ALL=C" {
			locale++
		}
	}
	if locale != 1 {
		t.Fatalf("LC_ALL=C 未恰好出现一次：%v", env)
	}
	if !slices.Contains(env, "LANG=en_US.UTF-8") {
		t.Fatalf("其余环境被改动：%v", env)
	}
}
