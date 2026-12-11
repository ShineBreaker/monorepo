// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/locales"
)

// ---- 临时配置仓库 ----

// demoServiceModule 覆盖全部 9 类非记录服务配置形态：文件映射（quasiquote）、
// 环境变量 alist、字符串清单、guix-extension、shepherd-timer、hosts、
// profile-packages、udev-rules 与 extra-special-file。@BT@ 在装配时换成
// 反引号，Go 原始字符串没法直接写它。
const demoServiceModule = `(use-modules (gnu)
             (gnu services)
             (guix gexp))

;;; 演示服务集合
;;; 覆盖全部 9 类 ServiceConfig 形态。
(define %demo-services
  (list
   ;; 文件映射（quasiquote 条目）
   (simple-service 'demo-etc etc-service-type
                   (list @BT@("demo/demo.conf"
                           ,(plain-file "demo.conf" "mode = \"demo\"\nlevel = 3\n"))))
   ;; 环境变量对
   (simple-service 'demo-env home-environment-variables-service-type
                   '(("DEMO_KEY" . "demo-value")
                     ("DEMO_MODE" . "debug")))
   ;; 内核模块字符串清单
   (simple-service 'demo-modules kernel-module-loader-service-type
                   '("loop" "tun"))
   ;; 镜像源与授信公钥
   (service guix-service-type
            (guix-extension
             (substitute-urls (list "https://mirror.example.org"))
             (authorized-keys (list (plain-file "demo.pub" "ssh-ed25519 AAAA demo")))))
   ;; Shepherd 定时任务
   (simple-service 'demo-timers shepherd-root-service-type
                   (list (shepherd-timer
                          (list 'demo-timer)
                          #~(calendar-event #:hours '(22) #:minutes '(0))
                          #~(lambda _ #t)
                          #:documentation "夜间清理")))
   ;; Hosts 映射
   (simple-service 'demo-hosts hosts-service-type
                   (list (host "127.0.0.1" "demo.local" (list "demo"))))
   ;; 包扩展
   (simple-service 'demo-profile profile-service-type
                   (list hello))
   ;; udev 规则
   (udev-rules-service 'demo-udev (local-file "files/rules/99-demo.rules"))
   ;; 特殊文件软链
   (extra-special-file "/etc/demo/link" (file-append hello "/bin/hello"))))
`

// demoConfigSCM 带顶层变量 define、过程 define、引用关系与 let 局部绑定。
const demoConfigSCM = `;;; 演示配置仓库
(use-modules (gnu)
             (gnu services)
             (guix gexp))

(load "modules/system/base.scm")
(load "modules/services/demo.scm")

;;; 顶层变量 define，供 Define Peek 回归。
(define %demo-timeout 30)

;;; 过程 define
(define (demo-greet name)
  (string-append "demo-" name))

(define %demo-let-config
  (let ((x %demo-timeout))
    (list x)))

(define %system
  (operating-system
   (host-name "demo-host")
   (timezone "UTC")
   (locale "en_US.utf8")
   (services (append %demo-services %base-services))))

%system
`

const demoBaseModule = `;;; 基类记录：继承徽标与「查看基类定义」的目标。
(define %base-os
  (operating-system
   (host-name "base-host")
   (timezone "UTC")
   (locale "en_US.utf8")))
`

// demoDescriptor 是脚本与密钥板块：存在/+x、缺失与在位/未就绪四种态。
const demoDescriptor = `(guix-center-module
 (id 'demo)
 (title (zh-CN "演示板块") (en "Demo board"))
 (scripts
  (list
   (script (id 'deploy-demo)
           (title (zh-CN "演示脚本") (en "Demo script"))
           (doc (zh-CN "部署演示配置"))
           (path "files/scripts/demo.sh"))
   (script (id 'missing-demo)
           (title (zh-CN "缺脚本") (en "Missing script"))
           (path "files/scripts/missing.sh"))))
 (secrets
  (list
   (secret (id 'demo-key)
           (title (zh-CN "演示密钥") (en "Demo key"))
           (path "files/secrets/demo.key")
           (kind 'key))
   (secret (id 'demo-missing)
           (title (zh-CN "未就绪密钥") (en "Not yet"))
           (path "files/secrets/missing.age")
           (kind 'ciphertext)))))
`

const demoScriptBody = "#!/bin/sh\necho demo\n"

func demoRepoFiles() map[string]string {
	return map[string]string{
		"config.scm":                          demoConfigSCM,
		"modules/system/base.scm":             demoBaseModule,
		"modules/services/demo.scm":           strings.ReplaceAll(demoServiceModule, "@BT@", "`"),
		"guix-center/modules/demo/module.scm": demoDescriptor,
		"files/scripts/demo.sh":               demoScriptBody,
		"files/rules/99-demo.rules":           "SUBSYSTEM==\"usb\", MODE=\"0660\"\n",
		"files/secrets/demo.key":              "AGE-SECRET-KEY-DEMO\n",
		".hidden/x.txt":                       "hidden\n",
	}
}

// writeDemoRepo 写出临时仓库，给脚本 +x，返回仓库根。
func writeDemoRepo(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	for rel, data := range demoRepoFiles() {
		full := filepath.Join(root, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		mode := os.FileMode(0o644)
		if rel == "files/scripts/demo.sh" {
			mode = 0o755
		}
		if err := os.WriteFile(full, []byte(data), mode); err != nil {
			t.Fatal(err)
		}
	}
	// 编辑历史链需要 git 仓库；不提交，快照走 refs/guix-center/history。
	gitInitDemo(t, root)
	return root
}

// commitDemoRepo 提交整个仓库：未提交修改与 M 徽标都以此为前提。
func commitDemoRepo(t *testing.T, root string) {
	t.Helper()
	run := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = root
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %s %v", args, out, err)
		}
	}
	gitInitDemo(t, root)
	run("add", "-A")
	run("-c", "user.name=demo", "-c", "user.email=demo@example.com", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "test(gui): fixture")
}

// gitInitDemo 初始化仓库：快照链依赖 git 对象库，不需要首个提交。
func gitInitDemo(t *testing.T, root string) {
	t.Helper()
	cmd := exec.Command("git", "init", "-q")
	cmd.Dir = root
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git init: %s %v", out, err)
	}
}

func isolateAppEnv(t *testing.T) {
	t.Helper()
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
}

