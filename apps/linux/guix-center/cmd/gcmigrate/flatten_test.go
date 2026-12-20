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

func requireAbsent(t *testing.T, root, rel string) {
	t.Helper()
	if _, err := os.Stat(filepath.Join(root, filepath.FromSlash(rel))); !os.IsNotExist(err) {
		t.Fatalf("%s 不应存在（err=%v）", rel, err)
	}
}

// requireParses reads a repository file and fails when it does not parse.
func requireParses(t *testing.T, root, rel string) string {
	t.Helper()
	content := readRepoFile(t, root, rel)
	if _, err := sexp.Parse([]byte(content)); err != nil {
		t.Fatalf("%s 无法解析: %v\n%s", rel, err, content)
	}
	return content
}

func TestFlattenModulesTopoOrder(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": `;;; config entry
(use-modules (gnu)
             (my base)
             (my a)
             (my b))

(operating-system
  (host-name "t"))
`,
		"modules/my/base.scm": `(define-module (my base)
  #:export (%base))

(define-public %base '(a))
`,
		"modules/my/a.scm": `(define-module (my a)
  #:use-module (my base)
  #:use-module ((gnu services) #:select (x))
  #:export (a helper)
  #:duplicates (merge-generics)
  #:declarative? #f)

(define-public a (list %base))
(define-public helper (lambda () 1))
`,
		"vendor/my/b.scm": `(define-module (my b)
  #:autoload (my base) %base
  #:use-module (gnu)
  #:no-backtrace
  #:export (b))

(define-public b %base)
`,
	})

	stdout, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "-L", "vendor", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	if !strings.Contains(stdout, "已写入 4 个文件，搬迁 3 个") {
		t.Errorf("stdout = %s", stdout)
	}

	entry := requireParses(t, root, "config.scm")
	if !strings.Contains(entry, "(use-modules (gnu))") {
		t.Errorf("外部导入未保留:\n%s", entry)
	}
	for _, moved := range []string{"(my base)", "(my a)", "(my b)"} {
		if strings.Contains(entry, moved) {
			t.Errorf("入口仍导入 %s:\n%s", moved, entry)
		}
	}
	order := []string{
		`(load "lib/my/base.scm")`,
		`(load "lib/my/a.scm")`,
		`(load "lib/my/b.scm")`,
	}
	last := -1
	for _, line := range order {
		index := strings.Index(entry, line)
		if index < 0 {
			t.Fatalf("入口缺少 %s:\n%s", line, entry)
		}
		if index < last {
			t.Fatalf("load 顺序与拓扑序不一致:\n%s", entry)
		}
		last = index
	}
	if header := strings.Index(entry, ";;; config entry"); header < 0 || header > strings.Index(entry, "(load ") {
		t.Errorf("load 未插入文件头注释之后:\n%s", entry)
	}

	for _, rel := range []string{"lib/my/base.scm", "lib/my/a.scm", "lib/my/b.scm"} {
		requireParses(t, root, rel)
	}
	base := readRepoFile(t, root, "lib/my/base.scm")
	if strings.Contains(base, "define-module") || strings.Contains(base, "define-public") {
		t.Errorf("base 未展平:\n%s", base)
	}
	if !strings.Contains(base, "(define %base '(a))") || strings.HasPrefix(base, "\n") {
		t.Errorf("base 缺少 define 或残留空文件头:\n%s", base)
	}
	a := readRepoFile(t, root, "lib/my/a.scm")
	if !strings.Contains(a, "(use-modules ((gnu services) #:select (x)))") || strings.Contains(a, "(my base)") {
		t.Errorf("a 的模块头未收敛为外部导入:\n%s", a)
	}
	if strings.Contains(a, "define-public") || strings.Count(a, "(define ") != 2 {
		t.Errorf("a 的 define-public 未改为 define:\n%s", a)
	}
	b := readRepoFile(t, root, "lib/my/b.scm")
	if !strings.Contains(b, "(use-modules (gnu))") || strings.Contains(b, "#:autoload") {
		t.Errorf("b 的 autoload 子句未收敛:\n%s", b)
	}
	requireAbsent(t, root, "modules/my/base.scm")
	requireAbsent(t, root, "modules/my/a.scm")
	requireAbsent(t, root, "vendor/my/b.scm")
	requireAbsent(t, root, "modules")
	requireAbsent(t, root, "vendor")
}

func TestFlattenModulesPathRewrite(t *testing.T) {
	tests := []struct {
		name      string
		files     map[string]string
		args      []string
		target    string
		want      []string
		entryWant []string
	}{
		{
			name: "跨目录重算 local-file 与 assume-source-relative-file-name",
			files: map[string]string{
				"config.scm": "(use-modules (my host))\n",
				"modules/my/host.scm": `(define-module (my host)
  #:use-module (gnu)
  #:export (config))

;; (local-file "files/host.txt") 注释里的路径不动
(define config
  (local-file "files/host.txt" #:recursive? #t))
(define rules (assume-source-relative-file-name "files/rules.gpl"))
(define unrelated "files/host.txt")
(define nested #~(local-file "files/nested.txt"))
(define absolute (local-file "/etc/hosts"))
`,
				"modules/my/files/host.txt":   "host",
				"modules/my/files/rules.gpl":  "rules",
				"modules/my/files/nested.txt": "nested",
			},
			args:   []string{"-L", "modules", "--apply"},
			target: "lib/my/host.scm",
			want: []string{
				`(local-file "../../modules/my/files/host.txt" #:recursive? #t)`,
				`(assume-source-relative-file-name "../../modules/my/files/rules.gpl")`,
				`(local-file "../../modules/my/files/nested.txt")`,
				`(define unrelated "files/host.txt")`,
				`;; (local-file "files/host.txt") 注释里的路径不动`,
				`(local-file "/etc/hosts")`,
				"(use-modules (gnu))",
			},
			entryWant: []string{`(load "lib/my/host.scm")`},
		},
		{
			name: "深层子目录多一级 ../",
			files: map[string]string{
				"config.scm": "(use-modules (my deep sub x))\n",
				"modules/my/deep/sub/x.scm": `(define-module (my deep sub x)
  #:export (asset))

(define asset (local-file "files/a.txt"))
`,
				"modules/my/deep/sub/files/a.txt": "a",
			},
			args:   []string{"-L", "modules", "--apply"},
			target: "lib/my/deep/sub/x.scm",
			want: []string{
				`(local-file "../../../../modules/my/deep/sub/files/a.txt")`,
			},
		},
		{
			name: "已在目标路径时不动路径",
			files: map[string]string{
				"config.scm": "(use-modules (gnu) (my a))\n",
				"lib/my/a.scm": `(define-module (my a)
  #:export (asset))

(define asset (local-file "files/a.txt"))
`,
				"lib/my/files/a.txt": "a",
			},
			args:   []string{"-L", "lib", "--out-dir", "lib", "--apply"},
			target: "lib/my/a.scm",
			want: []string{
				`(local-file "files/a.txt")`,
			},
			entryWant: []string{
				"(use-modules (gnu))",
				`(load "lib/my/a.scm")`,
			},
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			root := writeRepo(t, tt.files)
			args := append([]string{"flatten-modules", root}, tt.args...)
			_, stderr, code := runSubcommand(t, execRunner{}, args...)
			if code != 0 {
				t.Fatalf("code=%d stderr=%s", code, stderr)
			}
			content := requireParses(t, root, tt.target)
			for _, want := range tt.want {
				if !strings.Contains(content, want) {
					t.Errorf("%s 缺少 %q:\n%s", tt.target, want, content)
				}
			}
			if len(tt.entryWant) == 0 {
				return
			}
			entry := requireParses(t, root, "config.scm")
			for _, want := range tt.entryWant {
				if !strings.Contains(entry, want) {
					t.Errorf("config.scm 缺少 %q:\n%s", want, entry)
				}
			}
		})
	}
}

func TestFlattenModulesDynamicPathFailClosed(t *testing.T) {
	tests := []struct {
		name string
		file string
		want string
	}{
		{
			name: "string-append 位置",
			file: `(define-module (my a)
  #:use-module (gnu)
  #:export (a))

(define a (local-file (string-append "files" "/a.txt")))
`,
			want: `modules/my/a.scm:5: (string-append "files" "/a.txt")`,
		},
		{
			name: "符号位置",
			file: `(define-module (my a)
  #:use-module (gnu))

(define a (assume-source-relative-file-name rules-name))
`,
			want: "modules/my/a.scm:4: rules-name",
		},
		{
			name: "缺少参数",
			file: `(define-module (my a)
  #:use-module (gnu))

(define a (local-file))
`,
			want: "modules/my/a.scm:4: <<缺少参数>>",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			root := writeRepo(t, map[string]string{
				"config.scm":             "(use-modules (my a) (my b))\n",
				"modules/my/a.scm":       tt.file,
				"modules/my/b.scm":       "(define-module (my b)\n  #:export (b))\n\n(define-public b (local-file \"files/b.txt\"))\n",
				"modules/my/files/b.txt": "b",
			})
			original := readRepoFile(t, root, "modules/my/a.scm")
			_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply")
			if code != 1 {
				t.Fatalf("code=%d stderr=%s", code, stderr)
			}
			if !strings.Contains(stderr, "非字面路径无法重算") || !strings.Contains(stderr, tt.want) {
				t.Errorf("stderr 未列出人工清单:\n%s", stderr)
			}
			requireAbsent(t, root, "lib")
			if got := readRepoFile(t, root, "modules/my/a.scm"); got != original {
				t.Errorf("fail-closed 仍改写了源文件:\n%s", got)
			}
		})
	}
}

func TestFlattenModulesKeepModules(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": "(use-modules (my a))\n\n(operating-system\n  (host-name \"t\"))\n",
		"modules/my/a.scm": `(define-module (my a)
  #:export (a))

(define-public a (local-file "files/a.txt"))
`,
		"modules/my/files/a.txt": "a",
	})
	entry := readRepoFile(t, root, "config.scm")
	stdout, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--keep-modules", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	if !strings.Contains(stdout, "已写入 1 个文件，搬迁 1 个") {
		t.Errorf("stdout = %s", stdout)
	}
	content := requireParses(t, root, "lib/my/a.scm")
	for _, want := range []string{
		"(define-module (my a)",
		"#:export (a)",
		"(define-public a",
		`(local-file "../../modules/my/files/a.txt")`,
	} {
		if !strings.Contains(content, want) {
			t.Errorf("保留模式缺少 %q:\n%s", want, content)
		}
	}
	if got := readRepoFile(t, root, "config.scm"); got != entry {
		t.Errorf("保留模式不应改写入口:\n%s", got)
	}
	requireAbsent(t, root, "modules/my/a.scm")
}

func TestFlattenModulesPreviewWritesNothing(t *testing.T) {
	files := map[string]string{
		"config.scm": "(use-modules (my a))\n",
		"modules/my/a.scm": `(define-module (my a)
  #:export (a))

(define a (local-file "files/a.txt"))
`,
		"modules/my/files/a.txt": "a",
	}
	root := writeRepo(t, files)
	stdout, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	for _, want := range []string{"预演：", "拓扑序", "搬迁计划", "modules/my/a.scm -> lib/my/a.scm", "相对路径重算"} {
		if !strings.Contains(stdout, want) {
			t.Errorf("stdout 缺少 %q:\n%s", want, stdout)
		}
	}
	requireAbsent(t, root, "lib")
	for rel, want := range files {
		if got := readRepoFile(t, root, rel); got != want {
			t.Errorf("预演改写了 %s:\n%s", rel, got)
		}
	}
}

func TestFlattenModulesCycle(t *testing.T) {
	files := map[string]string{
		"config.scm": "(use-modules (my a))\n",
		"modules/my/a.scm": `(define-module (my a)
  #:use-module (my b)
  #:export (a))

(define-public a 1)
`,
		"modules/my/b.scm": `(define-module (my b)
  #:use-module (my a)
  #:export (b))

(define-public b 2)
`,
	}
	root := writeRepo(t, files)
	_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply")
	if code != 1 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	if !strings.Contains(stderr, "循环依赖") {
		t.Errorf("stderr 未报告循环依赖:\n%s", stderr)
	}
	if !strings.Contains(stderr, "modules/my/a.scm -> modules/my/b.scm -> modules/my/a.scm") {
		t.Errorf("stderr 未打印环路径:\n%s", stderr)
	}
	requireAbsent(t, root, "lib")
	for rel, want := range files {
		if got := readRepoFile(t, root, rel); got != want {
			t.Errorf("循环依赖时改写了 %s", rel)
		}
	}
}

func TestFlattenModulesHomeEntry(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": "(use-modules (my sys))\n",
		"home.scm":   "(use-modules (my homeconf))\n",
		"modules/my/sys.scm": `(define-module (my sys)
  #:export (%sys))

(define-public %sys 1)
`,
		"modules/my/homeconf.scm": `(define-module (my homeconf)
  #:use-module (my sys)
  #:export (%home))

(define-public %home %sys)
`,
	})
	_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--home", "home.scm", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	system := requireParses(t, root, "config.scm")
	if strings.Contains(system, "homeconf") {
		t.Errorf("system 入口不应加载 Home 模块:\n%s", system)
	}
	home := requireParses(t, root, "home.scm")
	sysIndex := strings.Index(home, `(load "lib/my/sys.scm")`)
	homeIndex := strings.Index(home, `(load "lib/my/homeconf.scm")`)
	if sysIndex < 0 || homeIndex < 0 {
		t.Fatalf("home 入口缺少拓扑 load:\n%s", home)
	}
	if sysIndex > homeIndex {
		t.Errorf("home 入口 load 顺序与拓扑序不一致:\n%s", home)
	}
}

func TestFlattenModulesLoadDedupe(t *testing.T) {
	tests := []struct {
		name  string
		entry string
	}{
		{
			name:  "已指向新路径不重复插入",
			entry: "(use-modules (my a))\n(load \"lib/my/a.scm\")\n\n(operating-system\n  (host-name \"t\"))\n",
		},
		{
			name:  "旧路径 load 重指到新路径",
			entry: "(use-modules (my a))\n(load \"modules/my/a.scm\")\n\n(operating-system\n  (host-name \"t\"))\n",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			root := writeRepo(t, map[string]string{
				"config.scm":       tt.entry,
				"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
			})
			_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply")
			if code != 0 {
				t.Fatalf("code=%d stderr=%s", code, stderr)
			}
			entry := requireParses(t, root, "config.scm")
			if got := strings.Count(entry, `(load "lib/my/a.scm")`); got != 1 {
				t.Errorf("load 行数 = %d，应为 1:\n%s", got, entry)
			}
			if strings.Contains(entry, "modules/my/a.scm") {
				t.Errorf("入口仍指向旧路径:\n%s", entry)
			}
		})
	}
}

