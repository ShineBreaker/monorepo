// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

// gen-imports 是 G2：从导出表出发，把每个 .scm 的自由符号归因到模块，只在文件
// 第 0 列顶层 use-modules 里补导入。核心是一条与 internal/config/symbols.go
// 同语义的遍历器：引号 / 准引用 / gexp 的深度决定哪些符号处在宿主代码层，
// let / lambda / define / match 之类绑定形式决定哪些名字被局部遮蔽。
// 本文件只依赖标准库与 internal/sexp。

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// --- 选项与主流程

func runGenImports(e *env, p parsed) error {
	if len(p.Positional) != 1 {
		return usagef("gen-imports 需要一个仓库路径：gcmigrate gen-imports <repo> [--exports FILE] [--files FILE...] [--apply]")
	}
	root := p.Positional[0]
	apply := p.Given("apply")
	targets, err := giTargetFiles(root, p.List("files"))
	if err != nil {
		return err
	}
	if len(targets) == 0 {
		fmt.Fprintln(e.out, "仓库中没有可处理的 .scm 文件")
		return nil
	}
	entries := make([]entryRequest, 0, len(targets))
	for _, rel := range targets {
		entries = append(entries, entryRequest{rel: rel, required: true})
	}
	docs, err := loadRepoDocs(root, entries)
	if err != nil {
		return err
	}
	for _, note := range docs.notes {
		fmt.Fprintln(e.errOut, "gcmigrate gen-imports:", note)
	}
	exports, err := giLoadExports(p.Str("exports"), docs)
	if err != nil {
		return err
	}
	repoDefines := giRepoDefines(docs)
	var changes []giChange
	var ambiguous []string
	for _, rel := range targets {
		doc := docs.byName[rel]
		if doc == nil {
			continue
		}
		result := giAnalyzeFile(doc, exports, repoDefines)
		giPrintReport(e.out, result)
		if len(result.ambiguous) > 0 {
			ambiguous = append(ambiguous, rel)
		}
		if len(result.added) == 0 {
			continue
		}
		after, err := giRewrite(doc, result.added)
		if err != nil {
			return fmt.Errorf("%s: %w", rel, err)
		}
		changes = append(changes, giChange{rel: rel, old: doc.data, new: after})
	}
	if apply && len(ambiguous) > 0 {
		return fmt.Errorf("%s: 存在多提供者歧义，原导入未命中任何候选模块；--apply 拒绝盲猜写盘，请先用 --exports 明确或手工导入", strings.Join(ambiguous, ", "))
	}
	return giReportChanges(e, docs.root, changes, apply)
}

// giChange 是一个文件的改写前后内容。
type giChange struct {
	rel      string
	old, new []byte
}

// giReportChanges 预演打印逐文件差异，--apply 时原子写盘。
func giReportChanges(e *env, root string, changes []giChange, apply bool) error {
	if !apply {
		fmt.Fprintf(e.out, "预演：%d 个文件将变更（未写盘，--apply 落盘）\n", len(changes))
		for _, change := range changes {
			fmt.Fprint(e.out, unifiedDiff(change.rel, change.old, change.new))
		}
		return nil
	}
	if len(changes) == 0 {
		fmt.Fprintln(e.out, "没有需要改写的文件")
		return nil
	}
	for _, change := range changes {
		if err := giWriteAtomic(root, change); err != nil {
			return err
		}
	}
	fmt.Fprintf(e.out, "已写入 %d 个文件\n", len(changes))
	for _, change := range changes {
		fmt.Fprintln(e.out, "  "+change.rel)
	}
	return nil
}

// giWriteAtomic 复核磁盘内容仍是分析时读到的字节，然后在同目录写临时文件并
// rename。任何一步失败都保留原文件。
func giWriteAtomic(root string, change giChange) error {
	path := filepath.Join(root, filepath.FromSlash(change.rel))
	current, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	if !bytes.Equal(current, change.old) {
		return fmt.Errorf("%s 在分析后被外部修改，拒绝写盘", change.rel)
	}
	info, err := os.Stat(path)
	if err != nil {
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(path), ".gcmigrate-*")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	if _, err := tmp.Write(change.new); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Chmod(info.Mode().Perm()); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmpName, path); err != nil {
		return err
	}
	return nil
}

// --- 目标文件

// giTargetFiles 列出要处理的仓库相对路径。--files 显式给定时逐个校验必须留在
// 仓库根内；否则遍历全部 .scm，跳过 .git 与 tmp 目录。
func giTargetFiles(root string, only []string) ([]string, error) {
	if len(only) > 0 {
		seen := map[string]bool{}
		var out []string
		for _, name := range only {
			rel := filepath.ToSlash(filepath.Clean(name))
			if rel == "." || !filepath.IsLocal(rel) {
				return nil, usagef("文件路径越出仓库根: %s", name)
			}
			if seen[rel] {
				continue
			}
			seen[rel] = true
			info, err := os.Stat(filepath.Join(root, filepath.FromSlash(rel)))
			if err != nil {
				return nil, fmt.Errorf("--files %s: %w", name, err)
			}
			if info.IsDir() {
				return nil, usagef("--files %s 是目录，不是文件", name)
			}
			out = append(out, rel)
		}
		sort.Strings(out)
		return out, nil
	}
	var out []string
	err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if path != root {
				name := d.Name()
				if name == ".git" || name == "tmp" {
					return fs.SkipDir
				}
			}
			return nil
		}
		if !strings.HasSuffix(d.Name(), ".scm") {
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return err
		}
		out = append(out, filepath.ToSlash(rel))
		return nil
	})
	if err != nil {
		return nil, err
	}
	sort.Strings(out)
	return out, nil
}

