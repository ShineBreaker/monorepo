// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"slices"
	"strconv"
	"strings"
	"testing"
)

func semKeys(entries []SemEntry) []string {
	keys := make([]string, 0, len(entries))
	for _, e := range entries {
		keys = append(keys, strconv.Itoa(int(e.Change))+"|"+string(e.Kind)+"|"+e.Key)
	}
	return keys
}

func semFind(entries []SemEntry, kind SemKind, key string) *SemEntry {
	for i := range entries {
		if entries[i].Kind == kind && entries[i].Key == key {
			return &entries[i]
		}
	}
	return nil
}

func TestSemDiffPackagesAddedRemoved(t *testing.T) {
	old := `(define %pkgs (specifications->packages '("git" "ripgrep" "fd")))`
	next := `(define %pkgs (specifications->packages '("git" "ripgrep" "btop")))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemPackage, "fd"); e == nil || e.Change != SemRemoved {
		t.Fatalf("fd = %+v, want removed", e)
	}
	if e := semFind(entries, SemPackage, "btop"); e == nil || e.Change != SemAdded {
		t.Fatalf("btop = %+v, want added", e)
	}
	if semFind(entries, SemPackage, "git") != nil || semFind(entries, SemPackage, "ripgrep") != nil {
		t.Fatalf("unchanged packages must not appear: %v", semKeys(entries))
	}
	// 集合本身携带包事实，没有 define 残差。
	if semFind(entries, SemConfig, "define %pkgs") != nil {
		t.Fatalf("the define carries facts, no residual wanted: %v", semKeys(entries))
	}
}

func TestSemDiffServiceChanged(t *testing.T) {
	old := `(define %services (list (service openssh-service-type (openssh-configuration (port 22)))))`
	next := `(define %services (list (service openssh-service-type (openssh-configuration (port 2222)))))`
	entries := SemDiff(old, next)
	e := semFind(entries, SemService, "openssh-service-type")
	if e == nil || e.Change != SemChanged {
		t.Fatalf("openssh = %+v, want changed", e)
	}
	if !strings.Contains(e.Old, "(port 22)") || !strings.Contains(e.New, "(port 2222)") {
		t.Fatalf("old/new = %q / %q, want both ports", e.Old, e.New)
	}
}

func TestSemDiffFormattingIsNoChange(t *testing.T) {
	old := "(define %services\n  (list (service pam-limits-service-type\n         (list 1 2))))\n"
	next := "(define %services (list\n  ;; 注释与重排不产生变更\n  (service pam-limits-service-type (list 1 2))))\n"
	if entries := SemDiff(old, next); len(entries) != 0 {
		t.Fatalf("formatting-only diff = %v, want nothing", semKeys(entries))
	}
}

func TestSemDiffMoveIsNoChange(t *testing.T) {
	svc := "(service ntp-service-type (ntp-configuration))"
	old := "(define %a (list " + svc + ")) (define %b (list))"
	next := "(define %a (list)) (define %b (list " + svc + "))"
	if entries := SemDiff(old, next); len(entries) != 0 {
		t.Fatalf("moved service = %v, want nothing", semKeys(entries))
	}
}

func TestSemDiffOperatingSystemFields(t *testing.T) {
	old := `(operating-system (host-name "a") (timezone "Asia/Shanghai") (services %base-services))`
	next := `(operating-system (host-name "b") (timezone "Asia/Shanghai") (services %base-services))`
	entries := SemDiff(old, next)
	e := semFind(entries, SemConfig, "host-name")
	if e == nil || e.Change != SemChanged {
		t.Fatalf("host-name = %+v, want changed", e)
	}
	if semFind(entries, SemConfig, "timezone") != nil {
		t.Fatalf("timezone unchanged: %v", semKeys(entries))
	}
}

func TestSemDiffBareServiceAtoms(t *testing.T) {
	old := `(define %services (append %base-services (list openssh-service-type)))`
	next := `(define %services (append %base-services))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemService, "openssh-service-type"); e == nil || e.Change != SemRemoved {
		t.Fatalf("bare atom = %+v, want removed", e)
	}
	if semFind(entries, SemService, "%base-services") != nil {
		t.Fatalf("unchanged set reference: %v", semKeys(entries))
	}
}