func TestFlattenModulesUsage(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": "(operating-system (host-name \"t\"))\n",
	})
	tests := []struct {
		name string
		args []string
		code int
		want string
	}{
		{
			name: "缺少仓库路径",
			args: []string{"flatten-modules"},
			code: 2,
			want: "需要一个仓库路径",
		},
		{
			name: "多余位置参数",
			args: []string{"flatten-modules", root, "extra"},
			code: 2,
			want: "需要一个仓库路径",
		},
		{
			name: "out-dir 越出仓库",
			args: []string{"flatten-modules", root, "--out-dir", "../lib"},
			code: 2,
			want: "必须是仓库内路径",
		},
		{
			name: "入口不存在",
			args: []string{"flatten-modules", root, "--entry", "absent.scm"},
			code: 1,
			want: "读取入口",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			_, stderr, code := runSubcommand(t, execRunner{}, tt.args...)
			if code != tt.code {
				t.Fatalf("code=%d，应为 %d，stderr=%s", code, tt.code, stderr)
			}
			if !strings.Contains(stderr, tt.want) {
				t.Errorf("stderr 缺少 %q:\n%s", tt.want, stderr)
			}
		})
	}
}

func TestFlattenModulesSelectedImport(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":       "(use-modules ((my a) #:select (a)))\n",
		"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
	})
	_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	entry := requireParses(t, root, "config.scm")
	if strings.Contains(entry, "use-modules") {
		t.Errorf("带修饰的本地导入未剔除:\n%s", entry)
	}
	if !strings.Contains(entry, `(load "lib/my/a.scm")`) {
		t.Errorf("入口缺少 load:\n%s", entry)
	}
	if content := requireParses(t, root, "lib/my/a.scm"); strings.Contains(content, "define-module") {
		t.Errorf("模块头未剥离:\n%s", content)
	}
}