// giRepoDefines 是仓库闭包里全部顶层 define 的名字：同文件与 load 链上已经
// 定义的名字不需要导入。
func giRepoDefines(docs *repoDocs) map[string]bool {
	defines := map[string]bool{}
	for _, rel := range docs.order {
		doc := docs.byName[rel]
		for _, form := range doc.src.Root.Forms() {
			if name, ok := giDefineTarget(form); ok {
				defines[name] = true
			}
		}
	}
	return defines
}

// giDefineTarget 是 define 族表单定义的名字：符号本身，或过程目标列表的头部。
func giDefineTarget(form *sexp.Node) (string, bool) {
	if form == nil || form.Kind != sexp.List || form.Prefix != "" {
		return "", false
	}
	forms := form.Forms()
	if len(forms) < 2 || !giDefineHead(forms[0]) {
		return "", false
	}
	return giTargetSymbol(forms[1])
}

// --- 导出表

// giModuleExports 是一个模块的导出名。模块路径写成紧凑的 Scheme 形式
// "(gnu services ssh)"，不带外层空格。
type giModuleExports struct {
	Module  string   `json:"module"`
	Exports []string `json:"exports"`
}

// giExports 是 symbol -> 提供模块的反查索引。
type giExports struct {
	bySymbol map[string][]string
}

func (x *giExports) add(module string, symbols []string) {
	if module == "" {
		return
	}
	for _, sym := range symbols {
		if sym == "" || strings.HasPrefix(sym, "#:") {
			continue
		}
		list := x.bySymbol[sym]
		if !giContains(list, module) {
			x.bySymbol[sym] = append(list, module)
		}
	}
}

// providers 返回候选模块的稳定排序副本。
func (x *giExports) providers(sym string) []string {
	list := append([]string(nil), x.bySymbol[sym]...)
	sort.Strings(list)
	return list
}

// giLoadExports 读 --exports JSON，省略时用内置表加上仓库本地 define-module
// 的 #:export / define-public。
func giLoadExports(path string, docs *repoDocs) (*giExports, error) {
	x := &giExports{bySymbol: map[string][]string{}}
	if path == "" {
		for _, entry := range giBuiltinExports {
			x.add(entry.Module, entry.Exports)
		}
		giScanLocalExports(docs, x)
		return x, nil
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("--exports: %w", err)
	}
	var table map[string][]string
	if err := json.Unmarshal(raw, &table); err == nil {
		keys := make([]string, 0, len(table))
		for key := range table {
			keys = append(keys, key)
		}
		sort.Strings(keys)
		for _, module := range keys {
			x.add(module, table[module])
		}
		return x, nil
	}
	var list []giModuleExports
	if err := json.Unmarshal(raw, &list); err != nil {
		return nil, fmt.Errorf("--exports JSON 解析失败（需要 {模块: [导出…]} 或 [{module, exports}]）: %w", err)
	}
	for _, entry := range list {
		x.add(entry.Module, entry.Exports)
	}
	return x, nil
}

// giScanLocalExports 读仓库闭包里每个 define-module 的 #:export，以及同文件
// 的 define-public。没有 define-module 的文件不产生模块路径。
func giScanLocalExports(docs *repoDocs, x *giExports) {
	for _, rel := range docs.order {
		src := docs.byName[rel].src
		for _, form := range src.Root.Forms() {
			if !form.IsList("define-module") || form.Prefix != "" {
				continue
			}
			forms := form.Forms()
			if len(forms) < 2 {
				continue
			}
			module, ok := giModulePath(forms[1])
			if !ok {
				continue
			}
			var exported []string
			for i := 2; i+1 < len(forms); i++ {
				if forms[i].Kind != sexp.Symbol || forms[i].Text != "#:export" {
					continue
				}
				for _, name := range forms[i+1].Forms() {
					if name.Kind == sexp.Symbol {
						exported = append(exported, name.Text)
					}
				}
			}
			for _, other := range src.Root.Forms() {
				if name, ok := giDefineTarget(other); ok && other.IsList("define-public") {
					exported = append(exported, name)
				}
			}
			x.add(module, exported)
		}
	}
}

// --- 分析

// giAmbiguity 是一个多提供者且原文件一个都没导入的符号。
type giAmbiguity struct {
	symbol     string
	candidates []string
}

// giKept 是一个多提供者、但原文件已导入其中某些模块的符号。
type giKept struct {
	symbol string
	kept   []string
}

// giFileResult 是一个文件的归因结果。
type giFileResult struct {
	rel        string
	free       []string // 过滤仓库 define 与核心符号后的自由符号���源码顺序
	resolved   map[string]string
	added      []string // 需要新增的模块，字典序
	kept       []giKept
	ambiguous  []giAmbiguity
	unresolved []string
}

// giAnalyzeFile 提取自由符号，按导出表归因，并保留原有导入的遮蔽顺序。
func giAnalyzeFile(doc *repoDoc, exports *giExports, repoDefines map[string]bool) giFileResult {
	result := giFileResult{rel: doc.rel, resolved: map[string]string{}}
	existing := giExistingModules(doc)
	var free []string
	for _, sym := range giFreeSymbols(doc.src) {
		if repoDefines[sym] {
			continue
		}
		free = append(free, sym)
	}
	result.free = free
	need := map[string]bool{}
	for _, sym := range free {
		providers := exports.providers(sym)
		switch len(providers) {
		case 0:
			result.unresolved = append(result.unresolved, sym)
		case 1:
			result.resolved[sym] = providers[0]
			need[providers[0]] = true
		default:
			var kept []string
			for _, module := range existing {
				if giContains(providers, module) && !giContains(kept, module) {
					kept = append(kept, module)
				}
			}
			if len(kept) > 0 {
				result.kept = append(result.kept, giKept{symbol: sym, kept: kept})
				continue
			}
			result.ambiguous = append(result.ambiguous, giAmbiguity{symbol: sym, candidates: providers})
		}
	}
	for module := range need {
		if !giContains(existing, module) {
			result.added = append(result.added, module)
		}
	}
	sort.Strings(result.added)
	return result
}

