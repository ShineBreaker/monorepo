// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func parseProposal(t *testing.T, out string) []fileSpec {
	t.Helper()
	var specs []fileSpec
	if err := json.Unmarshal(stripJSONComments([]byte(out)), &specs); err != nil {
		t.Fatalf("proposal 不是合法 spec JSON: %v\n%s", err, out)
	}
	return specs
}

func TestMergePropose(t *testing.T) {
	tests := []struct {
		name  string
		files map[string]string
		want  []fileSpec
	}{
		{
			name: "按装配出现序并跳过计算块与未装配项",
			files: map[string]string{
				"config.scm": `(load "lib/system/hardware.scm")
(load "lib/system/services.scm")
(operating-system
  (services (append
             %hw-b
             %hw-a
             %core-a
             %computed)))
`,
				"lib/system/hardware.scm": `(define %hw-a (list (service a-service-type)))
(define %hw-b (list (service b-service-type)))
(define %hw-computed (let ((x (list (service c-service-type)))) x))
`,
				"lib/system/services.scm": `(define %core-a (list (service core-service-type)))
(define %computed (map identity (list (service x-service-type))))
(define %dead (list (service dead-service-type)))
`,
			},
			want: []fileSpec{
				{File: "lib/system/hardware.scm", Target: "%system-hardware-services", Absorb: []string{"%hw-b", "%hw-a"}},
			},
		},
		{
			name: "已有集合在装配首位时作为目标",
			files: map[string]string{
				"config.scm": `(load "lib/system/hardware.scm")
(operating-system
  (services (append %hw-services %hw-a %hw-b)))
`,
				"lib/system/hardware.scm": `(define %hw-services
  (list (service s1-service-type)
        (service s2-service-type)))
(define %hw-a (list (service a-service-type)))
(define %hw-b (list (service b-service-type)))
(define %hw-computed (let ((x (list (service c-service-type)))) x))
`,
			},
			want: []fileSpec{
				{File: "lib/system/hardware.scm", Target: "%hw-services", RenameFrom: "%hw-services", Absorb: []string{"%hw-a", "%hw-b"}},
			},
		},
		{
			name: "home 入口独立命名",
			files: map[string]string{
				"home.scm": `(load "lib/home/env.scm")
(home-environment (services (append %env-a %env-b)))
`,
				"lib/home/env.scm": `(define %env-a (list (service a-service-type)))
(define %env-b (list (service b-service-type)))
`,
			},
			want: []fileSpec{
				{File: "lib/home/env.scm", Target: "%home-env-services", Absorb: []string{"%env-a", "%env-b"}},
			},
		},
		{
			name: "单 define 文件不提议",
			files: map[string]string{
				"config.scm": `(load "lib/x.scm") (operating-system (services (append %x)))`,
				"lib/x.scm":  `(define %x (list (service x-service-type)))`,
			},
			want: []fileSpec{},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			root := writeRepo(t, tc.files)
			stdout, stderr, code := runSubcommand(t, execRunner{}, "merge-defines", root, "--propose")
			if code != 0 {
				t.Fatalf("code=%d stderr=%s", code, stderr)
			}
			got := parseProposal(t, stdout)
			if !reflect.DeepEqual(got, tc.want) {
				t.Fatalf("spec = %#v\nwant %#v\n%s", got, tc.want, stdout)
			}
		})
	}
}

const mergeRepoConfig = `(load "lib/system/hardware.scm")
(operating-system
  (services (append
             %hw-a
             %hw-b
             other)))
`

const mergeRepoHardware = `;;; hardware services
;; hw a
(define %hw-a (list (service a-service-type)))
;; hw b
(define %hw-b (list (service b-service-type)))
(define %hw-computed (let ((x (list (service c-service-type)))) x))
`