func TestFlattenModulesRejects(t *testing.T) {
	tests := []struct {
		name   string
		files  map[string]string
		args   []string
		code   int
		want   string
		hasLib bool
	}{
		{
			name: "目标路径已存在",
			files: map[string]string{
				"config.scm":       "(use-modules (my a))\n",
				"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
				"lib/my/a.scm":     "(define occupied #t)\n",
			},
			args:   []string{"-L", "modules", "--apply"},
			code:   1,
			want:   "目标路径已存在文件",
			hasLib: true,
		},
		{
			name: "目标路径是目录",
			files: map[string]string{
				"config.scm":        "(use-modules (my a))\n",
				"modules/my/a.scm":  "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
				"lib/my/a.scm/keep": "",
			},
			args:   []string{"-L", "modules", "--apply"},
			code:   1,
			want:   "目标路径已存在目录",
			hasLib: true,
		},
		{
			name: "入口括号不平衡",
			files: map[string]string{
				"config.scm": "(use-modules (my a)\n",
			},
			args: []string{"-L", "modules", "--apply"},
			code: 1,
			want: "缺少匹配的 )",
		},
		{
			name: "模块缺少 define-module",
			files: map[string]string{
				"config.scm":       "(use-modules (my a))\n",
				"modules/my/a.scm": "(define a 1)\n",
			},
			args: []string{"-L", "modules", "--apply"},
			code: 1,
			want: "缺少 (define-module",
		},
		{
			name: "入口被当作模块导入",
			files: map[string]string{
				"config.scm": "(use-modules (config))\n",
			},
			args: []string{"-L", ".", "--apply"},
			code: 1,
			want: "入口文件被当作模块",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			root := writeRepo(t, tt.files)
			_, stderr, code := runSubcommand(t, execRunner{}, append([]string{"flatten-modules", root}, tt.args...)...)
			if code != tt.code {
				t.Fatalf("code=%d，应为 %d，stderr=%s", code, tt.code, stderr)
			}
			if !strings.Contains(stderr, tt.want) {
				t.Errorf("stderr 缺少 %q:\n%s", tt.want, stderr)
			}
			if got := readRepoFile(t, root, "config.scm"); got != tt.files["config.scm"] {
				t.Errorf("拒绝时改写了入口:\n%s", got)
			}
			if _, err := os.Stat(filepath.Join(root, "lib")); err == nil && !tt.hasLib {
				t.Errorf("拒绝时创建了 lib 目录")
			}
		})
	}
}