// giPrintReport 打印一个文件的归因结果，只列需要行动或需要人看的部分。
func giPrintReport(out interface{ Write([]byte) (int, error) }, result giFileResult) {
	interesting := len(result.added) > 0 || len(result.ambiguous) > 0 || len(result.unresolved) > 0 || len(result.kept) > 0
	if !interesting {
		return
	}
	fmt.Fprintln(out, result.rel)
	for _, sym := range result.free {
		module, ok := result.resolved[sym]
		if ok && giContains(result.added, module) {
			fmt.Fprintf(out, "  自由符号 %s -> %s\n", sym, module)
		}
	}
	for _, module := range result.added {
		fmt.Fprintf(out, "  新增导入 %s\n", module)
	}
	for _, item := range result.kept {
		fmt.Fprintf(out, "  多提供者 %s 保留原有导入 %s（遮蔽顺序不变）\n", item.symbol, strings.Join(item.kept, " "))
	}
	for _, item := range result.ambiguous {
		fmt.Fprintf(out, "  歧义 %s 候选 %s（原导入未命中，--apply 拒绝盲猜）\n", item.symbol, strings.Join(item.candidates, " "))
	}
	if len(result.unresolved) > 0 {
		fmt.Fprintf(out, "  未归因 %s\n", strings.Join(result.unresolved, " "))
	}
}

// --- 顶层导入

// giImportHead 是三种顶层导入表单的头部。
func giImportHead(head string) bool {
	switch head {
	case "use-modules", "use-service-modules", "use-package-modules":
		return true
	}
	return false
}

// giTopLevelImports 是 Root 的直接子表单中起始列为 0 的导入表单。
func giTopLevelImports(doc *repoDoc) []*sexp.Node {
	var out []*sexp.Node
	for _, form := range doc.src.Root.Forms() {
		if form.Kind != sexp.List || form.Prefix != "" || !giImportHead(form.Head()) {
			continue
		}
		if !giColumnZero(doc.data, form) {
			continue
		}
		out = append(out, form)
	}
	return out
}

// giColumnZero 判断表单是否从一行的第 0 列开始。
func giColumnZero(data []byte, form *sexp.Node) bool {
	return form.Start == 0 || (form.Start > 0 && form.Start <= len(data) && data[form.Start-1] == '\n')
}

// giExistingModules 是文件第 0 列顶层导入的模块，按出现顺序去重。
// use-service-modules 的 X 展开为 (gnu services X)，use-package-modules 展开为
// (gnu packages X)；带 #:select 等子句的复杂规格只取模块路径，子句本身不丢，
// 因为改写只追加、不动原有条目。
func giExistingModules(doc *repoDoc) []string {
	var out []string
	for _, form := range giTopLevelImports(doc) {
		for _, module := range giImportModules(form) {
			if !giContains(out, module) {
				out = append(out, module)
			}
		}
	}
	return out
}

// giImportModules 解析一个顶层导入表单里的模块路径。
func giImportModules(form *sexp.Node) []string {
	head := form.Head()
	forms := form.Forms()
	var out []string
	for i := 1; i < len(forms); i++ {
		spec := forms[i]
		if spec.Kind == sexp.Symbol && strings.HasPrefix(spec.Text, "#:") {
			i++ // 关键字后面的参数属于上一个模块规格
			continue
		}
		switch {
		case spec.Kind == sexp.Symbol:
			switch head {
			case "use-modules":
				out = append(out, "("+spec.Text+")")
			case "use-service-modules":
				out = append(out, "(gnu services "+spec.Text+")")
			case "use-package-modules":
				out = append(out, "(gnu packages "+spec.Text+")")
			}
		case spec.Kind == sexp.List && spec.Prefix == "":
			if module, ok := giModulePath(spec); ok {
				out = append(out, module)
			}
		}
	}
	return out
}

// giModulePath 取一个规格开头的模块路径符号。遇到 #: 关键字或非符号即停；
// ((gnu services ssh) #:select …) 这种把模块列表再包一层的形状也接受。
func giModulePath(spec *sexp.Node) (string, bool) {
	if spec == nil || spec.Kind != sexp.List || spec.Prefix != "" {
		return "", false
	}
	forms := spec.Forms()
	if len(forms) == 0 {
		return "", false
	}
	if forms[0].Kind == sexp.List {
		return giModulePath(forms[0])
	}
	var parts []string
	for _, form := range forms {
		if form.Kind != sexp.Symbol || strings.HasPrefix(form.Text, "#:") {
			break
		}
		parts = append(parts, form.Text)
	}
	if len(parts) == 0 {
		return "", false
	}
	return "(" + strings.Join(parts, " ") + ")", true
}

// --- 改写

// giRewrite 把 added 里的模块追加到第 0 列顶层 use-modules；没有该表单时在文
// 件头部插入一个。写前强制守恒校验：缩进 / 嵌套 use-modules 的数量与逐节点原
// 文必须完全不变。
func giRewrite(doc *repoDoc, added []string) ([]byte, error) {
	modules := append([]string(nil), added...)
	sort.Strings(modules)
	data := doc.data
	if giFirstTopLevelUseModules(doc) != nil {
		var err error
		data, err = giAppendModules(data, modules)
		if err != nil {
			return nil, err
		}
	} else {
		pos := giInsertPos(doc)
		text := giImportBlock(modules)
		if pos > 0 && pos <= len(doc.data) && doc.data[pos-1] != '\n' {
			text = "\n" + text
		}
		if pos < len(doc.data) && doc.data[pos] == '\n' {
			text = strings.TrimSuffix(text, "\n")
		}
		data = sexp.Insert(doc.data, pos, []byte(text))
	}
	if err := giCheckConservation(doc.data, data); err != nil {
		return nil, err
	}
	if _, err := sexp.Parse(data); err != nil {
		return nil, fmt.Errorf("改写结果无法解析: %w", err)
	}
	return data, nil
}