func mergeSpecRepo(t *testing.T) (root, specPath string) {
	t.Helper()
	root = writeRepo(t, map[string]string{
		"config.scm":              mergeRepoConfig,
		"lib/system/hardware.scm": mergeRepoHardware,
		"spec.json": `// 候选规格
[
  {"file":"lib/system/hardware.scm","target":"%hw-services","renameFrom":"","absorb":["%hw-a","%hw-b"]}
]
`,
	})
	return root, filepath.Join(root, "spec.json")
}

func TestMergeSpecPreviewAndApply(t *testing.T) {
	root, spec := mergeSpecRepo(t)
	stdout, stderr, code := runSubcommand(t, execRunner{}, "merge-defines", root, "--spec", spec)
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	if got := readRepoFile(t, root, "lib/system/hardware.scm"); got != mergeRepoHardware {
		t.Fatalf("预演改写了模块:\n%s", got)
	}
	if got := readRepoFile(t, root, "config.scm"); got != mergeRepoConfig {
		t.Fatalf("预演改写了入口:\n%s", got)
	}
	if !strings.Contains(stdout, "未写盘") || !strings.Contains(stdout, "+") {
		t.Errorf("预演未打印 diff: %s", stdout)
	}

	_, stderr, code = runSubcommand(t, execRunner{}, "merge-defines", root, "--spec", spec, "--apply")
	if code != 0 {
		t.Fatalf("apply code=%d stderr=%s", code, stderr)
	}
	module := readRepoFile(t, root, "lib/system/hardware.scm")
	if !strings.Contains(module, "(define %hw-services") || strings.Contains(module, "(define %hw-a") {
		t.Errorf("模块未合并:\n%s", module)
	}
	if !strings.Contains(module, ";; hw a") || !strings.Contains(module, ";; hw b") {
		t.Errorf("条目注释丢失:\n%s", module)
	}
	if !strings.Contains(module, ";; hardware services") || strings.Contains(module, ";;; hardware services") {
		t.Errorf(";;; 文档未降为 ;; 条目注释:\n%s", module)
	}
	if _, err := sexp.Parse([]byte(module)); err != nil {
		t.Fatalf("合并结果无法解析: %v", err)
	}
	entry := readRepoFile(t, root, "config.scm")
	if !strings.Contains(entry, "%hw-services") || strings.Contains(entry, "%hw-a") || !strings.Contains(entry, "other") {
		t.Errorf("入口装配未重写:\n%s", entry)
	}
}

func TestMergeSpecFailClosed(t *testing.T) {
	tests := []struct {
		name   string
		spec   string
		errSub string
	}{
		{
			name:   "重复吸收名",
			spec:   `[{"file":"lib/system/hardware.scm","target":"%x","absorb":["%hw-a","%hw-a"]}]`,
			errSub: "吸收名重复",
		},
		{
			name:   "缺失 define",
			spec:   `[{"file":"lib/system/hardware.scm","target":"%x","absorb":["%missing"]}]`,
			errSub: "不存在",
		},
		{
			name:   "计算块失败关闭",
			spec:   `[{"file":"lib/system/hardware.scm","target":"%x","absorb":["%hw-computed"]}]`,
			errSub: "失败关闭",
		},
		{
			name:   "同一文件重复规格",
			spec:   `[{"file":"lib/system/hardware.scm","target":"%x","absorb":["%hw-a"]},{"file":"lib/system/hardware.scm","target":"%y","absorb":["%hw-b"]}]`,
			errSub: "同一文件",
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			root := writeRepo(t, map[string]string{
				"config.scm":              mergeRepoConfig,
				"lib/system/hardware.scm": mergeRepoHardware,
				"spec.json":               tc.spec,
			})
			_, stderr, code := runSubcommand(t, execRunner{}, "merge-defines", root, "--spec", filepath.Join(root, "spec.json"), "--apply")
			if code == 0 {
				t.Fatalf("应失败: %s", stderr)
			}
			if tc.errSub != "" && !strings.Contains(stderr, tc.errSub) {
				t.Errorf("stderr 缺少 %q: %s", tc.errSub, stderr)
			}
			if got := readRepoFile(t, root, "lib/system/hardware.scm"); got != mergeRepoHardware {
				t.Errorf("失败时写入了模块:\n%s", got)
			}
		})
	}
}