func TestFlattenModulesAbsolutePaths(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":       "(use-modules (my a))\n",
		"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
	})
	_, stderr, code := runSubcommand(t, execRunner{},
		"flatten-modules", root,
		"-L", filepath.Join(root, "modules"),
		"--out-dir", filepath.Join(root, "lib"),
		"--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	requireParses(t, root, "lib/my/a.scm")
	requireAbsent(t, root, "modules/my/a.scm")
}

func TestFlattenModulesEntryDefineModule(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm": `(define-module (my config)
  #:use-module (gnu)
  #:use-module (my a)
  #:export (%system))

(define-public %system
  (list (service openssh-service-type)))
`,
		"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
	})
	_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	entry := requireParses(t, root, "config.scm")
	for _, want := range []string{"(use-modules (gnu))", `(load "lib/my/a.scm")`, "(define %system"} {
		if !strings.Contains(entry, want) {
			t.Errorf("入口缺少 %q:\n%s", want, entry)
		}
	}
	for _, absent := range []string{"define-module", "define-public", "(my a)"} {
		if strings.Contains(entry, absent) {
			t.Errorf("入口残留 %q:\n%s", absent, entry)
		}
	}
}

func TestFlattenModulesNoTrailingNewline(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":       "(use-modules (gnu) (my a))",
		"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
	})
	_, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply")
	if code != 0 {
		t.Fatalf("code=%d stderr=%s", code, stderr)
	}
	entry := requireParses(t, root, "config.scm")
	want := "(use-modules (gnu))\n(load \"lib/my/a.scm\")\n"
	if entry != want {
		t.Errorf("入口 = %q，应为 %q", entry, want)
	}
}

func TestFlattenModulesApplyTwiceIsNoop(t *testing.T) {
	root := writeRepo(t, map[string]string{
		"config.scm":       "(use-modules (my a))\n",
		"modules/my/a.scm": "(define-module (my a)\n  #:export (a))\n\n(define-public a 1)\n",
	})
	if _, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "modules", "--apply"); code != 0 {
		t.Fatalf("首次 apply: code=%d stderr=%s", code, stderr)
	}
	entry := readRepoFile(t, root, "config.scm")
	module := readRepoFile(t, root, "lib/my/a.scm")
	stdout, stderr, code := runSubcommand(t, execRunner{}, "flatten-modules", root, "-L", "lib", "--apply")
	if code != 0 {
		t.Fatalf("再次 apply: code=%d stderr=%s", code, stderr)
	}
	if !strings.Contains(stdout, "没有需要改写的文件") {
		t.Errorf("再次 apply 不应写盘: %s", stdout)
	}
	if got := readRepoFile(t, root, "config.scm"); got != entry {
		t.Errorf("再次 apply 改写了入口:\n%s", got)
	}
	if got := readRepoFile(t, root, "lib/my/a.scm"); got != module {
		t.Errorf("再次 apply 改写了模块:\n%s", got)
	}
}