// giAppendModules 在顶层 use-modules 的右括号前插入模块。元素同处一行时用
// 空格分隔，多行时新起一行并对齐第一个模块的列。每轮重新解析，节点偏移
// 始终对应当前字节。
func giAppendModules(data []byte, modules []string) ([]byte, error) {
	for _, module := range modules {
		src, err := sexp.Parse(data)
		if err != nil {
			return nil, err
		}
		form := giUseModulesForm(src, data)
		if form == nil {
			return nil, fmt.Errorf("改写过程中丢失了顶层 use-modules")
		}
		text := " " + module
		forms := form.Forms()
		if len(forms) > 1 {
			first := forms[1]
			last := forms[len(forms)-1]
			multiline := false
			for i := form.Open + 1; i < last.Start; i++ {
				if data[i] == '\n' {
					multiline = true
					break
				}
			}
			if multiline {
				lineStart := first.Start
				for lineStart > 0 && data[lineStart-1] != '\n' {
					lineStart--
				}
				text = "\n" + strings.Repeat(" ", first.Start-lineStart) + module
			}
		}
		data = sexp.Insert(data, form.Close, []byte(text))
	}
	return data, nil
}

// giFirstTopLevelUseModules 是第一个第 0 列顶层 use-modules。
func giFirstTopLevelUseModules(doc *repoDoc) *sexp.Node {
	for _, form := range giTopLevelImports(doc) {
		if form.IsList("use-modules") {
			return form
		}
	}
	return nil
}

// giUseModulesForm 在已解析的源码里重新定位第一个第 0 列顶层 use-modules。
func giUseModulesForm(src *sexp.Source, data []byte) *sexp.Node {
	for _, form := range src.Root.Forms() {
		if form.Kind != sexp.List || form.Prefix != "" || !form.IsList("use-modules") {
			continue
		}
		if giColumnZero(data, form) {
			return form
		}
	}
	return nil
}

// giInsertPos 是新 use-modules 表单的插入点：已有导入时放在第一个导入前，
// define-module 头之后，否则第一个顶层表单（文件头注释之后）之前。
func giInsertPos(doc *repoDoc) int {
	forms := doc.src.Root.Forms()
	for _, form := range forms {
		if form.Kind == sexp.List && form.Prefix == "" && giImportHead(form.Head()) {
			return form.Start
		}
	}
	for _, form := range forms {
		if form.IsList("define-module") {
			return form.End
		}
	}
	if len(forms) > 0 {
		return forms[0].Start
	}
	return len(doc.data)
}

// giImportBlock 构造新 use-modules 表单的文本，续行对齐到第一个模块。
func giImportBlock(modules []string) string {
	const indent = "             " // len("(use-modules ")
	var b strings.Builder
	b.WriteString("(use-modules")
	for i, module := range modules {
		if i == 0 {
			b.WriteString(" ")
		} else {
			b.WriteString("\n" + indent)
		}
		b.WriteString(module)
	}
	b.WriteString(")\n")
	return b.String()
}

// --- 守恒校验

// giNestedImports 收集全部非第 0 列顶层 use-modules 的原文，按遍历顺序。
// 「第 0 列顶层」严格定义为 Root 的直接子表单且起始列为 0。
func giNestedImports(data []byte) ([]string, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	var out []string
	var walk func(n *sexp.Node, topLevel bool)
	walk = func(n *sexp.Node, topLevel bool) {
		if n.Kind == sexp.List && n.Prefix == "" && n.IsList("use-modules") {
			if !(topLevel && giColumnZero(data, n)) {
				out = append(out, string(data[n.Start:n.End]))
			}
		}
		for _, child := range n.Children {
			walk(child, false)
		}
	}
	for _, form := range src.Root.Forms() {
		walk(form, true)
	}
	return out, nil
}

// giCheckConservation 要求改写前后的嵌套 use-modules 数量与内容逐项相同。
func giCheckConservation(before, after []byte) error {
	oldList, err := giNestedImports(before)
	if err != nil {
		return err
	}
	newList, err := giNestedImports(after)
	if err != nil {
		return err
	}
	if len(oldList) != len(newList) {
		return fmt.Errorf("守恒校验失败：嵌套 use-modules 数量 %d -> %d，拒绝写盘", len(oldList), len(newList))
	}
	for i := range oldList {
		if oldList[i] != newList[i] {
			return fmt.Errorf("守恒校验失败：第 %d 个嵌套 use-modules 内容改变（%q -> %q），拒绝写盘", i+1, oldList[i], newList[i])
		}
	}
	return nil
}

// --- 自由符号遍历

// giScope 是不可变的词法作用域链。
type giScope struct {
	name   string
	parent *giScope
}

func giBind(sc *giScope, name string) *giScope {
	if name == "" {
		return sc
	}
	return &giScope{name: name, parent: sc}
}

func giBound(sc *giScope, name string) bool {
	for s := sc; s != nil; s = s.parent {
		if s.name == name {
			return true
		}
	}
	return false
}