func TestSemDiffImports(t *testing.T) {
	old := `(use-modules (gnu) (gnu services ssh))`
	next := `(use-modules (gnu) (gnu services ssh) (gnu services cups))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemImport, "gnu services cups"); e == nil || e.Change != SemAdded {
		t.Fatalf("import = %+v, want added", e)
	}
}

func TestSemDiffScalarDefine(t *testing.T) {
	old := `(define %machine-id "redmibook-laptop")`
	next := `(define %machine-id "redmibook-pro")`
	entries := SemDiff(old, next)
	e := semFind(entries, SemConfig, "define %machine-id")
	if e == nil || e.Change != SemChanged {
		t.Fatalf("define = %+v, want changed", e)
	}
	if !strings.Contains(e.Old, "redmibook-laptop") || !strings.Contains(e.New, "redmibook-pro") {
		t.Fatalf("old/new = %q / %q", e.Old, e.New)
	}
}

func TestSemDiffSimpleService(t *testing.T) {
	old := `(define %home (list (simple-service 'files home-files-service-type (list))))`
	next := `(define %home (list))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemService, "files"); e == nil || e.Change != SemRemoved {
		t.Fatalf("simple-service = %+v, want removed under its name", e)
	}
	if semFind(entries, SemService, "home-files-service-type") != nil {
		t.Fatalf("simple-service reported under the service type it extends: %v", semKeys(entries))
	}
}

// TestSemDiffSimpleServiceNamedByItsName 钉住 simple-service 的身份是名字
// 而不是它挂载的服务类型：几个实例挂在同一类型上，改了其中一个、删了
// 另一个，只报这两项并各带自己的名字，其余实例不跟着错位。
func TestSemDiffSimpleServiceNamedByItsName(t *testing.T) {
	old := `(define %sys (list ` +
		`(simple-service 'beesd shepherd-root-service-type (list "bees")) ` +
		`(simple-service 'smartd shepherd-root-service-type (list "smartd")) ` +
		`(simple-service 'mihomo-daemon shepherd-root-service-type (list "mihomo")) ` +
		`(simple-service 'nftables-reconciler shepherd-root-service-type (list "nft"))))`
	next := `(define %sys (list ` +
		`(simple-service 'nftables-reconciler shepherd-root-service-type (list "nft")) ` +
		`(simple-service 'beesd shepherd-root-service-type (list "bees" "-d")) ` +
		`(simple-service 'smartd shepherd-root-service-type (list "smartd"))))`
	want := []string{
		"3|service|beesd",         // 改了
		"2|service|mihomo-daemon", // 删了
	}
	if got := semKeys(SemDiff(old, next)); !slices.Equal(got, want) {
		t.Fatalf("entries = %v, want %v", got, want)
	}
}

// TestSemDiffAlikeInstancesCancel 钉住同名多个实例的配对：形状相同的先
// 互相抵消，增删一个只报那一个，后面的实例不会全部错位成修改。
func TestSemDiffAlikeInstancesCancel(t *testing.T) {
	old := `(define %sys (list (service foo-service-type (cfg 1)) (service foo-service-type (cfg 2)) (service foo-service-type (cfg 3))))`
	next := `(define %sys (list (service foo-service-type (cfg 2)) (service foo-service-type (cfg 3))))`
	if got := semKeys(SemDiff(old, next)); !slices.Equal(got, []string{"2|service|foo-service-type"}) {
		t.Fatalf("removed first of three alike-named instances = %v, want its removal alone", got)
	}
	added := `(define %sys (list (service foo-service-type (cfg 1)) (service foo-service-type (cfg 2)) (service foo-service-type (cfg 3)) (service foo-service-type (cfg 9))))`
	if got := semKeys(SemDiff(old, added)); !slices.Equal(got, []string{"1|service|foo-service-type"}) {
		t.Fatalf("added a fourth instance = %v, want its addition alone", got)
	}
}

func TestSemDiffGarbage(t *testing.T) {
	if entries := SemDiff("(define", "(define"); len(entries) != 0 {
		t.Fatalf("unparsable texts = %v, want nothing", semKeys(entries))
	}
	// 一侧解析失败时另一侧的事实照常出现。
	entries := SemDiff("(define", `(use-modules (gnu))`)
	if e := semFind(entries, SemImport, "gnu"); e == nil || e.Change != SemAdded {
		t.Fatalf("one-sided parse = %+v, want the new side's facts", e)
	}
}

func TestSemDiffOperatingSystemAndHomeEnvironmentNoCollision(t *testing.T) {
	old := `(operating-system (host-name "box") (packages %system-packages))`
	next := `(define %home (home-environment (packages %home-packages)))
(operating-system (host-name "box") (packages %system-packages))`
	entries := SemDiff(old, next)
	// operating-system 的 packages 未改，绝不能和 home-environment 的 packages 错配成变更。
	if e := semFind(entries, SemConfig, "packages"); e != nil {
		t.Fatalf("operating-system packages must not collide with home-environment: %+v", e)
	}
	if e := semFind(entries, SemConfig, "home packages"); e == nil || e.Change != SemAdded {
		t.Fatalf("home packages = %+v, want added", e)
	}
}

// semDetailTexts 拍平渲染结果，断言只关心每行的符号与文字。
func semDetailTexts(lines []SemDetailLine) []string {
	out := make([]string, 0, len(lines))
	for _, l := range lines {
		out = append(out, string(l.Sign)+"|"+l.Text)
	}
	return out
}

func semDetailOf(t *testing.T, old, new string) ([]string, bool) {
	t.Helper()
	entries := SemDiff(old, new)
	var changed *SemEntry
	for i := range entries {
		if entries[i].Change == SemChanged {
			changed = &entries[i]
		}
	}
	if changed == nil {
		t.Fatalf("no changed entry in %v", semKeys(entries))
	}
	lines, over := SemDetailLines(*changed)
	return semDetailTexts(lines), over
}

// TestSemDetailLeafChange 钉住叶子级核心契约：大表单只显示变化点，
// 未变的元素省略为 …，开括号行保留构造器上下文。
func TestSemDetailLeafChange(t *testing.T) {
	pairs := make([]string, 0, 40)
	for i := 0; i < 40; i++ {
		pairs = append(pairs, `("KEY`+strings.Repeat("x", 4)+strconv.Itoa(i)+`" . "value")`)
	}
	oldPairs := strings.Join(pairs, " ")
	// 变化在中间位置：前后都有未变元素，两个省略号都该出现。
	newPairs := strings.Replace(oldPairs, `("KEYxxxx20" . "value")`, `("KEYxxxx20" . "changed")`, 1)
	old := `(simple-service 'environment-variables home-environment-variables-service-type (append '(` + oldPairs + `)))`
	next := `(simple-service 'environment-variables home-environment-variables-service-type (append '(` + newPairs + `)))`
	lines, over := semDetailOf(t, old, next)
	if over {
		t.Fatal("one leaf change must fit the budget")
	}
	want := []string{
		" |(simple-service 'environment-variables home-environment-variables-service-type",
		" |  (append",
		" |    '( …",
		`~|      ("KEYxxxx20" . "value" → "changed")`,
		" |      …)))",
	}
	if strings.Join(lines, "\n") != strings.Join(want, "\n") {
		t.Fatalf("lines:\n%s\nwant:\n%s", strings.Join(lines, "\n"), strings.Join(want, "\n"))
	}
}

// TestSemDetailSmallFormInline 钉住小表单的行内渲染：变化内联在一行里，
// 不开多行骨架。
func TestSemDetailSmallFormInline(t *testing.T) {
	old := `(service openssh-service-type (openssh-configuration (port 22)))`
	next := `(service openssh-service-type (openssh-configuration (port 2222)))`
	lines, over := semDetailOf(t, old, next)
	if over || len(lines) != 1 {
		t.Fatalf("small form = %v over=%v, want one inline line", lines, over)
	}
	if lines[0] != "~|(service openssh-service-type (openssh-configuration (port 22 → 2222)))" {
		t.Fatalf("inline = %q", lines[0])
	}
}

// TestSemDetailElementAddedRemoved 钉住元素的增删：带符号逐行展示，
// 未变的兄弟省略。
func TestSemDetailElementAddedRemoved(t *testing.T) {
	old := `(service foo-service-type (foo-configuration (alpha 1) (beta 2)))`
	next := `(service foo-service-type (foo-configuration (alpha 1) (beta 2) (gamma 3)))`
	lines, _ := semDetailOf(t, old, next)
	found := false
	for _, l := range lines {
		if strings.HasPrefix(l, "+|") && strings.Contains(l, "(gamma 3)") {
			found = true
		}
	}
	if !found {
		t.Fatalf("added element missing or unsigned: %v", lines)
	}

	lines2, _ := semDetailOf(t, next, old)
	found = false
	for _, l := range lines2 {
		if strings.HasPrefix(l, "-|") && strings.Contains(l, "(gamma 3)") {
			found = true
		}
	}
	if !found {
		t.Fatalf("removed element missing or unsigned: %v", lines2)
	}
}

// TestSemDetailRewriteIsReplacement 钉住构造器替换：head 不同的表单按
// 移除加新增展示，不做虚假的逐元素配对。
func TestSemDetailRewriteIsReplacement(t *testing.T) {
	old := `(service foo-service-type (foo-configuration (alpha 1)))`
	next := `(service foo-service-type (bar-configuration (alpha 1)))`
	lines, _ := semDetailOf(t, old, next)
	var minus, plus bool
	for _, l := range lines {
		if strings.HasPrefix(l, "-|") && strings.Contains(l, "foo-configuration") {
			minus = true
		}
		if strings.HasPrefix(l, "+|") && strings.Contains(l, "bar-configuration") {
			plus = true
		}
	}
	if !minus || !plus {
		t.Fatalf("constructor replacement = %v, want removal plus addition", lines)
	}
}

// TestSemDetailAddedRemovedEntries 钉住整条的增删：小表单一行带过，
// 行首带符号。
func TestSemDetailAddedRemovedEntries(t *testing.T) {
	old := `(operating-system (host-name "box"))`
	next := `(operating-system (host-name "box") (timezone "Asia/Shanghai"))`
	entries := SemDiff(old, next)
	e := semFind(entries, SemConfig, "timezone")
	if e == nil || e.Change != SemAdded {
		t.Fatalf("timezone = %+v, want added", e)
	}
	lines, _ := SemDetailLines(*e)
	texts := semDetailTexts(lines)
	if len(texts) != 1 || !strings.HasPrefix(texts[0], "+|") || !strings.Contains(texts[0], "Asia/Shanghai") {
		t.Fatalf("added small form = %v, want one signed inline line", texts)
	}
}

// TestSemDetailBudgetTruncates 钉住预算：叶子变化超出预算时报告截断，
// 行数不超上限，绝不退回整表单的墙。
func TestSemDetailBudgetTruncates(t *testing.T) {
	var oldFields, newFields []string
	for i := 0; i < 200; i++ {
		name := "field" + strconv.Itoa(i)
		oldFields = append(oldFields, "("+name+" "+strconv.Itoa(i)+")")
		newFields = append(newFields, "("+name+" "+strconv.Itoa(i+1000)+")")
	}
	old := `(service foo-service-type (foo-configuration ` + strings.Join(oldFields, " ") + `))`
	next := `(service foo-service-type (foo-configuration ` + strings.Join(newFields, " ") + `))`
	lines, over := semDetailOf(t, old, next)
	if !over {
		t.Fatalf("200 leaf changes must report truncation, got %d lines", len(lines))
	}
	if len(lines) > 64 {
		t.Fatalf("budget exceeded: %d lines", len(lines))
	}
}

// TestSemDetailVectorAndGexp 钉住前缀载体的穿透：向量与 gexp 引用的
// 前缀保留在开括号上，叶子照常对比。
func TestSemDetailVectorAndGexp(t *testing.T) {
	old := `(service foo-service-type (foo-configuration (flags #~(list "a" "b"))))`
	next := `(service foo-service-type (foo-configuration (flags #~(list "a" "c"))))`
	lines, over := semDetailOf(t, old, next)
	if over {
		t.Fatal("single leaf change must fit")
	}
	joined := strings.Join(lines, "\n")
	if !strings.Contains(joined, `"b" → "c"`) {
		t.Fatalf("leaf change missing: %v", lines)
	}
}