func newIsolatedApp(t *testing.T) *app.App {
	t.Helper()
	isolateAppEnv(t)
	core := app.New()
	t.Cleanup(core.WaitIdle)
	return core
}

func openDemoApp(t *testing.T, root string) *app.App {
	t.Helper()
	core := newIsolatedApp(t)
	if err := core.Open(root); err != nil {
		t.Fatalf("打开演示仓库: %v", err)
	}
	core.WaitIdle()
	return core
}

// snapshotCount 是编辑快照链的长度，链不存在时是 0。
func snapshotCount(core *app.App) int {
	snaps, err := core.Snapshots()
	if err != nil {
		return 0
	}
	return len(snaps)
}

func mustRead(t *testing.T, root, rel string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(rel)))
	if err != nil {
		t.Fatalf("读取 %s: %v", rel, err)
	}
	return string(data)
}

// focusFieldInput 把焦点放到一个文本输入上。TextInput 的值不进文本遍历，
// 只在无障碍树里露出来；按值找到它的布局框再点进去。
func focusFieldInput(t *testing.T, tt *ui.Tester, value string) {
	t.Helper()
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && info.Value == value {
			tt.ClickAt(info.Bounds.Center())
			return
		}
	}
	t.Fatalf("没有值为 %q 的输入框: %v", value, tt.Texts())
}

func collectionIDs(cols []Collection) []string {
	ids := make([]string, 0, len(cols))
	for _, col := range cols {
		ids = append(ids, col.ID)
	}
	return ids
}

func findServiceCollection(t *testing.T, cols []Collection, define string) Collection {
	t.Helper()
	for _, col := range cols {
		if col.Kind == "services" && strings.Contains(col.ID, define) {
			return col
		}
	}
	t.Fatalf("没有服务集合 %q，现有 %v", define, collectionIDs(cols))
	return Collection{}
}

func collectionItems(col Collection) []Item {
	var out []Item
	for _, group := range col.Groups {
		out = append(out, group.Items...)
	}
	return out
}

func findItem(t *testing.T, col Collection, text string) Item {
	t.Helper()
	for _, it := range collectionItems(col) {
		if strings.Contains(it.Text, text) {
			return it
		}
	}
	texts := make([]string, 0)
	for _, it := range collectionItems(col) {
		texts = append(texts, it.Text)
	}
	t.Fatalf("集合 %s 没有条目 %q，现有 %v", col.ID, text, texts)
	return Item{}
}

// ---- 1. Define Peek 与 plain-file 内嵌正文 ----

// TestDefinePeekAndPlainFileEdits 走真实仓库的 Define Peek：变量、过程与
// let 局部绑定都经保存入链，plain-file 正文的引号与换行转义后写回。
func TestDefinePeekAndPlainFileEdits(t *testing.T) {
	root := writeDemoRepo(t)
	core := openDemoApp(t, root)
	src := NewAppSource(core)
	sh := New(src)

	variable, ok := src.LookupSymbol("", "%demo-timeout")
	if !ok || variable.Kind != config.SymbolVariable || variable.File != "config.scm" {
		t.Fatalf("变量 define: %+v %v", variable, ok)
	}
	sh.openDefinePeek(variable)
	if !sh.peek.open.Get() || sh.peek.symbol.Name != "%demo-timeout" {
		t.Fatalf("Define Peek 未打开: %+v", sh.peek.symbol)
	}
	refs := src.SymbolReferences("%demo-timeout")
	if len(refs) == 0 {
		t.Fatal("let 里的引用没有进反向引用清单")
	}

	tt := ui.NewTester(sh.definePeekDialog, 960, 720)
	tt.Frame()
	wants := []string{
		"%demo-timeout",
		"变量 define",
		"config.scm:" + itoa(variable.Line),
		"被 " + itoa(len(refs)) + " 处引用",
		"反向引用位置（点击跳转到文件页）",
		refs[0].File + ":" + itoa(refs[0].Line) + " (" + refs[0].Context + ")",
	}
	for _, want := range wants {
		if !tt.HasText(want) {
			t.Fatalf("Define Peek 缺少 %q: %v", want, tt.Texts())
		}
	}

	before := snapshotCount(core)
	sh.peekEditor().Buffer.Set("(define %demo-timeout 45)")
	sh.saveDefinePeek()
	core.WaitIdle()
	if sh.peek.err.Get() != "" {
		t.Fatalf("保存变量 define: %s", sh.peek.err.Get())
	}
	if sh.peek.open.Get() {
		t.Fatal("保存后 Define Peek 仍打开")
	}
	if got := mustRead(t, root, "config.scm"); !strings.Contains(got, "(define %demo-timeout 45)") {
		t.Fatalf("变量 define 未写回: %s", got)
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("快照链未增长: %d -> %d", before, after)
	}

	proc, ok := src.LookupSymbol("", "demo-greet")
	if !ok || proc.Kind != config.SymbolProcedure {
		t.Fatalf("过程 define: %+v %v", proc, ok)
	}
	sh.openDefinePeek(proc)
	tt.Frame()
	if !tt.HasText("过程 define") {
		t.Fatalf("过程 define 徽标缺失: %v", tt.Texts())
	}
	before = snapshotCount(core)
	sh.peekEditor().Buffer.Set("(define (demo-greet name)\n  (string-append \"hi-\" name))")
	sh.saveDefinePeek()
	core.WaitIdle()
	if got := mustRead(t, root, "config.scm"); !strings.Contains(got, "\"hi-\"") {
		t.Fatalf("过程 define 未写回: %s", got)
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("过程 define 未入快照链: %d -> %d", before, after)
	}

	// let 局部绑定：区间正好是 (x %demo-timeout) 这一对。
	const pair = "(x %demo-timeout)"
	configText := mustRead(t, root, "config.scm")
	start := strings.Index(configText, pair)
	if start < 0 {
		t.Fatalf("config.scm 里找不到局部绑定 %q", pair)
	}
	local := config.SymbolInfo{
		Name:       "x",
		Kind:       config.SymbolLocal,
		File:       "config.scm",
		Start:      start,
		End:        start + len(pair),
		LocalScope: "%demo-let-config",
		Snippet:    pair,
	}
	sh.openDefinePeek(local)
	tt.Frame()
	if !tt.HasText("局部 let 绑定") || !tt.HasText("位于 %demo-let-config 的局部绑定") {
		t.Fatalf("局部绑定提示缺失: %v", tt.Texts())
	}
	before = snapshotCount(core)
	sh.peekEditor().Buffer.Set("(x 60)")
	sh.saveDefinePeek()
	core.WaitIdle()
	if got := mustRead(t, root, "config.scm"); !strings.Contains(got, "(let ((x 60))") {
		t.Fatalf("局部绑定未写回: %s", got)
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("局部绑定未入快照链: %d -> %d", before, after)
	}

	// plain-file 内嵌正文：转义引号、换行与反斜杠。
	col := findServiceCollection(t, src.Collections(), "%demo-services")
	item := findItem(t, col, "demo-etc")
	var plain config.AssetRef
	for _, asset := range src.ServiceAssets(col.ID, item.Index) {
		if asset.Kind == config.AssetPlainFile && asset.ContentNode != nil {
			plain = asset
		}
	}
	if plain.TargetPath == "" && plain.Name == "" {
		t.Fatalf("没有找到 plain-file 资产: %+v", src.ServiceAssets(col.ID, item.Index))
	}
	sh.openPlainFileEditor(plain)
	if !sh.peek.plainOpen.Get() {
		t.Fatal("plain-file 编辑框未打开")
	}
	tt = ui.NewTester(sh.plainFileDialog, 900, 640)
	tt.Frame()
	if !tt.HasText("内嵌文件：" + plain.Name) {
		t.Fatalf("plain-file 标题缺失: %v", tt.Texts())
	}

	content := "mode = \"release\"\nport = 9090\nnotes = \"a\\\\b\"\n"
	before = snapshotCount(core)
	sh.plainTextEditor().Buffer.Set(content)
	sh.savePlainFile()
	core.WaitIdle()
	if sh.peek.plainErr.Get() != "" {
		t.Fatalf("保存 plain-file: %s", sh.peek.plainErr.Get())
	}
	if sh.peek.plainOpen.Get() {
		t.Fatal("保存后 plain-file 对话框仍打开")
	}
	moduleText := mustRead(t, root, "modules/services/demo.scm")
	// 引号与反斜杠必须转义成合法 Scheme 字符串；换行可以按字面量保留，
	// 回读相等才是转义正确与否的判据。
	if !strings.Contains(moduleText, "\\\"release\\\"") || !strings.Contains(moduleText, "notes = \\\"a") {
		t.Fatalf("正文里的引号没有转义: %s", moduleText)
	}
	var roundTrip string
	for _, asset := range src.ServiceAssets(col.ID, item.Index) {
		if asset.Kind == config.AssetPlainFile {
			roundTrip = asset.InlineText
		}
	}
	if roundTrip != content {
		t.Fatalf("plain-file 回读 %q，期望 %q", roundTrip, content)
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("plain-file 编辑未入快照链: %d -> %d", before, after)
	}
}