// giWalker 是与 internal/config/symbols.go 的 symWalker 同语义的自由符号
// 遍历器。深度语义：
//   - depth 0 是宿主代码，只有 depth-0 的符号才交给 visit。
//   - depth 0 的 quote 屏蔽整个 datum；quasiquote 抬高深度，匹配的 unquote
//     只在准引用数据内降低深度。
//   - #~ 从宿主代码或准引用数据进入 gexp 数据（负深度），#$ / #$@ 只在 gexp
//     数据内回到宿主代码。
type giWalker struct {
	visit func(n *sexp.Node, sc *giScope)
}

func (w *giWalker) walkScope(n *sexp.Node, sc *giScope) {
	w.walk(n, sc, 0)
}

func (w *giWalker) walk(n *sexp.Node, sc *giScope, depth int) {
	if n == nil {
		return
	}
	switch n.Kind {
	case sexp.File:
		for _, child := range n.Children {
			w.walk(child, sc, depth)
		}
	case sexp.Quote:
		w.walkQuote(n, sc, depth)
	case sexp.List:
		w.walkList(n, sc, depth)
	case sexp.Symbol:
		if depth == 0 {
			w.visit(n, sc)
		}
	}
}

func (w *giWalker) walkList(n *sexp.Node, sc *giScope, depth int) {
	forms := n.Forms()
	if len(forms) == 0 {
		return
	}
	// 前缀列表（向量 #(…) 等）在宿主层是数据，只在引用 / gexp 数据里展开。
	if n.Prefix != "" && depth == 0 {
		return
	}
	head := forms[0]
	if head.Kind != sexp.Symbol {
		for _, child := range n.Children {
			w.walk(child, sc, depth)
		}
		return
	}
	switch head.Text {
	case "quote", "quasiquote", "unquote", "unquote-splicing":
		if len(forms) == 2 {
			w.walkQuoteForm(forms[1], sc, depth, head.Text)
		}
		return
	}
	if depth == 0 {
		switch head.Text {
		case "use-modules", "use-service-modules", "use-package-modules", "define-module":
			// 模块路径与导入子句不是符号引用。
			return
		}
	} else {
		for _, child := range n.Children {
			w.walk(child, sc, depth)
		}
		return
	}
	switch head.Text {
	case "let", "let*":
		w.walkLet(forms, sc, false)
	case "letrec", "letrec*":
		w.walkLet(forms, sc, true)
	case "do":
		w.walkDo(forms, sc)
	case "lambda", "lambda*":
		if len(forms) >= 2 {
			w.walkBody(forms[2:], giBindTarget(sc, forms[1]))
		}
	case "case-lambda":
		for _, clause := range forms[1:] {
			cf := clause.Forms()
			if len(cf) >= 1 {
				w.walkBody(cf[1:], giBindTarget(sc, cf[0]))
			}
		}
	case "define", "define*", "define-public", "define-syntax":
		w.walkDefine(forms, sc)
	case "define-syntax-rule":
		if len(forms) >= 2 {
			w.walkBody(forms[2:], giBindTarget(sc, forms[1]))
		}
	case "guard":
		if len(forms) >= 2 {
			w.walkGuard(forms, sc)
		}
	case "match":
		if len(forms) >= 3 {
			w.walk(forms[1], sc, 0)
			for _, clause := range forms[2:] {
				cf := clause.Forms()
				if len(cf) >= 2 {
					w.walkBody(cf[1:], giBindPattern(sc, cf[0]))
				}
			}
		} else {
			for _, child := range n.Children {
				w.walk(child, sc, depth)
			}
		}
	default:
		for _, child := range n.Children {
			w.walk(child, sc, depth)
		}
	}
}

// walkDefine 处理 define 族：目标名不是引用，过程目标为形参绑定作用域。
func (w *giWalker) walkDefine(forms []*sexp.Node, sc *giScope) {
	if len(forms) < 3 {
		for _, form := range forms[1:] {
			w.walk(form, sc, 0)
		}
		return
	}
	target := forms[1]
	if name, ok := giTargetSymbol(target); ok {
		sc = giBind(sc, name)
	}
	if target.Kind == sexp.List {
		w.walkBody(forms[2:], giBindTarget(sc, target))
		return
	}
	w.walkBody(forms[2:], sc)
}

// walkGuard 处理 guard：变量本身不是引用，它只作用于规格剩余部分与子句，不
// 作用于 body。
func (w *giWalker) walkGuard(forms []*sexp.Node, sc *giScope) {
	clause := forms[1].Forms()
	inner := sc
	if len(clause) > 0 {
		inner = giBindTarget(sc, clause[0])
		w.walkAll(clause[1:], inner)
	}
	w.walkBody(forms[2:], sc)
}

func (w *giWalker) walkAll(forms []*sexp.Node, sc *giScope) {
	for _, form := range forms {
		w.walk(form, sc, 0)
	}
}

// walkLet 处理 let 家族：初始化式先在初始化作用域里走，名字最后统一作用于
// body；命名 let 的循环名只是 body 绑定。
func (w *giWalker) walkLet(forms []*sexp.Node, sc *giScope, recursive bool) {
	kind := forms[0].Text
	i := 1
	loop := ""
	if kind == "let" && len(forms) > 2 && forms[1].Kind == sexp.Symbol {
		loop = forms[1].Text
		i = 2
	}
	if len(forms) <= i {
		return
	}
	pairs := giLetPairs(forms[i])
	init := sc
	body := sc
	if loop != "" {
		body = giBind(body, loop)
	}
	if recursive {
		for _, pair := range pairs {
			if name := giLetPairName(pair); name != "" {
				init = giBind(init, name)
			}
		}
		body = init
	}
	for _, pair := range pairs {
		pf := pair.Forms()
		if len(pf) >= 2 {
			w.walk(pf[1], init, 0)
		}
		name := giLetPairName(pair)
		if name == "" {
			continue
		}
		if kind == "let*" {
			init = giBind(init, name)
		}
		body = giBind(body, name)
	}
	w.walkBody(forms[i+1:], body)
}

