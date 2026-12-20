// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func readRepoFile(t *testing.T, root, rel string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(rel)))
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func TestExpandTransformsLinuxDefaults(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": `(use-modules (gnu))

((nonguix-transformation-linux)
 (operating-system
   (host-name "t")
   (services (list (service openssh-service-type)))))
`})
	stdout, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root, "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "config.scm")
	if _, err := sexp.Parse([]byte(got)); err != nil {
		t.Fatalf("结果无法解析: %v\n%s", err, got)
	}
	for _, want := range []string{
		"(kernel linux)",
		"(initrd microcode-initrd)",
		"(firmware (cons* linux-firmware %base-firmware))",
		"(nongnu packages linux)",
		"(nongnu system linux-initrd)",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("缺少 %q:\n%s", want, got)
		}
	}
	if strings.Contains(got, "nonguix-transformation-linux") {
		t.Errorf("变换未剥离:\n%s", got)
	}
	if !strings.Contains(stdout, "已写入 1 个文件") {
		t.Errorf("stdout = %s", stdout)
	}
}

func TestExpandTransformsComposeAndGuix(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": `(use-modules (gnu))

((compose (nonguix-transformation-linux #:linux linux-6.12 #:initrd my-initrd #:linux-firmware? #f)
          (nonguix-transformation-guix #:signing-key "keys/nonguix.pub"))
 (operating-system
   (host-name "t")
   (services (append (list (service a-service-type)) %more))))
`})
	_, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root, "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "config.scm")
	for _, want := range []string{
		"(kernel linux-6.12)",
		"(initrd my-initrd)",
		"(simple-service 'nonguix-substitutes guix-service-type",
		"(substitute-urls",
		"https://substitutes.nonguix.org",
		"(authorized-keys",
		"(local-file \"keys/nonguix.pub\")",
		"(gnu services base)",
		"(guix store)",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("缺少 %q:\n%s", want, got)
		}
	}
	if strings.Contains(got, "(firmware") {
		t.Errorf("linux-firmware? #f 仍写入 firmware:\n%s", got)
	}
	if strings.Contains(got, "(nongnu packages linux)") {
		t.Errorf("自定义内核不应自动补 linux 包导入:\n%s", got)
	}
}

func TestExpandTransformsKeepsExistingField(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": `((nonguix-transformation-linux)
 (operating-system
   (host-name "t")
   (kernel my-kernel)))
`})
	_, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root, "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "config.scm")
	if strings.Count(got, "(kernel ") != 1 || !strings.Contains(got, "(kernel my-kernel)") {
		t.Errorf("已有 kernel 被覆写或重复:\n%s", got)
	}
	if !strings.Contains(stderr, "保留原字段") {
		t.Errorf("未提示保留原字段: %s", stderr)
	}
}

func TestExpandTransformsSymbolTarget(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": `(define %base
  (operating-system
    (host-name "base")))

((nonguix-transformation-linux #:linux linux-6.12 #:initrd my-initrd #:firmware my-fw)
 %base)
`})
	_, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root, "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "config.scm")
	for _, want := range []string{"(kernel linux-6.12)", "(initrd my-initrd)", "(firmware my-fw)", "\n%base\n"} {
		if !strings.Contains(got, want) {
			t.Errorf("缺少 %q:\n%s", want, got)
		}
	}
	if strings.Contains(got, "nonguix-transformation") {
		t.Errorf("变换未剥离:\n%s", got)
	}
}

func TestExpandTransformsFlattenInherit(t *testing.T) {
	root := writeRepo(t, map[string]string{"config.scm": `(define %base
  (operating-system
    (host-name "base")
    (kernel linux)
    (locale "en_US.utf8")))

(define %child
  (operating-system
    (inherit %base)
    (host-name "child")))
`})
	_, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root, "--flatten-inherit", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "config.scm")
	if strings.Contains(got, "(inherit") {
		t.Errorf("inherit 未展平:\n%s", got)
	}
	child := got[strings.Index(got, "(define %child"):]
	for _, want := range []string{"(host-name \"child\")", "(kernel linux)", "(locale \"en_US.utf8\")"} {
		if strings.Count(child, want) != 1 {
			t.Errorf("子记录中 %q 应恰好出现一次:\n%s", want, child)
		}
	}
	if strings.Contains(child, "(host-name \"base\")") {
		t.Errorf("子记录不应复制被覆写的 host-name:\n%s", child)
	}
}

func TestExpandTransformsPreviewWritesNothing(t *testing.T) {
	const original = `((nonguix-transformation-linux)
 (operating-system (host-name "t")))
`
	root := writeRepo(t, map[string]string{"config.scm": original})
	stdout, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root)
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	if got := readRepoFile(t, root, "config.scm"); got != original {
		t.Fatalf("预演写盘了:\n%s", got)
	}
	if !strings.Contains(stdout, "未写盘") || !strings.Contains(stdout, "+") {
		t.Errorf("预演未打印计划与 diff: %s", stdout)
	}
}

func TestExpandTransformsFailClosed(t *testing.T) {
	tests := []struct {
		name string
		file string
		args []string
		want string
	}{
		{
			name: "未知变换",
			file: `((compose (nonguix-transformation-linux) (nonguix-transformation-unknown))
 (operating-system (host-name "t")))`,
			want: "不支持的 Nonguix 变换 nonguix-transformation-unknown",
		},
		{
			name: "nvidia 不支持",
			file: `((nonguix-transformation-nvidia #:driver nvda-580)
 (operating-system (host-name "t")))`,
			want: "nonguix-transformation-nvidia",
		},
		{
			name: "linux 未知参数",
			file: `((nonguix-transformation-linux #:magic 1)
 (operating-system (host-name "t")))`,
			want: "不支持参数 #:magic",
		},
		{
			name: "多层 inherit",
			file: `(define %a (operating-system (host-name "a")))
(define %b (operating-system (inherit %a) (kernel k)))
(define %c (operating-system (inherit %b) (host-name "c")))`,
			args: []string{"--flatten-inherit"},
			want: "只能单层展平",
		},
		{
			name: "变换目标含 inherit 未展平",
			file: `(define %a (operating-system (host-name "a")))
((nonguix-transformation-linux) (operating-system (inherit %a)))`,
			want: "先加 --flatten-inherit",
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			root := writeRepo(t, map[string]string{"config.scm": tc.file + "\n"})
			args := append([]string{"expand-transforms", root}, tc.args...)
			_, stderr, code := runSubcommand(t, execRunner{}, args...)
			if code == 0 {
				t.Fatalf("应失败，stderr=%s", stderr)
			}
			if !strings.Contains(stderr, tc.want) {
				t.Errorf("stderr 缺少 %q: %s", tc.want, stderr)
			}
			if got := readRepoFile(t, root, "config.scm"); got != tc.file+"\n" {
				t.Errorf("失败时改写了文件:\n%s", got)
			}
		})
	}
}

func TestExpandTransformsEntryAndLoad(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": `(load "lib/base.scm")
((nonguix-transformation-linux) %base)
`,
		"lib/base.scm": `(define %base (operating-system (host-name "base")))
`,
	})
	_, stderr, code := runSubcommand(t, execRunner{}, "expand-transforms", root, "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	got := readRepoFile(t, root, "lib/base.scm")
	if !strings.Contains(got, "(kernel linux)") {
		t.Errorf("被 load 的父文件未展开:\n%s", got)
	}
	if entry := readRepoFile(t, root, "config.scm"); !strings.Contains(entry, "\n%base\n") {
		t.Errorf("入口包装未替换为符号:\n%s", entry)
	}
}