// ---- 2. 文件页任意脚本编辑 ----

// TestRepoFileBrowseHiddenAndEdit 走文件页：有未提交修改的脚本照常列出并带
// M，隐藏目录默认过滤、开关后可见；编辑保存保留 +x 并写入快照链，外部改动
// 后的保存把冲突留在 s.peek.fileErr。
func TestRepoFileBrowseHiddenAndEdit(t *testing.T) {
	root := writeDemoRepo(t)
	commitDemoRepo(t, root)
	scriptRel := "files/scripts/demo.sh"
	scriptFull := filepath.Join(root, filepath.FromSlash(scriptRel))
	if err := os.WriteFile(scriptFull, []byte("#!/bin/sh\necho changed-by-user\n"), 0o755); err != nil {
		t.Fatal(err)
	}

	core := openDemoApp(t, root)
	src := NewAppSource(core)
	sh := New(src)

	var modified bool
	for _, entry := range src.GitState().Entries {
		if entry.Path == scriptRel {
			modified = true
		}
	}
	if !modified {
		t.Fatalf("脚本没有出现在未提交修改里: %+v", src.GitState().Entries)
	}

	tt := ui.NewTester(sh.pageFiles, 1200, 800)
	tt.Frame()
	if !tt.HasText(scriptRel) {
		t.Fatalf("未提交修改的脚本被文件页藏掉了: %v", tt.Texts())
	}
	// 文件树里默认全部目录折叠，隐藏目录本身不列出（连它的目录行
	// 都没有）。
	if tt.HasText(".hidden") {
		t.Fatalf("隐藏目录默认不该列出: %v", tt.Texts())
	}
	if err := tt.Click("显示隐藏目录"); err != nil {
		t.Fatalf("切换隐藏目录开关: %v", err)
	}
	tt.Frame()
	if !tt.HasText(".hidden") {
		t.Fatalf("开关后隐藏目录行不可见: %v", tt.Texts())
	}
	// 树默认折叠：点开目录行才看到里面的文件。
	if err := tt.Click(".hidden"); err != nil {
		t.Fatalf("点开隐藏目录: %v", err)
	}
	tt.Frame()
	if !tt.HasText("x.txt") {
		t.Fatalf("展开隐藏目录后文件不可见: %v", tt.Texts())
	}

	sh.openRepoFileForEdit(scriptRel, true)
	core.WaitIdle()
	if sh.config.codePath != scriptRel || !sh.peek.fileEditing.Peek() || sh.config.code == nil {
		t.Fatalf("文件未进入编辑模式: path=%q editing=%v code=%v", sh.config.codePath, sh.peek.fileEditing.Peek(), sh.config.code)
	}
	if sh.config.code.ReadOnly {
		t.Fatal("编辑模式下编辑器仍只读")
	}

	tt = ui.NewTester(sh.pageFiles, 1200, 800)
	tt.Frame()
	if !tt.HasText("+x 可执行") || !tt.HasText("退出编辑") || !tt.HasText("保存 (Ctrl+S)") {
		t.Fatalf("编辑模式控件缺失: %v", tt.Texts())
	}
	if err := tt.Click("退出编辑"); err != nil {
		t.Fatalf("退出编辑: %v", err)
	}
	tt.Frame()
	if sh.peek.fileEditing.Peek() || !sh.config.code.ReadOnly {
		t.Fatal("退出编辑后应回到只读")
	}
	if err := tt.Click("编辑文件"); err != nil {
		t.Fatalf("重新进入编辑: %v", err)
	}
	tt.Frame()
	if !sh.peek.fileEditing.Peek() || sh.config.code.ReadOnly {
		t.Fatal("重新进入编辑后应可写")
	}

	before := snapshotCount(core)
	sh.config.code.Buffer.Set("#!/bin/sh\nset -eu\necho edited\n")
	if err := tt.Click("保存 (Ctrl+S)"); err != nil {
		t.Fatalf("保存按钮: %v", err)
	}
	core.WaitIdle()
	if sh.peek.fileErr.Get() != "" {
		t.Fatalf("保存报错: %s", sh.peek.fileErr.Get())
	}
	if got := mustRead(t, root, scriptRel); got != "#!/bin/sh\nset -eu\necho edited\n" {
		t.Fatalf("脚本内容未写回: %q", got)
	}
	info, err := os.Stat(scriptFull)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm()&0o111 == 0 {
		t.Fatalf("保存丢了 +x: %v", info.Mode())
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("脚本编辑未入快照链: %d -> %d", before, after)
	}

	// 外部改动后保存：SHA 不符，错误留在 s.peek.fileErr，磁盘内容不动。
	if err := os.WriteFile(scriptFull, []byte("#!/bin/sh\necho external\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	conflictBefore := snapshotCount(core)
	sh.config.code.Buffer.Set("#!/bin/sh\necho mine\n")
	sh.saveCurrentRepoFile()
	core.WaitIdle()
	if !strings.Contains(sh.peek.fileErr.Get(), errs.ErrChangedExternally.Error()) {
		t.Fatalf("冲突未落进 fileErr: %q", sh.peek.fileErr.Get())
	}
	if got := mustRead(t, root, scriptRel); got != "#!/bin/sh\necho external\n" {
		t.Fatalf("冲突保存覆盖了外部内容: %q", got)
	}
	if after := snapshotCount(core); after != conflictBefore {
		t.Fatalf("失败的保存写了快照: %d -> %d", conflictBefore, after)
	}
	tt.Frame()
	if !tt.HasText(sh.peek.fileErr.Get()) {
		t.Fatalf("冲突错误没有展示在文件页: %q", sh.peek.fileErr.Get())
	}
}

// ---- 3. 服务展开区 9 类卡片与条目级片段 ----

// TestComplexConfigServiceCardsAllKinds 逐类展开 9 种 ServiceConfig，渲染
// 无 panic，也不出现「schema 不在频道索引里」这类误导文案。
func TestComplexConfigServiceCardsAllKinds(t *testing.T) {
	root := writeDemoRepo(t)
	core := openDemoApp(t, root)
	src := NewAppSource(core)
	sh := New(src)
	col := findServiceCollection(t, src.Collections(), "%demo-services")

	cards := []struct {
		item   string
		marker string
		kind   config.ServiceConfigKind
	}{
		{"demo-etc", "内嵌: demo.conf", config.ServiceFileMap},
		{"demo-env", "新增键值对", config.ServicePairs},
		{"demo-modules", "新增项", config.ServiceStrings},
		{"guix", "二进制镜像源（substitute-urls）", config.ServiceGuixExt},
		{"demo-timers", "夜间清理", config.ServiceShepherdTimer},
		{"demo-hosts", "demo.local", config.ServiceHosts},
		{"demo-profile", "包扩展", config.ServiceProfilePkgs},
		{"demo-udev", "Udev 规则服务", config.ServiceUdevRules},
		{"/etc/demo/link", "特殊文件路径映射", config.ServiceSpecialFile},
	}
	items := collectionItems(col)
	if len(items) != len(cards) {
		t.Fatalf("服务条目 %d 个，期望 %d: %+v", len(items), len(cards), items)
	}
	for _, card := range cards {
		item := findItem(t, col, card.item)
		cfg := src.ServiceConfig(col.ID, item.Index)
		if cfg == nil || cfg.Kind != string(card.kind) {
			t.Fatalf("%s 的配置形态 = %+v，期望 %s", card.item, cfg, card.kind)
		}
		sh.config.expandedService = col.ID + "#" + itoa(item.Index)
		tt := ui.NewTester(sh.pageServices, 1200, 900)
		tt.Frame()
		if !tt.HasText(card.marker) {
			texts := tt.Texts()
			if len(texts) > 30 {
				texts = texts[:30]
			}
			t.Fatalf("%s 展开区缺少 %q: %v", card.item, card.marker, texts)
		}
		if tt.HasText(locales.ServiceSchemaMissing()) {
			t.Fatalf("%s 的展开区挂了误导性的 schema 文案: %v", card.item, tt.Texts())
		}
	}
}

// TestComplexConfigServiceEntrySnippetAndMissingModules 钉住条目级片段：
// 只替换单条 (simple-service …)，缺 use-modules 时检出建议模块并一键补齐。
func TestComplexConfigServiceEntrySnippetAndMissingModules(t *testing.T) {
	root := writeDemoRepo(t)
	core := openDemoApp(t, root)
	src := NewAppSource(core)
	sh := New(src)
	col := findServiceCollection(t, src.Collections(), "%demo-services")
	item := findItem(t, col, "demo-timers")

	sh.openServiceEntrySnippet(col, item)
	if !sh.config.snippetOpen.Get() || sh.config.snippetEntryColl != col.ID || sh.config.snippetEntryIndex != item.Index {
		t.Fatalf("条目级片段未打开: coll=%q index=%d open=%v", sh.config.snippetEntryColl, sh.config.snippetEntryIndex, sh.config.snippetOpen.Get())
	}
	if !strings.Contains(sh.config.snippetText, "shepherd-timer") || !strings.Contains(sh.config.snippetText, "demo-timers") {
		t.Fatalf("片段不是这条 shepherd 条目: %q", sh.config.snippetText)
	}
	if strings.Contains(sh.config.snippetText, "define %demo-services") {
		t.Fatalf("条目级片段混入了整个集合 define: %q", sh.config.snippetText)
	}

	tt := ui.NewTester(sh.snippetDialog, 900, 700)
	tt.Frame()
	if !tt.HasText("仅替换当前服务条目自身字节区间") {
		t.Fatalf("条目级片段提示缺失: %v", tt.Texts())
	}

	sh.checkSnippetMissingImports()
	if !slices.Contains(sh.config.snippetMissingMods, "gnu services shepherd") {
		t.Fatalf("缺失导入检出 = %v，期望含 gnu services shepherd", sh.config.snippetMissingMods)
	}
	tt.Frame()
	if !tt.HasText("检测到可能缺失的模块导入") {
		t.Fatalf("缺失导入横幅缺失: %v", tt.Texts())
	}
	if err := tt.Click("一键补齐 use-modules"); err != nil {
		t.Fatalf("一键补齐 use-modules: %v", err)
	}
	core.WaitIdle()
	if len(sh.config.snippetMissingMods) != 0 {
		t.Fatalf("补齐后仍报缺失: %v", sh.config.snippetMissingMods)
	}
	moduleText := mustRead(t, root, "modules/services/demo.scm")
	if !strings.Contains(moduleText, "(gnu services shepherd)") {
		t.Fatalf("use-modules 未补齐: %s", moduleText)
	}

	before := snapshotCount(core)
	edited := strings.Replace(sh.config.snippetText, "'demo-timers", "'demo-timers-v2", 1)
	sh.snippetEditor().Buffer.Set(edited)
	sh.applySnippet()
	core.WaitIdle()
	if sh.config.snippetErr.Get() != "" {
		t.Fatalf("应用条目片段: %s", sh.config.snippetErr.Get())
	}
	if sh.config.snippetOpen.Get() {
		t.Fatal("应用后片段对话框仍打开")
	}
	moduleText = mustRead(t, root, "modules/services/demo.scm")
	if !strings.Contains(moduleText, "'demo-timers-v2") {
		t.Fatalf("条目片段未写回: %s", moduleText)
	}
	if !strings.Contains(moduleText, "'demo-etc") || !strings.Contains(moduleText, "'demo-hosts") {
		t.Fatalf("条目级替换损坏了同集合的其他条目: %s", moduleText)
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("条目片段未入快照链: %d -> %d", before, after)
	}
}

// ---- 4. simple-service 向导 ----

// wizardTestSource 在真实 app 适配层上替换模板规划与写入：PlanSimpleService
// 的产物随后接入，测试只钉向导的预览、错误与成功闭合。
type wizardTestSource struct {
	*AppSource
	planErr  error
	applyErr error
	applied  []config.SimpleServiceSpec
}

func (s *wizardTestSource) PlanSimpleService(collID string, spec config.SimpleServiceSpec) (config.SimpleServicePlan, error) {
	if s.planErr != nil {
		return config.SimpleServicePlan{}, s.planErr
	}
	name := spec.Name
	if name == "" {
		name = "demo"
	}
	return config.SimpleServicePlan{
		Entry:   "(simple-service '" + name + " " + string(spec.Kind) + "-service-type (list))",
		Modules: []string{"gnu services", "guix gexp"},
		Files:   []config.ScaffoldFile{{Path: "files/rules/demo.conf", Data: []byte("demo\n")}},
	}, nil
}

func (s *wizardTestSource) ApplySimpleService(collID string, spec config.SimpleServiceSpec) (string, error) {
	s.applied = append(s.applied, spec)
	if s.applyErr != nil {
		return "", s.applyErr
	}
	path := "files/scripts/" + spec.Name
	if err := s.App.WriteRepoFile(path, []byte("#!/bin/sh\necho demo\n"), [32]byte{}, app.WriteFileOptions{
		Create:     true,
		Executable: true,
		Summary:    "新建配套文件 " + path,
	}); err != nil {
		return "", err
	}
	return path, nil
}

// TestServiceWizardScenariosAndPalette 逐一切换 7 个场景，预览随输入更新，
// 创建后闭合到新建脚本，失败留对话框；Ctrl+K 的 cmd:service-wizard 同样打开。
func TestServiceWizardScenariosAndPalette(t *testing.T) {
	root := writeDemoRepo(t)
	core := openDemoApp(t, root)
	src := &wizardTestSource{AppSource: NewAppSource(core)}
	sh := New(src)

	sh.openServiceWizard(config.SimpleFileMap, "home")
	if !sh.wizard.open.Get() || sh.wizard.kind.Get() != string(config.SimpleFileMap) {
		t.Fatalf("向导未打开: open=%v kind=%q", sh.wizard.open.Get(), sh.wizard.kind.Get())
	}
	if sh.wizard.collID.Get() == "" {
		t.Fatal("向导没有选中目标服务集合")
	}

	tt := ui.NewTester(sh.serviceWizardDialog, 1000, 760)
	tt.Frame()
	if !tt.HasText("添加自定义 / 扩展服务向导") || !tt.HasText("创建并写入") {
		t.Fatalf("向导标题或确认按钮缺失: %v", tt.Texts())
	}

	markers := map[config.SimpleServiceKind]string{
		config.SimpleFileMap:      "映射配置文件参数",
		config.SimpleEnvVars:      "环境变量参数",
		config.SimpleShepherd:     "Shepherd 守护 / 定时任务参数",
		config.SimpleUdev:         "硬件 Udev 规则参数",
		config.SimpleActivation:   "激活钩子参数",
		config.SimpleGuixMirror:   "Substitute 镜像源参数",
		config.SimpleHostsSpecial: "Hosts / 特殊软链参数",
	}
	if len(wizardScenarios) != len(markers) {
		t.Fatalf("向导场景 %d 个，期望 %d 个", len(wizardScenarios), len(markers))
	}
	for _, sc := range wizardScenarios {
		marker, ok := markers[sc.kind]
		if !ok {
			t.Fatalf("场景 %q 的类型 %q 没有登记断言", sc.label, sc.kind)
		}
		if err := tt.Click(sc.label); err != nil {
			t.Fatalf("切换场景 %q: %v", sc.label, err)
		}
		tt.Frame()
		if got := sh.wizard.kind.Get(); got != string(sc.kind) {
			t.Fatalf("场景 %q 的 kind = %q", sc.label, got)
		}
		if !tt.HasText(marker) {
			t.Fatalf("场景 %q 的表单缺少 %q: %v", sc.label, marker, tt.Texts())
		}
	}

	// 回到文件映射，填必填项后预览。
	sh.openServiceWizard(config.SimpleFileMap, "home")
	sh.wizard.name.Set("demo-sync")
	sh.wizard.fileTarget.Set("demo/demo.conf")
	tt.Frame()
	if !tt.HasText("实时预览") || !tt.HasText("(gnu services)") {
		t.Fatalf("实时预览缺失: %v", tt.Texts())
	}
	if !tt.HasText("将新建: files/rules/demo.conf") {
		t.Fatalf("预览没有列出配套文件: %v", tt.Texts())
	}

	before := snapshotCount(core)
	if err := tt.Click("创建并写入"); err != nil {
		t.Fatalf("创建并写入: %v", err)
	}
	core.WaitIdle()
	if len(src.applied) != 1 {
		t.Fatalf("ApplySimpleService 调用 %d 次，期望 1", len(src.applied))
	}
	if got := src.applied[0]; got.Kind != config.SimpleFileMap || got.Name != "demo-sync" || got.FileTarget != "demo/demo.conf" {
		t.Fatalf("向导提交的 spec = %+v", got)
	}
	if sh.wizard.open.Get() {
		t.Fatalf("创建后向导仍打开: %s", sh.wizard.err.Get())
	}
	created := "files/scripts/demo-sync"
	if sh.config.codePath != created || !sh.peek.fileEditing.Peek() {
		t.Fatalf("创建后没有打开新文件: path=%q editing=%v", sh.config.codePath, sh.peek.fileEditing.Peek())
	}
	info, err := os.Stat(filepath.Join(root, filepath.FromSlash(created)))
	if err != nil {
		t.Fatalf("配套脚本未创建: %v", err)
	}
	if info.Mode().Perm()&0o111 == 0 {
		t.Fatalf("配套脚本缺少 +x: %v", info.Mode())
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("向导写入未入快照链: %d -> %d", before, after)
	}

	// 规划失败与写入失败的展示：预览给出错误、创建把错误留在对话框。
	src.planErr = errs.ErrNotImplemented
	src.applyErr = errs.ErrNotImplemented
	sh.openServiceWizard(config.SimpleEnvVars, "home")
	tt = ui.NewTester(sh.serviceWizardDialog, 1000, 760)
	tt.Frame()
	wantPreview := "填写必填项后实时预览 S-exp：" + errs.ErrNotImplemented.Error()
	if !tt.HasText(wantPreview) {
		t.Fatalf("规划失败没有展示在预览: %v", tt.Texts())
	}
	if err := tt.Click("创建并写入"); err != nil {
		t.Fatalf("失败路径的创建按钮: %v", err)
	}
	tt.Frame()
	if !sh.wizard.open.Get() {
		t.Fatal("写入失败后向导不该关闭")
	}
	if !strings.Contains(sh.wizard.err.Get(), errs.ErrNotImplemented.Error()) {
		t.Fatalf("写入失败未落进向导错误: %q", sh.wizard.err.Get())
	}

	t.Run("Ctrl+K 命令打开向导", func(t *testing.T) {
		fake := New(fakeSource{})
		kt := ui.NewTester(fake.View, 1280, 860)
		kt.Frame()
		kt.Key(ui.Ctrl, ui.KeyK)
		kt.Frame()
		if !fake.palette.Open.Get() {
			t.Fatal("Ctrl+K 没有打开命令面板")
		}
		kt.Type("wizard")
		kt.Frame()
		item := "添加自定义 / 扩展服务（simple-service 向导）"
		if !kt.HasText(item) {
			t.Fatalf("命令面板没有向导指令: %v", kt.Texts())
		}
		if err := kt.Click(item); err != nil {
			t.Fatalf("点击向导指令: %v", err)
		}
		kt.Frame()
		if !fake.wizard.open.Get() || fake.wizard.kind.Get() != "file-map" {
			t.Fatalf("cmd:service-wizard 未打开向导: open=%v kind=%q", fake.wizard.open.Get(), fake.wizard.kind.Get())
		}
	})

	t.Run("真实模板引擎规划与落盘配套脚本", func(t *testing.T) {
		root := writeDemoRepo(t)
		core := newIsolatedApp(t)
		if err := core.Open(root); err != nil {
			t.Fatal(err)
		}
		core.WaitIdle()
		realSh := New(NewAppSource(core))
		realSh.openServiceWizard(config.SimpleFileMap, "home")
		realSh.wizard.name.Set("gui-real-mpv")
		realSh.wizard.fileTarget.Set("mpv/gui-real.conf")
		realSh.wizard.fileSource.Set("files/rules/gui-real.conf")
		realSh.wizard.fileContent.Set("vo=gpu\n")
		realSh.wizard.fileInline.Set(false)
		realSh.wizard.desc.Set("GUI 端到端测试")
		wt := ui.NewTester(realSh.serviceWizardDialog, 1000, 760)
		wt.Frame()
		if !wt.HasText("files/rules/gui-real.conf") {
			t.Fatalf("真实模板预览未包含脚手架文件: %v", wt.Texts())
		}
		if err := wt.Click("创建并写入"); err != nil {
			t.Fatalf("点击创建并写入失败: %v", err)
		}
		core.WaitIdle()
		wt.Frame()
		if realSh.wizard.open.Get() {
			t.Fatalf("真实模板写入失败，向导未关闭: err=%q", realSh.wizard.err.Get())
		}
		got, err := os.ReadFile(filepath.Join(root, "files/rules/gui-real.conf"))
		if err != nil || string(got) != "vo=gpu\n" {
			t.Fatalf("配套文件未正确落盘: err=%v data=%q", err, string(got))
		}
	})
}

// ---- 5. M4 继承决策、多主机切换与内嵌 Home ----

// m4TestSource 是轻量的 Source + Actions + AdvancedSource：app 适配层补齐
// 全部方法，本类型只覆写 M4 关心的几个入口并记录调用。
type m4TestSource struct {
	*AppSource
	repoPath    string
	fields      map[string][]Field
	cols        []Collection
	hosts       []config.RepoHost
	active      string
	embedded    bool
	parent      config.SymbolInfo
	refs        []config.SymbolRef
	overrideErr error

	switched   []string
	overridden []string
	setFields  []string
}

func (s *m4TestSource) Overview() Overview {
	ov := s.AppSource.Overview()
	ov.RepoPath = s.repoPath
	ov.RepoBranch = "main"
	return ov
}

func (s *m4TestSource) Fields(group string) []Field { return s.fields[group] }

func (s *m4TestSource) Collections() []Collection { return s.cols }

func (s *m4TestSource) Hosts() []config.RepoHost { return s.hosts }

func (s *m4TestSource) ActiveHost() string { return s.active }

func (s *m4TestSource) SelectHost(name string) error {
	s.switched = append(s.switched, name)
	return nil
}

func (s *m4TestSource) EmbeddedHome() bool { return s.embedded }

// RepoIsGit 让首启的 git-init 对话框不压住窗口：M4 的交互默认在 git 仓库里。
func (s *m4TestSource) RepoIsGit() bool { return true }

func (s *m4TestSource) OverrideInheritedField(fieldID, value string) error {
	if s.overrideErr != nil {
		return s.overrideErr
	}
	s.overridden = append(s.overridden, fieldID+"="+value)
	return nil
}

func (s *m4TestSource) SetField(id, value string) error {
	s.setFields = append(s.setFields, id+"="+value)
	return nil
}

func (s *m4TestSource) LookupSymbol(file, name string) (config.SymbolInfo, bool) {
	if name == s.parent.Name {
		return s.parent, true
	}
	return s.AppSource.LookupSymbol(file, name)
}

func (s *m4TestSource) SymbolReferences(name string) []config.SymbolRef {
	if name == s.parent.Name {
		return s.refs
	}
	return s.AppSource.SymbolReferences(name)
}

// TestInheritUIDecisionDialogHostsAndEmbeddedHome 钉住 M4 的三条交互：
// 继承徽标与三选一决策、多主机切换器与命令面板、内嵌 Home 提示条。
func TestInheritUIDecisionDialogHostsAndEmbeddedHome(t *testing.T) {
	core := newIsolatedApp(t)
	field := Field{
		ID:            "fake#host-name",
		Title:         "主机名",
		Kind:          "string",
		Value:         "demo-host",
		IsSet:         true,
		InheritedFrom: "%base-os",
	}
	src := &m4TestSource{
		AppSource: &AppSource{App: core},
		repoPath:  "/tmp/demo-repo",
		fields:    map[string][]Field{"system": {field}},
		cols: []Collection{{
			ID:            "modules/system/base.scm#%base-services-plus",
			Title:         "基类服务",
			Kind:          "services",
			Layer:         "system",
			Define:        "%base-services-plus",
			File:          "modules/system/base.scm",
			InheritedFrom: "%base-os",
			Count:         1,
		}},
		hosts: []config.RepoHost{
			{Name: "thinkpad", Entry: "hosts/thinkpad.scm"},
			{Name: "desktop", Entry: "hosts/desktop.scm"},
		},
		active:   "thinkpad",
		embedded: true,
		parent: config.SymbolInfo{
			Name:    "%base-os",
			Kind:    config.SymbolVariable,
			File:    "modules/system/base.scm",
			Line:    2,
			EndLine: 6,
			Snippet: demoBaseModule,
		},
		refs: []config.SymbolRef{{File: "config.scm", Line: 22, Col: 2, Context: "%system"}},
	}
	sh := New(src)
	tt := ui.NewTester(sh.View, 1280, 900)
	tt.Frame()

	// 内嵌 Home 提示条在部署页。
	if !tt.HasText("内嵌 Home") {
		t.Fatalf("部署页缺少内嵌 Home 提示: %v", tt.Texts())
	}

	// 多主机切换器：两个主机，点击非激活主机切换。
	if !tt.HasText("主机配置") || !tt.HasText("thinkpad") || !tt.HasText("desktop") {
		t.Fatalf("侧栏缺主机切换器: %v", tt.Texts())
	}
	if err := tt.Click("desktop"); err != nil {
		t.Fatalf("点击非激活主机: %v", err)
	}
	tt.Frame()
	if len(src.switched) != 1 || src.switched[0] != "desktop" {
		t.Fatalf("SelectHost 调用 = %v", src.switched)
	}

	// Ctrl+K 命令面板列出两个主机，点击同样切换。
	tt.Key(ui.Ctrl, ui.KeyK)
	tt.Frame()
	if !sh.palette.Open.Get() {
		t.Fatal("Ctrl+K 没有打开命令面板")
	}
	tt.Type("host")
	tt.Frame()
	for _, want := range []string{"切换主机配置: thinkpad", "切换主机配置: desktop"} {
		if !tt.HasText(want) {
			t.Fatalf("命令面板缺少 %q: %v", want, tt.Texts())
		}
	}
	if err := tt.Click("切换主机配置: desktop"); err != nil {
		t.Fatalf("命令面板切换主机: %v", err)
	}
	tt.Frame()
	if sh.palette.Open.Get() {
		t.Fatal("切换主机后命令面板未关闭")
	}
	if len(src.switched) < 2 || src.switched[len(src.switched)-1] != "desktop" {
		t.Fatalf("命令面板没有切到 desktop: %v", src.switched)
	}

	// 字段与集合的继承徽标。
	sh.Navigate("/config/system")
	tt.Frame()
	if !tt.HasText("继承自 %base-os") {
		t.Fatalf("字段缺继承徽标: %v", tt.Texts())
	}

	// 触发编辑：改草稿后 Enter 提交，弹三选一决策框。
	draft := sh.config.schemeDrafts["pf#"+field.ID]
	if draft == nil || draft.single == nil {
		t.Fatalf("字段草稿未建立: %+v", sh.config.schemeDrafts)
	}
	draft.single.Set("demo-host-2")
	tt.Frame()
	focusFieldInput(t, tt, "demo-host-2")
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if !sh.inherit.open.Get() {
		t.Fatal("编辑继承字段没有弹出决策框")
	}
	for _, want := range []string{
		"编辑继承字段 · 主机名",
		"该字段来自基类 %base-os。请选择只覆写当前主机，或同步修改共享基类：",
		"仅在当前主机覆写",
		"修改基类 %base-os",
		"查看基类定义",
	} {
		if !tt.HasText(want) {
			t.Fatalf("决策框缺少 %q: %v", want, tt.Texts())
		}
	}
	if err := tt.Click("仅在当前主机覆写"); err != nil {
		t.Fatalf("仅在当前主机覆写: %v", err)
	}
	tt.Frame()
	if sh.inherit.open.Get() {
		t.Fatal("覆写后决策框仍打开")
	}
	if len(src.overridden) != 1 || src.overridden[0] != field.ID+"=demo-host-2" {
		t.Fatalf("OverrideInheritedField 调用 = %v", src.overridden)
	}

	// 修改基类走 SetField。
	sh.openInheritDecision(field, "demo-host-3")
	tt.Frame()
	if err := tt.Click("修改基类 %base-os"); err != nil {
		t.Fatalf("修改基类: %v", err)
	}
	tt.Frame()
	if len(src.setFields) != 1 || src.setFields[0] != field.ID+"=demo-host-3" {
		t.Fatalf("SetField 调用 = %v", src.setFields)
	}
	if sh.inherit.open.Get() {
		t.Fatal("改基类后决策框仍打开")
	}

	// 查看基类定义关闭决策框并打开 Define Peek。
	sh.openInheritDecision(field, "demo-host-4")
	tt.Frame()
	if err := tt.Click("查看基类定义"); err != nil {
		t.Fatalf("查看基类定义: %v", err)
	}
	tt.Frame()
	if sh.inherit.open.Get() || !sh.peek.open.Get() {
		t.Fatalf("查看基类定义后 inherit=%v peek=%v", sh.inherit.open.Get(), sh.peek.open.Get())
	}
	for _, want := range []string{"%base-os", "变量 define", "反向引用位置（点击跳转到文件页）", "config.scm:22 (%system)"} {
		if !tt.HasText(want) {
			t.Fatalf("Define Peek 缺少 %q: %v", want, tt.Texts())
		}
	}
	sh.peek.open.Set(false)
	tt.Frame()

	// 覆写失败：错误留在决策框，不关闭。
	src.overrideErr = errors.New("拒绝覆写")
	sh.openInheritDecision(field, "demo-host-5")
	tt.Frame()
	if err := tt.Click("仅在当前主机覆写"); err != nil {
		t.Fatalf("失败路径覆写: %v", err)
	}
	tt.Frame()
	if !sh.inherit.open.Get() {
		t.Fatal("覆写失败后决策框不该关闭")
	}
	if !tt.HasText("拒绝覆写") {
		t.Fatalf("覆写失败未展示原因: %v", tt.Texts())
	}
	src.overrideErr = nil
	sh.inherit.open.Set(false)
	tt.Frame()

	// 集合卡片同样带继承徽标。
	sh.Navigate("/config/services")
	tt.Frame()
	if !tt.HasText("继承自 %base-os") {
		t.Fatalf("集合缺继承徽标: %v", tt.Texts())
	}

	// 非内嵌 Home 时提示条消失。
	src.embedded = false
	sh.srcRev.Update(func(n int) int { return n + 1 })
	sh.Navigate("/deploy")
	tt.Frame()
	if tt.HasText("内嵌 Home") {
		t.Fatalf("非内嵌 Home 仍显示提示条: %v", tt.Texts())
	}
}

// ---- 6. 说明书 scripts / secrets 板块 ----

// TestSectionAssetsScriptsAndSecrets 钉住板块的脚本与密钥面板：存在/+x、
// 缺失、在位、未就绪四种态，脚本可跳到文件页编辑，缺失的脚本可一键创建。
func TestSectionAssetsScriptsAndSecrets(t *testing.T) {
	root := writeDemoRepo(t)
	core := openDemoApp(t, root)
	src := NewAppSource(core)
	sh := New(src)

	var found bool
	for _, sec := range src.Sections() {
		if sec.ID == "demo" {
			found = true
		}
	}
	if !found {
		t.Fatalf("说明书板块没有加载: %+v", src.Sections())
	}
	scripts := src.SectionScripts("demo")
	if len(scripts) != 2 || !scripts[0].Exists || !scripts[0].Executable || scripts[1].Exists {
		t.Fatalf("脚本探测 = %+v", scripts)
	}
	secrets := src.SectionSecrets("demo")
	if len(secrets) != 2 || !secrets[0].Present || secrets[1].Present {
		t.Fatalf("密钥探测 = %+v", secrets)
	}

	sh.Navigate("/section/demo")
	tt := ui.NewTester(sh.View, 1280, 900)
	tt.Frame()
	for _, want := range []string{
		"关联脚本（Tooling）",
		"演示脚本",
		"files/scripts/demo.sh",
		"+x",
		"打开编辑",
		"缺脚本",
		"files/scripts/missing.sh",
		"缺失 · 创建",
		"密钥与密文材料（Material）",
		"演示密钥",
		"在位",
		"未就绪密钥",
		"缺失",
	} {
		if !tt.HasText(want) {
			t.Fatalf("板块资产面板缺少 %q: %v", want, tt.Texts())
		}
	}

	// 点脚本跳到文件页并进入编辑模式。
	if err := tt.Click("打开编辑"); err != nil {
		t.Fatalf("打开脚本: %v", err)
	}
	tt.Frame()
	if sh.config.codePath != "files/scripts/demo.sh" || !sh.peek.fileEditing.Peek() {
		t.Fatalf("脚本未在文件页打开编辑: path=%q editing=%v", sh.config.codePath, sh.peek.fileEditing.Peek())
	}
	if sh.router.Path() != "/config/files" {
		t.Fatalf("没有跳到文件页: %q", sh.router.Path())
	}
	if !tt.HasText("保存 (Ctrl+S)") {
		t.Fatalf("文件页不在编辑模式: %v", tt.Texts())
	}

	// 缺失的脚本一键创建：+x 与快照链都成立。
	sh.Navigate("/section/demo")
	tt.Frame()
	before := snapshotCount(core)
	if err := tt.Click("缺失 · 创建"); err != nil {
		t.Fatalf("创建缺失脚本: %v", err)
	}
	core.WaitIdle()
	created := "files/scripts/missing.sh"
	info, err := os.Stat(filepath.Join(root, filepath.FromSlash(created)))
	if err != nil {
		t.Fatalf("缺失脚本未创建: %v", err)
	}
	if info.Mode().Perm()&0o111 == 0 {
		t.Fatalf("新建脚本缺少 +x: %v", info.Mode())
	}
	if sh.config.codePath != created || !sh.peek.fileEditing.Peek() {
		t.Fatalf("新建脚本未打开编辑: path=%q editing=%v", sh.config.codePath, sh.peek.fileEditing.Peek())
	}
	if after := snapshotCount(core); after <= before {
		t.Fatalf("新建脚本未入快照链: %d -> %d", before, after)
	}
}