// walkDo 处理 do：初始化式是外层代码，步进表达式是 body 作用域，绑定变量作用
// 于测试、结果与 body。
func (w *giWalker) walkDo(forms []*sexp.Node, sc *giScope) {
	if len(forms) < 2 {
		return
	}
	pairs := giLetPairs(forms[1])
	body := sc
	for _, pair := range pairs {
		if name := giLetPairName(pair); name != "" {
			body = giBind(body, name)
		}
	}
	for _, pair := range pairs {
		pf := pair.Forms()
		if len(pf) >= 2 {
			w.walk(pf[1], sc, 0)
			for _, step := range pf[2:] {
				w.walk(step, body, 0)
			}
		}
	}
	for _, form := range forms[2:] {
		w.walk(form, body, 0)
	}
}

// walkBody 先浅扫内部 define 再遍历，模拟 letrec 式可见性。
func (w *giWalker) walkBody(forms []*sexp.Node, sc *giScope) {
	for _, form := range forms {
		children := form.Forms()
		if len(children) < 2 || !giDefineHead(children[0]) {
			continue
		}
		if name, ok := giTargetSymbol(children[1]); ok {
			sc = giBind(sc, name)
		}
	}
	for _, form := range forms {
		w.walk(form, sc, 0)
	}
}

// walkQuote 应用深度迁移。quote 在 depth 0 屏蔽 datum；引用族的其余前缀在准
// 引用或 gexp 数据里抬高或降低深度。
func (w *giWalker) walkQuote(n *sexp.Node, sc *giScope, depth int) {
	child := giFirstChild(n)
	if child == nil {
		return
	}
	switch n.Prefix {
	case "'", "quote":
		if depth == 0 {
			return
		}
	case "`", "quasiquote":
		if depth >= 0 {
			depth++
		}
	case ",", ",@", "unquote", "unquote-splicing":
		if depth > 0 {
			depth--
		}
	case "#~":
		if depth <= 0 {
			depth--
		}
	case "#$", "#$@":
		if depth < 0 {
			depth++
		}
	default:
		return
	}
	w.walk(child, sc, depth)
}

// walkQuoteForm 处理写成表单的引用族：(quote x) 与 'x 同义。
func (w *giWalker) walkQuoteForm(arg *sexp.Node, sc *giScope, depth int, head string) {
	switch head {
	case "quote":
		if depth == 0 {
			return
		}
	case "quasiquote":
		if depth >= 0 {
			depth++
		}
	case "unquote", "unquote-splicing":
		if depth > 0 {
			depth--
		}
	default:
		return
	}
	w.walk(arg, sc, depth)
}

// -- 绑定形状

// giDefineHead 是 define 族的头部。
func giDefineHead(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.Symbol {
		return false
	}
	switch n.Text {
	case "define", "define*", "define-public", "define-syntax", "define-syntax-rule":
		return true
	}
	return false
}

// giTargetSymbol 是 define 目标命名的符号：符号本身或过程目标列表的头部。
func giTargetSymbol(n *sexp.Node) (string, bool) {
	if n == nil {
		return "", false
	}
	if n.Kind == sexp.Symbol {
		return n.Text, true
	}
	if n.Kind == sexp.List && n.Prefix == "" {
		if forms := n.Forms(); len(forms) > 0 && forms[0].Kind == sexp.Symbol {
			return forms[0].Text, true
		}
	}
	return "", false
}

// giBindTarget 绑定目标里的所有符号：普通符号，或形参列表里 #:optional /
// #:key 默认值包装后的名字。关键字不是名字，点对 rest 符号自然被绑定。
func giBindTarget(sc *giScope, n *sexp.Node) *giScope {
	if n == nil {
		return sc
	}
	if n.Kind == sexp.Symbol {
		if strings.HasPrefix(n.Text, "#:") {
			return sc
		}
		return giBind(sc, n.Text)
	}
	if n.Kind != sexp.List {
		return sc
	}
	for _, form := range n.Forms() {
		sc = giBindTarget(sc, form)
	}
	return sc
}

// giBindPattern 绑定 match 模式里的变量：通配符与省略号除外，子模式递归。
func giBindPattern(sc *giScope, n *sexp.Node) *giScope {
	if n == nil {
		return sc
	}
	if n.Kind == sexp.Symbol {
		switch n.Text {
		case "_", "...":
			return sc
		}
		if strings.HasPrefix(n.Text, "#:") {
			return sc
		}
		return giBind(sc, n.Text)
	}
	if n.Kind != sexp.List {
		return sc
	}
	for _, form := range n.Forms() {
		sc = giBindPattern(sc, form)
	}
	return sc
}

// giLetPairs 是绑定列表里的 (NAME EXPR…) 对。Guile 的 […] 与 (…) 都解析成
// List，两种形状都落在这里。
func giLetPairs(n *sexp.Node) []*sexp.Node {
	if n == nil || n.Kind != sexp.List {
		return nil
	}
	var pairs []*sexp.Node
	for _, form := range n.Forms() {
		if form.Kind == sexp.List {
			pairs = append(pairs, form)
		}
	}
	return pairs
}

func giLetPairName(pair *sexp.Node) string {
	forms := pair.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
		return ""
	}
	return forms[0].Text
}

func giFirstChild(n *sexp.Node) *sexp.Node {
	if n == nil || len(n.Children) == 0 {
		return nil
	}
	return n.Children[0]
}