func TestMergeNormalizeDocs(t *testing.T) {
	tests := []struct {
		name string
		in   string
		want string
	}{
		{
			name: "define 文档升为三引号",
			in:   ";; title\n;; body\n(define %x (list a))\n",
			want: ";;; title\n;;; body\n(define %x (list a))\n",
		},
		{
			name: "集合条目三引号降为双引号",
			in:   "(define %x (list\n  ;; --- group ---\n  ;;; item doc\n  a))\n",
			want: "(define %x (list\n  ;; --- group ---\n  ;; item doc\n  a))\n",
		},
		{
			name: "已有三引号块不动",
			in:   ";;; title\n;;; body\n(define %x (list a))\n",
			want: ";;; title\n;;; body\n(define %x (list a))\n",
		},
		{
			name: "空行终结归属",
			in:   ";; not doc\n\n(define %x (list a))\n",
			want: ";; not doc\n\n(define %x (list a))\n",
		},
		{
			name: "行尾注释不动",
			in:   "(define %x a) ;; trailing\n",
			want: "(define %x a) ;; trailing\n",
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			got, err := normalizeDocs([]byte(tc.in))
			if err != nil {
				t.Fatal(err)
			}
			if string(got) != tc.want {
				t.Fatalf("got:\n%s\nwant:\n%s", got, tc.want)
			}
			before, _ := sexp.Parse([]byte(tc.in))
			after, _ := sexp.Parse(got)
			if !reflect.DeepEqual(tokenStream(before.Root, []byte(tc.in)), tokenStream(after.Root, got)) {
				t.Fatal("代码 token 被改变")
			}
		})
	}
}

func TestMergeNormalizeDocsCLI(t *testing.T) {
	const original = ";; define doc\n(define %x (list\n  ;;; item doc\n  a))\n"
	root := writeRepo(t, map[string]string{"config.scm": original})
	_, stderr, code := runSubcommand(t, execRunner{}, "merge-defines", root, "--normalize-docs")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	if got := readRepoFile(t, root, "config.scm"); got != original {
		t.Fatalf("预演写盘:\n%s", got)
	}
	_, stderr, code = runSubcommand(t, execRunner{}, "merge-defines", root, "--normalize-docs", "--apply")
	if code != 0 {
		t.Fatalf("apply code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "config.scm")
	if !strings.Contains(got, ";;; define doc") || !strings.Contains(got, ";; item doc") {
		t.Errorf("注释契约未收敛:\n%s", got)
	}
	if _, err := sexp.Parse([]byte(got)); err != nil {
		t.Fatal(err)
	}
}

func TestServiceMultiset(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": `(define %x
  (list (service a-service-type)
        (service a-service-type)
        (simple-service 'n b-service-type)
        '(service quoted-service-type)
        (quote (service quoted-two-service-type))
        (let ((x (service c-service-type))) x)))
`})
	data, err := os.ReadFile(filepath.Join(root, "config.scm"))
	if err != nil {
		t.Fatal(err)
	}
	src, err := sexp.Parse(data)
	if err != nil {
		t.Fatal(err)
	}
	got := serviceMultiset(src.Root, data)
	want := map[string]int{
		"service a-service-type":           2,
		"simple-service 'n b-service-type": 1,
		"service c-service-type":           1,
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("multiset = %#v, want %#v", got, want)
	}
	if sameMultiset(got, want) != true {
		t.Error("同一多重集应相等")
	}
	want["service c-service-type"] = 2
	if sameMultiset(got, want) {
		t.Error("数量不同不应相等")
	}
}