// giFreeSymbols 返回一个文件在宿主代码层、未被局部绑定、去掉核心符号与关
// 键字后的符号名，源码顺序去重。
func giFreeSymbols(src *sexp.Source) []string {
	var out []string
	seen := map[string]bool{}
	walker := &giWalker{visit: func(n *sexp.Node, sc *giScope) {
		name := n.Text
		if strings.HasPrefix(name, "#:") || name == "." || giBound(sc, name) || seen[name] || giCoreSymbols[name] {
			return
		}
		seen[name] = true
		out = append(out, name)
	}}
	for _, form := range src.Root.Forms() {
		walker.walkScope(form, nil)
	}
	return out
}

func giContains(list []string, want string) bool {
	for _, item := range list {
		if item == want {
			return true
		}
	}
	return false
}

// giCoreSymbols 是无需导入即可使用的特殊形式、宏与核心过程。
var giCoreSymbols = map[string]bool{
	"define": true, "define*": true, "define-public": true, "define-syntax": true, "define-syntax-rule": true,
	"let": true, "let*": true, "letrec": true, "letrec*": true, "lambda": true, "lambda*": true,
	"if": true, "cond": true, "case": true, "and": true, "or": true, "begin": true, "set!": true,
	"when": true, "unless": true, "quote": true, "quasiquote": true, "unquote": true, "unquote-splicing": true,
	"do": true, "guard": true, "match": true, "case-lambda": true, "else": true, "=>": true,
	"list": true, "append": true, "cons": true, "cons*": true, "car": true, "cdr": true,
	"map": true, "filter": true, "for-each": true, "apply": true, "fold": true, "reverse": true, "length": true,
	"string-append": true, "string=?": true, "symbol->string": true, "string->symbol": true,
	"number->string": true, "not": true, "eq?": true, "eqv?": true, "equal?": true, "zero?": true,
	"null?": true, "pair?": true, "list?": true, "display": true, "newline": true,
	"+": true, "-": true, "*": true, "/": true, "=": true, "<": true, ">": true, "<=": true, ">=": true,
	"assoc": true, "member": true, "format": true, "values": true,
	"let-values": true, "receive": true, "parameterize": true, "dynamic-wind": true, "catch": true, "throw": true,
	"use-modules": true, "define-module": true, "load": true,
}

// giBuiltinExports 是常见 Guix 模块的导出表。它只用于没有 --exports 时的
// 归因起点，仓库本地的 define-module 导出会在其后补充。
var giBuiltinExports = []giModuleExports{
	{Module: "(gnu)", Exports: []string{
		"%base-services", "%base-packages", "operating-system", "home-environment",
		"define-configuration", "configuration-declaration?",
	}},
	{Module: "(gnu services base)", Exports: []string{
		"service", "simple-service", "modify-services", "%base-services",
		"%base-user-accounts", "%base-file-systems", "user-account", "user-group",
		"setuid-program", "extra-special-file", "udev-rules-service",
		"etc-service-type", "special-files-service-type", "login-service-type",
		"mingetty-service-type", "agetty-service-type", "nscd-service-type",
	}},
	{Module: "(gnu services ssh)", Exports: []string{
		"openssh-service-type", "openssh-configuration", "dropbear-service-type",
		"dropbear-configuration", "lsh-service-type", "lsh-configuration",
	}},
	{Module: "(gnu services networking)", Exports: []string{
		"static-networking", "static-networking-service-type",
		"%loopback-static-networking", "dhcp-client-service-type",
		"network-manager-service-type", "wpa-supplicant-service-type",
	}},
	{Module: "(gnu services desktop)", Exports: []string{
		"%desktop-services", "gnome-desktop-service-type", "xfce-desktop-service-type",
		"mate-desktop-service-type", "cinnamon-desktop-service-type",
		"enlightenment-desktop-service-type", "lxde-desktop-service-type",
		"sway-desktop-service-type", "elogind-service-type", "bluetooth-service-type",
	}},
	{Module: "(gnu services xorg)", Exports: []string{
		"xorg-server-service-type", "gdm-service-type", "sddm-service-type",
		"slim-service-type", "screen-locker-service-type", "xorg-configuration",
		"set-xorg-configuration", "xorg-start-command", "%default-xorg-modules",
	}},
	{Module: "(gnu services sound)", Exports: []string{
		"alsa-service-type", "pulseaudio-service-type", "pipewire-service-type",
		"mpd-service-type",
	}},
	{Module: "(gnu services dbus)", Exports: []string{
		"dbus-service", "dbus-root-service-type", "polkit-service-type",
	}},
	{Module: "(gnu services shepherd)", Exports: []string{
		"shepherd-service", "shepherd-service-type", "shepherd-root-service-type",
		"shepherd-action", "%shepherd-root-service-type",
	}},
	{Module: "(gnu services mcron)", Exports: []string{
		"mcron-service-type", "job", "job-field",
	}},
	{Module: "(gnu services linux)", Exports: []string{
		"kernel-loadable-modules", "default-kernel-arguments", "%default-kernel-arguments",
		"udev-service-type", "eudev",
	}},
	{Module: "(gnu services pm)", Exports: []string{
		"tlp-service-type", "thermald-service-type",
	}},
	{Module: "(gnu services cups)", Exports: []string{
		"cups-service-type", "cups-configuration", "cups-pk-helper-service-type",
	}},
	{Module: "(gnu services avahi)", Exports: []string{
		"avahi-service-type", "avahi-configuration",
	}},
	{Module: "(gnu services ntp)", Exports: []string{
		"ntp-service-type", "ntp-server-type", "chrony-service-type",
		"openntpd-service-type",
	}},
	{Module: "(gnu services mail)", Exports: []string{
		"opensmtpd-service-type", "dovecot-service-type", "exim-service-type",
	}},
	{Module: "(gnu services web)", Exports: []string{
		"nginx-service-type", "httpd-service-type", "certbot-service-type",
	}},
	{Module: "(gnu services vpn)", Exports: []string{
		"openvpn-service-type", "wireguard-service-type", "tailscale-service-type",
		"strongswan-service-type",
	}},
	{Module: "(gnu services virtualization)", Exports: []string{
		"libvirt-service-type", "virtlog-service-type",
	}},
	{Module: "(gnu services docker)", Exports: []string{
		"docker-service-type", "oci-container-service-type", "oci-container-configuration",
	}},
	{Module: "(gnu services file-sharing)", Exports: []string{
		"samba-service-type", "nfs-service-type",
	}},
	{Module: "(gnu services authentication)", Exports: []string{
		"pam-service", "pam-root-service-type", "fprintd-service-type",
	}},
	{Module: "(gnu services logging)", Exports: []string{
		"syslog-service-type", "rsyslog-service-type",
	}},
	{Module: "(gnu services sysctl)", Exports: []string{
		"sysctl-service-type", "sysctl-configuration",
	}},
	{Module: "(gnu services security-token)", Exports: []string{
		"pcscd-service-type",
	}},
	{Module: "(gnu packages ssh)", Exports: []string{
		"openssh", "dropbear", "libssh",
	}},
	{Module: "(gnu packages bash)", Exports: []string{
		"bash", "bash-minimal",
	}},
	{Module: "(gnu packages linux)", Exports: []string{
		"linux-libre", "linux",
	}},
	{Module: "(gnu packages admin)", Exports: []string{
		"htop", "shadow", "sudo",
	}},
	{Module: "(gnu packages vim)", Exports: []string{
		"vim", "neovim",
	}},
	{Module: "(gnu packages emacs)", Exports: []string{
		"emacs",
	}},
	{Module: "(gnu packages version-control)", Exports: []string{
		"git",
	}},
	{Module: "(gnu packages gnupg)", Exports: []string{
		"gnupg",
	}},
	{Module: "(gnu packages curl)", Exports: []string{
		"curl",
	}},
	{Module: "(gnu packages wget)", Exports: []string{
		"wget",
	}},
	{Module: "(gnu packages rsync)", Exports: []string{
		"rsync",
	}},
	{Module: "(gnu packages tmux)", Exports: []string{
		"tmux",
	}},
	{Module: "(guix gexp)", Exports: []string{
		"gexp", "local-file", "plain-file", "computed-file", "program-file",
		"scheme-file", "mixed-text-file", "file-append", "gexp->derivation",
	}},
	{Module: "(guix records)", Exports: []string{
		"define-record-type*", "match-record",
	}},
	{Module: "(guix packages)", Exports: []string{
		"package", "origin", "package-name", "package-version", "package-source",
	}},
	{Module: "(guix download)", Exports: []string{
		"url-fetch", "http-fetch",
	}},
	{Module: "(guix git-download)", Exports: []string{
		"git-reference", "git-fetch",
	}},
	{Module: "(guix hash)", Exports: []string{
		"sha256",
	}},
	{Module: "(guix base32)", Exports: []string{
		"base32",
	}},
	{Module: "(guix build-system gnu)", Exports: []string{
		"gnu-build-system",
	}},
	{Module: "(guix build-system copy)", Exports: []string{
		"copy-build-system",
	}},
	{Module: "(guix build utils)", Exports: []string{
		"mkdir-p", "install-file", "copy-recursively", "delete-file-recursively",
		"find-files", "invoke", "which", "mkdir", "rmdir", "chmod", "symlink",
		"substitute*",
	}},
	{Module: "(gnu system nss)", Exports: []string{
		"name-service-switch", "%default-nss",
	}},
	{Module: "(gnu system keyboard)", Exports: []string{
		"keyboard-layout", "%default-keyboard-layout",
	}},
	{Module: "(gnu system locale)", Exports: []string{
		"locale-definition", "%default-locale-definitions",
	}},
	{Module: "(gnu system file-systems)", Exports: []string{
		"file-system", "%base-file-systems", "%pseudo-file-systems", "%immutable-store",
	}},
	{Module: "(gnu system shadow)", Exports: []string{
		"user-account", "user-group", "%base-user-accounts",
	}},
	{Module: "(gnu system setuid)", Exports: []string{
		"setuid-program",
	}},
	{Module: "(gnu home)", Exports: []string{
		"home-environment",
	}},
	{Module: "(gnu home services)", Exports: []string{
		"home-environment-variables-service-type", "home-files-service-type",
		"home-profile-service-type", "%base-home-services",
	}},
	{Module: "(gnu home services shells)", Exports: []string{
		"home-bash-service-type", "home-zsh-service-type", "home-fish-service-type",
	}},
	{Module: "(gnu home services shepherd)", Exports: []string{
		"home-shepherd-service-type",
	}},
	{Module: "(ice-9 match)", Exports: []string{
		"match", "match-lambda", "match-let", "match-let*",
	}},
	{Module: "(ice-9 popen)", Exports: []string{
		"open-pipe*", "open-input-pipe", "close-pipe",
	}},
	{Module: "(ice-9 rdelim)", Exports: []string{
		"read-line", "read-string",
	}},
	{Module: "(ice-9 pretty-print)", Exports: []string{
		"pretty-print",
	}},
	{Module: "(ice-9 textual-ports)", Exports: []string{
		"get-string-all", "put-string",
	}},
	{Module: "(srfi srfi-1)", Exports: []string{
		"filter", "fold", "fold-right", "delete-duplicates", "iota", "first",
		"second", "third", "last", "take", "drop", "find", "any", "every",
		"remove", "append-map", "filter-map", "partition", "zip", "list-index",
		"count",
	}},
	{Module: "(srfi srfi-26)", Exports: []string{
		"cut", "cute",
	}},
}
